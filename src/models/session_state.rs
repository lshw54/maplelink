//! Per-session state for multi-session support.
//!
//! Each login session gets its own HTTP client, cookie jar, beanfun session,
//! game accounts, and serialization lock. This allows multiple accounts
//! (potentially across different regions) to be logged in simultaneously.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_ENCODING, ACCEPT_LANGUAGE, USER_AGENT,
};
use tokio::sync::{Mutex, RwLock};

use super::game_account::{AccountList, GameAccount};
use super::session::Session;

/// Unique identifier for a login session.
pub type SessionId = String;

/// In-progress TW Regular login, carried between the two reCAPTCHA phases.
///
/// Phase 1 (`tw_login_check`) bootstraps the session key + form token and
/// passes the first reCAPTCHA; phase 2 (`tw_login_submit`) reuses them to
/// submit the password with the second reCAPTCHA.
#[derive(Debug, Clone)]
pub struct PendingTwLogin {
    pub skey: String,
    pub form_token: String,
    pub account: String,
}

/// State for a single login session.
pub struct SessionState {
    /// Beanfun session (token, region, account name, etc.)
    pub session: RwLock<Option<Session>>,
    /// Game accounts associated with this session.
    pub game_accounts: RwLock<Vec<GameAccount>>,
    /// The account-limit notice from the last account list load ("" if none).
    pub account_limit_notice: RwLock<String>,
    /// HTTP client with its own cookie jar for this session.
    pub http_client: reqwest::Client,
    /// Cookie jar for reading cookies (e.g. bfWebToken).
    pub cookie_jar: Arc<reqwest::cookie::Jar>,
    /// Serializes beanfun HTTP operations for this session.
    pub bf_client_lock: Mutex<()>,
    /// Maps PID → account ID for game processes launched from this session.
    pub active_processes: RwLock<HashMap<u32, String>>,
    /// In-progress two-phase TW login state (set by `tw_login_check`).
    pub pending_tw_login: RwLock<Option<PendingTwLogin>>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionState {
    /// Create a new session state with a fresh HTTP client and cookie jar.
    ///
    /// Routes requests dynamically through the live `local_proxy` loopback port
    /// whenever the unified VPN/accelerator mode is active, and directly when
    /// it is off — so toggling VPN mode or suspending/restarting the
    /// `MapleStory.exe --vpn-proxy` helper across game launches never leaves an
    /// existing session stuck on a dead proxy port.
    pub fn new() -> Self {
        Self::new_with_proxy(None)
    }

    /// Create a new session state. When `explicit_proxy` is `Some`, uses that
    /// fixed proxy URL; otherwise follows `local_proxy::port()` dynamically on
    /// every request.
    pub fn new_with_proxy(explicit_proxy: Option<&str>) -> Self {
        let cookie_jar = Arc::new(reqwest::cookie::Jar::default());
        // Present as a current Chrome browser (UA + client hints) on every
        // request. These are constant for a browser so they're safe as
        // client-wide defaults; the TW login POSTs add per-request Sec-Fetch-*
        // via `with_browser_xhr_headers` in beanfun_service.
        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            USER_AGENT,
            HeaderValue::from_static(crate::services::http_util::USER_AGENT),
        );
        default_headers.insert(
            HeaderName::from_static("sec-ch-ua"),
            HeaderValue::from_static(
                "\"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\"",
            ),
        );
        default_headers.insert(
            HeaderName::from_static("sec-ch-ua-mobile"),
            HeaderValue::from_static("?0"),
        );
        default_headers.insert(
            HeaderName::from_static("sec-ch-ua-platform"),
            HeaderValue::from_static("\"Windows\""),
        );
        default_headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static("zh-TW,zh;q=0.9,en-US;q=0.8,en;q=0.7"),
        );
        default_headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        let mut builder = reqwest::Client::builder()
            .cookie_provider(cookie_jar.clone())
            .default_headers(default_headers)
            .http1_only()
            .tcp_nodelay(true)
            .pool_max_idle_per_host(8)
            .timeout(Duration::from_secs(30));

        if let Some(url) = explicit_proxy {
            if let Ok(proxy) = reqwest::Proxy::all(url) {
                builder = builder.proxy(proxy);
            }
        } else {
            let dynamic = reqwest::Proxy::custom(|_url| {
                crate::services::local_proxy::port().and_then(|port| {
                    format!("http://127.0.0.1:{port}")
                        .parse::<reqwest::Url>()
                        .ok()
                })
            });
            builder = builder.proxy(dynamic);
        }

        let http_client = builder.build().expect("failed to build HTTP client");

        Self {
            session: RwLock::new(None),
            game_accounts: RwLock::new(Vec::new()),
            account_limit_notice: RwLock::new(String::new()),
            http_client,
            cookie_jar,
            bf_client_lock: Mutex::new(()),
            active_processes: RwLock::new(HashMap::new()),
            pending_tw_login: RwLock::new(None),
        }
    }

    /// Replace the session's account list (and the limit notice that came
    /// with it) after a fresh load from beanfun.
    pub async fn store_account_list(&self, list: AccountList) {
        *self.game_accounts.write().await = list.accounts;
        *self.account_limit_notice.write().await = list.limit_notice;
    }

    /// Clear all in-memory credentials and game account data.
    pub async fn clear_credentials(&self) {
        *self.session.write().await = None;
        self.game_accounts.write().await.clear();
        self.account_limit_notice.write().await.clear();
        self.active_processes.write().await.clear();
        *self.pending_tw_login.write().await = None;
    }
}
