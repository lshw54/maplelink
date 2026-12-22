//! Direct Rust system-level operations (native file dialogs via `rfd`, data
//! export/import, web launch intercept, game cache cleanup, announcements).
//! Zero Tauri dependencies.

use std::sync::Arc;

use crate::models::app_state::AppState;
use crate::models::error::{ErrorCategory, ErrorDto};
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::{game_env_service, web_popup_service};

pub fn set_web_launch_intercept(enabled: bool) -> Result<(), ErrorDto> {
    let result = if enabled {
        crate::services::web_launch::register()
    } else {
        crate::services::web_launch::unregister()
    };
    result.map_err(|e| ErrorDto {
        code: "SYS_WEB_LAUNCH_TOGGLE_FAILED".to_string(),
        message: format!("Failed to update web-launch interception: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebLaunchStatus {
    pub registered: bool,
    pub game_path: String,
    pub game_path_ok: bool,
    pub lr_ready: bool,
    pub gamania_installed: bool,
    pub exe_name: String,
    pub exe_name_ok: bool,
}

pub async fn get_web_launch_status(state: &AppState) -> Result<WebLaunchStatus, ErrorDto> {
    let configured_path = state.config.read().await.game_path.clone();
    let (game_path, game_path_ok) = match game_env_service::resolve_game_path(&configured_path) {
        Ok(path) => (path, true),
        Err(_) => (configured_path, false),
    };

    Ok(WebLaunchStatus {
        registered: crate::services::web_launch::is_registered(),
        game_path,
        game_path_ok,
        lr_ready: crate::services::web_launch::lr_ready(),
        gamania_installed: crate::services::web_launch::gamania_installed(),
        exe_name: crate::services::web_launch::exe_name(),
        exe_name_ok: crate::services::web_launch::exe_name_ok(),
    })
}

pub async fn web_launch_test_game(state: &AppState) -> Result<String, ErrorDto> {
    let game_running = state.is_any_game_running().await;
    Ok(crate::services::web_launch::test_game(game_running).await)
}

pub async fn web_launch_test_gamania() -> Result<String, ErrorDto> {
    Ok(crate::services::web_launch::test_gamania().await)
}

pub fn reset_webview_data() -> Result<(), ErrorDto> {
    #[cfg(target_os = "windows")]
    {
        crate::services::native_webview::close_all();
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let app_local = std::path::Path::new(&local).join("com.maplelink.app");
            let _ = std::fs::remove_file(app_local.join(".webview_build"));
            let _ = std::fs::remove_dir_all(app_local.join("EBWebView"));
        }
        if let Ok(roaming) = std::env::var("APPDATA") {
            let app_roaming = std::path::Path::new(&roaming).join("com.maplelink.app");
            let _ = std::fs::remove_dir_all(app_roaming.join("EBWebView"));
            let _ = std::fs::remove_dir_all(app_roaming.join("passkey-profile"));
        }
    }
    Ok(())
}

/// Slide a window back inside a monitor's work area, in physical pixels.
#[allow(dead_code)]
pub(crate) fn clamp_into(
    pos: (i32, i32),
    size: (u32, u32),
    area_pos: (i32, i32),
    area_size: (u32, u32),
) -> Option<(i32, i32)> {
    let (x, y) = pos;
    let right = area_pos.0 + area_size.0 as i32;
    let bottom = area_pos.1 + area_size.1 as i32;
    let nx = (x.min(right - size.0 as i32)).max(area_pos.0);
    let ny = (y.min(bottom - size.1 as i32)).max(area_pos.1);
    if (nx, ny) == (x, y) {
        None
    } else {
        Some((nx, ny))
    }
}

/// Logical window dimensions for each page / variant.
pub fn page_logical_size(
    page: &str,
    compact: bool,
    announcement_bar: bool,
    update_bar: bool,
) -> (f32, f32) {
    const BAR_H: f32 = 28.0;
    let mut bar = 0.0;
    if announcement_bar {
        bar += BAR_H;
    }
    if update_bar {
        bar += BAR_H;
    }
    match page {
        "login" if compact => (350.0, 502.0 + bar),
        "login-add" if compact => (350.0, 546.0 + bar),
        "login-classic" if compact => (350.0, 608.0 + bar),
        "login-classic-add" if compact => (350.0, 652.0 + bar),
        "login" => (350.0, 600.0 + bar),
        "login-add" => (350.0, 646.0 + bar),
        "login-classic" => (350.0, 668.0 + bar),
        "login-classic-add" => (350.0, 714.0 + bar),
        "login-qr" if compact => (350.0, 545.0 + bar),
        "login-qr" => (350.0, 650.0 + bar),
        "login-enlarged" => (540.0, 780.0 + bar),
        "main" if compact => (340.0, 352.0 + bar),
        "main-tall" if compact => (340.0, 388.0 + bar),
        "main" => (760.0, 530.0 + bar),
        "main-tall" => (760.0, 568.0 + bar),
        "toolbox" if compact => (620.0, 450.0 + bar),
        "toolbox" => (780.0, 520.0 + bar),
        "web_launch" => (560.0, 640.0 + bar),
        "announcement" if compact => (600.0, 620.0),
        "announcement" => (640.0, 780.0),
        _ => (760.0, 530.0 + bar),
    }
}

pub async fn open_file_dialog(state: &AppState) -> Option<String> {
    let current_path = state.config.read().await.game_path.clone();
    let default_dir = if current_path.trim().is_empty() {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
    } else {
        std::path::Path::new(current_path.trim())
            .parent()
            .map(|p| p.to_path_buf())
    };

    let mut dialog = rfd::AsyncFileDialog::new()
        .add_filter("Executable", &["exe"])
        .set_title("Select Game Executable");
    if let Some(dir) = default_dir {
        dialog = dialog.set_directory(dir);
    }
    dialog
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().into_owned())
}

pub async fn export_data(passphrase: Option<String>, state: &AppState) -> Result<bool, ErrorDto> {
    use crate::services::data_transfer::{build_export, ExportPayload};

    let payload = ExportPayload {
        accounts: state.saved_accounts.read().await.clone(),
        display_overrides: state.display_overrides.read().await.clone(),
    };
    let contents = build_export(&payload, passphrase.as_deref()).map_err(|e| ErrorDto {
        code: "SYS_EXPORT_FAILED".to_string(),
        message: e,
        category: ErrorCategory::Process,
        details: None,
    })?;

    let default_name = format!(
        "maplelink-backup-{}.json",
        chrono::Local::now().format("%Y%m%d")
    );
    let handle = rfd::AsyncFileDialog::new()
        .add_filter("JSON", &["json"])
        .set_title("Export MapleLink data")
        .set_file_name(&default_name)
        .save_file()
        .await;
    let Some(handle) = handle else {
        return Ok(false);
    };
    let path = handle.path().to_path_buf();

    tokio::fs::write(&path, contents)
        .await
        .map_err(|e| ErrorDto {
            code: "SYS_EXPORT_WRITE_FAILED".to_string(),
            message: format!("failed to write export file: {e}"),
            category: ErrorCategory::FileSystem,
            details: None,
        })?;
    tracing::info!(
        "exported {} accounts to {}",
        payload.accounts.len(),
        path.display()
    );
    Ok(true)
}

pub async fn open_import_dialog() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .add_filter("JSON", &["json"])
        .set_title("Import MapleLink data")
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().into_owned())
}

