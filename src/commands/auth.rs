//! Tauri commands for Beanfun authentication.
//!
//! Thin wrappers: validate inputs, delegate to core/service, map errors to [`ErrorDto`].

use std::sync::Arc;

use crate::core::auth;
use crate::core::error::{to_dto, AuthError};
use crate::models::app_state::AppState;
use crate::models::error::ErrorDto;
use crate::models::session::SessionDto;
use crate::runtime::AppRuntime;
use crate::services::beanfun_service::{self, QrCodeData, QrPollResult};
use crate::services::{recaptcha_window, webview_login};

// ---------------------------------------------------------------------------
// Session management commands
// ---------------------------------------------------------------------------

/// Create a new empty session and return its ID.
pub async fn create_session(state: &AppState) -> Result<String, ErrorDto> {
    let (id, _) = state.create_session().await;
    tracing::info!("created new session: {id}");
    Ok(id)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Normal username + password login.
#[allow(clippy::too_many_arguments)]
pub async fn login(
    session_id: String,
    account: String,
    password: String,
    recaptcha_check: Option<String>,
    recaptcha_login: Option<String>,
    state: &AppState,
) -> Result<SessionDto, ErrorDto> {
    // Input validation
    auth::validate_input("account", &account).map_err(to_dto)?;
    auth::validate_input("password", &password).map_err(to_dto)?;

    let ss = state.require_session(&session_id).await?;
    let region = state.config.read().await.region.clone();

    let tokens = beanfun_service::RecaptchaTokens {
        check: recaptcha_check,
        login: recaptcha_login,
    };

    let login_result = beanfun_service::login(
        &ss.http_client,
        &account,
        &password,
        &region,
        &ss.cookie_jar,
        &tokens,
    )
    .await;

    // Handle TOTP required: store partial session and return specific error
    let session = match login_result {
        Ok(s) => s,
        Err(beanfun_service::LoginError::Auth(AuthError::TotpRequired { partial_session })) => {
            let stored = (*partial_session).clone();
            *ss.session.write().await = Some(stored);
            tracing::info!("login requires TOTP verification");
            return Err(to_dto(AuthError::TotpRequired { partial_session }));
        }
        Err(beanfun_service::LoginError::Auth(AuthError::AdvanceCheckRequired { url })) => {
            tracing::info!("login requires advance check");
            return Err(ErrorDto {
                code: "AUTH_ADVANCE_CHECK".to_string(),
                message: url.unwrap_or_default(),
                category: crate::models::error::ErrorCategory::Authentication,
                details: Some("advance_check_required".to_string()),
            });
        }
        Err(e) => return Err(to_dto(e)),
    };

    let dto = SessionDto::from_session(&session, &session_id);

    // Fetch game accounts right after login (Req 1.6)
    let accounts = beanfun_service::get_game_accounts(&ss.http_client, &session, &ss.cookie_jar)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("failed to fetch game accounts after login: {e}");
            Default::default()
        });

    *ss.session.write().await = Some(session);
    ss.store_account_list(accounts).await;

    tracing::info!("user logged in: {}", dto.account_name);
    Ok(dto)
}

/// Phase 1 of two-phase TW Regular login: validate the account and pass the
/// first reCAPTCHA (`recaptcha_check`), then stash the session key + form token
/// on the session for [`tw_login_submit`].
///
/// Frontend flow: collect account → `open_recaptcha_window({ step: "check" })`
/// → await `recaptcha-token` → call this → reveal password field.
pub async fn tw_login_check(
    session_id: String,
    account: String,
    recaptcha_check: Option<String>,
    state: &AppState,
) -> Result<(), ErrorDto> {
    auth::validate_input("account", &account).map_err(to_dto)?;

    let ss = state.require_session(&session_id).await?;
    let region = state.config.read().await.region.clone();
    if region != crate::models::session::Region::TW {
        return Err(ErrorDto {
            code: "AUTH_FLOW_UNSUPPORTED".to_string(),
            message: "two-phase reCAPTCHA login is only for TW region".to_string(),
            category: crate::models::error::ErrorCategory::Authentication,
            details: None,
        });
    }

    let (skey, form_token) = beanfun_service::tw_login_check(
        &ss.http_client,
        &account,
        recaptcha_check.as_deref(),
        &ss.cookie_jar,
    )
    .await
    .map_err(to_dto)?;

    *ss.pending_tw_login.write().await = Some(crate::models::session_state::PendingTwLogin {
        skey,
        form_token,
        account,
    });

    tracing::info!("TW login phase 1 (CheckAccountType) passed");
    Ok(())
}

