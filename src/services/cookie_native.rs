//! Native WebView2 COM interop for cookie seeding and popup handling (zero Tauri).

use std::sync::Arc;

/// A cookie to seed into WebView2: (name, value, domain, path).
pub type SeedCookie = (String, String, String, String);

/// Called with the URL when a `chrome-extension://` page asks to open.
pub type ExtensionPageOpener = Arc<dyn Fn(String) + Send + Sync>;

#[cfg(target_os = "windows")]
pub fn seed_cookies_native(label: &str, cookies: &[SeedCookie]) -> Result<(), String> {
    if cookies.is_empty() {
        return Ok(());
    }
    let cookies_owned: Vec<SeedCookie> = cookies.to_vec();
    let count = crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows_core::Interface;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let core2: ICoreWebView2_2 =
                core.cast().map_err(|e| format!("ICoreWebView2_2: {e}"))?;
            let cookie_manager: ICoreWebView2CookieManager = core2
                .CookieManager()
                .map_err(|e| format!("CookieManager: {e}"))?;

            let mut count = 0usize;
            for (name, value, domain, path) in &cookies_owned {
                let h_name = windows_core::HSTRING::from(name.as_str());
                let h_value = windows_core::HSTRING::from(value.as_str());
                let h_domain = windows_core::HSTRING::from(domain.as_str());
                let h_path = windows_core::HSTRING::from(path.as_str());
                match cookie_manager.CreateCookie(&h_name, &h_value, &h_domain, &h_path) {
                    Ok(cookie) => {
                        let _ = cookie.SetIsSecure(true);
                        let _ = cookie_manager.AddOrUpdateCookie(&cookie);
                        count += 1;
                    }
                    Err(e) => tracing::warn!("CreateCookie failed for {name}: {e}"),
                }
            }
            Ok(count)
        }
    })?;
    tracing::info!("seed_cookies_native: seeded {count} cookies");
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn seed_cookies_native(_label: &str, _cookies: &[SeedCookie]) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn clear_cookies_native(label: &str) -> Result<(), String> {
    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows_core::Interface;

        unsafe {
            controller
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_2>())
                .and_then(|core2| core2.CookieManager())
                .and_then(|manager| manager.DeleteAllCookies())
                .map_err(|e| format!("DeleteAllCookies failed: {e}"))
        }
    })
}

#[cfg(not(target_os = "windows"))]
pub fn clear_cookies_native(_label: &str) -> Result<(), String> {
    Ok(())
}

/// Atomically wipe all cookies in the shared WebView2 profile and seed the
/// requested session's cookies on the same `ICoreWebView2CookieManager` pipe
/// so no stale cookies from another logged-in account survive.
#[cfg(target_os = "windows")]
pub fn clear_and_seed_cookies_native(label: &str, cookies: &[SeedCookie]) -> Result<(), String> {
    let cookies_owned: Vec<SeedCookie> = cookies.to_vec();
    let count = crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows_core::Interface;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let core2: ICoreWebView2_2 =
                core.cast().map_err(|e| format!("ICoreWebView2_2: {e}"))?;
            let cookie_manager: ICoreWebView2CookieManager = core2
                .CookieManager()
                .map_err(|e| format!("CookieManager: {e}"))?;

            let _ = cookie_manager.DeleteAllCookies();

            let mut count = 0usize;
            for (name, value, domain, path) in &cookies_owned {
                let h_name = windows_core::HSTRING::from(name.as_str());
                let h_value = windows_core::HSTRING::from(value.as_str());
                let h_domain = windows_core::HSTRING::from(domain.as_str());
                let h_path = windows_core::HSTRING::from(path.as_str());
                match cookie_manager.CreateCookie(&h_name, &h_value, &h_domain, &h_path) {
                    Ok(cookie) => {
                        let _ = cookie.SetIsSecure(true);
                        let _ = cookie_manager.AddOrUpdateCookie(&cookie);
                        count += 1;
                    }
                    Err(e) => tracing::warn!("CreateCookie failed for {name}: {e}"),
                }
            }
            Ok(count)
        }
    })?;
    tracing::info!("clear_and_seed_cookies_native: cleared profile and seeded {count} cookies");
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn clear_and_seed_cookies_native(_label: &str, _cookies: &[SeedCookie]) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn register_new_window_handler(label: &str) -> Result<(), String> {
    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let core_for_nav = core.clone();

            let handler = webview2_com::NewWindowRequestedEventHandler::create(Box::new(
                move |_sender, args| -> windows_core::Result<()> {
                    if let Some(args) = args {
                        let mut uri = windows_core::PWSTR::null();
                        args.Uri(&mut uri)?;
                        let url = uri.to_string().unwrap_or_default();
                        if !uri.is_null() {
                            windows_core::imp::CoTaskMemFree(uri.as_ptr() as _);
                        }
                        if !url.is_empty() && url != "about:blank" {
                            if url.starts_with("https://") {
                                let h_url = windows_core::HSTRING::from(url.as_str());
                                let _ = core_for_nav.Navigate(&h_url);
                            } else {
                                tracing::warn!(
                                    "register_new_window_handler: blocked non-HTTPS popup URL"
                                );
                            }
                        }
                        args.SetHandled(true)?;
                    }
                    Ok(())
                },
            ));

            let mut token: i64 = 0;
            core.add_NewWindowRequested(&handler, &mut token)
                .map_err(|e| format!("add_NewWindowRequested: {e}"))?;
            Ok(())
        }
    })
}

