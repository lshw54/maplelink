//! Webview-based beanfun logins (TW region): GamePass OAuth and the regular
//! (帳密) login completed on the official page, followed by a full WebView2
//! cookie harvest into the session's reqwest jar.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::models::error::ErrorDto;
use crate::models::session::SessionDto;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::beanfun_service::{TW_AUTH_HOST, TW_ENTRY, TW_HOST, TW_LOGIN};
use crate::services::native_webview::{self, WebviewOptions};
use crate::services::webview_util::{extract_webview2_cookies, WEBVIEW_USER_AGENT};

/// Set once a GamePass flow has been finalized, so the backend cookie poll and
/// the JS `gamepass_webview_done` IPC (whichever wins the race) only complete the
/// login once.
static GAMEPASS_DONE: AtomicBool = AtomicBool::new(false);

/// Open the GamePass login popup (TW region) and start the completion poll.
///
/// Creates a new session for this GamePass login flow. The entire login
/// flow happens inside the WebView2:
/// 1. Navigate to `bflogin/default.aspx` → server redirects to `Login/Index?pSKey={skey}`
/// 2. Init script auto-clicks `a.use-gama-pass` on the login page
/// 3. User completes GamePass OAuth in the webview
/// 4. Init script polls `echo_token.ashx` until session is ready
/// 5. Fetches account list HTML inside the webview, then signals backend
pub async fn open_gamepass_login_window(rt: Arc<AppRuntime>) -> Result<String, ErrorDto> {
    let state = &rt.state;
    let label = "gamepass-login";

    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }

    let config = state.config.read().await;
    if config.region != crate::models::session::Region::TW {
        return Err(ErrorDto {
            code: "AUTH_GAMEPASS_UNSUPPORTED".to_string(),
            message: "GamePass login is only available for TW region".to_string(),
            category: crate::models::error::ErrorCategory::Authentication,
            details: None,
        });
    }
    let mut incognito = config.gamepass_incognito;
    drop(config);

    let (session_id, _) = state.create_session().await;
    tracing::info!("GamePass: created session {session_id}");
    GAMEPASS_DONE.store(false, Ordering::SeqCst);

    let data_dir = rt.dirs.data_dir.clone();

    // A password manager answering the passkey needs its extension loaded,
    // which needs the persistent, extension-enabled profile: the manager's
    // vault state lives in it.
    let manager = crate::services::passkey_manager::PasskeySource::parse(
        crate::services::prefs::get(&data_dir, crate::services::passkey_manager::PREF_SOURCE)
            .as_deref(),
    )
    .manager()
    .filter(|m| {
        let installed = crate::services::passkey_manager::status(&data_dir, *m).is_some();
        if !installed {
            tracing::warn!(
                "GamePass: {} is selected but not installed; using the Windows prompt",
                m.display_name()
            );
        }
        installed
    });
    if manager.is_some() {
        incognito = false;
    }

    // Navigate to bflogin/default.aspx — the server will redirect to
    // login.games.gamania.com/Login/Index?pSKey={skey} automatically.
    // This way the WebView2 has the same session cookies as the skey request.
    let start_url = TW_ENTRY;
    tracing::info!(
        passkey_source = manager.map_or("windows", |m| m.key()),
        incognito,
        "GamePass: window setup"
    );

    // Pass session_id to the init script so it can invoke gamepass_webview_done with it
    let init_script = format!(
        r#"
    (() => {{
        const SESSION_ID = "{}";
        const {{ origin, pathname }} = window.location;
        const onLoginPage = origin === '{TW_LOGIN}' && pathname.toLowerCase() === '/login/index';
        const onPortal = origin === 'https://{TW_HOST}' && !pathname.toLowerCase().endsWith('/bflogin/default.aspx');
        if (!onLoginPage && !onPortal) return;

        Object.defineProperty(navigator, 'webdriver', {{get: () => false}});
        const _origFetch = window.fetch;

        // On login page: auto-click GamePass button
        if (onLoginPage) {{
            function tryClick() {{
                const btn = document.querySelector('a.use-gama-pass');
                if (btn) {{ btn.click(); console.log('[GamePass] clicked use-gama-pass'); return true; }}
                return false;
            }}
            // Try immediately
            if (!tryClick()) {{
                // Retry with MutationObserver + polling fallback
                const obs = new MutationObserver(() => {{ if (tryClick()) obs.disconnect(); }});
                if (document.body) {{
                    obs.observe(document.body, {{ childList: true, subtree: true }});
                }}
                // Also poll every 200ms for up to 10s as fallback
                let attempts = 0;
                const poller = setInterval(() => {{
                    attempts++;
                    if (tryClick() || attempts > 50) {{
                        clearInterval(poller);
                        obs.disconnect();
                    }}
                }}, 200);
            }}
            return;
        }}

        // On TW portal post-login pages (return.aspx, index.aspx, etc)
        // Poll echo_token, then fetch accounts, then signal backend
        console.log('[GamePass] post-login page detected:', pathname);

        (async function() {{
            // Poll echo_token until session is confirmed
            let ready = false;
            for (let i = 0; i < 60; i++) {{
                try {{
                    const r = await _origFetch(
                        'https://{TW_HOST}/beanfun_block/generic_handlers/echo_token.ashx?webtoken=1',
                        {{ credentials: 'include' }}
                    );
                    const t = await r.text();
                    if (t.includes('ResultCode:1')) {{
                        console.log('[GamePass] session ready at attempt', i);
                        ready = true;
                        break;
                    }}
                }} catch(e) {{}}
                await new Promise(r => setTimeout(r, 500));
            }}

            if (!ready) {{
                console.log('[GamePass] session not ready, skipping (might be pre-login page)');
                return;
            }}

            // Session is ready — fetch account list
            console.log('[GamePass] fetching account list...');
            let accountHtml = '';
            try {{
                const sc = '610074', sr = 'T9';
                await _origFetch(
                    'https://{TW_HOST}/beanfun_block/auth.aspx?channel=game_zone'
                    + '&page_and_query=game_start.aspx%3Fservice_code_and_region%3D' + sc + '_' + sr
                    + '&web_token=1',
                    {{ credentials: 'include' }}
                );
                const listResp = await _origFetch(
                    'https://{TW_HOST}/beanfun_block/game_zone/game_server_account_list.aspx'
                    + '?sc=' + sc + '&sr=' + sr + '&dt=' + Date.now(),
                    {{ credentials: 'include' }}
                );
                accountHtml = await listResp.text();
                console.log('[GamePass] account list length:', accountHtml.length);
            }} catch(e) {{
                console.error('[GamePass] account list fetch failed:', e);
            }}

            const cookies = document.cookie;
            let webToken = 'cookie_auth';
            cookies.split(';').forEach(c => {{
                const t = c.trim();
                if (t.startsWith('bfWebToken=')) webToken = t.substring(11);
            }});

            if (window.__maplelinkInvoke) {{
                window.__maplelinkInvoke('gamepass_webview_done', {{
                    sessionId: SESSION_ID,
                    webToken: webToken,
                    cookies: cookies,
                    accountHtml: accountHtml
                }});
            }}
        }})();
    }})();
    "#,
        session_id
    );

    let browser_args = crate::services::webview_util::browser_args(state).await;
    let webview_data_dir = if incognito {
        let temp = std::env::temp_dir()
            .join("MapleLink")
            .join("gamepass-incognito")
            .join(format!("{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        temp
    } else if manager.is_some() {
        crate::services::gamepass_extensions::profile_dir(&data_dir)
    } else {
        // WebView2 appends `EBWebView\` inside `user_data_folder`, so passing
        // `data_dir` reuses `%APPDATA%\com.maplelink.app\EBWebView` (preserving
        // persistent GamaPass "remember me" cookies across upgrades).
        data_dir.clone()
    };

    let rt_msg = rt.clone();
    let on_msg: native_webview::MessageHandler = Arc::new(move |cmd, args| {
        if cmd == "gamepass_webview_done" {
            let sid = args
                .get("sessionId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let wt = args
                .get("webToken")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let html = args
                .get("accountHtml")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rt_c = rt_msg.clone();
            rt_msg.spawn(async move {
                let _ = try_finalize_gamepass(&rt_c, &sid, &html, &wt).await;
            });
        }
    });

    let rt_close = rt.clone();
    let on_close: native_webview::CloseHandler = Arc::new(move || {
        crate::services::gamepass_extensions::close_all();
        if !GAMEPASS_DONE.load(Ordering::SeqCst) {
            rt_close.emit(AppEvent::GamePassLoginCancelled);
        }
    });

    if !incognito && manager.is_none() {
        // Shared EBWebView profile will be used for login — invalidate any
        // cached browser session ownership so other tabs re-seed cleanly.
        crate::services::web_popup_service::mark_webview_profile_session(None);
    }

    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title: "Beanfun GamePass Login".to_string(),
        url: if !incognito {
            "about:blank".to_string()
        } else {
            start_url.to_string()
        },
        width: 420,
        height: 580,
        resizable: true,
        visible: true,
        incognito,
        user_data_folder: Some(webview_data_dir.clone()),
        browser_args: browser_args.clone(),
        enable_extensions: manager.is_some(),
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        init_script: Some(init_script),
        on_message: Some(on_msg),
        on_close: Some(on_close),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "AUTH_GAMEPASS_WINDOW_FAILED".to_string(),
        message: format!("Failed to open GamePass login window: {e}"),
        category: crate::models::error::ErrorCategory::Authentication,
        details: None,
    })?;

    if !incognito {
        // Wipe any leftover bfWebToken from an earlier account/popup in the
        // persistent profile before navigating to TW_ENTRY, so the poller
        // cannot mistake an earlier account's cookie for the new login.
        let _ = crate::services::cookie_native::clear_cookies_native(label);
        let _ = native_webview::navigate(label, start_url);
    }

    let host = manager.map(|_| {
        crate::services::gamepass_extensions::ExtensionHost::new(
            webview_data_dir.clone(),
            browser_args.clone(),
            label,
        )
    });
    let _ = crate::services::cookie_native::register_native_popup_handler(
        label,
        host.as_ref().map(|h| h.opener()),
    );
    if let Some(m) = manager {
        let mut dirs = vec![m.install_dir(&data_dir)];
        if let Ok(helper) = crate::services::passkey_manager::helper::ensure_written(&data_dir) {
            dirs.push(helper);
        }
        let _ = crate::services::gamepass_extensions::ensure_loaded(label, &webview_data_dir, dirs);
        let rt_ka = rt.clone();
        rt.spawn(async move {
            let _ = trigger_helper(rt_ka, m, true, "gamepass-login").await;
        });
    }

    let rt_poll = rt.clone();
    let poll_sid = session_id.clone();
    rt.spawn(async move {
        for _ in 0..600 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if !native_webview::exists("gamepass-login") {
                crate::services::gamepass_extensions::close_all();
                return;
            }
            match try_finalize_gamepass(&rt_poll, &poll_sid, "", "").await {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => tracing::debug!("GamePass poll: {}", e.message),
            }
        }
        tracing::warn!("GamePass: completion poll timed out after ~5 min");
    });

    if incognito {
        let temp_dir = webview_data_dir;
        rt.spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                if !native_webview::exists("gamepass-login") {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    let _ = std::fs::remove_dir_all(&temp_dir);
                    break;
                }
            }
        });
    }

    tracing::info!("GamePass login window opened");
    Ok(session_id)
}

