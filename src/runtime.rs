//! Core application runtime replacing Tauri's `AppHandle`, `State`, and IPC event bus.
//!
//! All UI <-> backend calls happen directly in-process as typed Rust function calls
//! (zero JSON serialization, zero IPC overhead). Asynchronous backend notifications
//! flow through a typed `tokio::sync::broadcast` channel (`AppEvent`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use tokio::sync::broadcast;

use crate::commands::client::ClientJobs;
use crate::models::app_state::AppState;
use crate::models::config::AppConfig;
use crate::models::session::SessionDto;
use crate::models::update::UpdateInfo;
use crate::services::classic_service::ClassicAccount;
use crate::services::client_manager::{FileEvent, Progress};
use crate::services::game_download::ManifestAttempt;
use crate::services::{account_storage, config_service};

/// Standard OS directories matching the existing MapleLink on-disk layout
/// (`%APPDATA%/com.maplelink.app` & `%LOCALAPPDATA%/com.maplelink.app/logs`)
/// so existing users keep all saved accounts, display overrides, and config.ini.
#[derive(Debug, Clone)]
pub struct AppDirs {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl AppDirs {
    pub fn resolve() -> Self {
        let app_id = "com.maplelink.app";
        let roaming = dirs::config_dir()
            .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        let local = dirs::data_local_dir()
            .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
            .unwrap_or_else(|| roaming.clone());

        let config_dir = roaming.join(app_id);
        let data_dir = roaming.join(app_id);
        let log_dir = local.join(app_id).join("logs");

        let _ = std::fs::create_dir_all(&config_dir);
        let _ = std::fs::create_dir_all(&log_dir);

        Self {
            config_dir,
            data_dir,
            log_dir,
        }
    }
}

/// Real-time log entry captured by the in-memory tracing layer for the Debug Console.
#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: String,
    pub target: String,
    pub message: String,
}

/// Typed in-process event bus replacing Tauri's stringly-typed JSON events.
#[derive(Debug, Clone)]
pub enum AppEvent {
    ConfigChanged(String),
    UpdateAvailable(UpdateInfo),
    UpdateProbingMirrors,
    UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
        speed: u64,
    },
    PatcherKilled {
        client_version: String,
        server_version: String,
    },
    GamePassLoginComplete(SessionDto),
    GamePassLoginError(String),
    GamePassLoginCancelled,
    RecaptchaToken {
        token: String,
        step: String,
    },
    RecaptchaCancelled,
    ClassicLaunched,
    ClassicLaunchFailed,
    ClassicLaunchTimeout,
    ClassicNeedsLogin,
    ClassicSelectAccount(Vec<ClassicAccount>),
    ClientManifestAttempt(ManifestAttempt),
    ClientScanProgress(Progress),
    ClientDownloadProgress(Progress),
    ClientDownloadFile(FileEvent),
    BrowserNav {
        url: String,
        title: String,
        can_go_back: bool,
        can_go_forward: bool,
        loading: bool,
    },
    BrowserNotice(String),
    DebugWindowClosed,
    OpenClientManager,
    OpenDebugConsole(bool),
    AppCloseRequested,
    ShowMainWindow,
    QuitRequested,
    Log(LogEntry),
}

static GLOBAL_RUNTIME: OnceLock<Arc<AppRuntime>> = OnceLock::new();

/// Process-wide native runtime shared between GPUI views, background tasks,
/// system tray, and native WebView2 popup windows.
pub struct AppRuntime {
    pub dirs: AppDirs,
    pub state: Arc<AppState>,
    pub client_jobs: Arc<ClientJobs>,
    pub events: broadcast::Sender<AppEvent>,
    pub tokio: Arc<tokio::runtime::Runtime>,
}

impl AppRuntime {
    /// Initialise the global runtime with parallel startup I/O.
    ///
    /// Loads `config.ini`, `accounts.dat`, and `display_overrides.dat` concurrently
    /// via `tokio::join!` instead of sequential blocking reads.
    pub fn init() -> Arc<Self> {
        if let Some(existing) = GLOBAL_RUNTIME.get() {
            return existing.clone();
        }

        let dirs = AppDirs::resolve();
        let tokio = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("maplelink-tokio")
                .build()
                .expect("failed to build tokio runtime"),
        );

