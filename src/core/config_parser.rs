//! Pure INI config parser and serializer — no I/O, no side effects.
//!
//! Handles four INI sections: `[general]`, `[game]`, `[appearance]`, `[window]`.
//! Malformed entries fall back to [`AppConfig::default()`] values with logged warnings.

use crate::core::error::ConfigError;
use crate::models::config::{
    AccountViewMode, AppConfig, DefaultLoginView, FontSize, Language, Theme, UpdateChannel,
};
use crate::models::session::Region;
use std::collections::HashMap;

/// Parse an INI-style string into an [`AppConfig`].
///
/// Malformed or unrecognised entries are silently skipped (with a `tracing::warn`),
/// and the corresponding field keeps its [`Default`] value.
pub fn parse_ini(input: &str) -> Result<AppConfig, ConfigError> {
    let defaults = AppConfig::default();
    let mut config = defaults.clone();
    let mut current_section = String::new();

    // Collect key-value pairs grouped by section.
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();

    for (line_no, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();

        // Skip empty lines and comments.
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        // Section header.
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].trim().to_lowercase();
            continue;
        }

        // Key = value pair.
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_lowercase();
            let value = value.trim().to_string();

            if current_section.is_empty() {
                tracing::warn!(
                    line = line_no + 1,
                    "key outside any section, skipping: {key}"
                );
                continue;
            }

            sections
                .entry(current_section.clone())
                .or_default()
                .insert(key, value);
        } else {
            tracing::warn!(line = line_no + 1, "malformed line, skipping: {raw_line}");
        }
    }

    // --- [general] ---
    if let Some(general) = sections.get("general") {
        if let Some(v) = general.get("region") {
            config.region = parse_region(v);
        }
        if let Some(v) = general.get("language") {
            config.language = parse_language(v);
        }
        if let Some(v) = general.get("auto_update") {
            config.auto_update = parse_bool(v, "auto_update", defaults.auto_update);
        }
        if let Some(v) = general.get("auto_start") {
            config.auto_start = parse_bool(v, "auto_start", defaults.auto_start);
        }
        if let Some(v) = general.get("debug_logging") {
            config.debug_logging = parse_bool(v, "debug_logging", defaults.debug_logging);
        }
        if let Some(v) = general.get("update_channel") {
            config.update_channel = parse_update_channel(v);
        }
        if let Some(v) = general.get("gamepass_incognito") {
            config.gamepass_incognito =
                parse_bool(v, "gamepass_incognito", defaults.gamepass_incognito);
        }
        if let Some(v) = general.get("traditional_login") {
            config.traditional_login =
                parse_bool(v, "traditional_login", defaults.traditional_login);
        }
        if let Some(v) = general.get("auto_kill_patcher") {
            config.auto_kill_patcher =
                parse_bool(v, "auto_kill_patcher", defaults.auto_kill_patcher);
        }
        if let Some(v) = general.get("auto_login") {
            config.auto_login = parse_bool(v, "auto_login", defaults.auto_login);
        }
        if let Some(v) = general.get("auto_launch_game") {
            config.auto_launch_game = parse_bool(v, "auto_launch_game", defaults.auto_launch_game);
        }
        if let Some(v) = general.get("close_behavior") {
            config.close_behavior = parse_close_behavior(v);
        }
        if let Some(v) = general.get("hide_account_names") {
            config.hide_account_names =
                parse_bool(v, "hide_account_names", defaults.hide_account_names);
        }
        if let Some(v) = general.get("beanfun_rename_dismissed") {
            config.beanfun_rename_dismissed = parse_bool(
                v,
                "beanfun_rename_dismissed",
                defaults.beanfun_rename_dismissed,
            );
        }
        if let Some(v) = general.get("cafe_mode") {
            config.cafe_mode = parse_bool(v, "cafe_mode", defaults.cafe_mode);
        }
        if let Some(v) = general.get("classic_ngm_path") {
            config.classic_ngm_path = v.clone();
        }
        if let Some(v) = general.get("announcement_dismissed_id") {
            config.announcement_dismissed_id = v.clone();
        }
        if let Some(v) = general.get("webview_via_proxy") {
            config.webview_via_proxy =
                parse_bool(v, "webview_via_proxy", defaults.webview_via_proxy);
        }
        if let Some(v) = general.get("otp_auto_input") {
            config.otp_auto_input = parse_bool(v, "otp_auto_input", defaults.otp_auto_input);
        }
        if let Some(v) = general.get("enter_action") {
            config.enter_action = crate::models::config::parse_enter_action(v)
                .unwrap_or_else(|| defaults.enter_action.clone());
        }
        if let Some(v) = general.get("webview_proxy_auto_applied") {
            config.webview_proxy_auto_applied = parse_bool(
                v,
                "webview_proxy_auto_applied",
                defaults.webview_proxy_auto_applied,
            );
        }
        if let Some(v) = general.get("default_login_view") {
            config.default_login_view = parse_default_login_view(v);
        }
        if let Some(v) = general.get("github_hosts") {
            config.github_hosts = parse_bool(v, "github_hosts", defaults.github_hosts);
        }
        if let Some(v) = general.get("compact_ui") {
            config.compact_ui = parse_bool(v, "compact_ui", defaults.compact_ui);
        }
        if let Some(v) = general.get("accent_color") {
            config.accent_color = v.clone();
        }
        if let Some(v) = general.get("disable_hardware_acceleration") {
            config.disable_hardware_acceleration = parse_bool(
                v,
                "disable_hardware_acceleration",
                defaults.disable_hardware_acceleration,
            );
        }
    }

    // --- [game] ---
    if let Some(game) = sections.get("game") {
        if let Some(v) = game.get("path") {
            config.game_path = v.clone();
        }
        if let Some(v) = game.get("lr_fallback_dir") {
            config.lr_fallback_dir = v.clone();
        }
        if let Some(v) = game.get("skip_play_confirm") {
            config.skip_play_confirm =
                parse_bool(v, "skip_play_confirm", defaults.skip_play_confirm);
        }
        if let Some(v) = game.get("web_launch_auto_launch") {
            config.web_launch_auto_launch =
                parse_bool(v, "web_launch_auto_launch", defaults.web_launch_auto_launch);
        }
        if let Some(v) = game.get("web_launch_auto_paste") {
            config.web_launch_auto_paste =
                parse_bool(v, "web_launch_auto_paste", defaults.web_launch_auto_paste);
        }
        if let Some(v) = game.get("web_launch_keep_on") {
            config.web_launch_keep_on =
                parse_bool(v, "web_launch_keep_on", defaults.web_launch_keep_on);
        }
    }

    // --- [appearance] ---
    if let Some(appearance) = sections.get("appearance") {
        if let Some(v) = appearance.get("theme") {
            config.theme = parse_theme(v);
        }
        if let Some(v) = appearance.get("font_size") {
            config.font_size = parse_font_size(v);
        }
        if let Some(v) = appearance.get("account_view_mode") {
            config.account_view_mode = parse_account_view_mode(v);
        }
    }

    // --- [window] ---
    if let Some(window) = sections.get("window") {
        if let Some(v) = window.get("x") {
            config.window_x = parse_optional_i32(v, "x");
        }
        if let Some(v) = window.get("y") {
            config.window_y = parse_optional_i32(v, "y");
        }
        if let Some(v) = window.get("width") {
            config.window_width = parse_optional_u32(v, "width");
        }
        if let Some(v) = window.get("height") {
            config.window_height = parse_optional_u32(v, "height");
        }
    }

    Ok(config)
}

