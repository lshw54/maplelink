//! Main MapleLink GPUI window root entity (`MapleLinkApp`).
//!
//! Owns the reactive application state, event-bus listener, heartbeat probe,
//! custom draggable borderless titlebar, banners, page routing, and modal stack.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, rgb, size, Context, Entity, MouseButton, Window, WindowControlArea,
};

use crate::commands::{
    auth as auth_cmd, config as cfg_cmd, launcher as launch_cmd, system as sys_cmd,
    update as upd_cmd,
};
use crate::i18n::{t, tf};
use crate::models::config::AppConfig;
use crate::models::session::Region;
use crate::runtime::{AppEvent, AppRuntime};
use crate::ui::icons;
use crate::ui::state::*;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::theme::Palette;

pub struct MapleLinkApp {
    pub rt: Arc<AppRuntime>,
    pub config: AppConfig,
    pub app_version: String,

    // Navigation & layout
    pub page: Page,
    pub previous_page: Page,
    pub toolbox_tab: ToolboxTab,
    pub adding_session: bool,
    pub classic_mode: bool,
    pub classic_game_tab: bool,
    pub classic_status: ClassicStatus,
    pub classic_accounts: ClassicAccountsOpt,
    pub classic_check: ClassicCheckOpt,
    pub show_classic_check_modal: bool,

    // Login state & inputs
    pub login_view: LoginView,
    pub account_input: Entity<TextInput>,
    pub password_input: Entity<TextInput>,
    pub totp_digits: [String; 6],
    pub totp_active_idx: usize,
    pub totp_focus: gpui::FocusHandle,
    pub totp_needs_focus: bool,
    pub verify_auth_input: Entity<TextInput>,
    pub verify_captcha_input: Entity<TextInput>,
    pub remember_password: bool,
    pub show_password: bool,
    pub saved_accounts: Vec<auth_cmd::SavedAccountDto>,
    pub show_saved_dropdown: bool,
    pub login_busy: bool,
    pub login_error: Option<String>,
    pub pending_creds: Option<PendingCredentials>,
    pub qr: QrUiState,
    pub verify: VerifyUiState,
    pub totp_auto_submit: bool,

    // Multi-session & launcher state
    pub sessions: Vec<SessionTabData>,
    pub active_session_id: Option<String>,
    pub selected_account_id: Option<String>,
    pub otp_by_account: CredMap,
    pub otp_busy: bool,
    pub otp_copied: bool,
    pub accounts_loading: bool,
    pub launching: bool,
    pub game_running: bool,
    pub game_pid: Option<u32>,
    pub beans_menu_open: bool,
    pub more_menu_open: bool,
    pub otp_menu_open: bool,
    pub context_menu: Option<AccountContextMenuState>,
    pub session_tabs_scroll: gpui::ScrollHandle,
    pub dragging_tab_idx: Option<usize>,
    pub drag_over_tab_idx: Option<usize>,
    pub editing_tab_id: Option<String>,
    pub tab_rename_input: Entity<TextInput>,
    pub dragging_acct_idx: Option<usize>,
    pub acct_drag_moved: bool,
    pub revealed_mask_id: Option<String>,

    // GPU animation generation counters (bump only on real transitions)
    pub page_anim_gen: u64,
    pub tab_anim_gen: u64,
    pub login_anim_gen: u64,
    pub popup_anim_gen: u64,

    // Launcher modals & inputs
    pub show_relaunch_confirm: bool,
    pub pending_launch_id: Option<String>,
    pub show_logout_confirm: bool,
    pub show_cafe_confirm: bool,
    pub show_add_account_dialog: bool,
    pub add_account_input: Entity<TextInput>,
    pub add_account_agreed: bool,
    pub add_account_contract: Option<String>,
    pub add_account_error: Option<String>,
    pub add_account_busy: bool,
    pub account_rename_modal: Option<AccountRenameModal>,
    pub rename_input: Entity<TextInput>,
    pub account_detail_modal: Option<AccountDetailModal>,
    pub auth_email_modal: Option<String>,
    pub show_enter_prompt: bool,

    // Toolbox & data transfer state
    pub toolbox: ToolboxUiData,
    pub transfer: DataTransferUiState,
    pub export_pass_input: Entity<TextInput>,
    pub import_pass_input: Entity<TextInput>,
    pub accent_hex_input: Entity<TextInput>,
    pub settings_search_input: Entity<TextInput>,

    // App-level overlays & modals
    pub announcement_open: bool,
    pub announcement_forced: bool,
    pub announcement_countdown: u32,
    pub onboarding_open: bool,
    pub onboarding_pending: bool,
    pub onboarding_step: usize,
    pub onboarding_return: Option<OnboardingReturnState>,
    pub close_prompt: bool,
    pub close_remember: bool,
    pub rename_check: RenameCheckOpt,
    pub rename_dont_ask: bool,
    pub patcher_info: Option<PatcherKilledInfo>,
    pub update: UpdateUiState,

    // Heartbeat & toasts
    pub heartbeat_online: bool,
    pub heartbeat_ms: Option<u64>,
    pub toasts: Vec<ToastItem>,
    pub next_toast_id: u64,
    pub auto_login_attempted: bool,
    pub last_window_size: (f32, f32),
    pub window_resize_gen: Arc<AtomicU64>,
    pub window_resize_in_flight: Arc<AtomicBool>,
    pub window_drift_attempts: u8,
    pub fg: gpui::ForegroundExecutor,
    pub position_restored: bool,
}