pub async fn import_data(
    path: String,
    passphrase: Option<String>,
    disposal: String,
    state: &AppState,
) -> Result<usize, ErrorDto> {
    let result = do_import(&path, passphrase.as_deref(), state).await;
    // Only dispose of the user's backup file when the import actually succeeded!
    if result.is_ok() {
        dispose_import_file(&path, &disposal).await;
    }
    result
}

async fn dispose_import_file(path: &str, disposal: &str) {
    match disposal {
        "recycle" => {
            let p = path.to_string();
            let res = tokio::task::spawn_blocking(move || trash::delete(&p)).await;
            if let Ok(Err(e)) = res {
                tracing::warn!("could not move import file {path} to recycle bin: {e}");
            }
        }
        "delete" => {
            if let Err(e) = tokio::fs::remove_file(path).await {
                tracing::warn!("could not delete import file {path}: {e}");
            }
        }
        _ => {}
    }
}

const MAX_IMPORT_FILE_BYTES: u64 = 10 * 1024 * 1024;

async fn do_import(
    path: &str,
    passphrase: Option<&str>,
    state: &AppState,
) -> Result<usize, ErrorDto> {
    let meta = tokio::fs::metadata(path).await.map_err(|e| ErrorDto {
        code: "SYS_IMPORT_READ_FAILED".to_string(),
        message: format!("failed to inspect backup file: {e}"),
        category: ErrorCategory::FileSystem,
        details: None,
    })?;
    if meta.len() > MAX_IMPORT_FILE_BYTES {
        return Err(ErrorDto {
            code: "SYS_IMPORT_TOO_LARGE".to_string(),
            message: format!(
                "backup file exceeds {} MiB limit",
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            ),
            category: ErrorCategory::Configuration,
            details: None,
        });
    }

    let contents = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| ErrorDto {
            code: "SYS_IMPORT_READ_FAILED".to_string(),
            message: format!("failed to read backup file: {e}"),
            category: ErrorCategory::FileSystem,
            details: None,
        })?;

    let payload =
        crate::services::data_transfer::parse_import(&contents, passphrase).map_err(|e| {
            let code = match e.as_str() {
                "PASSPHRASE_REQUIRED" => "IMPORT_PASSPHRASE_REQUIRED",
                "WRONG_PASSPHRASE" => "IMPORT_WRONG_PASSPHRASE",
                _ => "SYS_IMPORT_PARSE_FAILED",
            };
            ErrorDto {
                code: code.to_string(),
                message: e,
                category: ErrorCategory::Configuration,
                details: None,
            }
        })?;

    {
        let mut merged = state.saved_accounts.read().await.clone();
        for imported in &payload.accounts {
            merged.retain(|a| !(a.region == imported.region && a.account == imported.account));
            merged.push(imported.clone());
        }
        crate::services::account_storage::save_accounts(&state.accounts_path, &merged)
            .await
            .map_err(|e| ErrorDto {
                code: "SYS_IMPORT_SAVE_FAILED".to_string(),
                message: e,
                category: ErrorCategory::FileSystem,
                details: None,
            })?;
        *state.saved_accounts.write().await = merged;
    }

    {
        let mut merged_ov = state.display_overrides.read().await.clone();
        for (k, v) in &payload.display_overrides.names {
            merged_ov.names.insert(k.clone(), v.clone());
        }
        if !payload.display_overrides.order.is_empty() {
            merged_ov.order = payload.display_overrides.order.clone();
        }
        crate::services::account_storage::save_display_overrides(&state.overrides_path, &merged_ov)
            .await
            .map_err(|e| ErrorDto {
                code: "SYS_IMPORT_SAVE_FAILED".to_string(),
                message: e,
                category: ErrorCategory::FileSystem,
                details: None,
            })?;
        *state.display_overrides.write().await = merged_ov;
    }

    tracing::info!("imported {} accounts from {path}", payload.accounts.len());
    Ok(payload.accounts.len())
}