/// Strip control line-breakers and NUL from free-form INI string values so
/// a single value cannot inject extra keys or `[section]` headers on save.
fn sanitize_ini_value(value: &str) -> String {
    value
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

/// Serialize an [`AppConfig`] into a pretty-printed INI string.
pub fn serialize_ini(config: &AppConfig) -> String {
    let mut out = String::new();

    // [general]
    out.push_str("[general]\n");
    out.push_str(&format!("region = {}\n", region_to_str(&config.region)));
    out.push_str(&format!(
        "language = {}\n",
        language_to_str(&config.language)
    ));
    out.push_str(&format!("auto_update = {}\n", config.auto_update));
    out.push_str(&format!("auto_start = {}\n", config.auto_start));
    out.push_str(&format!("debug_logging = {}\n", config.debug_logging));
    out.push_str(&format!(
        "update_channel = {}\n",
        update_channel_to_str(&config.update_channel)
    ));
    out.push_str(&format!(
        "gamepass_incognito = {}\n",
        config.gamepass_incognito
    ));
    out.push_str(&format!(
        "traditional_login = {}\n",
        config.traditional_login
    ));
    out.push_str(&format!(
        "auto_kill_patcher = {}\n",
        config.auto_kill_patcher
    ));
    out.push_str(&format!("auto_login = {}\n", config.auto_login));
    out.push_str(&format!("auto_launch_game = {}\n", config.auto_launch_game));
    out.push_str(&format!(
        "close_behavior = {}\n",
        close_behavior_to_str(&config.close_behavior)
    ));
    out.push_str(&format!(
        "hide_account_names = {}\n",
        config.hide_account_names
    ));
    out.push_str(&format!(
        "beanfun_rename_dismissed = {}\n",
        config.beanfun_rename_dismissed
    ));
    out.push_str(&format!("cafe_mode = {}\n", config.cafe_mode));
    out.push_str(&format!(
        "classic_ngm_path = {}\n",
        sanitize_ini_value(&config.classic_ngm_path)
    ));
    out.push_str(&format!(
        "announcement_dismissed_id = {}\n",
        sanitize_ini_value(&config.announcement_dismissed_id)
    ));
    out.push_str(&format!(
        "webview_via_proxy = {}\n",
        config.webview_via_proxy
    ));
    out.push_str(&format!(
        "webview_proxy_auto_applied = {}\n",
        config.webview_proxy_auto_applied
    ));
    out.push_str(&format!("otp_auto_input = {}\n", config.otp_auto_input));
    out.push_str(&format!(
        "enter_action = {}\n",
        sanitize_ini_value(&config.enter_action)
    ));
    out.push_str(&format!(
        "default_login_view = {}\n",
        default_login_view_to_str(&config.default_login_view)
    ));
    out.push_str(&format!("github_hosts = {}\n", config.github_hosts));
    out.push_str(&format!("compact_ui = {}\n", config.compact_ui));
    out.push_str(&format!(
        "accent_color = {}\n",
        sanitize_ini_value(&config.accent_color)
    ));
    out.push_str(&format!(
        "disable_hardware_acceleration = {}\n",
        config.disable_hardware_acceleration
    ));
    out.push('\n');

    // [game]
    out.push_str("[game]\n");
    out.push_str(&format!(
        "path = {}\n",
        sanitize_ini_value(&config.game_path)
    ));
    out.push_str(&format!(
        "lr_fallback_dir = {}\n",
        sanitize_ini_value(&config.lr_fallback_dir)
    ));
    out.push_str(&format!(
        "skip_play_confirm = {}\n",
        config.skip_play_confirm
    ));
    out.push_str(&format!(
        "web_launch_auto_launch = {}\n",
        config.web_launch_auto_launch
    ));
    out.push_str(&format!(
        "web_launch_auto_paste = {}\n",
        config.web_launch_auto_paste
    ));
    out.push_str(&format!(
        "web_launch_keep_on = {}\n",
        config.web_launch_keep_on
    ));
    out.push('\n');

    // [appearance]
    out.push_str("[appearance]\n");
    out.push_str(&format!("theme = {}\n", theme_to_str(&config.theme)));
    out.push_str(&format!(
        "font_size = {}\n",
        font_size_to_str(&config.font_size)
    ));
    out.push_str(&format!(
        "account_view_mode = {}\n",
        account_view_mode_to_str(&config.account_view_mode)
    ));
    out.push('\n');

    // [window]
    out.push_str("[window]\n");
    if let Some(x) = config.window_x {
        out.push_str(&format!("x = {x}\n"));
    }
    if let Some(y) = config.window_y {
        out.push_str(&format!("y = {y}\n"));
    }
    if let Some(w) = config.window_width {
        out.push_str(&format!("width = {w}\n"));
    }
    if let Some(h) = config.window_height {
        out.push_str(&format!("height = {h}\n"));
    }

    out
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

fn parse_bool(value: &str, field: &str, default: bool) -> bool {
    match value.to_lowercase().as_str() {
        "true" | "1" | "yes" => true,
        "false" | "0" | "no" => false,
        _ => {
            tracing::warn!("invalid bool for '{field}': '{value}', using default");
            default
        }
    }
}

fn parse_region(value: &str) -> Region {
    match value.to_uppercase().as_str() {
        "TW" => Region::TW,
        "HK" => Region::HK,
        _ => {
            tracing::warn!("unknown region '{value}', falling back to default");
            AppConfig::default().region
        }
    }
}

fn parse_language(value: &str) -> Language {
    match value {
        "en-US" => Language::EnUS,
        "zh-TW" => Language::ZhTW,
        "zh-CN" => Language::ZhCN,
        _ => {
            tracing::warn!("unknown language '{value}', falling back to default");
            AppConfig::default().language
        }
    }
}

fn parse_theme(value: &str) -> Theme {
    match value.to_lowercase().as_str() {
        "system" => Theme::System,
        "dark" => Theme::Dark,
        "light" => Theme::Light,
        _ => {
            tracing::warn!("unknown theme '{value}', falling back to default");
            AppConfig::default().theme
        }
    }
}

fn parse_update_channel(value: &str) -> UpdateChannel {
    match value.to_lowercase().replace('_', "-").as_str() {
        "release" => UpdateChannel::Release,
        "pre-release" | "prerelease" => UpdateChannel::PreRelease,
        _ => {
            tracing::warn!("unknown update_channel '{value}', falling back to default");
            AppConfig::default().update_channel
        }
    }
}

fn parse_font_size(value: &str) -> FontSize {
    match value.to_lowercase().as_str() {
        "small" => FontSize::Small,
        "medium" => FontSize::Medium,
        "large" => FontSize::Large,
        "extra-large" => FontSize::ExtraLarge,
        _ => {
            tracing::warn!("unknown font_size '{value}', falling back to default");
            FontSize::Medium
        }
    }
}

fn parse_optional_i32(value: &str, field: &str) -> Option<i32> {
    match value.parse::<i32>() {
        Ok(n) => Some(n),
        Err(_) => {
            tracing::warn!("invalid i32 for '{field}': '{value}', skipping");
            None
        }
    }
}

fn parse_optional_u32(value: &str, field: &str) -> Option<u32> {
    match value.parse::<u32>() {
        Ok(n) => Some(n),
        Err(_) => {
            tracing::warn!("invalid u32 for '{field}': '{value}', skipping");
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Serialization helpers
// ---------------------------------------------------------------------------

fn region_to_str(region: &Region) -> &'static str {
    match region {
        Region::TW => "TW",
        Region::HK => "HK",
    }
}

fn language_to_str(lang: &Language) -> &'static str {
    match lang {
        Language::EnUS => "en-US",
        Language::ZhTW => "zh-TW",
        Language::ZhCN => "zh-CN",
    }
}

fn theme_to_str(theme: &Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Dark => "dark",
        Theme::Light => "light",
    }
}

fn update_channel_to_str(channel: &UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Release => "release",
        UpdateChannel::PreRelease => "pre-release",
    }
}

fn font_size_to_str(size: &FontSize) -> &'static str {
    match size {
        FontSize::Small => "small",
        FontSize::Medium => "medium",
        FontSize::Large => "large",
        FontSize::ExtraLarge => "extra-large",
    }
}

