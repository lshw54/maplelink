//! Tauri commands for configuration management.
//!
//! Thin wrappers that read/write [`AppState::config`] and delegate
//! persistence to [`crate::services::config_service`].

use crate::core::error::{to_dto, ConfigError};
use crate::models::app_state::AppState;
use crate::models::config::{
    AccountViewMode, AppConfig, DefaultLoginView, FontSize, Language, Theme, UpdateChannel,
};
use crate::models::error::ErrorDto;
use crate::models::session::Region;
use crate::runtime::{AppEvent, AppRuntime};
use crate::services::{config_service, lr_service};

/// Return the current in-memory configuration.
pub async fn get_config(state: &AppState) -> Result<AppConfig, ErrorDto> {
    let config = state.config.read().await;
    Ok(config.clone())
}

/// Update a single configuration field by key and persist to disk.
pub async fn set_config(key: String, value: String, rt: &AppRuntime) -> Result<(), ErrorDto> {
    {
        let mut config = rt.state.config.write().await;
        apply_and_persist(&mut config, &rt.state.config_path, &key, &value)
            .await
            .map_err(to_dto)?;
    }

    // Keep the unified MapleStory.exe VPN/accelerator mode synced between
    // Settings ("webviewViaProxy") and Client Manager ("client.gaming_vpn").
    if matches!(key.as_str(), "webviewViaProxy" | "webview_via_proxy") {
        let enabled = rt.state.config.read().await.webview_via_proxy;
        let _ = crate::services::prefs::set(
            &rt.dirs.data_dir,
            "client.gaming_vpn",
            if enabled { "1" } else { "0" },
        );
        if enabled {
            let _ = crate::services::local_proxy::start().await;
        } else {
            crate::services::local_proxy::stop().await;
        }
    }

    rt.emit(AppEvent::ConfigChanged(key.clone()));
    tracing::info!("config updated: {key} = {value}");
    Ok(())
}

/// Apply `key = value` to a copy of `live`, persist the copy, and only then
/// let `live` take it.
///
/// Changing the live config first meant a failed write left the backend on
/// the new value while the frontend, told the write failed, went back to the
/// old one — and every later command, the login included, ran against a
/// region the form was not showing.
async fn apply_and_persist(
    live: &mut AppConfig,
    path: &std::path::Path,
    key: &str,
    value: &str,
) -> Result<(), ConfigError> {
    let mut updated = live.clone();
    apply_config_field(&mut updated, key, value)?;
    if let Err(e) = config_service::save_config(path, &updated).await {
        tracing::warn!("config not updated: {key} = {value} failed to persist: {e:?}");
        return Err(e);
    }
    *live = updated;
    Ok(())
}

// ---------------------------------------------------------------------------
// Field mapping helper
// ---------------------------------------------------------------------------

