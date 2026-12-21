//! ToolboxPage (all 7 tabs: Tools, Announcements, Account Manager + Import/Export,
//! GamaPass & Passkey Manager, Settings, Advanced, About) & WebLaunchPage in pure GPUI,
//! faithfully matching the original MapleLink `ToolboxPage.tsx` and sub-tabs.

use chrono::Datelike;
use gpui::{div, img, prelude::*, px, rgb, rgba, ClipboardItem, Context, Hsla, SharedString};

use crate::commands::{
    auth as auth_cmd, client as client_cmd, passkey as pk_cmd, system as sys_cmd,
    update as upd_cmd,
};
use crate::i18n::t;
use crate::models::config::{
    CloseBehavior, DefaultLoginView, Language, Theme, UpdateChannel,
};
use crate::models::session::Region;
use crate::ui::app::MapleLinkApp;
use crate::ui::assets;
use crate::ui::icons;
use crate::ui::state::*;
use crate::ui::theme::{Palette, ACCENT_PRESETS};
use crate::ui::widgets;

const QQ_CONTACT: &str = "2157875454";
const DISCORD_INVITE: &str = "https://discord.gg/uUn9aAm9ww";

impl MapleLinkApp {
    pub fn load_toolbox_data(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            let rt_c = rt.clone();
            let (accts, pk) = rt
                .spawn(async move {
                    let a = auth_cmd::get_all_saved_accounts(&state)
                        .await
                        .unwrap_or_default();
                    let p = pk_cmd::passkey_settings_get(&rt_c).await.ok();
                    (a, p)
                })
                .await
                .unwrap_or((vec![], None));
            let _ = this.update(cx, |app, cx| {
                app.toolbox.all_saved_accounts = accts;
                app.toolbox.passkey_settings = pk;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_web_launch_status(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt.state.clone();
            if let Ok(Ok(st)) = rt
                .spawn(async move { sys_cmd::get_web_launch_status(&state).await })
                .await
            {
                let _ = this.update(cx, |app, cx| {
                    app.toolbox.web_launch_status = Some(st);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn render_toolbox_page(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let compact = self.config.compact_ui;

        let tabs = [
            (ToolboxTab::Tools, "toolbox.tabs.tools", "toolbox"),
            (ToolboxTab::Announcements, "toolbox.tabs.announcements", "megaphone"),
            (ToolboxTab::AccountManager, "toolbox.tabs.account_manager", "users"),
            (ToolboxTab::GamaPass, "toolbox.tabs.gamapass", "key"),
            (ToolboxTab::Settings, "toolbox.tabs.settings", "settings"),
            (ToolboxTab::Advanced, "toolbox.tabs.advanced", "sliders"),
            (ToolboxTab::About, "toolbox.tabs.about", "info"),
        ];

        div()
            .flex()
            .size_full()
            .bg(p.tb_bg)
            // Left nav sidebar (`ToolboxPage.tsx`: w-[150px] py-4 / compact w-[64px] py-2)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(if compact { 64.0 } else { 150.0 }))
                    .flex_shrink_0()
                    .py(px(if compact { 8.0 } else { 16.0 }))
                    .bg(p.tb_nav_bg)
                    .border_r_1()
                    .border_color(p.tb_border)
                    .children(tabs.into_iter().map(|(tab, key, icon_name)| {
                        let active = self.toolbox_tab == tab;
                        let fg = if active { p.accent } else { p.text_dim };
                        let label = t(lang, key);
                        div()
                            .id(SharedString::from(format!("tb-nav-{key}")))
                            .flex()
                            .when(compact, |d| {
                                d.flex_col()
                                    .items_center()
                                    .gap(px(2.0))
                                    .mx(px(6.0))
                                    .my(px(2.0))
                                    .px(px(2.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .when(active, |d| {
                                        d.bg(gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.10))
                                            .border_1()
                                            .border_color(gpui::hsla(
                                                p.accent.h, p.accent.s, p.accent.l, 0.18,
                                            ))
                                    })
                            })
                            .when(!compact, |d| {
                                d.items_center()
                                    .gap(px(8.0))
                                    .px(px(16.0))
                                    .py(px(10.0))
                                    .border_l_2()
                                    .border_color(if active {
                                        p.accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(active, |d| {
                                        d.bg(gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.06))
                                    })
                            })
                            .text_color(fg)
                            .text_size(px(if compact { 9.0 } else { 12.0 }))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface).text_color(p.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.toolbox_tab != tab {
                                    this.tab_anim_gen = this.tab_anim_gen.wrapping_add(1);
                                }
                                this.toolbox_tab = tab;
                                this.toolbox.selected_announcement = None;
                                if matches!(tab, ToolboxTab::AccountManager | ToolboxTab::GamaPass) {
                                    this.load_toolbox_data(cx);
                                }
                                cx.notify();
                            }))
                            .child(icons::icon(icon_name, 14.0).text_color(fg))
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(label),
                            )
                    }))
                    .child(div().flex_1())
                    // Back button (`ToolboxPage.tsx`)
                    .child(
                        div()
                            .px(px(if compact { 6.0 } else { 12.0 }))
                            .child(
                                widgets::secondary_btn(
                                    "tb-back",
                                    if compact {
                                        "←".to_string()
                                    } else {
                                        t(lang, "shared.titlebar.back")
                                    },
                                    p,
                                )
                                .w_full()
                                .border_color(p.tb_border)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.go_back(window, cx);
                                })),
                            ),
                    ),
            )
            // Right content area
            .child(
                div()
                    .id("tb-content-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(16.0))
                    .gap(px(14.0))
                    .child(crate::ui::anim::fade_slide_in(
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .child(match self.toolbox_tab {
                                ToolboxTab::Tools => self.render_tools_tab(p, cx).into_any_element(),
                                ToolboxTab::Announcements => {
                                    self.render_announcements_tab(p, cx).into_any_element()
                                }
                                ToolboxTab::AccountManager => {
                                    self.render_account_manager_tab(p, cx).into_any_element()
                                }
                                ToolboxTab::GamaPass => {
                                    self.render_gamapass_tab(p, cx).into_any_element()
                                }
                                ToolboxTab::Settings => {
                                    self.render_settings_tab(p, cx).into_any_element()
                                }
                                ToolboxTab::Advanced => {
                                    self.render_advanced_tab(p, cx).into_any_element()
                                }
                                ToolboxTab::About => self.render_about_tab(p, cx).into_any_element(),
                            }),
                        ("tb-tab-anim", self.tab_anim_gen),
                        160,
                        4.0,
                    )),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 1: Tools (`ToolsTab.tsx`)
    // -----------------------------------------------------------------------
    fn render_tools_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let now = chrono::Local::now();
        let day_idx = now.weekday().num_days_from_sunday();
        let is_wed = day_idx == 3;
        let weekday = t(lang, &format!("toolbox.tools.weekday_{day_idx}"));
        let date_str = now.format("%Y/%m/%d").to_string();
        let maint_desc = if is_wed {
            format!(
                "{} · {}",
                t(lang, "toolbox.tools.maintenance_time"),
                t(lang, "toolbox.tools.version_maintenance_time")
            )
        } else {
            t(lang, "toolbox.tools.no_maintenance")
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            // Maintenance notice card (`ToolsTab.tsx`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .child(icons::icon("toolbox", 16.0).text_color(p.text_dim))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(p.fs(11.5)))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(format!("{weekday} · {date_str}")),
                            )
                            .child(
                                div()
                                    .text_size(px(p.fs(10.5)))
                                    .text_color(p.text_faint)
                                    .child(maint_desc),
                            ),
                    )
                    .when(is_wed, |d| {
                        d.child(widgets::pill_badge(
                            "⚠ MAINTENANCE",
                            rgba(0xeab30826).into(),
                            rgb(0xeab308).into(),
                        ))
                    }),
            )
            // Section: Game client
            .child(widgets::section_card(
                t(lang, "toolbox.tools.section_client"),
                p,
                vec![
                    widgets::tool_row(
                        "tool-client-mgr",
                        "client",
                        rgb(0x22c55e).into(),
                        rgba(0x22c55e1a).into(),
                        t(lang, "toolbox.tools.client_manager"),
                        t(lang, "toolbox.tools.client_manager_desc"),
                        false,
                        p,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::ui::open_client_manager_gpui_window(this.rt.clone(), cx);
                    }))
                    .into_any_element(),
                    widgets::tool_row(
                        "tool-data-dir",
                        "folder",
                        rgb(0x818cf8).into(),
                        rgba(0x6366f11a).into(),
                        t(lang, "toolbox.tools.data_folder"),
                        t(lang, "toolbox.tools.data_folder_desc"),
                        false,
                        p,
                        true,
                    )
                    .on_click(cx.listener(|this, _, _, _| {
                        let _ = sys_cmd::open_data_folder(&this.rt);
                    }))
                    .into_any_element(),
                ],
            ))
            // Section: System tools
            .child(widgets::section_card(
                t(lang, "toolbox.tools.section_system"),
                p,
                vec![
                    widgets::tool_row(
                        "tool-cleanup",
                        "trash",
                        rgb(0xef4444).into(),
                        rgba(0xef44441a).into(),
                        t(lang, "toolbox.tools.cleanup"),
                        self.toolbox
                            .cache_cleanup_msg
                            .clone()
                            .unwrap_or_else(|| t(lang, "toolbox.tools.cleanup_desc")),
                        self.toolbox.cache_cleaning,
                        p,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toolbox.confirm_cache_cleanup = true;
                        cx.notify();
                    }))
                    .into_any_element(),
                    widgets::tool_row(
                        "tool-reset-wv",
                        "globe",
                        rgb(0x3b82f6).into(),
                        rgba(0x3b82f61a).into(),
                        t(lang, "toolbox.tools.reset_webview"),
                        t(lang, "toolbox.tools.reset_webview_desc"),
                        false,
                        p,
                        true,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toolbox.confirm_reset_webview = true;
                        cx.notify();
                    }))
                    .into_any_element(),
                ],
            ))
            // Section: Report center
            .child(widgets::section_card(
                t(lang, "toolbox.tools.section_report"),
                p,
                vec![
                    widgets::tool_row(
                        "tool-rep-hack",
                        "alert",
                        rgb(0xeab308).into(),
                        rgba(0xeab3081a).into(),
                        t(lang, "toolbox.tools.report_hack"),
                        t(lang, "toolbox.tools.report_hack_desc"),
                        false,
                        p,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, _| {
                        let rt = this.rt.clone();
                        let rt2 = rt.clone();
                        let title = t(&this.config.language, "toolbox.tools.report_hack");
                        rt.spawn(async move {
                            let _ = sys_cmd::open_web_popup(
                                "https://event.beanfun.com/customerservice/PluginReporting/PlayerReport.aspx".into(),
                                title,
                                rt2,
                            )
                            .await;
                        });
                    }))
                    .into_any_element(),
                    widgets::tool_row(
                        "tool-rep-team",
                        "crown",
                        rgb(0xa855f7).into(),
                        rgba(0xa855f71a).into(),
                        t(lang, "toolbox.tools.report_team"),
                        t(lang, "toolbox.tools.report_team_desc"),
                        false,
                        p,
                        true,
                    )
                    .on_click(cx.listener(|this, _, _, _| {
                        let rt = this.rt.clone();
                        let rt2 = rt.clone();
                        let title = t(&this.config.language, "toolbox.tools.report_team");
                        rt.spawn(async move {
                            let _ = sys_cmd::open_web_popup(
                                "https://beanfun-event.beanfun.com/EventAD_Mobile/EventAD?eventAdId=3453".into(),
                                title,
                                rt2,
                            )
                            .await;
                        });
                    }))
                    .into_any_element(),
                ],
            ))
    }

    // -----------------------------------------------------------------------
    // Tab 2: Announcements (`AnnouncementsTab.tsx`)
    // -----------------------------------------------------------------------
    fn render_announcements_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;

        if let Some(id) = self.toolbox.selected_announcement.clone() {
            let date = ANNOUNCEMENT_ARCHIVE
                .iter()
                .find(|(aid, _)| *aid == id)
                .map(|(_, d)| *d)
                .unwrap_or("");
            let is_dual = id == "2026-07-dual-track";
            let prefix = if is_dual {
                "announcement.dual_track"
            } else {
                "announcement.download_source"
            };

            let mut body_children: Vec<gpui::AnyElement> = vec![div()
                .text_size(px(12.0))
                .text_color(p.text_dim)
                .child(t(lang, &format!("{prefix}.intro")))
                .into_any_element()];

            if is_dual {
                let proj_row = |dot: gpui::Hsla, name: &'static str, name_col: gpui::Hsla, tag: Option<String>, desc: String| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.tb_border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(div().w(px(7.0)).h(px(7.0)).rounded(px(99.0)).bg(dot))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(name_col)
                                        .child(name),
                                )
                                .when_some(tag, |d, tg| {
                                    d.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(p.text_dim)
                                            .child(format!("（{tg}）")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.text_dim)
                                .child(desc),
                        )
                };
                body_children.push(
                    proj_row(
                        p.accent,
                        "MapleLink",
                        p.accent,
                        Some(t(lang, "announcement.dual_track.this_project")),
                        t(lang, "announcement.dual_track.maplelink"),
                    )
                    .into_any_element(),
                );
                body_children.push(
                    proj_row(
                        rgb(0x60a5fa).into(),
                        "Beanfun",
                        p.text,
                        None,
                        t(lang, "announcement.dual_track.beanfun"),
                    )
                    .into_any_element(),
                );
                body_children.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(16.0))
                        .pt(px(2.0))
                        .child(
                            div()
                                .id("ann-dual-bf")
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.8))
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external("https://github.com/pungin/Beanfun");
                                })
                                .child("Beanfun ↗"),
                        )
                        .child(
                            div()
                                .id("ann-dual-more")
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.8))
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external("https://github.com/pungin/Beanfun/issues/323");
                                })
                                .child(format!("{} ↗", t(lang, "announcement.dual_track.more_info_link"))),
                        )
                        .into_any_element(),
                );
            } else {
                let rel_link = |id: &'static str, name: &'static str, url: &'static str| {
                    div()
                        .id(id)
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.8))
                        .on_click(move |_, _, _| {
                            let _ = sys_cmd::open_external(url);
                        })
                        .child(div().text_size(px(10.5)).text_color(p.text_faint).child(name))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .child(url),
                        )
                };
                body_children.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.tb_border)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text)
                                .child(t(lang, "announcement.download_source.rule")),
                        )
                        .child(rel_link(
                            "ann-tab-rel-ml",
                            "MapleLink",
                            "https://github.com/lshw54/maplelink/releases",
                        ))
                        .child(rel_link(
                            "ann-tab-rel-bf",
                            "Beanfun",
                            "https://github.com/pungin/Beanfun/releases",
                        ))
                        .into_any_element(),
                );
                body_children.push(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_dim)
                        .child(t(lang, "announcement.download_source.tell"))
                        .into_any_element(),
                );
                body_children.push(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(t(lang, "announcement.download_source.act"))
                        .into_any_element(),
                );
            }

            return div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .id("ann-tab-back")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .w(px(96.0))
                        .whitespace_nowrap()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_dim)
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toolbox.selected_announcement = None;
                            cx.notify();
                        }))
                        .child(format!("← {}", t(lang, "shared.titlebar.back"))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .rounded(px(10.0))
                        .bg(p.tb_card)
                        .border_1()
                        .border_color(p.tb_border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(16.0))
                                .py(px(10.0))
                                .bg(gpui::hsla(p.accent.h, p.accent.s, p.accent.l, 0.06))
                                .border_b_1()
                                .border_color(p.tb_border)
                                .child(icons::icon("megaphone", 14.0).text_color(p.accent))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(p.text)
                                        .child(t(lang, &format!("{prefix}.title"))),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.text_dim)
                                        .child(date),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .p(px(16.0))
                                .children(body_children),
                        ),
                );
        }

        let kind = if self.toolbox.announcement_kind == "update" {
            "update"
        } else {
            "notice"
        };
        let notice_count = ANNOUNCEMENT_ARCHIVE.len();
        let update_count = 0usize;

        let shown: Vec<(&str, &str)> = if kind == "notice" {
            ANNOUNCEMENT_ARCHIVE.to_vec()
        } else {
            Vec::new()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Kind filter pills (`AnnouncementsTab.tsx`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .children([("notice", notice_count), ("update", update_count)].into_iter().map(
                        |(id, cnt)| {
                            let active = kind == id;
                            div()
                                .id(SharedString::from(format!("ann-kind-{id}")))
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(12.0))
                                .py(px(5.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if active { p.accent } else { p.tb_border })
                                .bg(if active {
                                    p.surface_hover
                                } else {
                                    gpui::transparent_black()
                                })
                                .whitespace_nowrap()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if active { p.text } else { p.text_dim })
                                .cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toolbox.announcement_kind = id.to_string();
                                    cx.notify();
                                }))
                                .child(t(lang, &format!("toolbox.announcements.kind_{id}")))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.text_faint)
                                        .child(cnt.to_string()),
                                )
                        },
                    )),
            )
            // List or empty
            .child(if shown.is_empty() {
                div()
                    .py(px(32.0))
                    .flex()
                    .justify_center()
                    .text_size(px(12.0))
                    .text_color(p.text_dim)
                    .child(t(lang, &format!("toolbox.announcements.empty_{kind}")))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .children(shown.into_iter().enumerate().map(|(i, (id, date))| {
                        let id_s = id.to_string();
                        let prefix = if id == "2026-07-dual-track" {
                            "announcement.dual_track"
                        } else {
                            "announcement.download_source"
                        };
                        div()
                            .id(SharedString::from(format!("ann-item-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .px(px(16.0))
                            .py(px(12.0))
                            .when(i > 0, |d| d.border_t_1().border_color(p.tb_border))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toolbox.selected_announcement = Some(id_s.clone());
                                cx.notify();
                            }))
                            .child(icons::icon("megaphone", 14.0).text_color(p.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(t(lang, &format!("{prefix}.title"))),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.0))
                                    .text_color(p.text_dim)
                                    .child(date),
                            )
                            .child(icons::icon("chevron-right", 12.0).text_color(p.text_faint))
                    }))
            })
    }

    // -----------------------------------------------------------------------
    // Tab 3: Account Manager (`AccountManagerTab.tsx`)
    // -----------------------------------------------------------------------
    fn render_account_manager_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let filter = self.toolbox.account_filter_region.as_str();
        let filtered: Vec<_> = self
            .toolbox
            .all_saved_accounts
            .iter()
            .filter(|a| filter == "ALL" || a.region == filter)
            .cloned()
            .collect();

        let filter_opts = [
            ("ALL", t(lang, "toolbox.account_manager.filter_all")),
            ("HK", "HK".to_string()),
            ("TW", "TW".to_string()),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            // Header line: caption · Segmented filter · Export / Import (`AccountManagerTab.tsx`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .px(px(4.0))
                            .whitespace_nowrap()
                            .text_size(px(p.fs(10.0)))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text_faint)
                            .child(t(lang, "toolbox.account_manager.saved")),
                    )
                    .child(widgets::segmented_box(
                        p,
                        filter_opts
                            .iter()
                            .enumerate()
                            .map(|(idx, (val, lbl))| {
                                let v = (*val).to_string();
                                widgets::segmented_item(
                                    format!("am-flt-{val}"),
                                    lbl.clone(),
                                    filter == *val,
                                    idx + 1 < filter_opts.len(),
                                    p,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toolbox.account_filter_region = v.clone();
                                    cx.notify();
                                }))
                                .into_any_element()
                            })
                            .collect(),
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                widgets::row_button(
                                    "am-export",
                                    t(lang, "data.export"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.transfer.export_open = true;
                                    this.export_pass_input
                                        .update(cx, |i, cx| i.set_text("", cx));
                                    cx.notify();
                                })),
                            )
                            .child(
                                widgets::row_button(
                                    "am-import",
                                    t(lang, "data.import"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let picked = rt
                                            .spawn(async move { sys_cmd::open_import_dialog().await })
                                            .await
                                            .ok()
                                            .flatten();
                                        if let Some(path) = picked {
                                            let _ = this.update(cx, |app, cx| {
                                                app.transfer.import_path = Some(path);
                                                app.transfer.import_needs_passphrase = false;
                                                app.transfer.import_error = None;
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                            ),
                    ),
            )
            // Account list or empty state
            .child(if filtered.is_empty() {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(px(40.0))
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .text_size(px(11.5))
                    .text_color(p.text_dim)
                    .child(t(lang, "toolbox.account_manager.no_saved"))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(10.0))
                    .bg(p.tb_card)
                    .border_1()
                    .border_color(p.tb_border)
                    .children(filtered.into_iter().enumerate().map(|(i, acc)| {
                        let key = format!("{}{}", acc.account, acc.region);
                        let key_toggle = key.clone();
                        let expanded = self.toolbox.expanded_account.as_deref() == Some(key.as_str());
                        let initial = acc
                            .account
                            .chars()
                            .next()
                            .unwrap_or('?')
                            .to_uppercase()
                            .to_string();
                        let a_del = acc.account.clone();
                        let r_del = acc.region.clone();

                        div()
                            .flex()
                            .flex_col()
                            .when(i > 0, |d| d.border_t_1().border_color(p.tb_border))
                            .child(
                                div()
                                    .id(SharedString::from(format!("am-row-{i}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.toolbox.expanded_account.as_deref()
                                            == Some(key_toggle.as_str())
                                        {
                                            this.toolbox.expanded_account = None;
                                        } else {
                                            this.toolbox.expanded_account = Some(key_toggle.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(28.0))
                                            .h(px(28.0))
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
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(11.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.text)
                                            .child(acc.account.clone()),
                                    )
                                    .child(widgets::pill_badge(
                                        acc.region.clone(),
                                        p.surface_hover,
                                        p.text_dim,
                                    ))
                                    .when(acc.has_password, |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .px(px(6.0))
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .bg(rgba(0x4ade801a))
                                                .child(icons::icon("key", 11.0).text_color(rgb(0x4ade80))),
                                        )
                                    })
                                    .when(acc.remember_password, |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .px(px(6.0))
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .bg(p.accent_soft)
                                                .child(icons::icon("save", 11.0).text_color(p.accent)),
                                        )
                                    })
                                    .child(
                                        icons::icon(
                                            if expanded { "chevron-up" } else { "chevron-down" },
                                            11.0,
                                        )
                                        .text_color(p.text_faint),
                                    ),
                            )
                            .when(expanded, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .px(px(14.0))
                                        .py(px(10.0))
                                        .border_t_1()
                                        .border_color(p.tb_border)
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(12.0))
                                                .text_size(px(11.0))
                                                .text_color(p.text_dim)
                                                .child(format!(
                                                    "{}: {}",
                                                    t(lang, "toolbox.account_manager.region"),
                                                    acc.region
                                                ))
                                                .when(acc.has_password, |d| {
                                                    d.child(format!(
                                                        "{}: ●●●●●●●●",
                                                        t(lang, "toolbox.account_manager.password_saved")
                                                    ))
                                                })
                                                .when(acc.remember_password, |d| {
                                                    d.child(format!(
                                                        "{}: ✓",
                                                        t(lang, "toolbox.account_manager.remember")
                                                    ))
                                                }),
                                        )
                                        .child(
                                            widgets::row_button(
                                                format!("am-del-{i}"),
                                                t(lang, "toolbox.account_manager.delete"),
                                                true,
                                                false,
                                                p,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let rt = this.rt.clone();
                                                let a = a_del.clone();
                                                let r = r_del.clone();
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
                                                        app.toolbox.expanded_account = None;
                                                        app.load_toolbox_data(cx);
                                                        app.load_saved_accounts_for_region(cx);
                                                    });
                                                })
                                                .detach();
                                            })),
                                        ),
                                )
                            })
                    }))
            })
    }

    // -----------------------------------------------------------------------
    // Tab 4: GamaPass (`GamaPassTab.tsx`)
    // -----------------------------------------------------------------------
    fn render_gamapass_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let Some(pk) = self.toolbox.passkey_settings.clone() else {
            return div()
                .text_size(px(12.0))
                .text_color(p.text_dim)
                .child(t(lang, "app.loading"));
        };

        let mut source_opts: Vec<(String, String, bool)> = vec![(
            "windows".to_string(),
            t(lang, "settings.passkey_source_windows"),
            true,
        )];
        for m in &pk.managers {
            source_opts.push((m.key.clone(), m.name.clone(), m.installed.is_some()));
        }

        let seg_items: Vec<gpui::AnyElement> = source_opts
            .iter()
            .enumerate()
            .map(|(idx, (key, name, installed))| {
                let k = key.clone();
                let inst = *installed;
                widgets::segmented_item(
                    format!("pk-src-{key}"),
                    name.clone(),
                    pk.source == *key,
                    idx + 1 < source_opts.len(),
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toolbox.passkey_busy = true;
                    this.toolbox.passkey_error = None;
                    let rt = this.rt.clone();
                    let k_run = k.clone();
                    cx.spawn(async move |this, cx| {
                        let rt2 = rt.clone();
                        let r = rt
                            .spawn(async move {
                                if k_run != "windows" && !inst {
                                    pk_cmd::passkey_manager_install(k_run.clone(), &rt2).await?;
                                }
                                pk_cmd::passkey_source_set(k_run, &rt2).await
                            })
                            .await;
                        let _ = this.update(cx, |a, cx| {
                            a.toolbox.passkey_busy = false;
                            match r {
                                Ok(Ok(dto)) => a.toolbox.passkey_settings = Some(dto),
                                Ok(Err(e)) => a.toolbox.passkey_error = Some(a.err_msg(&e)),
                                Err(e) => {
                                    a.toolbox.passkey_error = Some(a.err_text(&e.to_string()))
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect();

        let mut rows: Vec<gpui::AnyElement> = vec![widgets::setting_row(
            t(lang, "settings.passkey_source"),
            Some(t(lang, "settings.passkey_source_others")),
            widgets::segmented_box(p, seg_items).into_any_element(),
            p,
            false,
        )
        .into_any_element()];

        for m in pk.managers {
            let k_open = m.key.clone();
            let k_rem = m.key.clone();
            let status_hint = if let Some(inst) = &m.installed {
                format!("{} · {}", inst.version, t(lang, "settings.passkey_installed"))
            } else if self.toolbox.passkey_busy {
                t(lang, "settings.passkey_installing")
            } else {
                t(lang, "settings.passkey_not_installed")
            };
            let actions = if m.installed.is_some() {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        widgets::row_button(
                            format!("pk-open-{k_open}"),
                            t(lang, "settings.passkey_open"),
                            false,
                            false,
                            p,
                        )
                        .on_click(cx.listener(move |this, _, _, _| {
                            let rt = this.rt.clone();
                            let rt2 = rt.clone();
                            let k = k_open.clone();
                            rt.spawn(async move {
                                let _ = pk_cmd::passkey_manager_open(k, rt2).await;
                            });
                        })),
                    )
                    .child(
                        widgets::row_button(
                            format!("pk-rm-{k_rem}"),
                            t(lang, "settings.passkey_remove"),
                            true,
                            false,
                            p,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let rt = this.rt.clone();
                            let k = k_rem.clone();
                            cx.spawn(async move |this, cx| {
                                let rt2 = rt.clone();
                                if let Ok(Ok(dto)) = rt
                                    .spawn(async move {
                                        pk_cmd::passkey_manager_remove(k, &rt2).await
                                    })
                                    .await
                                {
                                    let _ = this.update(cx, |a, cx| {
                                        a.toolbox.passkey_settings = Some(dto);
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        })),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            rows.push(widgets::setting_row(m.name, Some(status_hint), actions, p, true).into_any_element());
        }

        if pk.source != "windows" {
            rows.push(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(p.tb_border)
                    .text_size(px(10.5))
                    .text_color(p.text_faint)
                    .child(t(lang, "settings.passkey_manager_hint"))
                    .into_any_element(),
            );
        }
        if let Some(err) = self.toolbox.passkey_error.clone() {
            rows.push(
                div()
                    .px(px(14.0))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(p.tb_border)
                    .text_size(px(11.0))
                    .text_color(p.danger)
                    .child(err)
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(11.0))
                    .text_color(p.text_dim)
                    .child(t(lang, "settings.passkey_source_desc")),
            )
            .child(widgets::section_card(t(lang, "toolbox.tabs.gamapass"), p, rows))
    }

    // -----------------------------------------------------------------------
    // Tab 5: Settings (`SettingsTab.tsx` — 100% localized & exact layout)
    // -----------------------------------------------------------------------
    fn render_settings_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let cfg = &self.config;

        let game_path_val = if cfg.game_path.is_empty() {
            t(lang, "settings.game_path_auto")
        } else {
            cfg.game_path.clone()
        };
        let lr_val = if cfg.lr_fallback_dir.is_empty() {
            t(lang, "settings.lr_fallback_auto")
        } else {
            cfg.lr_fallback_dir.clone()
        };
        let ngm_val = if cfg.classic_ngm_path.is_empty() {
            t(lang, "settings.classic_ngm_auto")
        } else {
            cfg.classic_ngm_path.clone()
        };

        let enter_opts = [
            ("ask", t(lang, "settings.enter_action_ask")),
            ("copy", t(lang, "settings.enter_action_copy")),
            ("otp", t(lang, "settings.enter_action_otp")),
        ];
        let theme_opts = [
            (Theme::System, "system", t(lang, "settings.theme.system")),
            (Theme::Dark, "dark", t(lang, "settings.theme.dark")),
            (Theme::Light, "light", t(lang, "settings.theme.light")),
        ];
        let lang_opts = [
            (Language::EnUS, "en-US", "English"),
            (Language::ZhTW, "zh-TW", "繁體中文"),
            (Language::ZhCN, "zh-CN", "简体中文"),
        ];
        let chan_opts = [
            (UpdateChannel::Release, "release", t(lang, "settings.update_channel.release")),
            (
                UpdateChannel::PreRelease,
                "pre-release",
                t(lang, "settings.update_channel.pre_release"),
            ),
        ];
        let login_view_opts = [
            (
                DefaultLoginView::Normal,
                "normal",
                t(lang, "settings.default_login_view.normal"),
            ),
            (
                DefaultLoginView::Qr,
                "qr",
                t(lang, "settings.default_login_view.qr"),
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            // Section 1: Game
            .child(widgets::section_card(
                t(lang, "settings.section.game"),
                p,
                vec![
                    widgets::setting_row(
                        t(lang, "settings.game_path"),
                        if cfg.game_path.is_empty() {
                            Some(t(lang, "settings.game_path_auto_desc"))
                        } else {
                            None
                        },
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(widgets::row_value(game_path_val, p))
                            .child(
                                widgets::row_button(
                                    "set-gp-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let picked = rt
                                            .spawn(async move {
                                                sys_cmd::open_file_dialog(&state).await
                                            })
                                            .await
                                            .ok()
                                            .flatten();
                                        if let Some(path) = picked {
                                            let _ = this.update(cx, |a, cx| {
                                                a.set_config_field("game_path", &path, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                            )
                            .when(!cfg.game_path.is_empty(), |d| {
                                d.child(
                                    widgets::row_button(
                                        "set-gp-reset",
                                        t(lang, "settings.reset"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_config_field("game_path", "", cx);
                                    })),
                                )
                            })
                            .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.lr_fallback_dir"),
                        Some(t(lang, "settings.lr_fallback_dir_desc")),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(widgets::row_value(lr_val, p))
                            .child(
                                widgets::row_button(
                                    "set-lr-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let picked = rt
                                            .spawn(async move {
                                                client_cmd::client_pick_folder(None, None).await
                                            })
                                            .await
                                            .ok()
                                            .flatten();
                                        if let Some(dir) = picked {
                                            let _ = this.update(cx, |a, cx| {
                                                a.set_config_field("lrFallbackDir", &dir, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                            )
                            .when(!cfg.lr_fallback_dir.is_empty(), |d| {
                                d.child(
                                    widgets::row_button(
                                        "set-lr-reset",
                                        t(lang, "settings.reset"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_config_field("lrFallbackDir", "", cx);
                                    })),
                                )
                            })
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.classic_ngm_path"),
                        None,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(widgets::row_value(ngm_val, p))
                            .child(
                                widgets::row_button(
                                    "set-ngm-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let rt = this.rt.clone();
                                    cx.spawn(async move |this, cx| {
                                        let state = rt.state.clone();
                                        let picked = rt
                                            .spawn(async move {
                                                sys_cmd::open_file_dialog(&state).await
                                            })
                                            .await
                                            .ok()
                                            .flatten();
                                        if let Some(path) = picked {
                                            let _ = this.update(cx, |a, cx| {
                                                a.set_config_field("classicNgmPath", &path, cx);
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                            )
                            .when(!cfg.classic_ngm_path.is_empty(), |d| {
                                d.child(
                                    widgets::row_button("set-ngm-clr", "✕", true, false, p)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_config_field("classicNgmPath", "", cx);
                                        })),
                                )
                            })
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.enter_action"),
                        Some(t(lang, "settings.enter_action_desc")),
                        widgets::segmented_box(
                            p,
                            enter_opts
                                .iter()
                                .enumerate()
                                .map(|(i, (val, lbl))| {
                                    let opt = *val;
                                    widgets::segmented_item(
                                        format!("ent-{opt}"),
                                        lbl.clone(),
                                        cfg.enter_action == opt,
                                        i + 1 < enter_opts.len(),
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("enterAction", opt, cx);
                                    }))
                                    .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                ],
            ))
            // Section 2: Appearance
            .child(widgets::section_card(
                t(lang, "settings.section.appearance"),
                p,
                vec![
                    widgets::setting_row(
                        t(lang, "settings.theme"),
                        None,
                        widgets::segmented_box(
                            p,
                            theme_opts
                                .iter()
                                .enumerate()
                                .map(|(i, (th, val, lbl))| {
                                    let v = *val;
                                    widgets::segmented_item(
                                        format!("thm-{val}"),
                                        lbl.clone(),
                                        cfg.theme == *th,
                                        i + 1 < theme_opts.len(),
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("theme", v, cx);
                                    }))
                                    .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.language"),
                        None,
                        widgets::segmented_box(
                            p,
                            lang_opts
                                .iter()
                                .enumerate()
                                .map(|(i, (l, val, lbl))| {
                                    let v = *val;
                                    widgets::segmented_item(
                                        format!("lng-{val}"),
                                        *lbl,
                                        cfg.language == *l,
                                        i + 1 < lang_opts.len(),
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("language", v, cx);
                                    }))
                                    .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.accent_color"),
                        None,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(ACCENT_PRESETS.iter().map(|(name, hex)| {
                                let active = (cfg.accent_color.is_empty() && *name == "maple")
                                    || cfg.accent_color.eq_ignore_ascii_case(hex);
                                let hex_val = if *name == "maple" { "" } else { *hex };
                                let color_u32 =
                                    u32::from_str_radix(&hex[1..], 16).unwrap_or(0xe8a23a);
                                div()
                                    .id(SharedString::from(format!("acc-{name}")))
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded(px(99.0))
                                    .bg(rgb(color_u32))
                                    .border_2()
                                    .border_color(if active {
                                        p.text
                                    } else {
                                        rgba(0x00000022).into()
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("accentColor", hex_val, cx);
                                    }))
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.compact_ui"),
                        Some(t(lang, "settings.compact_ui_desc")),
                        widgets::toggle_switch("set-compact", cfg.compact_ui, p)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let next = !this.config.compact_ui;
                                this.set_config_field(
                                    "compactUi",
                                    if next { "true" } else { "false" },
                                    cx,
                                );
                                this.sync_window_size(window);
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.disable_hardware_acceleration"),
                        Some(t(lang, "settings.disable_hardware_acceleration_desc")),
                        widgets::toggle_switch(
                            "set-disable-hw-accel",
                            cfg.disable_hardware_acceleration,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.config.disable_hardware_acceleration;
                            this.set_config_field(
                                "disableHardwareAcceleration",
                                if next { "true" } else { "false" },
                                cx,
                            );
                            let msg = t(&this.config.language, "settings.restart_required_toast")
                                .to_string();
                            this.push_toast(msg, ToastKind::Info, cx);
                        }))
                        .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                ],
            ))
            // Section 3: Updates
            .child(widgets::section_card(
                t(lang, "settings.section.updates"),
                p,
                vec![
                    widgets::setting_row(
                        t(lang, "settings.auto_update"),
                        None,
                        widgets::toggle_switch("set-autoupd", cfg.auto_update, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = !this.config.auto_update;
                                this.set_config_field(
                                    "auto_update",
                                    if next { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.update_channel"),
                        None,
                        widgets::segmented_box(
                            p,
                            chan_opts
                                .iter()
                                .enumerate()
                                .map(|(i, (ch, val, lbl))| {
                                    let v = *val;
                                    widgets::segmented_item(
                                        format!("ch-{val}"),
                                        lbl.clone(),
                                        cfg.update_channel == *ch,
                                        i + 1 < chan_opts.len(),
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("update_channel", v, cx);
                                    }))
                                    .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.github_hosts"),
                        Some(t(lang, "settings.github_hosts_desc")),
                        widgets::toggle_switch("set-gh-hosts", cfg.github_hosts, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = !this.config.github_hosts;
                                this.set_config_field(
                                    "githubHosts",
                                    if next { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                ],
            ))
            // Section 4: Network / Connection
            .child(widgets::section_card(
                t(lang, "settings.section.network"),
                p,
                vec![widgets::setting_row(
                    t(lang, "settings.webview_via_proxy"),
                    Some(t(lang, "settings.webview_via_proxy_desc")),
                    widgets::toggle_switch("set-wv-proxy", cfg.webview_via_proxy, p)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.config.webview_via_proxy;
                            this.set_config_field(
                                "webviewViaProxy",
                                if next { "true" } else { "false" },
                                cx,
                            );
                        }))
                        .into_any_element(),
                    p,
                    false,
                )
                .into_any_element()],
            ))
            // Section 5: Login (TW only, matching `SettingsTab.tsx`)
            .when(cfg.region == Region::TW, |d| {
                d.child(widgets::section_card(
                    t(lang, "settings.section.login"),
                    p,
                    vec![widgets::setting_row(
                        t(lang, "settings.default_login_view"),
                        None,
                        widgets::segmented_box(
                            p,
                            login_view_opts
                                .iter()
                                .enumerate()
                                .map(|(i, (dv, val, lbl))| {
                                    let v = *val;
                                    widgets::segmented_item(
                                        format!("dlv-{val}"),
                                        lbl.clone(),
                                        cfg.default_login_view == *dv,
                                        i + 1 < login_view_opts.len(),
                                        p,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_config_field("defaultLoginView", v, cx);
                                    }))
                                    .into_any_element()
                                })
                                .collect(),
                        )
                        .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element()],
                ))
            })
    }

    // -----------------------------------------------------------------------
    // Tab 6: Advanced (`AdvancedTab.tsx` — 100% localized & 4 exact sections)
    // -----------------------------------------------------------------------
    fn render_advanced_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let cfg = &self.config;
        let close_opts = [
            (CloseBehavior::Ask, "ask", t(lang, "settings.close_ask")),
            (CloseBehavior::Quit, "quit", t(lang, "settings.close_quit")),
            (CloseBehavior::Tray, "tray", t(lang, "settings.close_tray")),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            // Launch
            .child(widgets::section_card(
                t(lang, "settings.section.launch"),
                p,
                vec![
                    widgets::setting_row(
                        t(lang, "settings.skip_play_confirm"),
                        None,
                        widgets::toggle_switch("adv-skip", cfg.skip_play_confirm, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.skip_play_confirm;
                                this.set_config_field(
                                    "skip_play_confirm",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.auto_launch_game"),
                        None,
                        widgets::toggle_switch("adv-autolaunch", cfg.auto_launch_game, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.auto_launch_game;
                                this.set_config_field(
                                    "autoLaunchGame",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.auto_kill_patcher"),
                        Some(t(lang, "settings.auto_kill_patcher_desc")),
                        widgets::toggle_switch("adv-patcher", cfg.auto_kill_patcher, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.auto_kill_patcher;
                                this.set_config_field(
                                    "auto_kill_patcher",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.traditional_login"),
                        Some(t(lang, "settings.traditional_login_desc")),
                        widgets::toggle_switch("adv-trad", cfg.traditional_login, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.traditional_login;
                                this.set_config_field(
                                    "traditional_login",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                ],
            ))
            // Privacy
            .child(widgets::section_card(
                t(lang, "settings.section.privacy"),
                p,
                vec![
                    widgets::setting_row(
                        t(lang, "settings.hide_account_names"),
                        Some(t(lang, "settings.hide_account_names_desc")),
                        widgets::toggle_switch("adv-hide", cfg.hide_account_names, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.hide_account_names;
                                this.config.hide_account_names = n;
                                this.set_config_field(
                                    "hideAccountNames",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                                cx.notify();
                            }))
                            .into_any_element(),
                        p,
                        false,
                    )
                    .into_any_element(),
                    widgets::setting_row(
                        t(lang, "settings.gamepass_incognito"),
                        None,
                        widgets::toggle_switch("adv-incog", cfg.gamepass_incognito, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = !this.config.gamepass_incognito;
                                this.set_config_field(
                                    "gamepass_incognito",
                                    if n { "true" } else { "false" },
                                    cx,
                                );
                            }))
                            .into_any_element(),
                        p,
                        true,
                    )
                    .into_any_element(),
                ],
            ))
            // Window
            .child(widgets::section_card(
                t(lang, "settings.section.window"),
                p,
                vec![widgets::setting_row(
                    t(lang, "settings.close_behavior"),
                    Some(t(lang, "settings.close_behavior_desc")),
                    widgets::segmented_box(
                        p,
                        close_opts
                            .iter()
                            .enumerate()
                            .map(|(i, (cb, val, lbl))| {
                                let v = *val;
                                widgets::segmented_item(
                                    format!("cb-{val}"),
                                    lbl.clone(),
                                    cfg.close_behavior == *cb,
                                    i + 1 < close_opts.len(),
                                    p,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_config_field("closeBehavior", v, cx);
                                }))
                                .into_any_element()
                            })
                            .collect(),
                    )
                    .into_any_element(),
                    p,
                    false,
                )
                .into_any_element()],
            ))
            // Debugging
            .child(widgets::section_card(
                t(lang, "settings.section.debug"),
                p,
                vec![widgets::setting_row(
                    t(lang, "settings.debug_console"),
                    None,
                    widgets::toggle_switch("adv-dbg", cfg.debug_logging, p)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = !this.config.debug_logging;
                            this.set_config_field(
                                "debug_logging",
                                if n { "true" } else { "false" },
                                cx,
                            );
                            sys_cmd::toggle_debug_window(n, &this.rt);
                        }))
                        .into_any_element(),
                    p,
                    false,
                )
                .into_any_element()],
            ))
    }

    // -----------------------------------------------------------------------
    // Tab 7: About (`AboutTab.tsx` — 100% localized & exact 2-col link tiles)
    // -----------------------------------------------------------------------
    fn render_about_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let channel_label = if self.config.update_channel == UpdateChannel::PreRelease {
            t(lang, "toolbox.about.channel_prerelease")
        } else {
            t(lang, "toolbox.about.channel_stable")
        };
        let version_status: Option<String> = if self.toolbox.checking_update {
            Some(t(lang, "toolbox.about.checking_update"))
        } else if self.update.available.is_some() {
            Some(t(lang, "toolbox.about.update_available_short"))
        } else if self.toolbox.update_checked_none {
            Some(t(lang, "toolbox.about.no_update"))
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .py(px(4.0))
            // Header (`AboutTab.tsx`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        img(assets::app_logo())
                            .w(px(44.0))
                            .h(px(44.0))
                            .rounded(px(10.0)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "app.name")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(p.text_dim)
                                            .child(format!("v{}", self.app_version)),
                                    )
                                    .when_some(version_status, |d, st| {
                                        let is_avail = self.update.available.is_some();
                                        d.child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(p.text_faint)
                                                .child("·"),
                                        )
                                        .child(
                                            div()
                                                .id("about-ver-status")
                                                .text_size(px(11.0))
                                                .text_color(if is_avail {
                                                    p.accent
                                                } else {
                                                    p.text_dim
                                                })
                                                .when(is_avail, |d| {
                                                    d.cursor_pointer().on_click(cx.listener(
                                                        |this, _, _, cx| {
                                                            this.update.dialog_open = true;
                                                            cx.notify();
                                                        },
                                                    ))
                                                })
                                                .child(st),
                                        )
                                    }),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        widgets::secondary_btn("about-guide", t(lang, "onboarding.reopen"), p)
                            .h(px(30.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.onboarding_step = 0;
                                this.onboarding_open = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        widgets::secondary_btn(
                            "about-chk-upd",
                            if self.toolbox.checking_update {
                                t(lang, "toolbox.about.checking_update")
                            } else {
                                t(lang, "toolbox.about.check_update")
                            },
                            p,
                        )
                        .h(px(30.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.toolbox.checking_update {
                                return;
                            }
                            this.toolbox.checking_update = true;
                            this.toolbox.update_checked_none = false;
                            let rt = this.rt.clone();
                            cx.spawn(async move |this, cx| {
                                let rt2 = rt.clone();
                                let res = rt
                                    .spawn(async move {
                                        upd_cmd::check_update(Some(true), &rt2).await
                                    })
                                    .await;
                                let _ = this.update(cx, |app, cx| {
                                    app.toolbox.checking_update = false;
                                    match res {
                                        Ok(Ok(Some(info))) => {
                                            app.update.available = Some(info);
                                            app.update.dialog_open = true;
                                            app.probe_github_for_update(cx);
                                        }
                                        Ok(Ok(None)) => {
                                            app.toolbox.update_checked_none = true;
                                            let msg = t(
                                                &app.config.language,
                                                "toolbox.about.no_update",
                                            );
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
                            cx.notify();
                        })),
                    ),
            )
            // Merged Info Table + Disclaimer (`AboutTab.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(p.tb_border)
                    // Disclaimer row
                    .child(
                        div()
                            .px(px(16.0))
                            .py(px(8.0))
                            .bg(rgba(0xeab3080d))
                            .border_b_1()
                            .border_color(p.tb_border)
                            .text_size(px(10.0))
                            .text_color(p.text_dim)
                            .child(format!("⚠️ {}", t(lang, "toolbox.about.disclaimer"))),
                    )
                    .child(about_info_row(
                        t(lang, "toolbox.about.update_channel"),
                        channel_label,
                        false,
                        p,
                    ))
                    .child(about_info_row(
                        t(lang, "toolbox.about.frontend"),
                        "Rust Native GPUI 0.3".into(),
                        false,
                        p,
                    ))
                    .child(about_info_row(
                        t(lang, "toolbox.about.backend"),
                        "Rust (Zero Tauri · DirectX 11)".into(),
                        false,
                        p,
                    ))
                    .child(about_info_row(
                        t(lang, "toolbox.about.platform"),
                        self.toolbox.platform_info.clone(),
                        false,
                        p,
                    ))
                    .child(about_info_row(
                        t(lang, "toolbox.about.license_label"),
                        "MIT License".into(),
                        true,
                        p,
                    )),
            )
            // 2-column grid of 6 link tiles (`AboutTab.tsx`)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                about_tile(
                                    "lnk-web",
                                    "globe",
                                    t(lang, "toolbox.about.website"),
                                    "↗",
                                    p,
                                )
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external(
                                        "https://lshw54.github.io/maplelink/",
                                    );
                                }),
                            )
                            .child(
                                about_tile(
                                    "lnk-guide",
                                    "book",
                                    t(lang, "toolbox.about.guide"),
                                    "↗",
                                    p,
                                )
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external(
                                        "https://lshw54.github.io/maplelink/guide",
                                    );
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                about_tile(
                                    "lnk-gh",
                                    "github",
                                    t(lang, "toolbox.about.github_project"),
                                    "↗",
                                    p,
                                )
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external(
                                        "https://github.com/lshw54/maplelink",
                                    );
                                }),
                            )
                            .child(
                                about_tile(
                                    "lnk-issues",
                                    "bug",
                                    t(lang, "toolbox.about.issues"),
                                    "↗",
                                    p,
                                )
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external(
                                        "https://github.com/lshw54/maplelink/issues",
                                    );
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                about_tile(
                                    "lnk-discord",
                                    "discord",
                                    t(lang, "toolbox.about.discord"),
                                    "↗",
                                    p,
                                )
                                .on_click(|_, _, _| {
                                    let _ = sys_cmd::open_external(DISCORD_INVITE);
                                }),
                            )
                            .child(
                                about_tile(
                                    "lnk-qq",
                                    "chat",
                                    t(lang, "toolbox.about.qq"),
                                    QQ_CONTACT,
                                    p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        QQ_CONTACT.to_string(),
                                    ));
                                    let msg = t(&this.config.language, "common.copied");
                                    this.push_toast(msg, ToastKind::Success, cx);
                                })),
                            ),
                    ),
            )
            // Copyright
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pt(px(2.0))
                    .text_size(px(10.0))
                    .text_color(p.text_faint)
                    .child("© 2026 MapleLink Contributors · MIT License"),
            )
    }

    // -----------------------------------------------------------------------
    // Standalone Web-Launch Page (`WebLaunchPage.tsx` + `WebLaunchTab.tsx`)
    // -----------------------------------------------------------------------
    pub fn render_web_launch_page(
        &self,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = &self.config.language;
        let st = self.toolbox.web_launch_status.clone();
        let registered = st.as_ref().is_some_and(|s| s.registered);
        let all_ready = st.as_ref().is_some_and(|s| {
            s.exe_name_ok && s.game_path_ok && s.lr_ready && s.gamania_installed
        });
        let cfg = &self.config;

        let banner_text = if !all_ready {
            t(lang, "web_launch.not_ready")
        } else if registered {
            t(lang, "web_launch.ready_enabled")
        } else {
            t(lang, "web_launch.ready_disabled")
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.tb_bg)
            // Header (`WebLaunchPage.tsx`)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(p.tb_border)
                    .child(icons::icon("globe", 16.0).text_color(p.accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(t(lang, "web_launch.title")),
                    )
                    .child(
                        widgets::secondary_btn("wl-back", t(lang, "shared.titlebar.back"), p)
                            .h(px(28.0))
                            .border_color(p.tb_border)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_back(window, cx);
                            })),
                    ),
            )
            // Scrollable body
            .child(
                div()
                    .id("wl-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(16.0))
                    .gap(px(14.0))
                    // Intro + readiness status pill
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(p.text_dim)
                                    .child(t(lang, "web_launch.intro")),
                            )
                            .child(
                                div()
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(if all_ready && registered {
                                        rgba(0x4ade8018)
                                    } else if all_ready {
                                        rgba(0xe8a23a14)
                                    } else {
                                        rgba(0xef444418)
                                    })
                                    .border_1()
                                    .border_color(if all_ready && registered {
                                        Hsla::from(rgb(0x4ade80))
                                    } else if all_ready {
                                        p.accent_border
                                    } else {
                                        p.danger
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if all_ready && registered {
                                        Hsla::from(rgb(0x4ade80))
                                    } else if all_ready {
                                        p.accent
                                    } else {
                                        p.danger
                                    })
                                    .child(banner_text),
                            ),
                    )
                    // Main behavior section
                    .child(widgets::section_card(
                        t(lang, "web_launch.section_behavior"),
                        p,
                        vec![
                            widgets::setting_row(
                                t(lang, "web_launch.enable"),
                                Some(if registered {
                                    t(lang, "web_launch.enable_on_hint")
                                } else {
                                    t(lang, "web_launch.enable_off_hint")
                                }),
                                widgets::toggle_switch("wl-enable", registered, p)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        match sys_cmd::set_web_launch_intercept(!registered) {
                                            Ok(()) => {
                                                let msg = t(
                                                    &this.config.language,
                                                    if !registered {
                                                        "web_launch.enabled_msg"
                                                    } else {
                                                        "web_launch.disabled_msg"
                                                    },
                                                );
                                                this.push_toast(msg, ToastKind::Success, cx);
                                                this.refresh_web_launch_status(cx);
                                            }
                                            Err(e) => {
                                                let msg = this.err_msg(&e);
                                                this.push_toast(msg, ToastKind::Error, cx);
                                            }
                                        }
                                    }))
                                    .into_any_element(),
                                p,
                                false,
                            )
                            .into_any_element(),
                            widgets::setting_row(
                                t(lang, "web_launch.auto_launch"),
                                Some(t(lang, "web_launch.auto_launch_hint")),
                                widgets::toggle_switch("wl-al", cfg.web_launch_auto_launch, p)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let n = !this.config.web_launch_auto_launch;
                                        this.set_config_field(
                                            "webLaunchAutoLaunch",
                                            if n { "true" } else { "false" },
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                                p,
                                true,
                            )
                            .into_any_element(),
                            widgets::setting_row(
                                t(lang, "web_launch.auto_paste"),
                                Some(t(lang, "web_launch.auto_paste_hint")),
                                widgets::toggle_switch("wl-ap", cfg.web_launch_auto_paste, p)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let n = !this.config.web_launch_auto_paste;
                                        this.set_config_field(
                                            "webLaunchAutoPaste",
                                            if n { "true" } else { "false" },
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                                p,
                                true,
                            )
                            .into_any_element(),
                            widgets::setting_row(
                                t(lang, "web_launch.keep_on"),
                                Some(t(lang, "web_launch.keep_on_hint")),
                                widgets::toggle_switch("wl-keep", cfg.web_launch_keep_on, p)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let n = !this.config.web_launch_keep_on;
                                        this.set_config_field(
                                            "webLaunchKeepOn",
                                            if n { "true" } else { "false" },
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                                p,
                                true,
                            )
                            .into_any_element(),
                        ],
                    ))
                    // Self-check section
                    .when_some(st, |d, s| {
                        let exe_val = if s.exe_name_ok {
                            s.exe_name.clone()
                        } else {
                            t(lang, "web_launch.check_exe_bad")
                        };
                        let gp_val = if s.game_path_ok {
                            s.game_path.clone()
                        } else if s.game_path.is_empty() {
                            t(lang, "web_launch.check_game_path_missing")
                        } else {
                            t(lang, "web_launch.check_game_path_bad")
                        };
                        let lr_val = t(
                            lang,
                            if s.lr_ready {
                                "web_launch.check_lr_ok"
                            } else {
                                "web_launch.check_lr_bad"
                            },
                        );
                        let gm_val = t(
                            lang,
                            if s.gamania_installed {
                                "web_launch.check_gamania_ok"
                            } else {
                                "web_launch.check_gamania_bad"
                            },
                        );
                        d.child(widgets::section_card(
                            t(lang, "web_launch.section_check"),
                            p,
                            vec![
                                check_row(
                                    t(lang, "web_launch.check_exe"),
                                    exe_val,
                                    s.exe_name_ok,
                                    p,
                                    false,
                                )
                                .into_any_element(),
                                check_row(
                                    t(lang, "web_launch.check_game_path"),
                                    gp_val,
                                    s.game_path_ok,
                                    p,
                                    true,
                                )
                                .into_any_element(),
                                check_row(
                                    t(lang, "web_launch.check_lr"),
                                    lr_val,
                                    s.lr_ready,
                                    p,
                                    true,
                                )
                                .into_any_element(),
                                check_row(
                                    t(lang, "web_launch.check_gamania"),
                                    gm_val,
                                    s.gamania_installed,
                                    p,
                                    true,
                                )
                                .into_any_element(),
                            ],
                        ))
                    })
                    // Live test section
                    .child(widgets::section_card(
                        t(lang, "web_launch.section_test"),
                        p,
                        vec![widgets::setting_row(
                            t(lang, "web_launch.test_run"),
                            Some(t(lang, "web_launch.test_desc")),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    widgets::row_button(
                                        "wl-recheck",
                                        t(lang, "web_launch.recheck"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_web_launch_status(cx);
                                    })),
                                )
                                .child(
                                    widgets::primary_btn(
                                        "wl-test",
                                        if self.toolbox.web_launch_testing {
                                            t(lang, "web_launch.testing_now")
                                        } else {
                                            t(lang, "web_launch.test_run")
                                        },
                                        p,
                                        self.toolbox.web_launch_testing,
                                    )
                                    .h(px(30.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toolbox.web_launch_testing = true;
                                        let rt = this.rt.clone();
                                        cx.spawn(async move |this, cx| {
                                            let state = rt.state.clone();
                                            let (g, gm) = rt
                                                .spawn(async move {
                                                    let a = sys_cmd::web_launch_test_game(&state)
                                                        .await
                                                        .unwrap_or_default();
                                                    let b = sys_cmd::web_launch_test_gamania()
                                                        .await
                                                        .unwrap_or_default();
                                                    (a, b)
                                                })
                                                .await
                                                .unwrap_or_default();
                                            let _ = this.update(cx, |app, cx| {
                                                app.toolbox.web_launch_testing = false;
                                                app.toolbox.web_launch_test_game = Some(g);
                                                app.toolbox.web_launch_test_gamania = Some(gm);
                                                app.refresh_web_launch_status(cx);
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                        cx.notify();
                                    })),
                                )
                                .into_any_element(),
                            p,
                            false,
                        )
                        .into_any_element()],
                    ))
                    .when_some(self.toolbox.web_launch_test_game.clone(), |d, g| {
                        let gm = self
                            .toolbox
                            .web_launch_test_gamania
                            .clone()
                            .unwrap_or_default();
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.text_dim)
                                .child(format!(
                                    "{}: {} · {}: {}",
                                    t(lang, "web_launch.test_game_label"),
                                    g,
                                    t(lang, "web_launch.test_gamania_label"),
                                    gm
                                )),
                        )
                    }),
            )
    }
}

fn about_info_row(label: String, value: String, last: bool, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(16.0))
        .py(px(8.0))
        .bg(p.tb_card)
        .when(!last, |d| d.border_b_1().border_color(p.tb_border))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text_dim)
                .child(label),
        )
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(value),
        )
}

fn about_tile(
    id: &'static str,
    icon_name: &'static str,
    label: String,
    trailing: &'static str,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(10.0))
        .bg(p.tb_card)
        .border_1()
        .border_color(p.tb_border)
        .cursor_pointer()
        .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
        .child(icons::icon(icon_name, 14.0).text_color(p.text_dim))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.text)
                .child(label),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(10.0))
                .text_color(p.text_faint)
                .child(trailing),
        )
}

fn check_row(label: String, value: String, ok: bool, p: &Palette, border_top: bool) -> gpui::Div {
    widgets::setting_row(
        label,
        Some(value),
        div()
            .flex_shrink_0()
            .text_size(px(12.0))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(if ok { p.success } else { p.danger })
            .child(if ok { "✓" } else { "✕" })
            .into_any_element(),
        p,
        border_top,
    )
}
