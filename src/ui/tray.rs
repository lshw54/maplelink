//! Native Windows system tray icon (`tray-icon`, zero Tauri).

use std::sync::Arc;

use crate::models::config::Language;
use crate::runtime::{AppEvent, AppRuntime};

#[cfg(target_os = "windows")]
pub fn start_tray(rt: Arc<AppRuntime>, lang: Language) {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    std::thread::Builder::new()
        .name("maplelink-tray".to_string())
        .spawn(move || {
            let (show_label, quit_label) = match lang {
                Language::EnUS => ("Show MapleLink", "Quit"),
                Language::ZhCN => ("显示主窗口", "退出"),
                Language::ZhTW => ("顯示主視窗", "結束"),
            };

            let menu = Menu::new();
            let show_item = MenuItem::with_id("tray_show", show_label, true, None);
            let quit_item = MenuItem::with_id("tray_quit", quit_label, true, None);
            let _ = menu.append(&show_item);
            let _ = menu.append(&quit_item);

            let mut builder = TrayIconBuilder::new()
                .with_tooltip("MapleLink")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false);

            if let Some((rgba, w, h)) = crate::ui::assets::tray_icon_rgba() {
                if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
                    builder = builder.with_icon(icon);
                }
            }

            let Ok(_tray) = builder.build() else {
                tracing::warn!("failed to create native system tray icon");
                return;
            };

            // Pump Win32 messages + poll tray/menu events cleanly on this thread
            let menu_rx = MenuEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
                };
                let mut msg: MSG = std::mem::zeroed();
                loop {
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    while let Ok(ev) = menu_rx.try_recv() {
                        match ev.id.0.as_str() {
                            "tray_show" => rt.emit(AppEvent::ShowMainWindow),
                            "tray_quit" => rt.emit(AppEvent::QuitRequested),
                            _ => {}
                        }
                    }
                    while let Ok(ev) = tray_rx.try_recv() {
                        match ev {
                            TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            }
                            | TrayIconEvent::DoubleClick {
                                button: MouseButton::Left,
                                ..
                            } => {
                                rt.emit(AppEvent::ShowMainWindow);
                            }
                            _ => {}
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        })
        .ok();
}

#[cfg(not(target_os = "windows"))]
pub fn start_tray(_rt: Arc<AppRuntime>, _lang: Language) {}
