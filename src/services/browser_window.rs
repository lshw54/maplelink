//! The Beanfun browser — one window holding a toolbar webview above a content
//! webview, both children of the same `Window` (Tauri's `unstable` multiwebview
//! API).
//!
//! ## Why this exists
//!
//! Logging in once used to mean the official site was logged in too, so a player
//! could walk from the launcher into an event page without signing in again.
//! The bare popups we opened for the member centre broke that: they have no
//! address bar, so the only way out of the page they land on was the browser's
//! developer console — which is exactly what people started using, and exactly
//! what we do not want to ship.
//!
//! A toolbar gives back the walk without giving back the console.
//!
//! ## Why a child webview and not an injected bar
//!
//! An injected toolbar lives inside the page: it covers content, fights the
//! site's own fixed elements, and can only guess at history state. A child
//! webview is real chrome — it owns its strip of the window, and the arrows know
//! whether they can go anywhere because WebView2 is asked directly (see
//! `services::webview_nav`).
//!
//! ## Where this window will go
//!
//! beanfun and gamania, and nowhere else. Anything further out — typed, clicked
//! or redirected to — is handed to the user's own browser instead.
//!
//! Cookies alone would not have needed that: they are scoped by domain, so the
//! session never reaches a third party. The renderer is the reason. This process
//! self-elevates, so a page loaded here is rendered by a process holding an
//! administrator token, and a sandbox escape lands on a machine rather than in a
//! browser profile. That was a contained risk while these windows only ever
//! showed beanfun. An address bar would have turned it into "any site the user
//! can be talked into typing", which is a different thing entirely.
//!
//! (Until `webview_util::browser_args` dropped `--no-sandbox`, there was no
//! sandbox to escape from. That is fixed; the elevation is not, and it is
//! enough on its own to keep this window where it is.)
//!
//! Downloads are refused for the same reason: anything this process launches
//! inherits its token, and this window exists for reading event pages.

use std::sync::{Arc, Mutex};

use crate::models::error::{ErrorCategory, ErrorDto};
use crate::models::session::Region;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::native_webview::{self, WebviewOptions};
use crate::services::web_popup_service::{
    auth_url, ensure_token_cookies, mark_webview_profile_session, member_landing, region_web_host,
    session_web_token, webview_profile_matches,
};
use crate::services::webview_util::WEBVIEW_USER_AGENT;
use crate::services::{cookie_native, webview_nav};

pub const VIEW: &str = "bf-browser-view";

/// Set the toolbar's height and restack (no-op in native single-window mode).
pub fn set_chrome_height(_height: f64) {}

/// The session the open window was seeded from.
///
/// A browser holding one account's cookies must not be reused for another, so
/// `open` tears the window down when the session it is asked for differs.
static SESSION: Mutex<Option<String>> = Mutex::new(None);

/// Set when the toolbar reports for duty.
///
/// `Window::add_child` hands back a handle before the webview actually exists,
/// so a creation failure reaches us as nothing at all. This is how we notice.
static TOOLBAR_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Called by the toolbar once it has mounted.
pub fn toolbar_ready() {
    TOOLBAR_READY.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Origins we seed session cookies into.
///
/// The jar's cookies land on `.beanfun.com`, which already covers every event
/// subdomain the launcher is asked to reach. The region host is listed so its
/// host-only cookies come along too.
fn seed_hosts(host: &str) -> Vec<String> {
    vec![
        format!("https://{host}/"),
        "https://beanfun.com/".to_string(),
        "https://m.beanfun.com/".to_string(),
        "https://event.beanfun.com/".to_string(),
        "https://openid.beanfun.com/".to_string(),
        super::web_popup_service::login_cookie_origin(host).to_string(),
    ]
}

/// A toolbar shortcut. `key` is a translation key, resolved by the toolbar.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub key: String,
    pub url: String,
}