#[cfg(not(target_os = "windows"))]
pub fn register_new_window_handler(_label: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn register_external_uri_handler<F>(label: &str, on_launch: F) -> Result<(), String>
where
    F: Fn(&str, &str) + Send + Sync + 'static,
{
    let on_launch = Arc::new(on_launch);
    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows_core::Interface;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let core18: ICoreWebView2_18 = core
                .cast()
                .map_err(|e| format!("ICoreWebView2_18 unavailable: {e}"))?;

            let cb = on_launch.clone();
            let handler = webview2_com::LaunchingExternalUriSchemeEventHandler::create(Box::new(
                move |_sender, args| -> windows_core::Result<()> {
                    if let Some(args) = args {
                        let mut uri = windows_core::PWSTR::null();
                        args.Uri(&mut uri)?;
                        let url = uri.to_string().unwrap_or_default();
                        if !uri.is_null() {
                            windows_core::imp::CoTaskMemFree(uri.as_ptr() as _);
                        }
                        let mut origin_raw = windows_core::PWSTR::null();
                        let _ = args.InitiatingOrigin(&mut origin_raw);
                        let origin = if !origin_raw.is_null() {
                            let s = origin_raw.to_string().unwrap_or_default();
                            windows_core::imp::CoTaskMemFree(origin_raw.as_ptr() as _);
                            s
                        } else {
                            String::new()
                        };
                        args.SetCancel(true)?;
                        if !url.is_empty() {
                            tracing::info!(
                                origin = %origin,
                                "intercepted external-scheme launch"
                            );
                            cb(&origin, &url);
                        }
                    }
                    Ok(())
                },
            ));

            let mut token: i64 = 0;
            core18
                .add_LaunchingExternalUriScheme(&handler, &mut token)
                .map_err(|e| format!("add_LaunchingExternalUriScheme: {e}"))?;
            Ok(())
        }
    })
}

#[cfg(not(target_os = "windows"))]
pub fn register_external_uri_handler<F>(_label: &str, _on_launch: F) -> Result<(), String>
where
    F: Fn(&str, &str) + Send + Sync + 'static,
{
    Err("external-uri interception is only supported on Windows".to_string())
}

#[cfg(target_os = "windows")]
pub fn register_native_popup_handler(
    label: &str,
    extension_pages: Option<ExtensionPageOpener>,
) -> Result<(), String> {
    let owner = label.to_string();
    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;

            let handler = webview2_com::NewWindowRequestedEventHandler::create(Box::new(
                move |_sender, args| -> windows_core::Result<()> {
                    if let Some(args) = args {
                        let mut uri = windows_core::PWSTR::null();
                        let _ = args.Uri(&mut uri);
                        let url = uri.to_string().unwrap_or_default();
                        if !uri.is_null() {
                            windows_core::imp::CoTaskMemFree(uri.as_ptr() as _);
                        }
                        if url.starts_with("chrome-extension://") {
                            if let Some(open) = &extension_pages {
                                args.SetHandled(true)?;
                                tracing::info!(
                                    "NewWindowRequested on {owner} -> hosting extension page: {url}"
                                );
                                open(url);
                                return Ok(());
                            }
                        }
                        args.SetHandled(false)?;
                    }
                    Ok(())
                },
            ));

            let mut token: i64 = 0;
            core.add_NewWindowRequested(&handler, &mut token)
                .map_err(|e| format!("add_NewWindowRequested: {e}"))?;
            Ok(())
        }
    })
}

