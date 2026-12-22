//! MapleStory Classic (懷舊服 / "mstc") login + launch.
//!
//! Classic runs on the Gamania "galaxy" login gateway, not the regular game's
//! LR/OTP path. The user authenticates through the normal beanfun login (which
//! leaves a `bfWebToken` in the session cookie jar), then a cookie-seeded webview
//! drives the galaxy SSO through to `maplestoryclassic.beanfun.com/Main`.
//!
//! The Main page auto-fires its own `ngm://` launch, which WebView2 would show a
//! "open Nexon Game Manager" prompt for. We intercept that at the WebView2 layer
//! (`LaunchingExternalUriScheme`), cancel the prompt, and start Nexon Game
//! Manager ourselves from its registered handler — so the whole thing runs in a
//! hidden window with no manual click. If interception isn't available (old
//! runtime) or NGM isn't installed, the portal is revealed for a manual launch.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::models::error::{ErrorCategory, ErrorDto};
use crate::models::session::Region;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::cookie_native;
use crate::services::native_webview::{self, WebviewOptions};
use crate::services::webview_util::WEBVIEW_USER_AGENT;

/// Galaxy classic (mstc) login entry. Issues a fresh OTT, stores it in the page's
/// localStorage and redirects to the init page (whose HK button we auto-click);
/// SSO via the seeded `bfWebToken` then flows through to the portal, which fires
/// its own `ngm://` launch on arrival.
const CLASSIC_ENTRY_URL: &str = "https://galaxy.games.gamania.com/webapi/view/login/mstc?redirect_url=https://maplestoryclassic.beanfun.com/Main?af_click_id=";

/// Injected on every navigation. On the OTT init page it clicks the right login
/// button (HK beanfun vs GamePass) to drive the SSO; on GamaPass's game-account
/// chooser it either auto-continues (single account) or hands the list to the app
/// for a native picker; on the portal Main page it watches for the NGM install
/// guide (which appears instead of the launch when NGM is missing) and flags it
/// via the title. A no-op elsewhere.
fn auto_login_script(region: Region, always_pick: bool) -> String {
    // HK accounts use the gamania (HK) button; TW / GamePass accounts use Gama Pass.
    let selector = match region {
        Region::HK => ".btnLogin-beanfun",
        Region::TW => ".btnLogin-gamapass",
    };
    format!(
        r#"
(function () {{
  var alwaysPick = {always_pick};
  var clicked = false, flagged = false, reported = false, chosen = false;
  var needsLogin = false;

  function radios() {{
    return [].slice.call(document.querySelectorAll('input[type=radio][name=account]'));
  }}

  // The chooser is a JS-driven page: tick the radio, then press 繼續. Both are
  // real clicks so the page's own handlers run.
  function choose(value) {{
    var rs = radios();
    for (var i = 0; i < rs.length; i++) {{
      if (rs[i].value !== value) continue;
      chosen = true;
      rs[i].click();
      setTimeout(function () {{
        var btns = [].slice.call(
          document.querySelectorAll('.bottom-fixed-action-area a.ui-btn, a.ui-btn')
        );
        var go = btns[btns.length - 1];
        if (go) go.click();
      }}, 150);
      return true;
    }}
    return false;
  }}
  // Called from the app once the user picks in the native dialog.
  window.__mlPickClassicAccount = choose;

  // Report state to the app over IPC. Setting document.title looks tempting but
  // does not reach the native window title, so the app never sees it.
  function report(cmd) {{
    if (window.__maplelinkInvoke) window.__maplelinkInvoke(cmd);
  }}

  function tick() {{
    var href = location.href;
    if (href.indexOf('/login/init/mstc/') !== -1) {{
      if (!clicked) {{
        var btn = document.querySelector('{selector}');
        if (btn) {{ btn.click(); clicked = true; }}
      }}
    }} else if (href.indexOf('/GamaPassLogin/SelectGameAccount') !== -1) {{
      if (chosen) return;
      var rs = radios();
      if (!rs.length) return;
      // One account is not a choice — go straight through, no dialog. With
      // debug logging on it is shown anyway, so the picker can be seen (and the
      // IPC that feeds it verified) without a second game account.
      if (rs.length === 1 && !alwaysPick) {{ choose(rs[0].value); return; }}
      if (reported) return;
      reported = true;
      var list = rs.map(function (r) {{
        var lbl = r.closest('label');
        var name = ((lbl && lbl.innerText) || '').trim();
        return {{ value: r.value, label: name || r.value }};
      }});
      if (window.__maplelinkInvoke) {{
        window.__maplelinkInvoke('classic_accounts_found', {{ accounts: list }});
      }}
    }} else if (document.querySelector('input[type=password]')) {{
      // A real password field is on screen, so the session didn't carry.
      // Flag on the field itself, never on the URL: the sign-in hops
      // redirect straight through when there is a session to reuse.
      if (!needsLogin) {{ needsLogin = true; report('classic_needs_login'); }}
    }} else if (href.indexOf('maplestoryclassic.beanfun.com/Main') !== -1) {{
      if (!flagged &&
          (document.getElementById('ngmBtnStart') ||
           document.getElementById('ngmInstallLayerClose'))) {{
        flagged = true;
        report('classic_ngm_missing');
      }}
    }}
  }}
  setInterval(tick, 300);
}})();
"#
    )
}

