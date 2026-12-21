//! Application configuration models.

use serde::{Deserialize, Serialize};

use super::session::Region;

/// Full application configuration persisted as INI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub game_path: String,
    /// Optional parent directory for the LR fallback bundle.
    #[serde(default)]
    pub lr_fallback_dir: String,
    pub theme: Theme,
    pub language: Language,
    pub auto_update: bool,
    pub update_channel: UpdateChannel,
    pub skip_play_confirm: bool,
    pub auto_start: bool,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub region: Region,
    pub debug_logging: bool,
    #[serde(default = "default_true")]
    pub gamepass_incognito: bool,
    #[serde(default = "default_font_size")]
    pub font_size: FontSize,
    /// Traditional login mode (default: true).
    /// When true, only GUID + game path are passed to LRProc.
    /// When false, also passes server/port/account/otp args.
    #[serde(default = "default_true")]
    pub traditional_login: bool,
    /// Auto-kill Patcher.exe when launching the game (default: true).
    #[serde(default = "default_true")]
    pub auto_kill_patcher: bool,
    /// Account grid view mode (default: card).
    #[serde(default)]
    pub account_view_mode: AccountViewMode,
    /// Auto-login on startup when saved credentials are available (default: false).
    #[serde(default)]
    pub auto_login: bool,
    /// Auto-launch game after successful login (default: false).
    #[serde(default)]
    pub auto_launch_game: bool,
    /// Web-launch (official-site one-click): auto-open the game (default: true).
    #[serde(default = "default_true")]
    pub web_launch_auto_launch: bool,
    /// Web-launch (official-site one-click): auto-fill account/OTP into the game
    /// login window (default: true).
    #[serde(default = "default_true")]
    pub web_launch_auto_paste: bool,
    /// Web-launch: keep the interception on across restarts. Off by default —
    /// every start then turns it off, so forgetting it never leaves the
    /// official launch routed through MapleLink.
    #[serde(default)]
    pub web_launch_keep_on: bool,
    /// What to do when the window is closed (default: ask each time).
    #[serde(default)]
    pub close_behavior: CloseBehavior,
    /// Blur game-account / session names in the UI so they aren't leaked in
    /// screenshots (revealed on hover). Default: false.
    #[serde(default)]
    pub hide_account_names: bool,
    /// The user dismissed ("don't ask again") the China-IP prompt suggesting the
    /// exe be renamed to `Beanfun.exe` for accelerator compatibility. Default: false.
    #[serde(default)]
    pub beanfun_rename_dismissed: bool,
    /// Id of the announcement whose banner the user permanently closed. Empty
    /// means the banner shows. Publishing a new announcement (a new id) brings
    /// it back; the toolbox keeps every announcement readable regardless.
    #[serde(default)]
    pub announcement_dismissed_id: String,
    /// Route the embedded webviews through a loopback proxy so their traffic
    /// leaves through this process. Off by default: it only helps users behind a
    /// per-process accelerator or VPN, and a proxy in the path is one more thing
    /// that can break a sign-in.
    #[serde(default)]
    pub webview_via_proxy: bool,
    /// Set once the China-IP check has switched `webview_via_proxy` on by
    /// itself, so it only ever does so once and a user who turns it back off
    /// stays off.
    #[serde(default)]
    pub webview_proxy_auto_applied: bool,
    /// Feed the one-time password straight into the game window. A per-launch
    /// component state before, so turning it off lasted only until the panel
    /// remounted. Default on, which is what it always defaulted to.
    #[serde(default = "default_true")]
    pub otp_auto_input: bool,
    /// What Enter does with a game account selected: `"copy"` its ID, fetch
    /// its `"otp"` as if "Get OTP" had been clicked, or `"ask"` the first time
    /// and remember the answer. Default `"ask"`.
    #[serde(default = "default_enter_action")]
    pub enter_action: String,
    /// Café / shared-PC mode: closing the app wipes all local data (saved
    /// accounts, display overrides, config, logs, and the webview session) so the
    /// next user starts clean. Default: false. Because the wipe removes
    /// `config.ini`, this flag naturally resets to off on the next launch — a
    /// crash or hard-kill instead of a normal close leaves it on but unwiped.
    #[serde(default)]
    pub cafe_mode: bool,
    /// Manual path to Nexon Game Manager's executable, used to launch MapleStory
    /// Classic when the `ngm://` handler isn't auto-detected. Empty = auto-detect.
    #[serde(default)]
    pub classic_ngm_path: String,
    /// Default login view shown on startup: normal (account/password) or QR
    /// code. Only meaningful for TW — HK has no QR login, so it's ignored
    /// there. Default: normal.
    #[serde(default)]
    pub default_login_view: DefaultLoginView,
    /// When GitHub can't be reached directly, look its IPs up in the
    /// community-maintained `github-hosts` list and connect straight to them
    /// instead of going through a ghproxy mirror. Nothing on the machine is
    /// modified — the mapping lives in this process only. Default on: it costs
    /// nothing for users whose direct connection already works, since it is
    /// only consulted after that fails.
    #[serde(default = "default_true")]
    pub github_hosts: bool,
    /// Compact launcher: the main page collapses to a single narrow column
    /// (accounts, OTP, play) so the window can sit beside the game without
    /// covering it. Every other page keeps its size. Default: off.
    #[serde(default)]
    pub compact_ui: bool,
    /// UI accent colour as `#rrggbb`. Empty = the built-in maple orange.
    #[serde(default)]
    pub accent_color: String,
    /// Disable GPU hardware acceleration for both the GPUI Direct3D 11 UI
    /// (forces Microsoft Basic Render Driver / WARP CPU software renderer)
    /// and embedded WebView2 popups (`--disable-gpu`). Requires restart to
    /// take effect for the main UI. Default: false.
    #[serde(default)]
    pub disable_hardware_acceleration: bool,
}