fn parse_account_view_mode(value: &str) -> AccountViewMode {
    match value.to_lowercase().as_str() {
        "list" => AccountViewMode::List,
        "card" => AccountViewMode::Card,
        _ => AccountViewMode::Card,
    }
}

fn account_view_mode_to_str(mode: &AccountViewMode) -> &'static str {
    match mode {
        AccountViewMode::Card => "card",
        AccountViewMode::List => "list",
    }
}

fn parse_close_behavior(value: &str) -> crate::models::config::CloseBehavior {
    use crate::models::config::CloseBehavior;
    match value.to_lowercase().as_str() {
        "quit" => CloseBehavior::Quit,
        "tray" => CloseBehavior::Tray,
        _ => CloseBehavior::Ask,
    }
}

fn close_behavior_to_str(mode: &crate::models::config::CloseBehavior) -> &'static str {
    use crate::models::config::CloseBehavior;
    match mode {
        CloseBehavior::Ask => "ask",
        CloseBehavior::Quit => "quit",
        CloseBehavior::Tray => "tray",
    }
}

fn parse_default_login_view(value: &str) -> DefaultLoginView {
    match value.to_lowercase().as_str() {
        "normal" => DefaultLoginView::Normal,
        "qr" => DefaultLoginView::Qr,
        _ => {
            tracing::warn!("unknown default_login_view '{value}', falling back to default");
            DefaultLoginView::Normal
        }
    }
}

