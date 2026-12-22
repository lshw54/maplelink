//! Beanfun WebView2 popup windows (gash top-up, member center, customer
//! service, authenticated report pages, generic public pages) — pure Win32 +
//! WebView2 COM (zero Tauri).

use std::sync::{Arc, Mutex};

use reqwest::cookie::CookieStore;

use crate::models::app_state::AppState;
use crate::models::error::{ErrorCategory, ErrorDto};
use crate::models::session::Region;
use crate::models::session_state::SessionState;
use crate::runtime::AppRuntime;
use crate::services::cookie_native;
use crate::services::native_webview::{self, WebviewOptions};
use crate::services::webview_util::WEBVIEW_USER_AGENT;

/// Tracks which `session_id` currently owns cookies in the shared `EBWebView`
/// profile on disk. Any popup that writes or clears cookies updates this so an
/// already-open `beanfun-browser` never reuses cookies polluted by another tab.
static SHARED_WEBVIEW_SESSION: Mutex<Option<String>> = Mutex::new(None);

pub fn mark_webview_profile_session(session_id: Option<&str>) {
    if let Ok(mut held) = SHARED_WEBVIEW_SESSION.lock() {
        *held = session_id.map(str::to_string);
    }
}

pub fn webview_profile_matches(session_id: &str) -> bool {
    SHARED_WEBVIEW_SESSION
        .lock()
        .map(|s| s.as_deref() == Some(session_id))
        .unwrap_or(false)
}

pub const KEEP_LINKS_IN_WINDOW: &str = r#"
(function () {
  document.addEventListener('click', function (e) {
    for (var n = e.target; n; n = n.parentElement) {
      if (n.tagName !== 'A') continue;
      if (n.target === '_blank' && /^https?:\/\//i.test(n.href || '')) n.target = '_top';
      return;
    }
  }, true);
})();
"#;

/// Build an init script that measures the loaded web page's natural layout
/// dimensions (once past `about:blank` and intermediate `auth.aspx` hops) and
/// notifies Rust via `__maplelinkInvoke('__auto_fit', { width, height })` so
/// the popup auto-adjusts to match the page cleanly without fighting manual
/// user resizing.
pub fn build_auto_fit_script(min_w: i32, max_w: i32, min_h: i32, max_h: i32) -> String {
    format!(
        r#"
(function () {{
  if (window !== window.top) return;
  function shouldSkip() {{
    var href = (location.href || '').toLowerCase();
    if (!href || href === 'about:blank') return true;
    if (href.indexOf('/auth.aspx') !== -1) return true;
    return false;
  }}
  function measureAndFit() {{
    if (shouldSkip() || !document.body || !window.__maplelinkInvoke) return;
    try {{
      var bestW = 0;
      var selectors = ['table[width]', '#wrapper', '#container', '#main', '.container', '.wrapper', '.main'];
      for (var i = 0; i < selectors.length; i++) {{
        var el = document.querySelector(selectors[i]);
        if (el) {{
          var r = el.getBoundingClientRect();
          if (r.width >= 480 && r.width > bestW) bestW = Math.ceil(r.width);
        }}
      }}
      var docW = Math.max(
        document.documentElement ? document.documentElement.scrollWidth : 0,
        document.body ? document.body.scrollWidth : 0
      );
      var contentW = bestW > 0 ? Math.max(bestW, Math.min(docW, bestW + 80)) : docW;
      var contentH = Math.max(
        document.body ? document.body.scrollHeight : 0,
        document.documentElement ? document.documentElement.scrollHeight : 0
      );
      if (contentW < 300 || contentH < 200) return;
      var w = Math.min(Math.max(Math.ceil(contentW + 36), {min_w}), {max_w});
      var h = Math.min(Math.max(Math.ceil(contentH + 40), {min_h}), {max_h});
      window.__maplelinkInvoke('__auto_fit', {{ width: w, height: h }});
    }} catch (e) {{}}
  }}
  document.addEventListener('DOMContentLoaded', function () {{ setTimeout(measureAndFit, 120); }});
  window.addEventListener('load', function () {{ setTimeout(measureAndFit, 260); }});
}})();
"#
    )
}

/// Extract `bfWebToken` from `cookie_jar` for the session's OWN `region`
/// (never global `config.region`, which may belong to another logged-in tab).
pub fn web_token_from_jar(cookie_jar: &Arc<reqwest::cookie::Jar>, region: &Region) -> String {
    let host = super::beanfun_service::url_host(region);
    let origins = [
        format!("https://{host}/"),
        "https://beanfun.com/".to_string(),
    ];
    for origin in &origins {
        let Ok(jar_url) = origin.parse::<url::Url>() else {
            continue;
        };
        if let Some(tok) = cookie_jar
            .cookies(&jar_url)
            .and_then(|h: reqwest::header::HeaderValue| {
                h.to_str().ok().and_then(|s: &str| {
                    s.split(';')
                        .find_map(|c: &str| c.trim().strip_prefix("bfWebToken=").map(String::from))
                })
            })
            .filter(|v| !v.is_empty())
        {
            return tok;
        }
    }
    String::new()
}

/// Resolve the active `bfWebToken` for `ss` using its own region, falling back
/// to the token captured on `ss.session` if the jar lookup returned empty.
pub async fn session_web_token(ss: &SessionState, region: &Region) -> String {
    let from_jar = web_token_from_jar(&ss.cookie_jar, region);
    if !from_jar.is_empty() {
        return from_jar;
    }
    ss.session
        .read()
        .await
        .as_ref()
        .map(|s| s.token.clone())
        .unwrap_or_default()
}

/// Ensure `bfWebToken` is present in `cookies` for both the region host and
/// `.beanfun.com` when we have a non-empty token.
pub fn ensure_token_cookies(cookies: &mut Vec<cookie_native::SeedCookie>, host: &str, token: &str) {
    if token.is_empty() {
        return;
    }
    let mut domains = vec![format!(".{host}"), ".beanfun.com".to_string()];
    if host == super::beanfun_service::TW_HOST {
        domains.push(".games.gamania.com".to_string());
    }
    for domain in domains {
        let exists = cookies
            .iter()
            .any(|(n, _, d, _)| n == "bfWebToken" && d == &domain);
        if !exists {
            cookies.push((
                "bfWebToken".to_string(),
                token.to_string(),
                domain,
                "/".to_string(),
            ));
        }
    }
}

pub fn region_web_host(region: &Region) -> (&'static str, &'static str) {
    let path = match region {
        Region::HK => "HK",
        Region::TW => "TW",
    };
    (super::beanfun_service::url_host(region), path)
}

pub(super) fn login_cookie_origin(host: &str) -> &'static str {
    if host == super::beanfun_service::TW_HOST {
        super::beanfun_service::TW_LOGIN
    } else {
        "https://login.beanfun.com/"
    }
}