fn default_enter_action() -> String {
    "ask".to_string()
}

/// The values `enter_action` takes; anything else reads as the default.
pub fn parse_enter_action(v: &str) -> Option<String> {
    let v = v.trim().to_lowercase();
    matches!(v.as_str(), "ask" | "copy" | "otp").then_some(v)
}

fn default_true() -> bool {
    true
}

fn default_font_size() -> FontSize {
    FontSize::Medium
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            game_path: String::new(),
            lr_fallback_dir: String::new(),
            theme: Theme::System,
            language: Language::ZhTW,
            auto_update: true,
            update_channel: UpdateChannel::Release,
            skip_play_confirm: true,
            auto_start: false,
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            region: Region::HK,
            debug_logging: false,
            gamepass_incognito: true,
            font_size: FontSize::Medium,
            traditional_login: true,
            auto_kill_patcher: true,
            account_view_mode: AccountViewMode::Card,
            auto_login: false,
            auto_launch_game: false,
            web_launch_auto_launch: true,
            web_launch_auto_paste: true,
            web_launch_keep_on: false,
            close_behavior: CloseBehavior::Ask,
            hide_account_names: false,
            beanfun_rename_dismissed: false,
            announcement_dismissed_id: String::new(),
            webview_via_proxy: false,
            webview_proxy_auto_applied: false,
            otp_auto_input: true,
            enter_action: default_enter_action(),
            cafe_mode: false,
            classic_ngm_path: String::new(),
            default_login_view: DefaultLoginView::Normal,
            github_hosts: true,
            compact_ui: false,
            accent_color: String::new(),
            disable_hardware_acceleration: false,
        }
    }
}

/// What happens when the user closes the main window.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CloseBehavior {
    /// Ask the user each time (quit vs. minimize to tray).
    #[default]
    Ask,
    /// Quit the app.
    Quit,
    /// Minimize to the system tray.
    Tray,
}

/// UI theme selection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Dark,
    Light,
}

/// Supported UI languages.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Language {
    #[serde(rename = "en-US")]
    EnUS,
    #[serde(rename = "zh-TW")]
    ZhTW,
    #[serde(rename = "zh-CN")]
    ZhCN,
}

/// Update channel preference.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateChannel {
    Release,
    PreRelease,
}

/// UI font size preference.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum FontSize {
    Small,
    Medium,
    Large,
    ExtraLarge,
}

/// Account grid view mode.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum AccountViewMode {
    #[default]
    Card,
    List,
}

/// Default login view shown on startup (TW-only; HK has no QR login).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DefaultLoginView {
    #[default]
    Normal,
    Qr,
}