/// A selectable GamaPass game account from the chooser page.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ClassicAccount {
    /// The radio's value — what the page POSTs as `OpidSelAccount`.
    pub value: String,
    /// Display name shown next to the radio.
    pub label: String,
}

/// Set while the user is choosing a game account in the native dialog, so the
/// launch poll doesn't age out waiting for a human. Only one classic window can
/// exist at a time (the label is fixed and any previous one is destroyed first),
/// so a single global is enough.
static AWAITING_ACCOUNT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set by the portal when it puts a password form on screen, and when it shows
/// the NGM install guide. Reported over IPC because a page's `document.title`
/// never reaches the native window title, so polling `win.title()` for markers
/// silently saw nothing.
static NEEDS_LOGIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NGM_MISSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The portal is asking for a sign-in of its own.
pub fn mark_needs_login() {
    NEEDS_LOGIN.store(true, Ordering::SeqCst);
}

/// The portal showed the "install Nexon Game Manager" guide.
pub fn mark_ngm_missing() {
    NGM_MISSING.store(true, Ordering::SeqCst);
}

/// Hand the GamaPass account list to the frontend and pause the launch timeout.
/// Invoked from the injected script when the chooser lists more than one account.
pub fn accounts_found(accounts: Vec<ClassicAccount>, rt: &AppRuntime) {
    tracing::info!(
        "classic: GamaPass chooser listed {} accounts",
        accounts.len()
    );
    AWAITING_ACCOUNT.store(true, Ordering::SeqCst);
    rt.emit(AppEvent::ClassicSelectAccount(accounts));
}

