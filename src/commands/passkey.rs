//! Direct Rust handlers for the GamaPass passkey source (zero Tauri).

use std::sync::Arc;

use crate::models::error::{ErrorCategory, ErrorDto};
use crate::runtime::AppRuntime;
use crate::services::passkey_manager::{self, InstallRecord, Manager as PmManager, PasskeySource};

fn failed(code: &str, message: String) -> ErrorDto {
    ErrorDto {
        code: code.to_string(),
        message,
        category: ErrorCategory::Process,
        details: None,
    }
}

fn parse_manager(key: &str) -> Result<PmManager, ErrorDto> {
    PmManager::from_key(key).ok_or_else(|| {
        failed(
            "PASSKEY_UNKNOWN_MANAGER",
            format!("unknown password manager: {key}"),
        )
    })
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerStatusDto {
    pub key: String,
    pub name: String,
    pub installed: Option<InstallRecord>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeySettingsDto {
    pub source: String,
    pub managers: Vec<ManagerStatusDto>,
}

fn settings(rt: &AppRuntime) -> PasskeySettingsDto {
    let data = &rt.dirs.data_dir;
    let source = PasskeySource::parse(
        crate::services::prefs::get(data, passkey_manager::PREF_SOURCE).as_deref(),
    );
    PasskeySettingsDto {
        source: source.key().to_string(),
        managers: PmManager::ALL
            .iter()
            .map(|m| ManagerStatusDto {
                key: m.key().to_string(),
                name: m.display_name().to_string(),
                installed: passkey_manager::status(data, *m),
            })
            .collect(),
    }
}

pub async fn passkey_settings_get(rt: &AppRuntime) -> Result<PasskeySettingsDto, ErrorDto> {
    Ok(settings(rt))
}

pub async fn passkey_source_set(
    source: String,
    rt: &AppRuntime,
) -> Result<PasskeySettingsDto, ErrorDto> {
    let data = &rt.dirs.data_dir;
    let parsed = PasskeySource::parse(Some(&source));
    if source.trim() != "windows" && parsed == PasskeySource::Windows {
        return Err(failed(
            "PASSKEY_UNKNOWN_MANAGER",
            format!("unknown passkey source: {source}"),
        ));
    }
    if let Some(m) = parsed.manager() {
        if passkey_manager::status(data, m).is_none() {
            return Err(failed(
                "PASSKEY_MANAGER_NOT_INSTALLED",
                format!("{} is not installed", m.display_name()),
            ));
        }
    }
    crate::services::prefs::set(data, passkey_manager::PREF_SOURCE, parsed.key())
        .map_err(|e| failed("PASSKEY_PREF_WRITE", e))?;
    tracing::info!("passkey source set to {}", parsed.key());
    Ok(settings(rt))
}

pub async fn passkey_manager_install(
    manager: String,
    rt: &AppRuntime,
) -> Result<PasskeySettingsDto, ErrorDto> {
    let m = parse_manager(&manager)?;
    passkey_manager::install(&rt.state.http_client, &rt.dirs.data_dir, m)
        .await
        .map_err(|e| {
            tracing::warn!("passkey manager: install {} failed: {e}", m.display_name());
            failed("PASSKEY_INSTALL_FAILED", e)
        })?;
    Ok(settings(rt))
}

pub async fn passkey_manager_remove(
    manager: String,
    rt: &AppRuntime,
) -> Result<PasskeySettingsDto, ErrorDto> {
    let m = parse_manager(&manager)?;
    let data = &rt.dirs.data_dir;
    let current = PasskeySource::parse(
        crate::services::prefs::get(data, passkey_manager::PREF_SOURCE).as_deref(),
    );
    if current == PasskeySource::Manager(m) {
        crate::services::prefs::set(data, passkey_manager::PREF_SOURCE, "windows")
            .map_err(|e| failed("PASSKEY_PREF_WRITE", e))?;
    }
    passkey_manager::uninstall(data, m).map_err(|e| failed("PASSKEY_REMOVE_FAILED", e))?;
    crate::services::gamepass_extensions::close_all();
    crate::services::native_webview::close("gamepass-login");
    let profile = crate::services::gamepass_extensions::profile_dir(data);
    if profile.exists() {
        let _ = std::fs::remove_dir_all(&profile);
    }
    Ok(settings(rt))
}

pub async fn passkey_manager_open(manager: String, rt: Arc<AppRuntime>) -> Result<(), ErrorDto> {
    let m = parse_manager(&manager)?;
    crate::services::webview_login::open_passkey_manager_window(rt, m)
        .await
        .map_err(|e| failed("PASSKEY_OPEN_FAILED", e))
}
