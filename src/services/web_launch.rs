//! Web-login game-launch interception (Windows only).
//!
//! Lets users who can only log in through beanfun's website still launch the
//! game — with auto-paste — through MapleLink. See [`crate::core::game_intercept`]
//! for the command-line format. This module owns the registry (opt-in) toggle
//! and the headless execution path that runs when beanfun invokes us as the
//! "game".

use crate::core::{config_parser, game_intercept::InterceptCreds};
use crate::models::config::AppConfig;
use crate::services::{game_env_service, lr_service};

/// Registry location beanfun reads to find the game launcher.
#[cfg(target_os = "windows")]
pub(super) const GAMANIA_SUBKEY: &str = r"SOFTWARE\Gamania\MapleStory";
#[cfg(target_os = "windows")]
pub(super) const PATH_VALUE: &str = "PATH";
/// Where we stash beanfun's original PATH so unregister can restore it.
#[cfg(target_os = "windows")]
pub(super) const BACKUP_VALUE: &str = "PATH_MapleLinkBackup";

/// Filename written next to the game (read by external scripts) holding the
/// intercepted account + OTP — only used when invoked directly (not via .bat).
const CREDS_FILENAME: &str = "maplelink_launch.ini";

/// Helper batch file written INTO the game folder. beanfun's launcher only
/// reliably runs a script sitting in the game folder (a plain exe elsewhere is
/// ignored — this matches the community `.bat`), so we drop this there and point
/// the registry at it. It echoes the account/OTP to a console (script- and
/// human-readable) and hands off to MapleLink for the game launch + auto-paste.
#[cfg(target_os = "windows")]
const HELPER_BAT: &str = "maplelink_web_launch.bat";

/// Absolute path of the helper `.bat` inside the resolved game folder.
#[cfg(target_os = "windows")]
fn helper_bat_path() -> Option<std::path::PathBuf> {
    let game_path = load_game_path()?;
    std::path::Path::new(&game_path)
        .parent()
        .map(|dir| dir.join(HELPER_BAT))
}

// ---------------------------------------------------------------------------
// Registry toggle (opt-in)
// ---------------------------------------------------------------------------

/// Write the helper `.bat` into the game folder and point
/// `HKCU\SOFTWARE\Gamania\MapleStory\PATH` at it, so beanfun web launches route
/// through us. Beanfun's original value is backed up once.
#[cfg(target_os = "windows")]
pub fn register() -> std::io::Result<()> {
    use winreg::enums::*;
    use winreg::RegKey;

    let bat = helper_bat_path().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "game path not set — set the game path first",
        )
    })?;
    // Prefer the 8.3 alias: a pure-ASCII path is immune to however cmd.exe
    // decodes the file. On a Chinese Windows there often isn't one, so the
    // encoding below has to carry it instead.
    let exe_path = std::env::current_exe()?;
    let exe = crate::utils::ascii_path::ascii_safe_str(&exe_path);

    // beanfun passes: <server> <port> BeanFun <account> <otp> → %4/%5. We echo
    // those (console, for scripts) and forward everything to MapleLink, tagged
    // with --web-launch so it launches the game + auto-pastes without its own
    // popup.
    let script = format!(
        "@echo off\r\n\
         start \"\" \"{exe}\" --web-launch %*\r\n\
         echo ===Account===\r\n\
         echo %4\r\n\
         echo ===Password===\r\n\
         echo %5\r\n\
         echo.\r\n\
         echo MapleLink is launching the game...\r\n\
         pause>nul\r\n"
    );
    std::fs::write(&bat, helper_bat_bytes(&script)?)?;
    let bat_str = bat.to_string_lossy().into_owned();

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(GAMANIA_SUBKEY)?;
    if let Ok(current) = key.get_value::<String, _>(PATH_VALUE) {
        if !current.eq_ignore_ascii_case(&bat_str)
            && key.get_value::<String, _>(BACKUP_VALUE).is_err()
        {
            key.set_value(BACKUP_VALUE, &current)?;
        }
    }
    key.set_value(PATH_VALUE, &bat_str)?;
    tracing::info!("web-launch interception registered: {bat_str}");
    Ok(())
}

