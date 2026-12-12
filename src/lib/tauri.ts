import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { errorMessage } from "./errors";
import type {
  AccountLimitDto,
  AddServiceAccountDto,
  SessionDto,
  QrCodeData,
  QrPollResult,
  GameAccountDto,
  GameCredentialsDto,
  AppConfigDto,
  UpdateInfoDto,
  SavedAccountDto,
  LastSavedAccountDto,
  AdvanceCheckState,
  WebLaunchStatus,
  WebLaunchTestCode,
  GameDownloadDto,
  FullClientInfoDto,
  ClientManifestDto,
  ClientScanReportDto,
  ClientDownloadReportDto,
  ClientLocalVersionDto,
  ClientNetworkStatusDto,
  ClientRemoveReportDto,
  ClientSourceTestsDto,
  BeanfunRenameCheck,
  ClassicCheckDto,
  PasskeySettingsDto,
  BrowserBookmark,
  BrowserConnectionInfo,
  BrowserNavState,
} from "./types";

/** Typed Tauri command invoker — all backend IPC goes through here. */
export const commands = {
  // Session management
  createSession: () => invoke<string>("create_session"),

  // Auth (session-specific)
  login: (sessionId: string, account: string, password: string) =>
    invoke<SessionDto>("login", { sessionId, account, password }),
  // TW Regular (帳密) two-phase reCAPTCHA login
  twLoginCheck: (sessionId: string, account: string, recaptchaCheck: string) =>
    invoke("tw_login_check", { sessionId, account, recaptchaCheck }),
  twLoginSubmit: (sessionId: string, password: string, recaptchaLogin: string) =>
    invoke<SessionDto>("tw_login_submit", { sessionId, password, recaptchaLogin }),
  openRecaptchaWindow: (step: "check" | "login") => invoke("open_recaptcha_window", { step }),
  closeRecaptchaWindow: () => invoke("close_recaptcha_window"),
  qrLoginStart: (sessionId: string) => invoke<QrCodeData>("qr_login_start", { sessionId }),
  qrLoginPoll: (sessionId: string, sessionKey: string, verificationToken: string) =>
    invoke<QrPollResult>("qr_login_poll", { sessionId, sessionKey, verificationToken }),
  totpVerify: (sessionId: string, code: string) =>
    invoke<SessionDto>("totp_verify", { sessionId, code }),
  getAdvanceCheck: (sessionId: string, url?: string) =>
    invoke<AdvanceCheckState>("get_advance_check", { sessionId, url: url ?? null }),
  submitAdvanceCheck: (
    sessionId: string,
    params: {
      viewstate: string;
      viewstateGenerator: string;
      eventValidation: string;
      samplecaptcha: string;
      submitUrl: string;
      verifyCode: string;
      captchaCode: string;
    },
  ) => invoke<boolean>("submit_advance_check", { sessionId, ...params }),
  refreshAdvanceCheckCaptcha: (sessionId: string, samplecaptcha: string) =>
    invoke<string>("refresh_advance_check_captcha", { sessionId, samplecaptcha }),
  logout: (sessionId: string) => invoke("logout", { sessionId }),

  // Saved accounts (global — no sessionId)
  // The login form passes the region it is showing: its reload races the
  // set_config that carries a region flip to the backend, so a lookup left to
  // the backend's region can answer for the old one.
  getSavedAccounts: (region: string) => invoke<SavedAccountDto[]>("get_saved_accounts", { region }),
  getAllSavedAccounts: () => invoke<SavedAccountDto[]>("get_all_saved_accounts"),
  getLastSavedAccount: (region: string) =>
    invoke<LastSavedAccountDto | null>("get_last_saved_account", { region }),
  getSavedAccountDetail: (account: string, region: string) =>
    invoke<LastSavedAccountDto | null>("get_saved_account_detail", { account, region }),
  deleteSavedAccount: (account: string, region?: string) =>
    invoke<boolean>("delete_saved_account", { account, region }),
  saveVerifyInfo: (account: string, verifyInfo: string) =>
    invoke("save_verify_info", { account, verifyInfo }),
  saveLoginCredentials: (account: string, password: string, rememberPassword: boolean) =>
    invoke("save_login_credentials", { account, password, rememberPassword }),

  // Accounts (session-specific)
  getGameAccounts: (sessionId: string) =>
    invoke<GameAccountDto[]>("get_game_accounts", { sessionId }),
  refreshAccounts: (sessionId: string) =>
    invoke<GameAccountDto[]>("refresh_accounts", { sessionId }),
  /** Copy via the backend — the webview's clipboard needs focus, which the game
   *  window takes during auto-input. */
  copyToClipboard: (text: string) => invoke<boolean>("copy_to_clipboard", { text }),
  getGameCredentials: (sessionId: string, accountId: string) =>
    invoke<GameCredentialsDto>("get_game_credentials", { sessionId, accountId }),
  getAccountCreateTime: (sessionId: string, accountId: string) =>
    invoke<string>("get_account_create_time", { sessionId, accountId }),
  autoPasteOtp: (sessionId: string, accountId: string) =>
    invoke<boolean>("auto_paste_otp", { sessionId, accountId }),
  changeAccountDisplayName: (sessionId: string, accountId: string, newName: string) =>
    invoke<boolean>("change_account_display_name", { sessionId, accountId, newName }),
  addServiceAccount: (sessionId: string, displayName: string) =>
    invoke<AddServiceAccountDto>("add_service_account", { sessionId, displayName }),
  getServiceContract: (sessionId: string) => invoke<string>("get_service_contract", { sessionId }),
  getAccountLimit: (sessionId: string) =>
    invoke<AccountLimitDto>("get_account_limit", { sessionId }),
  setDisplayOverride: (accountId: string, displayName: string) =>
    invoke("set_display_override", { accountId, displayName }),
  setAccountOrder: (order: string[]) => invoke("set_account_order", { order }),
  getAuthEmail: (sessionId: string) => invoke<string>("get_auth_email", { sessionId }),

  // Launcher
  launchGame: (sessionId: string, accountId: string, otp?: string) =>
    invoke<number>("launch_game", { sessionId, accountId, otp: otp ?? null }),
  launchGameDirect: (updatedDir?: string) => invoke<number>("launch_game_direct", { updatedDir }),
  isGameRunning: () => invoke<boolean>("is_game_running"),
  getGamePid: () => invoke<number>("get_game_pid"),
  /** Resolves once the game is confirmed gone; false if it outlived the wait. */
  killGame: () => invoke<boolean>("kill_game"),

  // Config (global)
  getConfig: () => invoke<AppConfigDto>("get_config"),
  setConfig: (key: string, value: string) => invoke("set_config", { key, value }),

  // Update (global)
  /**
   * Check for an update.
   *
   * `manual` means the user asked, and deliberately bypasses the `auto_update`
   * setting — so only pass true from an explicit "check now" action. Background
   * checks must pass false, or they report updates to users who turned the
   * setting off.
   */
  checkUpdate: (manual = true) => invoke<UpdateInfoDto | null>("check_update", { manual }),
  applyUpdate: (downloadUrl: string, useProxy?: boolean) =>
    invoke<string>("apply_update", { downloadUrl, useProxy }),
  testGithubAccess: () => invoke<boolean>("test_github_access"),
  restartApp: () => invoke("restart_app"),

  // System (global unless noted)
  resizeWindow: (page: string, announcementBar?: boolean, updateBar?: boolean) =>
    invoke("resize_window", { page, announcementBar, updateBar }),
  openFileDialog: () => invoke<string | null>("open_file_dialog"),
  getAppVersion: () => invoke<string>("get_app_version"),
  getPlatformInfo: () => invoke<string>("get_platform_info"),
  logFrontendError: (level: string, module: string, message: string) =>
    invoke("log_frontend_error", { level, module, message }),
  // Web-login game-launch interception (opt-in registry toggle)
  setWebLaunchIntercept: (enabled: boolean) => invoke("set_web_launch_intercept", { enabled }),
  getWebLaunchStatus: () => invoke<WebLaunchStatus>("get_web_launch_status"),
  webLaunchTestGame: () => invoke<WebLaunchTestCode>("web_launch_test_game"),
  webLaunchTestGamania: () => invoke<WebLaunchTestCode>("web_launch_test_gamania"),
  toggleDebugWindow: (enable: boolean) => invoke("toggle_debug_window", { enable }),
  openLogFolder: () => invoke("open_log_folder"),
  openDataFolder: () => invoke("open_data_folder"),
  /**
   * Open an external http(s) link in the user's browser.
   *
   * Always use this instead of `@tauri-apps/plugin-shell`'s `open()`: MapleLink
   * runs elevated, so a browser it spawns directly inherits the admin token and
   * corrupts the user's real browser profile.
   */
  openExternal: (url: string) => invoke("open_external", { url }),
  getRecentLogs: () => invoke<string>("get_recent_logs"),
  openWebPopup: (url: string, title: string) => invoke("open_web_popup", { url, title }),

  // Beanfun points (session-specific)
  openGashPopup: (sessionId: string) => invoke("open_gash_popup", { sessionId }),
  openCustomerService: (sessionId: string) => invoke("open_customer_service", { sessionId }),
  openAuthPopup: (sessionId: string, url: string, title: string) =>
    invoke("open_auth_popup", { sessionId, url, title }),

  // Beanfun browser — one window, a toolbar webview above the content webview
  openBeanfunBrowser: (sessionId: string, url?: string) =>
    invoke("open_beanfun_browser", { sessionId, url: url ?? null }),
  browserNavigate: (url: string) => invoke("browser_navigate", { url }),
  browserBack: () => invoke("browser_back"),
  browserForward: () => invoke("browser_forward"),
  browserReload: () => invoke("browser_reload"),
  browserState: () => invoke<BrowserNavState>("browser_state"),
  browserBookmarks: () => invoke<BrowserBookmark[]>("browser_bookmarks"),
  browserToolbarReady: () => invoke("browser_toolbar_ready"),
  browserOpenExternal: (url: string) => invoke("browser_open_external", { url }),
  browserConnectionInfo: () => invoke<BrowserConnectionInfo>("browser_connection_info"),
  browserSetChromeHeight: (height: number) => invoke("browser_set_chrome_height", { height }),
  pingSession: (sessionId: string) => invoke<boolean>("ping_session", { sessionId }),
  getRemainPoint: (sessionId: string) => invoke<number>("get_remain_point", { sessionId }),

  // Game path detection (global)
  detectGamePath: () => invoke<string | null>("detect_game_path"),

  // Cleanup (global)
  cleanupGameCache: () => invoke<string>("cleanup_game_cache"),
  checkBeanfunRename: () => invoke<BeanfunRenameCheck>("check_beanfun_rename"),
  applyBeanfunRename: () => invoke("apply_beanfun_rename"),
  resetWebviewData: () => invoke("reset_webview_data"),

  // Official client download list (global)
  getGameDownloadList: () => invoke<GameDownloadDto[]>("get_game_download_list"),
  getGameFullClientInfo: () => invoke<FullClientInfoDto>("get_game_full_client_info"),
  saveGameFullClientTorrent: () => invoke<boolean>("save_game_full_client_torrent"),

  // Client manager (its own window): compare a local install and fetch back
  // whatever does not match the official manifest.
  openClientManagerWindow: () => invoke("open_client_manager_window"),
  clientLoadManifest: (vpn: boolean) => invoke<ClientManifestDto>("client_load_manifest", { vpn }),
  clientResetNetwork: () => invoke("client_reset_network"),
  clientScan: (dir: string, mode: "quick" | "full") =>
    invoke<ClientScanReportDto>("client_scan", { dir, mode }),
  clientPreload: (vpn: boolean) =>
    invoke<ClientDownloadReportDto>("client_download", { dir: "", paths: [], vpn, preload: true }),
  clientDownload: (dir: string, paths: string[], concurrency: number, vpn: boolean) =>
    invoke<ClientDownloadReportDto>("client_download", { dir, paths, concurrency, vpn }),
  clientCancel: () => invoke("client_cancel"),
  clientSetPaused: (paused: boolean) => invoke("client_set_paused", { paused }),
  prefGet: (key: string) => invoke<string | null>("pref_get", { key }),
  prefSet: (key: string, value: string) => invoke("pref_set", { key, value }),
  clientFreeSpace: (dir: string) => invoke<number | null>("client_free_space", { dir }),
  clientNetworkStatus: () => invoke<ClientNetworkStatusDto>("client_network_status"),
  clientTestSources: () => invoke<ClientSourceTestsDto>("client_test_sources"),
  clientRemoveExtra: (dir: string, paths: string[]) =>
    invoke<ClientRemoveReportDto>("client_remove_extra", { dir, paths }),
  clientPickFolder: (startIn: string | null, title?: string) =>
    invoke<string | null>("client_pick_folder", { startIn, title }),
  clientDefaultFolder: () => invoke<string | null>("client_default_folder"),
  clientLocalVersion: (dir: string) =>
    invoke<ClientLocalVersionDto | null>("client_local_version", { dir }),

  // Announcement "seen" state (global; stored outside config.ini)
  announcementIsSeen: (id: string) => invoke<boolean>("announcement_is_seen", { id }),
  onboardingIsSeen: (id: string) => invoke<boolean>("onboarding_is_seen", { id }),
  onboardingMarkSeen: (id: string) => invoke("onboarding_mark_seen", { id }),
  announcementMarkSeen: (id: string) => invoke("announcement_mark_seen", { id }),

  // Window close behaviour ("quit" | "tray")
  resolveAppClose: (action: "quit" | "tray") => invoke("resolve_app_close", { action }),

  // Data export / import (accounts + display overrides)
  exportData: (passphrase?: string) =>
    invoke<boolean>("export_data", { passphrase: passphrase ?? null }),
  openImportDialog: () => invoke<string | null>("open_import_dialog"),
  importData: (path: string, disposal: "delete" | "recycle" | "keep", passphrase?: string) =>
    invoke<number>("import_data", { path, disposal, passphrase: passphrase ?? null }),

  // GamePass login (TW only — creates its own session, returns sessionId)
  openGamePassLogin: () => invoke<string>("open_gamepass_login"),

  // MapleStory Classic (懷舊服) — open the portal for a logged-in session
  openClassicLogin: (sessionId: string) => invoke("open_classic_login", { sessionId }),
  classicSelfCheck: () => invoke<ClassicCheckDto>("classic_self_check"),

  // GamaPass passkey source (toolbox → login)
  passkeySettingsGet: () => invoke<PasskeySettingsDto>("passkey_settings_get"),
  passkeySourceSet: (source: string) =>
    invoke<PasskeySettingsDto>("passkey_source_set", { source }),
  passkeyManagerInstall: (manager: string) =>
    invoke<PasskeySettingsDto>("passkey_manager_install", { manager }),
  passkeyManagerRemove: (manager: string) =>
    invoke<PasskeySettingsDto>("passkey_manager_remove", { manager }),
  passkeyManagerOpen: (manager: string) => invoke("passkey_manager_open", { manager }),
  classicPickAccount: (value: string) => invoke("classic_pick_account", { value }),
} as const;

