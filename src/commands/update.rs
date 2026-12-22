//! Direct Rust handlers for the auto-update system (zero Tauri).

use std::sync::Arc;

use crate::core::error::to_dto;
use crate::models::error::ErrorDto;
use crate::models::update::UpdateInfo;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::update_service;

pub async fn check_update(
    manual: Option<bool>,
    rt: &AppRuntime,
) -> Result<Option<UpdateInfo>, ErrorDto> {
    let is_manual = manual.unwrap_or(false);
    let config = rt.state.config.read().await;
    if !update_service::should_check(is_manual, config.auto_update) {
        return Ok(None);
    }

    let include_prerelease =
        config.update_channel == crate::models::config::UpdateChannel::PreRelease;
    let github_hosts = config.github_hosts;
    drop(config);

    let client = update_service::resolve_route(&rt.state.http_client, github_hosts).await;
    let version = update_service::current_version();
    update_service::check_for_update(&client, version, include_prerelease)
        .await
        .map_err(to_dto)
}

pub async fn apply_update(
    rt: Arc<AppRuntime>,
    download_url: String,
    use_proxy: Option<bool>,
) -> Result<String, ErrorDto> {
    update_service::validate_release_download_url(&download_url).map_err(to_dto)?;
    let forced_proxy = use_proxy.unwrap_or(false);
    let github_hosts = rt.state.config.read().await.github_hosts;
    let client = update_service::resolve_route(&rt.state.http_client, github_hosts).await;

    rt.emit(AppEvent::UpdateProbingMirrors);
    let url = update_service::fastest_download_url(&client, &download_url, !forced_proxy).await;

    let rt_prog = rt.clone();
    let bytes = update_service::download_update_with_progress(&client, &url, move |d, t, s| {
        rt_prog.emit(AppEvent::UpdateDownloadProgress {
            downloaded: d,
            total: t,
            speed: s,
        });
    })
    .await
    .map_err(to_dto)?;

    let staging_dir = rt
        .state
        .config_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("updates");

    let path = update_service::apply_update(&bytes, &staging_dir)
        .await
        .map_err(to_dto)?;

    Ok(path.display().to_string())
}

pub async fn test_github_access(rt: &AppRuntime) -> Result<bool, ErrorDto> {
    let github_hosts = rt.state.config.read().await.github_hosts;
    Ok(update_service::test_github_connectivity(&rt.state.http_client, github_hosts).await)
}

pub async fn restart_app(rt: &AppRuntime) -> Result<(), ErrorDto> {
    let exe = std::env::current_exe().map_err(|e| ErrorDto {
        code: "UPD_RESTART_FAILED".to_string(),
        message: format!("failed to get exe path: {e}"),
        category: crate::models::error::ErrorCategory::Update,
        details: None,
    })?;

    rt.prepare_quit_async().await;

    std::process::Command::new(&exe)
        .spawn()
        .map_err(|e| ErrorDto {
            code: "UPD_RESTART_FAILED".to_string(),
            message: format!("failed to spawn new instance: {e}"),
            category: crate::models::error::ErrorCategory::Update,
            details: None,
        })?;

    std::process::exit(0);
}
