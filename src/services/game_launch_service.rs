//! Side effects for the game-launch flow: launching MapleStory via Locale
//! Remulator, and the post-launch watchers (kill the auto-updater `Patcher.exe`,
//! auto-close the "Play" startup window, detect client/server version).
//!
//! Extracted from `commands/launcher.rs` so the command layer stays thin and all
//! process/window/network side effects live in `services/` (Clean Architecture).

use crate::core::error::ProcessError;
use crate::core::game_launcher;
use crate::models::game_account::GameCredentials;
use crate::models::session::Region;
use crate::services::lr_service;

/// Poll for the game's auto-updater `Patcher.exe` in `game_dir` and kill it as
/// soon as it appears (blocks the game's forced update). When killed, emit a
/// `patcher-killed` event with the detected client + server versions.
pub async fn kill_patcher_loop(
    game_dir: &str,
    runtime: std::sync::Arc<crate::runtime::AppRuntime>,
) {
    #[cfg(target_os = "windows")]
    {
        let patcher_path = std::path::Path::new(game_dir)
            .join("Patcher.exe")
            .to_string_lossy()
            .to_lowercase();

        let patcher_path_clone = patcher_path.clone();

        // Poll for up to 30 seconds (300 × 100ms)
        for _ in 0..300 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;

            let path_for_check = patcher_path_clone.clone();
            let found = tokio::task::spawn_blocking(move || find_and_kill_patcher(&path_for_check))
                .await
                .unwrap_or(false);

            if found {
                let game_exe = std::path::Path::new(game_dir).join("MapleStory.exe");
                let client_version = get_exe_version(&game_exe);
                let server_version = get_server_version().await;
                runtime.emit(crate::runtime::AppEvent::PatcherKilled {
                    client_version,
                    server_version,
                });
                return;
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = game_dir;
        let _ = runtime;
    }
}

/// Get the product version string from a Windows PE executable.
/// Returns something like "1.2.437.1" or empty string on failure.
fn get_exe_version(path: &std::path::Path) -> String {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let size = windows_sys::Win32::Storage::FileSystem::GetFileVersionInfoSizeW(
                wide.as_ptr(),
                std::ptr::null_mut(),
            );
            if size == 0 {
                return String::new();
            }
            let mut buf = vec![0u8; size as usize];
            if windows_sys::Win32::Storage::FileSystem::GetFileVersionInfoW(
                wide.as_ptr(),
                0,
                size,
                buf.as_mut_ptr() as *mut _,
            ) == 0
            {
                return String::new();
            }
            let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut len: u32 = 0;
            let sub: Vec<u16> = OsStr::new("\\")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if windows_sys::Win32::Storage::FileSystem::VerQueryValueW(
                buf.as_ptr() as *const _,
                sub.as_ptr(),
                &mut ptr,
                &mut len,
            ) == 0
                || ptr.is_null()
                || (len as usize)
                    < std::mem::size_of::<windows_sys::Win32::Storage::FileSystem::VS_FIXEDFILEINFO>(
                    )
            {
                return String::new();
            }
            let info = &*(ptr as *const windows_sys::Win32::Storage::FileSystem::VS_FIXEDFILEINFO);
            let major = info.dwProductVersionMS & 0xFFFF; // ProductMinorPart
            let minor = (info.dwProductVersionLS >> 16) & 0xFFFF; // FileBuildPart
            format!("{major}.{minor}")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        String::new()
    }
}

/// Get MapleStory server version by connecting to the login server.
/// Reads the handshake packet: skip 2 bytes, read u16 major, read maple string minor.
async fn get_server_version() -> String {
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpStream;

    let result: Result<String, Box<dyn std::error::Error + Send + Sync>> = async {
        let mut stream = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            TcpStream::connect("tw.login.maplestory.beanfun.com:8484"),
        )
        .await??;

        let mut buf = [0u8; 256];
        let n = tokio::time::timeout(std::time::Duration::from_secs(3), stream.read(&mut buf))
            .await??;

        if n < 6 {
            return Ok(String::new());
        }

        // Handshake: [u16 packet_len] [u16 major_version] [u16 str_len] [str minor] ...
        let major = u16::from_le_bytes([buf[2], buf[3]]);
        let str_len = u16::from_le_bytes([buf[4], buf[5]]) as usize;
        let minor = if n >= 6 + str_len {
            String::from_utf8_lossy(&buf[6..6 + str_len]).to_string()
        } else {
            String::new()
        };

        let minor_clean = minor.split(':').next().unwrap_or("").to_string();
        if minor_clean.is_empty() {
            Ok(format!("{major}"))
        } else {
            Ok(format!("{major}.{minor_clean}"))
        }
    }
    .await;

    match result {
        Ok(v) => {
            tracing::info!("MapleStory server version: {v}");
            v
        }
        Err(e) => {
            tracing::warn!("failed to get server version: {e}");
            String::new()
        }
    }
}