/// Phase 2 of two-phase TW Regular login: submit the password with the second
/// reCAPTCHA (`recaptcha_login`), reusing the state stashed by
/// [`tw_login_check`]. Returns the session and fetches game accounts on success.
pub async fn tw_login_submit(
    session_id: String,
    password: String,
    recaptcha_login: Option<String>,
    state: &AppState,
) -> Result<SessionDto, ErrorDto> {
    auth::validate_input("password", &password).map_err(to_dto)?;

    let ss = state.require_session(&session_id).await?;

    let pending = ss.pending_tw_login.read().await.clone().ok_or(ErrorDto {
        code: "AUTH_NO_PENDING_LOGIN".to_string(),
        message: "no pending TW login — call tw_login_check first".to_string(),
        category: crate::models::error::ErrorCategory::Authentication,
        details: None,
    })?;

    let has_login_token = recaptcha_login
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());
    tracing::info!(
        account = %pending.account,
        skey_len = pending.skey.len(),
        has_login_token,
        "TW login phase 2 (AccountLogin) starting"
    );

    let login_result = beanfun_service::tw_login_submit(
        &ss.http_client,
        &pending.skey,
        &pending.form_token,
        &pending.account,
        &password,
        recaptcha_login.as_deref(),
        &ss.cookie_jar,
    )
    .await;

    let session = match login_result {
        Ok(s) => s,
        Err(beanfun_service::LoginError::Auth(AuthError::AdvanceCheckRequired { url })) => {
            tracing::info!("TW login phase 2 requires advance check");
            return Err(ErrorDto {
                code: "AUTH_ADVANCE_CHECK".to_string(),
                message: url.unwrap_or_default(),
                category: crate::models::error::ErrorCategory::Authentication,
                details: Some("advance_check_required".to_string()),
            });
        }
        Err(e) => return Err(to_dto(e)),
    };

    // Consume the pending state now that the login attempt resolved.
    *ss.pending_tw_login.write().await = None;

    let dto = SessionDto::from_session(&session, &session_id);

    // Fetch the game accounts, retrying a few times while empty. The bfWebToken
    // set by SendLogin can need a moment to settle before
    // game_server_account_list.aspx returns the list — without retries the UI
    // lands on an empty account list.
    let mut accounts = crate::models::game_account::AccountList::default();
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        }
        match beanfun_service::get_game_accounts(&ss.http_client, &session, &ss.cookie_jar).await {
            Ok(a) if !a.accounts.is_empty() => {
                accounts = a;
                break;
            }
            Ok(a) => accounts = a, // empty — retry
            Err(e) => tracing::warn!(
                "fetch game accounts after TW login (attempt {}): {e}",
                attempt + 1
            ),
        }
    }
    tracing::info!(
        "TW two-phase login: {} game accounts",
        accounts.accounts.len()
    );

    *ss.session.write().await = Some(session);
    ss.store_account_list(accounts).await;

    tracing::info!("user logged in (two-phase TW): {}", dto.account_name);
    Ok(dto)
}

/// Start a QR-code login flow (TW region).
pub async fn qr_login_start(session_id: String, state: &AppState) -> Result<QrCodeData, ErrorDto> {
    let ss = state.require_session(&session_id).await?;
    let region = state.config.read().await.region.clone();

    beanfun_service::qr_login_start(&ss.http_client, &region, &ss.cookie_jar)
        .await
        .map_err(to_dto)
}

