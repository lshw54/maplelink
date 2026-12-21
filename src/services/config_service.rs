//! File I/O layer for configuration persistence.
//!
//! Delegates all parsing/serialization to [`crate::core::config_parser`] and
//! handles only the async file system operations via [`tokio::fs`].

use std::path::{Path, PathBuf};

use crate::core::config_parser::{parse_ini, serialize_ini};
use crate::core::error::ConfigError;
use crate::models::config::AppConfig;

/// Load config from the given file path.
///
/// Returns [`AppConfig::default()`] if the file does not exist.
/// If the file exists but is malformed, [`parse_ini`] handles fallback to defaults.
pub async fn load_config(path: &Path) -> Result<AppConfig, ConfigError> {
    if !path.exists() {
        tracing::info!(
            "config file not found at {}, using defaults",
            path.display()
        );
        return Ok(AppConfig::default());
    }

    let contents = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| ConfigError::ParseError {
            reason: format!("failed to read {}: {e}", path.display()),
        })?;

    parse_ini(&contents)
}

/// Save config to the given file path.
///
/// Creates parent directories if they do not exist.
pub async fn save_config(path: &Path, config: &AppConfig) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| ConfigError::WriteError {
                reason: format!("failed to create directories for {}: {e}", path.display()),
            })?;
    }

    let ini = serialize_ini(config);

    tokio::fs::write(path, ini)
        .await
        .map_err(|e| ConfigError::WriteError {
            reason: format!("failed to write {}: {e}", path.display()),
        })?;

    Ok(())
}

/// Pref key recording that the one-time migration turning off `gamepass_incognito`
/// (which previously defaulted to `true`) has already run for this profile.
pub const MIGRATION_DISABLE_GAMEPASS_INCOGNITO: &str = "migration.disable_gamepass_incognito_v1";

/// Run one-time startup migrations on a freshly loaded [`AppConfig`].
///
/// Migrations are recorded in `prefs.json` so they execute once per profile and
/// never overwrite a choice the user deliberately re-enables afterwards.
pub async fn run_startup_migrations(config_dir: &Path, config_path: &Path, config: &mut AppConfig) {
    if crate::services::prefs::get(config_dir, MIGRATION_DISABLE_GAMEPASS_INCOGNITO).is_none() {
        if config.gamepass_incognito {
            config.gamepass_incognito = false;
            if let Err(e) = save_config(config_path, config).await {
                tracing::warn!("failed to persist gamepass_incognito migration: {e}");
                return;
            }
            tracing::info!("migrated config: disabled gamepass_incognito (one-time)");
        }
        if let Err(e) =
            crate::services::prefs::set(config_dir, MIGRATION_DISABLE_GAMEPASS_INCOGNITO, "1")
        {
            tracing::warn!("failed to record gamepass_incognito migration pref: {e}");
        }
    }
}

/// Pref key recording that the one-time cleanup of legacy Tauri WebView2 caches
/// and legacy Locale Remulator files has already run for this profile.
pub const MIGRATION_CLEANUP_LEGACY_LR_WEBVIEW: &str = "migration.cleanup_legacy_lr_webview_v1";

/// Fast synchronous phase of the one-time legacy LR + Tauri WebView2 cleanup.
///
/// - Removes legacy Locale Remulator files (`LRProc.exe`, `LRHookx32/64.dll`,
///   `LRConfig.xml`, `LRSubMenus.dll`, `rslocalehook_hook.dll`) immediately.
/// - Collects legacy Tauri main-window WebView2 caches (`%LOCALAPPDATA%\com.maplelink.app\EBWebView`,
///   `.webview_build`), throwaway incognito temp dirs (`%TEMP%\MapleLink\*-incognito`), and any
///   double-nested `EBWebView\EBWebView` folder for background deletion via
///   [`finish_legacy_cleanup_targets`].
///
/// **Preserves** `%APPDATA%\com.maplelink.app\EBWebView` (persistent GamaPass "remember me"
/// cookies), `passkey-profile`, `config.ini`, `accounts.json`, `display_overrides.json`,
/// `announcement.json`, `prefs.json`, `logs`, and `maple_le.dll`.
pub fn prepare_legacy_cleanup(
    roaming_app_dir: &Path,
    local_app_dir: Option<&Path>,
    temp_root: &Path,
    lr_fallback_dir: &str,
) -> Option<Vec<PathBuf>> {
    if crate::services::prefs::get(roaming_app_dir, MIGRATION_CLEANUP_LEGACY_LR_WEBVIEW).is_some() {
        return None;
    }

    // 1. Clean legacy LR files across all known candidate directories (<1ms).
    let _ = crate::services::lr_service::cleanup_legacy_lr_files(roaming_app_dir, lr_fallback_dir);

    // 2. Collect legacy WebView2 cache paths for background deletion.
    //    NOTE: `%APPDATA%\com.maplelink.app\EBWebView` is intentionally preserved so
    //    existing users keep their non-incognito GamaPass "remember me" login cookies.
    let mut targets: Vec<PathBuf> = Vec::new();

    // Clean any double-nested `EBWebView\EBWebView` from earlier GPUI preview builds.
    let nested_eb = roaming_app_dir.join("EBWebView").join("EBWebView");
    if nested_eb.exists() {
        targets.push(nested_eb);
    }

    if let Some(local) = local_app_dir {
        let local_eb = local.join("EBWebView");
        if local_eb.exists() {
            targets.push(local_eb);
        }
        let marker = local.join(".webview_build");
        if marker.exists() {
            targets.push(marker);
        }
    }

    let temp_app = temp_root.join("MapleLink");
    for sub in ["gamepass-incognito", "recaptcha-incognito"] {
        let p = temp_app.join(sub);
        if p.exists() {
            targets.push(p);
        }
    }

    if let Err(e) =
        crate::services::prefs::set(roaming_app_dir, MIGRATION_CLEANUP_LEGACY_LR_WEBVIEW, "1")
    {
        tracing::warn!("failed to record legacy LR/WebView2 cleanup pref: {e}");
    }

    (!targets.is_empty()).then_some(targets)
}