#[cfg(not(target_os = "windows"))]
pub fn register_native_popup_handler(
    _label: &str,
    _extension_pages: Option<ExtensionPageOpener>,
) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn close_window_when_page_asks(label: &str) -> Result<(), String> {
    let target = label.to_string();
    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use webview2_com::WindowCloseRequestedEventHandler;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let label_for_close = target.clone();
            let handler = WindowCloseRequestedEventHandler::create(Box::new(
                move |_sender, _args| -> windows_core::Result<()> {
                    let lbl = label_for_close.clone();
                    std::thread::spawn(move || {
                        crate::services::native_webview::close(&lbl);
                    });
                    Ok(())
                },
            ));
            let mut token: i64 = 0;
            let _ = core.add_WindowCloseRequested(&handler, &mut token);
            Ok(())
        }
    })
}

#[cfg(not(target_os = "windows"))]
pub fn close_window_when_page_asks(_label: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn on_navigation_completed(
    label: &str,
) -> Result<tokio::sync::oneshot::Receiver<bool>, String> {
    use std::sync::Mutex;

    let (nav_tx, nav_rx) = tokio::sync::oneshot::channel::<bool>();
    let nav_tx = Arc::new(Mutex::new(Some(nav_tx)));

    crate::services::native_webview::with_controller(label, move |controller| {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;

        unsafe {
            let core: ICoreWebView2 = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let tx_cb = nav_tx.clone();
            let handler = webview2_com::NavigationCompletedEventHandler::create(Box::new(
                move |_sender, args| -> windows_core::Result<()> {
                    let ok = args
                        .map(|a| {
                            let mut success = windows_core::BOOL(0);
                            let _ = a.IsSuccess(&mut success);
                            success.as_bool()
                        })
                        .unwrap_or(true);
                    if let Some(s) = tx_cb.lock().unwrap().take() {
                        let _ = s.send(ok);
                    }
                    Ok(())
                },
            ));
            let mut token: i64 = 0;
            core.add_NavigationCompleted(&handler, &mut token)
                .map_err(|e| format!("add_NavigationCompleted: {e}"))?;
            Ok(())
        }
    })?;

    Ok(nav_rx)
}

#[cfg(not(target_os = "windows"))]
pub fn on_navigation_completed(
    _label: &str,
) -> Result<tokio::sync::oneshot::Receiver<bool>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(true);
    Ok(rx)
}

/// Build a list of `SeedCookie` tuples from a reqwest cookie jar.
pub fn cookies_from_jar(cookie_jar: &Arc<reqwest::cookie::Jar>, hosts: &[&str]) -> Vec<SeedCookie> {
    use reqwest::cookie::CookieStore;

    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for host in hosts {
        let jar_url: url::Url = match host.parse() {
            Ok(u) => u,
            Err(_) => continue,
        };

        let cookie_header = match cookie_jar.cookies(&jar_url) {
            Some(h) => h,
            None => continue,
        };

        let header_str = match cookie_header.to_str() {
            Ok(s) => s.to_string(),
            Err(_) => continue,
        };

        let domain = jar_url
            .host_str()
            .map(|h| {
                let clean = h.trim_start_matches("www.");
                if clean.starts_with('.') {
                    clean.to_string()
                } else {
                    format!(".{clean}")
                }
            })
            .unwrap_or_else(|| ".beanfun.com".to_string());

        for pair in header_str.split(';') {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            if let Some((name, value)) = pair.split_once('=') {
                let name = name.trim().to_string();
                let value = value.trim().to_string();
                let key = format!("{}@{}", name, domain);
                if seen.insert(key) {
                    result.push((name, value, domain.clone(), "/".to_string()));
                }
            }
        }
    }

    result
}