/// Poll the status of an in-progress QR-code login.
pub async fn qr_login_poll(
    session_id: String,
    session_key: String,
    verification_token: String,
    state: &AppState,
) -> Result<QrPollResult, ErrorDto> {
    auth::validate_input("session_key", &session_key).map_err(to_dto)?;

    let ss = state.require_session(&session_id).await?;
    let region = state.config.read().await.region.clone();

    let result =
        beanfun_service::qr_login_poll(&ss.http_client, &session_key, &verification_token, &region)
            .await
            .map_err(to_dto)?;

    // If confirmed, complete the login and store the session
    if result.status == beanfun_service::QrPollStatus::Confirmed {
        let session =
            beanfun_service::qr_login_complete(&ss.http_client, &session_key, &ss.cookie_jar)
                .await
                .map_err(to_dto)?;

        let accounts =
            beanfun_service::get_game_accounts(&ss.http_client, &session, &ss.cookie_jar)
                .await
                .unwrap_or_else(|e| {
                    tracing::warn!("failed to fetch game accounts after QR login: {e}");
                    Default::default()
                });

        let dto = SessionDto::from_session(&session, &session_id);
        let session_for_result = session.clone();
        *ss.session.write().await = Some(session);
        ss.store_account_list(accounts).await;
        tracing::info!("user logged in via QR: {}", dto.account_name);

        return Ok(QrPollResult {
            status: beanfun_service::QrPollStatus::Confirmed,
            session: Some(session_for_result),
        });
    }

    Ok(result)
}

/// Verify a TOTP code (HK region).
///
/// Reads the partial session (with TOTP state) stored during login,
/// then calls the session-based TOTP verification.
pub async fn totp_verify(
    session_id: String,
    code: String,
    state: &AppState,
) -> Result<SessionDto, ErrorDto> {
    auth::validate_input("code", &code).map_err(to_dto)?;

    let ss = state.require_session(&session_id).await?;

    let partial_session = {
        let session_guard = ss.session.read().await;
        session_guard
            .clone()
            .ok_or(AuthError::NotAuthenticated)
            .map_err(to_dto)?
    };

    // Use the session-based TOTP verification that has access to totp_state
    let session =
        beanfun_service::hk_totp_verify_with_session(&ss.http_client, &code, &partial_session)
            .await
            .map_err(to_dto)?;

    let dto = SessionDto::from_session(&session, &session_id);

    let accounts = beanfun_service::get_game_accounts(&ss.http_client, &session, &ss.cookie_jar)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("failed to fetch game accounts after TOTP: {e}");
            Default::default()
        });

    *ss.session.write().await = Some(session);
    ss.store_account_list(accounts).await;

    tracing::info!("user verified TOTP: {}", dto.account_name);
    Ok(dto)
}

/// Fetch the advance check (verification) page for TW login.
///
/// Returns the form state including captcha image as base64.
pub async fn get_advance_check(
    session_id: String,
    url: Option<String>,
    state: &AppState,
) -> Result<beanfun_service::AdvanceCheckState, ErrorDto> {
    let ss = state.require_session(&session_id).await?;

    let check_state = beanfun_service::get_advance_check_page(&ss.http_client, url.as_deref())
        .await
        .map_err(|err| match err {
            beanfun_service::LoginError::Auth(AuthError::AdvanceCheckRequired {
                url: Some(url),
            }) => ErrorDto {
                code: "AUTH_WEB_VERIFICATION".into(),
                message: "Verification in the browser is required".into(),
                category: crate::models::error::ErrorCategory::Authentication,
                details: Some(url),
            },
            other => to_dto(other),
        })?;

    tracing::info!("advance check page loaded");
    Ok(check_state)
}

