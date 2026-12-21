//! Direct Rust handlers backing the Beanfun browser window (zero Tauri).

use std::sync::Arc;

use crate::models::error::{ErrorCategory, ErrorDto};
use crate::runtime::AppRuntime;
use crate::services::browser_window::{self, Bookmark, VIEW};
use crate::services::webview_nav::{self, NavState};

async fn off_thread<T, F>(f: F) -> Result<T, ErrorDto>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(message)) => Err(ErrorDto {
            code: "BROWSER_NAV_FAILED".to_string(),
            message,
            category: ErrorCategory::Process,
            details: None,
        }),
        Err(e) => Err(ErrorDto {
            code: "BROWSER_NAV_FAILED".to_string(),
            message: format!("navigation task failed: {e}"),
            category: ErrorCategory::Process,
            details: None,
        }),
    }
}

pub async fn open_beanfun_browser(
    session_id: String,
    url: Option<String>,
    rt: Arc<AppRuntime>,
) -> Result<(), ErrorDto> {
    browser_window::open(session_id, url, rt).await
}

pub async fn browser_navigate(url: String) -> Result<(), ErrorDto> {
    let target = browser_window::sanitize_url(&url)?;
    off_thread(move || webview_nav::navigate(VIEW, &target)).await
}

pub async fn browser_back() -> Result<(), ErrorDto> {
    off_thread(|| webview_nav::go_back(VIEW)).await
}

pub async fn browser_forward() -> Result<(), ErrorDto> {
    off_thread(|| webview_nav::go_forward(VIEW)).await
}

pub async fn browser_reload() -> Result<(), ErrorDto> {
    off_thread(|| webview_nav::reload(VIEW)).await
}

pub async fn browser_state() -> Result<NavState, ErrorDto> {
    off_thread(|| webview_nav::nav_state(VIEW)).await
}

pub async fn browser_bookmarks(rt: &AppRuntime) -> Result<Vec<Bookmark>, ErrorDto> {
    let Some(session_id) = browser_window::current_session() else {
        return Ok(Vec::new());
    };
    let ss = rt.state.require_session(&session_id).await?;
    let region = crate::services::web_popup_service::session_region(&ss, &rt.state).await;
    let token = crate::services::web_popup_service::session_web_token(&ss, &region).await;
    Ok(browser_window::bookmarks(&region, &token))
}

pub async fn browser_connection_info() -> Result<crate::services::tls_info::ConnectionInfo, ErrorDto>
{
    let state = off_thread(|| webview_nav::nav_state(VIEW)).await?;
    let url: url::Url = state.url.parse().map_err(|_| ErrorDto {
        code: "BROWSER_INVALID_URL".to_string(),
        message: format!("The page has no address to inspect: {}", state.url),
        category: ErrorCategory::Process,
        details: None,
    })?;

    tokio::task::spawn_blocking(move || crate::services::tls_info::inspect(&url))
        .await
        .map_err(|e| ErrorDto {
            code: "BROWSER_TLS_FAILED".to_string(),
            message: format!("connection check failed: {e}"),
            category: ErrorCategory::Process,
            details: None,
        })
}

pub async fn browser_open_external(url: String) -> Result<(), ErrorDto> {
    let target = browser_window::sanitize_url(&url)?;
    crate::utils::shell_open::open_external_url(&target).map_err(|e| ErrorDto {
        code: "BROWSER_EXTERNAL_FAILED".to_string(),
        message: format!("Failed to open {target}: {e}"),
        category: ErrorCategory::Process,
        details: None,
    })
}