/// Encode the helper script the way `cmd.exe` will read it back.
///
/// A `.bat` is not a UTF-8 file: cmd decodes it byte-by-byte in the console's
/// code page, so writing `start "" "C:\Users\小明\...\maplelink.exe"` as UTF-8
/// hands `start` a mangled path and the web launch quietly does nothing. Almost
/// every script here is pure ASCII and encodes identically either way; this only
/// bites when MapleLink is installed per-user under a non-ASCII profile name and
/// the volume has no 8.3 alias to fall back on.
///
/// Refuses rather than writes a script that cannot work, so the caller reports a
/// failed registration instead of a helper that silently never launches.
#[cfg(target_os = "windows")]
fn helper_bat_bytes(script: &str) -> std::io::Result<Vec<u8>> {
    crate::utils::ascii_path::oem_bytes(script).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "MapleLink's install path cannot be written to a .bat on this PC; \
             reinstall it to a folder with an English name",
        )
    })
}

/// Point the Gamania key straight at MapleLink, with no console helper in
/// between.
///
/// The opt-in web-launch toggle registers a `.bat` that echoes the account and
/// password and then waits on a keypress — useful when the user launched from
/// their browser and wants to see the pair. A launch MapleLink started itself
/// needs none of that, and the console window it leaves on screen is pure
/// noise, so this path registers the executable directly. beanfun appends the
/// same arguments either way, and `game_intercept` reads them the same.
#[cfg(target_os = "windows")]
pub fn register_direct() -> std::io::Result<()> {
    use winreg::enums::*;
    use winreg::RegKey;

    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(GAMANIA_SUBKEY)?;

    // Keep beanfun's own value, but never mistake one of ours for it.
    if let Ok(current) = key.get_value::<String, _>(PATH_VALUE) {
        let ours = current.eq_ignore_ascii_case(&exe)
            || current.to_ascii_lowercase().ends_with(HELPER_BAT);
        if !ours && key.get_value::<String, _>(BACKUP_VALUE).is_err() {
            key.set_value(BACKUP_VALUE, &current)?;
        }
    }
    key.set_value(PATH_VALUE, &exe)?;
    tracing::info!("web-launch interception registered directly: {exe}");
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn register_direct() -> std::io::Result<()> {
    Ok(())
}

/// Restore beanfun's original PATH (or remove ours), drop the backup, and
/// delete the helper `.bat`.
#[cfg(target_os = "windows")]
pub fn unregister() -> std::io::Result<()> {
    use winreg::enums::*;
    use winreg::RegKey;

    if let Some(bat) = helper_bat_path() {
        let _ = std::fs::remove_file(bat);
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(GAMANIA_SUBKEY, KEY_ALL_ACCESS) else {
        return Ok(());
    };
    if let Ok(backup) = key.get_value::<String, _>(BACKUP_VALUE) {
        key.set_value(PATH_VALUE, &backup)?;
        let _ = key.delete_value(BACKUP_VALUE);
    } else {
        let _ = key.delete_value(PATH_VALUE);
    }
    tracing::info!("web-launch interception unregistered");
    Ok(())
}

/// Whether `PATH` currently points at our helper `.bat`.
#[cfg(target_os = "windows")]
pub fn is_registered() -> bool {
    use winreg::enums::*;
    use winreg::RegKey;

    let Some(bat) = helper_bat_path() else {
        return false;
    };
    let bat_str = bat.to_string_lossy();

    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(GAMANIA_SUBKEY)
        .and_then(|k| k.get_value::<String, _>(PATH_VALUE))
        .map(|p| p.eq_ignore_ascii_case(&bat_str))
        .unwrap_or(false)
}

/// Every start of MapleLink begins with the interception off.
///
/// The switch used to outlive the app: a player who turned it on, closed
/// MapleLink and forgot found the official Start Game still routed through a
/// helper script, and the page, coming back, did not say why. Starting from
/// off means forgetting costs nothing — the normal launch is back — and the
/// page always shows the state it is really in.
///
/// Only a value that is ours is touched. `unregister` deletes `PATH` outright
/// when there is no backup, which on an install we never registered would take
/// out beanfun's own value, so anything else is left exactly as found. The
/// Gamania Games Manager path registers MapleLink directly for each launch it
/// needs, so it is put back too and re-registered when next used.
#[cfg(target_os = "windows")]
pub fn reset_on_startup() {
    use winreg::enums::*;
    use winreg::RegKey;

    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(GAMANIA_SUBKEY) else {
        return;
    };
    let current = key.get_value::<String, _>(PATH_VALUE).unwrap_or_default();
    let has_backup = key.get_value::<String, _>(BACKUP_VALUE).is_ok();
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ours = has_backup
        || current.to_ascii_lowercase().ends_with(HELPER_BAT)
        || (!exe.is_empty() && current.eq_ignore_ascii_case(&exe));
    if !ours {
        return;
    }
    match unregister() {
        Ok(()) => tracing::info!("web-launch interception turned off at startup (was {current})"),
        Err(e) => tracing::warn!("web-launch interception could not be turned off at startup: {e}"),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn reset_on_startup() {}

#[cfg(not(target_os = "windows"))]
pub fn register() -> std::io::Result<()> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn unregister() -> std::io::Result<()> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn is_registered() -> bool {
    false
}

// ---------------------------------------------------------------------------
// Self-check detection (for the web-launch tool UI)
// ---------------------------------------------------------------------------

/// Whether the Locale Remulator (`LRProc.exe`) has been extracted and is ready
/// to launch the game.
#[cfg(target_os = "windows")]
pub fn lr_ready() -> bool {
    web_app_data_dir()
        .and_then(|dir| {
            let config = load_web_config(&dir).unwrap_or_default();
            lr_service::find_lr_proc(&dir, &config.lr_fallback_dir)
        })
        .is_some()
}

/// Whether Gamania's official launcher (`GamaniaGameDownloader.exe`) is really
/// installed — resolved from the "gamania Games Manager" install location and
/// confirmed to exist on disk (see [`gamania_downloader_path`]).
#[cfg(target_os = "windows")]
pub fn gamania_installed() -> bool {
    gamania_downloader_path().is_some()
}

/// Resolve the on-disk path of Gamania's official launcher
/// (`GamaniaGameDownloader.exe`). Returns `Some` only when the exe actually
/// exists. Tries several signals so it's robust across installs:
///   1. `HKLM\SOFTWARE\gamaniaGamesManager\InstallPath` (the launcher's own key)
///   2. the "gamania Games Manager" Uninstall entry's `InstallLocation`
///   3. well-known Program Files paths
///   4. the legacy `gameplapp://` protocol handler (if any install registers it)
///
/// The downloader lives at `<install dir>\Downloader\GamaniaGameDownloader.exe`.
#[cfg(target_os = "windows")]
fn gamania_downloader_path() -> Option<std::path::PathBuf> {
    use winreg::enums::*;
    use winreg::RegKey;

    // The downloader sits under `<install dir>\Downloader\`.
    fn downloader_under(dir: &str) -> Option<std::path::PathBuf> {
        let dir = dir.trim().trim_end_matches(['\\', '/']);
        if dir.is_empty() {
            return None;
        }
        let p = std::path::Path::new(dir)
            .join("Downloader")
            .join("GamaniaGameDownloader.exe");
        p.exists().then_some(p)
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    // 1) The launcher's own key. Read both registry views so it resolves no
    //    matter our process bitness (the installer writes the 64-bit view).
    for flags in [KEY_READ | KEY_WOW64_64KEY, KEY_READ | KEY_WOW64_32KEY] {
        if let Ok(key) = hklm.open_subkey_with_flags(r"SOFTWARE\gamaniaGamesManager", flags) {
            if let Ok(install) = key.get_value::<String, _>("InstallPath") {
                if let Some(exe) = downloader_under(&install) {
                    return Some(exe);
                }
            }
        }
    }

    // 2) The "gamania Games Manager" Uninstall entry (Inno Setup GUID key).
    for base in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        if let Ok(uninstall) = hklm.open_subkey(base) {
            for sub in uninstall.enum_keys().flatten() {
                if let Ok(entry) = uninstall.open_subkey(&sub) {
                    let name = entry
                        .get_value::<String, _>("DisplayName")
                        .unwrap_or_default();
                    if name.eq_ignore_ascii_case("gamania Games Manager") {
                        if let Ok(loc) = entry.get_value::<String, _>("InstallLocation") {
                            if let Some(exe) = downloader_under(&loc) {
                                return Some(exe);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3) Well-known install directories.
    for env in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(pf) = std::env::var(env) {
            if let Some(exe) =
                downloader_under(&format!(r"{pf}\gamania Games\gamania Games Manager"))
            {
                return Some(exe);
            }
        }
    }

    // 4) Legacy fallback: the `gameplapp://` protocol handler, if registered.
    let candidates = [
        (
            HKEY_CURRENT_USER,
            r"Software\Classes\gameplapp\shell\open\command",
        ),
        (HKEY_CLASSES_ROOT, r"gameplapp\shell\open\command"),
    ];
    for (root, subkey) in candidates {
        if let Ok(key) = RegKey::predef(root).open_subkey(subkey) {
            if let Ok(cmd) = key.get_value::<String, _>("") {
                if let Some(exe) = extract_exe_from_command(&cmd) {
                    let p = std::path::PathBuf::from(&exe);
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }

    None
}

/// Pull the executable path out of a registry `shell\open\command` string, e.g.
/// `"C:\...\GamaniaGameDownloader.exe" "%1"` → `C:\...\GamaniaGameDownloader.exe`.
#[cfg(target_os = "windows")]
fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return None;
    }
    if let Some(rest) = cmd.strip_prefix('"') {
        // Quoted path: everything up to the closing quote.
        return rest
            .split('"')
            .next()
            .map(str::to_string)
            .filter(|s| !s.is_empty());
    }
    // Unquoted: best-effort first whitespace-delimited token.
    cmd.split_whitespace().next().map(str::to_string)
}

/// This executable's own file name, e.g. `maplelink.exe`.
pub fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// Whether the exe is named one of the values the web-launch flow expects. Some
/// users rename the exe (which can break interception / process detection), so
/// the self-check surfaces a wrong name rather than letting it fail silently.
pub fn exe_name_ok() -> bool {
    matches!(
        exe_name().to_ascii_lowercase().as_str(),
        "maplelink.exe" | "beanfun.exe"
    )
}

// ---------------------------------------------------------------------------
// "Really opens?" self-test — actually launches each dependency then kills it
// immediately, so the user sees a genuine result rather than a file-exists guess.
// ---------------------------------------------------------------------------

/// Game/LR launch test → code: `ok` | `skipped_running` | `no_game_path` |
/// `spawn_failed`. `game_already_running` is passed in by the caller (it has the
/// app state) so we never kill a game the user actually has open. Exposed as its
/// own command so the UI can show live "testing the game…" progress.
#[cfg(target_os = "windows")]
pub async fn test_game(game_already_running: bool) -> String {
    test_launch_game(game_already_running).await.to_string()
}

/// Gamania launcher test → code: `ok` | `not_found` | `spawn_failed`.
#[cfg(target_os = "windows")]
pub async fn test_gamania() -> String {
    test_launch_gamania().await.to_string()
}

/// Launch the game exactly the way web-launch would (via LR on non-zh-TW), wait
/// for the game process to actually appear, then kill it immediately.
#[cfg(target_os = "windows")]
async fn test_launch_game(game_already_running: bool) -> &'static str {
    // Never disturb a game the user already has running — we can't tell our test
    // instance apart from theirs, so skip rather than risk killing it.
    if game_already_running {
        return "skipped_running";
    }
    let game_path = match load_game_path() {
        Some(p) => p,
        None => return "no_game_path",
    };
    if !lr_service::is_system_locale_chinese_traditional()
        && lr_service::check_launch_runtime(std::path::Path::new(&game_path)).is_err()
    {
        return "missing_vc_runtime";
    }
    let game_exe = std::path::Path::new(&game_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "MapleStory.exe".to_string());

    // No beanfun args — we only need to prove the process boots, not log in.
    let pid = match tokio::task::spawn_blocking(move || spawn_game_capture(&game_path, &[])).await {
        Ok(Some(p)) => p,
        _ => return "spawn_failed",
    };

    // Poll a few seconds for the real game process to show up.
    let mut appeared = false;
    for _ in 0..12 {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        if crate::services::process_service::is_process_name_running(&game_exe) {
            appeared = true;
            break;
        }
    }

    // Kill immediately: our spawned tree, plus any game process it started (safe
    // because we confirmed none was running before the test).
    kill_tree(pid);
    kill_image(&game_exe);

    if appeared {
        "ok"
    } else {
        "spawn_failed"
    }
}

/// Launch Gamania's official downloader, confirm it started, then kill just the
/// process tree we spawned (leaving any pre-existing user instance untouched).
#[cfg(target_os = "windows")]
async fn test_launch_gamania() -> &'static str {
    let exe = match gamania_downloader_path() {
        Some(p) => p,
        None => return "not_found",
    };
    let cwd = exe.parent().map(|p| p.to_path_buf());
    let pid = match spawn_capture(&exe, &[], cwd.as_deref()) {
        Some(p) => p,
        None => return "spawn_failed",
    };
    // Give it a beat to get going, then kill only what we launched.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    kill_tree(pid);
    "ok"
}

/// Spawn the game through MapleLE (`maple_le.dll`, non-zh-TW) or directly, capturing the child PID.
#[cfg(target_os = "windows")]
fn spawn_game_capture(game_path: &str, raw_args: &[String]) -> Option<u32> {
    let cwd = std::path::Path::new(game_path).parent();
    if !lr_service::is_system_locale_chinese_traditional() {
        let hook_dll = prepare_lr_for_web_launch()?;
        let args_joined = join_windows_args(raw_args);
        let cwd_str = cwd
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        return match lr_service::spawn_with_locale_hook(
            game_path,
            args_joined.as_deref(),
            &cwd_str,
            &hook_dll,
            false,
        ) {
            Ok(pid) => Some(pid),
            Err(e) => {
                tracing::warn!("web-launch self-test: MapleLE spawn failed: {e}");
                None
            }
        };
    }
    spawn_capture(std::path::Path::new(game_path), raw_args, cwd)
}

/// Spawn a process and return its PID (no window), or `None` on failure.
#[cfg(target_os = "windows")]
fn spawn_capture(
    program: &std::path::Path,
    args: &[String],
    cwd: Option<&std::path::Path>,
) -> Option<u32> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // CREATE_NEW_PROCESS_GROUP so the tree kill can reach children.
    cmd.creation_flags(0x0000_0200);
    match cmd.spawn() {
        Ok(child) => {
            let pid = child.id();
            tracing::info!(
                "web-launch self-test: spawned {} pid={pid}",
                program.display()
            );
            Some(pid)
        }
        Err(e) => {
            tracing::warn!(
                "web-launch self-test: spawn failed for {}: {e}",
                program.display()
            );
            None
        }
    }
}

/// `taskkill /PID <pid> /T /F` — kill a process and its whole tree.
#[cfg(target_os = "windows")]
fn kill_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let taskkill = crate::utils::shell_open::windows_system_exe("taskkill.exe");
    let _ = std::process::Command::new(&taskkill)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output();
}

/// `taskkill /IM <name> /T /F` — kill every process with the given image name.
/// Only used for the game during self-test, and only after confirming none was
/// running beforehand.
#[cfg(target_os = "windows")]
fn kill_image(name: &str) {
    use std::os::windows::process::CommandExt;
    let taskkill = crate::utils::shell_open::windows_system_exe("taskkill.exe");
    let _ = std::process::Command::new(&taskkill)
        .args(["/IM", name, "/T", "/F"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output();
}

#[cfg(not(target_os = "windows"))]
pub fn lr_ready() -> bool {
    false
}
#[cfg(not(target_os = "windows"))]
pub fn gamania_installed() -> bool {
    false
}
#[cfg(not(target_os = "windows"))]
pub async fn test_game(_game_already_running: bool) -> String {
    "spawn_failed".to_string()
}
#[cfg(not(target_os = "windows"))]
pub async fn test_gamania() -> String {
    "not_found".to_string()
}

// ---------------------------------------------------------------------------
// Interception execution (headless — runs before the Tauri UI starts)
// ---------------------------------------------------------------------------

/// Handle a beanfun web game-launch: launch the real game and auto-paste into
/// its login window.
///
/// `quiet` is set when we were invoked by the helper `.bat` (the normal path):
/// the .bat already shows the account/OTP in a console, so we skip our own
/// popup + credentials file and just do the launch + auto-paste. When invoked
/// directly (no .bat) we also write the file and show the copyable popup.
///
/// Runs synchronously and returns; the caller then exits without starting the
/// normal UI.
pub fn run_intercept(creds: InterceptCreds, quiet: bool) {
    tracing::info!(
        otp_len = creds.otp.len(),
        argc = creds.raw_args.len(),
        quiet,
        "web-launch interception: handling beanfun game start"
    );

    // A MapleLink window asked for this launch and is waiting on the other side
    // of it. Hand the credentials over and stop: launching the game and showing
    // a popup are that window's job, and doing either here would double up.
    if ggm_handoff_expected() {
        tracing::info!("web-launch interception: this launch belongs to a running instance");
        write_handoff(&creds);
        return;
    }

    let (auto_launch, auto_paste) = load_web_launch_prefs();
    tracing::info!(auto_launch, auto_paste, "web-launch: preferences");
    let game_path = load_game_path();

    // Surface the account/OTP (file + popup) whenever we are NOT going to type it
    // in for the user — auto-paste off, or we're not opening the game at all — or
    // when invoked directly (the .bat's own console covers the normal auto path).
    let want_popup = !quiet || !auto_paste || !auto_launch;

    if want_popup {
        // Expose the account + OTP for the user's own script (best effort).
        write_creds_file(&creds, game_path.as_deref());
    }

    // Launch the real game with the exact args beanfun gave us — unless the user
    // opted out of auto-open.
    let launched = if auto_launch {
        match &game_path {
            Some(path) => launch_game(path, &creds.raw_args),
            None => {
                tracing::warn!("web-launch: game_path not configured; cannot launch game");
                false
            }
        }
    } else {
        tracing::info!("web-launch: auto-open disabled by config; not launching the game");
        false
    };

    // Auto-paste in the background so any popup can appear immediately — unless
    // the user opted out of auto-fill.
    let paste_handle = if launched && auto_paste {
        let account = creds.account.clone();
        let otp = creds.otp.clone();
        Some(std::thread::spawn(move || {
            auto_paste_when_ready(&account, &otp)
        }))
    } else {
        if launched && !auto_paste {
            tracing::info!(
                "web-launch: auto-fill disabled by config; leaving credentials to the user"
            );
        }
        None
    };

    // Prompt when we're not doing the full silent auto flow.
    if want_popup {
        show_creds_popup(&creds.account, &creds.otp);
    }

    // Block until a running auto-paste finishes (its own timeout caps this) so
    // the process stays alive long enough to type into the login window.
    if let Some(handle) = paste_handle {
        let _ = handle.join();
    }
}

/// Show a copyable popup with the account + OTP, so the user doesn't have to
/// open the credentials file. Blocks until dismissed.
#[cfg(target_os = "windows")]
fn show_creds_popup(account: &str, otp: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let body = format!(
        "帳號 Account:\n{account}\n\nOTP（一次性密碼 / one-time）:\n{otp}\n\n（可按 Ctrl+C 複製整個視窗內容）"
    );
    let title = wide("MapleLink — 網頁登入帳號 / OTP");
    let text = wide(&body);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn show_creds_popup(_account: &str, _otp: &str) {}

/// Read the web-launch (auto-open, auto-fill) preferences from the on-disk
/// config without spinning up Tauri. Falls back to (on, on) if unreadable so the
/// behaviour matches the historical always-on default.
fn load_web_launch_prefs() -> (bool, bool) {
    let config = web_app_data_dir()
        .and_then(|dir| load_web_config(&dir).ok())
        .unwrap_or_default();
    (config.web_launch_auto_launch, config.web_launch_auto_paste)
}

fn load_web_config(app_data_dir: &std::path::Path) -> Result<AppConfig, String> {
    let path = app_data_dir.join("config.ini");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AppConfig::default());
        }
        Err(error) => return Err(format!("cannot read config {}: {error}", path.display())),
    };
    config_parser::parse_ini(&text).map_err(|error| error.to_string())
}

/// Resolve the game path without spinning up Tauri.
fn load_game_path() -> Option<String> {
    let Some(app_data_dir) = web_app_data_dir() else {
        tracing::warn!("web-launch: APPDATA is unset, cannot locate config");
        return None;
    };
    let config = match load_web_config(&app_data_dir) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("web-launch: {e}");
            return None;
        }
    };
    let path = match game_env_service::resolve_game_path(&config.game_path) {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!("web-launch: {error}");
            return None;
        }
    };
    tracing::info!("web-launch: resolved game_path = {path}");
    Some(path)
}

/// Write `account`/`otp` to a file next to the game (or temp) so an external
/// script can read them. Overwritten each launch; skipped in Café Mode.
fn write_creds_file(creds: &InterceptCreds, game_path: Option<&str>) {
    if load_cafe_mode_enabled() {
        tracing::info!("web-launch: skipping credentials file write in café mode");
        return;
    }
    let dir = game_path
        .and_then(|p| std::path::Path::new(p).parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    let file = dir.join(CREDS_FILENAME);
    let body = format!("account={}\notp={}\n", creds.account, creds.otp);
    match std::fs::write(&file, body) {
        Ok(()) => tracing::info!("web-launch: wrote credentials to {}", file.display()),
        Err(e) => tracing::warn!("web-launch: failed to write credentials file: {e}"),
    }
}

fn load_cafe_mode_enabled() -> bool {
    let path = crate::runtime::AppDirs::resolve()
        .config_dir
        .join("config.ini");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| crate::core::config_parser::parse_ini(&raw).ok())
        .map(|cfg| cfg.cafe_mode)
        .unwrap_or(false)
}

/// Launch the real game with the beanfun-supplied args. When the system locale
/// isn't Traditional Chinese, route through Locale Remulator (LRProc.exe) — the
/// same as the normal launch path — otherwise MapleStory TW won't start.
fn launch_game(game_path: &str, raw_args: &[String]) -> bool {
    let zh_tw = lr_service::is_system_locale_chinese_traditional();
    tracing::info!(
        system_zh_tw = zh_tw,
        exe = game_path,
        argc = raw_args.len(),
        "web-launch: launching game"
    );
    if !zh_tw {
        if let Err(error) = lr_service::check_launch_runtime(std::path::Path::new(game_path)) {
            #[cfg(target_os = "windows")]
            show_runtime_error(&error.to_string());
            #[cfg(not(target_os = "windows"))]
            tracing::error!("{error}");
            return false;
        }
        let Some(hook_dll) = prepare_lr_for_web_launch() else {
            return false;
        };
        let args_joined = join_windows_args(raw_args);
        let cwd_str = std::path::Path::new(game_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        return match lr_service::spawn_with_locale_hook(
            game_path,
            args_joined.as_deref(),
            &cwd_str,
            &hook_dll,
            true,
        ) {
            Ok(pid) => {
                tracing::info!("web-launch: launched game (MapleLE) pid={pid}");
                true
            }
            Err(e) => {
                tracing::error!("web-launch: MapleLE launch failed: {e}");
                false
            }
        };
    }
    spawn_game(
        std::path::Path::new(game_path),
        raw_args,
        game_path,
        "direct",
    )
}

#[cfg(target_os = "windows")]
fn show_runtime_error(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };

    let title = windows_sys::core::w!("MapleLink");
    let text: Vec<_> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title,
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}

fn join_windows_args(raw_args: &[String]) -> Option<String> {
    if raw_args.is_empty() {
        return None;
    }
    Some(
        raw_args
            .iter()
            .map(|a| {
                if a.is_empty() || a.contains([' ', '\t', '"']) {
                    format!("\"{}\"", a.replace('"', "\\\""))
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// The web interceptor runs before Tauri starts and resolves app data without
/// an AppHandle.
fn web_app_data_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA").map(|root| std::path::PathBuf::from(root).join("com.maplelink.app"))
}

fn prepare_lr_for_web_launch() -> Option<std::path::PathBuf> {
    let Some(app_data_dir) = web_app_data_dir() else {
        tracing::error!("web-launch: APPDATA is unset, cannot prepare Locale Remulator");
        return None;
    };
    let config = load_web_config(&app_data_dir).unwrap_or_default();
    match lr_service::ensure_lr_files_in(&app_data_dir, &config.lr_fallback_dir) {
        Ok(path) => Some(path),
        Err(error) => {
            tracing::error!("web-launch: {error}");
            None
        }
    }
}

/// Spawn `program` with `args`, cwd = the game folder. Returns whether spawn
/// succeeded.
fn spawn_game(program: &std::path::Path, args: &[String], game_path: &str, how: &str) -> bool {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Some(dir) = std::path::Path::new(game_path).parent() {
        cmd.current_dir(dir);
    }
    match cmd.spawn() {
        Ok(child) => {
            tracing::info!("web-launch: launched game ({how}) pid={}", child.id());
            true
        }
        Err(e) => {
            tracing::error!(
                "web-launch: failed to launch game ({how}) '{}': {e}",
                program.display()
            );
            false
        }
    }
}

/// Poll for the MapleStory login window and auto-paste the credentials.
/// Best effort: gives up after a fixed window so we never hang.
fn auto_paste_when_ready(account: &str, otp: &str) {
    tracing::info!("web-launch: waiting for game login window to auto-paste…");
    // Poll for up to ~30s (the game + anti-cheat can take a while to show the
    // login window). Stop as soon as a paste lands.
    for attempt in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if crate::services::autopaste_service::auto_paste_credentials(account, otp, false) {
            tracing::info!(
                "web-launch: auto-pasted credentials into game window after ~{}ms",
                (attempt + 1) * 500
            );
            return;
        }
        // Heartbeat every ~5s so a stuck wait is visible in the log.
        if attempt > 0 && attempt % 10 == 0 {
            tracing::info!(
                "web-launch: still waiting for game login window (~{}s elapsed)",
                (attempt + 1) / 2
            );
        }
    }
    tracing::warn!("web-launch: game login window not found within 30s; auto-paste skipped");
}

// ---------------------------------------------------------------------------
// Hand-off to a running MapleLink
// ---------------------------------------------------------------------------
//
// A TW launch now goes out through the Gamania Games Manager, which fetches the
// credentials and starts "the game" — which the Gamania registry key points
// back at us. That intercepted process is a second, headless MapleLink, and the
// credentials land there rather than in the window the user is looking at.
//
// So the running instance leaves a note before it opens the URL, and the
// intercepted one, seeing that note, writes the credentials down and exits
// quietly instead of launching anything. The window that asked then picks them
// up and carries on exactly as it always did: OTP in the box, auto-fill, launch
// through Locale Remulator.
//
// A browser-initiated web launch leaves no note, so it behaves as before.

/// Note left by the instance that opened the game manager's URL.
const PENDING_FILENAME: &str = "ggm_pending";

/// Where the intercepted process leaves what it was given.
const HANDOFF_FILENAME: &str = "ggm_handoff";

/// How long a note stays valid. Long enough for the game manager to update
/// itself first, short enough that a launch abandoned an hour ago can't
/// silently swallow a later web launch.
const PENDING_TTL: std::time::Duration = std::time::Duration::from_secs(180);

fn ipc_dir() -> std::path::PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|local| std::path::Path::new(&local).join("com.maplelink.app"))
        .unwrap_or_else(|_| std::env::temp_dir())
}

/// Announce that this process is about to hand a launch to the game manager.
pub fn mark_ggm_pending() {
    let dir = ipc_dir();
    let _ = std::fs::create_dir_all(&dir);
    // Any leftover answer belongs to an earlier attempt.
    let _ = std::fs::remove_file(dir.join(HANDOFF_FILENAME));
    match std::fs::write(dir.join(PENDING_FILENAME), "1") {
        Ok(()) => tracing::info!("ggm: waiting for the interception to report back"),
        Err(e) => tracing::warn!("ggm: could not leave the pending note: {e}"),
    }
}

/// Whether a running instance is waiting for this interception's credentials.
fn ggm_handoff_expected() -> bool {
    let path = ipc_dir().join(PENDING_FILENAME);
    let Ok(age) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
        return false;
    };
    match age.elapsed() {
        Ok(elapsed) if elapsed <= PENDING_TTL => true,
        _ => {
            // Stale: the launch it belonged to is long gone.
            let _ = std::fs::remove_file(&path);
            false
        }
    }
}

/// Leave the credentials for the waiting instance and clear the note.
fn write_handoff(creds: &InterceptCreds) {
    let dir = ipc_dir();
    let body = format!(
        "{}\n{}\n{}\n",
        creds.account,
        creds.otp,
        creds.raw_args.join("\t")
    );
    match std::fs::write(dir.join(HANDOFF_FILENAME), body) {
        Ok(()) => tracing::info!("ggm: reported credentials back to the running instance"),
        Err(e) => tracing::warn!("ggm: could not report credentials back: {e}"),
    }
    let _ = std::fs::remove_file(dir.join(PENDING_FILENAME));
}

/// Collect what the intercepted process left, if it has run yet.
///
/// The file is removed as it is read: these are one-shot credentials and
/// nothing should be able to pick them up twice.
pub fn take_ggm_handoff() -> Option<InterceptCreds> {
    let path = ipc_dir().join(HANDOFF_FILENAME);
    let body = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);

    let mut lines = body.lines();
    let account = lines.next()?.to_string();
    let otp = lines.next()?.to_string();
    let raw_args = lines
        .next()
        .map(|a| a.split('\t').map(String::from).collect())
        .unwrap_or_default();
    (!account.is_empty() && !otp.is_empty()).then_some(InterceptCreds {
        account,
        otp,
        raw_args,
    })
}

/// Give up waiting, so a later web launch isn't mistaken for this one.
pub fn clear_ggm_pending() {
    let dir = ipc_dir();
    let _ = std::fs::remove_file(dir.join(PENDING_FILENAME));
    let _ = std::fs::remove_file(dir.join(HANDOFF_FILENAME));
}