pub async fn try_finalize_gamepass(
    rt: &AppRuntime,
    session_id: &str,
    account_html: &str,
    js_web_token: &str,
) -> Result<bool, ErrorDto> {
    let ss = rt.state.require_session(session_id).await?;
    let all_cookies = extract_webview2_cookies("gamepass-login").await;

    // Find bfWebToken from the extracted cookies (fall back to the JS value only
    // when it's a real token, not the "cookie_auth" placeholder).
    let real_web_token = all_cookies
        .iter()
        .find(|(name, value, domain, _)| {
            name == "bfWebToken"
                && !value.is_empty()
                && matches!(
                    domain.trim_start_matches('.'),
                    TW_HOST | "games.gamania.com" | "gamania.com"
                )
        })
        .map(|(_, value, _, _)| value.clone())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            if js_web_token != "cookie_auth" && !js_web_token.is_empty() {
                Some(js_web_token.to_string())
            } else {
                None
            }
        });

    let Some(real_web_token) = real_web_token else {
        // Not logged in yet — no token on any origin. Keep waiting.
        return Ok(false);
    };

    // Only the first caller (poll vs JS IPC) that sees the token finalizes.
    if GAMEPASS_DONE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(true);
    }

    tracing::info!(count = all_cookies.len(), "GamePass: finalizing");

    // Inject ALL cookies into the session's reqwest jar
    inject_cookies_into_jar(&ss.cookie_jar, &all_cookies);

    tracing::info!("GamePass: injected all cookies into session's reqwest jar");

    // Step 3: Build session with real bfWebToken
    let session = crate::models::session::Session {
        token: real_web_token,
        expires_at: chrono::Utc::now() + chrono::Duration::hours(6),
        region: crate::models::session::Region::TW,
        account_name: "GamePass".to_string(),
        session_key: None,
        totp_state: None,
    };

    // Step 4: Fetch game accounts via reqwest (now has full cookies)
    let accounts = crate::services::beanfun_service::get_game_accounts(
        &ss.http_client,
        &session,
        &ss.cookie_jar,
    )
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("GamePass: reqwest get_game_accounts failed: {e}, trying webview HTML");
        crate::models::game_account::AccountList {
            accounts: crate::services::beanfun_service::parse_tw_account_list_html(account_html),
            limit_notice: crate::services::beanfun_service::parse_account_limit_notice(
                account_html,
            ),
        }
    });

    tracing::info!("GamePass: got {} accounts", accounts.accounts.len());

    let dto = SessionDto::from_session(&session, session_id);
    *ss.session.write().await = Some(session);
    ss.store_account_list(accounts).await;

    rt.emit(AppEvent::GamePassLoginComplete(dto));

    native_webview::close("gamepass-login");
    crate::services::gamepass_extensions::close_all();

    tracing::info!("=== GamePass finalized (session installed) ===");
    Ok(true)
}

