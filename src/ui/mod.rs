//! Pure native Rust GPUI 0.3.0 frontend for MapleLink.
//!
//! Zero Tauri, zero React/Vite, zero WebView2 on startup.

pub mod anim;
pub mod app;
pub mod assets;
pub mod client_manager_view;
pub mod debug_console_view;
pub mod icons;
pub mod launcher_view;
pub mod login_view;
pub mod modals;
pub mod state;
pub mod text_input;
pub mod theme;
pub mod toolbox_view;
pub mod tray;
pub mod widgets;
pub mod win32_window;

use std::sync::Arc;

use gpui::{px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

use crate::commands::system as sys_cmd;
use crate::runtime::AppRuntime;
use crate::ui::app::MapleLinkApp;
use crate::ui::client_manager_view::ClientManagerView;
use crate::ui::debug_console_view::DebugConsoleView;
use crate::ui::state::ANNOUNCEMENT_ID;

/// Launch the GPUI application event loop on the main thread.
pub fn run_gpui(rt: Arc<AppRuntime>) {
    let initial_cfg = rt
        .state
        .config
        .try_read()
        .map(|c| c.clone())
        .unwrap_or_default();
    let lang = initial_cfg.language.clone();
    let open_debug_on_start = initial_cfg.debug_logging;

    // Must run before GPUI initializes its Direct3D 11 adapter/device.
    crate::services::software_render::enable_if_requested(
        initial_cfg.disable_hardware_acceleration,
    );

    // Start the native Windows system tray icon on its own message thread.
    tray::start_tray(rt.clone(), lang);

    let (init_w, init_h) = sys_cmd::page_logical_size(
        "login",
        initial_cfg.compact_ui,
        initial_cfg.announcement_dismissed_id != ANNOUNCEMENT_ID,
        false,
    );

    gpui_platform::application()
        .with_assets(icons::MapleAssets)
        .run(move |cx: &mut App| {
            text_input::bind_keys(cx);

            #[cfg(debug_assertions)]
            if std::env::var("MAPLELINK_DEV_PREVIEW").ok().as_deref() == Some("debug_console") {
                open_debug_console_gpui_window(rt.clone(), cx);
                cx.activate(true);
                return;
            }

            #[cfg(debug_assertions)]
            if matches!(
                std::env::var("MAPLELINK_DEV_PREVIEW").ok().as_deref(),
                Some("client_manager")
                    | Some("client_manager_download")
                    | Some("client_manager_ok")
                    | Some("client_manager_warn")
            ) {
                open_client_manager_gpui_window(rt.clone(), cx);
                cx.activate(true);
                return;
            }

            let bounds = Bounds::centered(None, size(px(init_w), px(init_h)), cx);
            let rt_main = rt.clone();
            let open_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("MapleLink".into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    is_resizable: false,
                    is_minimizable: true,
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| MapleLinkApp::new(rt_main, window, cx)),
            );
            cx.spawn(async move |_| match open_task.await {
                Ok(_) => tracing::info!("main GPUI window opened"),
                Err(e) => tracing::error!("failed to open main GPUI window: {e:#}"),
            })
            .detach();

            if open_debug_on_start {
                open_debug_console_gpui_window(rt.clone(), cx);
            }

            cx.activate(true);
        });
}

/// Open the native GPUI Client Manager window (980×680, resizable).
pub fn open_client_manager_gpui_window(rt: Arc<AppRuntime>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(980.0), px(680.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("MapleLink — Client Manager".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            is_resizable: true,
            is_minimizable: true,
            focus: true,
            show: true,
            ..Default::default()
        },
        move |window, cx| {
            win32_window::apply_borderless_dwm(window);
            cx.new(|cx| {
                cx.observe_window_activation(window, |_, w, _| {
                    win32_window::apply_borderless_dwm(w);
                })
                .detach();
                cx.observe_window_bounds(window, |_, w, _| {
                    win32_window::apply_borderless_dwm(w);
                })
                .detach();
                ClientManagerView::new(rt, cx)
            })
        },
    )
    .detach();
}

/// Open the native GPUI Debug Console window (1000×520, resizable).
pub fn open_debug_console_gpui_window(rt: Arc<AppRuntime>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1000.0), px(520.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("MapleLink — Debug Console".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            is_resizable: true,
            is_minimizable: true,
            focus: true,
            show: true,
            ..Default::default()
        },
        move |window, cx| {
            win32_window::apply_borderless_dwm(window);
            cx.new(|cx| {
                cx.observe_window_activation(window, |_, w, _| {
                    win32_window::apply_borderless_dwm(w);
                })
                .detach();
                cx.observe_window_bounds(window, |_, w, _| {
                    win32_window::apply_borderless_dwm(w);
                })
                .detach();
                DebugConsoleView::new(rt, cx)
            })
        },
    )
    .detach();
}
