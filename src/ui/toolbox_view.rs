//! ToolboxPage (grouped sidebar: Tools, Announcements, Account Manager + Import/Export,
//! GamaPass & Passkey Manager, Unified Settings + Search/Categories, About) & WebLaunchPage
//! in pure GPUI 0.3.0.

use chrono::Datelike;
use gpui::{div, img, prelude::*, px, rgb, rgba, ClipboardItem, Context, Hsla, SharedString};

use crate::commands::{
    auth as auth_cmd, client as client_cmd, passkey as pk_cmd, system as sys_cmd, update as upd_cmd,
};
use crate::i18n::{t, tf};
use crate::models::config::{CloseBehavior, DefaultLoginView, Language, Theme, UpdateChannel};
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

        type NavItem = (ToolboxTab, &'static str, &'static str);
        type NavGroup = (&'static str, &'static [NavItem]);
        let nav_groups: &[NavGroup] = &[
            (
                "toolbox.nav_group.general",
                &[
                    (ToolboxTab::Tools, "toolbox.tabs.tools", "toolbox"),
                    (
                        ToolboxTab::Announcements,
                        "toolbox.tabs.announcements",
                        "megaphone",
                    ),
                ],
            ),
            (
                "toolbox.nav_group.account",
                &[
                    (
                        ToolboxTab::AccountManager,
                        "toolbox.tabs.account_manager",
                        "users",
                    ),
                    (ToolboxTab::GamaPass, "toolbox.tabs.gamapass", "key"),
                ],
            ),
            (
                "toolbox.nav_group.system",
                &[
                    (ToolboxTab::Settings, "toolbox.tabs.settings", "settings"),
                    (ToolboxTab::About, "toolbox.tabs.about", "info"),
                ],
            ),
        ];

        let mut sidebar_items: Vec<gpui::AnyElement> = Vec::new();
        for (g_idx, (group_key, items)) in nav_groups.iter().enumerate() {
            if compact {
                if g_idx > 0 {
                    sidebar_items.push(
                        div()
                            .mx(px(12.0))
                            .my(px(4.0))
                            .h(px(1.0))
                            .bg(p.tb_border)
                            .into_any_element(),
                    );
                }
            } else {
                sidebar_items.push(
                    div()
                        .px(px(14.0))
                        .pt(px(if g_idx > 0 { 10.0 } else { 2.0 }))
                        .pb(px(4.0))
                        .text_size(px(p.fs(10.0)))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text_faint)
                        .child(t(lang, group_key))
                        .into_any_element(),
                );
            }

            for &(tab, key, icon_name) in *items {
                let active = self.toolbox_tab == tab;
                let fg = if active { p.accent } else { p.text_dim };
                let label = t(lang, key);
                sidebar_items.push(
                    div()
                        .id(SharedString::from(format!("tb-nav-{key}")))
                        .relative()
                        .flex()
                        .when(compact, |d| {
                            d.flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(2.0))
                                .mx(px(6.0))
                                .my(px(1.5))
                                .px(px(2.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if active {
                                    p.accent_border
                                } else {
                                    gpui::transparent_black()
                                })
                                .when(active, |d| d.bg(p.accent_soft))
                        })
                        .when(!compact, |d| {
                            d.items_center()
                                .gap(px(9.0))
                                .mx(px(8.0))
                                .my(px(1.0))
                                .px(px(10.0))
                                .py(px(7.5))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if active {
                                    p.accent_border
                                } else {
                                    gpui::transparent_black()
                                })
                                .when(active, |d| {
                                    d.bg(p.accent_soft).child(
                                        div()
                                            .absolute()
                                            .left(px(0.0))
                                            .top(px(6.0))
                                            .bottom(px(6.0))
                                            .w(px(3.0))
                                            .rounded(px(99.0))
                                            .bg(p.accent),
                                    )
                                })
                        })
                        .text_color(fg)
                        .text_size(px(if compact { 9.0 } else { p.fs(12.0) }))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .when(!active, |d| d.hover(|s| s.bg(p.surface).text_color(p.text)))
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
                        .child(div().overflow_hidden().whitespace_nowrap().child(label))
                        .into_any_element(),
                );
            }
        }

        let page_header: gpui::AnyElement = match self.toolbox_tab {
            ToolboxTab::Settings => self.render_settings_header(p, cx).into_any_element(),
            ToolboxTab::Tools => widgets::toolbox_page_header(
                t(lang, "toolbox.tabs.tools"),
                if compact {
                    None
                } else {
                    Some(t(lang, "toolbox.subtitle.tools"))
                },
                None,
                p,
            )
            .into_any_element(),
            ToolboxTab::Announcements => widgets::toolbox_page_header(
                t(lang, "toolbox.tabs.announcements"),
                if compact {
                    None
                } else {
                    Some(t(lang, "toolbox.subtitle.announcements"))
                },
                None,
                p,
            )
            .into_any_element(),
            ToolboxTab::AccountManager => widgets::toolbox_page_header(
                t(lang, "toolbox.tabs.account_manager"),
                if compact {
                    None
                } else {
                    Some(t(lang, "toolbox.subtitle.account_manager"))
                },
                None,
                p,
            )
            .into_any_element(),
            ToolboxTab::GamaPass => widgets::toolbox_page_header(
                t(lang, "toolbox.tabs.gamapass"),
                if compact {
                    None
                } else {
                    Some(t(lang, "toolbox.subtitle.gamapass"))
                },
                None,
                p,
            )
            .into_any_element(),
            ToolboxTab::About => widgets::toolbox_page_header(
                t(lang, "toolbox.tabs.about"),
                if compact {
                    None
                } else {
                    Some(t(lang, "toolbox.subtitle.about"))
                },
                None,
                p,
            )
            .into_any_element(),
        };

        div()
            .flex()
            .size_full()
            .bg(p.tb_bg)
            // Left grouped nav sidebar (164px normal / 64px compact)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(if compact { 64.0 } else { 164.0 }))
                    .flex_shrink_0()
                    .pt(px(if compact { 8.0 } else { 10.0 }))
                    .pb(px(10.0))
                    .bg(p.tb_nav_bg)
                    .when(self.onboarding_spotlight() == Some("toolbox"), |d| {
                        d.border_2()
                            .border_color(p.accent)
                            .shadow(p.accent_shadow(18.0, 0.0))
                    })
                    .when(self.onboarding_spotlight() != Some("toolbox"), |d| {
                        d.border_r_1().border_color(p.tb_border)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .children(sidebar_items),
                    )
                    // Pinned Back button
                    .child(
                        div()
                            .pt(px(8.0))
                            .px(px(if compact { 6.0 } else { 10.0 }))
                            .border_t_1()
                            .border_color(p.tb_border)
                            .child(
                                div()
                                    .id("tb-back")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.0))
                                    .w_full()
                                    .h(px(30.0))
                                    .rounded(px(8.0))
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.tb_border)
                                    .text_size(px(p.fs(11.5)))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(p.text_dim)
                                    .whitespace_nowrap()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                                    .active(|s| s.opacity(0.82))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.go_back(window, cx);
                                    }))
                                    .child(icons::icon("arrow-left", 12.0).text_color(p.text_dim))
                                    .when(!compact, |d| d.child(t(lang, "shared.titlebar.back"))),
                            ),
                    ),
            )
            // Right pane: fixed sticky header + smooth scrollable content body
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(page_header)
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
                                        ToolboxTab::Tools => {
                                            self.render_tools_tab(p, cx).into_any_element()
                                        }
                                        ToolboxTab::Announcements => {
                                            self.render_announcements_tab(p, cx).into_any_element()
                                        }
                                        ToolboxTab::AccountManager => self
                                            .render_account_manager_tab(p, cx)
                                            .into_any_element(),
                                        ToolboxTab::GamaPass => {
                                            self.render_gamapass_tab(p, cx).into_any_element()
                                        }
                                        ToolboxTab::Settings => {
                                            self.render_settings_tab(p, cx).into_any_element()
                                        }
                                        ToolboxTab::About => {
                                            self.render_about_tab(p, cx).into_any_element()
                                        }
                                    }),
                                ("tb-tab-anim", self.tab_anim_gen),
                                150,
                                4.0,
                            )),
                    ),
            )
    }

    fn clear_settings_search(&mut self, cx: &mut Context<Self>) {
        self.toolbox.settings_search_query.clear();
        self.settings_search_input
            .update(cx, |i, cx| i.set_text("", cx));
        cx.notify();
    }

    fn render_settings_header(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let compact = self.config.compact_ui;
        let has_query = !self.toolbox.settings_search_query.trim().is_empty();

        let categories = [
            (SettingsCategory::All, "settings.category.all"),
            (SettingsCategory::Appearance, "settings.category.appearance"),
            (SettingsCategory::Game, "settings.category.game"),
            (SettingsCategory::Launch, "settings.category.launch"),
            (SettingsCategory::Network, "settings.category.network"),
            (SettingsCategory::Privacy, "settings.category.privacy"),
        ];

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(10.0))
            .px(px(16.0))
            .pt(px(11.0))
            .pb(px(10.0))
            .border_b_1()
            .border_color(p.tb_border)
            // Top bar: Title + Subtitle on left, Native Search Input on right
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(p.fs(14.0)))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.text)
                                    .child(t(lang, "toolbox.tabs.settings")),
                            )
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .text_size(px(p.fs(10.5)))
                                        .text_color(p.text_faint)
                                        .child(t(lang, "toolbox.subtitle.settings")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(if compact { 184.0 } else { 226.0 }))
                            .flex_shrink_0()
                            .child(self.settings_search_input.clone())
                            .child(div().absolute().left(px(9.0)).top(px(9.0)).child(
                                icons::icon("search", 12.0).text_color(if has_query {
                                    p.accent
                                } else {
                                    p.text_faint
                                }),
                            ))
                            .when(has_query, |d| {
                                d.child(
                                    div()
                                        .id("set-search-clear-x")
                                        .absolute()
                                        .right(px(5.0))
                                        .top(px(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_settings_search(cx);
                                        }))
                                        .child(icons::icon("close", 9.5).text_color(p.text_dim)),
                                )
                            }),
                    ),
            )
            // Category filter pills (wraps cleanly on narrow / EN viewports, zero horizontal overflow)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .children(categories.into_iter().map(|(cat, key)| {
                        let active = !has_query && self.toolbox.settings_category == cat;
                        div()
                            .id(SharedString::from(format!("set-cat-{key}")))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(if active { p.accent_border } else { p.border })
                            .bg(if active {
                                p.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .whitespace_nowrap()
                            .text_size(px(p.fs(11.0)))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(if active { p.accent } else { p.text_dim })
                            .cursor_pointer()
                            .when(!active, |d| {
                                d.hover(|s| s.bg(p.surface_hover).text_color(p.text))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let had_search =
                                    !this.toolbox.settings_search_query.trim().is_empty();
                                if this.toolbox.settings_category != cat || had_search {
                                    this.tab_anim_gen = this.tab_anim_gen.wrapping_add(1);
                                }
                                this.toolbox.settings_category = cat;
                                if had_search {
                                    this.clear_settings_search(cx);
                                } else {
                                    cx.notify();
                                }
                            }))
                            .child(t(lang, key))
                    })),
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
                let proj_row = |dot: gpui::Hsla,
                                name: &'static str,
                                name_col: gpui::Hsla,
                                tag: Option<String>,
                                desc: String| {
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
                        .child(div().text_size(px(11.5)).text_color(p.text_dim).child(desc))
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
                                    let _ =
                                        sys_cmd::open_external("https://github.com/pungin/Beanfun");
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
                                    let _ = sys_cmd::open_external(
                                        "https://github.com/pungin/Beanfun/issues/323",
                                    );
                                })
                                .child(format!(
                                    "{} ↗",
                                    t(lang, "announcement.dual_track.more_info_link")
                                )),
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
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.text_faint)
                                .child(name),
                        )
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
                                    div().text_size(px(11.0)).text_color(p.text_dim).child(date),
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
                div().flex().items_center().gap(px(6.0)).children(
                    [("notice", notice_count), ("update", update_count)]
                        .into_iter()
                        .map(|(id, cnt)| {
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
                        }),
                ),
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
                format!(
                    "{} · {}",
                    inst.version,
                    t(lang, "settings.passkey_installed")
                )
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
                                if let Ok(Ok(dto)) =
                                    rt.spawn(async move {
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
            rows.push(
                widgets::setting_row(m.name, Some(status_hint), actions, p, true)
                    .into_any_element(),
            );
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
            .child(widgets::section_card(
                t(lang, "toolbox.tabs.gamapass"),
                p,
                rows,
            ))
    }

    // -----------------------------------------------------------------------
    // Tab 5: Unified Settings (General + Advanced, with live search & categories)
    // -----------------------------------------------------------------------
    fn render_settings_tab(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let cfg = &self.config;
        let compact = cfg.compact_ui;
        let query = self.toolbox.settings_search_query.trim().to_lowercase();
        let active_cat = self.toolbox.settings_category;
        let show_cat = |cat: SettingsCategory| {
            !query.is_empty() || active_cat == SettingsCategory::All || active_cat == cat
        };

        let mut sections: Vec<gpui::AnyElement> = Vec::new();

        // -------------------------------------------------------------------
        // Section 1: Appearance (theme, language, accent_color, compact_ui, hw_accel)
        // -------------------------------------------------------------------
        if show_cat(SettingsCategory::Appearance) {
            let sec_title = t(lang, "settings.section.appearance");
            let mut rows: Vec<gpui::AnyElement> = Vec::new();

            let theme_lbl = t(lang, "settings.theme");
            if matches_setting_query(
                &query,
                &sec_title,
                &theme_lbl,
                None,
                "theme dark light system 主題 深色 淺色 系統 主题 浅色",
            ) {
                let theme_opts = [
                    (Theme::System, "system", t(lang, "settings.theme.system")),
                    (Theme::Dark, "dark", t(lang, "settings.theme.dark")),
                    (Theme::Light, "light", t(lang, "settings.theme.light")),
                ];
                rows.push(
                    widgets::setting_row(
                        theme_lbl,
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let lang_lbl = t(lang, "settings.language");
            if matches_setting_query(
                &query,
                &sec_title,
                &lang_lbl,
                None,
                "language english zh-tw zh-cn 語言 繁體 簡體 语言 简体",
            ) {
                let lang_opts = [
                    (Language::EnUS, "en-US", "English"),
                    (Language::ZhTW, "zh-TW", "繁體中文"),
                    (Language::ZhCN, "zh-CN", "简体中文"),
                ];
                rows.push(
                    widgets::setting_row(
                        lang_lbl,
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let acc_lbl = t(lang, "settings.accent_color");
            if matches_setting_query(
                &query,
                &sec_title,
                &acc_lbl,
                None,
                "accent color maple blue teal green purple pink red 主題色 顏色 色票 楓葉橙 主题色 颜色",
            ) {
                let active_preset_name = ACCENT_PRESETS
                    .iter()
                    .find(|(name, hex)| {
                        (cfg.accent_color.is_empty() && *name == "maple")
                            || cfg.accent_color.eq_ignore_ascii_case(hex)
                    })
                    .map(|(name, _)| t(lang, &format!("settings.accent.{name}")))
                    .unwrap_or_else(|| cfg.accent_color.clone());

                rows.push(
                    widgets::setting_row(
                        acc_lbl,
                        None,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .text_size(px(p.fs(11.0)))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(p.text_dim)
                                        .whitespace_nowrap()
                                        .child(active_preset_name),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .children(ACCENT_PRESETS.iter().map(|(name, hex)| {
                                        let active = (cfg.accent_color.is_empty()
                                            && *name == "maple")
                                            || cfg.accent_color.eq_ignore_ascii_case(hex);
                                        let hex_val = if *name == "maple" { "" } else { *hex };
                                        let color_u32 = u32::from_str_radix(&hex[1..], 16)
                                            .unwrap_or(0xe8a23a);
                                        let swatch_col: Hsla = rgb(color_u32).into();
                                        div()
                                            .id(SharedString::from(format!("acc-{name}")))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .p(px(2.0))
                                            .rounded(px(99.0))
                                            .border_2()
                                            .border_color(if active {
                                                swatch_col
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.88))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_config_field("accentColor", hex_val, cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .w(px(18.0))
                                                    .h(px(18.0))
                                                    .rounded(px(99.0))
                                                    .bg(swatch_col)
                                                    .border_1()
                                                    .border_color(rgba(0x00000024))
                                                    .when(active, |d| {
                                                        d.child(
                                                            icons::icon("check", 10.5)
                                                                .text_color(rgb(0xffffff)),
                                                        )
                                                    }),
                                            )
                                    })),
                            )
                            .into_any_element(),
                        p,
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let compact_lbl = t(lang, "settings.compact_ui");
            let compact_desc = t(lang, "settings.compact_ui_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &compact_lbl,
                Some(&compact_desc),
                "compact ui mini window launcher 精簡 精简 小巧 單欄",
            ) {
                rows.push(
                    widgets::setting_row(
                        compact_lbl,
                        Some(compact_desc),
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let hw_lbl = t(lang, "settings.disable_hardware_acceleration");
            let hw_desc = t(lang, "settings.disable_hardware_acceleration_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &hw_lbl,
                Some(&hw_desc),
                "gpu cpu hardware acceleration software render warp 硬體加速 硬件加速 重啟 重启 卡頓",
            ) {
                rows.push(
                    widgets::setting_row_with_badge(
                        hw_lbl,
                        Some((
                            t(lang, "settings.badge_restart"),
                            p.warning_soft,
                            p.warning,
                        )),
                        Some(hw_desc),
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            if !rows.is_empty() {
                sections.push(widgets::section_card(sec_title, p, rows).into_any_element());
            }
        }

        // -------------------------------------------------------------------
        // Section 2: Game & Paths (game_path, lr_fallback_dir, classic_ngm_path, enter_action)
        // -------------------------------------------------------------------
        if show_cat(SettingsCategory::Game) {
            let sec_title = t(lang, "settings.section.game");
            let mut rows: Vec<gpui::AnyElement> = Vec::new();

            let gp_lbl = t(lang, "settings.game_path");
            let gp_desc = t(lang, "settings.game_path_auto_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &gp_lbl,
                Some(&gp_desc),
                "game path maplestory exe browse detect reset 遊戲路徑 游戏路径 自動偵測 瀏覽 重設",
            ) {
                let gp_custom = !cfg.game_path.is_empty();
                let gp_display = if gp_custom {
                    cfg.game_path.clone()
                } else {
                    t(lang, "settings.game_path_auto")
                };
                let gp_status = t(
                    lang,
                    if gp_custom {
                        "settings.path_status_custom"
                    } else {
                        "settings.path_status_auto"
                    },
                );
                let detecting = self.toolbox.detecting_game_path;

                rows.push(
                    widgets::path_setting_row(
                        gp_lbl,
                        gp_custom,
                        gp_status,
                        gp_display,
                        Some(gp_desc),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                widgets::accent_row_button(
                                    "set-gp-detect",
                                    Some("sparkles"),
                                    if detecting {
                                        t(lang, "settings.detecting")
                                    } else {
                                        t(lang, "settings.detect")
                                    },
                                    detecting,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.toolbox.detecting_game_path {
                                            return;
                                        }
                                        this.toolbox.detecting_game_path = true;
                                        cx.notify();
                                        let rt = this.rt.clone();
                                        cx.spawn(async move |this, cx| {
                                            let state = rt.state.clone();
                                            let found = rt
                                                .spawn(async move {
                                                    sys_cmd::detect_game_path(&state).await
                                                })
                                                .await;
                                            let _ = this.update(cx, |a, cx| {
                                                a.toolbox.detecting_game_path = false;
                                                match found {
                                                    Ok(Ok(Some(path)))
                                                        if !path.trim().is_empty() =>
                                                    {
                                                        a.set_config_field("game_path", &path, cx);
                                                        let msg = t(
                                                            &a.config.language,
                                                            "settings.detect_found",
                                                        );
                                                        a.push_toast(msg, ToastKind::Success, cx);
                                                    }
                                                    _ => {
                                                        let msg = t(
                                                            &a.config.language,
                                                            "settings.detect_not_found",
                                                        );
                                                        a.push_toast(msg, ToastKind::Info, cx);
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    },
                                )),
                            )
                            .child(
                                widgets::row_button(
                                    "set-gp-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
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
                                    },
                                )),
                            )
                            .when(gp_custom, |d| {
                                d.child(
                                    widgets::row_button(
                                        "set-gp-reset",
                                        t(lang, "settings.reset"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.set_config_field("game_path", "", cx);
                                        },
                                    )),
                                )
                            })
                            .into_any_element(),
                        p,
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let lr_lbl = t(lang, "settings.lr_fallback_dir");
            let lr_desc = t(lang, "settings.lr_fallback_dir_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &lr_lbl,
                Some(&lr_desc),
                "lr fallback dir locale remulator ascii 語系 備用資料夾 路径",
            ) {
                let lr_custom = !cfg.lr_fallback_dir.is_empty();
                let lr_display = if lr_custom {
                    cfg.lr_fallback_dir.clone()
                } else {
                    t(lang, "settings.lr_fallback_auto")
                };
                let lr_status = t(
                    lang,
                    if lr_custom {
                        "settings.path_status_custom"
                    } else {
                        "settings.path_status_auto"
                    },
                );

                rows.push(
                    widgets::path_setting_row(
                        lr_lbl,
                        lr_custom,
                        lr_status,
                        lr_display,
                        Some(lr_desc),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                widgets::row_button(
                                    "set-lr-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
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
                                    },
                                )),
                            )
                            .when(lr_custom, |d| {
                                d.child(
                                    widgets::row_button(
                                        "set-lr-reset",
                                        t(lang, "settings.reset"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.set_config_field("lrFallbackDir", "", cx);
                                        },
                                    )),
                                )
                            })
                            .into_any_element(),
                        p,
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let ngm_lbl = t(lang, "settings.classic_ngm_path");
            let ngm_desc = t(lang, "settings.classic_ngm_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &ngm_lbl,
                Some(&ngm_desc),
                "classic ngm nexon game manager path 經典版 懷舊服 经典版 路径",
            ) {
                let ngm_custom = !cfg.classic_ngm_path.is_empty();
                let ngm_display = if ngm_custom {
                    cfg.classic_ngm_path.clone()
                } else {
                    t(lang, "settings.classic_ngm_auto")
                };
                let ngm_status = t(
                    lang,
                    if ngm_custom {
                        "settings.path_status_custom"
                    } else {
                        "settings.path_status_auto"
                    },
                );

                rows.push(
                    widgets::path_setting_row(
                        ngm_lbl,
                        ngm_custom,
                        ngm_status,
                        ngm_display,
                        Some(ngm_desc),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                widgets::row_button(
                                    "set-ngm-browse",
                                    t(lang, "settings.browse"),
                                    false,
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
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
                                    },
                                )),
                            )
                            .when(ngm_custom, |d| {
                                d.child(
                                    widgets::row_button(
                                        "set-ngm-reset",
                                        t(lang, "settings.reset"),
                                        false,
                                        false,
                                        p,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.set_config_field("classicNgmPath", "", cx);
                                        },
                                    )),
                                )
                            })
                            .into_any_element(),
                        p,
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let enter_lbl = t(lang, "settings.enter_action");
            let enter_desc = t(lang, "settings.enter_action_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &enter_lbl,
                Some(&enter_desc),
                "enter key action ask copy otp 詢問 複製 帳號 取得",
            ) {
                let enter_opts = [
                    ("ask", t(lang, "settings.enter_action_ask")),
                    ("copy", t(lang, "settings.enter_action_copy")),
                    ("otp", t(lang, "settings.enter_action_otp")),
                ];
                rows.push(
                    widgets::setting_row(
                        enter_lbl,
                        Some(enter_desc),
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            if !rows.is_empty() {
                sections.push(widgets::section_card(sec_title, p, rows).into_any_element());
            }
        }

        // -------------------------------------------------------------------
        // Section 3: Launch behavior (skip_play_confirm, auto_launch_game, auto_kill_patcher, traditional_login)
        // -------------------------------------------------------------------
        if show_cat(SettingsCategory::Launch) {
            let sec_title = t(lang, "settings.section.launch");
            let mut rows: Vec<gpui::AnyElement> = Vec::new();

            let skip_lbl = t(lang, "settings.skip_play_confirm");
            if matches_setting_query(
                &query,
                &sec_title,
                &skip_lbl,
                None,
                "skip play confirm window 跳過 跳过 啟動 确认",
            ) {
                rows.push(
                    widgets::setting_row(
                        skip_lbl,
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let al_lbl = t(lang, "settings.auto_launch_game");
            if matches_setting_query(
                &query,
                &sec_title,
                &al_lbl,
                None,
                "auto launch game after login 自動啟動 自动启动",
            ) {
                rows.push(
                    widgets::setting_row(
                        al_lbl,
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let patcher_lbl = t(lang, "settings.auto_kill_patcher");
            let patcher_desc = t(lang, "settings.auto_kill_patcher_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &patcher_lbl,
                Some(&patcher_desc),
                "auto kill patcher exe block update 阻止 自動更新",
            ) {
                rows.push(
                    widgets::setting_row(
                        patcher_lbl,
                        Some(patcher_desc),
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let trad_lbl = t(lang, "settings.traditional_login");
            let trad_desc = t(lang, "settings.traditional_login_desc");
            if matches_setting_query(
                &query,
                &sec_title,
                &trad_lbl,
                Some(&trad_desc),
                "traditional login args otp 傳統模式 传统模式 連線參數",
            ) {
                rows.push(
                    widgets::setting_row(
                        trad_lbl,
                        Some(trad_desc),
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
                        !rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            if !rows.is_empty() {
                sections.push(widgets::section_card(sec_title, p, rows).into_any_element());
            }

            // Section 4: Login (TW only)
            if cfg.region == Region::TW {
                let login_sec = t(lang, "settings.section.login");
                let dlv_lbl = t(lang, "settings.default_login_view");
                if matches_setting_query(
                    &query,
                    &login_sec,
                    &dlv_lbl,
                    None,
                    "default login view normal qr code tw 預設登入 一般登入 台灣",
                ) {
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
                    sections.push(
                        widgets::section_card(
                            login_sec,
                            p,
                            vec![widgets::setting_row(
                                dlv_lbl,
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
                        )
                        .into_any_element(),
                    );
                }
            }
        }

        // -------------------------------------------------------------------
        // Section 5 & 6: Updates + Network (auto_update, update_channel, github_hosts, webview_via_proxy)
        // -------------------------------------------------------------------
        if show_cat(SettingsCategory::Network) {
            let upd_sec = t(lang, "settings.section.updates");
            let mut upd_rows: Vec<gpui::AnyElement> = Vec::new();

            let au_lbl = t(lang, "settings.auto_update");
            if matches_setting_query(
                &query,
                &upd_sec,
                &au_lbl,
                None,
                "auto update version 自動更新 自动更新",
            ) {
                upd_rows.push(
                    widgets::setting_row(
                        au_lbl,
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
                        !upd_rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let ch_lbl = t(lang, "settings.update_channel");
            if matches_setting_query(
                &query,
                &upd_sec,
                &ch_lbl,
                None,
                "update channel release pre-release beta 更新頻道 正式版 測試版 频道 测试版",
            ) {
                let chan_opts = [
                    (
                        UpdateChannel::Release,
                        "release",
                        t(lang, "settings.update_channel.release"),
                    ),
                    (
                        UpdateChannel::PreRelease,
                        "pre-release",
                        t(lang, "settings.update_channel.pre_release"),
                    ),
                ];
                upd_rows.push(
                    widgets::setting_row(
                        ch_lbl,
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
                        !upd_rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let gh_lbl = t(lang, "settings.github_hosts");
            let gh_desc = t(lang, "settings.github_hosts_desc");
            if matches_setting_query(
                &query,
                &upd_sec,
                &gh_lbl,
                Some(&gh_desc),
                "github hosts direct mirror ghproxy 直連 加速 直连",
            ) {
                upd_rows.push(
                    widgets::setting_row(
                        gh_lbl,
                        Some(gh_desc),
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
                        !upd_rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            if !upd_rows.is_empty() {
                sections.push(widgets::section_card(upd_sec, p, upd_rows).into_any_element());
            }

            let net_sec = t(lang, "settings.section.network");
            let wv_lbl = t(lang, "settings.webview_via_proxy");
            let wv_desc = t(lang, "settings.webview_via_proxy_desc");
            if matches_setting_query(
                &query,
                &net_sec,
                &wv_lbl,
                Some(&wv_desc),
                "vpn proxy webview accelerator uu 加速器 連線修復 连接修复 代理",
            ) {
                sections.push(
                    widgets::section_card(
                        net_sec,
                        p,
                        vec![widgets::setting_row_with_badge(
                            wv_lbl,
                            Some((
                                t(lang, "settings.badge_synced_client"),
                                p.accent_soft,
                                p.accent,
                            )),
                            Some(wv_desc),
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
                    )
                    .into_any_element(),
                );
            }
        }

        // -------------------------------------------------------------------
        // Section 7, 8, 9: Window, Privacy, Debug
        // (close_behavior, hide_account_names, gamepass_incognito, debug_logging)
        // -------------------------------------------------------------------
        if show_cat(SettingsCategory::Privacy) {
            let win_sec = t(lang, "settings.section.window");
            let cb_lbl = t(lang, "settings.close_behavior");
            let cb_desc = t(lang, "settings.close_behavior_desc");
            if matches_setting_query(
                &query,
                &win_sec,
                &cb_lbl,
                Some(&cb_desc),
                "close behavior ask quit tray 關閉視窗 系統匣 托盤 托盘 最小化",
            ) {
                let close_opts = [
                    (CloseBehavior::Ask, "ask", t(lang, "settings.close_ask")),
                    (CloseBehavior::Quit, "quit", t(lang, "settings.close_quit")),
                    (CloseBehavior::Tray, "tray", t(lang, "settings.close_tray")),
                ];
                sections.push(
                    widgets::section_card(
                        win_sec,
                        p,
                        vec![widgets::setting_row(
                            cb_lbl,
                            Some(cb_desc),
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
                    )
                    .into_any_element(),
                );
            }

            let priv_sec = t(lang, "settings.section.privacy");
            let mut priv_rows: Vec<gpui::AnyElement> = Vec::new();

            let hide_lbl = t(lang, "settings.hide_account_names");
            let hide_desc = t(lang, "settings.hide_account_names_desc");
            if matches_setting_query(
                &query,
                &priv_sec,
                &hide_lbl,
                Some(&hide_desc),
                "hide account names blur privacy screenshot 隱藏 帳號 模糊 截圖 隐私",
            ) {
                priv_rows.push(
                    widgets::setting_row(
                        hide_lbl,
                        Some(hide_desc),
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
                        !priv_rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            let incog_lbl = t(lang, "settings.gamepass_incognito");
            if matches_setting_query(
                &query,
                &priv_sec,
                &incog_lbl,
                None,
                "gamapass gamepass incognito private 無痕 无痕",
            ) {
                priv_rows.push(
                    widgets::setting_row(
                        incog_lbl,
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
                        !priv_rows.is_empty(),
                    )
                    .into_any_element(),
                );
            }

            if !priv_rows.is_empty() {
                sections.push(widgets::section_card(priv_sec, p, priv_rows).into_any_element());
            }

            let dbg_sec = t(lang, "settings.section.debug");
            let dbg_lbl = t(lang, "settings.debug_console");
            if matches_setting_query(
                &query,
                &dbg_sec,
                &dbg_lbl,
                None,
                "debug console logging logs 除錯 主控台 调试 控制台 日誌",
            ) {
                sections.push(
                    widgets::section_card(
                        dbg_sec,
                        p,
                        vec![widgets::setting_row(
                            dbg_lbl,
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
                    )
                    .into_any_element(),
                );
            }
        }

        if sections.is_empty() {
            let raw_q = self.toolbox.settings_search_query.trim().to_string();
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .py(px(40.0))
                .px(px(16.0))
                .rounded(px(10.0))
                .bg(p.tb_card)
                .border_1()
                .border_color(p.tb_border)
                .child(icons::icon("search", 20.0).text_color(p.text_faint))
                .child(
                    div()
                        .text_size(px(p.fs(12.5)))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(tf(lang, "settings.search_empty", &[("query", &raw_q)])),
                )
                .child(
                    div()
                        .text_size(px(p.fs(11.0)))
                        .text_color(p.text_faint)
                        .child(t(lang, "settings.search_empty_hint")),
                )
                .child(
                    div().pt(px(4.0)).child(
                        widgets::accent_row_button(
                            "set-search-clear-empty",
                            None,
                            t(lang, "settings.search_clear"),
                            false,
                            p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_settings_search(cx);
                        })),
                    ),
                );
        }

        div().flex().flex_col().gap(px(14.0)).children(sections)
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
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_onboarding(window, cx);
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
                                let res =
                                    rt.spawn(async move {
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
                                            let msg =
                                                t(&app.config.language, "toolbox.about.no_update");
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
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            QQ_CONTACT.to_string(),
                                        ));
                                        let msg = t(&this.config.language, "common.copied");
                                        this.push_toast(msg, ToastKind::Success, cx);
                                    },
                                )),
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
    pub fn render_web_launch_page(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let st = self.toolbox.web_launch_status.clone();
        let registered = st.as_ref().is_some_and(|s| s.registered);
        let all_ready = st
            .as_ref()
            .is_some_and(|s| s.exe_name_ok && s.game_path_ok && s.lr_ready && s.gamania_installed);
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
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.refresh_web_launch_status(cx);
                                        },
                                    )),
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
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.toolbox.web_launch_testing = true;
                                            let rt = this.rt.clone();
                                            cx.spawn(async move |this, cx| {
                                                let state = rt.state.clone();
                                                let (g, gm) = rt
                                                    .spawn(async move {
                                                        let a =
                                                            sys_cmd::web_launch_test_game(&state)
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
                                        },
                                    )),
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

fn matches_setting_query(
    query: &str,
    section: &str,
    title: &str,
    desc: Option<&str>,
    extra_keywords: &str,
) -> bool {
    if query.is_empty() {
        return true;
    }
    section.to_lowercase().contains(query)
        || title.to_lowercase().contains(query)
        || desc.is_some_and(|d| d.to_lowercase().contains(query))
        || extra_keywords.to_lowercase().contains(query)
}