pub fn pick_account(value: &str) -> Result<(), ErrorDto> {
    if !native_webview::exists("classic-login") {
        return Err(ErrorDto {
            code: "CLASSIC_WINDOW_GONE".to_string(),
            message: "The classic portal window is no longer open".to_string(),
            category: ErrorCategory::Process,
            details: None,
        });
    }
    let literal = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string());
    native_webview::eval(
        "classic-login",
        &format!("window.__mlPickClassicAccount({literal});"),
    )
    .map_err(|e| ErrorDto {
        code: "CLASSIC_PICK_FAILED".to_string(),
        message: format!("Failed to select the game account: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;
    AWAITING_ACCOUNT.store(false, Ordering::SeqCst);
    Ok(())
}

// Launch state shared between the intercept callback and the poll task.
const PENDING: u8 = 0;
const LAUNCHED: u8 = 1;
const FAILED: u8 = 2;

/// Start Nexon Game Manager for a captured `ngm://` URL by invoking its
/// registered handler directly (`HKCR\ngm\shell\open\command`).
///
/// Deliberately no shell fallback: we're called from inside the intercept that
/// just cancelled WebView2's prompt, and handing the URL to the shell would only
/// pop the prompt straight back. If NGM isn't registered this fails, and the
/// caller reveals the portal so the user can install / launch it by hand.
#[cfg(target_os = "windows")]
fn launch_ngm(url: &str, manual_path: Option<&str>) -> Result<(), String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    // A user-provided NGM path (set when auto-detection failed) wins.
    if let Some(path) = manual_path {
        if !path.is_empty() && std::path::Path::new(path).exists() {
            std::process::Command::new(path)
                .arg(url)
                .spawn()
                .map_err(|e| format!("failed to launch NGM ({path}): {e}"))?;
            tracing::info!("classic: launched NGM (manual path {path})");
            return Ok(());
        }
    }

    // Read strictly from HKLM\SOFTWARE\Classes (never HKCR/HKCU) so an unprivileged
    // Medium-integrity process cannot hijack elevated NGM execution via HKCU.
    let command: String = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Classes\ngm\shell\open\command")
        .and_then(|k| k.get_value(""))
        .map_err(|e| {
            format!("ngm handler not registered in HKLM (is Nexon Game Manager installed?): {e}")
        })?;

    let (exe, args) = parse_handler_command(&command, url)
        .ok_or_else(|| format!("could not parse ngm handler command: {command}"))?;

    std::process::Command::new(&exe)
        .args(&args)
        .spawn()
        .map_err(|e| format!("failed to launch NGM ({exe}): {e}"))?;
    tracing::info!("classic: launched NGM directly ({exe})");
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn launch_ngm(_url: &str, _manual_path: Option<&str>) -> Result<(), String> {
    Err("ngm launch is only supported on Windows".to_string())
}

/// Parse a registered protocol handler command (`"exe" "%1"` / `exe %1`) into the
/// executable and its arguments, substituting the URL for every `%1`.
#[cfg(target_os = "windows")]
fn parse_handler_command(command: &str, url: &str) -> Option<(String, Vec<String>)> {
    let command = command.trim();
    let (exe, rest) = if let Some(after) = command.strip_prefix('"') {
        let end = after.find('"')?;
        (after[..end].to_string(), &after[end + 1..])
    } else {
        let end = command.find(' ').unwrap_or(command.len());
        (command[..end].to_string(), &command[end..])
    };
    if exe.is_empty() {
        return None;
    }
    let args = rest
        .split_whitespace()
        .map(|a| a.trim_matches('"').replace("%1", url))
        .collect::<Vec<_>>();
    // If the handler declares no %1 slot, pass the URL as a trailing argument.
    let args = if args.iter().any(|a| a.contains(url)) {
        args
    } else {
        vec![url.to_string()]
    };
    Some((exe, args))
}

/// Result of the classic-readiness self-check, shown so users can tell whether
/// the pieces the launch relies on are present.
#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassicCheck {
    /// Nexon Game Manager's `ngm://` protocol handler is registered.
    pub ngm_registered: bool,
    /// The handler's executable path, if we could read it.
    pub ngm_exe: Option<String>,
    /// That executable actually exists on disk.
    pub ngm_exe_exists: bool,
    /// Installed WebView2 runtime version (drives whether the launch prompt can
    /// be auto-suppressed), if detectable.
    pub webview2_version: Option<String>,
    /// The Classic client's executable, wherever it turned out to be installed.
    pub game_exe: Option<String>,
}

/// The Classic client's executable, inside whichever folder it was installed to.
const CLASSIC_EXE: &str = "Maplestory_Classic.exe";

/// Locate the installed Classic client.
///
/// Nexon Game Manager records the install folder as `RootPath` under a per-title
/// subkey of `Nexon` — the subkey name is an encoded id (base64 of something like
/// `2982_2141_live_837`), so the keys are enumerated and matched on actually
/// holding the client, rather than assuming an id or an install drive. Falls back
/// to the usual install folders across the machine's drives, since a user who
/// moved the game may also have lost the registry entry.
#[cfg(target_os = "windows")]
fn detect_game_exe() -> Option<String> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    use winreg::RegKey;

    let exe_in = |dir: &str| {
        let exe = std::path::Path::new(dir).join(CLASSIC_EXE);
        exe.is_file().then(|| exe.to_string_lossy().to_string())
    };

    // NGM is 32-bit, so its keys land under WOW6432Node; read the 64-bit view too
    // in case a future build registers there instead.
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for flags in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        let Ok(nexon) = hklm.open_subkey_with_flags(r"SOFTWARE\Nexon", KEY_READ | flags) else {
            continue;
        };
        for title in nexon.enum_keys().flatten() {
            let root = nexon
                .open_subkey_with_flags(&title, KEY_READ | flags)
                .and_then(|k| k.get_value::<String, _>("RootPath"));
            if let Ok(root) = root {
                if let Some(exe) = exe_in(&root) {
                    tracing::info!("classic: client found via Nexon\\{title}: {exe}");
                    return Some(exe);
                }
            }
        }
    }

    for drive in ('C'..='Z').map(|d| format!("{d}:")) {
        for base in [
            r"\Program Files\Gamania",
            r"\Program Files (x86)\Gamania",
            r"\Gamania",
        ] {
            let dir = format!("{drive}{base}\\maplestory_classic");
            if let Some(exe) = exe_in(&dir) {
                tracing::info!("classic: client found at a well-known path: {exe}");
                return Some(exe);
            }
        }
    }

    tracing::debug!("classic: no installed client found");
    None
}

