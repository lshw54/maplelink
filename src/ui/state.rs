//! Shared UI state types & constants matching the existing MapleLink spec.

use std::sync::Arc;

use gpui::Image;

use crate::commands::account::{GameAccountDto, GameCredentialsDto};
use crate::commands::auth::SavedAccountDto;
use crate::commands::passkey::PasskeySettingsDto;
use crate::commands::system::WebLaunchStatus;
use crate::models::session::SessionDto;
use crate::models::update::UpdateInfo;
use crate::services::beanfun_service::{AdvanceCheckState, QrCodeData};
use crate::services::classic_service::{ClassicAccount, ClassicCheck};
use crate::services::exe_rename_service::BeanfunRenameCheck;

pub const ANNOUNCEMENT_ID: &str = "2026-09-download-source";
pub const ANNOUNCEMENT_FORCED_SECONDS: u32 = 10;
pub const ONBOARDING_ID: &str = "v2";

pub const ANNOUNCEMENT_ARCHIVE: &[(&str, &str)] = &[
    ("2026-09-download-source", "2026-09"),
    ("2026-07-dual-track", "2026-07"),
];

pub const ONBOARDING_PAGES: &[(&str, &str)] = &[
    ("login", "key"),
    ("play", "play"),
    ("toolbox", "toolbox"),
    ("classic", "maple"),
    ("cafe", "monitor"),
    ("captcha", "lock"),
];

/// Snapshot of the user's page/mode before starting the interactive tour, so
/// finishing or skipping onboarding restores exactly where they were.
#[derive(Debug, Clone)]
pub struct OnboardingReturnState {
    pub page: Page,
    pub classic_mode: bool,
    pub login_view: LoginView,
    pub toolbox_tab: ToolboxTab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Login,
    Main,
    Toolbox,
    WebLaunch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginView {
    Normal,
    Qr,
    Totp,
    Verify,
    GamePass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolboxTab {
    Tools,
    Announcements,
    AccountManager,
    GamaPass,
    Settings,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    All,
    Appearance,
    Game,
    Launch,
    Network,
    Privacy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassicStatus {
    Idle,
    Launching,
    Launched,
    Failed,
    NeedsLogin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
    Loading,
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
}

#[derive(Debug, Clone)]
pub struct SessionTabData {
    pub session_id: String,
    pub session: SessionDto,
    pub game_accounts: Vec<GameAccountDto>,
    pub remain_point: i32,
    pub account_limit_notice: String,
    pub account_limit_max: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Probing,
    Downloading,
    Done,
    Error,
}

#[derive(Debug, Clone)]
pub struct UpdateUiState {
    pub available: Option<UpdateInfo>,
    pub dialog_open: bool,
    pub banner_dismissed: bool,
    pub use_proxy: bool,
    pub github_direct_ok: Option<bool>,
    pub status: UpdateStatus,
    pub downloaded: u64,
    pub total: u64,
    pub speed: u64,
    pub error: Option<String>,
}

impl Default for UpdateUiState {
    fn default() -> Self {
        Self {
            available: None,
            dialog_open: false,
            banner_dismissed: false,
            use_proxy: false,
            github_direct_ok: None,
            status: UpdateStatus::Idle,
            downloaded: 0,
            total: 0,
            speed: 0,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingCredentials {
    pub session_id: String,
    pub account: String,
    pub password: String,
    pub remember: bool,
}

#[derive(Clone)]
pub struct QrUiState {
    pub session_id: Option<String>,
    pub data: Option<QrCodeData>,
    pub image: Option<Arc<Image>>,
    pub status: String,
    pub error: Option<String>,
    pub remaining_secs: i32,
    pub enlarged: bool,
}

impl Default for QrUiState {
    fn default() -> Self {
        Self {
            session_id: None,
            data: None,
            image: None,
            status: "loading".to_string(),
            error: None,
            remaining_secs: 180,
            enlarged: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct VerifyUiState {
    pub url: Option<String>,
    pub state: Option<AdvanceCheckState>,
    pub captcha_image: Option<Arc<Image>>,
    pub web_verify_url: Option<String>,
    pub loading: bool,
    pub re_logging: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PatcherKilledInfo {
    pub client_version: String,
    pub server_version: String,
}

#[derive(Debug, Clone)]
pub struct AccountDetailModal {
    pub account: GameAccountDto,
    pub create_time: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AccountRenameModal {
    pub account: GameAccountDto,
    pub sync_server: bool,
}

#[derive(Debug, Clone)]
pub struct AccountContextMenuState {
    pub account: GameAccountDto,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone)]
pub struct DataTransferUiState {
    pub export_open: bool,
    pub export_encrypt: bool,
    pub import_path: Option<String>,
    pub import_disposal: String,
    pub import_needs_passphrase: bool,
    pub import_error: Option<String>,
}

impl Default for DataTransferUiState {
    fn default() -> Self {
        Self {
            export_open: false,
            export_encrypt: true,
            import_path: None,
            import_disposal: "recycle".to_string(),
            import_needs_passphrase: false,
            import_error: None,
        }
    }
}

/// Snapshot of runtime-fetched views used across Toolbox tabs.
#[derive(Debug, Clone, Default)]
pub struct ToolboxUiData {
    pub all_saved_accounts: Vec<SavedAccountDto>,
    pub account_filter_region: String, // "ALL" | "HK" | "TW"
    pub expanded_account: Option<String>,
    pub passkey_settings: Option<PasskeySettingsDto>,
    pub passkey_busy: bool,
    pub passkey_error: Option<String>,
    pub web_launch_status: Option<WebLaunchStatus>,
    pub web_launch_test_game: Option<String>,
    pub web_launch_test_gamania: Option<String>,
    pub web_launch_testing: bool,
    pub cache_cleaning: bool,
    pub cache_cleanup_msg: Option<String>,
    pub confirm_cache_cleanup: bool,
    pub confirm_reset_webview: bool,
    pub selected_announcement: Option<String>,
    pub announcement_kind: String, // "notice" | "update"
    pub checking_update: bool,
    pub update_checked_none: bool,
    pub platform_info: String,
    pub lr_error: Option<String>,
    pub settings_category: SettingsCategory,
    pub settings_search_query: String,
    pub detecting_game_path: bool,
}

/// Helper structs re-exported for subviews (session-scoped `(session_id, account_id)` -> OTP)
pub type CredMap = std::collections::HashMap<(String, String), GameCredentialsDto>;
pub type ClassicAccountsOpt = Option<Vec<ClassicAccount>>;
pub type ClassicCheckOpt = Option<ClassicCheck>;
pub type RenameCheckOpt = Option<BeanfunRenameCheck>;