pub async fn session_region(ss: &SessionState, state: &AppState) -> Region {
    match ss.session.read().await.as_ref() {
        Some(s) => s.region.clone(),
        None => state.config.read().await.region.clone(),
    }
}

pub fn member_landing(region: &Region) -> &'static str {
    match region {
        Region::HK => "default.aspx?service_code=999999&service_region=T0",
        Region::TW => "index_new.aspx",
    }
}

pub fn auth_url(
    host: &str,
    region_path: &str,
    channel: &str,
    page_and_query: &str,
    token: &str,
) -> String {
    format!(
        "https://{host}/{region_path}/auth.aspx?channel={channel}&page_and_query={}&web_token={}",
        urlencoding::encode(page_and_query),
        urlencoding::encode(token)
    )
}

pub async fn open_gash_popup(session_id: String, rt: Arc<AppRuntime>) -> Result<(), ErrorDto> {
    use reqwest::header;

    let state = &rt.state;
    let ss = state.require_session(&session_id).await?;
    let label = "gash-popup";

    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }

    let region = session_region(&ss, state).await;
    let (host, region_path) = region_web_host(&region);

    let warmup_url = format!("https://{host}/{region_path}/auth.aspx");
    let _ = ss
        .http_client
        .get(&warmup_url)
        .header(header::USER_AGENT, WEBVIEW_USER_AGENT)
        .send()
        .await;

    let token = session_web_token(&ss, &region).await;
    let gash_url = auth_url(
        host,
        region_path,
        "gash",
        "default.aspx?service_code=999999&service_region=T0",
        &token,
    );

    let mut seed_cookies = cookie_native::cookies_from_jar(
        &ss.cookie_jar,
        &[
            &format!("https://{host}/"),
            "https://beanfun.com/",
            "https://m.beanfun.com/",
            "https://event.beanfun.com/",
            "https://openid.beanfun.com/",
            login_cookie_origin(host),
        ],
    );
    ensure_token_cookies(&mut seed_cookies, host, &token);

    let auto_fit_js = build_auto_fit_script(780, 1240, 520, 880);
    let init_script = format!(
        r#"
    (() => {{
        Object.defineProperty(navigator, 'webdriver', {{get: () => false}});
        Object.defineProperty(navigator, 'plugins',   {{get: () => [1,2,3,4,5]}});
        Object.defineProperty(navigator, 'languages', {{get: () => ['zh-TW','zh','en-US']}});
        Object.defineProperty(navigator, 'hardwareConcurrency', {{get: () => 8}});
    }})();
    {KEEP_LINKS_IN_WINDOW}
    {auto_fit_js}
    "#
    );

    let browser_args = crate::services::webview_util::browser_args(state).await;
    let fit_passes = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let on_msg: native_webview::MessageHandler = Arc::new(move |cmd, args| {
        if cmd == "__auto_fit" || cmd == "resize_gash_popup" {
            if fit_passes.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 3 {
                return;
            }
            let w = args.get("width").and_then(|v| v.as_f64()).unwrap_or(920.0) as i32;
            let h = args.get("height").and_then(|v| v.as_f64()).unwrap_or(640.0) as i32;
            native_webview::resize("gash-popup", w.clamp(760, 1240), h.clamp(500, 880));
        }
    });

    let on_nav_gash: native_webview::NavigationHandler = Arc::new(|raw| {
        raw == "about:blank" || raw.parse::<url::Url>().is_ok_and(|u| u.scheme() == "https")
    });

    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title: "Beanfun 儲值與購點".to_string(),
        url: "about:blank".to_string(),
        width: 920,
        height: 640,
        resizable: true,
        visible: false,
        user_data_folder: Some(rt.dirs.data_dir.clone()),
        browser_args,
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        init_script: Some(init_script),
        block_unmanaged_popups: false,
        on_message: Some(on_msg),
        on_navigation: Some(on_nav_gash),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "SYS_POPUP_FAILED".to_string(),
        message: format!("Failed to open gash popup: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    let _ = cookie_native::register_new_window_handler(label);
    let _ = cookie_native::clear_and_seed_cookies_native(label, &seed_cookies);
    mark_webview_profile_session(Some(&session_id));
    let nav_rx = cookie_native::on_navigation_completed(label).ok();
    let _ = native_webview::navigate(label, &gash_url);

    rt.spawn(async move {
        if let Some(rx) = nav_rx {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), rx).await;
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        native_webview::show(label);
    });

    Ok(())
}