#[cfg(not(target_os = "windows"))]
fn detect_game_exe() -> Option<String> {
    None
}

/// Check that the local prerequisites for the classic launch are in place.
/// A non-empty, existing `manual_path` counts as NGM being available.
#[cfg(target_os = "windows")]
pub fn self_check(manual_path: &str) -> ClassicCheck {
    use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let mut check = ClassicCheck::default();

    if let Ok(command) = RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey(r"ngm\shell\open\command")
        .and_then(|k| k.get_value::<String, _>(""))
    {
        check.ngm_registered = true;
        if let Some((exe, _)) = parse_handler_command(&command, "") {
            check.ngm_exe_exists = std::path::Path::new(&exe).exists();
            check.ngm_exe = Some(exe);
        }
    }

    // Fall back to a user-provided path when auto-detection came up empty.
    let auto_ok = check.ngm_registered && check.ngm_exe_exists;
    if !auto_ok && !manual_path.is_empty() && std::path::Path::new(manual_path).exists() {
        check.ngm_registered = true;
        check.ngm_exe = Some(manual_path.to_string());
        check.ngm_exe_exists = true;
    }

    // WebView2 Evergreen Runtime version, machine-wide then per-user.
    const WV2: &str =
        r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    const WV2_USER: &str =
        r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    check.webview2_version = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(WV2)
        .and_then(|k| k.get_value::<String, _>("pv"))
        .or_else(|_| {
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(WV2_USER)
                .and_then(|k| k.get_value::<String, _>("pv"))
        })
        .ok();

    check.game_exe = detect_game_exe();

    check
}

#[cfg(not(target_os = "windows"))]
pub fn self_check(_manual_path: &str) -> ClassicCheck {
    ClassicCheck::default()
}

