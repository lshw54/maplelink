//! Main Launcher & Compact Launcher views for [`MapleLinkApp`] in pure GPUI,
//! faithfully matching `MainPage.tsx`, `CompactMain.tsx`, `SessionTabs.tsx`,
//! `AccountGrid.tsx`, `OtpPanel.tsx`, and `PopupMenus.tsx`.

use gpui::{
    div, img, prelude::*, px, rgb, rgba, Context, MouseButton, SharedString, WindowControlArea,
};

use crate::commands::{
    account as acct_cmd, auth as auth_cmd, browser as browser_cmd, launcher as launch_cmd,
    system as sys_cmd,
};
use crate::i18n::t;
use crate::models::config::AccountViewMode;
use crate::ui::app::MapleLinkApp;
use crate::ui::assets;
use crate::ui::icons;
use crate::ui::state::*;
use crate::ui::theme::Palette;
use crate::ui::widgets;

impl MapleLinkApp {
    pub fn refresh_active_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.active_session_id.clone() else {
            return;
        };
        self.accounts_loading = true;
        cx.notify();
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let sid_c = sid.clone();
            let (accts, pts) = rt
                .spawn(async move {
                    let a = acct_cmd::refresh_accounts(sid_c.clone(), &state).await;
                    let p = acct_cmd::get_remain_point(sid_c, &state).await.ok();
                    (a, p)
                })
                .await
                .unwrap_or((
                    Err(crate::models::error::ErrorDto {
                        code: "ERR".into(),
                        message: "refresh failed".into(),
                        category: crate::models::error::ErrorCategory::Network,
                        details: None,
                    }),
                    None,
                ));
            let _ = this.update(cx, |app, cx| {
                app.accounts_loading = false;
                match accts {
                    Ok(list) => {
                        if let Some(tab) = app.sessions.iter_mut().find(|s| s.session_id == sid) {
                            tab.game_accounts = list.clone();
                            if let Some(pt) = pts {
                                tab.remain_point = pt;
                            }
                        }
                        if app.selected_account_id.is_none() {
                            app.selected_account_id = list.first().map(|a| a.id.clone());
                        }
                        let msg = t(&app.config.language, "launcher.refresh");
                        app.push_toast(msg, ToastKind::Success, cx);
                    }
                    Err(e) => {
                        let msg = app.err_msg(&e);
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn fetch_otp(&mut self, cx: &mut Context<Self>) {
        if self.otp_busy {
            return;
        }
        let Some(sid) = self.active_session_id.clone() else {
            return;
        };
        let Some(acct_id) = self.selected_account_id.clone() else {
            return;
        };
        self.otp_busy = true;
        let auto_input = self.config.otp_auto_input;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let sid_c = sid.clone();
            let aid_c = acct_id.clone();
            let res = rt
                .spawn(async move {
                    let creds = if auto_input {
                        let (creds, _pasted) =
                            acct_cmd::auto_paste_otp(sid_c, aid_c, &state).await?;
                        creds
                    } else {
                        acct_cmd::get_game_credentials(sid_c, aid_c, &state).await?
                    };
                    acct_cmd::copy_to_clipboard(creds.otp.clone());
                    Ok::<acct_cmd::GameCredentialsDto, crate::models::error::ErrorDto>(creds)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.otp_busy = false;
                match res {
                    Ok(Ok(creds)) => {
                        app.otp_by_account.insert((sid.clone(), acct_id), creds);
                        let msg = t(&app.config.language, "launcher.context.copied");
                        app.push_toast(msg, ToastKind::Success, cx);
                    }
                    Ok(Err(e)) => {
                        if matches!(
                            e.code.as_str(),
                            "AUTH_NOT_AUTHENTICATED"
                                | "AUTH_SESSION_EXPIRED"
                                | "AUTH_INVALID_CREDENTIALS"
                        ) {
                            app.remove_session_tab(&sid, cx);
                        }
                        let msg = app.err_msg(&e);
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                    Err(e) => {
                        let msg = app.err_text(&e.to_string());
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn copy_one_time_credentials(&mut self, account_id: String, cx: &mut Context<Self>) {
        let Some(sid) = self.active_session_id.clone() else {
            return;
        };
        let tid = self.push_toast(
            t(
                &self.config.language,
                "launcher.context.credentials_loading",
            ),
            ToastKind::Loading,
            cx,
        );
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let aid_c = account_id.clone();
            let sid_c = sid.clone();
            let res = rt
                .spawn(async move {
                    let creds =
                        acct_cmd::get_game_credentials(sid_c, aid_c.clone(), &state).await?;
                    acct_cmd::copy_to_clipboard(format!("{aid_c}\n{}", creds.otp));
                    Ok::<acct_cmd::GameCredentialsDto, crate::models::error::ErrorDto>(creds)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.dismiss_toast(tid, cx);
                match res {
                    Ok(Ok(creds)) => {
                        app.otp_by_account.insert((sid.clone(), account_id), creds);
                        let msg = t(&app.config.language, "launcher.context.credentials_copied");
                        app.push_toast(msg, ToastKind::Success, cx);
                    }
                    Ok(Err(e)) => {
                        let msg = app.err_msg(&e);
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                    Err(e) => {
                        let msg = app.err_text(&e.to_string());
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Perform a live, sub-millisecond check for a running game process so
    /// clicking Play immediately detects games started outside MapleLink (or
    /// already closed since the last 3s poll) on the very first click.
    pub fn refresh_game_running_now(&mut self) -> bool {
        if let Some(pid) =
            crate::services::game_launch_service::find_running_game_pid(&self.config.game_path)
        {
            self.game_running = true;
            self.game_pid = Some(pid);
            return true;
        }
        if let Some(pid) = self.game_pid {
            if pid > 0
                && !crate::services::game_launch_service::is_excluded_game_pid(pid)
                && crate::services::process_service::is_process_running(pid)
            {
                self.game_running = true;
                return true;
            }
        }
        self.game_running = false;
        self.game_pid = None;
        false
    }

    pub fn handle_play_click(&mut self, cx: &mut Context<Self>) {
        if self.launching {
            return;
        }
        if self.classic_game_tab {
            let region = self
                .active_session()
                .map(|s| s.session.region.clone())
                .unwrap_or_else(|| format!("{:?}", self.config.region));
            let sid = if region == "HK" {
                self.active_session_id.clone().unwrap_or_default()
            } else {
                String::new()
            };
            self.classic_status = ClassicStatus::Launching;
            let rt = self.rt.clone();
            let rt2 = rt.clone();
            rt.spawn(async move {
                let _ = auth_cmd::open_classic_login(sid, rt2).await;
            });
            cx.notify();
            return;
        }

        let is_running = self.refresh_game_running_now();

        if self.config.traditional_login {
            if is_running {
                self.pending_launch_id = Some("__direct__".into());
                self.show_relaunch_confirm = true;
                cx.notify();
                return;
            }
            self.do_direct_launch(cx);
            return;
        }

        let Some(acct_id) = self.selected_account_id.clone() else {
            return;
        };
        if is_running {
            self.pending_launch_id = Some(acct_id);
            self.show_relaunch_confirm = true;
            cx.notify();
            return;
        }
        self.launch_for_account(acct_id, cx);
    }

    pub fn launch_for_account(&mut self, account_id: String, cx: &mut Context<Self>) {
        let Some(sid) = self.active_session_id.clone() else {
            return;
        };
        let cached_otp = self
            .otp_by_account
            .remove(&(sid.clone(), account_id.clone()))
            .map(|c| c.otp);
        self.launching = true;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(
                    async move { launch_cmd::launch_game(rt2, sid, account_id, cached_otp).await },
                )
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

    pub fn remove_session_tab(&mut self, sid: &str, cx: &mut Context<Self>) {
        let sid_owned = sid.to_string();
        let rt = self.rt.clone();
        let rt2 = rt.clone();
        rt.spawn(async move {
            let _ = auth_cmd::logout(sid_owned, &rt2.state).await;
        });
        self.sessions.retain(|s| s.session_id != sid);
        self.otp_by_account.retain(|(s_id, _), _| s_id != sid);
        if self.active_session_id.as_deref() == Some(sid) {
            self.active_session_id = self.sessions.first().map(|s| s.session_id.clone());
            self.selected_account_id = self
                .active_session()
                .and_then(|s| s.game_accounts.first().map(|a| a.id.clone()));
        }
        if self.sessions.is_empty() {
            self.otp_by_account.clear();
            self.clear_transient_login_secrets(cx);
            self.page = Page::Login;
            self.adding_session = false;
            if !self.config.cafe_mode {
                self.load_saved_accounts_for_region(cx);
            }
        }
        cx.notify();
    }

    pub fn move_account_order(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let Some(tab) = self.active_session_mut() else {
            return;
        };
        let target = index as isize + delta;
        if target < 0 || target as usize >= tab.game_accounts.len() {
            return;
        }
        tab.game_accounts.swap(index, target as usize);
        let order: Vec<String> = tab.game_accounts.iter().map(|a| a.sn.clone()).collect();
        let rt = self.rt.clone();
        let rt2 = rt.clone();
        rt.spawn(async move {
            let _ = acct_cmd::set_account_order(order, &rt2.state).await;
        });
        cx.notify();
    }

    /// Move dragged account smoothly to `to_idx` live during pointer drag.
    pub fn drag_move_account(&mut self, to_idx: usize, cx: &mut Context<Self>) {
        let Some(from_idx) = self.dragging_acct_idx else {
            return;
        };
        if from_idx == to_idx {
            return;
        }
        let Some(tab) = self.active_session_mut() else {
            return;
        };
        if from_idx >= tab.game_accounts.len() || to_idx >= tab.game_accounts.len() {
            return;
        }
        let item = tab.game_accounts.remove(from_idx);
        tab.game_accounts.insert(to_idx, item);
        self.dragging_acct_idx = Some(to_idx);
        self.acct_drag_moved = true;
        cx.notify();
    }

    /// Commit any active tab or account drag on global left mouse release.
    pub fn finish_drag_reorder(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if let Some(from) = self.dragging_tab_idx.take() {
            if let Some(to) = self.drag_over_tab_idx.take() {
                if from != to && from < self.sessions.len() && to < self.sessions.len() {
                    let moved = self.sessions.remove(from);
                    self.sessions.insert(to, moved);
                }
            }
            changed = true;
        } else if self.drag_over_tab_idx.take().is_some() {
            changed = true;
        }

        if self.dragging_acct_idx.take().is_some() {
            if self.acct_drag_moved {
                self.acct_drag_moved = false;
                if let Some(tab) = self.active_session() {
                    let order: Vec<String> =
                        tab.game_accounts.iter().map(|a| a.sn.clone()).collect();
                    let rt = self.rt.clone();
                    let rt2 = rt.clone();
                    rt.spawn(async move {
                        let _ = acct_cmd::set_account_order(order, &rt2.state).await;
                    });
                }
            }
            changed = true;
        }

        if changed {
            cx.notify();
        }
    }

    pub fn flash_otp_copied(&mut self, cx: &mut Context<Self>) {
        self.otp_copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.otp_copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    // -----------------------------------------------------------------------
    // Full MainPage (`MainPage.tsx` — 40% Focus Side / 60% Accounts + OTP)
    // -----------------------------------------------------------------------
    pub fn render_main_page(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        if self.config.compact_ui {
            return self.render_compact_main(p, cx);
        }
        let lang = &self.config.language;
        let session = self.active_session();
        let acct_name = session
            .map(|s| s.session.account_name.clone())
            .unwrap_or_default();
        let hdr_masked = self.config.hide_account_names
            && !acct_name.is_empty()
            && self.revealed_mask_id.as_deref() != Some("hdr-acct");
        let display_acct = if hdr_masked {
            "••••••••".to_string()
        } else {
            acct_name.clone()
        };
        let initial = if hdr_masked {
            "•".to_string()
        } else {
            acct_name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string()
        };
        let remain_point = session.map(|s| s.remain_point).unwrap_or(0);
        let region = session
            .map(|s| s.session.region.clone())
            .unwrap_or_else(|| format!("{:?}", self.config.region));
        let ngm_ready = self
            .classic_check
            .as_ref()
            .is_some_and(|c| c.ngm_registered && c.ngm_exe_exists);
        let acct_can_scroll = session.map(|s| s.game_accounts.len()).unwrap_or(0) > 5;

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_session_tabs(p, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    // Left: Focus Side (exact 40% split)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .w(gpui::relative(0.4))
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .overflow_hidden()
                            .p(px(20.0))
                            // Ghost icon watermark (`opacity-[0.04]` centered)
                            .child(
                                div()
                                    .absolute()
                                    .top(px(120.0))
                                    .left(px(70.0))
                                    .opacity(0.04)
                                    .child(img(assets::game_icon()).w(px(160.0)).h(px(160.0))),
                            )
                            .child(div())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(13.0))
                                    // Regular / Classic rounded-full switcher
                                    .child(
                                        div()
                                            .flex()
                                            .p(px(4.0))
                                            .rounded(px(99.0))
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .child(
                                                div()
                                                    .id("sw-regular")
                                                    .px(px(16.0))
                                                    .py(px(5.0))
                                                    .rounded(px(99.0))
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.0))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .cursor_pointer()
                                                    .when(!self.classic_game_tab, |d| {
                                                        d.bg(p.play_gradient())
                                                            .shadow(p.accent_shadow(10.0, 2.0))
                                                            .text_color(p.on_accent)
                                                    })
                                                    .when(self.classic_game_tab, |d| {
                                                        d.text_color(p.text_dim)
                                                            .hover(|s| s.text_color(p.text))
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.classic_game_tab = false;
                                                        cx.notify();
                                                    }))
                                                    .child(t(lang, "launcher.game_regular")),
                                            )
                                            .child(
                                                div()
                                                    .id("sw-classic")
                                                    .px(px(16.0))
                                                    .py(px(5.0))
                                                    .rounded(px(99.0))
                                                    .whitespace_nowrap()
                                                    .text_size(px(12.0))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .cursor_pointer()
                                                    .when(self.classic_game_tab, |d| {
                                                        d.bg(p.play_gradient())
                                                            .shadow(p.accent_shadow(10.0, 2.0))
                                                            .text_color(p.on_accent)
                                                    })
                                                    .when(!self.classic_game_tab, |d| {
                                                        d.text_color(p.text_dim)
                                                            .hover(|s| s.text_color(p.text))
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.classic_game_tab = true;
                                                        if this.classic_check.is_none() {
                                                            this.run_classic_self_check(cx);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(t(lang, "launcher.game_classic")),
                                            ),
                                    )
                                    // Game Icon + Title + Subtitle
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(56.0))
                                            .h(px(56.0))
                                            .rounded(px(14.0))
                                            .bg(p.surface_hover)
                                            .border_1()
                                            .border_color(p.border)
                                            .child(img(assets::game_icon()).w(px(40.0)).h(px(40.0))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                            .text_color(p.text)
                                            .child(if self.classic_game_tab {
                                                t(lang, "launcher.game_classic_title")
                                            } else {
                                                t(lang, "launcher.game_info")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.text_dim)
                                            .child(t(lang, "launcher.game_subtitle")),
                                    )
                                    // Classic readiness & regional note (`MainPage.tsx`)
                                    .when(self.classic_game_tab, |d| {
                                        d.child(if self.classic_check.is_none() {
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(p.text_faint)
                                                .child(t(lang, "login.classic_checking"))
                                                .into_any_element()
                                        } else if ngm_ready {
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(p.success)
                                                .child(format!("✓ {}", t(lang, "login.classic_ready")))
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id("main-classic-dl-ngm")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(p.danger_soft)
                                                .border_1()
                                                .border_color(p.danger)
                                                .text_size(px(10.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(p.danger)
                                                .cursor_pointer()
                                                .on_click(|_, _, _| {
                                                    let _ = sys_cmd::open_external(
                                                        "https://platform.nexon.com/NGM/Bin/Install_NGM.exe",
                                                    );
                                                })
                                                .child(format!(
                                                    "⚠ {} · {}",
                                                    t(lang, "login.classic_ngm_missing_short"),
                                                    t(lang, "login.classic_download")
                                                ))
                                                .into_any_element()
                                        })
                                        .child(
                                            div()
                                                .max_w(px(220.0))
                                                .text_size(px(10.0))
                                                .text_color(p.text_faint)
                                                .child(if region == "TW" {
                                                    t(lang, "launcher.classic_tw_separate")
                                                } else {
                                                    t(lang, "login.classic_no_cn")
                                                }),
                                        )
                                    })
                                    // Signature 72×72 Circular PLAY Orb (refined elevation, no glaring halo)
                                    .when(self.onboarding_spotlight() == Some("play"), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded(px(99.0))
                                                .bg(p.accent)
                                                .text_color(p.on_accent)
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                                .child(format!("② {}", t(lang, "launcher.play"))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("btn-play-main")
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(72.0))
                                            .h(px(72.0))
                                            .rounded(px(99.0))
                                            .bg(p.play_gradient())
                                            .when(
                                                self.onboarding_spotlight() == Some("play"),
                                                |d| {
                                                    d.border_2()
                                                        .border_color(p.on_accent)
                                                        .shadow(p.accent_shadow(26.0, 0.0))
                                                },
                                            )
                                            .when(
                                                self.onboarding_spotlight() != Some("play"),
                                                |d| {
                                                    d.border_1()
                                                        .border_color(rgba(0xffffff24))
                                                        .shadow(p.accent_shadow(14.0, 3.0))
                                                },
                                            )
                                            .text_color(p.on_accent)
                                            .text_size(px(12.0))
                                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                            .whitespace_nowrap()
                                            .cursor_pointer()
                                            .hover({
                                                let hs = p.accent_shadow(20.0, 4.0);
                                                move |s| s.shadow(hs).opacity(0.95)
                                            })
                                            .active(|s| s.opacity(0.84))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.handle_play_click(cx);
                                            }))
                                            .child(if self.launching {
                                                crate::ui::anim::spinner(
                                                    "play-main-spin",
                                                    22.0,
                                                    p.on_accent,
                                                )
                                            } else {
                                                div().child(t(lang, "launcher.play")).into_any_element()
                                            }),
                                    )
                                    .when(
                                        !self.classic_game_tab
                                            && (self.game_running || self.game_pid.is_some()),
                                        |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(p.accent)
                                                    .child(format!(
                                                        "{}{}",
                                                        t(lang, "launcher.running"),
                                                        self.game_pid
                                                            .map(|pid| format!(" (PID: {pid})"))
                                                            .unwrap_or_default()
                                                    )),
                                            )
                                        },
                                    )
                                    // Subtle Logout Pill (`MainPage.tsx`)
                                    .child(
                                        div()
                                            .id("btn-logout-main")
                                            .mt(px(4.0))
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(p.surface)
                                            .whitespace_nowrap()
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.text_dim)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                                            .active(|s| s.opacity(0.82))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_logout_confirm = true;
                                                cx.notify();
                                            }))
                                            .child(t(lang, "launcher.logout")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .w_full()
                                    .gap(px(2.0))
                                    .child(self.render_status_bar(p, cx))
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(p.text_faint)
                                            .child(format!("MapleLink v{}", self.app_version)),
                                    ),
                            ),
                    )
                    // Right: Account Side (60%)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(p.border)
                            // Top account & beans header bar
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .border_b_1()
                                    .border_color(p.border)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .w(px(22.0))
                                                    .h(px(22.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(99.0))
                                                    .bg(p.accent_gradient())
                                                    .text_color(p.on_accent)
                                                    .text_size(px(11.0))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .child(initial),
                                            )
                                            .child(
                                                div()
                                                    .id("hdr-acct-name")
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .rounded(px(4.0))
                                                    .when(hdr_masked, |d| {
                                                        d.px(px(6.0))
                                                            .py(px(1.0))
                                                            .bg(p.surface_hover)
                                                            .text_color(p.text_faint)
                                                    })
                                                    .when(!hdr_masked, |d| d.text_color(p.text_dim))
                                                    .text_size(px(12.0))
                                                    .on_hover(cx.listener(|this, hovered, _, cx| {
                                                        if !this.config.hide_account_names {
                                                            return;
                                                        }
                                                        if *hovered {
                                                            this.revealed_mask_id =
                                                                Some("hdr-acct".into());
                                                        } else if this.revealed_mask_id.as_deref()
                                                            == Some("hdr-acct")
                                                        {
                                                            this.revealed_mask_id = None;
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(display_acct),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .id("beans-badge")
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .px(px(8.0))
                                                    .py(px(4.0))
                                                    .rounded(px(6.0))
                                                    .bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent_border)
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(p.accent)
                                                    .cursor_pointer()
                                                    .hover(|s| s.opacity(0.85))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.beans_menu_open =
                                                            !this.beans_menu_open;
                                                        this.more_menu_open = false;
                                                        this.otp_menu_open = false;
                                                        this.context_menu = None;
                                                        if this.beans_menu_open {
                                                            this.popup_anim_gen =
                                                                this.popup_anim_gen.wrapping_add(1);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(if region == "HK" && remain_point > 0 {
                                                        format!(
                                                            "{} {} · {} {}",
                                                            t(lang, "launcher.beans"),
                                                            remain_point,
                                                            t(lang, "launcher.game_points"),
                                                            (remain_point as f64 / 2.5).floor()
                                                                as i32
                                                        )
                                                    } else {
                                                        format!(
                                                            "{} {}",
                                                            t(lang, "launcher.beans"),
                                                            remain_point
                                                        )
                                                    })
                                                    .child(
                                                        icons::icon("chevron-down", 10.0)
                                                            .text_color(p.accent),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("more-menu-btn")
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .w(px(26.0))
                                                    .h(px(26.0))
                                                    .rounded(px(6.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(p.surface_hover))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.more_menu_open = !this.more_menu_open;
                                                        this.beans_menu_open = false;
                                                        this.otp_menu_open = false;
                                                        this.context_menu = None;
                                                        if this.more_menu_open {
                                                            this.popup_anim_gen =
                                                                this.popup_anim_gen.wrapping_add(1);
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        icons::icon("more", 14.0)
                                                            .text_color(p.text_dim),
                                                    ),
                                            ),
                                    ),
                            )
                            // Account grid (scroll ONLY when > 5 sub-accounts; auto-fit & locked when <= 5)
                            .child(
                                div()
                                    .id("acct-grid-scroll")
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .when(acct_can_scroll, |d| d.overflow_y_scroll())
                                    .when(!acct_can_scroll, |d| d.overflow_hidden())
                                    .p(px(12.0))
                                    .when(self.onboarding_spotlight() == Some("play"), |d| {
                                        d.m(px(6.0))
                                            .rounded(px(10.0))
                                            .bg(p.accent_soft)
                                            .border_2()
                                            .border_color(p.accent)
                                            .shadow(p.accent_shadow(16.0, 0.0))
                                    })
                                    .when(self.onboarding_spotlight() == Some("play"), |d| {
                                        d.child(
                                            div()
                                                .mb(px(6.0))
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(2.0))
                                                        .rounded(px(99.0))
                                                        .bg(p.accent)
                                                        .text_color(p.on_accent)
                                                        .text_size(px(10.0))
                                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                                        .child(format!(
                                                            "① {}",
                                                            t(lang, "login.username")
                                                        )),
                                                ),
                                        )
                                    })
                                    .child(self.render_account_grid(false, p, cx)),
                            )
                            // OTP panel
                            .child(self.render_otp_panel(false, p, cx))
                            // Floating Popup Menus (`PopupMenus.tsx`, animated & deferred)
                            .when(self.beans_menu_open, |d| {
                                d.child(
                                    gpui::deferred(
                                        div()
                                            .absolute()
                                            .top(px(40.0))
                                            .right(px(42.0))
                                            .child(crate::ui::anim::popup_enter(
                                                self.render_beans_menu(false, p, cx),
                                                ("beans-pop", self.popup_anim_gen),
                                            )),
                                    )
                                    .with_priority(10),
                                )
                            })
                            .when(self.more_menu_open, |d| {
                                d.child(
                                    gpui::deferred(
                                        div()
                                            .absolute()
                                            .top(px(40.0))
                                            .right(px(12.0))
                                            .child(crate::ui::anim::popup_enter(
                                                self.render_more_menu(false, false, p, cx),
                                                ("more-pop", self.popup_anim_gen),
                                            )),
                                    )
                                    .with_priority(10),
                                )
                            }),
                    ),
            )
    }

    // -----------------------------------------------------------------------
    // Compact Main (`CompactMain.tsx`)
    // -----------------------------------------------------------------------
    fn render_compact_main(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let session = self.active_session();
        let remain_point = session.map(|s| s.remain_point).unwrap_or(0);
        let region = session
            .map(|s| s.session.region.clone())
            .unwrap_or_else(|| format!("{:?}", self.config.region));
        let running = !self.classic_game_tab && (self.game_running || self.game_pid.is_some());
        let acct_can_scroll = session.map(|s| s.game_accounts.len()).unwrap_or(0) > 5;

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_session_tabs(p, cx))
            // Line 1: beans · Play · ConnectionDot · more (`CompactMain.tsx`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(12.0))
                    .pt(px(6.0))
                    .pb(px(4.0))
                    // Wrap beans button in a non-hovering flex-1 container so the hover pill
                    // hugs ONLY the points text (`CompactMain.tsx`), not the empty gap.
                    .child(
                        div().flex().items_center().flex_1().min_w_0().child(
                            div()
                                .id("cmp-beans")
                                .flex()
                                .items_center()
                                .max_w_full()
                                .gap(px(4.0))
                                .px(px(5.0))
                                .py(px(2.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.beans_menu_open = !this.beans_menu_open;
                                    this.more_menu_open = false;
                                    this.otp_menu_open = false;
                                    this.context_menu = None;
                                    if this.beans_menu_open {
                                        this.popup_anim_gen = this.popup_anim_gen.wrapping_add(1);
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .child(if region == "HK" && remain_point > 0 {
                                            format!(
                                                "{} {remain_point} · {} {}",
                                                t(lang, "launcher.beans"),
                                                t(lang, "launcher.game_points"),
                                                (remain_point as f64 / 2.5).floor() as i32
                                            )
                                        } else {
                                            format!("{} {remain_point}", t(lang, "launcher.beans"))
                                        }),
                                )
                                .child(icons::icon("chevron-down", 9.0).text_color(p.text_faint)),
                        ),
                    )
                    .child(
                        div()
                            .id("cmp-play")
                            .relative()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .h(px(22.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(p.play_gradient())
                            .when(self.onboarding_spotlight() == Some("play"), |d| {
                                d.border_2()
                                    .border_color(p.on_accent)
                                    .shadow(p.accent_shadow(18.0, 0.0))
                            })
                            .when(self.onboarding_spotlight() != Some("play"), |d| {
                                d.shadow(p.accent_shadow(8.0, 2.0))
                            })
                            .whitespace_nowrap()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                            .text_color(p.on_accent)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .active(|s| s.opacity(0.82))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.handle_play_click(cx);
                            }))
                            .when(self.onboarding_spotlight() == Some("play"), |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.0))
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .text_color(p.on_accent)
                                        .child("②"),
                                )
                            })
                            .child(if self.launching {
                                crate::ui::anim::spinner("cmp-play-spin", 10.0, p.on_accent)
                            } else {
                                icons::icon(
                                    if self.classic_game_tab {
                                        "maple"
                                    } else {
                                        "play"
                                    },
                                    10.0,
                                )
                                .text_color(p.on_accent)
                                .into_any_element()
                            })
                            .child(t(lang, "launcher.play"))
                            .when(running, |d| {
                                d.child(crate::ui::anim::pulse_dot(
                                    div()
                                        .absolute()
                                        .top(px(-2.0))
                                        .right(px(-2.0))
                                        .w(px(8.0))
                                        .h(px(8.0))
                                        .rounded(px(99.0))
                                        .bg(rgb(0x4ade80))
                                        .border_1()
                                        .border_color(p.bg),
                                    "cmp-run-pulse",
                                ))
                            }),
                    )
                    .child(
                        div()
                            .w(px(7.0))
                            .h(px(7.0))
                            .flex_shrink_0()
                            .rounded(px(99.0))
                            .bg(if self.heartbeat_online {
                                rgb(0x4ade80)
                            } else {
                                rgb(0xe81123)
                            }),
                    )
                    .child(
                        div()
                            .id("cmp-more")
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.more_menu_open = !this.more_menu_open;
                                this.beans_menu_open = false;
                                this.otp_menu_open = false;
                                this.context_menu = None;
                                if this.more_menu_open {
                                    this.popup_anim_gen = this.popup_anim_gen.wrapping_add(1);
                                }
                                cx.notify();
                            }))
                            .child(icons::icon("more", 13.0).text_color(p.text_dim)),
                    ),
            )
            // Line 2: Compact Regular / Classic 2-col switch (`CompactMain.tsx`)
            .child(
                div().px(px(12.0)).pb(px(4.0)).child(
                    div()
                        .flex()
                        .gap(px(2.0))
                        .p(px(2.0))
                        .rounded(px(6.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .id("cmp-reg")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .whitespace_nowrap()
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::BOLD)
                                .cursor_pointer()
                                .when(!self.classic_game_tab, |d| {
                                    d.bg(p.play_gradient())
                                        .shadow(p.accent_shadow(6.0, 1.0))
                                        .text_color(p.on_accent)
                                })
                                .when(self.classic_game_tab, |d| {
                                    d.text_color(p.text_dim).hover(|s| s.text_color(p.text))
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.classic_game_tab = false;
                                    cx.notify();
                                }))
                                .child(t(lang, "launcher.game_regular")),
                        )
                        .child(
                            div()
                                .id("cmp-cls")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .whitespace_nowrap()
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::BOLD)
                                .cursor_pointer()
                                .when(self.classic_game_tab, |d| {
                                    d.bg(p.play_gradient())
                                        .shadow(p.accent_shadow(6.0, 1.0))
                                        .text_color(p.on_accent)
                                })
                                .when(!self.classic_game_tab, |d| {
                                    d.text_color(p.text_dim).hover(|s| s.text_color(p.text))
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.classic_game_tab = true;
                                    if this.classic_check.is_none() {
                                        this.run_classic_self_check(cx);
                                    }
                                    cx.notify();
                                }))
                                .child(t(lang, "launcher.game_classic")),
                        ),
                ),
            )
            // Compact account list (scroll ONLY when > 5 sub-accounts; auto-fit & locked when <= 5)
            .child(
                div()
                    .id("cmp-acct-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(acct_can_scroll, |d| d.overflow_y_scroll())
                    .when(!acct_can_scroll, |d| d.overflow_hidden())
                    .when(self.onboarding_spotlight() == Some("play"), |d| {
                        d.m(px(5.0))
                            .p(px(6.0))
                            .rounded(px(8.0))
                            .bg(p.accent_soft)
                            .border_2()
                            .border_color(p.accent)
                            .shadow(p.accent_shadow(14.0, 0.0))
                            .child(
                                div().mb(px(3.0)).flex().items_center().child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(1.5))
                                        .rounded(px(99.0))
                                        .bg(p.accent)
                                        .text_color(p.on_accent)
                                        .text_size(px(9.5))
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .child(format!("① {}", t(lang, "login.username"))),
                                ),
                            )
                    })
                    .when(self.onboarding_spotlight() != Some("play"), |d| {
                        d.border_t_1()
                            .border_color(p.border)
                            .px(px(8.0))
                            .pt(px(5.0))
                            .pb(px(3.0))
                    })
                    .child(self.render_account_grid(true, p, cx)),
            )
            // Compact OTP footer (`CompactMain.tsx`)
            .child(self.render_compact_otp_footer(p, cx))
            // Floating Popup Menus (animated & deferred, zero layout shift)
            .when(self.beans_menu_open, |d| {
                d.child(
                    gpui::deferred(div().absolute().top(px(62.0)).left(px(10.0)).child(
                        crate::ui::anim::popup_enter(
                            self.render_beans_menu(true, p, cx),
                            ("cmp-beans-pop", self.popup_anim_gen),
                        ),
                    ))
                    .with_priority(10),
                )
            })
            .when(self.more_menu_open, |d| {
                d.child(
                    gpui::deferred(div().absolute().top(px(62.0)).right(px(10.0)).child(
                        crate::ui::anim::popup_enter(
                            self.render_more_menu(true, true, p, cx),
                            ("cmp-more-pop", self.popup_anim_gen),
                        ),
                    ))
                    .with_priority(10),
                )
            })
    }

    // -----------------------------------------------------------------------
    // Session Tabs (`SessionTabs.tsx` — drag-reorder + mouse-wheel/button scroll)
    // -----------------------------------------------------------------------
    fn render_session_tabs(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let compact = self.config.compact_ui;
        let show_scroll_arrows = self.sessions.len() > if compact { 2 } else { 4 };

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.0))
            .px(px(4.0))
            .py(px(if compact { 2.0 } else { 3.0 }))
            .border_b_1()
            .border_color(p.border)
            .bg(p.bg)
            // Left scroll arrow when many tabs are open
            .when(show_scroll_arrows, |d| {
                d.child(
                    div()
                        .id("stab-scroll-l")
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .w(px(20.0))
                        .h(px(22.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_dim)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let cur = this.session_tabs_scroll.offset();
                            let cur_x: f32 = cur.x.into();
                            let next_x = (cur_x + 96.0).min(0.0);
                            this.session_tabs_scroll
                                .set_offset(gpui::point(px(next_x), px(0.0)));
                            cx.notify();
                        }))
                        .child("‹"),
                )
            })
            // Horizontally scrollable tabs track (vertical mouse wheel scrolls sideways!)
            .child(
                div()
                    .id("stab-scroll-track")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(2.0))
                    .overflow_x_scroll()
                    .track_scroll(&self.session_tabs_scroll)
                    .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                        let delta = ev.delta.pixel_delta(px(24.0));
                        let dy: f32 = delta.y.into();
                        let dx: f32 = delta.x.into();
                        let step = if dx.abs() > 0.1 { dx } else { dy };
                        if step.abs() > 0.1 {
                            let cur = this.session_tabs_scroll.offset();
                            let cur_x: f32 = cur.x.into();
                            let max_x: f32 = this.session_tabs_scroll.max_offset().x.into();
                            let next_x = (cur_x + step).clamp(-max_x.max(0.0), 0.0);
                            this.session_tabs_scroll
                                .set_offset(gpui::point(px(next_x), px(0.0)));
                            cx.notify();
                        }
                    }))
                    .children(self.sessions.iter().enumerate().map(|(i, s)| {
                        let active =
                            self.active_session_id.as_deref() == Some(s.session_id.as_str());
                        let is_editing =
                            self.editing_tab_id.as_deref() == Some(s.session_id.as_str());
                        let is_src = self.dragging_tab_idx == Some(i);
                        let is_drop_target = self.dragging_tab_idx.is_some()
                            && self.drag_over_tab_idx == Some(i)
                            && !is_src;
                        let sid_sel = s.session_id.clone();
                        let sid_ren = s.session_id.clone();
                        let sid_cls = s.session_id.clone();
                        let dot = if s.session.region == "TW" {
                            rgb(0x60a5fa)
                        } else {
                            rgb(0x4ade80)
                        };
                        let mask_key = format!("stab-{i}");
                        let tab_masked = self.config.hide_account_names
                            && self.revealed_mask_id.as_deref() != Some(mask_key.as_str());
                        let label = if tab_masked {
                            "••••••".to_string()
                        } else {
                            s.session.account_name.clone()
                        };
                        let mask_key_hover = mask_key.clone();
                        let grp: SharedString = SharedString::from(format!("stab-grp-{i}"));
                        let grp_edit = grp.clone();
                        let grp_close = grp.clone();
                        let show_actions = !compact || active;
                        div()
                            .id(SharedString::from(format!("stab-wrap-{i}")))
                            .group(grp)
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(if compact { 6.0 } else { 8.0 }))
                            .py(px(4.0))
                            .rounded_t(px(6.0))
                            .bg(if active {
                                p.surface
                            } else {
                                gpui::transparent_black()
                            })
                            .when(is_src, |d| d.opacity(0.55))
                            .when(is_drop_target, |d| d.border_l_2().border_color(p.accent))
                            .hover(|s| s.bg(p.surface_hover))
                            .cursor_pointer()
                            .on_hover(cx.listener(move |this, hovered, _, cx| {
                                if !this.config.hide_account_names {
                                    return;
                                }
                                if *hovered {
                                    this.revealed_mask_id = Some(mask_key_hover.clone());
                                } else if this.revealed_mask_id.as_deref()
                                    == Some(mask_key_hover.as_str())
                                {
                                    this.revealed_mask_id = None;
                                }
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.editing_tab_id.is_some() {
                                        return;
                                    }
                                    this.dragging_tab_idx = Some(i);
                                    this.drag_over_tab_idx = Some(i);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.dragging_tab_idx.is_some()
                                    && this.drag_over_tab_idx != Some(i)
                                {
                                    this.drag_over_tab_idx = Some(i);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.editing_tab_id.as_deref() == Some(sid_sel.as_str()) {
                                    return;
                                }
                                if this.editing_tab_id.is_some() {
                                    this.commit_tab_rename(cx);
                                }
                                this.active_session_id = Some(sid_sel.clone());
                                this.selected_account_id = this
                                    .active_session()
                                    .and_then(|t| t.game_accounts.first().map(|a| a.id.clone()));
                                this.beans_menu_open = false;
                                this.more_menu_open = false;
                                this.otp_menu_open = false;
                                this.context_menu = None;
                                this.sync_window_size(window);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .flex_shrink_0()
                                    .rounded(px(99.0))
                                    .bg(dot),
                            )
                            .child(if is_editing {
                                div()
                                    .w(px(80.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(self.tab_rename_input.clone())
                                    .into_any_element()
                            } else {
                                div()
                                    .max_w(px(if compact { 64.0 } else { 100.0 }))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(11.0))
                                    .font_weight(if active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if active { p.accent } else { p.text_dim })
                                    .child(label)
                                    .into_any_element()
                            })
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .text_size(px(9.0))
                                        .text_color(p.text_faint)
                                        .child(s.session.region.clone()),
                                )
                            })
                            .when(!is_editing && show_actions, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("stab-edit-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .p(px(2.0))
                                        .rounded(px(4.0))
                                        .opacity(if active { 0.55 } else { 0.0 })
                                        .group_hover(grp_edit, |s| s.opacity(1.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.accent_soft))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.start_tab_rename(&sid_ren, window, cx);
                                        }))
                                        .child(
                                            icons::icon("pencil", 11.0).text_color(p.text_faint),
                                        ),
                                )
                            })
                            .when(show_actions, |d| {
                                d.child(
                                    div()
                                        .id(SharedString::from(format!("stab-x-{i}")))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .p(px(2.0))
                                        .rounded(px(4.0))
                                        .opacity(if active { 0.65 } else { 0.0 })
                                        .group_hover(grp_close, |s| s.opacity(1.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.danger_soft))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if this.editing_tab_id.as_deref()
                                                == Some(sid_cls.as_str())
                                            {
                                                this.editing_tab_id = None;
                                            }
                                            this.remove_session_tab(&sid_cls, cx);
                                            this.sync_window_size(window);
                                        }))
                                        .child(icons::icon("close", 10.0).text_color(p.text_faint)),
                                )
                            })
                    }))
                    // Demo tab during interactive onboarding when user hasn't signed in yet
                    .when(
                        self.onboarding_spotlight() == Some("play") && self.sessions.is_empty(),
                        |d| {
                            let dot = if self.config.region == crate::models::session::Region::TW {
                                rgb(0x60a5fa)
                            } else {
                                rgb(0x4ade80)
                            };
                            d.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(5.0))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded_t(px(6.0))
                                    .bg(p.surface)
                                    .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(dot))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.accent)
                                            .child("MapleStory"),
                                    ),
                            )
                        },
                    )
                    // `+` add-session button right after the last tab (matches original `SessionTabs.tsx`)
                    .child(
                        div()
                            .id("stab-add")
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.editing_tab_id.is_some() {
                                    this.commit_tab_rename(cx);
                                }
                                this.clear_transient_login_secrets(cx);
                                this.adding_session = true;
                                this.login_view = LoginView::Normal;
                                this.navigate(Page::Login, window, cx);
                            }))
                            .child(icons::icon("plus", 12.0).text_color(p.text_faint)),
                    )
                    // Drag area on remaining empty space inside strip
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(12.0))
                            .h(px(24.0))
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
            // Right scroll arrow when many tabs are open
            .when(show_scroll_arrows, |d| {
                d.child(
                    div()
                        .id("stab-scroll-r")
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .w(px(20.0))
                        .h(px(22.0))
                        .rounded(px(4.0))
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_dim)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let cur = this.session_tabs_scroll.offset();
                            let cur_x: f32 = cur.x.into();
                            let max_x: f32 = this.session_tabs_scroll.max_offset().x.into();
                            let next_x = (cur_x - 96.0).max(-max_x.max(0.0));
                            this.session_tabs_scroll
                                .set_offset(gpui::point(px(next_x), px(0.0)));
                            cx.notify();
                        }))
                        .child("›"),
                )
            })
    }

    // -----------------------------------------------------------------------
    // Account Grid (`AccountGrid.tsx` — True 2-col CardItem + ListItem w/ badge)
    // -----------------------------------------------------------------------
    fn render_account_grid(&self, compact: bool, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let is_tour_demo = self.onboarding_spotlight() == Some("play") && self.sessions.is_empty();
        let accounts = if is_tour_demo {
            vec![
                crate::commands::account::GameAccountDto {
                    id: "maple_demo01".to_string(),
                    display_name: "MapleStory #1".to_string(),
                    game_type: "610074".to_string(),
                    sn: "1".to_string(),
                    status: "normal".to_string(),
                    created_at: String::new(),
                },
                crate::commands::account::GameAccountDto {
                    id: "maple_demo02".to_string(),
                    display_name: "MapleStory #2".to_string(),
                    game_type: "610074".to_string(),
                    sn: "2".to_string(),
                    status: "normal".to_string(),
                    created_at: String::new(),
                },
            ]
        } else {
            self.active_session()
                .map(|s| s.game_accounts.clone())
                .unwrap_or_default()
        };
        let is_list = compact || self.config.account_view_mode == AccountViewMode::List;

        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 4.0 } else { 8.0 }))
            .w_full()
            // Header row
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(px(if compact { 10.5 } else { 11.5 }))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text_dim)
                                    .child(t(lang, "launcher.accounts")),
                            )
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .id("acct-view-toggle")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(5.0))
                                        .bg(p.surface)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let next = if this.config.account_view_mode
                                                == AccountViewMode::List
                                            {
                                                "card"
                                            } else {
                                                "list"
                                            };
                                            this.set_config_field("accountViewMode", next, cx);
                                        }))
                                        .child(
                                            icons::icon(
                                                if is_list { "grid" } else { "list" },
                                                12.0,
                                            )
                                            .text_color(p.text_dim),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("acct-add-btn")
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .whitespace_nowrap()
                                    .text_size(px(11.0))
                                    .text_color(p.text_dim)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_add_account_dialog = true;
                                        this.add_account_agreed = false;
                                        this.add_account_contract = None;
                                        this.add_account_error = None;
                                        this.add_account_input
                                            .update(cx, |i, cx| i.set_text("", cx));
                                        cx.notify();
                                    }))
                                    .child(icons::icon("plus", 10.0).text_color(p.text_dim))
                                    .child(t(lang, "launcher.add_account.button")),
                            )
                            .child(
                                div()
                                    .id("acct-refresh-btn")
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .whitespace_nowrap()
                                    .text_size(px(11.0))
                                    .text_color(p.text_dim)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(p.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_active_accounts(cx);
                                    }))
                                    .child(if self.accounts_loading {
                                        crate::ui::anim::spinner(
                                            "acct-refresh-spin",
                                            10.0,
                                            p.accent,
                                        )
                                    } else {
                                        icons::icon("refresh", 10.0)
                                            .text_color(p.text_dim)
                                            .into_any_element()
                                    })
                                    .child(t(lang, "launcher.refresh")),
                            ),
                    ),
            )
            // Loading / Empty state or Account items
            .child(if self.accounts_loading && accounts.is_empty() {
                div()
                    .py(px(28.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(crate::ui::anim::spinner(
                        "acct-grid-load-spin",
                        22.0,
                        p.accent,
                    ))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_dim)
                            .child(t(lang, "app.loading")),
                    )
            } else if accounts.is_empty() {
                div()
                    .py(px(24.0))
                    .flex()
                    .justify_center()
                    .text_size(px(12.0))
                    .text_color(p.text_faint)
                    .child(t(lang, "launcher.no_accounts"))
            } else if !is_list {
                // Card View: true CSS 2-column grid (zero wrapping or misalignment!)
                div().grid().grid_cols(2).gap(px(8.0)).w_full().children(
                    accounts.iter().enumerate().map(|(idx, acct)| {
                        let selected = if is_tour_demo {
                            idx == 0
                        } else {
                            self.selected_account_id.as_deref() == Some(acct.id.as_str())
                        };
                        let acct_id_sel = acct.id.clone();
                        let acct_id_copy = acct.id.clone();
                        let acct_for_ctx = acct.clone();
                        let mask_key = format!("acct-card-{idx}");
                        let acct_masked = self.config.hide_account_names
                            && self.revealed_mask_id.as_deref() != Some(mask_key.as_str());
                        let name_shown = if acct_masked {
                            "••••••".to_string()
                        } else {
                            acct.display_name.clone()
                        };
                        let initial = if acct_masked {
                            "•".to_string()
                        } else {
                            acct.display_name
                                .chars()
                                .next()
                                .unwrap_or('?')
                                .to_uppercase()
                                .to_string()
                        };

                        let is_dragging = self.dragging_acct_idx == Some(idx);

                        div()
                            .id(SharedString::from(format!("acct-card-{idx}")))
                            .relative()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .min_w_0()
                            .gap(px(6.0))
                            .px(px(12.0))
                            .py(px(14.0))
                            .rounded(px(12.0))
                            .bg(if selected { p.accent_soft } else { p.surface })
                            .border_1()
                            .border_color(if is_dragging || selected {
                                p.accent
                            } else {
                                p.border
                            })
                            .when(is_dragging, |d| d.opacity(0.6))
                            .cursor_pointer()
                            .hover(|s| s.border_color(p.accent).bg(p.surface_hover))
                            .on_hover(cx.listener(move |this, hovered, _, cx| {
                                if !this.config.hide_account_names {
                                    return;
                                }
                                if *hovered {
                                    this.revealed_mask_id = Some(mask_key.clone());
                                } else if this.revealed_mask_id.as_deref()
                                    == Some(mask_key.as_str())
                                {
                                    this.revealed_mask_id = None;
                                }
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.dragging_acct_idx.is_some() {
                                    this.drag_move_account(idx, cx);
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_account_id = Some(acct_id_sel.clone());
                                this.context_menu = None;
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let x: f32 = ev.position.x.into();
                                    let y: f32 = ev.position.y.into();
                                    this.selected_account_id = Some(acct_for_ctx.id.clone());
                                    this.beans_menu_open = false;
                                    this.more_menu_open = false;
                                    this.otp_menu_open = false;
                                    this.popup_anim_gen = this.popup_anim_gen.wrapping_add(1);
                                    this.context_menu = Some(AccountContextMenuState {
                                        account: acct_for_ctx.clone(),
                                        x,
                                        y,
                                    });
                                    cx.notify();
                                }),
                            )
                            // Top-left drag-to-reorder grip (smooth live pointer drag)
                            .child(
                                div()
                                    .id(SharedString::from(format!("acct-card-up-{idx}")))
                                    .absolute()
                                    .top(px(6.0))
                                    .left(px(6.0))
                                    .p(px(3.0))
                                    .rounded(px(4.0))
                                    .opacity(if is_dragging { 1.0 } else { 0.45 })
                                    .cursor_grab()
                                    .hover(|s| s.opacity(1.0).bg(p.surface_hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.dragging_acct_idx = Some(idx);
                                            this.acct_drag_moved = false;
                                            cx.notify();
                                        }),
                                    )
                                    .child(icons::icon("grip", 10.0).text_color(p.text_faint)),
                            )
                            // Top-right copy SVG
                            .child(
                                div()
                                    .id(SharedString::from(format!("acct-card-cp-{idx}")))
                                    .absolute()
                                    .top(px(6.0))
                                    .right(px(6.0))
                                    .p(px(3.0))
                                    .rounded(px(4.0))
                                    .opacity(0.55)
                                    .hover(|s| s.opacity(1.0).bg(p.surface_hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        acct_cmd::copy_to_clipboard(acct_id_copy.clone());
                                        let msg =
                                            t(&this.config.language, "launcher.context.copied");
                                        this.push_toast(msg, ToastKind::Success, cx);
                                    }))
                                    .child(icons::icon("copy", 12.0).text_color(p.text_dim)),
                            )
                            // 38×38 bordered circular avatar (`AccountGrid.tsx`)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(38.0))
                                    .h(px(38.0))
                                    .rounded(px(99.0))
                                    .bg(p.surface_hover)
                                    .border_2()
                                    .border_color(if selected { p.accent } else { p.border })
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if selected { p.accent } else { p.text_dim })
                                    .child(initial),
                            )
                            // Centered account display name
                            .child(
                                div()
                                    .max_w_full()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .rounded(px(4.0))
                                    .when(acct_masked, |d| {
                                        d.px(px(7.0))
                                            .py(px(1.0))
                                            .bg(p.surface_hover)
                                            .text_color(p.text_faint)
                                    })
                                    .when(!acct_masked, |d| d.text_color(p.text))
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(name_shown),
                            )
                    }),
                )
            } else {
                // List View (`AccountGrid.tsx` ListItem with 正常 / 封鎖 status badge — ZERO inline menu shift!)
                div()
                    .flex()
                    .flex_col()
                    .gap(px(if compact { 3.0 } else { 5.0 }))
                    .w_full()
                    .children(accounts.iter().enumerate().map(|(idx, acct)| {
                        let selected = if is_tour_demo {
                            idx == 0
                        } else {
                            self.selected_account_id.as_deref() == Some(acct.id.as_str())
                        };
                        let banned = acct.status == "banned";
                        let acct_id_sel = acct.id.clone();
                        let acct_id_copy = acct.id.clone();
                        let acct_for_ctx = acct.clone();
                        let mask_key = format!("acct-list-{idx}");
                        let acct_masked = self.config.hide_account_names
                            && self.revealed_mask_id.as_deref() != Some(mask_key.as_str());
                        let name_shown = if acct_masked {
                            "••••••".to_string()
                        } else {
                            acct.display_name.clone()
                        };
                        let initial = if acct_masked {
                            "•".to_string()
                        } else {
                            acct.display_name
                                .chars()
                                .next()
                                .unwrap_or('?')
                                .to_uppercase()
                                .to_string()
                        };

                        let is_dragging = self.dragging_acct_idx == Some(idx);

                        div()
                            .id(SharedString::from(format!("acct-list-{idx}")))
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(if compact { 7.0 } else { 9.0 }))
                            .px(px(if compact { 8.0 } else { 12.0 }))
                            .py(px(if compact { 4.0 } else { 8.0 }))
                            .rounded(px(if compact { 6.0 } else { 8.0 }))
                            .bg(if selected {
                                p.accent_soft
                            } else if compact {
                                gpui::transparent_black()
                            } else {
                                p.surface
                            })
                            .border_1()
                            .border_color(if is_dragging || selected {
                                p.accent
                            } else if compact {
                                gpui::transparent_black()
                            } else {
                                p.border
                            })
                            .when(is_dragging, |d| d.opacity(0.6))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_hover(cx.listener(move |this, hovered, _, cx| {
                                if !this.config.hide_account_names {
                                    return;
                                }
                                if *hovered {
                                    this.revealed_mask_id = Some(mask_key.clone());
                                } else if this.revealed_mask_id.as_deref()
                                    == Some(mask_key.as_str())
                                {
                                    this.revealed_mask_id = None;
                                }
                                cx.notify();
                            }))
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.dragging_acct_idx.is_some() {
                                    this.drag_move_account(idx, cx);
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_account_id = Some(acct_id_sel.clone());
                                this.context_menu = None;
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let x: f32 = ev.position.x.into();
                                    let y: f32 = ev.position.y.into();
                                    this.selected_account_id = Some(acct_for_ctx.id.clone());
                                    this.beans_menu_open = false;
                                    this.more_menu_open = false;
                                    this.otp_menu_open = false;
                                    this.popup_anim_gen = this.popup_anim_gen.wrapping_add(1);
                                    this.context_menu = Some(AccountContextMenuState {
                                        account: acct_for_ctx.clone(),
                                        x,
                                        y,
                                    });
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("acct-list-up-{idx}")))
                                    .p(px(2.0))
                                    .opacity(if is_dragging { 1.0 } else { 0.4 })
                                    .cursor_grab()
                                    .hover(|s| s.opacity(1.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.dragging_acct_idx = Some(idx);
                                            this.acct_drag_moved = false;
                                            cx.notify();
                                        }),
                                    )
                                    .child(icons::icon("grip", 9.0).text_color(p.text_faint)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(if compact { 20.0 } else { 28.0 }))
                                    .h(px(if compact { 20.0 } else { 28.0 }))
                                    .flex_shrink_0()
                                    .rounded(px(99.0))
                                    .border_1()
                                    .border_color(if selected { p.accent } else { p.border })
                                    .text_color(if selected { p.accent } else { p.text_dim })
                                    .text_size(px(if compact { 10.0 } else { 11.5 }))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(initial),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .rounded(px(4.0))
                                            .when(acct_masked, |d| {
                                                d.px(px(6.0))
                                                    .py(px(1.0))
                                                    .bg(p.surface_hover)
                                                    .text_color(p.text_faint)
                                            })
                                            .when(!acct_masked, |d| d.text_color(p.text))
                                            .text_size(px(if compact { 11.0 } else { 12.0 }))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(name_shown),
                                    )
                                    .child(widgets::pill_badge(
                                        t(
                                            lang,
                                            if banned {
                                                "launcher.context.detail_banned"
                                            } else {
                                                "launcher.context.detail_normal"
                                            },
                                        ),
                                        if banned {
                                            rgba(0xef444420).into()
                                        } else {
                                            rgba(0x4ade801a).into()
                                        },
                                        if banned {
                                            rgb(0xf87171).into()
                                        } else {
                                            rgb(0x22c55e).into()
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("acct-list-cp-{idx}")))
                                    .p(px(3.0))
                                    .rounded(px(4.0))
                                    .opacity(0.6)
                                    .hover(|s| s.opacity(1.0).bg(p.surface_hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        acct_cmd::copy_to_clipboard(acct_id_copy.clone());
                                        let msg =
                                            t(&this.config.language, "launcher.context.copied");
                                        this.push_toast(msg, ToastKind::Success, cx);
                                    }))
                                    .child(icons::icon("copy", 12.0).text_color(p.text_faint)),
                            )
                    }))
            })
    }

    // -----------------------------------------------------------------------
    // Root-Level Clamped Floating Right-Click Context Menu (`AccountContextMenu.tsx`)
    // Renders at exact cursor coordinates, clamped to window bounds, ZERO layout shift!
    // -----------------------------------------------------------------------
    pub fn render_floating_context_menu(
        &self,
        ctx: &AccountContextMenuState,
        win_w: f32,
        win_h: f32,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let lang = &self.config.language;
        let compact = self.config.compact_ui;
        let acct = &ctx.account;
        let id_cp = acct.id.clone();
        let id_otp = acct.id.clone();
        let acct_rn = acct.clone();
        let acct_dt = acct.clone();

        // Clamp position cleanly inside window bounds so menu is NEVER clipped off-screen
        let est_w = if compact { 164.0 } else { 184.0 };
        let est_h = if compact { 256.0 } else { 310.0 };
        let left = ctx.x.min((win_w - est_w - 8.0).max(8.0)).max(8.0);
        let top = ctx.y.min((win_h - est_h - 8.0).max(38.0)).max(38.0);

        let sep_my = if compact { 2.5 } else { 4.0 };
        let menu = widgets::popup_menu_card(compact, p)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                widgets::popup_menu_item(
                    "ctx-copy",
                    "copy",
                    t(lang, "launcher.context.copy_account"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    acct_cmd::copy_to_clipboard(id_cp.clone());
                    this.context_menu = None;
                    let msg = t(&this.config.language, "launcher.context.copied");
                    this.push_toast(msg, ToastKind::Success, cx);
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-creds",
                    "key",
                    t(lang, "launcher.context.copy_credentials"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.copy_one_time_credentials(id_otp.clone(), cx);
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-rename",
                    "pencil",
                    t(lang, "launcher.context.edit_account"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    let name = acct_rn.display_name.clone();
                    this.rename_input.update(cx, |i, cx| i.set_text(name, cx));
                    this.account_rename_modal = Some(AccountRenameModal {
                        account: acct_rn.clone(),
                        sync_server: false,
                    });
                    cx.notify();
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-detail",
                    "file-text",
                    t(lang, "launcher.context.detail"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    let aid = acct_dt.id.clone();
                    this.account_detail_modal = Some(AccountDetailModal {
                        account: acct_dt.clone(),
                        create_time: None,
                    });
                    if let Some(sid) = this.active_session_id.clone() {
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let state = rt.state.clone();
                            let ct = rt
                                .spawn(async move {
                                    acct_cmd::get_account_create_time(sid, aid, &state)
                                        .await
                                        .unwrap_or_default()
                                })
                                .await
                                .unwrap_or_default();
                            let _ = this.update(cx, |app, cx| {
                                if let Some(m) = &mut app.account_detail_modal {
                                    m.create_time = Some(ct);
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .child(
                div()
                    .mx(px(10.0))
                    .my(px(sep_my))
                    .border_t_1()
                    .border_color(p.border),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-member",
                    "users",
                    t(lang, "launcher.context.member"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    if let Some(sid) = this.active_session_id.clone() {
                        let loading_msg = t(&this.config.language, "app.loading");
                        let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let rt2 = rt.clone();
                            let res = rt
                                .spawn(async move {
                                    browser_cmd::open_beanfun_browser(sid, None, rt2).await
                                })
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                app.dismiss_toast(tid, cx);
                                if let Ok(Err(e)) = res {
                                    let msg = app.err_msg(&e);
                                    app.push_toast(msg, ToastKind::Error, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-support",
                    "chat",
                    t(lang, "launcher.context.support"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    if let Some(sid) = this.active_session_id.clone() {
                        let loading_msg = t(&this.config.language, "app.loading");
                        let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let rt2 = rt.clone();
                            let res = rt
                                .spawn(
                                    async move { sys_cmd::open_customer_service(sid, rt2).await },
                                )
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                app.dismiss_toast(tid, cx);
                                if let Ok(Err(e)) = res {
                                    let msg = app.err_msg(&e);
                                    app.push_toast(msg, ToastKind::Error, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-email",
                    "mail",
                    t(lang, "launcher.context.email"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    if let Some(sid) = this.active_session_id.clone() {
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let state = rt.state.clone();
                            let em = rt
                                .spawn(async move { acct_cmd::get_auth_email(sid, &state).await })
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                match em {
                                    Ok(Ok(email)) => app.auth_email_modal = Some(email),
                                    Ok(Err(e)) => {
                                        let msg = app.err_msg(&e);
                                        app.push_toast(msg, ToastKind::Error, cx);
                                    }
                                    Err(e) => {
                                        let msg = app.err_text(&e.to_string());
                                        app.push_toast(msg, ToastKind::Error, cx);
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                })),
            )
            .child(
                div()
                    .mx(px(10.0))
                    .my(px(sep_my))
                    .border_t_1()
                    .border_color(p.border),
            )
            .child(
                widgets::popup_menu_item(
                    "ctx-website",
                    "globe",
                    t(lang, "launcher.context.website"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    if let Some(sid) = this.active_session_id.clone() {
                        let rt = this.rt.clone();
                        let rt2 = rt.clone();
                        rt.spawn(async move {
                            let _ = browser_cmd::open_beanfun_browser(
                                sid,
                                Some("https://maplestory.beanfun.com/".into()),
                                rt2,
                            )
                            .await;
                        });
                    }
                    cx.notify();
                })),
            );

        gpui::deferred(div().absolute().left(px(left)).top(px(top)).child(
            crate::ui::anim::popup_enter(menu, ("acct-ctx-pop", self.popup_anim_gen)),
        ))
        .with_priority(20)
        .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Full OTP Panel (`OtpPanel.tsx`)
    // -----------------------------------------------------------------------
    fn render_otp_panel(&self, _compact: bool, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let is_tour_demo = self.onboarding_spotlight() == Some("play") && self.sessions.is_empty();
        let current_otp = if is_tour_demo {
            Some("842916".to_string())
        } else {
            self.active_session_id
                .as_ref()
                .zip(self.selected_account_id.as_ref())
                .and_then(|(sid, id)| self.otp_by_account.get(&(sid.clone(), id.clone())))
                .map(|c| c.otp.clone())
        };
        let has_otp = current_otp.is_some();
        let copied = self.otp_copied && has_otp;
        // Match original `OtpPanel.tsx` monospace + wide letter spacing (`tracking-[4px]`)
        let raw_otp = current_otp
            .clone()
            .unwrap_or_else(|| "••••••••••".to_string());
        let otp_text: String = raw_otp
            .chars()
            .enumerate()
            .flat_map(|(i, c)| {
                (i > 0)
                    .then_some('\u{200a}')
                    .into_iter()
                    .chain(std::iter::once(c))
            })
            .collect();
        let otp_inset_shadow = vec![gpui::BoxShadow {
            color: gpui::rgba(0x00000030).into(),
            offset: gpui::point(px(0.0), px(2.0)),
            blur_radius: px(8.0),
            spread_radius: px(0.0),
            inset: true,
        }];

        let spot_play = self.onboarding_spotlight() == Some("play");
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .mx(px(12.0))
            .mb(px(12.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .when(spot_play, |d| {
                d.border_2()
                    .border_color(p.accent)
                    .shadow(p.accent_shadow(12.0, 0.0))
            })
            .when(!spot_play, |d| d.border_1().border_color(p.border))
            .bg(p.surface)
            // Header
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.text_dim)
                            .when(spot_play, |d| {
                                d.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(99.0))
                                        .bg(p.accent)
                                        .text_color(p.on_accent)
                                        .text_size(px(9.5))
                                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                        .child("③"),
                                )
                            })
                            .child(icons::icon("lock", 12.0).text_color(p.accent))
                            .child(t(lang, "launcher.otp")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(px(12.0))
                                    .text_color(p.text_faint)
                                    .child(t(lang, "launcher.auto_input")),
                            )
                            .child(
                                widgets::toggle_switch(
                                    "otp-auto-input",
                                    self.config.otp_auto_input,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = !this.config.otp_auto_input;
                                        this.config.otp_auto_input = next;
                                        this.set_config_field(
                                            "otpAutoInput",
                                            if next { "true" } else { "false" },
                                            cx,
                                        );
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            // Body: original `OtpPanel.tsx` monospace readout + unified gradient split button
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .id("otp-readout")
                            .relative()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(42.0))
                            .px(px(16.0))
                            .rounded(px(10.0))
                            .bg(if copied {
                                rgba(0x4ade800c).into()
                            } else {
                                gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.04)
                            })
                            .border_1()
                            .border_color(if copied {
                                rgba(0x4ade8066).into()
                            } else {
                                gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.08)
                            })
                            .when(has_otp && !copied, |d| d.shadow(otp_inset_shadow))
                            .when(has_otp, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.border_color(p.accent_border))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(code) = current_otp.clone() {
                                    acct_cmd::copy_to_clipboard(code);
                                    this.flash_otp_copied(cx);
                                    let msg = t(&this.config.language, "launcher.context.copied");
                                    this.push_toast(msg, ToastKind::Success, cx);
                                }
                            }))
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if copied {
                                        rgb(0x4ade80).into()
                                    } else if has_otp {
                                        p.accent
                                    } else {
                                        p.text_faint
                                    })
                                    .child(otp_text),
                            )
                            .child(
                                div().absolute().right(px(10.0)).child(
                                    icons::icon(if copied { "check" } else { "copy" }, 14.0)
                                        .text_color(if copied {
                                            rgb(0x4ade80).into()
                                        } else {
                                            p.text_faint
                                        }),
                                ),
                            ),
                    )
                    // Unified gradient split button (`OtpPanel.tsx`: ↻ | ▾)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(px(10.0))
                            .bg(p.accent_gradient())
                            .shadow(p.accent_shadow(10.0, 2.0))
                            .child(
                                div()
                                    .id("btn-get-otp")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(40.0))
                                    .h(px(42.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xffffff1a)))
                                    .active(|s| s.opacity(0.8))
                                    .on_click(cx.listener(|this, _, _, cx| this.fetch_otp(cx)))
                                    .child(if self.otp_busy {
                                        crate::ui::anim::spinner("otp-btn-spin", 16.0, p.on_accent)
                                    } else {
                                        icons::icon("refresh", 16.0)
                                            .text_color(p.on_accent)
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-otp-more")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(22.0))
                                    .h(px(42.0))
                                    .border_l_1()
                                    .border_color(rgba(0xffffff40))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xffffff1a)))
                                    .active(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.otp_menu_open = !this.otp_menu_open;
                                        this.beans_menu_open = false;
                                        this.more_menu_open = false;
                                        this.context_menu = None;
                                        if this.otp_menu_open {
                                            this.popup_anim_gen =
                                                this.popup_anim_gen.wrapping_add(1);
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        icons::icon("chevron-down", 10.0).text_color(p.on_accent),
                                    ),
                            ),
                    ),
            )
            // Upward OtpMoreMenu (`OtpMoreMenu`, animated & deferred)
            .when(self.otp_menu_open, |d| {
                d.child(
                    gpui::deferred(div().absolute().bottom(px(62.0)).right(px(14.0)).child(
                        crate::ui::anim::popup_enter(
                            self.render_otp_more_menu(false, p, cx),
                            ("otp-pop", self.popup_anim_gen),
                        ),
                    ))
                    .with_priority(10),
                )
            })
    }

    // -----------------------------------------------------------------------
    // Compact OTP Footer (`CompactMain.tsx`)
    // -----------------------------------------------------------------------
    fn render_compact_otp_footer(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let spot_play = self.onboarding_spotlight() == Some("play");
        let is_tour_demo = spot_play && self.sessions.is_empty();
        let current_otp = if is_tour_demo {
            Some("842916".to_string())
        } else {
            self.active_session_id
                .as_ref()
                .zip(self.selected_account_id.as_ref())
                .and_then(|(sid, id)| self.otp_by_account.get(&(sid.clone(), id.clone())))
                .map(|c| c.otp.clone())
        };
        let has_otp = current_otp.is_some();
        let copied = self.otp_copied && has_otp;
        let raw_otp = current_otp
            .clone()
            .unwrap_or_else(|| "••••••••".to_string());
        let otp_text: String = raw_otp
            .chars()
            .enumerate()
            .flat_map(|(i, c)| {
                (i > 0)
                    .then_some('\u{200a}')
                    .into_iter()
                    .chain(std::iter::once(c))
            })
            .collect();

        div()
            .relative()
            .flex()
            .flex_shrink_0()
            .items_stretch()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(7.0))
            .border_t_1()
            .border_color(if spot_play { p.accent } else { p.border })
            .child(
                div()
                    .id("cmp-otp-readout")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pl(px(if spot_play { 26.0 } else { 8.0 }))
                    .pr(px(26.0))
                    .rounded(px(8.0))
                    .bg(if copied {
                        rgba(0x4ade8014).into()
                    } else if has_otp {
                        gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.08)
                    } else {
                        p.surface
                    })
                    .when(spot_play, |d| {
                        d.border_2()
                            .border_color(p.accent)
                            .shadow(p.accent_shadow(10.0, 0.0))
                    })
                    .when(has_otp, |d| d.cursor_pointer().hover(|s| s.opacity(0.9)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(code) = current_otp.clone() {
                            acct_cmd::copy_to_clipboard(code);
                            this.flash_otp_copied(cx);
                            let msg = t(&this.config.language, "launcher.context.copied");
                            this.push_toast(msg, ToastKind::Success, cx);
                        }
                    }))
                    .when(spot_play, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(6.0))
                                .px(px(4.5))
                                .py(px(0.5))
                                .rounded(px(99.0))
                                .bg(p.accent)
                                .text_color(p.on_accent)
                                .text_size(px(9.0))
                                .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                .child("③"),
                        )
                    })
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family("Consolas")
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if copied {
                                rgb(0x4ade80).into()
                            } else if has_otp {
                                p.accent
                            } else {
                                p.text_faint
                            })
                            .child(otp_text),
                    )
                    .child(div().absolute().right(px(8.0)).child(
                        icons::icon(if copied { "check" } else { "copy" }, 11.0).text_color(
                            if copied {
                                rgb(0x4ade80).into()
                            } else {
                                p.text_faint
                            },
                        ),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_col()
                    .items_end()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(px(10.5))
                                    .text_color(p.text_faint)
                                    .child(t(lang, "launcher.auto_input")),
                            )
                            .child(
                                widgets::toggle_switch(
                                    "cmp-otp-auto",
                                    self.config.otp_auto_input,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = !this.config.otp_auto_input;
                                        this.config.otp_auto_input = next;
                                        this.set_config_field(
                                            "otpAutoInput",
                                            if next { "true" } else { "false" },
                                            cx,
                                        );
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(px(5.0))
                            .bg(gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.14))
                            .child(
                                div()
                                    .id("cmp-get-otp")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .h(px(18.0))
                                    .px(px(7.0))
                                    .whitespace_nowrap()
                                    .text_size(px(10.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.accent)
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.85))
                                    .on_click(cx.listener(|this, _, _, cx| this.fetch_otp(cx)))
                                    .child(if self.otp_busy {
                                        crate::ui::anim::spinner("cmp-otp-spin", 10.0, p.accent)
                                    } else {
                                        icons::icon("refresh", 10.0)
                                            .text_color(p.accent)
                                            .into_any_element()
                                    })
                                    .child(t(lang, "launcher.get_otp")),
                            )
                            .child(
                                div()
                                    .id("cmp-otp-more")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(16.0))
                                    .h(px(18.0))
                                    .border_l_1()
                                    .border_color(p.accent_border)
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.85))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.otp_menu_open = !this.otp_menu_open;
                                        this.beans_menu_open = false;
                                        this.more_menu_open = false;
                                        this.context_menu = None;
                                        if this.otp_menu_open {
                                            this.popup_anim_gen =
                                                this.popup_anim_gen.wrapping_add(1);
                                        }
                                        cx.notify();
                                    }))
                                    .child(icons::icon("chevron-down", 8.0).text_color(p.accent)),
                            ),
                    ),
            )
            .when(self.otp_menu_open, |d| {
                d.child(
                    gpui::deferred(div().absolute().bottom(px(42.0)).right(px(12.0)).child(
                        crate::ui::anim::popup_enter(
                            self.render_otp_more_menu(true, p, cx),
                            ("cmp-otp-pop", self.popup_anim_gen),
                        ),
                    ))
                    .with_priority(10),
                )
            })
    }

    // -----------------------------------------------------------------------
    // Floating Popup Menus (`PopupMenus.tsx`)
    // -----------------------------------------------------------------------
    fn render_beans_menu(&self, compact: bool, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let region = self
            .active_session()
            .map(|s| s.session.region.clone())
            .unwrap_or_else(|| format!("{:?}", self.config.region));

        widgets::popup_menu_card(compact, p)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                widgets::popup_menu_item(
                    "bm-refresh",
                    "refresh",
                    t(lang, "launcher.beans_refresh"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.beans_menu_open = false;
                    this.refresh_active_accounts(cx);
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "bm-topup",
                    "credit-card",
                    t(lang, "launcher.beans_topup"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.beans_menu_open = false;
                    if let Some(sid) = this.active_session_id.clone() {
                        let loading_msg = t(&this.config.language, "app.loading");
                        let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let rt2 = rt.clone();
                            let res = rt
                                .spawn(async move { sys_cmd::open_gash_popup(sid, rt2).await })
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                app.dismiss_toast(tid, cx);
                                if let Ok(Err(e)) = res {
                                    let msg = app.err_msg(&e);
                                    app.push_toast(msg, ToastKind::Error, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .when(region == "TW", |d| {
                d.child(
                    widgets::popup_menu_item(
                        "bm-exch",
                        "gift",
                        t(lang, "launcher.beans_exchange"),
                        false,
                        compact,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.beans_menu_open = false;
                        if let Some(sid) = this.active_session_id.clone() {
                            let loading_msg = t(&this.config.language, "app.loading");
                            let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                            let rt = this.rt.clone();
                            let title = t(&this.config.language, "launcher.beans_exchange");
                            cx.spawn(async move |this, cx| {
                                let rt2 = rt.clone();
                                let res = rt
                                    .spawn(async move {
                                        sys_cmd::open_auth_popup(
                                            sid,
                                            "https://m.beanfun.com/Deposite".into(),
                                            title,
                                            rt2,
                                        )
                                        .await
                                    })
                                    .await;
                                let _ = this.update(cx, |app, cx| {
                                    app.dismiss_toast(tid, cx);
                                    if let Ok(Err(e)) = res {
                                        let msg = app.err_msg(&e);
                                        app.push_toast(msg, ToastKind::Error, cx);
                                    }
                                });
                            })
                            .detach();
                        }
                        cx.notify();
                    })),
                )
            })
    }

    fn render_more_menu(
        &self,
        include_logout: bool,
        compact: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = &self.config.language;
        widgets::popup_menu_card(compact, p)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                widgets::popup_menu_item(
                    "mm-member",
                    "users",
                    t(lang, "launcher.member_center"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.more_menu_open = false;
                    if let Some(sid) = this.active_session_id.clone() {
                        let loading_msg = t(&this.config.language, "app.loading");
                        let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let rt2 = rt.clone();
                            let res = rt
                                .spawn(async move {
                                    browser_cmd::open_beanfun_browser(sid, None, rt2).await
                                })
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                app.dismiss_toast(tid, cx);
                                if let Ok(Err(e)) = res {
                                    let msg = app.err_msg(&e);
                                    app.push_toast(msg, ToastKind::Error, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .child(
                widgets::popup_menu_item(
                    "mm-cs",
                    "chat",
                    t(lang, "launcher.support"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.more_menu_open = false;
                    if let Some(sid) = this.active_session_id.clone() {
                        let loading_msg = t(&this.config.language, "app.loading");
                        let tid = this.push_toast(loading_msg, ToastKind::Loading, cx);
                        let rt = this.rt.clone();
                        cx.spawn(async move |this, cx| {
                            let rt2 = rt.clone();
                            let res = rt
                                .spawn(
                                    async move { sys_cmd::open_customer_service(sid, rt2).await },
                                )
                                .await;
                            let _ = this.update(cx, |app, cx| {
                                app.dismiss_toast(tid, cx);
                                if let Ok(Err(e)) = res {
                                    let msg = app.err_msg(&e);
                                    app.push_toast(msg, ToastKind::Error, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })),
            )
            .when(include_logout, |d| {
                d.child(
                    div()
                        .mx(px(10.0))
                        .my(px(4.0))
                        .border_t_1()
                        .border_color(p.border),
                )
                .child(
                    widgets::popup_menu_item(
                        "mm-logout",
                        "logout",
                        t(lang, "launcher.logout"),
                        true,
                        compact,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more_menu_open = false;
                        this.show_logout_confirm = true;
                        cx.notify();
                    })),
                )
            })
    }

    fn render_otp_more_menu(
        &self,
        compact: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = &self.config.language;
        widgets::popup_menu_card(compact, p)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                widgets::popup_menu_item(
                    "otp-mm-creds",
                    "key",
                    t(lang, "launcher.context.copy_credentials"),
                    false,
                    compact,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.otp_menu_open = false;
                    if let Some(aid) = this.selected_account_id.clone() {
                        this.copy_one_time_credentials(aid, cx);
                    }
                    cx.notify();
                })),
            )
    }
}