pub async fn open_customer_service(
    session_id: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    let state = &rt.state;
    let region = match state.get_session(&session_id).await {
        Some(ss) => session_region(&ss, state).await,
        None => state.config.read().await.region.clone(),
    };
    let url = match region {
        Region::HK => "https://bfweb.hk.beanfun.com/newfaq/service_newBF.aspx",
        Region::TW => "https://tw.beanfun.com/customerservice/www/main.aspx",
    }
    .to_string();

    crate::services::browser_window::open(session_id, Some(url), rt).await
}

pub async fn open_auth_popup(
    session_id: String,
    url: String,
    title: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    if !url
        .parse::<url::Url>()
        .is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
    {
        return Err(ErrorDto {
            code: "SYS_INVALID_URL".to_string(),
            message: format!("Invalid or non-HTTPS auth popup URL: {url}"),
            category: ErrorCategory::Process,
            details: None,
        });
    }
    let state = &rt.state;
    let ss = state.require_session(&session_id).await?;
    let label = "auth-popup";

    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }

    let region = session_region(&ss, state).await;
    let (host, _) = region_web_host(&region);
    let token = session_web_token(&ss, &region).await;
    let mut seed_cookies = cookie_native::cookies_from_jar(
        &ss.cookie_jar,
        &[
            &format!("https://{host}/"),
            "https://beanfun.com/",
            "https://event.beanfun.com/",
            "https://m.beanfun.com/",
            "https://openid.beanfun.com/",
            login_cookie_origin(host),
        ],
    );
    ensure_token_cookies(&mut seed_cookies, host, &token);

    let browser_args = crate::services::webview_util::browser_args(state).await;
    let auto_fit_js = build_auto_fit_script(800, 1260, 560, 880);
    let fit_passes = Arc::new(std::sync::atomic::AtomicU8::new(0));
    let on_msg: native_webview::MessageHandler = Arc::new(move |cmd, args| {
        if cmd == "__auto_fit" {
            if fit_passes.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 3 {
                return;
            }
            let w = args.get("width").and_then(|v| v.as_f64()).unwrap_or(1024.0) as i32;
            let h = args.get("height").and_then(|v| v.as_f64()).unwrap_or(720.0) as i32;
            native_webview::resize("auth-popup", w.clamp(780, 1260), h.clamp(540, 880));
        }
    });
    let on_nav_auth: native_webview::NavigationHandler = Arc::new(|raw| {
        raw == "about:blank" || raw.parse::<url::Url>().is_ok_and(|u| u.scheme() == "https")
    });
    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title: title.clone(),
        url: "about:blank".to_string(),
        width: 1024,
        height: 720,
        resizable: true,
        visible: false,
        user_data_folder: Some(rt.dirs.data_dir.clone()),
        browser_args,
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        init_script: Some(format!("{KEEP_LINKS_IN_WINDOW}\n{auto_fit_js}")),
        block_unmanaged_popups: false,
        on_message: Some(on_msg),
        on_navigation: Some(on_nav_auth),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "SYS_POPUP_FAILED".to_string(),
        message: format!("Failed to open auth popup: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    let _ = cookie_native::register_new_window_handler(label);
    let _ = cookie_native::clear_and_seed_cookies_native(label, &seed_cookies);
    mark_webview_profile_session(Some(&session_id));
    let nav_rx = cookie_native::on_navigation_completed(label).ok();
    let _ = native_webview::navigate(label, &url);

    rt.spawn(async move {
        if let Some(rx) = nav_rx {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), rx).await;
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        }
        native_webview::show(label);
    });

    Ok(())
}