/// Submit the advance check verification form.
///
/// Returns `true` if verification succeeded. After success, the caller
/// should retry the login.
#[allow(clippy::too_many_arguments)]
pub async fn submit_advance_check(
    session_id: String,
    viewstate: String,
    viewstate_generator: String,
    event_validation: String,
    samplecaptcha: String,
    submit_url: String,
    verify_code: String,
    captcha_code: String,
    state: &AppState,
) -> Result<bool, ErrorDto> {
    let ss = state.require_session(&session_id).await?;

    let check_state = beanfun_service::AdvanceCheckState {
        viewstate,
        viewstate_generator,
        event_validation,
        samplecaptcha,
        submit_url,
        captcha_image_base64: String::new(),
        auth_hint: String::new(),
    };

    let result = beanfun_service::submit_advance_check(
        &ss.http_client,
        &check_state,
        &verify_code,
        &captcha_code,
    )
    .await
    .map_err(to_dto)?;

    Ok(result)
}

/// Refresh the captcha image for an in-progress advance check.
pub async fn refresh_advance_check_captcha(
    session_id: String,
    samplecaptcha: String,
    state: &AppState,
) -> Result<String, ErrorDto> {
    let ss = state.require_session(&session_id).await?;

    let image = beanfun_service::refresh_advance_check_captcha(&ss.http_client, &samplecaptcha)
        .await
        .map_err(to_dto)?;

    Ok(image)
}

/// Log out — clear all in-memory credentials for this session (Req 1.8, 13.3).
pub async fn logout(session_id: String, state: &AppState) -> Result<(), ErrorDto> {
    if let Some(ss) = state.get_session(&session_id).await {
        let region = crate::services::web_popup_service::session_region(&ss, state).await;
        let _ = beanfun_service::logout(&ss.http_client, &region).await;
    }

    if crate::services::browser_window::current_session().as_deref() == Some(session_id.as_str()) {
        crate::services::browser_window::close().await;
    }

    state.remove_session(&session_id).await;
    crate::services::ggm_launch::clear_spare().await;
    let _ = crate::utils::clipboard::clear();
    tracing::info!("session {session_id} logged out and removed");
    Ok(())
}

// ---------------------------------------------------------------------------
// Saved account commands (global state — no session_id needed)
// ---------------------------------------------------------------------------

/// DTO for saved login accounts sent to the frontend.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAccountDto {
    pub account: String,
    pub region: String,
    pub has_password: bool,
    pub remember_password: bool,
}

/// The region a saved-account lookup is for: the one the login form says it
/// is showing, or the configured one when the caller passed none.
///
/// The form passes its own region because it reloads the dropdown the moment
/// the region flag flips, while the `set_config` that carries the flip to the
/// backend is still in flight. Both go over the IPC as separate requests and
/// nothing orders them, so a lookup that read the backend's region could see
/// the old one and fill an HK-flagged form with TW accounts (or the reverse);
/// picking one of those then signs the wrong account into the flagged region.
fn saved_account_region(
    explicit: Option<String>,
    configured: &crate::models::session::Region,
) -> String {
    match explicit.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => r.to_uppercase(),
        None => format!("{configured:?}"),
    }
}

/// Return saved accounts for `region` (the login form's), or the configured
/// region when none is given.
///
/// Used by the login form to populate the account dropdown and auto-fill.
pub async fn get_saved_accounts(
    region: Option<String>,
    state: &AppState,
) -> Result<Vec<SavedAccountDto>, ErrorDto> {
    let region_str = saved_account_region(region, &state.config.read().await.region);

    let accounts = state.saved_accounts.read().await;
    let dtos = crate::services::account_storage::get_accounts_for_region(&accounts, &region_str)
        .iter()
        .map(|a| SavedAccountDto {
            account: a.account.clone(),
            region: a.region.clone(),
            has_password: !a.password.is_empty(),
            remember_password: a.remember_password,
        })
        .collect();

    Ok(dtos)
}

/// Return all saved accounts across all regions.
///
/// Used by the Account Manager tab in the toolbox.
pub async fn get_all_saved_accounts(state: &AppState) -> Result<Vec<SavedAccountDto>, ErrorDto> {
    let accounts = state.saved_accounts.read().await;
    let dtos = accounts
        .iter()
        .map(|a| SavedAccountDto {
            account: a.account.clone(),
            region: a.region.clone(),
            has_password: !a.password.is_empty(),
            remember_password: a.remember_password,
        })
        .collect();

    Ok(dtos)
}