/// Map a flat key + string value onto the corresponding [`AppConfig`] field.
fn apply_config_field(config: &mut AppConfig, key: &str, value: &str) -> Result<(), ConfigError> {
    match key {
        "game_path" => {
            reject_ini_control_chars(key, value)?;
            config.game_path = value.to_string();
        }
        "lrFallbackDir" | "lr_fallback_dir" => {
            let dir = value.trim();
            if !dir.is_empty() {
                lr_service::check_lr_dir(std::path::Path::new(dir)).map_err(|error| {
                    ConfigError::ParseError {
                        reason: format!("Invalid LR fallback directory: {error}"),
                    }
                })?;
            }
            config.lr_fallback_dir = dir.to_owned();
        }
        "theme" => {
            config.theme = match value.to_lowercase().as_str() {
                "system" => Theme::System,
                "dark" => Theme::Dark,
                "light" => Theme::Light,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown theme value: {value}"),
                    });
                }
            };
        }
        "language" => {
            config.language = match value.to_lowercase().replace('-', "").as_str() {
                "enus" | "en_us" => Language::EnUS,
                "zhtw" | "zh_tw" => Language::ZhTW,
                "zhcn" | "zh_cn" => Language::ZhCN,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown language value: {value}"),
                    });
                }
            };
        }
        "auto_update" => {
            config.auto_update = parse_bool(value)?;
        }
        "skip_play_confirm" => {
            config.skip_play_confirm = parse_bool(value)?;
        }
        "auto_start" => {
            config.auto_start = parse_bool(value)?;
        }
        "region" => {
            config.region = match value.to_uppercase().as_str() {
                "TW" => Region::TW,
                "HK" => Region::HK,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown region value: {value}"),
                    });
                }
            };
        }
        "debug_logging" => {
            config.debug_logging = parse_bool(value)?;
        }
        "gamepass_incognito" => {
            config.gamepass_incognito = parse_bool(value)?;
        }
        "traditional_login" => {
            config.traditional_login = parse_bool(value)?;
        }
        "auto_kill_patcher" => {
            config.auto_kill_patcher = parse_bool(value)?;
        }
        "update_channel" => {
            config.update_channel = match value.to_lowercase().replace('_', "-").as_str() {
                "release" => UpdateChannel::Release,
                "pre-release" | "prerelease" => UpdateChannel::PreRelease,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown update_channel value: {value}"),
                    });
                }
            };
        }
        "font_size" => {
            config.font_size = match value.to_lowercase().as_str() {
                "small" => FontSize::Small,
                "medium" => FontSize::Medium,
                "large" => FontSize::Large,
                "extra-large" => FontSize::ExtraLarge,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown font_size value: {value}"),
                    });
                }
            };
        }
        "window_x" => {
            config.window_x = parse_optional_i32(value)?;
        }
        "window_y" => {
            config.window_y = parse_optional_i32(value)?;
        }
        "window_width" => {
            config.window_width = parse_optional_u32(value)?;
        }
        "window_height" => {
            config.window_height = parse_optional_u32(value)?;
        }
        "accountViewMode" | "account_view_mode" => {
            config.account_view_mode = match value.to_lowercase().as_str() {
                "list" => AccountViewMode::List,
                "card" => AccountViewMode::Card,
                _ => AccountViewMode::Card,
            };
        }
        "autoLogin" | "auto_login" => {
            config.auto_login = parse_bool(value)?;
        }
        "autoLaunchGame" | "auto_launch_game" => {
            config.auto_launch_game = parse_bool(value)?;
        }
        "webLaunchAutoLaunch" | "web_launch_auto_launch" => {
            config.web_launch_auto_launch = parse_bool(value)?;
        }
        "webLaunchAutoPaste" | "web_launch_auto_paste" => {
            config.web_launch_auto_paste = parse_bool(value)?;
        }
        "webLaunchKeepOn" | "web_launch_keep_on" => {
            config.web_launch_keep_on = parse_bool(value)?;
        }
        "closeBehavior" | "close_behavior" => {
            config.close_behavior = match value.to_lowercase().as_str() {
                "quit" => crate::models::config::CloseBehavior::Quit,
                "tray" => crate::models::config::CloseBehavior::Tray,
                "ask" => crate::models::config::CloseBehavior::Ask,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown close_behavior value: {value}"),
                    });
                }
            };
        }
        "hideAccountNames" | "hide_account_names" => {
            config.hide_account_names = parse_bool(value)?;
        }
        "beanfunRenameDismissed" | "beanfun_rename_dismissed" => {
            config.beanfun_rename_dismissed = parse_bool(value)?;
        }
        "cafeMode" | "cafe_mode" => {
            config.cafe_mode = parse_bool(value)?;
        }
        "classicNgmPath" | "classic_ngm_path" => {
            reject_ini_control_chars(key, value)?;
            config.classic_ngm_path = value.to_string();
        }
        "announcementDismissedId" | "announcement_dismissed_id" => {
            reject_ini_control_chars(key, value)?;
            config.announcement_dismissed_id = value.to_string();
        }
        "webviewViaProxy" | "webview_via_proxy" => {
            config.webview_via_proxy = parse_bool(value)?;
        }
        "webviewProxyAutoApplied" | "webview_proxy_auto_applied" => {
            config.webview_proxy_auto_applied = parse_bool(value)?;
        }
        "otpAutoInput" | "otp_auto_input" => {
            config.otp_auto_input = parse_bool(value)?;
        }
        "enterAction" | "enter_action" => {
            config.enter_action =
                crate::models::config::parse_enter_action(value).ok_or_else(|| {
                    ConfigError::ParseError {
                        reason: format!("expected ask, copy or otp, got: {value}"),
                    }
                })?;
        }
        "defaultLoginView" | "default_login_view" => {
            config.default_login_view = match value.to_lowercase().as_str() {
                "normal" => DefaultLoginView::Normal,
                "qr" => DefaultLoginView::Qr,
                _ => {
                    return Err(ConfigError::ParseError {
                        reason: format!("unknown default_login_view value: {value}"),
                    });
                }
            };
        }
        "githubHosts" | "github_hosts" => {
            config.github_hosts = parse_bool(value)?;
        }
        "compactUi" | "compact_ui" => {
            config.compact_ui = parse_bool(value)?;
        }
        "accentColor" | "accent_color" => {
            // Empty clears it; otherwise it must be #rrggbb.
            let v = value.trim();
            let ok = v.is_empty()
                || (v.len() == 7
                    && v.starts_with('#')
                    && v[1..].chars().all(|c| c.is_ascii_hexdigit()));
            if !ok {
                return Err(ConfigError::ParseError {
                    reason: format!("accent_color must be #rrggbb, got: {value}"),
                });
            }
            config.accent_color = v.to_lowercase();
        }
        "disableHardwareAcceleration" | "disable_hardware_acceleration" => {
            config.disable_hardware_acceleration = parse_bool(value)?;
        }
        "__reset__" => {
            *config = AppConfig::default();
        }
        _ => {
            return Err(ConfigError::ParseError {
                reason: format!("unknown config key: {key}"),
            });
        }
    }
    Ok(())
}