pub async fn open_web_popup(
    url: String,
    title: String,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    let label = "web-popup";
    if !url
        .parse::<url::Url>()
        .is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
    {
        return Err(ErrorDto {
            code: "SYS_INVALID_URL".to_string(),
            message: format!("Invalid or non-HTTPS URL: {url}"),
            category: ErrorCategory::Process,
            details: None,
        });
    }

    if native_webview::exists(label) {
        native_webview::close(label);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }

    // Isolate unauthenticated public popups in an InPrivate temp profile so
    // they can never access another account's persisted bfWebToken cookies.
    let temp_dir = std::env::temp_dir()
        .join("MapleLink")
        .join("web-popup-incognito")
        .join(uuid::Uuid::new_v4().to_string());
    let _ = std::fs::create_dir_all(&temp_dir);
    let cleanup_dir = temp_dir.clone();

    let on_nav: native_webview::NavigationHandler = Arc::new(|raw| {
        raw == "about:blank" || raw.parse::<url::Url>().is_ok_and(|u| u.scheme() == "https")
    });

    let browser_args = crate::services::webview_util::browser_args(&rt.state).await;
    native_webview::open_window(WebviewOptions {
        label: label.to_string(),
        title,
        url,
        width: 800,
        height: 600,
        resizable: true,
        visible: true,
        incognito: true,
        user_data_folder: Some(temp_dir),
        browser_args,
        user_agent: Some(WEBVIEW_USER_AGENT.to_string()),
        on_navigation: Some(on_nav),
        ..Default::default()
    })
    .map_err(|e| ErrorDto {
        code: "SYS_POPUP_FAILED".to_string(),
        message: format!("Failed to open popup: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })?;

    rt.spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if !native_webview::exists(label) {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let _ = std::fs::remove_dir_all(&cleanup_dir);
                break;
            }
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_token_resolves_per_session_region_independently() {
        let hk_jar = Arc::new(reqwest::cookie::Jar::default());
        let tw_jar = Arc::new(reqwest::cookie::Jar::default());

        let hk_url: url::Url = format!(
            "https://{}/",
            crate::services::beanfun_service::url_host(&Region::HK)
        )
        .parse()
        .unwrap();
        let tw_url: url::Url = format!(
            "https://{}/",
            crate::services::beanfun_service::url_host(&Region::TW)
        )
        .parse()
        .unwrap();

        hk_jar.add_cookie_str("bfWebToken=HK_TOKEN_123; Path=/", &hk_url);
        tw_jar.add_cookie_str("bfWebToken=TW_TOKEN_456; Path=/", &tw_url);

        assert_eq!(web_token_from_jar(&hk_jar, &Region::HK), "HK_TOKEN_123");
        assert_eq!(web_token_from_jar(&tw_jar, &Region::TW), "TW_TOKEN_456");
        // Querying the wrong region must not leak across jars
        assert_eq!(web_token_from_jar(&hk_jar, &Region::TW), "");
        assert_eq!(web_token_from_jar(&tw_jar, &Region::HK), "");
    }
}