/// Walk the Toolhelp32 process snapshot, handing each `(exe_name_lower, pid)` to
/// `visit`; stop early when it returns `true`.
#[cfg(target_os = "windows")]
fn for_each_process(mut visit: impl FnMut(&str, u32) -> bool) {
    use std::ffi::OsString;
    use std::mem;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }

        let mut entry: PROCESSENTRY32W = mem::zeroed();
        entry.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .to_lowercase();

                if visit(&exe_name, entry.th32ProcessID) {
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }
}

/// Find Patcher.exe among the running processes and kill it if its executable
/// path matches the expected game directory.
///
/// Returns `true` if the patcher was found and killed.
#[cfg(target_os = "windows")]
fn find_and_kill_patcher(expected_path_lower: &str) -> bool {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    let mut killed = false;
    for_each_process(|exe_name, pid| {
        if exe_name != "patcher.exe" {
            return false;
        }
        unsafe {
            // Open the process to query its full path
            let proc_handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                0, // bInheritHandle = FALSE
                pid,
            );
            if proc_handle.is_null() {
                return false;
            }

            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            if QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &mut size) != 0 {
                let full_path = OsString::from_wide(&buf[..size as usize])
                    .to_string_lossy()
                    .to_lowercase();
                if full_path == *expected_path_lower {
                    TerminateProcess(proc_handle, 1);
                    tracing::info!("killed Patcher.exe (PID {pid})");
                    killed = true;
                }
            }
            CloseHandle(proc_handle);
        }
        killed
    });
    killed
}

/// Normalise a Windows path string for case-insensitive comparison.
/// Strips the verbatim `\\?\` prefix, converts `/` to `\`, lowercases, and trims trailing `\`.
fn normalize_windows_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn paths_match(a: &std::path::Path, b: &std::path::Path) -> bool {
    let na = normalize_windows_path(a);
    let nb = normalize_windows_path(b);
    !na.is_empty() && na == nb
}

/// Pure path check identifying MapleLink's own disguised `MapleStory.exe` VPN
/// helpers (`%TEMP%\MapleLink-VPN-*\MapleStory.exe`, `%TEMP%\MapleLink-*\MapleStory.exe`,
/// any temporary copy inside `%TEMP%`, or MapleLink itself).
fn is_helper_image_path(
    image_path: &std::path::Path,
    current_exe: Option<&std::path::Path>,
    temp_dir: Option<&std::path::Path>,
) -> bool {
    if let Some(cur) = current_exe {
        if paths_match(image_path, cur) {
            return true;
        }
    }

    let norm = normalize_windows_path(image_path);

    if let Some(tmp) = temp_dir {
        let tmp_norm = normalize_windows_path(tmp);
        if !tmp_norm.is_empty()
            && norm.starts_with(&tmp_norm)
            && norm.as_bytes().get(tmp_norm.len()) == Some(&b'\\')
        {
            return true;
        }
    }

    // Fallback for 8.3 short paths or alternate TEMP directories:
    // match `<...>\temp\maplelink-*\...` or `<...>\tmp\maplelink-*\...`.
    if let Some(parent) = image_path.parent() {
        let parent_name = parent
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if parent_name.starts_with("maplelink-") {
            if let Some(grandparent) = parent.parent() {
                let gp_norm = normalize_windows_path(grandparent);
                if gp_norm.ends_with(r"\temp") || gp_norm.ends_with(r"\tmp") {
                    return true;
                }
            }
        }
    }

    false
}

/// Whether a PE VersionInfo string (`OriginalFilename`, `ProductName`, or
/// `InternalName`) identifies a MapleLink binary.
fn is_maplelink_version_value(val: &str) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    lower == "maplelink" || lower == "maplelink.exe"
}

#[cfg(target_os = "windows")]
enum ProcessImageQuery {
    Path(std::path::PathBuf),
    Protected,
    Exited,
    Unknown,
}