/// Strip `web_token` from a URL before it is shown or handed anywhere.
///
/// The `auth.aspx` hop carries the session's `bfWebToken` in its query string.
/// The old popups had no address bar, so it stayed out of sight; this one would
/// put it on screen, one screenshot away from being someone else's session. The
/// token has done its job by the time the page loads — beanfun answers on
/// cookies from then on — so the bar can lose it without losing the page.
fn redact(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return url.to_string();
    };
    if !parsed.query_pairs().any(|(k, _)| k == "web_token") {
        return url.to_string();
    }

    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "web_token")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    let mut out = parsed.clone();
    match kept.is_empty() {
        true => out.set_query(None),
        false => {
            out.query_pairs_mut().clear().extend_pairs(kept);
        }
    }
    out.to_string()
}

/// Domains this window navigates to itself. Everything else goes to the user's
/// own browser — see the module docs for why the line is drawn here.
const IN_SCOPE: [&str; 2] = ["beanfun.com", "gamania.com"];

/// Whether the window may follow `url` itself.
fn in_scope(url: &url::Url) -> bool {
    // The window is built on about:blank before its first real navigation.
    if url.scheme() == "about" {
        return true;
    }
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    url.host_str().is_some_and(|host| {
        let host = host.to_ascii_lowercase();
        IN_SCOPE
            .iter()
            // The dot matters: without it `notbeanfun.com` is in scope.
            .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    })
}

/// Hand a URL to the user's own browser and tell the toolbar it happened.
///
/// Silence here would read as the window being broken — the user clicks, and
/// nothing anywhere says why nothing moved.
fn hand_off(rt: &AppRuntime, url: &str, notice: &str) {
    if let Err(e) = crate::utils::shell_open::open_external_url(url) {
        tracing::warn!("browser: could not hand {url} to the system browser: {e}");
    }
    rt.emit(AppEvent::BrowserNotice(notice.to_string()));
}

/// Reject anything an address bar should not accept.
///
/// `javascript:` is the one that matters — typed into a bar it runs against
/// whatever origin is loaded, which is the console we are declining to ship.
/// `file:` and `data:` are refused on the same grounds.
pub fn sanitize_url(input: &str) -> Result<String, ErrorDto> {
    let trimmed = input.trim();
    let candidate = match trimmed.contains("://") {
        true => trimmed.to_string(),
        // A bare host is what people actually type.
        false => format!("https://{trimmed}"),
    };

    let parsed: url::Url = candidate.parse().map_err(|_| ErrorDto {
        code: "BROWSER_INVALID_URL".to_string(),
        message: format!("Not a URL: {trimmed}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ErrorDto {
            code: "BROWSER_BAD_SCHEME".to_string(),
            message: format!("Unsupported scheme: {}", parsed.scheme()),
            category: ErrorCategory::Process,
            details: None,
        });
    }

    Ok(parsed.to_string())
}

/// The shortcuts offered for a region.
///
/// Every entry is a URL the launcher already relies on elsewhere — this is not
/// the place to guess at addresses that may not exist.
pub fn bookmarks(region: &Region, token: &str) -> Vec<Bookmark> {
    let (host, region_path) = region_web_host(region);
    let mark = |key: &str, url: String| Bookmark {
        key: key.to_string(),
        url,
    };

    // No top-up here on purpose: paying leaves for a payment provider, which
    // this window will not follow. It keeps its own dedicated popup — see
    // `web_popup_service::open_gash_popup` — which is not scope-limited.
    let mut out = vec![mark(
        "browser.link.member",
        auth_url(host, region_path, "member", member_landing(region), token),
    )];

    match region {
        Region::TW => {
            out.push(mark(
                "browser.link.maplestory",
                "https://maplestory.beanfun.com/".to_string(),
            ));
            out.push(mark(
                "browser.link.exchange",
                "https://m.beanfun.com/Deposite".to_string(),
            ));
            out.push(mark(
                "browser.link.support",
                "https://tw.beanfun.com/customerservice/www/main.aspx".to_string(),
            ));
        }
        Region::HK => {
            out.push(mark(
                "browser.link.home",
                "https://bfweb.hk.beanfun.com/".to_string(),
            ));
            out.push(mark(
                "browser.link.support",
                "https://bfweb.hk.beanfun.com/newfaq/service_newBF.aspx".to_string(),
            ));
        }
    }

    out
}