/** Payload of the `recaptcha-token` event emitted when the helper window captures a token. */
interface RecaptchaTokenEvent {
  token: string;
  step: "check" | "login";
}

/**
 * Open the external reCAPTCHA helper window for the given step and resolve with
 * the token once the user solves the challenge. Rejects if the user closes the
 * window first (`recaptcha-cancelled`).
 */
export async function solveRecaptcha(
  step: "check" | "login",
  timeoutMs = 180_000,
): Promise<string> {
  return new Promise<string>((resolve, reject) => {
    let settled = false;
    const cleanups: Array<() => void> = [];
    const finish = (fn: () => void) => {
      if (settled) return;
      settled = true;
      cleanups.forEach((c) => c());
      fn();
    };

    void listen<RecaptchaTokenEvent>("recaptcha-token", (e) => {
      if (e.payload.step !== step) return;
      finish(() => resolve(e.payload.token));
    }).then((un) => cleanups.push(un));

    void listen("recaptcha-cancelled", () => {
      finish(() => reject(new Error("RECAPTCHA_CANCELLED")));
    }).then((un) => cleanups.push(un));

    // Safety net: never let a stuck/blank helper window hang the login forever.
    const timer = setTimeout(() => {
      void commands.closeRecaptchaWindow().catch(() => {});
      finish(() => reject(new Error("RECAPTCHA_TIMEOUT")));
    }, timeoutMs);
    cleanups.push(() => clearTimeout(timer));

    commands
      .openRecaptchaWindow(step)
      .catch((err) =>
        finish(() => reject(err instanceof Error ? err : new Error(errorMessage(err)))),
      );
  });
}
