//! Login views & authentication flows for [`MapleLinkApp`] in pure GPUI:
//! Normal (HK & TW two-phase reCAPTCHA), QR Code (with live image + polling),
//! TOTP (6-digit), Advance Check VerifyForm, GamaPass OAuth, Classic, and Direct Launch.

use std::time::Duration;

use gpui::{div, img, prelude::*, px, ClipboardItem, Context, SharedString};

use crate::commands::{
    account as acct_cmd, auth as auth_cmd, launcher as launch_cmd, system as sys_cmd,
};
use crate::i18n::{t, tf};
use crate::models::session::{Region, SessionDto};
use crate::runtime::AppEvent;
use crate::services::beanfun_service::QrPollStatus;
use crate::ui::app::MapleLinkApp;
use crate::ui::assets;
use crate::ui::icons;
use crate::ui::state::*;
use crate::ui::theme::Palette;
use crate::ui::widgets;

impl MapleLinkApp {
    pub fn load_saved_accounts_for_region(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        let region_str = match self.config.region {
            Region::TW => "TW".to_string(),
            Region::HK => "HK".to_string(),
        };
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let reg_c = region_str.clone();
            let (list, last) = rt
                .spawn(async move {
                    let list = auth_cmd::get_saved_accounts(Some(reg_c.clone()), &state)
                        .await
                        .unwrap_or_default();
                    let last = auth_cmd::get_last_saved_account(Some(reg_c), &state)
                        .await
                        .ok()
                        .flatten();
                    (list, last)
                })
                .await
                .unwrap_or((vec![], None));

            let _ = this.update(cx, |app, cx| {
                app.saved_accounts = list;
                if let Some(detail) = last {
                    let acct = detail.account.clone();
                    let pwd = detail.password.clone();
                    let rem = detail.remember_password;
                    app.account_input.update(cx, |i, cx| i.set_text(acct, cx));
                    app.password_input.update(cx, |i, cx| i.set_text(pwd, cx));
                    app.remember_password = rem;

                    // One-shot auto-login on startup (disabled in café mode or while mandatory tour/announcement is open)
                    if !app.auto_login_attempted
                        && !app.onboarding_open
                        && !app.announcement_open
                        && app.config.auto_login
                        && !app.config.cafe_mode
                        && !detail.account.is_empty()
                        && !detail.password.is_empty()
                    {
                        app.auto_login_attempted = true;
                        app.submit_normal_login(cx);
                    }
                } else {
                    app.account_input.update(cx, |i, cx| i.set_text("", cx));
                    app.password_input.update(cx, |i, cx| i.set_text("", cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cycle_saved_account(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.saved_accounts.is_empty() {
            return;
        }
        let cur = self.account_input.read(cx).text().trim().to_string();
        let cur_idx = self
            .saved_accounts
            .iter()
            .position(|a| a.account == cur)
            .map(|i| i as isize)
            .unwrap_or(-1);
        let len = self.saved_accounts.len() as isize;
        let next_idx = ((cur_idx + delta).rem_euclid(len)) as usize;
        if let Some(next) = self.saved_accounts.get(next_idx) {
            let acct = next.account.clone();
            self.select_saved_account(acct, cx);
        }
    }

    pub fn select_saved_account(&mut self, account: String, cx: &mut Context<Self>) {
        self.show_saved_dropdown = false;
        let rt = self.rt.clone();
        let region = match self.config.region {
            Region::TW => "TW".to_string(),
            Region::HK => "HK".to_string(),
        };
        self.account_input
            .update(cx, |i, cx| i.set_text(account.clone(), cx));
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let detail = rt
                .spawn(async move {
                    auth_cmd::get_saved_account_detail(account, Some(region), &state)
                        .await
                        .ok()
                        .flatten()
                })
                .await
                .ok()
                .flatten();
            if let Some(d) = detail {
                let _ = this.update(cx, |app, cx| {
                    let pwd = d.password;
                    app.password_input.update(cx, |i, cx| i.set_text(pwd, cx));
                    app.remember_password = d.remember_password;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn run_classic_self_check(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            if let Ok(Ok(chk)) = rt
                .spawn(async move { auth_cmd::classic_self_check(&state).await })
                .await
            {
                let _ = this.update(cx, |app, cx| {
                    app.classic_check = Some(chk);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn submit_normal_login(&mut self, cx: &mut Context<Self>) {
        if self.login_busy {
            return;
        }
        let account = self.account_input.read(cx).text().trim().to_string();
        let password = self.password_input.read(cx).text().to_string();
        let lang = self.config.language.clone();

        if account.is_empty() {
            self.login_error = Some(tf(
                &lang,
                "login.error.required",
                &[("field", &t(&lang, "login.username"))],
            ));
            cx.notify();
            return;
        }
        if password.is_empty() {
            self.login_error = Some(tf(
                &lang,
                "login.error.required",
                &[("field", &t(&lang, "login.password"))],
            ));
            cx.notify();
            return;
        }

        // Classic reuse: if already signed in with this account, launch classic directly
        if self.classic_mode {
            if let Some(existing) = self
                .sessions
                .iter()
                .find(|s| s.session.account_name == account)
            {
                let sid = existing.session_id.clone();
                self.classic_status = ClassicStatus::Launching;
                let rt = self.rt.clone();
                let rt2 = rt.clone();
                rt.spawn(async move {
                    let _ = auth_cmd::open_classic_login(sid, rt2).await;
                });
                cx.notify();
                return;
            }
        }

        self.login_busy = true;
        self.login_error = None;
        let remember = self.remember_password;
        let region = self.config.region.clone();
        let rt = self.rt.clone();

        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let outcome = rt
                .spawn(async move {
                    let state = rt2.state.clone();
                    let sid = auth_cmd::create_session(&state).await.map_err(|e| {
                        (
                            String::new(),
                            account.clone(),
                            password.clone(),
                            remember,
                            e,
                        )
                    })?;

                    if region == Region::TW {
                        // Phase 1: CheckAccountType (with optional reCAPTCHA retry)
                        let mut check_token: Option<String> = None;
                        loop {
                            match auth_cmd::tw_login_check(
                                sid.clone(),
                                account.clone(),
                                check_token.clone(),
                                &state,
                            )
                            .await
                            {
                                Ok(()) => break,
                                Err(e) if e.code == "AUTH_RECAPTCHA_REQUIRED" => {
                                    let tok = await_recaptcha_token(rt2.clone(), "check")
                                        .await
                                        .map_err(|e| {
                                            (
                                                sid.clone(),
                                                account.clone(),
                                                password.clone(),
                                                remember,
                                                e,
                                            )
                                        })?;
                                    check_token = Some(tok);
                                }
                                Err(e) => return Err((sid, account, password, remember, e)),
                            }
                        }
                        // Phase 2: AccountLogin (with optional reCAPTCHA retry)
                        let mut login_token: Option<String> = None;
                        loop {
                            match auth_cmd::tw_login_submit(
                                sid.clone(),
                                password.clone(),
                                login_token.clone(),
                                &state,
                            )
                            .await
                            {
                                Ok(dto) => {
                                    let _ = auth_cmd::save_login_credentials(
                                        account.clone(),
                                        password.clone(),
                                        remember,
                                        &state,
                                    )
                                    .await;
                                    return Ok(dto);
                                }
                                Err(e) if e.code == "AUTH_RECAPTCHA_REQUIRED" => {
                                    let tok = await_recaptcha_token(rt2.clone(), "login")
                                        .await
                                        .map_err(|e| {
                                            (
                                                sid.clone(),
                                                account.clone(),
                                                password.clone(),
                                                remember,
                                                e,
                                            )
                                        })?;
                                    login_token = Some(tok);
                                }
                                Err(e) => return Err((sid, account, password, remember, e)),
                            }
                        }
                    } else {
                        match auth_cmd::login(
                            sid.clone(),
                            account.clone(),
                            password.clone(),
                            None,
                            None,
                            &state,
                        )
                        .await
                        {
                            Ok(dto) => {
                                let _ = auth_cmd::save_login_credentials(
                                    account.clone(),
                                    password.clone(),
                                    remember,
                                    &state,
                                )
                                .await;
                                Ok(dto)
                            }
                            Err(e) => Err((sid, account, password, remember, e)),
                        }
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.login_busy = false;
                app.verify.re_logging = false;
                match outcome {
                    Ok(Ok(dto)) => {
                        app.finish_login(dto, cx);
                    }
                    Ok(Err((sid, acct, pwd, rem, err))) => {
                        if err.code == "AUTH_TOTP_REQUIRED" {
                            app.pending_creds = Some(PendingCredentials {
                                session_id: sid,
                                account: acct,
                                password: pwd,
                                remember: rem,
                            });
                            app.reset_totp_digits();
                            app.login_error = None;
                            app.login_view = LoginView::Totp;
                            app.login_anim_gen = app.login_anim_gen.wrapping_add(1);
                        } else if err.code == "AUTH_ADVANCE_CHECK" {
                            app.pending_creds = Some(PendingCredentials {
                                session_id: sid,
                                account: acct,
                                password: pwd,
                                remember: rem,
                            });
                            app.start_advance_check(err.message, cx);
                        } else {
                            app.pending_creds = None;
                            if err.code != "AUTH_RECAPTCHA_CANCELLED" {
                                app.login_view = LoginView::Normal;
                                app.login_error = Some(app.err_msg(&err));
                            } else if app.login_view == LoginView::Verify {
                                app.login_view = LoginView::Normal;
                            }
                        }
                    }
                    Err(e) => {
                        app.login_view = LoginView::Normal;
                        app.login_error = Some(app.err_text(&e.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn totp_code(&self) -> String {
        self.totp_digits.concat()
    }

    pub fn reset_totp_digits(&mut self) {
        self.totp_digits = std::array::from_fn(|_| String::new());
        self.totp_active_idx = 0;
        self.totp_needs_focus = true;
    }

    fn put_totp_digit(&mut self, digit: char, cx: &mut Context<Self>) {
        if self.login_busy {
            return;
        }
        let idx = self.totp_active_idx.min(5);
        self.totp_digits[idx] = digit.to_string();
        if idx < 5 {
            self.totp_active_idx = idx + 1;
            cx.notify();
        } else if self.totp_auto_submit && self.totp_digits.iter().all(|d| !d.is_empty()) {
            self.submit_totp(cx);
        } else {
            cx.notify();
        }
    }

    pub fn handle_totp_key_down(&mut self, ev: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        if self.login_busy {
            return;
        }
        let ks = &ev.keystroke;
        let key = ks.key.as_str();
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;

        // Paste 6-digit TOTP code (Ctrl+V / Cmd+V)
        if ctrl_or_cmd && key.eq_ignore_ascii_case("v") {
            if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                let cleaned: Vec<char> = clip
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .take(6)
                    .collect();
                if !cleaned.is_empty() {
                    for (i, ch) in cleaned.iter().enumerate() {
                        self.totp_digits[i] = ch.to_string();
                    }
                    self.totp_active_idx = cleaned.len().min(5);
                    if self.totp_auto_submit && self.totp_digits.iter().all(|d| !d.is_empty()) {
                        self.submit_totp(cx);
                    } else {
                        cx.notify();
                    }
                }
            }
            return;
        }

        // Single numeric digit (both top-row and numpad)
        if !ctrl_or_cmd && !ks.modifiers.alt {
            if let Some(ch) = ks
                .key_char
                .as_deref()
                .and_then(|s| s.chars().next())
                .filter(|c| c.is_ascii_digit())
                .or_else(|| {
                    (key.len() == 1)
                        .then(|| key.chars().next())
                        .flatten()
                        .filter(|c| c.is_ascii_digit())
                })
            {
                self.put_totp_digit(ch, cx);
                return;
            }
        }

        match key {
            "left" => {
                if self.totp_active_idx > 0 {
                    self.totp_active_idx -= 1;
                    cx.notify();
                }
            }
            "right" => {
                if self.totp_active_idx < 5 {
                    self.totp_active_idx += 1;
                    cx.notify();
                }
            }
            "backspace" => {
                let idx = self.totp_active_idx.min(5);
                if !self.totp_digits[idx].is_empty() {
                    self.totp_digits[idx].clear();
                } else if idx > 0 {
                    self.totp_active_idx = idx - 1;
                    self.totp_digits[idx - 1].clear();
                }
                cx.notify();
            }
            "delete" => {
                let idx = self.totp_active_idx.min(5);
                self.totp_digits[idx].clear();
                cx.notify();
            }
            "enter" => {
                self.submit_totp(cx);
            }
            _ => {}
        }
    }

    pub fn submit_totp(&mut self, cx: &mut Context<Self>) {
        if self.login_busy {
            return;
        }
        let code = self.totp_code();
        let Some(pending) = self.pending_creds.clone() else {
            return;
        };
        if code.len() != 6 {
            return;
        }
        self.login_busy = true;
        self.login_error = None;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let res = rt
                .spawn(async move {
                    let dto = auth_cmd::totp_verify(pending.session_id, code, &state).await?;
                    let _ = auth_cmd::save_login_credentials(
                        pending.account,
                        pending.password,
                        pending.remember,
                        &state,
                    )
                    .await;
                    Ok::<SessionDto, crate::models::error::ErrorDto>(dto)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.login_busy = false;
                match res {
                    Ok(Ok(dto)) => app.finish_login(dto, cx),
                    Ok(Err(e)) => {
                        app.login_error = Some(app.err_msg(&e));
                        app.reset_totp_digits();
                    }
                    Err(e) => {
                        app.login_error = Some(app.err_text(&e.to_string()));
                        app.reset_totp_digits();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn start_advance_check(&mut self, url: String, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_creds.clone() else {
            return;
        };
        self.login_view = LoginView::Verify;
        // Reset both inputs before fetching so a previous login's captcha code
        // or another account's verification info never lingers. Only the saved
        // phone/email (`verify_info`) is restored below; captcha always starts blank.
        self.verify_auth_input
            .update(cx, |i, cx| i.set_text("", cx));
        self.verify_captcha_input
            .update(cx, |i, cx| i.set_text("", cx));
        self.verify = VerifyUiState {
            url: (!url.is_empty()).then_some(url.clone()),
            loading: true,
            ..Default::default()
        };
        let rt = self.rt.clone();
        let region = match self.config.region {
            Region::TW => "TW".to_string(),
            Region::HK => "HK".to_string(),
        };
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let (saved, res) = rt
                .spawn(async move {
                    let saved =
                        auth_cmd::get_saved_account_detail(pending.account, Some(region), &state)
                            .await
                            .ok()
                            .flatten();
                    let check = auth_cmd::get_advance_check(
                        pending.session_id,
                        (!url.is_empty()).then_some(url),
                        &state,
                    )
                    .await;
                    (saved, check)
                })
                .await
                .unwrap_or((
                    None,
                    Err(crate::models::error::ErrorDto {
                        code: "AUTH_ERR".into(),
                        message: "Advance check failed".into(),
                        category: crate::models::error::ErrorCategory::Authentication,
                        details: None,
                    }),
                ));

            let _ = this.update(cx, |app, cx| {
                app.verify.loading = false;
                if let Some(vi) = saved.and_then(|s| s.verify_info) {
                    app.verify_auth_input.update(cx, |i, cx| i.set_text(vi, cx));
                }
                match res {
                    Ok(st) => {
                        app.verify.captcha_image =
                            assets::decode_data_uri(&st.captcha_image_base64);
                        app.verify.state = Some(st);
                    }
                    Err(e) if e.code == "AUTH_WEB_VERIFICATION" => {
                        app.verify.web_verify_url = e.details.or(Some(e.message));
                    }
                    Err(e) => {
                        app.verify.error = Some(app.err_msg(&e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn submit_verify(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_creds.clone() else {
            return;
        };
        let Some(st) = self.verify.state.clone() else {
            return;
        };
        let auth_info = self.verify_auth_input.read(cx).text().trim().to_string();
        let captcha_code = self.verify_captcha_input.read(cx).text().trim().to_string();
        if auth_info.is_empty() || captcha_code.is_empty() {
            return;
        }
        self.verify.loading = true;
        self.verify.error = None;
        let rt = self.rt.clone();
        let refresh_sid = pending.session_id.clone();
        let refresh_sample = st.samplecaptcha.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let res = rt
                .spawn(async move {
                    auth_cmd::submit_advance_check(
                        pending.session_id.clone(),
                        st.viewstate,
                        st.viewstate_generator,
                        st.event_validation,
                        st.samplecaptcha,
                        st.submit_url,
                        auth_info.clone(),
                        captcha_code,
                        &state,
                    )
                    .await?;
                    let _ = auth_cmd::save_verify_info(pending.account, auth_info, &state).await;
                    Ok::<(), crate::models::error::ErrorDto>(())
                })
                .await;
            let refreshed_captcha = if matches!(res, Ok(Err(_))) {
                let state = rt.state.clone();
                rt.spawn(async move {
                    auth_cmd::refresh_advance_check_captcha(refresh_sid, refresh_sample, &state)
                        .await
                        .ok()
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            let _ = this.update(cx, |app, cx| {
                app.verify.loading = false;
                // Always clear the one-time captcha code after submission.
                app.verify_captcha_input
                    .update(cx, |i, cx| i.set_text("", cx));
                match res {
                    Ok(Ok(())) => {
                        // Stay on VerifyForm and show original reLogging spinner + "登入中..."
                        app.verify.re_logging = true;
                        app.submit_normal_login(cx);
                    }
                    Ok(Err(e)) => {
                        app.verify.error = Some(app.err_msg(&e));
                        if let Some(uri) = refreshed_captcha {
                            app.verify.captcha_image = assets::decode_data_uri(&uri);
                        }
                    }
                    Err(e) => app.verify.error = Some(app.err_text(&e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn start_qr_login(&mut self, cx: &mut Context<Self>) {
        self.login_view = LoginView::Qr;
        self.qr = QrUiState {
            status: "loading".to_string(),
            remaining_secs: 180,
            enlarged: self.qr.enlarged,
            ..Default::default()
        };
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let res = rt
                .spawn(async move {
                    let sid = auth_cmd::create_session(&state).await?;
                    let qr = auth_cmd::qr_login_start(sid.clone(), &state).await?;
                    let img = if qr.qr_image_url.starts_with("data:") {
                        assets::decode_data_uri(&qr.qr_image_url)
                    } else {
                        let bytes = match state.http_client.get(&qr.qr_image_url).send().await {
                            Ok(r) => r.bytes().await.ok(),
                            Err(_) => None,
                        };
                        bytes.and_then(|b| assets::image_from_data_uri_or_bytes(&b))
                    };
                    Ok::<
                        (
                            String,
                            crate::services::beanfun_service::QrCodeData,
                            Option<std::sync::Arc<gpui::Image>>,
                        ),
                        crate::models::error::ErrorDto,
                    >((sid, qr, img))
                })
                .await;

            match res {
                Ok(Ok((sid, data, img))) => {
                    let skey = data.session_key.clone();
                    let vtok = data.verification_token.clone();
                    let _ = this.update(cx, |app, cx| {
                        app.qr.session_id = Some(sid.clone());
                        app.qr.data = Some(data);
                        app.qr.image = img;
                        app.qr.status = "pending".to_string();
                        app.qr.remaining_secs = 180;
                        cx.notify();
                    });

                    // Poll every 2s until confirmed/expired or view leaves QR
                    let mut errs = 0u32;
                    loop {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let keep_going = this
                            .update(cx, |app, cx| {
                                if app.login_view != LoginView::Qr
                                    || app.page != Page::Login
                                    || app.qr.session_id.as_deref() != Some(sid.as_str())
                                {
                                    return false;
                                }
                                app.qr.remaining_secs = (app.qr.remaining_secs - 2).max(0);
                                if app.qr.remaining_secs == 0 {
                                    app.qr.status = "expired".to_string();
                                    cx.notify();
                                    return false;
                                }
                                cx.notify();
                                true
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }

                        let rt_p = this.read_with(cx, |a, _| a.rt.clone()).ok();
                        let Some(rt_p) = rt_p else { break };
                        let st_p = rt_p.state.clone();
                        let (s_c, k_c, v_c) = (sid.clone(), skey.clone(), vtok.clone());
                        let poll = rt_p
                            .spawn(
                                async move { auth_cmd::qr_login_poll(s_c, k_c, v_c, &st_p).await },
                            )
                            .await;
                        match poll {
                            Ok(Ok(r)) => {
                                errs = 0;
                                match r.status {
                                    QrPollStatus::Confirmed => {
                                        if let Some(sess) = r.session {
                                            let dto = SessionDto::from_session(&sess, &sid);
                                            let _ = this.update(cx, |app, cx| {
                                                app.finish_login(dto, cx);
                                            });
                                        }
                                        break;
                                    }
                                    QrPollStatus::Expired => {
                                        let _ = this.update(cx, |app, cx| {
                                            app.qr.status = "expired".to_string();
                                            cx.notify();
                                        });
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {
                                errs += 1;
                                if errs >= 5 {
                                    let _ = this.update(cx, |app, cx| {
                                        app.qr.status = "error".to_string();
                                        cx.notify();
                                    });
                                    break;
                                }
                            }
                        }
                    }
                }
                Ok(Err(e)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.qr.status = "error".to_string();
                        app.qr.error = Some(app.err_msg(&e));
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.qr.status = "error".to_string();
                        app.qr.error = Some(app.err_text(&e.to_string()));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub fn clear_transient_login_secrets(&mut self, cx: &mut Context<Self>) {
        self.pending_creds = None;
        self.show_password = false;
        self.totp_digits = std::array::from_fn(|_| String::new());
        self.totp_active_idx = 0;
        self.password_input.update(cx, |i, cx| i.set_text("", cx));
        self.verify_auth_input
            .update(cx, |i, cx| i.set_text("", cx));
        self.verify_captcha_input
            .update(cx, |i, cx| i.set_text("", cx));
    }

    pub fn finish_login(&mut self, session: SessionDto, cx: &mut Context<Self>) {
        let sid = session.session_id.clone();
        self.clear_transient_login_secrets(cx);
        self.adding_session = false;
        self.login_error = None;
        if self.login_view != LoginView::Qr {
            self.login_view = LoginView::Normal;
        }
        self.sessions.retain(|s| s.session_id != sid);
        self.sessions.push(SessionTabData {
            session_id: sid.clone(),
            session: session.clone(),
            game_accounts: vec![],
            remain_point: 0,
            account_limit_notice: String::new(),
            account_limit_max: 0,
        });
        self.active_session_id = Some(sid.clone());
        self.accounts_loading = true;
        if self.classic_mode {
            self.classic_status = ClassicStatus::Launching;
        }
        self.page = Page::Main;

        let rt = self.rt.clone();
        let classic = self.classic_mode;
        let auto_launch = self.config.auto_launch_game;
        let trad = self.config.traditional_login;
        let sid_c = sid.clone();

        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let rt_c = rt.clone();
            let (accounts, points, limit) = rt
                .spawn(async move {
                    let mut accts = acct_cmd::get_game_accounts(sid_c.clone(), &state)
                        .await
                        .unwrap_or_default();
                    if accts.is_empty() {
                        accts = acct_cmd::refresh_accounts(sid_c.clone(), &state)
                            .await
                            .unwrap_or_default();
                    }
                    let pts = acct_cmd::get_remain_point(sid_c.clone(), &state)
                        .await
                        .unwrap_or(0);
                    let lim = acct_cmd::get_account_limit(sid_c.clone(), &state)
                        .await
                        .ok();
                    if classic {
                        let _ = auth_cmd::open_classic_login(sid_c.clone(), rt_c.clone()).await;
                    } else if auto_launch {
                        if trad {
                            let _ = launch_cmd::launch_game_direct(None, rt_c.clone()).await;
                        } else if let Some(first) = accts.first() {
                            let _ = launch_cmd::launch_game(
                                rt_c.clone(),
                                sid_c.clone(),
                                first.id.clone(),
                                None,
                            )
                            .await;
                        }
                    }
                    (accts, pts, lim)
                })
                .await
                .unwrap_or((vec![], 0, None));

            let _ = this.update(cx, |app, cx| {
                app.accounts_loading = false;
                if let Some(tab) = app.sessions.iter_mut().find(|s| s.session_id == sid) {
                    tab.game_accounts = accounts.clone();
                    tab.remain_point = points;
                    if let Some(l) = limit {
                        tab.account_limit_notice = l.notice;
                        tab.account_limit_max = l.limit.unwrap_or(0) as i32;
                    }
                }
                app.selected_account_id = accounts.first().map(|a| a.id.clone());
                if accounts.is_empty() {
                    let msg = t(&app.config.language, "login.accounts_load_failed");
                    app.push_toast(msg, ToastKind::Error, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn do_direct_launch(&mut self, cx: &mut Context<Self>) {
        if self.launching {
            return;
        }
        self.launching = true;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(async move { launch_cmd::launch_game_direct(None, rt2).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.launching = false;
                match res {
                    Ok(Ok(pid)) if pid > 0 => {
                        app.game_pid = Some(pid);
                        app.game_running = true;
                    }
                    Ok(Err(e)) => {
                        let msg = app.err_msg(&e);
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                    Err(e) => {
                        let msg = app.err_text(&e.to_string());
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn render_login_page(
        &self,
        p: &Palette,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = &self.config.language;
        let compact = self.config.compact_ui;

        let allow_scroll = matches!(self.login_view, LoginView::Verify);

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("login-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .when(allow_scroll, |d| d.overflow_y_scroll())
                    .when(!allow_scroll, |d| d.overflow_hidden())
                    .px(px(28.0))
                    .py(px(if compact { 6.0 } else { 10.0 }))
                    .child(crate::ui::anim::fade_slide_in(
                        div().flex().flex_col().w_full().items_center().child(
                            match self.login_view {
                                LoginView::Normal => {
                                    self.render_normal_login(p, cx).into_any_element()
                                }
                                LoginView::Qr => self.render_qr_login(p, cx).into_any_element(),
                                LoginView::Totp => {
                                    self.render_totp_form(p, window, cx).into_any_element()
                                }
                                LoginView::Verify => {
                                    self.render_verify_form(p, cx).into_any_element()
                                }
                                LoginView::GamePass => {
                                    self.render_gamepass_waiting(p, cx).into_any_element()
                                }
                            },
                        ),
                        ("login-view-anim", self.login_anim_gen),
                        160,
                        5.0,
                    )),
            )
            .child(self.render_status_bar(p, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .pb(px(8.0))
                    .gap(px(3.0))
                    .when(!self.classic_mode, |d| {
                        d.child(
                            div()
                                .id("login-direct-launch")
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(12.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .text_size(px(11.0))
                                .text_color(p.text_dim)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.refresh_game_running_now() {
                                        this.pending_launch_id = Some("__direct__".into());
                                        this.show_relaunch_confirm = true;
                                        cx.notify();
                                    } else {
                                        this.do_direct_launch(cx);
                                    }
                                }))
                                .child(icons::icon("play", 9.0).text_color(p.text_dim))
                                .child(t(lang, "login.launch_game_direct")),
                        )
                        .when(
                            self.game_running || self.game_pid.is_some(),
                            |d| {
                                d.child(div().text_size(px(10.5)).text_color(p.accent).child(
                                    format!(
                                        "{}{}",
                                        t(lang, "launcher.running"),
                                        self.game_pid
                                            .map(|pid| format!(" (PID: {pid})"))
                                            .unwrap_or_default()
                                    ),
                                ))
                            },
                        )
                    })
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(p.text_faint)
                            .child(format!("MapleLink v{}", self.app_version)),
                    ),
            )
    }

    fn render_normal_login(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let compact = self.config.compact_ui;
        let is_tw = self.config.region == Region::TW;
        let ngm_ready = self
            .classic_check
            .as_ref()
            .is_some_and(|c| c.ngm_registered && c.ngm_exe_exists);

        let is_empty_creds = self.account_input.read(cx).text().trim().is_empty()
            || self.password_input.read(cx).text().trim().is_empty();

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(if compact { 8.0 } else { 12.0 }))
            // Logo header — clean transparent leaf PNG (no blurry square shadow!)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .mb(px(if compact { 2.0 } else { 6.0 }))
                    .gap(px(if compact { 5.0 } else { 8.0 }))
                    .child(
                        img(assets::app_logo())
                            .w(px(if compact { 38.0 } else { 44.0 }))
                            .h(px(if compact { 38.0 } else { 44.0 }))
                            .rounded(px(10.0)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.text_dim)
                            .child("M A P L E L I N K"),
                    ),
            )
            // Classic notices
            .when(self.classic_mode, |d| {
                d.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .p(px(9.0))
                        .rounded(px(8.0))
                        .bg(p.surface)
                        .text_size(px(11.0))
                        .text_color(p.text_dim)
                        .child(icons::icon("info", 13.0).text_color(p.text_dim))
                        .child(div().flex_1().min_w_0().child(t(lang, "login.classic_no_cn"))),
                )
                .child(
                    div()
                        .id("classic-ready-bar")
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(11.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(if ngm_ready { p.accent_soft } else { p.danger_soft })
                        .border_1()
                        .border_color(if ngm_ready { p.accent_border } else { p.danger })
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_classic_check_modal = true;
                            this.run_classic_self_check(cx);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(if ngm_ready { p.success } else { p.danger })
                                .child(if self.classic_check.is_none() {
                                    t(lang, "login.classic_checking")
                                } else if ngm_ready {
                                    format!("✓ {}", t(lang, "login.classic_ready"))
                                } else {
                                    t(lang, "login.classic_ngm_missing_short")
                                }),
                        )
                        .child(div().text_size(px(11.0)).text_color(p.text_faint).child("›")),
                )
            })
            // Account field with uppercase label & integrated inside-right chevron + floating dropdown
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text_dim)
                            .child(t(lang, "login.username")),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                                if !this.saved_accounts.is_empty() {
                                    let dy: f32 = ev.delta.pixel_delta(px(20.0)).y.into();
                                    if dy < 0.0 {
                                        this.cycle_saved_account(1, cx);
                                    } else if dy > 0.0 {
                                        this.cycle_saved_account(-1, cx);
                                    }
                                }
                            }))
                            .child(self.account_input.clone())
                            .when(!self.saved_accounts.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("saved-acct-toggle")
                                        .absolute()
                                        .top(px(6.0))
                                        .right(px(6.0))
                                        .w(px(26.0))
                                        .h(px(26.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_saved_dropdown = !this.show_saved_dropdown;
                                            if this.show_saved_dropdown {
                                                this.popup_anim_gen =
                                                    this.popup_anim_gen.wrapping_add(1);
                                            }
                                            cx.notify();
                                        }))
                                        .child(
                                            icons::icon(
                                                if self.show_saved_dropdown {
                                                    "chevron-up"
                                                } else {
                                                    "chevron-down"
                                                },
                                                12.0,
                                            )
                                            .text_color(p.text_dim),
                                        ),
                                )
                            }),
                    )
                    .when(self.show_saved_dropdown && !self.saved_accounts.is_empty(), |d| {
                        d.child(
                            gpui::deferred(
                                div()
                                    .absolute()
                                    .top(px(62.0))
                                    .left_0()
                                    .right_0()
                                    .child(crate::ui::anim::popup_enter(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .py(px(4.0))
                                            .rounded(px(10.0))
                                            .bg(p.tb_card)
                                            .border_1()
                                            .border_color(p.tb_border)
                                            .shadow(vec![gpui::BoxShadow {
                                                color: gpui::rgba(0x00000075).into(),
                                                offset: gpui::point(px(0.0), px(8.0)),
                                                blur_radius: px(24.0),
                                                spread_radius: px(0.0),
                                                inset: false,
                                            }])
                                            .overflow_hidden()
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .children(self.saved_accounts.iter().enumerate().map(|(i, acc)| {
                                                let a_sel = acc.account.clone();
                                                let a_del = acc.account.clone();
                                                let reg_del = acc.region.clone();
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .px(px(12.0))
                                                    .py(px(7.0))
                                                    .hover(|s| s.bg(p.surface_hover))
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!("sa-pick-{i}")))
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_size(px(12.0))
                                                            .text_color(p.text)
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.select_saved_account(a_sel.clone(), cx);
                                                            }))
                                                            .child(acc.account.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!("sa-del-{i}")))
                                                            .p(px(4.0))
                                                            .rounded(px(4.0))
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(p.danger_soft))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                let rt = this.rt.clone();
                                                                let a = a_del.clone();
                                                                let r = reg_del.clone();
                                                                cx.spawn(async move |this, cx| {
                                                                    let state = rt.state.clone();
                                                                    let _ = rt
                                                                        .spawn(async move {
                                                                            auth_cmd::delete_saved_account(
                                                                                a,
                                                                                Some(r),
                                                                                &state,
                                                                            )
                                                                            .await
                                                                        })
                                                                        .await;
                                                                    let _ = this.update(cx, |app, cx| {
                                                                        app.load_saved_accounts_for_region(cx);
                                                                    });
                                                                })
                                                                .detach();
                                                            }))
                                                            .child(icons::icon("close", 10.0).text_color(p.text_faint)),
                                                    )
                                            })),
                                        ("saved-acct-dd", self.popup_anim_gen),
                                    )),
                            )
                            .with_priority(10),
                        )
                    }),
            )
            // Password field with label & integrated inside-right eye SVG (`PasswordInput.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text_dim)
                            .child(t(lang, "login.password")),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .child(self.password_input.clone())
                            .child(
                                div()
                                    .id("pwd-eye")
                                    .absolute()
                                    .top(px(6.0))
                                    .right(px(6.0))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_password = !this.show_password;
                                        let masked = !this.show_password;
                                        this.password_input
                                            .update(cx, |i, cx| i.set_masked(masked, cx));
                                        cx.notify();
                                    }))
                                    .child(
                                        icons::icon(
                                            if self.show_password { "eye-off" } else { "eye" },
                                            15.0,
                                        )
                                        .text_color(if self.show_password {
                                            p.accent
                                        } else {
                                            p.text_faint
                                        }),
                                    ),
                            ),
                    ),
            )
            // Remember / Auto-login / Forgot password (amber accent link!)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                widgets::checkbox(
                                    "chk-remember",
                                    t(lang, "login.remember"),
                                    !self.config.cafe_mode && self.remember_password,
                                    p,
                                )
                                .when(self.config.cafe_mode, |d| d.opacity(0.45))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.config.cafe_mode {
                                        this.remember_password = false;
                                        return;
                                    }
                                    this.remember_password = !this.remember_password;
                                    cx.notify();
                                })),
                            )
                            .child(
                                widgets::checkbox(
                                    "chk-autologin",
                                    t(lang, "login.auto_login"),
                                    self.config.auto_login,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = !this.config.auto_login;
                                    this.config.auto_login = next;
                                    this.set_config_field(
                                        "autoLogin",
                                        if next { "true" } else { "false" },
                                        cx,
                                    );
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-forgot")
                            .text_size(px(12.0))
                            .text_color(p.accent)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.75))
                            .on_click(cx.listener(|this, _, _, _| {
                                let url = if this.config.region == Region::TW {
                                    "https://tw.beanfun.com/member/forgot_pwd.aspx"
                                } else {
                                    "https://bfweb.hk.beanfun.com/member/forgot_pwd.aspx"
                                };
                                let rt = this.rt.clone();
                                let rt2 = rt.clone();
                                let title = t(&this.config.language, "login.forgot");
                                rt.spawn(async move {
                                    let _ = sys_cmd::open_web_popup(
                                        url.to_string(),
                                        title,
                                        rt2,
                                    )
                                    .await;
                                });
                            }))
                            .child(t(lang, "login.forgot")),
                    ),
            )
            // Café mode 2-line card matching original NormalLoginForm.tsx
            .child(
                div()
                    .id("chk-cafe-card")
                    .flex()
                    .items_start()
                    .gap(px(9.0))
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(8.0))
                    .cursor_pointer()
                    .bg(if self.config.cafe_mode || self.onboarding_spotlight() == Some("cafe") {
                        p.accent_soft
                    } else {
                        p.surface
                    })
                    .when(self.onboarding_spotlight() == Some("cafe"), |d| {
                        d.border_2()
                            .border_color(p.accent)
                            .shadow(p.accent_shadow(18.0, 0.0))
                    })
                    .when(self.onboarding_spotlight() != Some("cafe"), |d| {
                        d.border_1().border_color(if self.config.cafe_mode {
                            p.accent_border
                        } else {
                            p.border
                        })
                    })
                    .hover(|s| s.border_color(p.accent_border))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.config.cafe_mode {
                            this.config.cafe_mode = false;
                            this.set_config_field("cafeMode", "false", cx);
                        } else {
                            this.show_cafe_confirm = true;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .mt(px(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(14.0))
                            .h(px(14.0))
                            .flex_shrink_0()
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(if self.config.cafe_mode { p.accent } else { p.border })
                            .bg(if self.config.cafe_mode { p.accent } else { p.surface })
                            .when(self.config.cafe_mode, |d| {
                                d.child(icons::icon("check", 10.0).text_color(p.on_accent))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(icons::icon("monitor", 13.0).text_color(p.text_dim))
                                    .child(t(lang, "login.cafe_mode")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.text_dim)
                                    .child(t(lang, "login.cafe_mode_hint")),
                            ),
                    ),
            )
            // Error text
            .when_some(self.login_error.clone(), |d, err| {
                d.child(div().text_size(px(12.0)).text_color(p.danger).child(err))
            })
            // Actions row: Gradient+Glow Submit + exact 42×42 SVG buttons (QR / GamaPass / WebLaunch)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.onboarding_spotlight() == Some("login"), |d| {
                        d.p(px(5.0))
                            .rounded(px(11.0))
                            .bg(p.accent_soft)
                            .border_2()
                            .border_color(p.accent)
                            .shadow(p.accent_shadow(16.0, 0.0))
                    })
                    .child(
                        div()
                            .id("btn-login-submit")
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .h(px(42.0))
                            .px(px(14.0))
                            .rounded(px(8.0))
                            .bg(p.accent_gradient())
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.on_accent)
                            .when(!(self.login_busy || is_empty_creds), |d| {
                                d.shadow(p.accent_shadow(12.0, 2.0))
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.92))
                                    .active(|s| s.opacity(0.84))
                            })
                            .when(self.login_busy || is_empty_creds, |d| d.opacity(0.4))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_normal_login(cx);
                            }))
                            .child(if self.login_busy {
                                t(lang, "login.logging_in")
                            } else if self.classic_mode {
                                t(lang, "login.classic_hk_login")
                            } else {
                                t(lang, "login.submit")
                            }),
                    )
                    .when(is_tw && !self.classic_mode, |d| {
                        d.child(
                            div()
                                .id("btn-qr")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(42.0))
                                .h(px(42.0))
                                .flex_shrink_0()
                                .rounded(px(8.0))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.border)
                                .cursor_pointer()
                                .hover(|s| s.border_color(p.accent).bg(p.surface_hover))
                                .active(|s| s.opacity(0.8))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_qr_login(cx);
                                    this.sync_window_size(window);
                                }))
                                .child(icons::icon("qr", 18.0).text_color(p.text_dim)),
                        )
                        .child(
                            div()
                                .id("btn-gp")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(42.0))
                                .h(px(42.0))
                                .flex_shrink_0()
                                .rounded(px(8.0))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.border)
                                .cursor_pointer()
                                .hover(|s| s.border_color(p.accent).bg(p.surface_hover))
                                .active(|s| s.opacity(0.8))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.login_view = LoginView::GamePass;
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let rt2 = rt.clone();
                                        let r = rt
                                            .spawn(async move {
                                                auth_cmd::open_gamepass_login(rt2).await
                                            })
                                            .await;
                                        if let Ok(Err(e)) = r {
                                            let _ = this.update(cx, |app, cx| {
                                                app.login_view = LoginView::Normal;
                                                let msg = app.err_msg(&e);
                                                app.push_toast(msg, ToastKind::Error, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                    cx.notify();
                                }))
                                .child(icons::icon("gamapass", 18.0).text_color(p.text_dim)),
                        )
                        .child(
                            div()
                                .id("btn-weblaunch")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(42.0))
                                .h(px(42.0))
                                .flex_shrink_0()
                                .rounded(px(8.0))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.border)
                                .cursor_pointer()
                                .hover(|s| s.border_color(p.accent).bg(p.surface_hover))
                                .active(|s| s.opacity(0.8))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.navigate(Page::WebLaunch, window, cx);
                                }))
                                .child(icons::icon("globe", 18.0).text_color(p.text_dim)),
                        )
                    }),
            )
            // Classic TW GamaPass button
            .when(self.classic_mode, |d| {
                d.child(
                    widgets::secondary_btn(
                        "btn-classic-gp",
                        t(lang, "login.classic_gamepass"),
                        p,
                    )
                    .w_full()
                    .h(px(34.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.classic_status = ClassicStatus::Launching;
                        let rt = this.rt.clone();
                        let rt2 = rt.clone();
                        rt.spawn(async move {
                            let _ = auth_cmd::open_classic_login(String::new(), rt2).await;
                        });
                        cx.notify();
                    })),
                )
            })
            // Back to accounts button (when adding a second session)
            .when(self.adding_session, |d| {
                d.child(
                    widgets::secondary_btn(
                        "btn-back-accts",
                        t(lang, "login.back_to_accounts"),
                        p,
                    )
                    .w_full()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.adding_session = false;
                        this.navigate(Page::Main, window, cx);
                    })),
                )
            })
    }