pub fn current_session() -> Option<String> {
    SESSION.lock().ok().and_then(|s| s.clone())
}

fn push_nav(rt: &Arc<AppRuntime>, url: String, loading: bool) {
    rt.emit(AppEvent::BrowserNav {
        url: redact(&url),
        title: String::new(),
        can_go_back: false,
        can_go_forward: false,
        loading,
    });
    let rt_c = rt.clone();
    rt.spawn_blocking(move || {
        if let Ok(state) = webview_nav::nav_state(VIEW) {
            rt_c.emit(AppEvent::BrowserNav {
                url: redact(&state.url),
                title: state.title,
                can_go_back: state.can_go_back,
                can_go_forward: state.can_go_forward,
                loading,
            });
        }
    });
}

pub async fn open(
    session_id: String,
    target: Option<String>,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    let state = &rt.state;
    let ss = state.require_session(&session_id).await?;
    let region = crate::services::web_popup_service::session_region(&ss, state).await;
    let (host, region_path) = region_web_host(&region);
    let token = session_web_token(&ss, &region).await;

    let landing = match target {
        Some(raw) => sanitize_url(&raw)?,
        None => auth_url(host, region_path, "member", member_landing(&region), &token),
    };

    let reusable = SESSION
        .lock()
        .map(|s| s.as_deref() == Some(session_id.as_str()))
        .unwrap_or(false)
        && webview_profile_matches(&session_id);

    if native_webview::exists(VIEW) {
        if reusable {
            let _ = webview_nav::navigate(VIEW, &landing);
            native_webview::show(VIEW);
            return Ok(());
        }
        let _ = tokio::task::spawn_blocking(|| cookie_native::clear_cookies_native(VIEW)).await;
        native_webview::close(VIEW);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }

    let browser_args = crate::services::webview_util::browser_args(state).await;
    if let Ok(mut held) = SESSION.lock() {
        *held = Some(session_id.clone());
    }

    let rt_nav = rt.clone();
    let on_nav: native_webview::NavigationHandler = Arc::new(move |raw| {
        if let Ok(u) = raw.parse::<url::Url>() {
            if in_scope(&u) {
                return true;
            }
            hand_off(&rt_nav, raw, "browser.notice.opened_externally");
            return false;
        }
        true
    });

    let rt_load = rt.clone();
    let on_load: native_webview::PageLoadHandler = Arc::new(move |url, loading| {
        push_nav(&rt_load, url, loading);
    });

    let auto_fit_js =
        crate::services::web_popup_service::build_auto_fit_script(980, 1320, 680, 900);
    let fit_passes = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let on_msg: native_webview::MessageHandler = Arc::new(move |cmd, args| {
        if cmd == "__auto_fit" {
            if fit_passes.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 4 {
                return;
            }
            let w = args.get("width").and_then(|v| v.as_f64()).unwrap_or(1120.0) as i32;
            let h = args.get("height").and_then(|v| v.as_f64()).unwrap_or(780.0) as i32;
            native_webview::resize(VIEW, w.clamp(960, 1320), h.clamp(660, 900));
        }
    });

    native_webview::open_window(WebviewOptions {
        label: VIEW.to_string(),
        title: "Beanfun".to_string(),
        url: "about:blank".to_string(),
        width: 1120,
        height: 780,
        resizable: true,
        visible: false,
        user_data_folder: Some(rt.dirs.data_dir.join("EBWebView")),
        browser_args,
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        init_script: Some(format!(
            "{}\n{auto_fit_js}",
            crate::services::web_popup_service::KEEP_LINKS_IN_WINDOW
        )),
        block_downloads: true,
        on_message: Some(on_msg),
        on_navigation: Some(on_nav),
        on_page_load: Some(on_load),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "BROWSER_WINDOW_FAILED".to_string(),
        message: format!("Failed to create browser window: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    let _ = cookie_native::register_new_window_handler(VIEW);
    let mut seed = cookie_native::cookies_from_jar(
        &ss.cookie_jar,
        &seed_hosts(host)
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    ensure_token_cookies(&mut seed, host, &token);
    let _ = cookie_native::clear_and_seed_cookies_native(VIEW, &seed);
    mark_webview_profile_session(Some(&session_id));

    let bootstrap = auth_url(host, region_path, "member", member_landing(&region), &token);
    let needs_bootstrap = landing != bootstrap;
    let nav_rx = cookie_native::on_navigation_completed(VIEW).ok();
    let _ = webview_nav::navigate(VIEW, &bootstrap);

    rt.spawn(async move {
        match nav_rx {
            Some(rx) => {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(8), rx).await;
            }
            None => tokio::time::sleep(std::time::Duration::from_millis(1200)).await,
        }
        if needs_bootstrap {
            let nav_rx2 = cookie_native::on_navigation_completed(VIEW).ok();
            let _ = webview_nav::navigate(VIEW, &landing);
            if let Some(rx2) = nav_rx2 {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(6), rx2).await;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(260)).await;
        native_webview::show(VIEW);
    });

    Ok(())
}

pub async fn close() {
    if native_webview::exists(VIEW) {
        let _ = tokio::task::spawn_blocking(|| cookie_native::clear_cookies_native(VIEW)).await;
        native_webview::close(VIEW);
    }
    if let Ok(mut held) = SESSION.lock() {
        *held = None;
    }
    mark_webview_profile_session(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_host_becomes_https() {
        assert_eq!(
            sanitize_url("tw.beanfun.com").unwrap(),
            "https://tw.beanfun.com/"
        );
    }

    #[test]
    fn keeps_path_and_query() {
        let url = sanitize_url("https://maplestory-event.beanfun.com/Event/E1/Index?a=1").unwrap();
        assert_eq!(
            url,
            "https://maplestory-event.beanfun.com/Event/E1/Index?a=1"
        );
    }

    #[test]
    fn refuses_script_and_file_schemes() {
        assert!(sanitize_url("javascript:alert(document.cookie)").is_err());
        assert!(sanitize_url("file:///C:/Windows/win.ini").is_err());
        assert!(sanitize_url("data:text/html,<script>1</script>").is_err());
    }

    #[test]
    fn web_token_never_reaches_the_address_bar() {
        let shown = redact(
            "https://tw.beanfun.com/TW/auth.aspx?channel=member&page_and_query=index_new.aspx&web_token=SECRET",
        );
        assert!(!shown.contains("SECRET"));
        assert!(shown.contains("channel=member"));
        assert!(shown.contains("page_and_query=index_new.aspx"));
    }

    #[test]
    fn redaction_leaves_ordinary_urls_alone() {
        let url = "https://maplestory-event.beanfun.com/Event/E1/Index?a=1";
        assert_eq!(redact(url), url);
    }

    #[test]
    fn scope_covers_beanfun_and_gamania_subdomains() {
        for url in [
            "https://tw.beanfun.com/TW/index.aspx",
            "https://maplestory-event.beanfun.com/Event/E1/Index",
            "https://beanfun.com/",
            "https://galaxy.games.gamania.com/webapi",
        ] {
            assert!(in_scope(&url.parse().unwrap()), "{url} should be in scope");
        }
    }

    #[test]
    fn scope_is_not_fooled_by_a_lookalike_domain() {
        for url in [
            "https://notbeanfun.com/",
            "https://beanfun.com.evil.example/",
            "https://example.com/beanfun.com",
        ] {
            assert!(!in_scope(&url.parse().unwrap()), "{url} should be out");
        }
    }

    #[test]
    fn bookmarks_are_region_specific() {
        let tw: Vec<String> = bookmarks(&Region::TW, "t")
            .into_iter()
            .map(|b| b.key)
            .collect();
        let hk: Vec<String> = bookmarks(&Region::HK, "t")
            .into_iter()
            .map(|b| b.key)
            .collect();
        assert!(tw.contains(&"browser.link.exchange".to_string()));
        assert!(!hk.contains(&"browser.link.exchange".to_string()));
        assert!(hk.contains(&"browser.link.support".to_string()));
        // Paying leaves the allowlist, so it is not offered here.
        assert!(!tw.contains(&"browser.link.topup".to_string()));
    }
}
