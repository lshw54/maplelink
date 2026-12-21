//! Global toasts & modal stack for `MapleLinkApp`.

use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};

use crate::commands::{
    account as acct_cmd, auth as auth_cmd, launcher as launch_cmd, system as sys_cmd,
    update as upd_cmd,
};
use crate::i18n::{t, tf};
use crate::ui::app::MapleLinkApp;
use crate::ui::state::*;
use crate::ui::theme::Palette;
use crate::ui::widgets::{checkbox, danger_btn, modal_backdrop, primary_btn, secondary_btn};

impl MapleLinkApp {
    pub fn render_toasts(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        if self.toasts.is_empty() {
            return div();
        }
        div()
            .absolute()
            .bottom(px(32.0))
            .right(px(12.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.0))
            .children(self.toasts.iter().map(|toast| {
                let id = toast.id;
                let (border, fg, icon_name) = match toast.kind {
                    ToastKind::Success => (gpui::rgba(0x22c55e66).into(), p.success, "check"),
                    ToastKind::Error => (p.danger, p.danger, "info"),
                    ToastKind::Loading => (p.accent_border, p.accent, "refresh"),
                    ToastKind::Info => (p.border, p.text_dim, "info"),
                };
                crate::ui::anim::toast_enter(
                    div()
                        .id(SharedString::from(format!("toast-{id}")))
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .max_w(px(296.0))
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(8.0))
                        .bg(p.bg)
                        .border_1()
                        .border_color(border)
                        .shadow(vec![gpui::BoxShadow {
                            color: gpui::rgba(0x00000070).into(),
                            offset: gpui::point(px(0.0), px(6.0)),
                            blur_radius: px(18.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismiss_toast(id, cx);
                        }))
                        .child(div().mt(px(1.5)).flex_shrink_0().child(
                            if matches!(toast.kind, ToastKind::Loading) {
                                crate::ui::anim::spinner(("toast-spin", id), 13.0, fg)
                            } else {
                                crate::ui::icons::icon(icon_name, 13.0)
                                    .text_color(fg)
                                    .into_any_element()
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .text_color(p.text)
                                .child(toast.message.clone()),
                        )
                        .child(
                            div().mt(px(2.0)).flex_shrink_0().child(
                                crate::ui::icons::icon("close", 10.0).text_color(p.text_faint),
                            ),
                        ),
                    ("toast-anim", id),
                )
            }))
    }

    pub fn render_modals(&self, p: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();

        if self.announcement_open {
            out.push(self.render_announcement_modal(p, cx).into_any_element());
        }
        if self.onboarding_open {
            out.push(self.render_onboarding_modal(p, cx).into_any_element());
        }
        if self.close_prompt {
            out.push(self.render_close_dialog(p, cx).into_any_element());
        }
        if self.update.dialog_open && self.update.available.is_some() {
            out.push(self.render_update_dialog(p, cx).into_any_element());
        }
        if self.rename_check.is_some() {
            out.push(self.render_beanfun_rename_dialog(p, cx).into_any_element());
        }
        if self.patcher_info.is_some() {
            out.push(self.render_patcher_killed_modal(p, cx).into_any_element());
        }
        if self.classic_accounts.is_some() {
            out.push(self.render_classic_accounts_modal(p, cx).into_any_element());
        }
        if self.classic_status != ClassicStatus::Idle {
            out.push(self.render_classic_status_modal(p, cx).into_any_element());
        }
        if self.show_classic_check_modal {
            out.push(self.render_classic_check_modal(p, cx).into_any_element());
        }
        if self.show_relaunch_confirm {
            out.push(self.render_relaunch_confirm_modal(p, cx).into_any_element());
        }
        if self.show_logout_confirm {
            out.push(self.render_logout_confirm_modal(p, cx).into_any_element());
        }
        if self.show_cafe_confirm {
            out.push(self.render_cafe_confirm_modal(p, cx).into_any_element());
        }
        if self.show_add_account_dialog {
            out.push(self.render_add_account_modal(p, cx).into_any_element());
        }
        if self.account_rename_modal.is_some() {
            out.push(self.render_account_rename_modal(p, cx).into_any_element());
        }
        if self.account_detail_modal.is_some() {
            out.push(self.render_account_detail_modal(p, cx).into_any_element());
        }
        if self.auth_email_modal.is_some() {
            out.push(self.render_auth_email_modal(p, cx).into_any_element());
        }
        if self.show_enter_prompt {
            out.push(self.render_enter_prompt_modal(p, cx).into_any_element());
        }
        if self.transfer.export_open {
            out.push(self.render_export_modal(p, cx).into_any_element());
        }
        if self.transfer.import_path.is_some() {
            out.push(self.render_import_modal(p, cx).into_any_element());
        }
        if self.toolbox.confirm_cache_cleanup {
            out.push(self.render_cleanup_confirm_modal(p, cx).into_any_element());
        }
        if self.toolbox.confirm_reset_webview {
            out.push(
                self.render_reset_webview_confirm_modal(p, cx)
                    .into_any_element(),
            );
        }

        out
    }

    fn modal_card(p: &Palette, max_w: f32) -> gpui::Div {
        div()
            .w_full()
            .max_w(px(max_w))
            .max_h(px(520.0))
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(p.tb_card)
            .border_1()
            .border_color(p.tb_border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
    }

    // -----------------------------------------------------------------------
    // 1. Announcement Modal (`AnnouncementModal.tsx` + `AnnouncementBody.tsx`)
    // -----------------------------------------------------------------------
    fn render_announcement_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let forced = self.announcement_forced;
        let locked = forced && self.announcement_countdown > 0;
        let btn_label = if !forced {
            t(lang, "announcement.close")
        } else if locked {
            tf(
                lang,
                "announcement.reading",
                &[("seconds", &self.announcement_countdown.to_string())],
            )
        } else {
            t(lang, "announcement.dismiss")
        };

        let release_link = |id: &'static str, name: &'static str, url: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .gap(px(1.0))
                .cursor_pointer()
                .hover(|s| s.opacity(0.82))
                .on_click(move |_, _, _| {
                    let _ = sys_cmd::open_external(url);
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_faint)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .child(url),
                )
        };

        modal_backdrop("modal-announcement")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if !locked {
                        if forced {
                            this.close_announcement_modal(window, cx);
                        } else {
                            this.announcement_open = false;
                            this.sync_window_size(window);
                            cx.notify();
                        }
                    }
                }),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(540.0))
                    .max_h(px(560.0))
                    .rounded(px(16.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .shadow_lg()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Header
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(24.0))
                            .py(px(16.0))
                            .border_b_1()
                            .border_color(p.tb_border)
                            .child(crate::ui::icons::icon("megaphone", 16.0).text_color(p.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(15.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "announcement.download_source.title")),
                            )
                            .when(!locked, |d| {
                                d.child(
                                    div()
                                        .id("ann-x")
                                        .p(px(4.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if forced {
                                                this.close_announcement_modal(window, cx);
                                            } else {
                                                this.announcement_open = false;
                                                this.sync_window_size(window);
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            crate::ui::icons::icon("close", 12.0)
                                                .text_color(p.text_faint),
                                        ),
                                )
                            }),
                    )
                    // Scrollable body (`AnnouncementBody.tsx`)
                    .child(
                        div()
                            .id("ann-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .px(px(24.0))
                            .py(px(18.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(p.text)
                                    .child(t(lang, "announcement.download_source.intro")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .px(px(16.0))
                                    .py(px(12.0))
                                    .rounded(px(12.0))
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.tb_border)
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(p.text)
                                            .child(t(lang, "announcement.download_source.rule")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(release_link(
                                                "ann-rel-ml",
                                                "MapleLink",
                                                "https://github.com/lshw54/maplelink/releases",
                                            ))
                                            .child(release_link(
                                                "ann-rel-bf",
                                                "Beanfun",
                                                "https://github.com/pungin/Beanfun/releases",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.text_dim)
                                    .child(t(lang, "announcement.download_source.tell")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "announcement.download_source.act")),
                            ),
                    )
                    // Full-width Action Footer (`AnnouncementModal.tsx`)
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(24.0))
                            .py(px(14.0))
                            .border_t_1()
                            .border_color(p.tb_border)
                            .child(
                                primary_btn("ann-confirm", btn_label, p, locked)
                                    .w_full()
                                    .h(px(38.0))
                                    .text_size(px(13.0))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !locked {
                                            if forced {
                                                this.close_announcement_modal(window, cx);
                                            } else {
                                                this.announcement_open = false;
                                                this.sync_window_size(window);
                                                cx.notify();
                                            }
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn close_announcement_modal(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        self.announcement_open = false;
        self.announcement_forced = false;
        self.announcement_countdown = 0;
        let _ = sys_cmd::announcement_mark_seen(ANNOUNCEMENT_ID, &rt);
        if self.onboarding_pending {
            self.onboarding_pending = false;
            self.onboarding_open = true;
            self.onboarding_step = 0;
        }
        self.sync_window_size(window);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // 2. Onboarding Guide Overlay (full-panel below 34px titlebar + real UI pointers)
    // -----------------------------------------------------------------------
    fn render_onboarding_titlebar_pointer(&self, key: &str, p: &Palette) -> Option<gpui::Div> {
        let lang = &self.config.language;
        // Exact horizontal center (distance from right edge) of each 34×34 titlebar button:
        // close: 0..34, min: 34..68, toolbox: 68..102 (85), client: 102..136 (119),
        // region: 136..170 (153), classic: 170..204 (187).
        let (center_from_right, label): (f32, String) = match key {
            "login" => (153.0, "HK / TW".to_string()),
            "toolbox" => (85.0, t(lang, "toolbox.tabs.settings")),
            "classic" => (187.0, t(lang, "launcher.game_classic")),
            _ => return None,
        };

        Some(
            div()
                .relative()
                .w_full()
                .h(px(32.0))
                .flex_shrink_0()
                // Centered container pinned to exact titlebar button center
                .child(
                    div()
                        .absolute()
                        .top(px(0.0))
                        .right(px(center_from_right - 55.0))
                        .w(px(110.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(crate::ui::icons::icon("chevron-up", 11.0).text_color(p.accent))
                        .child(
                            div()
                                .mt(px(-2.0))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(99.0))
                                .bg(p.accent_soft)
                                .border_1()
                                .border_color(p.accent_border)
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(p.accent)
                                .whitespace_nowrap()
                                .child(label),
                        ),
                ),
        )
    }

    fn render_onboarding_spot_preview(&self, key: &str, p: &Palette) -> Option<gpui::Div> {
        let lang = &self.config.language;
        let card = || {
            div()
                .w_full()
                .max_w(px(300.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(10.0))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
        };

        match key {
            "login" => Some(
                card()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    // Login method pills
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(p.accent_soft)
                                    .border_1()
                                    .border_color(p.accent_border)
                                    .text_size(px(10.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child(t(lang, "login.password")),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.0))
                                    .text_color(p.text_dim)
                                    .child("QR Code"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.0))
                                    .text_color(p.text_dim)
                                    .child("GamaPass"),
                            ),
                    )
                    // Multi-session tab bar highlighting "+"
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(9.5))
                                    .text_color(p.text_faint)
                                    .child(format!("{} 1", t(lang, "login.username"))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(20.0))
                                    .h(px(18.0))
                                    .rounded(px(5.0))
                                    .bg(p.accent_soft)
                                    .border_1()
                                    .border_color(p.accent)
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                    .text_color(p.accent)
                                    .child("+"),
                            ),
                    ),
            ),
            "play" => Some(
                card()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    // Left 40%: Play orb (Step 2)
                    .child(
                        div()
                            .w(px(96.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(99.0))
                                    .bg(p.accent_soft)
                                    .text_size(px(9.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("②"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(99.0))
                                    .bg(p.play_gradient())
                                    .text_size(px(9.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.on_accent)
                                    .whitespace_nowrap()
                                    .child(t(lang, "launcher.play")),
                            ),
                    )
                    // Right 60%: Account list (Step 1) + OTP strip
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(p.accent_soft)
                                    .border_1()
                                    .border_color(p.accent)
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.accent)
                                            .child(format!("① {}", t(lang, "login.username"))),
                                    )
                                    .child(
                                        crate::ui::icons::icon("check", 10.0).text_color(p.accent),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.border)
                                    .child(
                                        div()
                                            .text_size(px(9.5))
                                            .text_color(p.text_dim)
                                            .child("OTP · ••••••"),
                                    )
                                    .child(
                                        crate::ui::icons::icon("copy", 10.0)
                                            .text_color(p.text_faint),
                                    ),
                            ),
                    ),
            ),
            "toolbox" => Some(
                card()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.0))
                    .children(
                        [
                            ("toolbox", t(lang, "toolbox.tabs.tools")),
                            ("users", t(lang, "toolbox.tabs.account_manager")),
                            ("settings", t(lang, "toolbox.tabs.settings")),
                            ("info", t(lang, "toolbox.tabs.about")),
                        ]
                        .into_iter()
                        .map(|(ic, lbl)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .px(px(6.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(p.bg)
                                .border_1()
                                .border_color(p.border)
                                .child(crate::ui::icons::icon(ic, 10.0).text_color(p.accent))
                                .child(
                                    div()
                                        .text_size(px(9.5))
                                        .text_color(p.text_dim)
                                        .whitespace_nowrap()
                                        .child(lbl),
                                )
                        }),
                    ),
            ),
            "cafe" => Some(
                card()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(p.danger_soft)
                            .border_1()
                            .border_color(p.danger)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(12.0))
                                    .h(px(12.0))
                                    .rounded(px(3.0))
                                    .bg(p.danger)
                                    .child(
                                        crate::ui::icons::icon("check", 8.0)
                                            .text_color(p.on_accent),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.danger)
                                    .child(t(lang, "login.cafe_mode")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(10.0))
                            .text_color(p.text_faint)
                            .child(crate::ui::icons::icon("trash", 11.0).text_color(p.danger)),
                    ),
            ),
            _ => None,
        }
    }

    fn render_onboarding_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let total = ONBOARDING_PAGES.len();
        let step = self.onboarding_step.min(total - 1);
        let (key, icon_name) = ONBOARDING_PAGES[step];
        let title = t(lang, &format!("onboarding.{key}_title"));
        let desc = t(lang, &format!("onboarding.{key}_body"));
        let is_last = step + 1 >= total;
        let pointer = self.render_onboarding_titlebar_pointer(key, p);
        let preview = self.render_onboarding_spot_preview(key, p);

        // Full-panel overlay starting below the 34px titlebar (matches original OnboardingModal.tsx)
        div()
            .id("modal-onboarding")
            .absolute()
            .top(px(34.0))
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .bg(gpui::hsla(p.bg.h, p.bg.s, p.bg.l, 0.98))
            .border_t_1()
            .border_color(p.border)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            // Optional real-position titlebar pointer strip
            .when_some(pointer, |d, ptr| d.child(ptr))
            // Header bar: uppercase title + step count on left, subtle Skip link on right
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(18.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text_dim)
                                    .child(t(lang, "onboarding.title")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.text_faint)
                                    .child(format!("{} / {total}", step + 1)),
                            ),
                    )
                    .child(
                        div()
                            .id("ob-skip")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .text_size(px(11.0))
                            .text_color(p.text_faint)
                            .cursor_pointer()
                            .hover(|s| s.text_color(p.accent).bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.finish_onboarding(cx);
                            }))
                            .child(t(lang, "onboarding.skip")),
                    ),
            )
            // Centered main content (icon badge + title + visual UI spot + bullet list)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .px(px(20.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(46.0))
                            .h(px(46.0))
                            .rounded(px(14.0))
                            .bg(p.accent_soft)
                            .border_1()
                            .border_color(p.accent_border)
                            .child(crate::ui::icons::icon(icon_name, 20.0).text_color(p.accent)),
                    )
                    .child(
                        div()
                            .max_w(px(360.0))
                            .text_size(px(14.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(p.text)
                            .text_center()
                            .child(title),
                    )
                    .when_some(preview, |d, card| d.child(card))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(320.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(desc.lines().filter(|l| !l.trim().is_empty()).map(|line| {
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .mt(px(6.0))
                                            .w(px(4.5))
                                            .h(px(4.5))
                                            .rounded(px(99.0))
                                            .bg(p.accent)
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(p.text_dim)
                                            .child(line.to_string()),
                                    )
                            })),
                    ),
            )
            // Bottom bar: Back on left, clickable progress dots in center, Next/Done on right
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(18.0))
                    .pt(px(8.0))
                    .pb(px(16.0))
                    .flex_shrink_0()
                    .child(if step > 0 {
                        secondary_btn("ob-prev", t(lang, "onboarding.back"), p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.onboarding_step = this.onboarding_step.saturating_sub(1);
                                cx.notify();
                            }))
                            .into_any_element()
                    } else {
                        div().w(px(58.0)).into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .children((0..total).map(|i| {
                                div()
                                    .id(("ob-dot", i))
                                    .w(if i == step { px(16.0) } else { px(6.0) })
                                    .h(px(6.0))
                                    .rounded(px(99.0))
                                    .bg(if i == step { p.accent } else { p.surface_hover })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.onboarding_step = i;
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(
                        primary_btn(
                            "ob-next",
                            if is_last {
                                t(lang, "onboarding.done")
                            } else {
                                t(lang, "onboarding.next")
                            },
                            p,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !is_last {
                                this.onboarding_step += 1;
                                cx.notify();
                            } else {
                                this.finish_onboarding(cx);
                            }
                        })),
                    ),
            )
    }

    fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding_open = false;
        let _ = sys_cmd::onboarding_mark_seen(ONBOARDING_ID, &self.rt);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // 3. Close Confirmation Dialog
    // -----------------------------------------------------------------------
    fn render_close_dialog(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-close").child(
            Self::modal_card(p, 320.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(t(lang, "close_dialog.title")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "close_dialog.message")),
                )
                .child(
                    checkbox(
                        "close-remember",
                        t(lang, "close_dialog.remember"),
                        self.close_remember,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_remember = !this.close_remember;
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("close-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.close_prompt = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            secondary_btn("close-tray", t(lang, "close_dialog.tray"), p).on_click(
                                cx.listener(|this, _, window, cx| {
                                    if this.close_remember {
                                        this.set_config_field("closeBehavior", "tray", cx);
                                    }
                                    this.close_prompt = false;
                                    this.hide_main_to_tray(window);
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            danger_btn("close-quit", t(lang, "close_dialog.quit"), p).on_click(
                                cx.listener(|this, _, window, cx| {
                                    if this.close_remember {
                                        this.set_config_field("closeBehavior", "quit", cx);
                                    }
                                    this.close_prompt = false;
                                    this.quit_app(window, cx);
                                }),
                            ),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 4. Update Dialog (`UpdateDialog.tsx`)
    // -----------------------------------------------------------------------
    fn render_update_dialog(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let info = self.update.available.as_ref().unwrap();
        let ver = info.version.clone();
        let is_prerelease = info.is_prerelease;
        let notes = info.changelog.clone();
        let url = info.download_url.clone();
        let probing = self.update.status == UpdateStatus::Probing;
        let in_progress = matches!(
            self.update.status,
            UpdateStatus::Probing | UpdateStatus::Downloading
        );
        let done = self.update.status == UpdateStatus::Done;
        let pct = if self.update.total > 0 {
            ((self.update.downloaded as f64 / self.update.total as f64) * 100.0).min(100.0)
        } else {
            0.0
        };

        let fmt_bytes = |b: u64| -> String {
            if b < 1024 {
                format!("{b} B")
            } else if b < 1024 * 1024 {
                format!("{:.1} KB", b as f64 / 1024.0)
            } else {
                format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
            }
        };
        let fmt_speed = |bps: u64| -> String {
            if bps < 1024 {
                format!("{bps} B/s")
            } else if bps < 1024 * 1024 {
                format!("{:.1} KB/s", bps as f64 / 1024.0)
            } else {
                format!("{:.1} MB/s", bps as f64 / (1024.0 * 1024.0))
            }
        };

        modal_backdrop("modal-update")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.update.dialog_open = false;
                    this.sync_window_size(window);
                    cx.notify();
                }),
            )
            .child(
                Self::modal_card(p, 400.0)
                    .gap(px(14.0))
                    // Modal title + close X
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "update.title")),
                            )
                            .child(
                                div()
                                    .id("upd-x")
                                    .p(px(4.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update.dialog_open = false;
                                        this.sync_window_size(window);
                                        cx.notify();
                                    }))
                                    .child(
                                        crate::ui::icons::icon("close", 12.0)
                                            .text_color(p.text_faint),
                                    ),
                            ),
                    )
                    // Version Hero (`UpdateDialog.tsx`)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded(px(10.0))
                                    .bg(p.accent_gradient())
                                    .shadow(p.accent_shadow(12.0, 2.0))
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.on_accent)
                                    .child("↑"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(14.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(p.text)
                                            .child(format!("v{ver}"))
                                            .when(is_prerelease, |d| {
                                                d.child(crate::ui::widgets::pill_badge(
                                                    "PRE".to_string(),
                                                    p.accent_soft,
                                                    p.accent,
                                                ))
                                            }),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(p.text_dim).child(
                                        if done {
                                            t(lang, "update.restart_required")
                                        } else {
                                            t(lang, "update.new_version_available")
                                        },
                                    )),
                            ),
                    )
                    // Changelog (hidden during download / done, matching `UpdateDialog.tsx`)
                    .when(!done && !in_progress && !notes.is_empty(), |d| {
                        d.child(
                            div()
                                .id("upd-notes")
                                .max_h(px(140.0))
                                .overflow_y_scroll()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(p.surface)
                                .border_1()
                                .border_color(p.tb_border)
                                .text_size(px(11.0))
                                .text_color(p.text_dim)
                                .child(notes),
                        )
                    })
                    // Probing & Download progress (immediate visual feedback on click!)
                    .when(in_progress, |d| {
                        let waiting_first_byte = probing || self.update.downloaded == 0;
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(if waiting_first_byte {
                                    div()
                                        .w_full()
                                        .h(px(8.0))
                                        .rounded(px(99.0))
                                        .bg(p.surface)
                                        .overflow_hidden()
                                        .child(crate::ui::anim::shimmer_bar(
                                            "upd-probe-shimmer",
                                            368.0,
                                            8.0,
                                            p.surface,
                                            p.accent,
                                        ))
                                        .into_any_element()
                                } else {
                                    div()
                                        .w_full()
                                        .h(px(8.0))
                                        .rounded(px(99.0))
                                        .bg(p.surface)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(gpui::relative((pct / 100.0) as f32))
                                                .rounded(px(99.0))
                                                .bg(p.accent_gradient()),
                                        )
                                        .into_any_element()
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.0))
                                        .text_color(p.text_dim)
                                        .child(if waiting_first_byte {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(crate::ui::anim::spinner(
                                                    "upd-probe-spin",
                                                    12.0,
                                                    p.accent,
                                                ))
                                                .child(t(lang, "update.probing_mirrors"))
                                                .into_any_element()
                                        } else {
                                            let size_txt = if self.update.total > 0 {
                                                format!(
                                                    "{} / {} · {:.0}%",
                                                    fmt_bytes(self.update.downloaded),
                                                    fmt_bytes(self.update.total),
                                                    pct
                                                )
                                            } else {
                                                fmt_bytes(self.update.downloaded)
                                            };
                                            div()
                                                .font_family("Consolas")
                                                .child(size_txt)
                                                .into_any_element()
                                        })
                                        .when(!waiting_first_byte, |row| {
                                            row.child(
                                                div()
                                                    .font_family("Consolas")
                                                    .child(fmt_speed(self.update.speed)),
                                            )
                                        }),
                                )
                                .child(div().text_size(px(10.0)).text_color(p.text_faint).child(
                                    format!(
                                        "{}: {}",
                                        t(lang, "update.method"),
                                        if self.update.use_proxy {
                                            t(lang, "update.method_proxy")
                                        } else {
                                            t(lang, "update.method_direct")
                                        }
                                    ),
                                )),
                        )
                    })
                    // Error banner
                    .when_some(self.update.error.clone(), |d, err| {
                        d.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(p.danger_soft)
                                .text_size(px(11.0))
                                .text_color(p.danger)
                                .child(err),
                        )
                    })
                    // Mirror checkbox (before download starts)
                    .when(!in_progress && !done, |d| {
                        d.child(
                            checkbox(
                                "upd-proxy",
                                t(lang, "update.use_mirror"),
                                self.update.use_proxy,
                                p,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update.use_proxy = !this.update.use_proxy;
                                cx.notify();
                            })),
                        )
                    })
                    // Actions (`UpdateDialog.tsx`)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                secondary_btn(
                                    "upd-later",
                                    if done {
                                        t(lang, "update.restart_later")
                                    } else if in_progress {
                                        t(lang, "update.background")
                                    } else {
                                        t(lang, "update.skip")
                                    },
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.update.dialog_open = false;
                                        this.sync_window_size(window);
                                        cx.notify();
                                    },
                                )),
                            )
                            .when(done, |d| {
                                d.child(
                                    primary_btn("upd-restart", t(lang, "update.restart"), p, false)
                                        .on_click(cx.listener(|this, _, _, _| {
                                            let rt = this.rt.clone();
                                            rt.spawn(async move {
                                                let _ = upd_cmd::restart_app().await;
                                            });
                                        })),
                                )
                            })
                            .when(!done && !in_progress, |d| {
                                let disabled = url.is_empty();
                                d.child(
                                    primary_btn(
                                        "upd-download",
                                        t(lang, "update.download"),
                                        p,
                                        disabled,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if url.is_empty()
                                                || matches!(
                                                    this.update.status,
                                                    UpdateStatus::Probing
                                                        | UpdateStatus::Downloading
                                                )
                                            {
                                                return;
                                            }
                                            this.update.status = UpdateStatus::Probing;
                                            this.update.downloaded = 0;
                                            this.update.total = 0;
                                            this.update.speed = 0;
                                            this.update.error = None;
                                            cx.notify();

                                            let rt = this.rt.clone();
                                            let u = url.clone();
                                            let proxy = this.update.use_proxy;
                                            cx.spawn(async move |this, cx| {
                                                let rt2 = rt.clone();
                                                let res = rt
                                                    .spawn(async move {
                                                        upd_cmd::apply_update(rt2, u, Some(proxy))
                                                            .await
                                                    })
                                                    .await;
                                                let _ = this.update(cx, |app, cx| match res {
                                                    Ok(Ok(_)) => {
                                                        app.update.status = UpdateStatus::Done;
                                                        cx.notify();
                                                    }
                                                    Ok(Err(e)) => {
                                                        app.update.status = UpdateStatus::Error;
                                                        app.update.error = Some(app.err_msg(&e));
                                                        cx.notify();
                                                    }
                                                    Err(_) => {
                                                        app.update.status = UpdateStatus::Error;
                                                        app.update.error = Some(t(
                                                            &app.config.language,
                                                            "errors.UPD_DOWNLOAD_FAILED",
                                                        ));
                                                        cx.notify();
                                                    }
                                                });
                                            })
                                            .detach();
                                        },
                                    )),
                                )
                            }),
                    ),
            )
    }

    // -----------------------------------------------------------------------
    // 5. Beanfun.exe Rename Dialog (China-IP accelerator)
    // -----------------------------------------------------------------------
    fn render_beanfun_rename_dialog(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let check = self.rename_check.as_ref().unwrap();
        let desc = tf(
            lang,
            "beanfun_rename.message",
            &[
                ("current", &check.current_name),
                ("target", &check.target_name),
            ],
        );

        modal_backdrop("modal-rename-exe").child(
            Self::modal_card(p, 350.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "beanfun_rename.title")),
                )
                .child(div().text_size(px(12.0)).text_color(p.text).child(desc))
                .child(
                    checkbox(
                        "rn-dont-ask",
                        t(lang, "beanfun_rename.dont_ask"),
                        self.rename_dont_ask,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rename_dont_ask = !this.rename_dont_ask;
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("rn-later", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if this.rename_dont_ask {
                                        this.set_config_field("beanfunRenameDismissed", "true", cx);
                                    }
                                    this.rename_check = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("rn-apply", t(lang, "beanfun_rename.confirm"), p, false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let res = rt
                                            .spawn(async move { sys_cmd::apply_beanfun_rename() })
                                            .await;
                                        if let Ok(Err(e)) = res {
                                            let _ = this.update(cx, |app, cx| {
                                                let msg = app.err_msg(&e);
                                                app.push_toast(msg, ToastKind::Error, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 6. Patcher Killed Modal
    // -----------------------------------------------------------------------
    fn render_patcher_killed_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let info = self.patcher_info.as_ref().unwrap();
        let body = format!(
            "{}\n{}: {} · {}: {}",
            t(lang, "launcher.patcher_killed"),
            t(lang, "launcher.patcher_client_ver"),
            info.client_version,
            t(lang, "launcher.patcher_server_ver"),
            info.server_version,
        );

        modal_backdrop("modal-patcher").child(
            Self::modal_card(p, 350.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.patcher_title")),
                )
                .child(div().text_size(px(12.0)).text_color(p.text).child(body))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("patcher-ok", t(lang, "common.ok"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.patcher_info = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn(
                                "patcher-cm",
                                t(lang, "toolbox.tools.client_manager"),
                                p,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.patcher_info = None;
                                crate::ui::open_client_manager_gpui_window(this.rt.clone(), cx);
                                cx.notify();
                            })),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 7. Classic World Account Picker & Status
    // -----------------------------------------------------------------------
    fn render_classic_accounts_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let accounts = self.classic_accounts.clone().unwrap_or_default();

        modal_backdrop("modal-classic-accts").child(
            Self::modal_card(p, 340.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "login.classic_pick_account_title")),
                )
                .child(div().flex().flex_col().gap(px(6.0)).children(
                    accounts.into_iter().enumerate().map(|(idx, acc)| {
                        let val = acc.value.clone();
                        div()
                            .id(SharedString::from(format!("cl-acc-{idx}")))
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.border)
                            .cursor_pointer()
                            .hover(|s| s.border_color(p.accent).bg(p.accent_soft))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.classic_accounts = None;
                                this.classic_status = ClassicStatus::Launching;
                                cx.notify();
                                let _ = auth_cmd::classic_pick_account(val.clone());
                            }))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(acc.label),
                            )
                    }),
                ))
                .child(div().flex().justify_end().child(
                    secondary_btn("cl-acc-cancel", t(lang, "common.cancel"), p).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.classic_accounts = None;
                            this.classic_status = ClassicStatus::Idle;
                            cx.notify();
                        }),
                    ),
                )),
        )
    }

    fn render_classic_status_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let is_launching = self.classic_status == ClassicStatus::Launching;
        let title = match self.classic_status {
            ClassicStatus::Launching => t(lang, "login.classic_launching"),
            ClassicStatus::Launched => t(lang, "login.classic_launched"),
            ClassicStatus::NeedsLogin => t(lang, "login.classic_needs_login_title"),
            ClassicStatus::Failed => t(lang, "login.classic_failed_title"),
            ClassicStatus::Idle => String::new(),
        };
        let body = match self.classic_status {
            ClassicStatus::NeedsLogin => Some(t(lang, "login.classic_needs_login")),
            ClassicStatus::Failed => Some(t(lang, "login.classic_launch_failed")),
            _ => None,
        };

        // Match original `App.tsx` full-screen Classic status & loading overlay
        div()
            .id("modal-classic-status")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .px(px(24.0))
            .bg(gpui::hsla(p.bg.h, p.bg.s, p.bg.l, 0.96))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            // Fixed-height icon/spinner slot (36x36) so block never jumps
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(36.0))
                    .h(px(36.0))
                    .child(match self.classic_status {
                        ClassicStatus::Launching => {
                            crate::ui::anim::spinner("classic-launch-spin", 32.0, p.accent)
                        }
                        ClassicStatus::Launched => crate::ui::icons::icon("check", 24.0)
                            .text_color(p.success)
                            .into_any_element(),
                        ClassicStatus::NeedsLogin => div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded(px(99.0))
                            .bg(p.accent_soft)
                            .child(crate::ui::icons::icon("key", 18.0).text_color(p.accent))
                            .into_any_element(),
                        ClassicStatus::Failed => crate::ui::icons::icon("alert", 24.0)
                            .text_color(p.warning)
                            .into_any_element(),
                        ClassicStatus::Idle => div().into_any_element(),
                    }),
            )
            .child(
                div()
                    .max_w(px(280.0))
                    .text_center()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(p.text)
                    .child(title),
            )
            .when_some(body, |d, txt| {
                d.child(
                    div()
                        .max_w(px(280.0))
                        .text_center()
                        .text_size(px(11.0))
                        .text_color(p.text_dim)
                        .child(txt),
                )
            })
            .when(!is_launching, |d| {
                d.child(
                    secondary_btn("cl-st-ok", t(lang, "common.ok"), p)
                        .px(px(18.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.classic_status = ClassicStatus::Idle;
                            cx.notify();
                        })),
                )
            })
    }

    fn render_classic_check_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let check = self.classic_check.as_ref();
        let ngm_ok = check
            .map(|c| c.ngm_registered && c.ngm_exe_exists)
            .unwrap_or(false);
        let exe_ok = check.and_then(|c| c.game_exe.as_ref()).is_some();

        modal_backdrop("modal-classic-check").child(
            Self::modal_card(p, 360.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "login.classic_check_title")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .child(format!(
                            "{} {}",
                            if ngm_ok { "✓" } else { "✗" },
                            t(lang, "login.check_ngm")
                        ))
                        .child(format!(
                            "{} {}",
                            if exe_ok { "✓" } else { "✗" },
                            t(lang, "login.check_classic_game")
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .when(!ngm_ok, |d| {
                            d.child(
                                secondary_btn("cl-dl-ngm", t(lang, "login.classic_download"), p)
                                    .on_click(cx.listener(|_, _, _, _| {
                                        let _ = sys_cmd::open_external("https://tw.beanfun.com/");
                                    })),
                            )
                        })
                        .child(
                            secondary_btn("cl-recheck", t(lang, "login.classic_check"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_classic_self_check(cx);
                                })),
                        )
                        .child(
                            primary_btn("cl-chk-close", t(lang, "common.close"), p, false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_classic_check_modal = false;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 8. Relaunch / Logout / Café Confirm Modals
    // -----------------------------------------------------------------------
    fn render_relaunch_confirm_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-relaunch").child(
            Self::modal_card(p, 320.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.relaunch_title")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "launcher.relaunch_message")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("rl-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_relaunch_confirm = false;
                                    this.pending_launch_id = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            danger_btn("rl-confirm", t(lang, "launcher.relaunch_confirm"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_relaunch_confirm = false;
                                    this.launching = true;
                                    let target = this.pending_launch_id.take();
                                    let rt = this.rt.clone();
                                    cx.notify();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let _ = rt
                                            .spawn(
                                                async move { launch_cmd::kill_game(&state).await },
                                            )
                                            .await;
                                        let _ = this.update(cx, |app, cx| {
                                            app.launching = false;
                                            app.game_running = false;
                                            app.game_pid = None;
                                            match target.as_deref() {
                                                None | Some("__direct__") => {
                                                    app.do_direct_launch(cx);
                                                }
                                                Some(_) => {
                                                    app.launch_for_account(target.unwrap(), cx);
                                                }
                                            }
                                        });
                                    })
                                    .detach();
                                })),
                        ),
                ),
        )
    }

    fn render_logout_confirm_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-logout").child(
            Self::modal_card(p, 300.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(t(lang, "launcher.logout")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "launcher.logout_confirm_message")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("lo-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_logout_confirm = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            danger_btn("lo-yes", t(lang, "launcher.logout"), p).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.show_logout_confirm = false;
                                    if let Some(sid) = this.active_session_id.clone() {
                                        this.remove_session_tab(&sid, cx);
                                    }
                                    this.sync_window_size(window);
                                    cx.notify();
                                }),
                            ),
                        ),
                ),
        )
    }

    fn render_cafe_confirm_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-cafe").child(
            Self::modal_card(p, 340.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.danger)
                        .child(t(lang, "login.cafe_confirm_title")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "login.cafe_confirm_body")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("cafe-no", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_cafe_confirm = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            danger_btn("cafe-yes", t(lang, "login.cafe_confirm_enable"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_cafe_confirm = false;
                                    this.set_config_field("cafeMode", "true", cx);
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 9. Add Service Account / Rename / Detail / Auth Email / Enter Prompt
    // -----------------------------------------------------------------------
    fn render_add_account_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let disabled = self.add_account_busy || !self.add_account_agreed;

        modal_backdrop("modal-add-acct").child(
            Self::modal_card(p, 360.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.add_account.title")),
                )
                .child(self.add_account_input.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            checkbox(
                                "add-agree",
                                t(lang, "launcher.add_account.agree"),
                                self.add_account_agreed,
                                p,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_account_agreed = !this.add_account_agreed;
                                cx.notify();
                            })),
                        )
                        .child(
                            secondary_btn("add-contract", t(lang, "launcher.add_account.terms"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let Some(sid) = this.active_session_id.clone() else {
                                        return;
                                    };
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let res = rt
                                            .spawn(async move {
                                                acct_cmd::get_service_contract(sid, &state).await
                                            })
                                            .await;
                                        if let Ok(Ok(text)) = res {
                                            let _ = this.update(cx, |app, cx| {
                                                app.add_account_contract = Some(text);
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                        ),
                )
                .when_some(self.add_account_contract.clone(), |d, text| {
                    d.child(
                        div()
                            .id("add-contract-box")
                            .max_h(px(120.0))
                            .overflow_y_scroll()
                            .p(px(6.0))
                            .rounded(px(6.0))
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(10.5))
                            .text_color(p.text_dim)
                            .child(text),
                    )
                })
                .when_some(self.add_account_error.clone(), |d, err| {
                    d.child(div().text_size(px(11.0)).text_color(p.danger).child(err))
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("add-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_add_account_dialog = false;
                                    this.add_account_contract = None;
                                    this.add_account_error = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("add-create", t(lang, "common.confirm"), p, disabled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if disabled {
                                        return;
                                    }
                                    let Some(sid) = this.active_session_id.clone() else {
                                        return;
                                    };
                                    let name =
                                        this.add_account_input.read(cx).text().trim().to_string();
                                    if name.is_empty() {
                                        return;
                                    }
                                    this.add_account_busy = true;
                                    this.add_account_error = None;
                                    cx.notify();
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let res = rt
                                            .spawn(async move {
                                                acct_cmd::add_service_account(sid, name, &state)
                                                    .await
                                            })
                                            .await;
                                        let _ = this.update(cx, |app, cx| {
                                            app.add_account_busy = false;
                                            match res {
                                                Ok(Ok(_)) => {
                                                    app.show_add_account_dialog = false;
                                                    app.add_account_input
                                                        .update(cx, |i, cx| i.set_text("", cx));
                                                    app.refresh_active_accounts(cx);
                                                }
                                                Ok(Err(e)) => {
                                                    app.add_account_error = Some(app.err_msg(&e));
                                                }
                                                Err(_) => {
                                                    app.add_account_error = Some(t(
                                                        &app.config.language,
                                                        "errors.UNKNOWN",
                                                    ));
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                })),
                        ),
                ),
        )
    }

    fn render_account_rename_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let modal = self.account_rename_modal.as_ref().unwrap().clone();
        let is_tw = self
            .active_session()
            .map(|s| s.session.region == "TW")
            .unwrap_or(false);

        modal_backdrop("modal-acct-rename").child(
            Self::modal_card(p, 330.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.context.edit_account")),
                )
                .child(self.rename_input.clone())
                .when(is_tw, |d| {
                    d.child(
                        checkbox(
                            "rn-sync-tw",
                            t(lang, "launcher.context.edit_sync"),
                            modal.sync_server,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(m) = this.account_rename_modal.as_mut() {
                                m.sync_server = !m.sync_server;
                                cx.notify();
                            }
                        })),
                    )
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("arn-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.account_rename_modal = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("arn-save", t(lang, "common.confirm"), p, false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let Some(sid) = this.active_session_id.clone() else {
                                        return;
                                    };
                                    let new_name =
                                        this.rename_input.read(cx).text().trim().to_string();
                                    let acc = modal.account.clone();
                                    let sync = modal.sync_server && is_tw;
                                    this.account_rename_modal = None;
                                    cx.notify();

                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let res = rt
                                            .spawn(async move {
                                                if sync {
                                                    acct_cmd::change_account_display_name(
                                                        sid, acc.id, new_name, &state,
                                                    )
                                                    .await
                                                    .map(|_| ())
                                                } else {
                                                    acct_cmd::set_display_override(
                                                        acc.id, new_name, &state,
                                                    )
                                                    .await
                                                }
                                            })
                                            .await;
                                        let _ = this.update(cx, |app, cx| {
                                            if let Ok(Err(e)) = res {
                                                let msg = app.err_msg(&e);
                                                app.push_toast(msg, ToastKind::Error, cx);
                                            } else {
                                                app.refresh_active_accounts(cx);
                                            }
                                        });
                                    })
                                    .detach();
                                }),
                            ),
                        ),
                ),
        )
    }

    fn render_account_detail_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let detail = self.account_detail_modal.as_ref().unwrap();
        let acc = &detail.account;
        let is_normal = acc.status == "normal";
        let status_text = if is_normal {
            t(lang, "launcher.context.detail_normal")
        } else {
            t(lang, "launcher.context.detail_banned")
        };
        let initial = acc
            .display_name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string();

        // Parse creation date (prefer fetched create_time, fallback to account.created_at)
        let raw_date = detail
            .create_time
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(acc.created_at.as_str())
            .trim();
        let parsed_date = parse_account_date(raw_date);
        let fmt_date = parsed_date
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "—".to_string());
        let days_opt: Option<i64> = parsed_date.map(|d| {
            let today = chrono::Local::now().date_naive();
            (today - d).num_days().max(0)
        });
        let loading_date = detail.create_time.is_none() && acc.created_at.is_empty();

        let stat_cell = |label: String, value: String, loading: bool, border_r: bool| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(10.0))
                .py(px(10.0))
                .when(border_r, |d| d.border_r_1().border_color(p.tb_border))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_faint)
                        .child(label),
                )
                .child(if loading {
                    crate::ui::anim::spinner("adet-date-spin", 12.0, p.accent)
                } else {
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family("Consolas")
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.text)
                        .child(if value.is_empty() {
                            "—".to_string()
                        } else {
                            value
                        })
                        .into_any_element()
                })
        };

        // Match original `AccountDetailView` in `AccountContextMenu.tsx`
        modal_backdrop("modal-acct-detail")
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.account_detail_modal = None;
                    cx.notify();
                }),
            )
            .child(
                Self::modal_card(p, 380.0)
                    .gap(px(14.0))
                    // Modal title + close X
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "launcher.context.detail")),
                            )
                            .child(
                                div()
                                    .id("adet-x")
                                    .p(px(4.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.account_detail_modal = None;
                                        cx.notify();
                                    }))
                                    .child(
                                        crate::ui::icons::icon("close", 12.0)
                                            .text_color(p.text_faint),
                                    ),
                            ),
                    )
                    // Hero row: 44x44 gradient avatar + display name + id + status pill
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded(px(12.0))
                                    .bg(p.accent_gradient())
                                    .shadow(p.accent_shadow(12.0, 3.0))
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.on_accent)
                                    .child(initial),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(15.0))
                                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                                            .text_color(p.text)
                                            .child(if acc.display_name.is_empty() {
                                                "--".to_string()
                                            } else {
                                                acc.display_name.clone()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .font_family("Consolas")
                                            .text_size(px(11.5))
                                            .text_color(p.text_faint)
                                            .child(acc.id.clone()),
                                    ),
                            )
                            .child(crate::ui::widgets::pill_badge(
                                status_text,
                                if is_normal {
                                    gpui::rgba(0x4ade801a).into()
                                } else {
                                    gpui::rgba(0xef44441a).into()
                                },
                                if is_normal {
                                    gpui::rgb(0x4ade80).into()
                                } else {
                                    gpui::rgb(0xf87171).into()
                                },
                            )),
                    )
                    // 3-column hairline stats grid (SN, Tag, Created)
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .rounded(px(10.0))
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.tb_border)
                            .overflow_hidden()
                            .child(stat_cell(
                                t(lang, "launcher.context.detail_sn"),
                                acc.sn.clone(),
                                false,
                                true,
                            ))
                            .child(stat_cell(
                                t(lang, "launcher.context.detail_tag"),
                                format!("#{}", acc.sn),
                                false,
                                true,
                            ))
                            .child(stat_cell(
                                t(lang, "launcher.context.detail_created"),
                                fmt_date.clone(),
                                loading_date,
                                false,
                            )),
                    )
                    // Days counter hero (matching `AccountDetailView` big 52px accent counter)
                    .when_some(days_opt, |d, days| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(2.0))
                                .py(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(48.0))
                                        .line_height(px(52.0))
                                        .font_weight(gpui::FontWeight::BLACK)
                                        .text_color(p.accent)
                                        .child(days.to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(p.text_dim)
                                        .child(t(lang, "launcher.context.detail_days")),
                                )
                                .child(
                                    div()
                                        .mt(px(4.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .font_family("Consolas")
                                        .text_size(px(11.5))
                                        .text_color(p.text_faint)
                                        .child("since")
                                        .child(div().text_color(p.accent).child(fmt_date)),
                                ),
                        )
                    }),
            )
    }

    fn render_auth_email_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let email = self.auth_email_modal.clone().unwrap_or_default();
        let email_cp = email.clone();

        modal_backdrop("modal-auth-email").child(
            Self::modal_card(p, 320.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.context.email_result")),
                )
                .child(
                    div()
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(p.bg)
                        .text_size(px(12.5))
                        .text_color(p.text)
                        .child(email),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("ae-copy", t(lang, "common.copy"), p).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let _ = acct_cmd::copy_to_clipboard(email_cp.clone());
                                    this.push_toast(
                                        t(&this.config.language, "common.copied"),
                                        ToastKind::Success,
                                        cx,
                                    );
                                }),
                            ),
                        )
                        .child(
                            primary_btn("ae-close", t(lang, "common.close"), p, false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.auth_email_modal = None;
                                    cx.notify();
                                }),
                            ),
                        ),
                ),
        )
    }

    fn render_enter_prompt_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-enter-action").child(
            Self::modal_card(p, 330.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "launcher.enter_prompt.title")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "launcher.enter_prompt.body")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("ea-copy", t(lang, "launcher.enter_prompt.copy"), p)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_enter_prompt = false;
                                    this.set_config_field("enterAction", "copy", cx);
                                    if let Some(id) = this.selected_account_id.clone() {
                                        this.copy_one_time_credentials(id, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            primary_btn("ea-otp", t(lang, "launcher.get_otp"), p, false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_enter_prompt = false;
                                    this.set_config_field("enterAction", "otp", cx);
                                    this.fetch_otp(cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 10. Export / Import Data Modals
    // -----------------------------------------------------------------------
    fn render_export_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-export").child(
            Self::modal_card(p, 350.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "data.export_title")),
                )
                .child(
                    checkbox(
                        "exp-enc",
                        t(lang, "data.export_encrypt"),
                        self.transfer.export_encrypt,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.transfer.export_encrypt = !this.transfer.export_encrypt;
                        cx.notify();
                    })),
                )
                .when(self.transfer.export_encrypt, |d| {
                    d.child(self.export_pass_input.clone())
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("exp-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.transfer.export_open = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("exp-go", t(lang, "data.export_btn"), p, false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    let pass = if this.transfer.export_encrypt {
                                        let v = this.export_pass_input.read(cx).text().to_string();
                                        if v.len() < 4 {
                                            this.push_toast(
                                                "Passphrase must be at least 4 characters".into(),
                                                ToastKind::Error,
                                                cx,
                                            );
                                            return;
                                        }
                                        Some(v)
                                    } else {
                                        None
                                    };
                                    let rt = this.rt.clone();
                                    this.transfer.export_open = false;
                                    cx.notify();

                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let res = rt
                                            .spawn(async move {
                                                sys_cmd::export_data(pass, &state).await
                                            })
                                            .await;
                                        let _ = this.update(cx, |app, cx| match res {
                                            Ok(Ok(true)) => {
                                                let msg =
                                                    t(&app.config.language, "data.export_done");
                                                app.push_toast(msg, ToastKind::Success, cx);
                                            }
                                            Ok(Err(e)) => {
                                                let msg = app.err_msg(&e);
                                                app.push_toast(msg, ToastKind::Error, cx);
                                            }
                                            _ => {}
                                        });
                                    })
                                    .detach();
                                }),
                            ),
                        ),
                ),
        )
    }

    fn render_import_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        let path = self.transfer.import_path.clone().unwrap_or_default();

        modal_backdrop("modal-import").child(
            Self::modal_card(p, 360.0)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(p.accent)
                        .child(t(lang, "data.import_title")),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_dim)
                        .child(path.clone()),
                )
                .child(div().flex().gap(px(6.0)).children(
                    ["recycle", "delete", "keep"].into_iter().map(|opt| {
                        let active = self.transfer.import_disposal == opt;
                        let opt_s = opt.to_string();
                        div()
                            .id(SharedString::from(format!("imp-disp-{opt}")))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .bg(if active { p.accent_soft } else { p.bg })
                            .border_1()
                            .border_color(if active { p.accent } else { p.border })
                            .text_size(px(11.0))
                            .text_color(if active { p.accent } else { p.text_dim })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.transfer.import_disposal = opt_s.clone();
                                cx.notify();
                            }))
                            .child(opt)
                    }),
                ))
                .when(self.transfer.import_needs_passphrase, |d| {
                    d.child(self.import_pass_input.clone())
                })
                .when_some(self.transfer.import_error.clone(), |d, err| {
                    d.child(div().text_size(px(11.0)).text_color(p.danger).child(err))
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.0))
                        .child(
                            secondary_btn("imp-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.transfer.import_path = None;
                                    this.transfer.import_needs_passphrase = false;
                                    this.transfer.import_error = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("imp-go", t(lang, "data.import_btn"), p, false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let pth = path.clone();
                                    let disp = this.transfer.import_disposal.clone();
                                    let pass = if this.transfer.import_needs_passphrase {
                                        let v = this.import_pass_input.read(cx).text().to_string();
                                        (!v.is_empty()).then_some(v)
                                    } else {
                                        None
                                    };
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let res = rt
                                            .spawn(async move {
                                                sys_cmd::import_data(pth, pass, disp, &state).await
                                            })
                                            .await;
                                        let _ = this.update(cx, |app, cx| match res {
                                            Ok(Ok(count)) => {
                                                app.transfer.import_path = None;
                                                app.transfer.import_needs_passphrase = false;
                                                app.transfer.import_error = None;
                                                app.load_saved_accounts_for_region(cx);
                                                app.load_toolbox_data(cx);
                                                let msg = tf(
                                                    &app.config.language,
                                                    "data.import_done",
                                                    &[("count", &count.to_string())],
                                                );
                                                app.push_toast(msg, ToastKind::Success, cx);
                                            }
                                            Ok(Err(e)) => {
                                                if e.message.contains("IMPORT_PASSPHRASE_REQUIRED")
                                                    || e.message.contains("IMPORT_WRONG_PASSPHRASE")
                                                {
                                                    app.transfer.import_needs_passphrase = true;
                                                }
                                                app.transfer.import_error = Some(app.err_msg(&e));
                                                cx.notify();
                                            }
                                            Err(_) => {
                                                app.transfer.import_error = Some(t(
                                                    &app.config.language,
                                                    "data.import_failed",
                                                ));
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .detach();
                                }),
                            ),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 18. Cleanup Game Cache Confirm Modal (ToolsTab.tsx)
    // -----------------------------------------------------------------------
    fn render_cleanup_confirm_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-cleanup-confirm").child(
            Self::modal_card(p, 380.0)
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(t(lang, "toolbox.tools.cleanup")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "toolbox.tools.cleanup_confirm")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            secondary_btn("cln-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toolbox.confirm_cache_cleanup = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn("cln-ok", t(lang, "common.confirm"), p, false)
                                .h(px(32.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toolbox.confirm_cache_cleanup = false;
                                    this.toolbox.cache_cleaning = true;
                                    this.toolbox.cache_cleanup_msg = None;
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let r = rt
                                            .spawn(async move {
                                                sys_cmd::cleanup_game_cache(&state).await
                                            })
                                            .await;
                                        let _ = this.update(cx, |app, cx| {
                                            app.toolbox.cache_cleaning = false;
                                            let l = &app.config.language;
                                            match r {
                                                Ok(Ok(res)) => {
                                                    let msg = if res == "nothing to clean" {
                                                        t(l, "toolbox.tools.cleanup_nothing")
                                                    } else {
                                                        format!(
                                                            "✅ {}",
                                                            t(l, "toolbox.tools.cleanup_done")
                                                        )
                                                    };
                                                    app.toolbox.cache_cleanup_msg =
                                                        Some(msg.clone());
                                                    app.push_toast(msg, ToastKind::Success, cx);
                                                }
                                                Ok(Err(_)) | Err(_) => {
                                                    let msg = format!(
                                                        "❌ {}",
                                                        t(l, "toolbox.tools.cleanup_error")
                                                    );
                                                    app.toolbox.cache_cleanup_msg =
                                                        Some(msg.clone());
                                                    app.push_toast(msg, ToastKind::Error, cx);
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    // -----------------------------------------------------------------------
    // 19. Reset WebView2 Confirm Modal (ToolsTab.tsx)
    // -----------------------------------------------------------------------
    fn render_reset_webview_confirm_modal(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = &self.config.language;
        modal_backdrop("modal-reset-wv-confirm").child(
            Self::modal_card(p, 390.0)
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(t(lang, "toolbox.tools.reset_webview")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "toolbox.tools.reset_webview_confirm")),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            secondary_btn("rwv-cancel", t(lang, "common.cancel"), p).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.toolbox.confirm_reset_webview = false;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            primary_btn(
                                "rwv-ok",
                                t(lang, "toolbox.tools.reset_webview_restart"),
                                p,
                                false,
                            )
                            .h(px(32.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toolbox.confirm_reset_webview = false;
                                let _ = sys_cmd::reset_webview_data();
                                let rt = this.rt.clone();
                                rt.spawn(async move {
                                    let _ = upd_cmd::restart_app().await;
                                });
                                cx.quit();
                            })),
                        ),
                ),
        )
    }
}

/// Parse creation date strings returned by Beanfun (`YYYY-MM-DD HH:MM:SS`,
/// `YYYY/MM/DD ...`, or ISO-8601) into a calendar `NaiveDate`.
fn parse_account_date(raw: &str) -> Option<chrono::NaiveDate> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let date_part = trimmed
        .split(['T', ' '])
        .next()
        .unwrap_or(trimmed)
        .replace('/', "-");
    chrono::NaiveDate::parse_from_str(&date_part, "%Y-%m-%d").ok()
}