/// Seed a reqwest cookie jar with harvested WebView2 cookies, routing each to
/// the beanfun origin matching its domain.
fn inject_cookies_into_jar(
    jar: &std::sync::Arc<reqwest::cookie::Jar>,
    cookies: &[crate::services::cookie_native::SeedCookie],
) {
    let tw_url: url::Url = format!("https://{TW_HOST}/").parse().unwrap();
    let login_url: url::Url = TW_LOGIN.parse().unwrap();
    let auth_url: url::Url = format!("https://{TW_AUTH_HOST}/").parse().unwrap();
    let openid_url: url::Url = "https://openid.beanfun.com/".parse().unwrap();

    for (name, value, domain, path) in cookies {
        let jar_url = match domain.trim_start_matches('.') {
            "openid.beanfun.com" | "beanfun.com" => &openid_url,
            TW_AUTH_HOST => &auth_url,
            host if Some(host) == login_url.host_str() => &login_url,
            TW_HOST | "games.gamania.com" | "gamania.com" => &tw_url,
            _ => continue,
        };
        let path_str = if path.is_empty() { "/" } else { path.as_str() };
        let cookie_str = format!("{}={}; Domain={}; Path={}", name, value, domain, path_str);
        jar.add_cookie_str(&cookie_str, jar_url);
    }
}

