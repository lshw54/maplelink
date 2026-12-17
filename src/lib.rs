//! MapleLink — Pure Native Rust Beanfun Launcher built on GPUI 0.3.0.
//!
//! Zero Tauri, zero React/Vite, zero WebView2 on startup.
//!
//! Architecture layers:
//!   ui/ (GPUI) → commands/ → core/ → services/ → models/

pub mod commands;
pub mod core;
pub mod i18n;
pub mod models;
pub mod runtime;
pub mod services;
pub mod ui;
pub mod utils;

use std::time::Duration;

use crate::models::config::UpdateChannel;
use crate::runtime::{AppDirs, AppEvent, AppRuntime};
use crate::services::update_service;

/// Check if the current process is running with admin privileges.
#[cfg(target_os = "windows")]
pub(crate) fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }

        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);

        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_elevated() -> bool {
    false
}

/// Delete cached WebView2 data (the `EBWebView` folders) once after each app
/// update, so stale cached behaviour in lazy popups can't survive an update.
#[cfg(target_os = "windows")]
fn cleanup_webview_data_on_update() {
    let Ok(local) = std::env::var("LOCALAPPDATA") else {
        return;
    };
    let app_local = std::path::Path::new(&local).join("com.maplelink.app");

    let build_id = std::env::current_exe()
        .and_then(std::fs::metadata)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default();
    if build_id.is_empty() {
        return;
    }

    let marker = app_local.join(".webview_build");
    if std::fs::read_to_string(&marker).unwrap_or_default().trim() == build_id {
        return;
    }

    let mut targets = vec![app_local.join("EBWebView")];
    if let Ok(roaming) = std::env::var("APPDATA") {
        targets.push(
            std::path::Path::new(&roaming)
                .join("com.maplelink.app")
                .join("EBWebView"),
        );
    }
    for t in targets {
        if t.exists() {
            let _ = std::fs::remove_dir_all(&t);
        }
    }

    let _ = std::fs::create_dir_all(&app_local);
    let _ = std::fs::write(&marker, &build_id);
}