fn default_login_view_to_str(view: &DefaultLoginView) -> &'static str {
    match view {
        DefaultLoginView::Normal => "normal",
        DefaultLoginView::Qr => "qr",
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_full_valid_ini() {
        let ini = "\
[general]
region = HK
language = zh-TW
auto_update = true
auto_start = false
debug_logging = false

[game]
path = C:\\Nexon\\MapleStory\\MapleStory.exe
locale = zh-TW
skip_play_confirm = false

[appearance]
theme = dark

[window]
x = 100
y = 200
width = 600
height = 480
";
        let config = parse_ini(ini).unwrap();
        assert_eq!(config.region, Region::HK);
        assert_eq!(config.language, Language::ZhTW);
        assert!(config.auto_update);
        assert!(!config.auto_start);
        assert!(!config.debug_logging);
        assert_eq!(config.game_path, "C:\\Nexon\\MapleStory\\MapleStory.exe");
        assert!(!config.skip_play_confirm);
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.window_x, Some(100));
        assert_eq!(config.window_y, Some(200));
        assert_eq!(config.window_width, Some(600));
        assert_eq!(config.window_height, Some(480));
    }

    #[test]
    fn parse_empty_string_returns_defaults() {
        let config = parse_ini("").unwrap();
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn malformed_entries_use_defaults() {
        let ini = "\
[general]
region = INVALID
language = klingon
auto_update = maybe

[window]
x = not_a_number
";
        let config = parse_ini(ini).unwrap();
        let defaults = AppConfig::default();
        assert_eq!(config.region, defaults.region);
        assert_eq!(config.language, defaults.language);
        // malformed bool falls back to the field's default (auto_update defaults to true)
        assert_eq!(config.auto_update, defaults.auto_update);
        assert_eq!(config.window_x, None);
    }

    #[test]
    fn serialize_then_parse_round_trip() {
        let original = AppConfig {
            game_path: "D:\\Games\\Maple.exe".into(),
            lr_fallback_dir: r"D:\Game Tools".into(),
            theme: Theme::Light,
            language: Language::EnUS,
            auto_update: false,
            update_channel: UpdateChannel::PreRelease,
            skip_play_confirm: true,
            auto_start: true,
            window_x: Some(-50),
            window_y: Some(300),
            window_width: Some(1024),
            window_height: Some(768),
            region: Region::TW,
            debug_logging: true,
            gamepass_incognito: false,
            font_size: crate::models::config::FontSize::Large,
            traditional_login: false,
            auto_kill_patcher: false,
            account_view_mode: crate::models::config::AccountViewMode::List,
            auto_login: false,
            auto_launch_game: false,
            web_launch_auto_launch: false,
            web_launch_auto_paste: true,
            web_launch_keep_on: true,
            close_behavior: crate::models::config::CloseBehavior::Tray,
            hide_account_names: true,
            beanfun_rename_dismissed: true,
            cafe_mode: true,
            classic_ngm_path: r"C:\NGM\ngm.exe".into(),
            announcement_dismissed_id: String::new(),
            webview_via_proxy: false,
            webview_proxy_auto_applied: false,
            otp_auto_input: true,
            enter_action: "otp".into(),
            default_login_view: DefaultLoginView::Qr,
            github_hosts: false,
            compact_ui: true,
            accent_color: "#3b82f6".into(),
            disable_hardware_acceleration: true,
        };
        let ini = serialize_ini(&original);
        let parsed = parse_ini(&ini).unwrap();
        assert_eq!(parsed, original);
    }

    #[test]
    fn serialize_omits_none_window_fields() {
        let config = AppConfig::default();
        let ini = serialize_ini(&config);
        // Match whole keys: a bare "y =" also matches any key ending in that
        // letter, which quietly ties this test to unrelated field names.
        for key in ["window_x", "window_y", "window_width", "window_height"] {
            let prefix = format!("{key} =");
            assert!(
                !ini.lines().any(|l| l.trim_start().starts_with(&prefix)),
                "{key} should be omitted when unset"
            );
        }
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let ini = "\
# This is a comment
; Another comment

[general]
region = TW
";
        let config = parse_ini(ini).unwrap();
        assert_eq!(config.region, Region::TW);
    }
}