/// Delete the heavy legacy WebView2 directories/files collected by
/// [`prepare_legacy_cleanup`] on a background blocking thread.
pub fn finish_legacy_cleanup_targets(targets: Vec<PathBuf>) {
    for path in targets {
        let res = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else if path.exists() {
            std::fs::remove_file(&path)
        } else {
            Ok(())
        };
        match res {
            Ok(()) => tracing::info!("cleaned legacy artifact: {}", path.display()),
            Err(e) => tracing::warn!("could not clean legacy artifact {}: {e}", path.display()),
        }
    }
}

/// Ensure a default config file exists at the given path.
///
/// If the file already exists this is a no-op. Otherwise a default config is
/// written via [`save_config`].
pub async fn ensure_default_config(path: &Path) -> Result<(), ConfigError> {
    if path.exists() {
        return Ok(());
    }

    tracing::info!("creating default config at {}", path.display());
    save_config(path, &AppConfig::default()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Helper: create a unique temp dir for each test.
    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("maplelink_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        dir
    }

    #[tokio::test]
    async fn load_missing_file_returns_defaults() {
        let path = temp_dir().join("nonexistent.ini");
        let config = load_config(&path).await.unwrap();
        assert_eq!(config, AppConfig::default());
    }

    #[tokio::test]
    async fn save_then_load_round_trip() {
        let dir = temp_dir().join("round_trip");
        let path = dir.join("config.ini");

        let original = AppConfig {
            game_path: "C:\\Games\\Maple.exe".into(),
            theme: crate::models::config::Theme::Light,
            language: crate::models::config::Language::EnUS,
            auto_update: false,
            ..AppConfig::default()
        };

        save_config(&path, &original).await.unwrap();
        let loaded = load_config(&path).await.unwrap();
        assert_eq!(loaded, original);

        // cleanup
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn ensure_default_creates_file() {
        let dir = temp_dir().join("ensure_default");
        let path = dir.join("config.ini");

        // File should not exist yet.
        assert!(!path.exists());

        ensure_default_config(&path).await.unwrap();
        assert!(path.exists());

        // Loading it back should give defaults.
        let config = load_config(&path).await.unwrap();
        assert_eq!(config, AppConfig::default());

        // cleanup
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn ensure_default_is_noop_when_file_exists() {
        let dir = temp_dir().join("ensure_noop");
        let path = dir.join("config.ini");

        // Write a custom config first.
        let custom = AppConfig {
            game_path: "D:\\Custom\\Game.exe".into(),
            ..AppConfig::default()
        };
        save_config(&path, &custom).await.unwrap();

        // ensure_default_config should NOT overwrite.
        ensure_default_config(&path).await.unwrap();

        let loaded = load_config(&path).await.unwrap();
        assert_eq!(loaded.game_path, "D:\\Custom\\Game.exe");

        // cleanup
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn save_creates_parent_directories() {
        let dir = temp_dir().join("nested").join("deep").join("dir");
        let path = dir.join("config.ini");

        save_config(&path, &AppConfig::default()).await.unwrap();
        assert!(path.exists());

        // cleanup
        std::fs::remove_dir_all(temp_dir().join("nested")).ok();
    }

    #[tokio::test]
    async fn migration_disables_gamepass_incognito_once_and_respects_later_opt_in() {
        let dir = std::env::temp_dir().join(format!("maplelink_mig_incog_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.ini");

        // Fresh default must have gamepass_incognito = false.
        assert!(!AppConfig::default().gamepass_incognito);

        // Simulate an existing user upgrading with `gamepass_incognito = true`.
        let legacy = AppConfig {
            gamepass_incognito: true,
            ..AppConfig::default()
        };
        save_config(&config_path, &legacy).await.unwrap();

        let mut loaded = load_config(&config_path).await.unwrap();
        assert!(loaded.gamepass_incognito);

        // First startup after update turns it off and persists to config.ini.
        run_startup_migrations(&dir, &config_path, &mut loaded).await;
        assert!(!loaded.gamepass_incognito);
        let reloaded = load_config(&config_path).await.unwrap();
        assert!(!reloaded.gamepass_incognito);

        // If the user explicitly turns it back on later, subsequent startups keep it on.
        let opted_in = AppConfig {
            gamepass_incognito: true,
            ..reloaded
        };
        save_config(&config_path, &opted_in).await.unwrap();
        let mut next_boot = load_config(&config_path).await.unwrap();
        run_startup_migrations(&dir, &config_path, &mut next_boot).await;
        assert!(next_boot.gamepass_incognito);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_lr_and_webview_cleanup_removes_stale_files_once_and_preserves_active_data() {
        let root = std::env::temp_dir().join(format!(
            "maplelink_mig_legacy_cleanup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);

        let roaming = root.join("roaming").join("com.maplelink.app");
        let local = root.join("local").join("com.maplelink.app");
        let temp = root.join("temp");
        let fallback = root.join("fallback");
        std::fs::create_dir_all(roaming.join("lr")).unwrap();
        std::fs::create_dir_all(roaming.join("EBWebView").join("Default")).unwrap();
        std::fs::create_dir_all(roaming.join("EBWebView").join("EBWebView")).unwrap();
        std::fs::create_dir_all(roaming.join("passkey-profile")).unwrap();
        std::fs::create_dir_all(local.join("EBWebView").join("Cache")).unwrap();
        std::fs::create_dir_all(
            temp.join("MapleLink")
                .join("gamepass-incognito")
                .join("123"),
        )
        .unwrap();
        std::fs::create_dir_all(
            temp.join("MapleLink")
                .join("recaptcha-incognito")
                .join("abc"),
        )
        .unwrap();
        std::fs::create_dir_all(fallback.join("MapleLink").join("lr")).unwrap();

        // Populate legacy LR files + active maple_le.dll + active user data.
        for f in [
            "LRProc.exe",
            "LRHookx32.dll",
            "LRHookx64.dll",
            "LRConfig.xml",
            "LRSubMenus.dll",
            "rslocalehook_hook.dll",
        ] {
            std::fs::write(roaming.join("lr").join(f), b"legacy").unwrap();
            std::fs::write(fallback.join("MapleLink").join("lr").join(f), b"legacy").unwrap();
        }
        std::fs::write(roaming.join("lr").join("maple_le.dll"), b"active-dll").unwrap();
        std::fs::write(roaming.join("config.ini"), b"[general]\n").unwrap();
        std::fs::write(roaming.join("accounts.json"), b"[]").unwrap();
        std::fs::write(roaming.join("passkey-profile").join("ext.bin"), b"keep").unwrap();
        std::fs::write(
            roaming.join("EBWebView").join("Default").join("Cookies"),
            b"remembered-gamepass",
        )
        .unwrap();
        std::fs::write(
            roaming.join("EBWebView").join("EBWebView").join("stale"),
            b"nested",
        )
        .unwrap();
        std::fs::write(local.join("EBWebView").join("Cache").join("f_001"), b"old").unwrap();
        std::fs::write(local.join(".webview_build"), b"12345").unwrap();
        std::fs::write(
            temp.join("MapleLink")
                .join("gamepass-incognito")
                .join("123")
                .join("data"),
            b"old",
        )
        .unwrap();

        // First startup: synchronous prep + background delete.
        let targets =
            prepare_legacy_cleanup(&roaming, Some(&local), &temp, fallback.to_str().unwrap())
                .expect("should return legacy webview targets");
        // Persistent roaming EBWebView ("remember me" GamaPass cookies) must stay untouched!
        assert!(roaming
            .join("EBWebView")
            .join("Default")
            .join("Cookies")
            .exists());
        finish_legacy_cleanup_targets(targets);

        // Legacy LR files gone; active maple_le.dll preserved; empty fallback MapleLink/lr removed.
        for f in [
            "LRProc.exe",
            "LRHookx32.dll",
            "LRHookx64.dll",
            "LRConfig.xml",
            "LRSubMenus.dll",
            "rslocalehook_hook.dll",
        ] {
            assert!(
                !roaming.join("lr").join(f).exists(),
                "{f} should be deleted"
            );
        }
        assert!(roaming.join("lr").join("maple_le.dll").exists());
        assert!(!fallback.join("MapleLink").join("lr").exists());

        // Legacy Tauri main-window WebView2 caches, nested EBWebView, & temp dirs gone;
        // persistent GamaPass cookies & user data 100% preserved!
        assert!(roaming
            .join("EBWebView")
            .join("Default")
            .join("Cookies")
            .exists());
        assert!(!roaming.join("EBWebView").join("EBWebView").exists());
        assert!(!local.join("EBWebView").exists());
        assert!(!local.join(".webview_build").exists());
        assert!(!temp.join("MapleLink").join("gamepass-incognito").exists());
        assert!(!temp.join("MapleLink").join("recaptcha-incognito").exists());
        assert!(roaming.join("config.ini").exists());
        assert!(roaming.join("accounts.json").exists());
        assert!(roaming.join("passkey-profile").join("ext.bin").exists());

        // Second startup is a complete no-op.
        assert!(
            prepare_legacy_cleanup(&roaming, Some(&local), &temp, fallback.to_str().unwrap())
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