#[cfg(target_os = "windows")]
fn query_process_image_path(pid: u32) -> ProcessImageQuery {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return match GetLastError() {
                ERROR_ACCESS_DENIED => ProcessImageQuery::Protected,
                ERROR_INVALID_PARAMETER => ProcessImageQuery::Exited,
                _ => ProcessImageQuery::Unknown,
            };
        }

        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);

        if ok != 0 && size > 0 {
            let path = OsString::from_wide(&buf[..size as usize]);
            ProcessImageQuery::Path(std::path::PathBuf::from(path))
        } else {
            ProcessImageQuery::Unknown
        }
    }
}

/// Inspect a Windows executable's PE VersionInfo strings to detect any copy of
/// `MapleLink.exe` that was renamed to `MapleStory.exe` (even outside `%TEMP%`
/// or spawned by another MapleLink instance).
#[cfg(target_os = "windows")]
fn is_maplelink_binary(path: &std::path::Path) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    fn to_wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let wide_path = to_wide(path.as_os_str());
    unsafe {
        let size = GetFileVersionInfoSizeW(wide_path.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return false;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide_path.as_ptr(), 0, size, buf.as_mut_ptr().cast()) == 0 {
            return false;
        }

        let mut translations: Vec<(u16, u16)> = Vec::new();
        let trans_sub = to_wide(OsStr::new(r"\VarFileInfo\Translation"));
        let mut trans_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut trans_len: u32 = 0;
        if VerQueryValueW(
            buf.as_ptr().cast(),
            trans_sub.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        ) != 0
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let count = (trans_len as usize) / 4;
            let pairs = std::slice::from_raw_parts(trans_ptr as *const [u16; 2], count);
            for &[lang, cp] in pairs {
                translations.push((lang, cp));
            }
        }
        if translations.is_empty() {
            translations.push((0x0409, 0x04B0));
            translations.push((0x0000, 0x04B0));
        }

        for (lang, cp) in translations {
            for field in ["OriginalFilename", "ProductName", "InternalName"] {
                let query = format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{field}");
                let wide_query = to_wide(OsStr::new(&query));
                let mut val_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                let mut val_len: u32 = 0;
                if VerQueryValueW(
                    buf.as_ptr().cast(),
                    wide_query.as_ptr(),
                    &mut val_ptr,
                    &mut val_len,
                ) != 0
                    && !val_ptr.is_null()
                    && val_len > 0
                {
                    let slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                    let text = String::from_utf16_lossy(&slice[..end]);
                    if is_maplelink_version_value(&text) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Returns `true` if `pid` must NEVER be treated as a running MapleStory game
/// client — covering MapleLink itself, registered `--vpn-proxy` / `--client-vpn`
/// helpers, any helper inside `%TEMP%\MapleLink-*` (even across spawn/teardown
/// races, crashes, or separate `--web-launch` processes), and any renamed copy
/// of MapleLink detected via PE VersionInfo.
#[cfg(target_os = "windows")]
pub fn is_excluded_game_pid(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return true;
    }
    if crate::services::local_proxy::is_helper_pid(pid) {
        return true;
    }

    match query_process_image_path(pid) {
        ProcessImageQuery::Path(image_path) => {
            let current_exe = std::env::current_exe()
                .ok()
                .map(|p| std::fs::canonicalize(&p).unwrap_or(p));
            let temp_dir = {
                let raw = std::env::temp_dir();
                std::fs::canonicalize(&raw).unwrap_or(raw)
            };
            let canonical_image =
                std::fs::canonicalize(&image_path).unwrap_or_else(|_| image_path.clone());
            if is_helper_image_path(&canonical_image, current_exe.as_deref(), Some(&temp_dir))
                || is_helper_image_path(&image_path, current_exe.as_deref(), Some(&temp_dir))
            {
                return true;
            }
            is_maplelink_binary(&image_path)
        }
        // Process already exited mid-scan.
        ProcessImageQuery::Exited => true,
        // Real MapleStory protected by anti-cheat (e.g. BlackCipher) may deny
        // OpenProcess; never falsely exclude it.
        ProcessImageQuery::Protected | ProcessImageQuery::Unknown => false,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_excluded_game_pid(pid: u32) -> bool {
    pid == 0 || pid == std::process::id() || crate::services::local_proxy::is_helper_pid(pid)
}

#[cfg(target_os = "windows")]
fn find_game_pid_by_name(name: &str, preferred_path: Option<&std::path::Path>) -> Option<u32> {
    let name_lower = name.to_lowercase();
    let preferred_canonical =
        preferred_path.map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));

    let mut fallback = None;
    let mut exact = None;

    for_each_process(|exe_name, pid| {
        if exe_name != name_lower || is_excluded_game_pid(pid) {
            return false;
        }
        if let Some(ref pref) = preferred_canonical {
            if let ProcessImageQuery::Path(img) = query_process_image_path(pid) {
                let img_canon = std::fs::canonicalize(&img).unwrap_or(img);
                if paths_match(&img_canon, pref) {
                    exact = Some(pid);
                    return true;
                }
            }
        } else {
            exact = Some(pid);
            return true;
        }
        if fallback.is_none() {
            fallback = Some(pid);
        }
        false
    });

    exact.or(fallback)
}

/// Find a running process by executable name and return its PID.
///
/// Enumerates processes in-process (no console popups). Returns the first
/// matching non-helper PID, or `None` if not found.
#[cfg(target_os = "windows")]
pub fn find_process_pid_by_name(name: &str) -> Option<u32> {
    find_game_pid_by_name(name, None)
}

#[cfg(not(target_os = "windows"))]
pub fn find_process_pid_by_name(_name: &str) -> Option<u32> {
    None
}

/// Find a running MapleStory process PID by checking the configured executable
/// filename (if any) and falling back to `MapleStory.exe`.
///
/// Automatically excludes MapleLink itself and MapleLink's disguised
/// `MapleStory.exe` VPN/accelerator helpers (`--vpn-proxy` / `--client-vpn`).
pub fn find_running_game_pid(configured_game_path: &str) -> Option<u32> {
    let trimmed = configured_game_path.trim();
    let configured_path = (!trimmed.is_empty()).then(|| std::path::Path::new(trimmed));
    if let Some(path) = configured_path {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if !name.is_empty() && !name.eq_ignore_ascii_case("MapleStory.exe") {
                #[cfg(target_os = "windows")]
                if let Some(pid) = find_game_pid_by_name(name, Some(path)) {
                    return Some(pid);
                }
                #[cfg(not(target_os = "windows"))]
                if let Some(pid) = find_process_pid_by_name(name) {
                    return Some(pid);
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        find_game_pid_by_name("MapleStory.exe", configured_path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        find_process_pid_by_name("MapleStory.exe")
    }
}

/// Auto-close MapleStory's "Play" startup window (StartUpDlgClass).
///
/// The game shows a launcher window with a Play button before the actual
/// game client starts. This polls every 100ms for up to 60 seconds and
/// sends WM_CLOSE to dismiss it automatically.
/// Matches the original C# Beanfun `checkPlayPage_Tick` / `skipPlayWnd`.
pub async fn skip_play_window_loop() {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

        const WM_CLOSE: u32 = 0x0010;

        fn to_wide(s: &str) -> Vec<u16> {
            OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        }

        let class_name = to_wide("StartUpDlgClass");
        let window_title = to_wide("MapleStory");

        // Poll for up to 60 seconds (600 × 100ms)
        for _ in 0..600 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;

            let hwnd = unsafe { FindWindowW(class_name.as_ptr(), window_title.as_ptr()) };
            if !hwnd.is_null() {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                tracing::info!("auto-closed MapleStory StartUpDlg (Play window)");
                return;
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        // no-op
    }
}

/// Launch the game directly with MapleLE (`maple_le.dll`) injected into the
/// suspended game process (zero intermediate `LRProc.exe` process).
///
/// TW non-traditional mode passes server/port/account/otp args.
pub async fn launch_with_lr(
    app_data_dir: std::path::PathBuf,
    fallback_root: String,
    launch_cmd: &game_launcher::LaunchCommand,
    traditional_login: bool,
    _region: &Region,
    credentials: &GameCredentials,
) -> Result<u32, ProcessError> {
    lr_service::check_launch_runtime(std::path::Path::new(&launch_cmd.executable))?;
    let hook_dll = lr_service::ensure_lr_files(app_data_dir, fallback_root).await?;

    let use_cmd_args =
        !traditional_login && !credentials.account_id.is_empty() && !credentials.otp.is_empty();

    let raw_args = if use_cmd_args {
        let template = credentials
            .command_line_template
            .as_deref()
            .unwrap_or("tw.login.maplestory.beanfun.com 8484 BeanFun %s %s");
        Some(
            template
                .replacen("%s", &credentials.account_id, 1)
                .replacen("%s", &credentials.otp, 1),
        )
    } else {
        None
    };

    tracing::info!(
        hook_dll = %hook_dll.display(),
        game = %launch_cmd.executable,
        traditional_login,
        "launching game via MapleLE direct DLL injection"
    );

    let exe = launch_cmd.executable.clone();
    let cwd = launch_cmd.working_dir.clone();
    tokio::task::spawn_blocking(move || {
        lr_service::spawn_with_locale_hook(&exe, raw_args.as_deref(), &cwd, &hook_dll, true)
    })
    .await
    .map_err(|e| ProcessError::SpawnFailed {
        path: launch_cmd.executable.clone(),
        reason: format!("MapleLE launch task failed: {e}"),
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn excludes_vpn_proxy_and_client_vpn_helper_paths() {
        let cur = Path::new(r"C:\Apps\MapleLink\MapleLink.exe");
        let tmp = Path::new(r"C:\Users\william\AppData\Local\Temp");

        assert!(is_helper_image_path(
            Path::new(r"C:\Users\william\AppData\Local\Temp\MapleLink-VPN-a1b2c3\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        assert!(is_helper_image_path(
            Path::new(
                r"C:\Users\william\AppData\Local\Temp\MapleLink-VPN-Client-xyz\MapleStory.exe"
            ),
            Some(cur),
            Some(tmp),
        ));
        assert!(is_helper_image_path(
            Path::new(r"C:\Users\william\AppData\Local\Temp\MapleLink-legacy\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        // Verbatim \\?\ path prefix
        assert!(is_helper_image_path(
            Path::new(r"\\?\C:\Users\william\AppData\Local\Temp\MapleLink-VPN-abc\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        // 8.3 short-path mismatch against long temp_dir
        assert!(is_helper_image_path(
            Path::new(r"C:\Users\WILLIA~1\AppData\Local\Temp\MapleLink-VPN-abc\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        // Renamed MapleLink itself
        assert!(is_helper_image_path(
            Path::new(r"c:/apps/maplelink/maplelink.exe"),
            Some(cur),
            Some(tmp),
        ));
    }

    #[test]
    fn does_not_exclude_real_game_install_paths() {
        let cur = Path::new(r"C:\Apps\MapleLink\MapleLink.exe");
        let tmp = Path::new(r"C:\Users\william\AppData\Local\Temp");

        assert!(!is_helper_image_path(
            Path::new(r"C:\Nexon\MapleStory\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        assert!(!is_helper_image_path(
            Path::new(r"D:\Games\MapleStory\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
        // Prefix boundary: `TempGames` is NOT inside `Temp`.
        assert!(!is_helper_image_path(
            Path::new(r"C:\Users\william\AppData\Local\TempGames\MapleStory.exe"),
            Some(cur),
            Some(tmp),
        ));
    }

    #[test]
    fn detects_maplelink_version_info_strings() {
        assert!(is_maplelink_version_value("maplelink"));
        assert!(is_maplelink_version_value("MapleLink"));
        assert!(is_maplelink_version_value("maplelink.exe"));
        assert!(is_maplelink_version_value("  MapleLink.EXE  "));
        assert!(!is_maplelink_version_value("MapleStory"));
        assert!(!is_maplelink_version_value("MapleStory.exe"));
        assert!(!is_maplelink_version_value(""));
    }

    #[test]
    fn paths_match_handles_case_slashes_and_verbatim_prefix() {
        assert!(paths_match(
            Path::new(r"\\?\C:\Games\MapleStory\MapleStory.exe"),
            Path::new("c:/games/maplestory/maplestory.exe"),
        ));
        assert!(!paths_match(
            Path::new(r"C:\Games\MapleStory\MapleStory.exe"),
            Path::new(r"D:\Games\MapleStory\MapleStory.exe"),
        ));
    }

    #[test]
    fn excludes_zero_self_and_registered_helper_pid() {
        assert!(is_excluded_game_pid(0));
        assert!(is_excluded_game_pid(std::process::id()));

        let fake_pid = u32::MAX - 42;
        crate::services::local_proxy::register_helper_pid(fake_pid);
        assert!(is_excluded_game_pid(fake_pid));
        crate::services::local_proxy::unregister_helper_pid(fake_pid);
    }
}
