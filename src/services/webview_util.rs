//! Shared WebView2 helpers used by the native popup auth flows.

use crate::models::app_state::AppState;
use crate::services::cookie_native::SeedCookie;

/// User-Agent for WebView2 windows and HTTP requests.
pub const WEBVIEW_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

/// Browser flags for every native WebView2 popup we open.
pub async fn browser_args(state: &AppState) -> String {
    let (wanted_proxy, disable_hw_accel) = {
        let cfg = state.config.read().await;
        (cfg.webview_via_proxy, cfg.disable_hardware_acceleration)
    };
    let port = match wanted_proxy {
        true => crate::services::local_proxy::start().await,
        false => None,
    };
    build_browser_args(port, disable_hw_accel)
}

/// Compose Chromium/WebView2 command-line flags from proxy and GPU settings.
pub fn build_browser_args(proxy_port: Option<u16>, disable_hw_accel: bool) -> String {
    let mut args = String::from("--disable-blink-features=AutomationControlled");
    if disable_hw_accel {
        args.push_str(" --disable-gpu --disable-gpu-compositing");
    }
    if let Some(port) = proxy_port {
        args.push_str(&format!(
            " --proxy-server=http://127.0.0.1:{port} --proxy-bypass-list=<-loopback>"
        ));
    }
    args
}

/// Extract all cookies from a native WebView2 popup using the native CookieManager API.
#[cfg(target_os = "windows")]
pub async fn extract_webview2_cookies(label: &str) -> Vec<SeedCookie> {
    use std::sync::{Arc, Mutex};

    if !crate::services::native_webview::exists(label) {
        tracing::warn!("GamePass: webview '{label}' not found");
        return Vec::new();
    }

    let cookies: Arc<Mutex<Vec<SeedCookie>>> = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let tx = Arc::new(Mutex::new(Some(tx)));

    let cookies_clone = cookies.clone();
    let tx_clone = tx.clone();

    use super::beanfun_service::{TW_AUTH_HOST, TW_HOST, TW_LOGIN};
    let urls = vec![
        format!("https://{TW_HOST}"),
        TW_LOGIN.to_string(),
        format!("https://{TW_AUTH_HOST}"),
        "https://openid.beanfun.com".to_string(),
    ];
    let total = urls.len();

    let result = crate::services::native_webview::with_controller_async(label, move |controller| {
        use webview2_com::{GetCookiesCompletedHandler, Microsoft::Web::WebView2::Win32::*};
        use windows_core::Interface;

        unsafe {
            let Ok(core) = controller.CoreWebView2() else {
                if let Some(sender) = tx_clone.lock().unwrap().take() {
                    let _ = sender.send(());
                }
                return;
            };
            let Ok(core2) = core.cast::<ICoreWebView2_2>() else {
                if let Some(sender) = tx_clone.lock().unwrap().take() {
                    let _ = sender.send(());
                }
                return;
            };
            let Ok(cookie_manager) = core2.CookieManager() else {
                if let Some(sender) = tx_clone.lock().unwrap().take() {
                    let _ = sender.send(());
                }
                return;
            };

            let remaining = Arc::new(Mutex::new(total));

            for url_str in urls {
                let cookies_ref = cookies_clone.clone();
                let remaining_ref = remaining.clone();
                let tx_ref = tx_clone.clone();

                let handler =
                    GetCookiesCompletedHandler::create(Box::new(move |hr, cookie_list| {
                        if hr.is_ok() {
                            if let Some(list) = cookie_list {
                                let mut count: u32 = 0;
                                let _ = list.Count(&mut count);
                                for i in 0..count {
                                    if let Ok(cookie) = list.GetValueAtIndex(i) {
                                        let mut name = windows_core::PWSTR::null();
                                        let mut value = windows_core::PWSTR::null();
                                        let mut domain = windows_core::PWSTR::null();
                                        let mut path = windows_core::PWSTR::null();

                                        let _ = cookie.Name(&mut name);
                                        let _ = cookie.Value(&mut value);
                                        let _ = cookie.Domain(&mut domain);
                                        let _ = cookie.Path(&mut path);

                                        let n = name.to_string().unwrap_or_default();
                                        let v = value.to_string().unwrap_or_default();
                                        let d = domain.to_string().unwrap_or_default();
                                        let p = path.to_string().unwrap_or_default();

                                        if !name.is_null() {
                                            windows_core::imp::CoTaskMemFree(name.as_ptr() as _);
                                        }
                                        if !value.is_null() {
                                            windows_core::imp::CoTaskMemFree(value.as_ptr() as _);
                                        }
                                        if !domain.is_null() {
                                            windows_core::imp::CoTaskMemFree(domain.as_ptr() as _);
                                        }
                                        if !path.is_null() {
                                            windows_core::imp::CoTaskMemFree(path.as_ptr() as _);
                                        }

                                        if !n.is_empty() {
                                            if let Ok(mut c) = cookies_ref.lock() {
                                                c.push((n, v, d, p));
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        let mut rem = remaining_ref.lock().unwrap();
                        *rem -= 1;
                        if *rem == 0 {
                            if let Some(sender) = tx_ref.lock().unwrap().take() {
                                let _ = sender.send(());
                            }
                        }
                        Ok(())
                    }));

                let url_hstring = windows_core::HSTRING::from(&url_str);
                let _ = cookie_manager.GetCookies(&url_hstring, &handler);
            }
        }
    });

    if result.is_err() {
        return Vec::new();
    }

    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rx).await;
    let out = cookies.lock().unwrap().clone();
    out
}

#[cfg(not(target_os = "windows"))]
pub async fn extract_webview2_cookies(_label: &str) -> Vec<SeedCookie> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::build_browser_args;

    #[test]
    fn browser_args_default_has_no_gpu_or_proxy_flags() {
        assert_eq!(
            build_browser_args(None, false),
            "--disable-blink-features=AutomationControlled"
        );
    }

    #[test]
    fn browser_args_adds_software_gpu_flags_when_disabled() {
        assert_eq!(
            build_browser_args(None, true),
            "--disable-blink-features=AutomationControlled --disable-gpu --disable-gpu-compositing"
        );
    }

    #[test]
    fn browser_args_combines_gpu_and_proxy_flags() {
        assert_eq!(
            build_browser_args(Some(18080), true),
            "--disable-blink-features=AutomationControlled --disable-gpu --disable-gpu-compositing --proxy-server=http://127.0.0.1:18080 --proxy-bypass-list=<-loopback>"
        );
    }
}