        let config_path = dirs.config_dir.join("config.ini");
        let accounts_path = dirs.config_dir.join("accounts.json");
        let overrides_path = dirs.config_dir.join("display_overrides.json");

        // Parallel startup I/O: read config, saved accounts, and display overrides concurrently.
        let (config, saved_accounts, display_overrides) = tokio.block_on(async {
            let cfg_fut = async {
                let _ = config_service::ensure_default_config(&config_path).await;
                let mut cfg = config_service::load_config(&config_path)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!("failed to load config, using defaults: {e}");
                        AppConfig::default()
                    });
                config_service::run_startup_migrations(&dirs.config_dir, &config_path, &mut cfg)
                    .await;
                cfg
            };
            let acct_fut = account_storage::load_accounts(&accounts_path);
            let ovr_fut = account_storage::load_display_overrides(&overrides_path);
            tokio::join!(cfg_fut, acct_fut, ovr_fut)
        });

        tracing::info!(
            "startup loaded: config={}, accounts={}, overrides={}",
            config_path.display(),
            saved_accounts.len(),
            display_overrides.names.len()
        );

        // One-time upgrade cleanup: remove legacy Locale Remulator files and old Tauri
        // WebView2 caches (heavy recursive deletion runs off the startup critical path).
        if let Some(cleanup_targets) = config_service::prepare_legacy_cleanup(
            &dirs.config_dir,
            dirs.log_dir.parent(),
            &std::env::temp_dir(),
            &config.lr_fallback_dir,
        ) {
            tokio.spawn_blocking(move || {
                config_service::finish_legacy_cleanup_targets(cleanup_targets);
            });
        }

        if !config.web_launch_keep_on {
            crate::services::web_launch::reset_on_startup();
        }

        let http_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .pool_max_idle_per_host(8)
            .tcp_nodelay(true)
            .build()
            .expect("failed to build HTTP client");

        let state = Arc::new(AppState {
            sessions: tokio::sync::RwLock::new(HashMap::new()),
            config: tokio::sync::RwLock::new(config),
            config_path,
            saved_accounts: tokio::sync::RwLock::new(saved_accounts),
            accounts_path,
            overrides_path,
            display_overrides: tokio::sync::RwLock::new(display_overrides),
            http_client,
        });

        let (events, _) = broadcast::channel(512);

        let rt = Arc::new(Self {
            dirs,
            state,
            client_jobs: Arc::new(ClientJobs::default()),
            events,
            tokio,
        });

        let _ = GLOBAL_RUNTIME.set(rt.clone());
        rt
    }

    pub fn global() -> Option<Arc<Self>> {
        GLOBAL_RUNTIME.get().cloned()
    }

    pub fn emit(&self, event: AppEvent) {
        let _ = self.events.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    pub fn spawn<F>(&self, fut: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tokio.spawn(fut)
    }

    pub fn spawn_blocking<F, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.tokio.spawn_blocking(f)
    }

    /// Async graceful quit usable from Tokio worker tasks (such as `restart_app`
    /// and `apply_beanfun_rename`) without nested `block_on`.
    pub async fn prepare_quit_async(&self) {
        crate::services::native_webview::close_all();
        crate::services::gamepass_extensions::close_all();
        crate::services::ggm_launch::clear_spare().await;
        crate::services::local_proxy::stop().await;

        let (cafe, game_path, snapshot) = {
            let cfg = self.state.config.read().await;
            (cfg.cafe_mode, cfg.game_path.clone(), cfg.clone())
        };

        self.state.clear_all_sessions().await;

        if cafe {
            crate::services::cafe_service::wipe_local_data(
                &self.dirs.log_dir,
                &self.dirs.data_dir,
                &game_path,
                &self.state,
            );
        } else {
            let _ = config_service::save_config(&self.state.config_path, &snapshot).await;
        }
    }

    /// Graceful quit for synchronous UI-thread callers: awaits full teardown,
    /// Café Mode wipe (or config save), session clear, and webview close.
    pub fn prepare_quit(&self) {
        self.tokio.block_on(self.prepare_quit_async());
    }
}
