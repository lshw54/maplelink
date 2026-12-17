//! Native WebView2 navigation control for the Beanfun browser's content view.

/// What the toolbar needs to draw itself: where we are, and where we can go.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavState {
    pub url: String,
    pub title: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[cfg(target_os = "windows")]
fn with_core<T, F>(label: &str, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) -> T + Send + 'static,
{
    crate::services::native_webview::with_controller(label, move |ctrl| unsafe {
        match ctrl.CoreWebView2() {
            Ok(core) => Ok(f(&core)),
            Err(e) => Err(format!("CoreWebView2 unavailable: {e}")),
        }
    })
}

#[cfg(target_os = "windows")]
unsafe fn take_pwstr(raw: windows_core::PWSTR) -> String {
    if raw.is_null() {
        return String::new();
    }
    let out = raw.to_string().unwrap_or_default();
    windows_core::imp::CoTaskMemFree(raw.as_ptr() as _);
    out
}

#[cfg(target_os = "windows")]
pub fn nav_state(label: &str) -> Result<NavState, String> {
    with_core(label, |core| unsafe {
        let mut source = windows_core::PWSTR::null();
        let _ = core.Source(&mut source);
        let mut title = windows_core::PWSTR::null();
        let _ = core.DocumentTitle(&mut title);

        let mut back = windows_core::BOOL(0);
        let _ = core.CanGoBack(&mut back);
        let mut forward = windows_core::BOOL(0);
        let _ = core.CanGoForward(&mut forward);

        NavState {
            url: take_pwstr(source),
            title: take_pwstr(title),
            can_go_back: back.as_bool(),
            can_go_forward: forward.as_bool(),
        }
    })
}

#[cfg(target_os = "windows")]
pub fn go_back(label: &str) -> Result<(), String> {
    with_core(label, |core| unsafe {
        let _ = core.GoBack();
    })
}

#[cfg(target_os = "windows")]
pub fn go_forward(label: &str) -> Result<(), String> {
    with_core(label, |core| unsafe {
        let _ = core.GoForward();
    })
}

#[cfg(target_os = "windows")]
pub fn reload(label: &str) -> Result<(), String> {
    with_core(label, |core| unsafe {
        let _ = core.Reload();
    })
}

#[cfg(target_os = "windows")]
pub fn navigate(label: &str, url: &str) -> Result<(), String> {
    crate::services::native_webview::navigate(label, url)
}

#[cfg(not(target_os = "windows"))]
pub fn nav_state(_label: &str) -> Result<NavState, String> {
    Ok(NavState::default())
}

#[cfg(not(target_os = "windows"))]
pub fn go_back(_label: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn go_forward(_label: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn reload(_label: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn navigate(_label: &str, _url: &str) -> Result<(), String> {
    Ok(())
}