/// Open the classic portal for an already-authenticated session and auto-launch
/// the game once it lands, reusing the session's cookies so no re-login is needed.
pub async fn open_classic_login(session_id: String, rt: Arc<AppRuntime>) -> Result<(), ErrorDto> {
    let state = &rt.state;
    let ss = if session_id.is_empty() {
        None
    } else {
        Some(state.require_session(&session_id).await?)
    };
    let needs_manual = ss.is_none();
    let label = "classic-login";

    let region = match ss.as_ref() {
        Some(ss) => ss
            .session
            .read()
            .await
            .as_ref()
            .map(|s| s.region.clone())
            .unwrap_or(Region::HK),
        None => Region::TW,
    };
    let always_pick = state.config.read().await.debug_logging;
    let init_script = auto_login_script(region, always_pick);

    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }

    for _ in 0..30 {
        let busy = ["gamepass-login", "recaptcha_window"]
            .iter()
            .any(|l| native_webview::exists(l));
        if !busy {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let seed_cookies = match ss.as_ref() {
        None => Vec::new(),
        Some(ss) => cookie_native::cookies_from_jar(
            &ss.cookie_jar,
            &[
                "https://bfweb.hk.beanfun.com/",
                "https://login.hk.beanfun.com/",
                "https://beanfun.com/",
                super::beanfun_service::TW_LOGIN,
                &format!("https://{}/", super::beanfun_service::TW_HOST),
                &format!("https://{}/", super::beanfun_service::TW_AUTH_HOST),
                "https://openid.beanfun.com/",
            ],
        ),
    };

    let rt_msg = rt.clone();
    let on_msg: native_webview::MessageHandler = Arc::new(move |cmd, args| match cmd.as_str() {
        "classic_needs_login" => mark_needs_login(),
        "classic_ngm_missing" => mark_ngm_missing(),
        "classic_accounts_found" => {
            if let Some(arr) = args.get("accounts") {
                if let Ok(list) = serde_json::from_value::<Vec<ClassicAccount>>(arr.clone()) {
                    accounts_found(list, &rt_msg);
                }
            }
        }
        _ => {}
    });

    let on_nav: native_webview::NavigationHandler = Arc::new(|raw| {
        if raw == "about:blank" {
            return true;
        }
        let Ok(u) = raw.parse::<url::Url>() else {
            return false;
        };
        if u.scheme() != "https" {
            return false;
        }
        u.host_str().is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            const ALLOWED: &[&str] = &[
                "beanfun.com",
                "gamania.com",
                "nexon.com",
                "gashpoint.com",
                "google.com",
                "gstatic.com",
                "recaptcha.net",
            ];
            ALLOWED
                .iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        })
    });

    let browser_args = crate::services::webview_util::browser_args(state).await;
    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title: "新楓之谷：經典版".to_string(),
        url: "about:blank".to_string(),
        width: 1024,
        height: 720,
        resizable: true,
        visible: false,
        user_data_folder: Some(rt.dirs.data_dir.clone()),
        browser_args,
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        init_script: Some(init_script),
        block_unmanaged_popups: false,
        allowed_ipc_origins: vec![
            "https://maplestoryclassic.beanfun.com".to_string(),
            "https://tw.beanfun.com".to_string(),
            "https://bfweb.hk.beanfun.com".to_string(),
            "https://login.hk.beanfun.com".to_string(),
            "https://tw.games.gamania.com".to_string(),
            "https://login.games.gamania.com".to_string(),
        ],
        on_message: Some(on_msg),
        on_navigation: Some(on_nav),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "SYS_POPUP_FAILED".to_string(),
        message: format!("Failed to open classic portal: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    let _ = cookie_native::register_new_window_handler(label);
    let _ = cookie_native::clear_and_seed_cookies_native(label, &seed_cookies);
    crate::services::web_popup_service::mark_webview_profile_session(
        (!session_id.is_empty()).then_some(session_id.as_str()),
    );

    let manual_ngm = state.config.read().await.classic_ngm_path.clone();
    let flag = Arc::new(AtomicU8::new(PENDING));
    let flag_cb = flag.clone();
    let intercept_ok = cookie_native::register_external_uri_handler(label, move |origin, url| {
        if !origin.eq_ignore_ascii_case("https://maplestoryclassic.beanfun.com") {
            tracing::warn!("classic: rejecting external URI from untrusted origin '{origin}'");
            return;
        }
        if !(url.starts_with("ngm://") || url.starts_with("nexonplug://"))
            || url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '"')
        {
            tracing::warn!("classic: rejecting malformed external URI");
            return;
        }
        let manual = (!manual_ngm.is_empty()).then_some(manual_ngm.as_str());
        let outcome = match launch_ngm(url, manual) {
            Ok(()) => LAUNCHED,
            Err(e) => {
                tracing::warn!("classic: ngm launch failed: {e}");
                FAILED
            }
        };
        flag_cb.store(outcome, Ordering::SeqCst);
    })
    .inspect_err(|e| tracing::warn!("classic: external-uri interception unavailable: {e}"))
    .is_ok();

    let _ = native_webview::navigate(label, CLASSIC_ENTRY_URL);

    if needs_manual {
        rt.emit(AppEvent::ClassicNeedsLogin);
        native_webview::show(label);
    }

    if !intercept_ok {
        native_webview::show(label);
        return Ok(());
    }

    AWAITING_ACCOUNT.store(false, Ordering::SeqCst);
    NEEDS_LOGIN.store(false, Ordering::SeqCst);
    NGM_MISSING.store(false, Ordering::SeqCst);
    let rt_poll = rt.clone();
    rt.spawn(async move {
        const HIDDEN_TICKS: u32 = 180;
        const LATE_TICKS: u32 = 240;
        const AWAIT_TICKS: u32 = 600;
        let mut ticks: u32 = 0;
        let mut waiting_ticks: u32 = 0;
        let mut revealed = needs_manual;
        let mut manual_login = needs_manual;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if !native_webview::exists(label) {
                return;
            }
            if NGM_MISSING.load(Ordering::SeqCst) {
                rt_poll.emit(AppEvent::ClassicLaunchFailed);
                native_webview::show(label);
                return;
            }
            if NEEDS_LOGIN.load(Ordering::SeqCst) && !manual_login {
                manual_login = true;
                revealed = true;
                rt_poll.emit(AppEvent::ClassicNeedsLogin);
                native_webview::show(label);
            }
            match flag.load(Ordering::SeqCst) {
                LAUNCHED => {
                    rt_poll.emit(AppEvent::ClassicLaunched);
                    native_webview::close(label);
                    return;
                }
                FAILED => {
                    rt_poll.emit(AppEvent::ClassicLaunchFailed);
                    native_webview::show(label);
                    return;
                }
                _ => {}
            }
            if manual_login || AWAITING_ACCOUNT.load(Ordering::SeqCst) {
                waiting_ticks += 1;
                if waiting_ticks >= AWAIT_TICKS {
                    break;
                }
                continue;
            }
            ticks += 1;
            if !revealed && ticks >= HIDDEN_TICKS {
                revealed = true;
                rt_poll.emit(AppEvent::ClassicLaunchTimeout);
                native_webview::show(label);
            }
            if ticks >= HIDDEN_TICKS + LATE_TICKS {
                break;
            }
        }
        AWAITING_ACCOUNT.store(false, Ordering::SeqCst);
        if !revealed {
            rt_poll.emit(AppEvent::ClassicLaunchTimeout);
            native_webview::show(label);
        }
    });

    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_and_bare_handler_commands() {
        let (exe, args) = parse_handler_command(r#""C:\NGM\ngm.exe" "%1""#, "ngm://x").unwrap();
        assert_eq!(exe, r"C:\NGM\ngm.exe");
        assert_eq!(args, vec!["ngm://x".to_string()]);

        // No %1 slot → the URL is appended as a trailing argument.
        let (exe, args) = parse_handler_command(r#""C:\NGM\ngm.exe""#, "ngm://y").unwrap();
        assert_eq!(exe, r"C:\NGM\ngm.exe");
        assert_eq!(args, vec!["ngm://y".to_string()]);
    }
}