fn reject_ini_control_chars(key: &str, value: &str) -> Result<(), ConfigError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(ConfigError::ParseError {
            reason: format!("config key '{key}' contains forbidden control characters"),
        });
    }
    Ok(())
}

fn parse_bool(value: &str) -> Result<bool, ConfigError> {
    match value.to_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(ConfigError::ParseError {
            reason: format!("expected boolean, got: {value}"),
        }),
    }
}

fn parse_optional_i32(value: &str) -> Result<Option<i32>, ConfigError> {
    if value.is_empty() || value == "null" || value == "none" {
        return Ok(None);
    }
    value
        .parse::<i32>()
        .map(Some)
        .map_err(|_| ConfigError::ParseError {
            reason: format!("expected integer, got: {value}"),
        })
}

fn parse_optional_u32(value: &str) -> Result<Option<u32>, ConfigError> {
    if value.is_empty() || value == "null" || value == "none" {
        return Ok(None);
    }
    value
        .parse::<u32>()
        .map(Some)
        .map_err(|_| ConfigError::ParseError {
            reason: format!("expected unsigned integer, got: {value}"),
        })
}

#[cfg(test)]
mod apply_and_persist_tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "maplelink_set_config_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn a_persisted_change_lands_in_the_live_config() {
        let dir = temp_dir("ok");
        let mut live = AppConfig {
            region: Region::HK,
            ..Default::default()
        };
        apply_and_persist(&mut live, &dir.join("config.ini"), "region", "TW")
            .await
            .expect("write succeeds");
        assert_eq!(live.region, Region::TW);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_failed_write_leaves_the_live_config_alone() {
        // The config path is a directory, so the write cannot succeed.
        let dir = temp_dir("fail");
        let mut live = AppConfig {
            region: Region::HK,
            ..Default::default()
        };
        let result = apply_and_persist(&mut live, &dir, "region", "TW").await;
        assert!(result.is_err());
        assert_eq!(
            live.region,
            Region::HK,
            "live config must not change when the write fails"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_bad_value_changes_nothing_and_writes_nothing() {
        let dir = temp_dir("bad");
        let path = dir.join("config.ini");
        let mut live = AppConfig::default();
        let result = apply_and_persist(&mut live, &path, "region", "JP").await;
        assert!(result.is_err());
        assert_eq!(live, AppConfig::default());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn lr_backup_folder_can_be_saved_and_reset() {
        let dir = temp_dir("lr_backup");
        let path = dir.join("config.ini");
        let backup = dir.join("LR Backup");
        std::fs::create_dir(&backup).unwrap();
        let mut config = AppConfig::default();

        apply_and_persist(
            &mut config,
            &path,
            "lrFallbackDir",
            backup.to_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(config.lr_fallback_dir, backup.to_str().unwrap());
        assert_eq!(config_service::load_config(&path).await.unwrap(), config);

        let invalid = dir.join("简体用户（管理員）");
        std::fs::create_dir(&invalid).unwrap();
        assert!(apply_and_persist(
            &mut config,
            &path,
            "lrFallbackDir",
            invalid.to_str().unwrap()
        )
        .await
        .is_err());
        assert_eq!(config.lr_fallback_dir, backup.to_str().unwrap());
        assert_eq!(config_service::load_config(&path).await.unwrap(), config);

        apply_and_persist(&mut config, &path, "lrFallbackDir", "")
            .await
            .unwrap();
        assert!(config.lr_fallback_dir.is_empty());
        assert_eq!(config_service::load_config(&path).await.unwrap(), config);

        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(backup).unwrap();
        std::fs::remove_dir(invalid).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