/// Initialise and run the pure native GPUI MapleLink application.
pub fn run() {
    // 1. Subprocess modes: `--client-vpn` downloader worker & `--vpn-proxy` MapleStory.exe proxy.
    match std::env::args_os().nth(1).as_deref() {
        Some(a) if a == "--client-vpn" => {
            commands::client::vpn::worker();
            return;
        }
        Some(a) if a == "--vpn-proxy" => {
            services::local_proxy::worker();
            return;
        }
        _ => {}
    }

    // 2. Subprocess mode: Beanfun web-launch game interception (headless).
    {
        let raw: Vec<String> = std::env::args().skip(1).collect();
        let (params, quiet) = match raw.split_first() {
            Some((first, rest)) if first == "--web-launch" => (rest.to_vec(), true),
            _ => (raw, false),
        };
        if let Some(creds) = core::game_intercept::parse_intercept_args(&params) {
            let dirs = AppDirs::resolve();
            let _ = services::log_service::init_logging(&dirs.log_dir);
            services::web_launch::run_intercept(creds, quiet);
            return;
        }
    }

    // 3. Self-elevate to admin in release builds (needed for PostMessage auto-paste & LR).
    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    {
        if !is_elevated() {
            if let Ok(exe) = std::env::current_exe() {
                let exe_str = exe.to_string_lossy();
                use std::ffi::OsStr;
                use std::os::windows::ffi::OsStrExt;
                fn to_wide(s: &str) -> Vec<u16> {
                    OsStr::new(s)
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect()
                }
                let verb = to_wide("runas");
                let file = to_wide(&exe_str);
                let result = unsafe {
                    windows_sys::Win32::UI::Shell::ShellExecuteW(
                        std::ptr::null_mut(),
                        verb.as_ptr(),
                        file.as_ptr(),
                        std::ptr::null(),
                        std::ptr::null(),
                        windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                    )
                };
                if result as usize > 32 {
                    std::process::exit(0);
                }
            }
        }
    }

    // 4. Clean up `.exe.old` leftover from self-update & stale popup WebView2 caches.
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
    }
    #[cfg(target_os = "windows")]
    cleanup_webview_data_on_update();

    // 5. Structured logging (file + in-memory Debug Console ring buffer).
    let dirs = AppDirs::resolve();
    if let Err(e) = services::log_service::init_logging(&dirs.log_dir) {
        eprintln!("warning: failed to initialize logging: {e}");
    }

    // 6. Parallel runtime init (loads config.ini + accounts.json + overrides concurrently).
    let rt = AppRuntime::init();
    tracing::info!(
        "MapleLink v{} (native GPUI) initialized",
        update_service::current_version()
    );

    // 7. Spawn non-blocking background startup tasks on Tokio.
    {
        let cfg = rt
            .state
            .config
            .try_read()
            .map(|c| c.clone())
            .unwrap_or_default();

        // 7a. Auto-update check (fast — no WebView2 boot contention anymore!).
        if update_service::should_check(false, cfg.auto_update) {
            let rt_upd = rt.clone();
            let channel = cfg.update_channel.clone();
            let gh_hosts = cfg.github_hosts;
            rt.spawn(async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let version = update_service::current_version();
                let include_prerelease = channel == UpdateChannel::PreRelease;
                let client =
                    update_service::resolve_route(&rt_upd.state.http_client, gh_hosts).await;
                match update_service::check_for_update(&client, version, include_prerelease).await {
                    Ok(Some(info)) => {
                        tracing::info!("update available: v{}", info.version);
                        rt_upd.emit(AppEvent::UpdateAvailable(info));
                    }
                    Ok(None) => tracing::info!("no update available, app is up-to-date"),
                    Err(e) => tracing::warn!("startup update check failed (non-fatal): {e}"),
                }
            });
        }

        // 7b. Pre-extract Locale Remulator files in background.
        let lr_dir = rt.dirs.data_dir.clone();
        let lr_fallback = cfg.lr_fallback_dir.clone();
        rt.spawn(async move {
            match services::lr_service::ensure_lr_files(lr_dir, lr_fallback).await {
                Ok(path) => tracing::info!("LR files ready at {}", path.display()),
                Err(e) => tracing::warn!("failed to extract LR files: {e}"),
            }
        });

        // 7c. Auto-enable unified VPN/accelerator mode once for China-IP users,
        // and pre-warm the MapleStory.exe loopback proxy if VPN mode is enabled.
        let rt_proxy = rt.clone();
        rt.spawn(async move {
            let was_enabled = rt_proxy.state.config.read().await.webview_via_proxy;
            services::local_proxy::enable_for_china_once(&rt_proxy.state).await;
            let enabled = rt_proxy.state.config.read().await.webview_via_proxy;
            if enabled {
                if !was_enabled {
                    rt_proxy.emit(AppEvent::ConfigChanged("webviewViaProxy".into()));
                }
                let _ = services::prefs::set(&rt_proxy.dirs.data_dir, "client.gaming_vpn", "1");
                let _ = services::local_proxy::start().await;
            }
        });

        // 7d. 60-second backend keep-alive ping loop across all active sessions.
        let rt_ping = rt.clone();
        rt.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            interval.tick().await; // skip immediate tick at t=0
            loop {
                interval.tick().await;
                let snapshot: Vec<std::sync::Arc<models::session_state::SessionState>> = {
                    let sessions = rt_ping.state.sessions.read().await;
                    sessions.values().cloned().collect()
                };
                if snapshot.is_empty() {
                    continue;
                }
                for ss in snapshot {
                    let region = {
                        let session = ss.session.read().await;
                        session.as_ref().map(|s| s.region.clone())
                    };
                    if let Some(region) = region {
                        if let Ok(_guard) = ss.bf_client_lock.try_lock() {
                            services::beanfun_service::ping(&ss.http_client, &region).await;
                        }
                    }
                }
            }
        });
    }

    // 8. Run native GPUI event loop (blocks until app quits).
    ui::run_gpui(rt);
}