pub fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

pub fn get_platform_info() -> String {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let key = hklm
            .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
            .ok();

        let build: u32 = key
            .as_ref()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let win_ver = if build >= 22000 {
            "Windows 11"
        } else {
            "Windows 10"
        };
        let arch = if std::mem::size_of::<usize>() == 8 {
            "x64"
        } else {
            "x86"
        };
        format!("{win_ver} ({arch})")
    }
    #[cfg(not(target_os = "windows"))]
    {
        "Unknown".to_string()
    }
}

pub async fn detect_game_path(state: &AppState) -> Result<Option<String>, ErrorDto> {
    game_env_service::detect_game_path(state).await
}

pub fn open_external(url: &str) -> Result<(), ErrorDto> {
    crate::utils::shell_open::open_external_url(url).map_err(|e| ErrorDto {
        code: "SYS_OPEN_URL_FAILED".to_string(),
        message: e,
        category: ErrorCategory::Process,
        details: Some(url.to_string()),
    })
}

pub fn open_log_folder(rt: &AppRuntime) -> Result<(), ErrorDto> {
    crate::utils::shell_open::shell_open(&rt.dirs.log_dir.to_string_lossy()).map_err(|e| ErrorDto {
        code: "SYS_OPEN_FOLDER_FAILED".to_string(),
        message: format!("Failed to open folder: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })
}

pub fn open_data_folder(rt: &AppRuntime) -> Result<(), ErrorDto> {
    crate::utils::shell_open::shell_open(&rt.dirs.config_dir.to_string_lossy()).map_err(|e| {
        ErrorDto {
            code: "SYS_OPEN_FOLDER_FAILED".to_string(),
            message: format!("Failed to open folder: {e}"),
            category: ErrorCategory::Process,
            details: None,
        }
    })
}

pub fn toggle_debug_window(enable: bool, rt: &AppRuntime) {
    rt.emit(AppEvent::OpenDebugConsole(enable));
}

pub async fn open_gash_popup(session_id: String, rt: Arc<AppRuntime>) -> Result<(), ErrorDto> {
    web_popup_service::open_gash_popup(session_id, rt).await
}

pub async fn open_customer_service(
    session_id: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    web_popup_service::open_customer_service(session_id, rt).await
}

pub async fn open_auth_popup(
    session_id: String,
    url: String,
    title: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    web_popup_service::open_auth_popup(session_id, url, title, rt).await
}

pub async fn open_web_popup(
    url: String,
    title: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    web_popup_service::open_web_popup(url, title, rt).await
}

pub fn onboarding_is_seen(id: &str, rt: &AppRuntime) -> bool {
    crate::services::announcement_service::is_onboarding_seen(&rt.dirs.data_dir, id)
}

pub fn onboarding_mark_seen(id: &str, rt: &AppRuntime) -> Result<(), ErrorDto> {
    crate::services::announcement_service::mark_onboarding_seen(&rt.dirs.data_dir, id).map_err(
        |e| ErrorDto {
            code: "SYS_ONBOARDING_SAVE_FAILED".to_string(),
            message: e,
            category: ErrorCategory::FileSystem,
            details: None,
        },
    )
}

pub fn announcement_is_seen(id: &str, rt: &AppRuntime) -> bool {
    crate::services::announcement_service::is_seen(&rt.dirs.data_dir, id)
}

pub fn announcement_mark_seen(id: &str, rt: &AppRuntime) -> Result<(), ErrorDto> {
    crate::services::announcement_service::mark_seen(&rt.dirs.data_dir, id).map_err(|e| ErrorDto {
        code: "SYS_ANNOUNCEMENT_SAVE_FAILED".to_string(),
        message: e,
        category: ErrorCategory::FileSystem,
        details: None,
    })
}

pub async fn get_game_download_list(
) -> Result<Vec<crate::services::game_download::GameDownloadItem>, ErrorDto> {
    crate::services::game_download::fetch_download_list()
        .await
        .map_err(|e| ErrorDto {
            code: "SYS_DOWNLOAD_LIST_FAILED".to_string(),
            message: e,
            category: ErrorCategory::Network,
            details: None,
        })
}

pub async fn get_game_full_client_info(
    rt: &AppRuntime,
) -> Result<crate::services::game_download::FullClientInfo, ErrorDto> {
    crate::services::game_download::fetch_full_client_info(&rt.dirs.data_dir)
        .await
        .map_err(|e| ErrorDto {
            code: "SYS_FULL_CLIENT_INFO_FAILED".to_string(),
            message: e,
            category: ErrorCategory::Network,
            details: None,
        })
}

pub async fn save_game_full_client_torrent(rt: &AppRuntime) -> Result<bool, ErrorDto> {
    let (info, bytes) =
        crate::services::game_download::fetch_full_client_torrent(&rt.dirs.data_dir)
            .await
            .map_err(|e| ErrorDto {
                code: "SYS_FULL_CLIENT_TORRENT_FAILED".to_string(),
                message: e,
                category: ErrorCategory::Network,
                details: None,
            })?;

    let default_name = format!("MapleStory_{}.torrent", info.version);
    let handle = rfd::AsyncFileDialog::new()
        .add_filter("Torrent", &["torrent"])
        .set_title("Save full-client torrent")
        .set_file_name(&default_name)
        .save_file()
        .await;
    let Some(handle) = handle else {
        return Ok(false);
    };
    let path = handle.path().to_path_buf();

    tokio::fs::write(&path, bytes).await.map_err(|e| ErrorDto {
        code: "SYS_FULL_CLIENT_TORRENT_WRITE_FAILED".to_string(),
        message: format!("failed to write torrent file: {e}"),
        category: ErrorCategory::FileSystem,
        details: None,
    })?;
    Ok(true)
}

pub async fn cleanup_game_cache(state: &AppState) -> Result<String, ErrorDto> {
    game_env_service::cleanup_game_cache(state).await
}

pub async fn check_beanfun_rename(
    state: &AppState,
) -> Result<crate::services::exe_rename_service::BeanfunRenameCheck, ErrorDto> {
    let dismissed = state.config.read().await.beanfun_rename_dismissed;
    Ok(crate::services::exe_rename_service::check(&state.http_client, dismissed).await)
}

pub async fn apply_beanfun_rename(rt: &AppRuntime) -> Result<(), ErrorDto> {
    // Only wipe/teardown after verifying we aren't already named Beanfun.exe and no collision exists.
    if let Ok(cur) = std::env::current_exe() {
        let same = cur
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("Beanfun.exe"));
        if !same {
            if let Some(dir) = cur.parent() {
                if dir.join("Beanfun.exe").exists() {
                    return Err(ErrorDto {
                        code: "SYS_RENAME_FAILED".to_string(),
                        message: "Beanfun.exe already exists in the application directory"
                            .to_string(),
                        category: ErrorCategory::Process,
                        details: None,
                    });
                }
            }
        }
    }
    rt.prepare_quit_async().await;
    crate::services::exe_rename_service::rename_to_beanfun_and_relaunch().map_err(|e| {
        ErrorDto {
            code: "SYS_RENAME_FAILED".to_string(),
            message: e,
            category: ErrorCategory::Process,
            details: None,
        }
    })?;
    std::process::exit(0);
}

#[cfg(test)]
mod window_placement_tests {
    use super::clamp_into;

    const AREA_POS: (i32, i32) = (0, 0);
    const AREA: (u32, u32) = (1920, 1040);

    #[test]
    fn a_window_already_inside_is_left_where_it_is() {
        assert_eq!(clamp_into((100, 80), (350, 620), AREA_POS, AREA), None);
        assert_eq!(clamp_into((1570, 420), (350, 620), AREA_POS, AREA), None);
    }

    #[test]
    fn growing_near_an_edge_slides_the_window_back_on() {
        assert_eq!(
            clamp_into((1570, 200), (640, 780), AREA_POS, AREA),
            Some((1280, 200))
        );
        assert_eq!(
            clamp_into((100, 900), (640, 780), AREA_POS, AREA),
            Some((100, 260))
        );
    }

    #[test]
    fn a_window_pushed_off_the_near_edge_comes_back_too() {
        assert_eq!(
            clamp_into((-200, -50), (350, 620), AREA_POS, AREA),
            Some((0, 0))
        );
    }

    #[test]
    fn a_window_larger_than_the_screen_is_pinned_to_the_corner() {
        assert_eq!(
            clamp_into((40, 40), (2400, 1300), AREA_POS, AREA),
            Some((0, 0))
        );
    }

    #[test]
    fn a_second_monitor_is_clamped_to_its_own_bounds_not_the_origin() {
        let right_of_primary = (1920, 0);
        let area = (1920, 1040);
        assert_eq!(
            clamp_into((3600, 100), (640, 780), right_of_primary, area),
            Some((3200, 100))
        );
        assert_eq!(
            clamp_into((2000, 100), (640, 780), right_of_primary, area),
            None
        );
    }
}