impl MapleLinkApp {
    pub fn new(rt: Arc<AppRuntime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = rt
            .state
            .config
            .try_read()
            .map(|c| c.clone())
            .unwrap_or_default();
        let palette = Palette::resolve(&config.theme, &config.accent_color, &config.font_size);
        let lang = &config.language;

        let make_input = |placeholder: String, masked: bool, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut inp = TextInput::new(placeholder, masked, cx);
                inp.apply_palette(&palette);
                inp
            })
        };

        let account_input = make_input(t(lang, "login.username_placeholder"), false, cx);
        let password_input = make_input(t(lang, "login.password_placeholder"), true, cx);
        account_input.update(cx, |i, _| i.set_right_padding(32.0));
        password_input.update(cx, |i, _| i.set_right_padding(34.0));
        let totp_focus = cx.focus_handle();
        let verify_auth_input =
            make_input(t(lang, "login.verify.auth_info_placeholder"), false, cx);
        let verify_captcha_input =
            make_input(t(lang, "login.verify.captcha_placeholder"), false, cx);
        let add_account_input = make_input(t(lang, "launcher.add_account.prompt"), false, cx);
        let rename_input = make_input(t(lang, "launcher.context.edit_prompt"), false, cx);
        let tab_rename_input = cx.new(|cx| {
            let mut inp = TextInput::new("", false, cx);
            inp.apply_palette(&palette);
            inp.bg_color = palette.surface_hover;
            inp.focus_bg_color = palette.surface_hover;
            inp.font_size = 11.0;
            inp.height = 18.0;
            inp.left_padding = 4.0;
            inp.right_padding = 4.0;
            inp.radius = 4.0;
            inp.borderless = true;
            inp
        });
        cx.subscribe(
            &tab_rename_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Submit(_) => this.commit_tab_rename(cx),
                TextInputEvent::Cancel => {
                    this.editing_tab_id = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        let export_pass_input = make_input(t(lang, "data.pass_placeholder"), true, cx);
        let import_pass_input = make_input(t(lang, "data.pass_placeholder"), true, cx);
        let accent_hex_input = make_input("#e8a23a".to_string(), false, cx);
        if !config.accent_color.is_empty() {
            let hex = config.accent_color.clone();
            accent_hex_input.update(cx, |i, cx| i.set_text(hex, cx));
        }
        let settings_search_input = cx.new(|cx| {
            let mut inp = TextInput::new(t(lang, "settings.search_placeholder"), false, cx);
            inp.apply_palette(&palette);
            inp.bg_color = palette.tb_input_bg;
            inp.focus_bg_color = palette.tb_input_bg;
            inp.font_size = 11.5;
            inp.height = 30.0;
            inp.left_padding = 28.0;
            inp.right_padding = 24.0;
            inp.radius = 8.0;
            inp
        });
        cx.subscribe(
            &settings_search_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(q) => {
                    this.toolbox.settings_search_query = q.clone();
                    cx.notify();
                }
                TextInputEvent::Cancel => {
                    this.toolbox.settings_search_query.clear();
                    cx.spawn(async move |this, cx| {
                        let _ = this.update(cx, |app, cx| {
                            app.settings_search_input
                                .update(cx, |i, cx| i.set_text("", cx));
                            cx.notify();
                        });
                    })
                    .detach();
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();

        // Keyboard navigation (Tab / Enter / Up-Down saved account cycle / Escape)
        cx.subscribe_in(
            &account_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::FocusNext | TextInputEvent::Submit(_) => {
                    this.show_saved_dropdown = false;
                    this.password_input.update(cx, |i, cx| i.focus(window, cx));
                }
                TextInputEvent::PrevItem => {
                    this.cycle_saved_account(-1, cx);
                }
                TextInputEvent::NextItem => {
                    this.cycle_saved_account(1, cx);
                }
                TextInputEvent::Cancel => {
                    this.show_saved_dropdown = false;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe_in(
            &password_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Submit(_) => this.submit_normal_login(cx),
                TextInputEvent::FocusPrev => {
                    this.account_input.update(cx, |i, cx| i.focus(window, cx));
                }
                TextInputEvent::Cancel => {
                    this.show_saved_dropdown = false;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe_in(
            &verify_auth_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| {
                if matches!(ev, TextInputEvent::FocusNext | TextInputEvent::Submit(_)) {
                    this.verify_captcha_input
                        .update(cx, |i, cx| i.focus(window, cx));
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &verify_captcha_input,
            window,
            |this, _, ev: &TextInputEvent, window, cx| match ev {
                TextInputEvent::Submit(_) => this.submit_verify(cx),
                TextInputEvent::FocusPrev => {
                    this.verify_auth_input
                        .update(cx, |i, cx| i.focus(window, cx));
                }
                _ => {}
            },
        )
        .detach();

        let initial_login_view = if config.region == Region::TW
            && config.default_login_view == crate::models::config::DefaultLoginView::Qr
        {
            LoginView::Qr
        } else {
            LoginView::Normal
        };

        let ann_seen = sys_cmd::announcement_is_seen(ANNOUNCEMENT_ID, &rt);
        let guide_seen = sys_cmd::onboarding_is_seen(ONBOARDING_ID, &rt);
        let (
            announcement_open,
            announcement_forced,
            announcement_countdown,
            onboarding_open,
            onboarding_pending,
        ) = if !ann_seen {
            (true, true, ANNOUNCEMENT_FORCED_SECONDS, false, !guide_seen)
        } else {
            (false, false, 0, !guide_seen, false)
        };

        let position_restored = config.window_x.is_none() || config.window_y.is_none();
        let initial_remember_password = !config.cafe_mode;

        let mut app = Self {
            rt: rt.clone(),
            config,
            app_version: sys_cmd::get_app_version(),
            page: Page::Login,
            previous_page: Page::Login,
            toolbox_tab: ToolboxTab::Tools,
            adding_session: false,
            classic_mode: false,
            classic_game_tab: false,
            classic_status: ClassicStatus::Idle,
            classic_accounts: None,
            classic_check: None,
            show_classic_check_modal: false,
            login_view: if onboarding_open {
                LoginView::Normal
            } else {
                initial_login_view
            },
            account_input,
            password_input,
            totp_digits: std::array::from_fn(|_| String::new()),
            totp_active_idx: 0,
            totp_focus,
            totp_needs_focus: false,
            verify_auth_input,
            verify_captcha_input,
            remember_password: initial_remember_password,
            show_password: false,
            saved_accounts: Vec::new(),
            show_saved_dropdown: false,
            login_busy: false,
            login_error: None,
            pending_creds: None,
            qr: QrUiState::default(),
            verify: VerifyUiState::default(),
            totp_auto_submit: true,
            sessions: Vec::new(),
            active_session_id: None,
            selected_account_id: None,
            otp_by_account: HashMap::new(),
            otp_busy: false,
            otp_copied: false,
            accounts_loading: false,
            launching: false,
            game_running: false,
            game_pid: None,
            beans_menu_open: false,
            more_menu_open: false,
            otp_menu_open: false,
            context_menu: None,
            session_tabs_scroll: gpui::ScrollHandle::new(),
            dragging_tab_idx: None,
            drag_over_tab_idx: None,
            editing_tab_id: None,
            tab_rename_input,
            dragging_acct_idx: None,
            acct_drag_moved: false,
            revealed_mask_id: None,
            page_anim_gen: 0,
            tab_anim_gen: 0,
            login_anim_gen: 0,
            popup_anim_gen: 0,
            show_relaunch_confirm: false,
            pending_launch_id: None,
            show_logout_confirm: false,
            show_cafe_confirm: false,
            show_add_account_dialog: false,
            add_account_input,
            add_account_agreed: false,
            add_account_contract: None,
            add_account_error: None,
            add_account_busy: false,
            account_rename_modal: None,
            rename_input,
            account_detail_modal: None,
            auth_email_modal: None,
            show_enter_prompt: false,
            toolbox: ToolboxUiData {
                account_filter_region: "ALL".to_string(),
                announcement_kind: "notice".to_string(),
                platform_info: sys_cmd::get_platform_info(),
                ..Default::default()
            },
            transfer: DataTransferUiState::default(),
            export_pass_input,
            import_pass_input,
            accent_hex_input,
            settings_search_input,
            announcement_open,
            announcement_forced,
            announcement_countdown,
            onboarding_open,
            onboarding_pending,
            onboarding_step: 0,
            onboarding_return: onboarding_open.then_some(OnboardingReturnState {
                page: Page::Login,
                classic_mode: false,
                login_view: initial_login_view,
                toolbox_tab: ToolboxTab::Tools,
            }),
            close_prompt: false,
            close_remember: false,
            rename_check: None,
            rename_dont_ask: false,
            patcher_info: None,
            update: UpdateUiState::default(),
            heartbeat_online: false,
            heartbeat_ms: None,
            toasts: Vec::new(),
            next_toast_id: 1,
            auto_login_attempted: false,
            last_window_size: (0.0, 0.0),
            window_resize_gen: Arc::new(AtomicU64::new(0)),
            window_resize_in_flight: Arc::new(AtomicBool::new(false)),
            window_drift_attempts: 0,
            fg: cx.foreground_executor().clone(),
            position_restored,
        };

        // Intercept OS close button (Alt+F4 / taskbar close) to honour close_behavior & cafe_mode
        let rt_close = rt.clone();
        let entity_weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            if let Some((x, y)) = crate::ui::win32_window::get_window_position(window) {
                if let Ok(mut cfg_w) = rt_close.state.config.try_write() {
                    cfg_w.window_x = Some(x);
                    cfg_w.window_y = Some(y);
                }
            }
            let cfg = rt_close
                .state
                .config
                .try_read()
                .map(|c| c.clone())
                .unwrap_or_default();
            if cfg.cafe_mode || cfg.close_behavior == crate::models::config::CloseBehavior::Quit {
                rt_close.prepare_quit();
                cx.quit();
                return true;
            }
            if cfg.close_behavior == crate::models::config::CloseBehavior::Tray {
                if let Some(ent) = entity_weak.upgrade() {
                    ent.update(cx, |this, _| {
                        this.hide_main_to_tray(window);
                    });
                } else if let Some(raw_hwnd) = crate::ui::win32_window::raw_hwnd_from_window(window)
                {
                    cx.foreground_executor()
                        .spawn(async move {
                            crate::ui::win32_window::hide_to_tray_hwnd(raw_hwnd);
                        })
                        .detach();
                }
                return false;
            }
            if let Some(ent) = entity_weak.upgrade() {
                ent.update(cx, |this, cx| {
                    this.close_prompt = true;
                    cx.notify();
                });
            }
            false
        });

        crate::ui::win32_window::apply_borderless_dwm(window);
        app.sync_window_size(window);
        if let (Some(x), Some(y), Some(raw_hwnd)) = (
            app.config.window_x,
            app.config.window_y,
            crate::ui::win32_window::raw_hwnd_from_window(window),
        ) {
            // Defer SetWindowPos onto GPUI's foreground executor so WM_MOVE
            // fires cleanly outside the active `App` RefCell borrow of `new()`.
            cx.spawn(async move |this, cx| {
                crate::ui::win32_window::restore_window_position_hwnd(raw_hwnd, x, y);
                let _ = this.update(cx, |app, _| {
                    app.position_restored = true;
                });
            })
            .detach();
        }

        // Re-apply DWM borderless attributes, track live physical position, and
        // immediately correct any external OS/DPI/restore size drift across drags,
        // resizes, display changes, restores, and focus changes.
        cx.observe_window_bounds(window, |this, window, _| {
            crate::ui::win32_window::apply_borderless_dwm(window);
            this.capture_window_position(window);
            this.sync_window_size(window);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, _| {
            crate::ui::win32_window::apply_borderless_dwm(window);
            this.sync_window_size(window);
        })
        .detach();
        cx.observe_window_display(window, |this, window, _| {
            this.sync_window_size(window);
        })
        .detach();
        cx.observe_window_visibility(window, |this, visibility, window, _| {
            if visibility == gpui::WindowVisibility::Visible {
                crate::ui::win32_window::apply_borderless_dwm(window);
                this.sync_window_size(window);
            }
        })
        .detach();

        app.start_background_loops(window, cx);
        app.load_saved_accounts_for_region(cx);
        if app.login_view == LoginView::Qr && !app.onboarding_open {
            app.start_qr_login(cx);
        }

        // Debug-only preview hook so automated screenshot verification can inspect
        // MainPage, CompactMain, and right-click context menu without real credentials.
        #[cfg(debug_assertions)]
        if let Ok(mode) = std::env::var("MAPLELINK_DEV_PREVIEW") {
            app.apply_dev_preview(&mode, window);
        }
        app
    }

    pub fn palette(&self) -> Palette {
        Palette::resolve(
            &self.config.theme,
            &self.config.accent_color,
            &self.config.font_size,
        )
    }

    pub fn sync_input_palettes(&self, cx: &mut Context<Self>) {
        let p = self.palette();
        for inp in [
            &self.account_input,
            &self.password_input,
            &self.verify_auth_input,
            &self.verify_captcha_input,
            &self.add_account_input,
            &self.rename_input,
            &self.tab_rename_input,
            &self.export_pass_input,
            &self.import_pass_input,
            &self.accent_hex_input,
            &self.settings_search_input,
        ] {
            inp.update(cx, |i, cx| {
                i.apply_palette(&p);
                cx.notify();
            });
        }
        let search_ph = t(&self.config.language, "settings.search_placeholder");
        self.settings_search_input.update(cx, |i, cx| {
            i.bg_color = p.tb_input_bg;
            i.focus_bg_color = p.tb_input_bg;
            i.set_placeholder(search_ph, cx);
        });
        self.tab_rename_input.update(cx, |i, cx| {
            i.bg_color = p.surface_hover;
            i.focus_bg_color = p.surface_hover;
            cx.notify();
        });
    }

    pub fn onboarding_spotlight(&self) -> Option<&'static str> {
        if self.onboarding_open && !self.announcement_open {
            ONBOARDING_PAGES
                .get(self.onboarding_step.min(ONBOARDING_PAGES.len() - 1))
                .map(|(k, _)| *k)
        } else {
            None
        }
    }

    /// Returns `(right_dock_w, bottom_dock_h, top_ribbon_h)` for the non-overlapping
    /// interactive onboarding tour panel so it NEVER covers the live page on any mode.
    pub fn onboarding_dock_layout(&self) -> (f32, f32, f32) {
        if !self.onboarding_open || self.announcement_open {
            return (0.0, 0.0, 0.0);
        }
        let (base_w, _) =
            sys_cmd::page_logical_size(self.page_size_key(), self.config.compact_ui, false, false);
        if base_w < 500.0 {
            // Narrow pages (Login, Classic Login, Compact Main): dock cleanly on the right
            (308.0, 0.0, 0.0)
        } else {
            // Wide pages (Full Main, Toolbox): dock cleanly along the bottom + slim titlebar pointer ribbon for Toolbox
            let ribbon_h = if self.onboarding_spotlight() == Some("toolbox") {
                26.0
            } else {
                0.0
            };
            (0.0, 160.0, ribbon_h)
        }
    }

    pub fn start_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding_return.is_none() {
            self.onboarding_return = Some(OnboardingReturnState {
                page: self.page,
                classic_mode: self.classic_mode,
                login_view: self.login_view,
                toolbox_tab: self.toolbox_tab,
            });
        }
        self.onboarding_open = true;
        self.go_onboarding_step(0, window, cx);
    }

    pub fn go_onboarding_step(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = step.min(ONBOARDING_PAGES.len().saturating_sub(1));
        self.onboarding_step = clamped;
        let prev_page = self.page;
        let key = ONBOARDING_PAGES[clamped].0;
        match key {
            "login" | "cafe" | "captcha" => {
                self.page = Page::Login;
                self.classic_mode = false;
                self.login_view = LoginView::Normal;
            }
            "play" => {
                self.page = Page::Main;
                self.classic_game_tab = false;
            }
            "toolbox" => {
                self.page = Page::Toolbox;
                self.toolbox_tab = ToolboxTab::Settings;
            }
            "classic" => {
                self.page = Page::Login;
                self.classic_mode = true;
                self.login_view = LoginView::Normal;
            }
            _ => {}
        }
        if self.page != prev_page {
            self.page_anim_gen = self.page_anim_gen.wrapping_add(1);
        }
        self.sync_window_size(window);
        cx.notify();
    }

    pub fn finish_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.onboarding_open = false;
        let prev_page = self.page;
        if let Some(ret) = self.onboarding_return.take() {
            self.page = ret.page;
            self.classic_mode = ret.classic_mode;
            self.login_view = ret.login_view;
            self.toolbox_tab = ret.toolbox_tab;
        } else {
            self.page = if self.sessions.is_empty() {
                Page::Login
            } else {
                Page::Main
            };
            self.classic_mode = false;
            self.login_view = LoginView::Normal;
        }
        if self.page != prev_page {
            self.page_anim_gen = self.page_anim_gen.wrapping_add(1);
        }
        let _ = sys_cmd::onboarding_mark_seen(ONBOARDING_ID, &self.rt);
        if self.page == Page::Login && self.login_view == LoginView::Qr && self.qr.data.is_none() {
            self.start_qr_login(cx);
        } else if self.page == Page::Login
            && self.sessions.is_empty()
            && !self.auto_login_attempted
            && self.config.auto_login
            && !self.config.cafe_mode
        {
            let acct = self.account_input.read(cx).text().trim().to_string();
            let pwd = self.password_input.read(cx).text().to_string();
            if !acct.is_empty() && !pwd.is_empty() {
                self.auto_login_attempted = true;
                self.submit_normal_login(cx);
            }
        }
        self.sync_window_size(window);
        cx.notify();
    }

    pub fn overlay_open(&self) -> bool {
        self.announcement_open
            || self.onboarding_open
            || self.close_prompt
            || self.rename_check.is_some()
            || self.update.dialog_open
            || self.patcher_info.is_some()
            || self.show_relaunch_confirm
            || self.show_logout_confirm
            || self.show_cafe_confirm
            || self.show_classic_check_modal
            || self.show_add_account_dialog
            || self.account_rename_modal.is_some()
            || self.account_detail_modal.is_some()
            || self.auth_email_modal.is_some()
            || self.show_enter_prompt
            || self.transfer.export_open
            || self.transfer.import_path.is_some()
            || self.toolbox.confirm_cache_cleanup
            || self.toolbox.confirm_reset_webview
            || self.classic_status != ClassicStatus::Idle
            || self.classic_accounts.is_some()
    }

    pub fn announcement_bar_shown(&self) -> bool {
        self.config.announcement_dismissed_id != ANNOUNCEMENT_ID
    }

    pub fn update_bar_shown(&self) -> bool {
        !self.update.dialog_open && self.update.available.is_some() && !self.update.banner_dismissed
    }

    pub fn active_session(&self) -> Option<&SessionTabData> {
        let sid = self.active_session_id.as_deref()?;
        self.sessions.iter().find(|s| s.session_id == sid)
    }

    pub fn active_session_mut(&mut self) -> Option<&mut SessionTabData> {
        let sid = self.active_session_id.clone()?;
        self.sessions.iter_mut().find(|s| s.session_id == sid)
    }

    pub fn page_size_key(&self) -> &'static str {
        if self.announcement_open {
            return "announcement";
        }
        match self.page {
            Page::Login => match self.login_view {
                LoginView::Qr if self.qr.enlarged => "login-enlarged",
                LoginView::Qr => "login-qr",
                _ if self.classic_mode && self.adding_session => "login-classic-add",
                _ if self.classic_mode => "login-classic",
                _ if self.adding_session => "login-add",
                _ => "login",
            },
            Page::Main => {
                let count = self
                    .active_session()
                    .map(|s| s.game_accounts.len())
                    .unwrap_or(0);
                if count >= 5 {
                    "main-tall"
                } else {
                    "main"
                }
            }
            Page::Toolbox => "toolbox",
            Page::WebLaunch => "web_launch",
        }
    }

    pub fn desired_window_size(&self) -> (f32, f32) {
        let onboarding_active = self.onboarding_open && !self.announcement_open;
        let (mut w, mut h) = sys_cmd::page_logical_size(
            self.page_size_key(),
            self.config.compact_ui,
            !onboarding_active && self.announcement_bar_shown(),
            !onboarding_active && self.update_bar_shown(),
        );
        if self.page == Page::Login
            && matches!(self.login_view, LoginView::Normal)
            && self.login_error.is_some()
        {
            h += 28.0;
        }
        let (dock_r, dock_b, ribbon_h) = self.onboarding_dock_layout();
        w += dock_r;
        h += dock_b + ribbon_h;
        (w, h)
    }

    pub fn sync_window_size(&mut self, window: &mut Window) {
        let (w, h) = self.desired_window_size();

        // Never resize (or mark a resize applied) while minimized/maximized:
        // Windows reports iconic sentinel rects (e.g. 237×39 outer, 0×0 client),
        // and the pending target size will be applied cleanly upon restore.
        if crate::ui::win32_window::is_window_minimized_or_maximized(window) {
            return;
        }

        let desired_changed =
            (w - self.last_window_size.0).abs() > 0.5 || (h - self.last_window_size.1).abs() > 0.5;

        if let Some(raw_hwnd) = crate::ui::win32_window::raw_hwnd_from_window(window) {
            let actual = crate::ui::win32_window::get_client_size_and_scale(window);
            let drifted = actual.map(|(client_px, scale)| {
                let target_px =
                    crate::ui::win32_window::logical_to_physical_client_size(w, h, scale);
                (
                    crate::ui::win32_window::client_size_drifted(client_px, target_px),
                    client_px,
                    target_px,
                    scale,
                )
            });

            if let Some((false, _, _, _)) = drifted {
                if desired_changed {
                    // Cancel any superseded in-flight resize targeting an old size.
                    self.window_resize_gen.fetch_add(1, Ordering::Relaxed);
                    self.window_resize_in_flight.store(false, Ordering::Relaxed);
                    self.last_window_size = (w, h);
                }
                if !self.window_resize_in_flight.load(Ordering::Relaxed) {
                    self.window_drift_attempts = 0;
                }
                return;
            }

            let keep_on_screen = if desired_changed {
                self.last_window_size = (w, h);
                self.window_drift_attempts = 0;
                self.position_restored
            } else {
                let Some((true, client_px, target_px, scale)) = drifted else {
                    return;
                };
                if self.window_resize_in_flight.load(Ordering::Relaxed)
                    || self.window_drift_attempts >= 2
                {
                    return;
                }
                self.window_drift_attempts += 1;
                tracing::info!(
                    "correcting window client size drift: actual={}x{}, expected={}x{} (logical {}x{} @ {:.2}x)",
                    client_px.0,
                    client_px.1,
                    target_px.0,
                    target_px.1,
                    w,
                    h,
                    scale
                );
                false
            };

            let gen = self.window_resize_gen.fetch_add(1, Ordering::Relaxed) + 1;
            self.window_resize_in_flight.store(true, Ordering::Relaxed);
            let gen_ref = self.window_resize_gen.clone();
            let in_flight_ref = self.window_resize_in_flight.clone();
            self.fg
                .spawn(async move {
                    if gen_ref.load(Ordering::Relaxed) == gen {
                        crate::ui::win32_window::resize_client_hwnd(raw_hwnd, w, h, keep_on_screen);
                        if gen_ref.load(Ordering::Relaxed) == gen {
                            in_flight_ref.store(false, Ordering::Relaxed);
                        }
                    }
                })
                .detach();
            return;
        }

        // Non-Windows fallback via GPUI's platform window resize.
        if desired_changed {
            self.last_window_size = (w, h);
            window.resize(size(px(w), px(h)));
            crate::ui::win32_window::apply_borderless_dwm(window);
        }
    }

    /// Snapshot the window's current visible physical position into in-memory
    /// config so it can be persisted cleanly on hide-to-tray or quit without
    /// hitting disk on every drag pixel.
    pub fn capture_window_position(&mut self, window: &Window) {
        if !self.position_restored {
            return;
        }
        if let Some((x, y)) = crate::ui::win32_window::get_window_position(window) {
            self.config.window_x = Some(x);
            self.config.window_y = Some(y);
            if let Ok(mut cfg) = self.rt.state.config.try_write() {
                cfg.window_x = Some(x);
                cfg.window_y = Some(y);
            }
        }
    }

    /// Persist the current position (when not in café mode) and hide the main
    /// window completely to the Windows system tray.
    pub fn hide_main_to_tray(&mut self, window: &Window) {
        self.capture_window_position(window);
        if !self.config.cafe_mode {
            let state = self.rt.state.clone();
            self.rt.spawn(async move {
                let snapshot = state.config.read().await.clone();
                let _ = crate::services::config_service::save_config(&state.config_path, &snapshot)
                    .await;
            });
        }
        if let Some(raw_hwnd) = crate::ui::win32_window::raw_hwnd_from_window(window) {
            self.fg
                .spawn(async move {
                    crate::ui::win32_window::hide_to_tray_hwnd(raw_hwnd);
                })
                .detach();
        }
    }

    /// Capture the final visible window position, persist config / wipe café
    /// data, stop background helpers, and exit GPUI cleanly.
    pub fn quit_app(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.capture_window_position(window);
        self.rt.prepare_quit();
        cx.quit();
    }

    pub fn dismiss_popups(&mut self, cx: &mut Context<Self>) {
        if self.editing_tab_id.is_some() {
            self.commit_tab_rename(cx);
        }
        let changed = self.show_saved_dropdown
            || self.beans_menu_open
            || self.more_menu_open
            || self.otp_menu_open
            || self.context_menu.is_some();
        if changed {
            self.show_saved_dropdown = false;
            self.beans_menu_open = false;
            self.more_menu_open = false;
            self.otp_menu_open = false;
            self.context_menu = None;
            cx.notify();
        }
    }

    pub fn start_tab_rename(
        &mut self,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current_name) = self
            .sessions
            .iter()
            .find(|s| s.session_id == session_id)
            .map(|s| s.session.account_name.clone())
        else {
            return;
        };
        self.editing_tab_id = Some(session_id.to_string());
        self.dragging_tab_idx = None;
        self.drag_over_tab_idx = None;
        self.tab_rename_input.update(cx, |inp, cx| {
            inp.set_text(current_name, cx);
            inp.select_all_text(cx);
            inp.focus(window, cx);
        });
        cx.notify();
    }

    pub fn commit_tab_rename(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.editing_tab_id.take() else {
            return;
        };
        let new_name = self.tab_rename_input.read(cx).text().trim().to_string();
        if !new_name.is_empty() {
            if let Some(entry) = self.sessions.iter_mut().find(|s| s.session_id == sid) {
                entry.session.account_name = new_name;
            }
        }
        cx.notify();
    }

    pub fn navigate(&mut self, next: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Toolbox && self.page != Page::WebLaunch {
            self.previous_page = self.page;
        }
        if self.page != next {
            self.page_anim_gen = self.page_anim_gen.wrapping_add(1);
        }
        self.page = next;
        self.beans_menu_open = false;
        self.more_menu_open = false;
        self.otp_menu_open = false;
        self.context_menu = None;
        if next == Page::Toolbox {
            self.load_toolbox_data(cx);
        } else if next == Page::WebLaunch {
            self.refresh_web_launch_status(cx);
        }
        self.sync_window_size(window);
        cx.notify();
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.previous_page;
        if self.page != target {
            self.page_anim_gen = self.page_anim_gen.wrapping_add(1);
        }
        self.page = target;
        self.sync_window_size(window);
        cx.notify();
    }

    #[cfg(debug_assertions)]
    fn apply_dev_preview(&mut self, mode: &str, window: &mut Window) {
        use crate::commands::account::GameAccountDto;
        use crate::models::session::SessionDto;

        self.announcement_open = false;
        self.onboarding_open = false;

        let mock_accounts = vec![
            GameAccountDto {
                id: "ms_acct_001".into(),
                sn: "1001".into(),
                display_name: "MapleHero".into(),
                status: "normal".into(),
                game_type: "610074_T9".into(),
                created_at: "2020-05-01".into(),
            },
            GameAccountDto {
                id: "ms_acct_002".into(),
                sn: "1002".into(),
                display_name: "NightLordTW".into(),
                status: "normal".into(),
                game_type: "610074_T9".into(),
                created_at: "2021-08-15".into(),
            },
            GameAccountDto {
                id: "ms_acct_003".into(),
                sn: "1003".into(),
                display_name: "BishopSupport".into(),
                status: "normal".into(),
                game_type: "610074_T9".into(),
                created_at: "2022-01-10".into(),
            },
            GameAccountDto {
                id: "ms_acct_004".into(),
                sn: "1004".into(),
                display_name: "AdeleMule".into(),
                status: "banned".into(),
                game_type: "610074_T9".into(),
                created_at: "2022-11-22".into(),
            },
        ];

        match mode {
            "main" | "main_ctx" | "main_compact" | "main_compact_ctx" => {
                self.config.compact_ui = mode.contains("compact");
                self.sessions = vec![
                    SessionTabData {
                        session_id: "dev-1".into(),
                        session: SessionDto {
                            session_id: "dev-1".into(),
                            token: String::new(),
                            account_name: "wl1999054@gmail.com".into(),
                            region: "HK".into(),
                            expires_at: String::new(),
                        },
                        game_accounts: mock_accounts.clone(),
                        remain_point: 2500,
                        account_limit_notice: String::new(),
                        account_limit_max: 10,
                    },
                    SessionTabData {
                        session_id: "dev-2".into(),
                        session: SessionDto {
                            session_id: "dev-2".into(),
                            token: String::new(),
                            account_name: "jade12341".into(),
                            region: "TW".into(),
                            expires_at: String::new(),
                        },
                        game_accounts: mock_accounts.clone(),
                        remain_point: 800,
                        account_limit_notice: String::new(),
                        account_limit_max: 10,
                    },
                ];
                self.active_session_id = Some("dev-1".into());
                self.selected_account_id = Some("ms_acct_001".into());
                self.page = Page::Main;
                if mode.ends_with("_ctx") {
                    self.context_menu = Some(AccountContextMenuState {
                        account: mock_accounts[0].clone(),
                        x: if self.config.compact_ui { 140.0 } else { 490.0 },
                        y: if self.config.compact_ui { 180.0 } else { 210.0 },
                    });
                }
                self.sync_window_size(window);
            }
            "login_dropdown" => {
                self.page = Page::Login;
                self.show_saved_dropdown = true;
                self.sync_window_size(window);
            }
            "login_add" | "login_add_compact" => {
                self.config.compact_ui = mode.ends_with("_compact");
                self.page = Page::Login;
                self.adding_session = true;
                self.login_view = LoginView::Normal;
                self.sync_window_size(window);
            }
            "main_compact_1" | "main_compact_2" | "main_compact_5" | "main_compact_6"
            | "main_5" => {
                let compact = mode.contains("compact");
                let count = if mode.ends_with("_1") {
                    1
                } else if mode.ends_with("_2") {
                    2
                } else if mode.ends_with("_6") {
                    6
                } else {
                    5
                };
                self.config.compact_ui = compact;
                let mut accts = mock_accounts.clone();
                accts.push(GameAccountDto {
                    id: "ms_acct_005".into(),
                    sn: "1005".into(),
                    display_name: "KannaMule".into(),
                    status: "normal".into(),
                    game_type: "610074_T9".into(),
                    created_at: "2023-03-14".into(),
                });
                accts.push(GameAccountDto {
                    id: "ms_acct_006".into(),
                    sn: "1006".into(),
                    display_name: "HeroBossing".into(),
                    status: "normal".into(),
                    game_type: "610074_T9".into(),
                    created_at: "2024-01-09".into(),
                });
                accts.truncate(count);
                self.sessions = vec![SessionTabData {
                    session_id: "dev-1".into(),
                    session: SessionDto {
                        session_id: "dev-1".into(),
                        token: String::new(),
                        account_name: "wl1999054@gmail.com".into(),
                        region: "HK".into(),
                        expires_at: String::new(),
                    },
                    game_accounts: accts,
                    remain_point: 2500,
                    account_limit_notice: String::new(),
                    account_limit_max: 10,
                }];
                self.active_session_id = Some("dev-1".into());
                self.selected_account_id = Some("ms_acct_001".into());
                self.page = Page::Main;
                self.sync_window_size(window);
            }
            "main_polish" | "main_compact_polish" => {
                let compact = mode.contains("compact");
                self.config.compact_ui = compact;
                let names = [
                    ("dev-1", "wl1999054@gmail.com", "HK", 2500),
                    ("dev-2", "jade12341", "TW", 800),
                    ("dev-3", "maple_boss_tw", "TW", 12000),
                    ("dev-4", "bishop_mule02", "HK", 0),
                    ("dev-5", "kanna_farm99", "TW", 320),
                ];
                self.sessions = names
                    .iter()
                    .map(|(sid, acct, reg, pts)| SessionTabData {
                        session_id: (*sid).into(),
                        session: SessionDto {
                            session_id: (*sid).into(),
                            token: String::new(),
                            account_name: (*acct).into(),
                            region: (*reg).into(),
                            expires_at: String::new(),
                        },
                        game_accounts: mock_accounts.clone(),
                        remain_point: *pts,
                        account_limit_notice: String::new(),
                        account_limit_max: 10,
                    })
                    .collect();
                self.active_session_id = Some("dev-1".into());
                self.selected_account_id = Some("ms_acct_001".into());
                self.otp_by_account.insert(
                    ("dev-1".into(), "ms_acct_001".into()),
                    crate::commands::account::GameCredentialsDto {
                        account_id: "ms_acct_001".into(),
                        otp: "1234567890".into(),
                        retrieved_at: String::new(),
                    },
                );
                self.toasts = vec![
                    ToastItem {
                        id: 1,
                        message: "已複製密碼到剪貼簿".into(),
                        kind: ToastKind::Success,
                    },
                    ToastItem {
                        id: 2,
                        message: "正在重新檢查點數餘額...".into(),
                        kind: ToastKind::Info,
                    },
                ];
                self.page = Page::Main;
                self.sync_window_size(window);
            }
            "loading_classic" => {
                self.page = Page::Login;
                self.classic_status = ClassicStatus::Launching;
                self.sync_window_size(window);
            }
            "loading_gamepass" => {
                self.page = Page::Login;
                self.login_view = LoginView::GamePass;
                self.sync_window_size(window);
            }
            "loading_qr" => {
                self.page = Page::Login;
                self.login_view = LoginView::Qr;
                self.qr.status = "loading".into();
                self.sync_window_size(window);
            }
            "modal_detail" => {
                self.sessions = vec![SessionTabData {
                    session_id: "dev-1".into(),
                    session: SessionDto {
                        session_id: "dev-1".into(),
                        token: String::new(),
                        account_name: "wl1999054@gmail.com".into(),
                        region: "HK".into(),
                        expires_at: String::new(),
                    },
                    game_accounts: mock_accounts.clone(),
                    remain_point: 2500,
                    account_limit_notice: String::new(),
                    account_limit_max: 10,
                }];
                self.active_session_id = Some("dev-1".into());
                self.selected_account_id = Some("ms_acct_001".into());
                self.page = Page::Main;
                self.account_detail_modal = Some(AccountDetailModal {
                    account: mock_accounts[0].clone(),
                    create_time: Some("2020-05-12 10:30:00".into()),
                });
                self.sync_window_size(window);
            }
            "modal_announcement" => {
                self.page = Page::Login;
                self.announcement_open = true;
                self.announcement_forced = false;
                self.announcement_countdown = 0;
                self.sync_window_size(window);
            }
            "login_totp" => {
                self.config.region = Region::HK;
                self.page = Page::Login;
                self.login_view = LoginView::Totp;
                self.totp_digits = [
                    "4".into(),
                    "8".into(),
                    "2".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                ];
                self.totp_active_idx = 3;
                self.totp_needs_focus = true;
                self.sync_window_size(window);
            }
            "loading_relogin" => {
                self.page = Page::Login;
                self.login_view = LoginView::Verify;
                self.verify.re_logging = true;
                self.sync_window_size(window);
            }
            "toolbox_settings" | "toolbox_settings_compact" => {
                self.config.compact_ui = mode.ends_with("_compact");
                self.config.region = Region::TW;
                self.page = Page::Toolbox;
                self.toolbox_tab = ToolboxTab::Settings;
                self.sync_window_size(window);
            }
            _ => {}
        }
    }

    pub fn err_msg(&self, err: &crate::models::error::ErrorDto) -> String {
        crate::i18n::localize_error(&self.config.language, err)
    }

    pub fn err_text(&self, raw: &str) -> String {
        crate::i18n::localize_error_text(&self.config.language, raw)
    }

    pub fn set_config_field(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        let k = key.to_string();
        let v = value.to_string();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let res = rt
                .spawn(async move { cfg_cmd::set_config(k, v, &rt2).await })
                .await;
            if let Ok(Err(e)) = res {
                let _ = this.update(cx, |app, cx| {
                    let msg = app.err_msg(&e);
                    app.push_toast(msg, ToastKind::Error, cx);
                });
            }
        })
        .detach();
    }

    pub fn push_toast(&mut self, message: String, kind: ToastKind, cx: &mut Context<Self>) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastItem { id, message, kind });
        cx.notify();

        let ttl = match kind {
            ToastKind::Success => Some(Duration::from_secs(2)),
            ToastKind::Info | ToastKind::Error => Some(Duration::from_secs(5)),
            ToastKind::Loading => None,
        };
        if let Some(dur) = ttl {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(dur).await;
                let _ = this.update(cx, |app, cx| {
                    app.toasts.retain(|t| t.id != id);
                    cx.notify();
                });
            })
            .detach();
        }
        id
    }

    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }

    fn start_background_loops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 1. Broadcast AppEvent subscription
        let mut rx = self.rt.subscribe();
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| loop {
            match rx.recv().await {
                Ok(ev) => {
                    let res = this.update(cx, |app, cx| {
                        app.handle_app_event(ev, win_handle, cx);
                    });
                    if res.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        })
        .detach();

        // 2. Announcement 10s countdown tick
        if self.announcement_open && self.announcement_forced && self.announcement_countdown > 0 {
            cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let done = this
                    .update(cx, |app, cx| {
                        if !app.announcement_open || app.announcement_countdown == 0 {
                            return true;
                        }
                        app.announcement_countdown = app.announcement_countdown.saturating_sub(1);
                        cx.notify();
                        app.announcement_countdown == 0
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            })
            .detach();
        }

        // 3. Beanfun reachability heartbeat (every 5s)
        let rt_hb = self.rt.clone();
        cx.spawn(async move |this, cx| loop {
            let client = rt_hb.state.http_client.clone();
            let res = rt_hb
                .spawn(async move {
                    let t0 = std::time::Instant::now();
                    let ok = client
                        .head("https://tw.beanfun.com/favicon.ico")
                        .timeout(Duration::from_secs(4))
                        .send()
                        .await
                        .is_ok();
                    (ok, t0.elapsed().as_millis() as u64)
                })
                .await
                .unwrap_or((false, 0));

            if this
                .update(cx, |app, cx| {
                    app.heartbeat_online = res.0;
                    app.heartbeat_ms = if res.0 { Some(res.1) } else { None };
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(5)).await;
        })
        .detach();

        // 4. Game running status poll (immediately on startup, then every 3s)
        let rt_game = self.rt.clone();
        cx.spawn(async move |this, cx| loop {
            let state = rt_game.state.clone();
            let (running, pid) = rt_game
                .spawn(async move {
                    let p = launch_cmd::get_game_pid(&state).await.unwrap_or(0);
                    (p > 0, (p > 0).then_some(p))
                })
                .await
                .unwrap_or((false, None));

            if this
                .update(cx, |app, cx| {
                    if app.game_running != running || app.game_pid != pid {
                        app.game_running = running;
                        app.game_pid = pid;
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(3)).await;
        })
        .detach();

        // 5. Startup China-IP Beanfun.exe rename check
        let rt_rn = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let state = rt_rn.state.clone();
            if let Ok(Ok(check)) = rt_rn
                .spawn(async move { sys_cmd::check_beanfun_rename(&state).await })
                .await
            {
                let _ = this.update(cx, |app, cx| {
                    if check.suggest {
                        app.rename_check = Some(check);
                        cx.notify();
                    } else if check.collision {
                        let msg = t(&app.config.language, "beanfun_rename.collision");
                        app.push_toast(msg, ToastKind::Error, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn handle_app_event(
        &mut self,
        ev: AppEvent,
        win_handle: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        match ev {
            AppEvent::ConfigChanged(key) => {
                let updated = self.rt.state.config.try_read().ok().map(|c| c.clone());
                if let Some(new_cfg) = updated {
                    let prev_region = self.config.region.clone();
                    let prev_compact = self.config.compact_ui;
                    self.config = new_cfg;
                    self.sync_input_palettes(cx);
                    if self.config.region != prev_region {
                        self.load_saved_accounts_for_region(cx);
                    }
                    if self.config.compact_ui != prev_compact
                        || key == "announcementDismissedId"
                        || key == "announcement_dismissed_id"
                    {
                        let _ = win_handle.update(cx, |_, window, _| {
                            self.sync_window_size(window);
                        });
                    }
                    cx.notify();
                }
            }
            AppEvent::UpdateAvailable(info) => {
                self.update.available = Some(info);
                self.update.dialog_open = true;
                self.probe_github_for_update(cx);
                cx.notify();
            }
            AppEvent::UpdateProbingMirrors => {
                self.update.status = UpdateStatus::Probing;
                cx.notify();
            }
            AppEvent::UpdateDownloadProgress {
                downloaded,
                total,
                speed,
            } => {
                self.update.status = UpdateStatus::Downloading;
                self.update.downloaded = downloaded;
                self.update.total = total;
                self.update.speed = speed;
                cx.notify();
            }
            AppEvent::PatcherKilled {
                client_version,
                server_version,
            } => {
                self.patcher_info = Some(PatcherKilledInfo {
                    client_version,
                    server_version,
                });
                cx.notify();
            }
            AppEvent::GamePassLoginComplete(session) => {
                self.finish_login(session, cx);
            }
            AppEvent::GamePassLoginError(msg) => {
                self.login_view = LoginView::Normal;
                let loc = self.err_text(&msg);
                self.push_toast(loc, ToastKind::Error, cx);
            }
            AppEvent::GamePassLoginCancelled => {
                if self.login_view == LoginView::GamePass {
                    self.login_view = LoginView::Normal;
                    cx.notify();
                }
            }
            AppEvent::ClassicLaunched => {
                self.classic_status = ClassicStatus::Launched;
                self.classic_accounts = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let _ = this.update(cx, |app, cx| {
                        if app.classic_status == ClassicStatus::Launched {
                            app.classic_status = ClassicStatus::Idle;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            AppEvent::ClassicLaunchFailed | AppEvent::ClassicLaunchTimeout => {
                self.classic_status = ClassicStatus::Failed;
                self.classic_accounts = None;
                cx.notify();
            }
            AppEvent::ClassicNeedsLogin => {
                self.classic_status = ClassicStatus::NeedsLogin;
                cx.notify();
            }
            AppEvent::ClassicSelectAccount(list) => {
                self.classic_accounts = Some(list);
                cx.notify();
            }
            AppEvent::OpenClientManager => {
                crate::ui::open_client_manager_gpui_window(self.rt.clone(), cx);
            }
            AppEvent::OpenDebugConsole(open) => {
                if open {
                    crate::ui::open_debug_console_gpui_window(self.rt.clone(), cx);
                }
            }
            AppEvent::DebugWindowClosed => {
                self.config.debug_logging = false;
                cx.notify();
            }
            AppEvent::AppCloseRequested => {
                self.close_prompt = true;
                cx.notify();
            }
            AppEvent::ShowMainWindow => {
                let raw_hwnd = win_handle
                    .update(cx, |_, window, _| {
                        crate::ui::win32_window::raw_hwnd_from_window(window)
                    })
                    .ok()
                    .flatten();
                if let Some(raw_hwnd) = raw_hwnd {
                    let wh = win_handle;
                    cx.spawn(async move |this, cx| {
                        crate::ui::win32_window::show_from_tray_hwnd(raw_hwnd);
                        let _ = wh.update(cx, |_, window, cx| {
                            window.activate_window();
                            if let Some(app) = this.upgrade() {
                                app.update(cx, |app, _| {
                                    app.sync_window_size(window);
                                });
                            }
                        });
                    })
                    .detach();
                } else {
                    let _ = win_handle.update(cx, |_, window, _| {
                        window.activate_window();
                    });
                }
            }
            AppEvent::QuitRequested => {
                let rt_pos = self.rt.clone();
                let _ = win_handle.update(cx, |_, window, _| {
                    if let Some((x, y)) = crate::ui::win32_window::get_window_position(window) {
                        if let Ok(mut cfg) = rt_pos.state.config.try_write() {
                            cfg.window_x = Some(x);
                            cfg.window_y = Some(y);
                        }
                    }
                });
                self.rt.prepare_quit();
                cx.quit();
            }
            _ => {}
        }
    }

    pub fn probe_github_for_update(&mut self, cx: &mut Context<Self>) {
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let rt2 = rt.clone();
            let ok = rt
                .spawn(async move { upd_cmd::test_github_access(&rt2).await.unwrap_or(false) })
                .await
                .unwrap_or(false);
            let _ = this.update(cx, |app, cx| {
                app.update.github_direct_ok = Some(ok);
                if !ok {
                    app.update.use_proxy = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_titlebar(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let overlay = self.overlay_open();
        let onboarding_active = self.onboarding_open && !self.announcement_open;
        let show_tb_controls = !overlay || onboarding_active;
        let ob_spot: Option<&str> = if onboarding_active {
            match ONBOARDING_PAGES
                .get(self.onboarding_step.min(ONBOARDING_PAGES.len() - 1))
                .map(|(k, _)| *k)
            {
                Some("login") => Some("region"),
                Some("toolbox") => Some("toolbox"),
                Some("classic") => Some("classic"),
                _ => None,
            }
        } else {
            None
        };
        let region = self.config.region.clone();
        let region_flag = match region {
            Region::TW => "TW",
            Region::HK => "HK",
        };
        let region_badge = if self.page == Page::Login {
            region_flag.to_string()
        } else {
            self.active_session()
                .map(|s| s.session.region.clone())
                .unwrap_or_else(|| region_flag.to_string())
        };

        let spot_classic = ob_spot == Some("classic");
        let spot_region = ob_spot == Some("region");
        let spot_toolbox = ob_spot == Some("toolbox");
        let dim_other_tb = ob_spot.is_some();

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(34.0))
            .w_full()
            .flex_shrink_0()
            // Native OS drag region (WM_NCHITTEST -> HTCAPTION on Windows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl(px(16.0))
                    .window_control_area(WindowControlArea::Drag)
                    .when(self.page != Page::Login, |d| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(p.text_dim)
                                .child("M A P L E L I N K"),
                        )
                    }),
            )
            // Right icon controls — exact 34×34 compact layout from original Titlebar.tsx
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .when(show_tb_controls, |d| {
                        d.when(self.page == Page::Login || spot_classic, |d| {
                            d.child(
                                div()
                                    .id("tb-classic")
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .when(!onboarding_active, |d| {
                                        d.cursor_pointer()
                                            .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                                            .active(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.classic_mode = !this.classic_mode;
                                                if this.classic_mode {
                                                    this.login_view = LoginView::Normal;
                                                    if this.config.region != Region::HK {
                                                        this.set_config_field("region", "HK", cx);
                                                    }
                                                    this.run_classic_self_check(cx);
                                                }
                                                this.sync_window_size(window);
                                                cx.notify();
                                            }))
                                    })
                                    .when(dim_other_tb && !spot_classic, |d| d.opacity(0.35))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded(px(7.0))
                                            .when(spot_classic, |d| {
                                                d.bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent)
                                                    .shadow(p.accent_shadow(12.0, 0.0))
                                            })
                                            .child(icons::icon("maple", 14.0).text_color(
                                                if self.classic_mode || spot_classic {
                                                    p.accent
                                                } else {
                                                    p.text_dim
                                                },
                                            )),
                                    )
                                    .when(self.classic_mode && !onboarding_active, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .bottom(px(5.0))
                                                .left(px(11.0))
                                                .w(px(12.0))
                                                .h(px(2.0))
                                                .rounded(px(2.0))
                                                .bg(gpui::hsla(
                                                    p.accent.h, p.accent.s, p.accent.l, 0.7,
                                                )),
                                        )
                                    }),
                            )
                        })
                        .when(self.page == Page::Login, |d| {
                            d.child(
                                div()
                                    .id("tb-region")
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .when(!onboarding_active, |d| {
                                        d.cursor_pointer()
                                            .hover(|s| s.bg(p.surface_hover).text_color(p.accent))
                                            .active(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.classic_mode = false;
                                                let next = if this.config.region == Region::TW {
                                                    "HK"
                                                } else {
                                                    "TW"
                                                };
                                                this.set_config_field("region", next, cx);
                                                this.sync_window_size(window);
                                                cx.notify();
                                            }))
                                    })
                                    .when(dim_other_tb && !spot_region, |d| d.opacity(0.35))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded(px(7.0))
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(if spot_region {
                                                p.accent
                                            } else if !self.classic_mode {
                                                p.text_dim
                                            } else {
                                                p.text_faint
                                            })
                                            .when(spot_region, |d| {
                                                d.bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent)
                                                    .shadow(p.accent_shadow(12.0, 0.0))
                                            })
                                            .child(region_flag),
                                    )
                                    .when(!self.classic_mode && !onboarding_active, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .bottom(px(5.0))
                                                .left(px(11.0))
                                                .w(px(12.0))
                                                .h(px(2.0))
                                                .rounded(px(2.0))
                                                .bg(gpui::hsla(
                                                    p.accent.h, p.accent.s, p.accent.l, 0.7,
                                                )),
                                        )
                                    }),
                            )
                        })
                        .when(self.page != Page::Login, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(34.0))
                                    .h(px(34.0))
                                    .when(dim_other_tb && !spot_region, |d| d.opacity(0.35))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded(px(7.0))
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(if spot_region {
                                                p.accent
                                            } else {
                                                p.text_faint
                                            })
                                            .when(spot_region, |d| {
                                                d.bg(p.accent_soft)
                                                    .border_1()
                                                    .border_color(p.accent)
                                                    .shadow(p.accent_shadow(12.0, 0.0))
                                            })
                                            .child(region_badge),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .id("tb-client")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(34.0))
                                .h(px(34.0))
                                .when(!onboarding_active, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .active(|s| s.opacity(0.8))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            crate::ui::open_client_manager_gpui_window(
                                                this.rt.clone(),
                                                cx,
                                            );
                                        }))
                                })
                                .when(dim_other_tb, |d| d.opacity(0.35))
                                .child(icons::icon("client", 15.0).text_color(p.text_dim)),
                        )
                        .child(
                            div()
                                .id("tb-toolbox")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(34.0))
                                .h(px(34.0))
                                .when(!onboarding_active, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(p.surface_hover))
                                        .active(|s| s.opacity(0.8))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if this.page == Page::Toolbox {
                                                this.go_back(window, cx);
                                            } else {
                                                this.navigate(Page::Toolbox, window, cx);
                                            }
                                        }))
                                })
                                .when(dim_other_tb && !spot_toolbox, |d| d.opacity(0.35))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .w(px(26.0))
                                        .h(px(26.0))
                                        .rounded(px(7.0))
                                        .when(spot_toolbox, |d| {
                                            d.bg(p.accent_soft)
                                                .border_1()
                                                .border_color(p.accent)
                                                .shadow(p.accent_shadow(12.0, 0.0))
                                        })
                                        .child(icons::icon("toolbox", 14.0).text_color(
                                            if self.page == Page::Toolbox || spot_toolbox {
                                                p.accent
                                            } else {
                                                p.text_dim
                                            },
                                        )),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("tb-min")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(34.0))
                            .h(px(34.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_click(|_, window, _| window.minimize_window())
                            .child(icons::icon("minus", 11.0).text_color(p.text_dim)),
                    )
                    .child(
                        div()
                            .id("tb-close")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(34.0))
                            .h(px(34.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.danger))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.config.cafe_mode
                                    || this.config.close_behavior
                                        == crate::models::config::CloseBehavior::Quit
                                {
                                    this.quit_app(window, cx);
                                } else if this.config.close_behavior
                                    == crate::models::config::CloseBehavior::Tray
                                {
                                    this.hide_main_to_tray(window);
                                } else {
                                    this.close_prompt = true;
                                    cx.notify();
                                }
                            }))
                            .child(icons::icon("close", 11.0).text_color(p.text_dim)),
                    ),
            )
    }

    pub fn render_status_bar(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let dot_color = if !self.heartbeat_online {
            p.danger
        } else if let Some(ms) = self.heartbeat_ms {
            if ms > 3000 {
                rgb(0xf87171).into()
            } else if ms > 1000 {
                rgb(0xfacc15).into()
            } else {
                rgb(0x4ade80).into()
            }
        } else {
            rgb(0x4ade80).into()
        };

        let ms_str = self
            .heartbeat_ms
            .map(|m| format!("{m}ms"))
            .unwrap_or_else(|| "--".to_string());

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .when(self.update.status != UpdateStatus::Idle, |d| {
                d.child(self.render_update_progress_strip(p, cx))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .py(px(3.0))
                    .text_size(px(10.5))
                    .text_color(p.text_dim)
                    .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(dot_color))
                    .child(if self.heartbeat_online {
                        "ONLINE"
                    } else {
                        "OFFLINE"
                    })
                    .child(div().text_color(p.text_faint).child(ms_str)),
            )
    }

    fn render_update_progress_strip(&self, p: &Palette, cx: &mut Context<Self>) -> gpui::Div {
        let lang = &self.config.language;
        let ver = self
            .update
            .available
            .as_ref()
            .map(|u| u.version.clone())
            .unwrap_or_default();

        match self.update.status {
            UpdateStatus::Done => div()
                .mx(px(8.0))
                .mb(px(2.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(p.accent_soft)
                .border_1()
                .border_color(p.accent_border)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(p.accent)
                        .child(format!("v{ver} {}", t(lang, "update.restart_required"))),
                )
                .child(
                    div()
                        .id("sb-restart")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(p.accent)
                        .text_color(p.on_accent)
                        .text_size(px(10.0))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, _| {
                            let rt = this.rt.clone();
                            let rt_c = rt.clone();
                            rt.spawn(async move {
                                let _ = upd_cmd::restart_app(&rt_c).await;
                            });
                        }))
                        .child(t(lang, "update.restart")),
                ),
            UpdateStatus::Error => div()
                .mx(px(8.0))
                .mb(px(2.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(p.danger_soft)
                .text_size(px(10.0))
                .text_color(p.danger)
                .child(
                    self.update
                        .error
                        .clone()
                        .unwrap_or_else(|| t(lang, "errors.UPD_DOWNLOAD_FAILED")),
                ),
            _ => {
                let probing =
                    self.update.status == UpdateStatus::Probing || self.update.downloaded == 0;
                let pct = if self.update.total > 0 {
                    ((self.update.downloaded as f64 / self.update.total as f64) * 100.0).min(100.0)
                } else {
                    0.0
                };
                let speed_txt = if self.update.speed >= 1024 * 1024 {
                    format!("{:.1} MB/s", self.update.speed as f64 / (1024.0 * 1024.0))
                } else {
                    format!("{} KB/s", self.update.speed / 1024)
                };
                div()
                    .mx(px(8.0))
                    .mb(px(2.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(if probing {
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded(px(99.0))
                            .bg(p.bg)
                            .overflow_hidden()
                            .child(crate::ui::anim::shimmer_bar(
                                "upd-strip-shimmer",
                                280.0,
                                3.0,
                                p.bg,
                                p.accent,
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded(px(99.0))
                            .bg(p.bg)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((pct / 100.0) as f32))
                                    .bg(p.accent),
                            )
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(10.0))
                            .text_color(p.text_dim)
                            .child(if probing {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(crate::ui::anim::spinner(
                                        "upd-strip-spin",
                                        9.5,
                                        p.accent,
                                    ))
                                    .child(t(lang, "update.probing_mirrors"))
                                    .into_any_element()
                            } else {
                                div()
                                    .child(format!("v{ver} · {pct:.0}%"))
                                    .into_any_element()
                            })
                            .when(!probing, |d| d.child(speed_txt)),
                    )
            }
        }
    }
}

impl Render for MapleLinkApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Always keep window dimensions synced with the active page / state /
        // banners (including async transitions like finish_login & logout!).
        self.sync_window_size(window);

        if self.totp_needs_focus && self.page == Page::Login && self.login_view == LoginView::Totp {
            self.totp_needs_focus = false;
            window.focus(&self.totp_focus, cx);
        }

        let p = self.palette();
        let lang = &self.config.language;
        let font = crate::ui::theme::ui_font_family(lang);
        let onboarding_active = self.onboarding_open && !self.announcement_open;
        let (ob_dock_r, ob_dock_b, ob_ribbon_h) = self.onboarding_dock_layout();
        let show_ann_banner = !onboarding_active && self.announcement_bar_shown();
        let show_upd_banner = !onboarding_active && self.update_bar_shown();

        let show_ambient_glow = matches!(self.page, Page::Login | Page::Main);
        let win_bounds = window.viewport_size();
        let win_w: f32 = win_bounds.width.into();
        let win_h: f32 = win_bounds.height.into();

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font_family(font)
            .bg(p.bg)
            .text_color(p.text)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dismiss_popups(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_drag_reorder(cx);
                }),
            )
            // Seamless full-window ambient warmth on Login/Main only — no hard 220px cutoff seam
            .when(show_ambient_glow, |d| {
                d.child(div().absolute().inset_0().bg(gpui::linear_gradient(
                    180.0,
                    gpui::linear_color_stop(p.glow_bg, 0.0),
                    gpui::linear_color_stop(gpui::transparent_black(), 1.0),
                )))
            })
            .child(self.render_titlebar(&p, cx))
            // Announcement strip (28px)
            .when(show_ann_banner, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(28.0))
                        .px(px(12.0))
                        .bg(p.accent_soft)
                        .border_b_1()
                        .border_color(p.accent_border)
                        .child(
                            div()
                                .id("ann-open")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_1()
                                .text_size(px(11.0))
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.announcement_forced = false;
                                    this.announcement_countdown = 0;
                                    this.announcement_open = true;
                                    this.sync_window_size(window);
                                    cx.notify();
                                }))
                                .child(icons::icon("megaphone", 12.0).text_color(p.accent))
                                .child(t(lang, "announcement.download_source.title")),
                        )
                        .child(
                            div()
                                .id("ann-close-bar")
                                .p(px(4.0))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.8))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.config.announcement_dismissed_id =
                                        ANNOUNCEMENT_ID.to_string();
                                    this.set_config_field(
                                        "announcementDismissedId",
                                        ANNOUNCEMENT_ID,
                                        cx,
                                    );
                                    this.sync_window_size(window);
                                    cx.notify();
                                }))
                                .child(icons::icon("close", 9.0).text_color(p.text_faint)),
                        ),
                )
            })
            // Update strip (28px)
            .when(show_upd_banner, |d| {
                let ver = self
                    .update
                    .available
                    .as_ref()
                    .map(|u| u.version.clone())
                    .unwrap_or_default();
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(28.0))
                        .px(px(12.0))
                        .bg(p.accent_soft)
                        .border_b_1()
                        .border_color(p.accent_border)
                        .child(
                            div()
                                .id("upd-open")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_1()
                                .text_size(px(11.0))
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.update.dialog_open = true;
                                    cx.notify();
                                }))
                                .child(icons::icon("bell", 12.0).text_color(p.accent))
                                .child(tf(lang, "app.update_banner", &[("version", &ver)])),
                        )
                        .child(
                            div()
                                .id("upd-dismiss")
                                .p(px(4.0))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.update.banner_dismissed = true;
                                    this.sync_window_size(window);
                                    cx.notify();
                                }))
                                .child(icons::icon("close", 9.0).text_color(p.text_faint)),
                        ),
                )
            })
            // Optional slim top ribbon aligning titlebar spotlight badge cleanly below 34px titlebar
            .when(ob_ribbon_h > 0.0, |d| {
                d.child(self.render_onboarding_top_ribbon(ob_ribbon_h, &p))
            })
            // Main workspace area: live routed page + optional non-overlapping onboarding dock
            .child(
                div()
                    .flex()
                    .when(ob_dock_r > 0.0, |d| d.flex_row())
                    .when(ob_dock_r <= 0.0, |d| d.flex_col())
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    // Main routed page (100% unobstructed; transparent click-shield during tour)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(crate::ui::anim::fade_slide_in(
                                div().flex().flex_col().size_full().child(match self.page {
                                    Page::Login => {
                                        self.render_login_page(&p, window, cx).into_any_element()
                                    }
                                    Page::Main => self.render_main_page(&p, cx).into_any_element(),
                                    Page::Toolbox => {
                                        self.render_toolbox_page(&p, cx).into_any_element()
                                    }
                                    Page::WebLaunch => {
                                        self.render_web_launch_page(&p, cx).into_any_element()
                                    }
                                }),
                                ("page-fade", self.page_anim_gen),
                                180,
                                5.0,
                            ))
                            .when(onboarding_active, |d| {
                                d.child(
                                    div()
                                        .id("ob-page-shield")
                                        .absolute()
                                        .inset_0()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                            cx.stop_propagation();
                                        }),
                                )
                            }),
                    )
                    // Non-overlapping Right Side Tour Dock (for narrow pages: Login, Classic, Compact Main)
                    .when(ob_dock_r > 0.0, |d| {
                        d.child(self.render_onboarding_dock_right(ob_dock_r, &p, cx))
                    })
                    // Non-overlapping Bottom Tour Dock (for wide pages: Full Main, Toolbox)
                    .when(ob_dock_b > 0.0, |d| {
                        d.child(self.render_onboarding_dock_bottom(ob_dock_b, &p, cx))
                    }),
            )
            // Root-level floating right-click context menu (clamped to window, ZERO layout shift!)
            .when_some(self.context_menu.clone(), |d, ctx_menu| {
                d.child(self.render_floating_context_menu(&ctx_menu, win_w, win_h, &p, cx))
            })
            // Global toast container + modals
            .child(self.render_toasts(&p, cx))
            .children(self.render_modals(&p, cx))
    }
}