    fn render_qr_login(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let qr_px = if self.qr.enlarged {
            340.0
        } else if self.config.compact_ui {
            150.0
        } else {
            196.0
        };
        let mins = self.qr.remaining_secs / 60;
        let secs = self.qr.remaining_secs % 60;

        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(t(lang, "login.qr.title")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.text_dim)
                    .child(t(lang, "login.qr.instruction")),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(qr_px + 16.0))
                    .h(px(qr_px + 16.0))
                    .rounded(px(12.0))
                    .bg(gpui::rgb(0xffffff))
                    .child(if self.qr.status == "loading" {
                        crate::ui::anim::spinner("qr-load-spin", 26.0, p.accent)
                    } else if let Some(im) = self.qr.image.clone() {
                        div()
                            .when(self.qr.status == "expired", |d| d.opacity(0.22))
                            .child(img(im).w(px(qr_px)).h(px(qr_px)))
                            .into_any_element()
                    } else {
                        div()
                            .text_size(px(12.0))
                            .text_color(gpui::rgb(0x555555))
                            .child("—")
                            .into_any_element()
                    })
                    .when(self.qr.status == "expired", |d| {
                        d.child(
                            div()
                                .id("qr-expired-overlay")
                                .absolute()
                                .inset_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(6.0))
                                .rounded(px(12.0))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_qr_login(cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(44.0))
                                        .h(px(44.0))
                                        .rounded(px(99.0))
                                        .bg(p.accent)
                                        .shadow_md()
                                        .child(
                                            icons::icon("refresh", 22.0).text_color(p.on_accent),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(gpui::rgb(0x444444))
                                        .child(t(lang, "login.qr.expired_short")),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(
                        widgets::row_button(
                            "qr-refresh",
                            t(lang, "login.qr.refresh"),
                            false,
                            false,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_qr_login(cx);
                        })),
                    )
                    .child(
                        widgets::row_button(
                            "qr-enlarge",
                            if self.qr.enlarged {
                                t(lang, "login.qr.shrink")
                            } else {
                                t(lang, "login.qr.enlarge")
                            },
                            false,
                            false,
                            p,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.qr.enlarged = !this.qr.enlarged;
                            this.sync_window_size(window);
                            cx.notify();
                        })),
                    )
                    .when_some(
                        self.qr
                            .data
                            .as_ref()
                            .filter(|d| !d.deeplink.is_empty())
                            .map(|d| d.deeplink.clone()),
                        |d, link| {
                            d.child(
                                widgets::row_button(
                                    "qr-copy-link",
                                    t(lang, "login.qr.copy_deeplink"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            link.clone(),
                                        ));
                                        let msg = t(&this.config.language, "common.copied");
                                        this.push_toast(msg, ToastKind::Success, cx);
                                    },
                                )),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(
                        if self.qr.status == "expired" || self.qr.status == "error" {
                            p.danger
                        } else {
                            p.text_dim
                        },
                    )
                    .child(match self.qr.status.as_str() {
                        "expired" => t(lang, "login.qr.expired"),
                        "error" => self
                            .qr
                            .error
                            .clone()
                            .unwrap_or_else(|| "QR error".to_string()),
                        _ => format!("{} · {mins}:{secs:02}", t(lang, "login.qr.waiting")),
                    }),
            )
            .child(
                widgets::secondary_btn("qr-back", t(lang, "login.back_normal"), p)
                    .w_full()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.login_view = LoginView::Normal;
                        this.qr.enlarged = false;
                        this.sync_window_size(window);
                        cx.notify();
                    })),
            )
    }

    fn render_totp_form(
        &self,
        p: &Palette,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let is_focused = self.totp_focus.is_focused(window);
        let code_ready = self.totp_digits.iter().all(|d| !d.is_empty());
        let submit_disabled = self.login_busy || !code_ready;

        div()
            .id("totp-form-root")
            .track_focus(&self.totp_focus)
            .on_key_down(cx.listener(|this, ev, _, cx| {
                this.handle_totp_key_down(ev, cx);
            }))
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            // Branding (matches original TotpForm.tsx: 40×40 icon + tracked title + dim subtitle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .mb(px(24.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(40.0))
                            .h(px(40.0))
                            .mb(px(10.0))
                            .rounded(px(10.0))
                            .bg(p.accent_soft)
                            .border_1()
                            .border_color(p.accent_border)
                            .child(icons::icon("lock", 20.0).text_color(p.accent)),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text_dim)
                            .child(t(lang, "login.totp.title").to_uppercase()),
                    )
                    .child(
                        div()
                            .mt(px(6.0))
                            .text_size(px(12.0))
                            .text_color(p.text_faint)
                            .child(t(lang, "login.totp.instruction")),
                    ),
            )
            // 6 individual 40×48 digit boxes split 3 — 3
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .mb(px(20.0))
                    .children((0..6).flat_map(|i| {
                        let digit = self.totp_digits[i].clone();
                        let active = is_focused && self.totp_active_idx == i;
                        let filled = !digit.is_empty();
                        let mut elems: Vec<gpui::AnyElement> = Vec::with_capacity(2);
                        if i == 3 {
                            elems.push(
                                div()
                                    .mx(px(2.0))
                                    .w(px(8.0))
                                    .h(px(2.0))
                                    .rounded(px(2.0))
                                    .bg(p.text_faint)
                                    .into_any_element(),
                            );
                        }
                        elems.push(
                            div()
                                .id(("totp-digit", i))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(40.0))
                                .h(px(48.0))
                                .rounded(px(10.0))
                                .border(px(1.5))
                                .border_color(if active {
                                    p.accent
                                } else if filled {
                                    p.accent_border
                                } else {
                                    p.border
                                })
                                .bg(if active { p.surface_hover } else { p.surface })
                                .font_family("Consolas")
                                .text_size(px(22.0))
                                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                .text_color(p.accent)
                                .cursor_text()
                                .when(self.login_busy, |d| d.opacity(0.5))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        this.totp_active_idx = i;
                                        window.focus(&this.totp_focus, cx);
                                        cx.notify();
                                    }),
                                )
                                .child(if filled {
                                    div().child(digit).into_any_element()
                                } else if active {
                                    div()
                                        .w(px(1.5))
                                        .h(px(20.0))
                                        .rounded(px(1.0))
                                        .bg(p.accent)
                                        .into_any_element()
                                } else {
                                    div().into_any_element()
                                })
                                .into_any_element(),
                        );
                        elems
                    })),
            )
            // Error text
            .when_some(self.login_error.clone(), |d, e| {
                d.child(
                    div()
                        .mb(px(12.0))
                        .text_size(px(12.0))
                        .text_color(p.danger)
                        .child(e),
                )
            })
            // Auto-submit toggle
            .child(
                div().mb(px(16.0)).child(
                    widgets::checkbox(
                        "totp-auto",
                        t(lang, "login.totp.auto_submit"),
                        self.totp_auto_submit,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.totp_auto_submit = !this.totp_auto_submit;
                        cx.notify();
                    })),
                ),
            )
            // Verify button (full-width gradient with spinner)
            .child(
                div()
                    .id("totp-submit")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .w_full()
                    .h(px(40.0))
                    .px(px(20.0))
                    .rounded(px(8.0))
                    .bg(p.accent_gradient())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.on_accent)
                    .when(!submit_disabled, |d| {
                        d.shadow(p.accent_shadow(12.0, 2.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(0.84))
                    })
                    .when(submit_disabled, |d| d.opacity(0.4))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.login_busy && this.totp_digits.iter().all(|d| !d.is_empty()) {
                            this.submit_totp(cx);
                        }
                    }))
                    .child(if self.login_busy {
                        t(lang, "login.totp.verifying")
                    } else {
                        t(lang, "login.totp.submit")
                    }),
            )
            // Back button (full-width outlined, mt-2.5 = 10px)
            .child(
                div()
                    .id("totp-back")
                    .mt(px(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(36.0))
                    .px(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.text_dim)
                    .cursor_pointer()
                    .hover(|s| s.border_color(p.accent).text_color(p.accent))
                    .active(|s| s.opacity(0.8))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pending_creds = None;
                        this.totp_digits = std::array::from_fn(|_| String::new());
                        this.totp_active_idx = 0;
                        this.login_view = LoginView::Normal;
                        this.login_error = None;
                        this.login_anim_gen = this.login_anim_gen.wrapping_add(1);
                        cx.notify();
                    }))
                    .child(t(lang, "login.back_normal")),
            )
    }

    fn render_verify_form(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;

        // Re-logging in after verification (exact original VerifyForm.tsx L180-187)
        if self.verify.re_logging {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .w_full()
                .py(px(48.0))
                .gap(px(16.0))
                .child(crate::ui::anim::spinner(
                    "verify-relog-spin",
                    24.0,
                    p.accent,
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "login.logging_in")),
                );
        }

        // Initial AdvanceCheck fetch loading (exact original VerifyForm.tsx L171-177)
        if self.verify.loading
            && self.verify.state.is_none()
            && self.verify.web_verify_url.is_none()
        {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .w_full()
                .py(px(32.0))
                .gap(px(16.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "app.loading")),
                );
        }

        // Web-redirect verification
        if let Some(url) = self.verify.web_verify_url.clone() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .w_full()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(36.0))
                        .h(px(36.0))
                        .rounded(px(10.0))
                        .bg(p.accent_soft)
                        .border_1()
                        .border_color(p.accent_border)
                        .child(icons::icon("lock", 18.0).text_color(p.accent)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_dim)
                        .child(t(lang, "login.verify.title").to_uppercase()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "login.verify.web_required")),
                )
                .child(
                    div()
                        .id("ver-open-web")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(40.0))
                        .rounded(px(8.0))
                        .bg(p.accent_gradient())
                        .shadow(p.accent_shadow(12.0, 2.0))
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.on_accent)
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.92))
                        .on_click(move |_, _, _| {
                            let _ = sys_cmd::open_external(&url);
                        })
                        .child(t(lang, "login.verify.open_browser")),
                )
                .child(
                    div()
                        .id("ver-web-back")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(36.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_dim)
                        .cursor_pointer()
                        .hover(|s| s.border_color(p.accent).text_color(p.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending_creds = None;
                            this.verify_auth_input
                                .update(cx, |i, cx| i.set_text("", cx));
                            this.login_view = LoginView::Normal;
                            cx.notify();
                        }))
                        .child(t(lang, "login.back_normal")),
                );
        }

        // Parse auth_hint into label + masked value (matches VerifyForm.tsx L218-232)
        let (hint_label, hint_value) = self
            .verify
            .state
            .as_ref()
            .map(|st| {
                let mut lines = st.auth_hint.split('\n');
                (
                    lines.next().unwrap_or("").to_string(),
                    lines.next().unwrap_or("").to_string(),
                )
            })
            .unwrap_or_default();

        let can_submit = !self.verify.loading
            && !self.verify_auth_input.read(cx).text().trim().is_empty()
            && !self.verify_captcha_input.read(cx).text().trim().is_empty();

        div()
            .flex()
            .flex_col()
            .w_full()
            // Auth hint card
            .when(!hint_label.is_empty() || !hint_value.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .mb(px(12.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(p.accent_soft)
                        .when(!hint_label.is_empty(), |c| {
                            c.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.text_dim)
                                    .child(hint_label.clone()),
                            )
                        })
                        .when(!hint_value.is_empty(), |c| {
                            c.child(
                                div()
                                    .mt(px(2.0))
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(hint_value.clone()),
                            )
                        }),
                )
            })
            // Auth info input
            .child(div().mb(px(8.0)).child(self.verify_auth_input.clone()))
            // Captcha code input
            .child(div().mb(px(8.0)).child(self.verify_captcha_input.clone()))
            // Captcha image (200×40 bordered, clickable to refresh)
            .child(
                div()
                    .id("ver-captcha-img")
                    .mb(px(12.0))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.75))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let (Some(p_c), Some(st)) =
                            (this.pending_creds.clone(), this.verify.state.clone())
                        {
                            let rt = this.rt.clone();
                            cx.spawn(async move |this, cx| {
                                let state = rt.state.clone();
                                if let Ok(Ok(uri)) = rt
                                    .spawn(async move {
                                        auth_cmd::refresh_advance_check_captcha(
                                            p_c.session_id,
                                            st.samplecaptcha,
                                            &state,
                                        )
                                        .await
                                    })
                                    .await
                                {
                                    let _ = this.update(cx, |app, cx| {
                                        app.verify.captcha_image = assets::decode_data_uri(&uri);
                                        app.verify_captcha_input
                                            .update(cx, |i, cx| i.set_text("", cx));
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        }
                    }))
                    .child(if let Some(im) = self.verify.captcha_image.clone() {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(200.0))
                            .h(px(40.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(p.border)
                            .overflow_hidden()
                            .child(img(im).w(px(200.0)).h(px(40.0)))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(200.0))
                            .h(px(40.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .text_size(px(12.0))
                            .text_color(p.text_dim)
                            .child(t(lang, "login.verify.refresh_captcha"))
                            .into_any_element()
                    }),
            )
            // Error text
            .when_some(self.verify.error.clone(), |d, e| {
                d.child(
                    div()
                        .mb(px(8.0))
                        .text_size(px(12.0))
                        .text_color(p.danger)
                        .child(e),
                )
            })
            // Full-width gradient submit button
            .child(
                div()
                    .id("ver-submit")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .bg(p.accent_gradient())
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.on_accent)
                    .when(can_submit, |d| {
                        d.shadow(p.accent_shadow(12.0, 2.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(0.84))
                    })
                    .when(!can_submit, |d| d.opacity(0.4))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.verify.loading {
                            this.submit_verify(cx);
                        }
                    }))
                    .child(if self.verify.loading {
                        t(lang, "login.verify.submitting")
                    } else {
                        t(lang, "login.verify.submit")
                    }),
            )
            // Full-width outlined Back button
            .child(
                div()
                    .id("ver-back")
                    .mt(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(36.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(p.text_dim)
                    .cursor_pointer()
                    .hover(|s| s.border_color(p.accent).text_color(p.accent))
                    .active(|s| s.opacity(0.8))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pending_creds = None;
                        this.verify_auth_input
                            .update(cx, |i, cx| i.set_text("", cx));
                        this.verify_captcha_input
                            .update(cx, |i, cx| i.set_text("", cx));
                        this.login_view = LoginView::Normal;
                        cx.notify();
                    }))
                    .child(t(lang, "login.back_normal")),
            )
    }

    fn render_gamepass_waiting(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .child(
                img(assets::app_logo())
                    .w(px(44.0))
                    .h(px(44.0))
                    .rounded(px(11.0)),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(t(lang, "login.gamepass_waiting")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.text_dim)
                    .child(t(lang, "login.gamepass_instruction")),
            )
            .child(div().mt(px(4.0)).child(crate::ui::anim::shimmer_bar(
                "gp-wait-shimmer",
                128.0,
                4.0,
                p.surface,
                p.accent,
            )))
            .child(
                widgets::secondary_btn("gp-back", t(lang, "login.back_normal"), p).on_click(
                    cx.listener(|this, _, _, cx| {
                        crate::services::native_webview::close("gamepass-login");
                        this.login_view = LoginView::Normal;
                        cx.notify();
                    }),
                ),
            )
    }
}

async fn await_recaptcha_token(
    rt: std::sync::Arc<crate::runtime::AppRuntime>,
    step: &str,
) -> Result<String, crate::models::error::ErrorDto> {
    let mut rx = rt.subscribe();
    auth_cmd::open_recaptcha_window(Some(step.to_string()), rt.clone()).await?;
    loop {
        match rx.recv().await {
            Ok(AppEvent::RecaptchaToken { token, step: s }) if s == step || s.is_empty() => {
                return Ok(token);
            }
            Ok(AppEvent::RecaptchaCancelled) => {
                return Err(crate::models::error::ErrorDto {
                    code: "AUTH_RECAPTCHA_CANCELLED".into(),
                    message: "reCAPTCHA cancelled".into(),
                    category: crate::models::error::ErrorCategory::Authentication,
                    details: None,
                });
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => {
                return Err(crate::models::error::ErrorDto {
                    code: "AUTH_RECAPTCHA_CANCELLED".into(),
                    message: "reCAPTCHA channel closed".into(),
                    category: crate::models::error::ErrorCategory::Authentication,
                    details: None,
                });
            }
            _ => {}
        }
    }
}