/// Return the last used account for `region` (the login form's, or the
/// configured one when none is given), including the saved password if
/// available.
///
/// Used on app launch to auto-fill the login form.
pub async fn get_last_saved_account(
    region: Option<String>,
    state: &AppState,
) -> Result<Option<LastSavedAccountDto>, ErrorDto> {
    let region_str = saved_account_region(region, &state.config.read().await.region);

    let accounts = state.saved_accounts.read().await;
    let picked = crate::services::account_storage::get_last_account(&accounts, &region_str);
    let region_total = accounts.iter().filter(|a| a.region == region_str).count();
    tracing::info!(
        region = %region_str,
        region_total,
        picked = picked.map(|a| a.account.as_str()).unwrap_or("<none>"),
        stamped = picked.is_some_and(|a| a.last_used_at.is_some()),
        "get_last_saved_account"
    );
    let result = picked.map(|a| LastSavedAccountDto {
        account: a.account.clone(),
        password: if a.remember_password {
            a.password.clone()
        } else {
            String::new()
        },
        remember_password: a.remember_password,
        verify_info: a.verify_info.clone(),
    });

    Ok(result)
}

/// DTO for the last saved account including the password.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSavedAccountDto {
    pub account: String,
    pub password: String,
    pub remember_password: bool,
    /// Remembered advance-check verify info (email / phone), if any.
    pub verify_info: Option<String>,
}

/// Return a specific saved account's details (including password) by account
/// ID, in `region` (the login form's, or the configured one when none is given).
///
/// Used when the user selects a different account from the dropdown.
pub async fn get_saved_account_detail(
    account: String,
    region: Option<String>,
    state: &AppState,
) -> Result<Option<LastSavedAccountDto>, ErrorDto> {
    let region_str = saved_account_region(region, &state.config.read().await.region);

    let accounts = state.saved_accounts.read().await;
    let result = crate::services::account_storage::get_account(&accounts, &region_str, &account)
        .map(|a| LastSavedAccountDto {
            account: a.account.clone(),
            password: if a.remember_password {
                a.password.clone()
            } else {
                String::new()
            },
            remember_password: a.remember_password,
            verify_info: a.verify_info.clone(),
        });

    tracing::info!(
        region = %region_str,
        account = %account,
        found = result.is_some(),
        has_verify_info = result.as_ref().is_some_and(|r| r.verify_info.is_some()),
        "get_saved_account_detail"
    );
    Ok(result)
}

/// Remember (or clear) the advance-check verify info (email / phone) for an
/// account, so it can be pre-filled next time an advance check appears.
pub async fn save_verify_info(
    account: String,
    verify_info: String,
    state: &AppState,
) -> Result<(), ErrorDto> {
    let (region, cafe_mode) = {
        let cfg = state.config.read().await;
        (cfg.region.clone(), cfg.cafe_mode)
    };
    if cafe_mode {
        tracing::info!("save_verify_info skipped in café mode");
        return Ok(());
    }
    let region_str = format!("{region:?}");

    {
        let mut accounts = state.saved_accounts.write().await;
        crate::services::account_storage::set_verify_info(
            &mut accounts,
            &region_str,
            &account,
            &verify_info,
        );
    }

    let accounts = state.saved_accounts.read().await;
    let saved = crate::services::account_storage::get_account(&accounts, &region_str, &account)
        .and_then(|a| a.verify_info.clone());
    tracing::info!(
        region = %region_str,
        account = %account,
        value_len = verify_info.trim().len(),
        stored = saved.is_some(),
        total_accounts = accounts.len(),
        "save_verify_info persisted"
    );
    if let Err(e) =
        crate::services::account_storage::save_accounts(&state.accounts_path, &accounts).await
    {
        tracing::warn!("failed to persist verify info: {e}");
    }
    Ok(())
}