/// Ask MapleLink's helper extension to open `manager`'s vault page, visible
/// (for signing in) or hidden (to keep the manager's service worker alive
/// while GamaPass is open).
///
/// WebView2 refuses to render an extension page the host navigates to, so a
/// hidden loader window on the extension-enabled profile loads the manager
/// and the helper, then navigates to the helper's sentinel URL; the helper
/// opens the page as a popup, which lands in a hosted MapleLink window like
/// any other extension page.
async fn trigger_helper(
    rt: Arc<AppRuntime>,
    manager: crate::services::passkey_manager::Manager,
    hidden: bool,
    owner_label: &str,
) -> Result<(), String> {
    use crate::services::{gamepass_extensions, passkey_manager};

    let data_dir = rt.dirs.data_dir.clone();
    if passkey_manager::status(&data_dir, manager).is_none() {
        return Err(format!("{} is not installed", manager.display_name()));
    }
    let helper_dir = passkey_manager::helper::ensure_written(&data_dir)?;
    let profile = gamepass_extensions::profile_dir(&data_dir);
    let browser_args = crate::services::webview_util::browser_args(&rt.state).await;

    let label = if hidden {
        "gamepass-keepalive-loader"
    } else {
        "gamepass-manager-loader"
    };
    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }

    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title: manager.display_name().to_string(),
        url: "about:blank".to_string(),
        width: 10,
        height: 10,
        resizable: false,
        visible: false,
        incognito: false,
        user_data_folder: Some(profile.clone()),
        browser_args: browser_args.clone(),
        enable_extensions: true,
        ..Default::default()
    })?;

    let host = gamepass_extensions::ExtensionHost::new(profile.clone(), browser_args, owner_label);
    let _ =
        crate::services::cookie_native::register_native_popup_handler(label, Some(host.opener()));
    gamepass_extensions::ensure_loaded(
        label,
        &profile,
        vec![manager.install_dir(&data_dir), helper_dir],
    )?;
    let sentinel = if hidden {
        passkey_manager::helper::keepalive_url(manager)
    } else {
        passkey_manager::helper::sentinel_url(manager)
    };
    native_webview::navigate(label, &sentinel)?;
    let lbl = label.to_string();
    rt.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        native_webview::close(&lbl);
    });
    Ok(())
}

/// Open `manager`'s vault page so the player can sign in or unlock.
pub async fn open_passkey_manager_window(
    rt: Arc<AppRuntime>,
    manager: crate::services::passkey_manager::Manager,
) -> Result<(), String> {
    trigger_helper(rt, manager, false, "").await
}
