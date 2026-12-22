//! Café / shared-PC mode: wipe all local user data when the app closes.
//!
//! When `cafe_mode` is on, closing MapleLink erases everything it stored on the
//! machine so the next person starts from nothing: saved credentials, display
//! overrides, config, prefs, handoff/launch files, logs, clipboard, Bitwarden
//! passkey profile/extensions, and WebView2 login sessions.
//!
//! Files that stay locked until child processes exit (`EBWebView`, `passkey-profile`,
//! `extensions`, and fallback `logs`) are handed to a small detached helper whose
//! PowerShell script is a compile-time constant reading target paths solely from
//! environment variables (zero command-string interpolation).

use std::path::{Path, PathBuf};

use crate::models::app_state::AppState;

/// Static PowerShell script used for post-exit cleanup. Never interpolates paths
/// into `-Command`; reads PID and paths strictly from child environment variables
/// so ASCII apostrophes, Unicode smart quotes (U+2018..U+201B), and `$` cannot
/// break out of string literals.
#[cfg(any(target_os = "windows", test))]
const STATIC_WIPE_SCRIPT: &str = r#"
$pidVal = 0;
if ([int]::TryParse($env:MAPLELINK_WIPE_PID, [ref]$pidVal) -and $pidVal -gt 0) {
    Wait-Process -Id $pidVal -ErrorAction SilentlyContinue;
}
Start-Sleep -Milliseconds 800;
$count = 0;
[void][int]::TryParse($env:MAPLELINK_WIPE_COUNT, [ref]$count);
for ($i = 0; $i -lt $count; $i++) {
    $p = [System.Environment]::GetEnvironmentVariable("MAPLELINK_WIPE_$i");
    if ($p) {
        Remove-Item -LiteralPath $p -Recurse -Force -ErrorAction SilentlyContinue;
    }
}
"#;

/// Erase all local user data for café mode. Call after `log_service::shutdown_logging()`
/// so `maplelink.log` can be removed immediately, with a post-exit fallback for
/// WebView2 / extension / log directories.
pub fn wipe_local_data(log_dir: &Path, data_dir: &Path, game_path: &str, state: &AppState) {
    // 1. Clear Windows clipboard immediately so copied OTPs / account IDs cannot be pasted.
    let _ = crate::utils::clipboard::clear();

    // 2. Credential store (DPAPI .dat/.key + legacy .json), display overrides,
    //    config, prefs, and web-launch / GGM handoff files.
    //    Deliberately NOT `announcement.json` (contains only non-sensitive seen IDs).
    let mut files: Vec<PathBuf> = vec![
        state.accounts_path.with_extension("dat"),
        state.accounts_path.with_extension("key"),
        state.accounts_path.clone(),
        state.overrides_path.with_extension("dat"),
        state.overrides_path.with_extension("key"),
        state.overrides_path.clone(),
        state.config_path.clone(),
        data_dir.join("prefs.json"),
        std::env::temp_dir().join("maplelink_launch.ini"),
    ];

    if let Some(game_dir) = Path::new(game_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        files.push(game_dir.join("maplelink_launch.ini"));
    }
    if let Some(local_app) = log_dir.parent() {
        files.push(local_app.join("ggm_handoff"));
        files.push(local_app.join("ggm_pending"));
    }

    for f in &files {
        let _ = std::fs::remove_file(f);
    }

    // 3. Flush & close log file handle first, then delete `log_dir` immediately.
    crate::services::log_service::shutdown_logging();
    let _ = std::fs::remove_dir_all(log_dir);

    // 4. WebView2 profiles (`EBWebView`, `passkey-profile`), unpacked extensions,
    //    incognito temp dirs, and fallback `log_dir` — deferred until process exit.
    let mut deferred: Vec<PathBuf> = vec![
        data_dir.join("EBWebView"),
        data_dir.join("passkey-profile"),
        data_dir.join("extensions"),
        log_dir.to_path_buf(),
        std::env::temp_dir()
            .join("MapleLink")
            .join("gamepass-incognito"),
        std::env::temp_dir()
            .join("MapleLink")
            .join("recaptcha-incognito"),
    ];
    if let Some(local_app) = log_dir.parent() {
        deferred.push(local_app.join("EBWebView"));
    }

    schedule_deferred_wipe(&deferred);
}

/// Spawn a detached helper that waits for THIS process to exit, then deletes the
/// locked WebView2 / extension / log folders using a constant script + env vars.
#[cfg(target_os = "windows")]
fn schedule_deferred_wipe(targets: &[PathBuf]) {
    use std::os::windows::process::CommandExt;

    if targets.is_empty() {
        return;
    }

    let ps = crate::utils::shell_open::windows_system_exe(r"WindowsPowerShell\v1.0\powershell.exe");
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    let mut cmd = std::process::Command::new(&ps);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-Command",
        STATIC_WIPE_SCRIPT,
    ])
    .env("MAPLELINK_WIPE_PID", std::process::id().to_string())
    .env("MAPLELINK_WIPE_COUNT", targets.len().to_string())
    .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);

    for (i, target) in targets.iter().enumerate() {
        cmd.env(format!("MAPLELINK_WIPE_{i}"), target.as_os_str());
    }

    let _ = cmd.spawn();
}

#[cfg(not(target_os = "windows"))]
fn schedule_deferred_wipe(_targets: &[PathBuf]) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_wipe_script_never_interpolates_paths() {
        // Static script uses env vars + -LiteralPath so neither ASCII quotes nor
        // Unicode smart quotes (U+2018..U+201B) can ever inject PowerShell code.
        assert!(STATIC_WIPE_SCRIPT.contains("MAPLELINK_WIPE_PID"));
        assert!(STATIC_WIPE_SCRIPT.contains("MAPLELINK_WIPE_COUNT"));
        assert!(STATIC_WIPE_SCRIPT.contains("Remove-Item -LiteralPath $p -Recurse -Force"));
        assert!(!STATIC_WIPE_SCRIPT.contains('\''));
    }
}