/// Delete a saved login account by account ID.
///
/// Removes the account from the in-memory list and persists to disk.
/// If `region` is provided, deletes only from that region; otherwise
/// uses the current app region.
pub async fn delete_saved_account(
    account: String,
    region: Option<String>,
    state: &AppState,
) -> Result<bool, ErrorDto> {
    let region_str = match region {
        Some(r) => r,
        None => {
            let r = state.config.read().await.region.clone();
            format!("{r:?}")
        }
    };

    let removed = {
        let mut accounts = state.saved_accounts.write().await;
        crate::services::account_storage::remove_account(&mut accounts, &region_str, &account)
    };

    if removed {
        let accounts = state.saved_accounts.read().await;
        if let Err(e) =
            crate::services::account_storage::save_accounts(&state.accounts_path, &accounts).await
        {
            tracing::warn!("failed to persist saved accounts after delete: {e}");
        }
        tracing::info!("deleted saved account: {account}");
    }

    Ok(removed)
}

/// Save login credentials after a successful login.
///
/// The account is always saved. The password is only persisted if
/// `remember_password` is `true`.
pub async fn save_login_credentials(
    account: String,
    password: String,
    remember_password: bool,
    state: &AppState,
) -> Result<(), ErrorDto> {
    let (region, cafe_mode) = {
        let cfg = state.config.read().await;
        (cfg.region.clone(), cfg.cafe_mode)
    };
    if cafe_mode {
        tracing::info!("save_login_credentials skipped in café mode");
        return Ok(());
    }
    let region_str = format!("{region:?}");

    {
        let mut accounts = state.saved_accounts.write().await;
        crate::services::account_storage::upsert_account(
            &mut accounts,
            &region_str,
            &account,
            &password,
            remember_password,
        );
    }

    // Persist to disk
    let accounts = state.saved_accounts.read().await;
    if let Err(e) =
        crate::services::account_storage::save_accounts(&state.accounts_path, &accounts).await
    {
        tracing::warn!("failed to persist saved accounts: {e}");
    }

    tracing::info!("saved login credentials (remember={})", remember_password);
    Ok(())
}

// ---------------------------------------------------------------------------
// Webview login commands (GamePass / regular web login / reCAPTCHA helper)
// ---------------------------------------------------------------------------

/// Open the GamePass login popup (TW region). Returns the new session's ID so
/// the frontend can track this GamePass session.
pub async fn open_gamepass_login(rt: Arc<AppRuntime>) -> Result<String, ErrorDto> {
    webview_login::open_gamepass_login_window(rt).await
}

pub async fn open_classic_login(session_id: String, rt: Arc<AppRuntime>) -> Result<(), ErrorDto> {
    crate::services::classic_service::open_classic_login(session_id, rt).await
}

pub async fn classic_self_check(
    state: &AppState,
) -> Result<crate::services::classic_service::ClassicCheck, ErrorDto> {
    let manual = state.config.read().await.classic_ngm_path.clone();
    Ok(crate::services::classic_service::self_check(&manual))
}

pub fn classic_pick_account(value: String) -> Result<(), ErrorDto> {
    crate::services::classic_service::pick_account(&value)
}

pub async fn open_recaptcha_window(
    step: Option<String>,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    recaptcha_window::open_recaptcha_helper_window(rt, step.unwrap_or_else(|| "login".to_string()))
        .await
}

pub async fn close_recaptcha_window() -> Result<(), ErrorDto> {
    recaptcha_window::close_recaptcha_helper_window();
    Ok(())
}

#[cfg(test)]
mod saved_account_region_tests {
    use super::saved_account_region;
    use crate::models::session::Region;

    #[test]
    fn uses_the_form_region_over_the_configured_one() {
        assert_eq!(saved_account_region(Some("HK".into()), &Region::TW), "HK");
        assert_eq!(saved_account_region(Some(" tw ".into()), &Region::HK), "TW");
    }

    #[test]
    fn falls_back_to_the_configured_region() {
        assert_eq!(saved_account_region(None, &Region::TW), "TW");
        assert_eq!(saved_account_region(Some(String::new()), &Region::HK), "HK");
    }
}
