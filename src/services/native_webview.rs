//! Pure Win32 + WebView2 COM popup host (zero Tauri / zero wry).
//!
//! MapleLink's entire UI runs in native GPU-accelerated Rust GPUI with zero
//! WebView2 processes at startup. A handful of external Gamania flows (GamaPass
//! OAuth, MapleStory Classic SSO, TW reCAPTCHA, GASH top-up, and the Beanfun
//! member-center browser) require an embedded Chromium engine for Gamania's own
//! web pages and cookies.
//!
//! This module spawns a single dedicated STA Win32 thread **lazily on first
//! popup** and hosts `ICoreWebView2Controller` inside native Win32 windows.

use std::path::PathBuf;
use std::sync::Arc;

/// Callback invoked when a page sends a message via
/// `window.__maplelinkInvoke(cmd, args)` (backed by `window.chrome.webview.postMessage`).
pub type MessageHandler = Arc<dyn Fn(String, serde_json::Value) + Send + Sync>;

/// Callback invoked on `NavigationStarting`. Returning `false` cancels the navigation.
pub type NavigationHandler = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Callback invoked when a page starts or finishes loading (`(url, loading)`).
pub type PageLoadHandler = Arc<dyn Fn(String, bool) + Send + Sync>;

/// Callback invoked when a popup window is destroyed.
pub type CloseHandler = Arc<dyn Fn() + Send + Sync>;

/// Options for opening a native WebView2 popup window.
pub struct WebviewOptions {
    pub label: String,
    pub title: String,
    pub url: String,
    pub width: i32,
    pub height: i32,
    pub resizable: bool,
    pub visible: bool,
    pub incognito: bool,
    pub user_data_folder: Option<PathBuf>,
    pub browser_args: String,
    pub enable_extensions: bool,
    pub user_agent: Option<String>,
    pub init_script: Option<String>,
    pub block_downloads: bool,
    /// Block unmanaged `NewWindowRequested` popups by default (routing external
    /// `https://` URLs to the unelevated system browser). Set to `false` only
    /// when the caller registers a dedicated popup handler immediately after open.
    pub block_unmanaged_popups: bool,
    /// When non-empty, `WebMessageReceived` IPC messages are only dispatched if
    /// `args.Source()` matches one of these origins (`scheme://host[:port]`).
    pub allowed_ipc_origins: Vec<String>,
    pub on_message: Option<MessageHandler>,
    pub on_navigation: Option<NavigationHandler>,
    pub on_page_load: Option<PageLoadHandler>,
    pub on_close: Option<CloseHandler>,
}

impl Default for WebviewOptions {
    fn default() -> Self {
        Self {
            label: String::new(),
            title: "MapleLink".to_string(),
            url: "about:blank".to_string(),
            width: 960,
            height: 700,
            resizable: true,
            visible: true,
            incognito: false,
            user_data_folder: None,
            browser_args: String::new(),
            enable_extensions: false,
            user_agent: None,
            init_script: None,
            block_downloads: true,
            block_unmanaged_popups: true,
            allowed_ipc_origins: Vec::new(),
            on_message: None,
            on_navigation: None,
            on_page_load: None,
            on_close: None,
        }
    }
}

/// Check whether a WebView2 `args.Source()` URL belongs to one of `allowed_origins`.
pub(crate) fn ipc_source_allowed(source: &str, allowed_origins: &[String]) -> bool {
    if allowed_origins.is_empty() {
        return true;
    }
    let Ok(parsed) = url::Url::parse(source) else {
        return false;
    };
    let origin = parsed.origin().ascii_serialization();
    allowed_origins
        .iter()
        .any(|allowed| origin.eq_ignore_ascii_case(allowed))
}

/// Small bridge injected at document-start so page init scripts can send
/// structured `{ cmd, args }` messages back to Rust via WebView2's native
/// `window.chrome.webview.postMessage`.
const IPC_BRIDGE_JS: &str = r#"
(function () {
  if (window.__maplelinkInvoke) return;
  window.__maplelinkInvoke = function (cmd, args) {
    try {
      if (window.chrome && window.chrome.webview) {
        window.chrome.webview.postMessage(JSON.stringify({ cmd: cmd, args: args || {} }));
      }
    } catch (e) {}
  };
})();
"#;

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::{mpsc, Mutex, OnceLock};

    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        AddScriptToExecuteOnDocumentCreatedCompletedHandler, CoreWebView2EnvironmentOptions,
        CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
        NavigationCompletedEventHandler, NavigationStartingEventHandler,
        WebMessageReceivedEventHandler,
    };
    use windows_core::{Interface, HSTRING, PCWSTR, PWSTR};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, GetStockObject, MonitorFromPoint, MonitorFromWindow, BLACK_BRUSH,
        MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow,
        MDT_EFFECTIVE_DPI,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Convert `windows_sys::Win32::Foundation::RECT` to the ABI-identical
    /// `windows::Win32::Foundation::RECT` expected by `webview2-com` without
    /// adding `windows` as a direct dependency.
    #[allow(clippy::missing_transmute_annotations)]
    unsafe fn set_controller_bounds(controller: &ICoreWebView2Controller, rect: RECT) {
        let _ = controller.SetBounds(std::mem::transmute(rect));
    }

    #[allow(clippy::missing_transmute_annotations)]
    unsafe fn create_controller(
        env: &ICoreWebView2Environment,
        hwnd: HWND,
        handler: &ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
    ) -> windows_core::Result<()> {
        env.CreateCoreWebView2Controller(std::mem::transmute(hwnd), handler)
    }

    #[allow(clippy::missing_transmute_annotations)]
    unsafe fn create_controller_with_options(
        env10: &ICoreWebView2Environment10,
        hwnd: HWND,
        opts: &ICoreWebView2ControllerOptions,
        handler: &ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
    ) -> windows_core::Result<()> {
        env10.CreateCoreWebView2ControllerWithOptions(std::mem::transmute(hwnd), opts, handler)
    }

    const WM_APP_DISPATCH: u32 = WM_APP + 1;
    const CLASS_NAME: &str = "MapleLinkNativeWebviewWindow";
    const DISPATCH_CLASS: &str = "MapleLinkWebviewDispatcher";

    type Task = Box<dyn FnOnce() + Send + 'static>;

    struct StaHost {
        dispatcher_hwnd: usize,
        queue: Arc<Mutex<Vec<Task>>>,
    }

    static STA_HOST: OnceLock<StaHost> = OnceLock::new();

    struct WindowEntry {
        hwnd: HWND,
        controller: ICoreWebView2Controller,
        on_close: Option<CloseHandler>,
    }

    thread_local! {
        static WINDOWS: RefCell<HashMap<String, WindowEntry>> = RefCell::new(HashMap::new());
        static HWND_TO_LABEL: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Convert logical CSS inner `(logical_w, logical_h)` into a DPI-scaled,
    /// chrome-adjusted, work-area-clamped & centered physical Win32 window rect
    /// `(x, y, outer_w, outer_h)` on the target monitor.
    unsafe fn compute_window_rect(
        hwnd: HWND,
        style: WINDOW_STYLE,
        logical_w: i32,
        logical_h: i32,
    ) -> (i32, i32, i32, i32) {
        let hmon = if !hwnd.is_null() {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY)
        } else {
            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY)
        };

        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let (work_left, work_top, work_w, work_h) = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            (
                mi.rcWork.left,
                mi.rcWork.top,
                (mi.rcWork.right - mi.rcWork.left).max(640),
                (mi.rcWork.bottom - mi.rcWork.top).max(480),
            )
        } else {
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN).max(640),
                GetSystemMetrics(SM_CYSCREEN).max(480),
            )
        };

        let mut dpi: u32 = 0;
        if !hwnd.is_null() {
            dpi = GetDpiForWindow(hwnd);
        }
        if dpi == 0 {
            let mut dpi_x: u32 = 0;
            let mut dpi_y: u32 = 0;
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0 && dpi_x >= 96
            {
                dpi = dpi_x;
            }
        }
        if dpi == 0 {
            dpi = GetDpiForSystem();
        }
        if dpi < 96 {
            dpi = 96;
        }

        let scale = dpi as f64 / 96.0;
        let client_w = ((logical_w.max(320) as f64) * scale).round() as i32;
        let client_h = ((logical_h.max(240) as f64) * scale).round() as i32;

        let mut rc = RECT {
            left: 0,
            top: 0,
            right: client_w,
            bottom: client_h,
        };
        if AdjustWindowRectExForDpi(&mut rc, style, 0, 0, dpi) == 0 {
            AdjustWindowRectEx(&mut rc, style, 0, 0);
        }
        let max_w = (work_w as f64 * 0.94).round() as i32;
        let max_h = (work_h as f64 * 0.94).round() as i32;
        let outer_w = (rc.right - rc.left).min(max_w).max(360);
        let outer_h = (rc.bottom - rc.top).min(max_h).max(280);

        let x = work_left + ((work_w - outer_w) / 2).max(0);
        let y = work_top + ((work_h - outer_h) / 2).max(0);
        (x, y, outer_w, outer_h)
    }

    unsafe fn take_pwstr(raw: PWSTR) -> String {
        if raw.is_null() {
            return String::new();
        }
        let s = raw.to_string().unwrap_or_default();
        windows_core::imp::CoTaskMemFree(raw.as_ptr() as _);
        s
    }

    fn ensure_sta() -> &'static StaHost {
        STA_HOST.get_or_init(|| {
            let queue: Arc<Mutex<Vec<Task>>> = Arc::new(Mutex::new(Vec::new()));
            let q_thread = queue.clone();
            let (tx, rx) = mpsc::channel::<usize>();

            std::thread::Builder::new()
                .name("maplelink-webview-sta".to_string())
                .spawn(move || unsafe {
                    let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                    let hinstance = GetModuleHandleW(std::ptr::null());

                    // Register hidden dispatcher window class
                    let disp_class = to_wide(DISPATCH_CLASS);
                    let wc_disp = WNDCLASSW {
                        lpfnWndProc: Some(dispatcher_wndproc),
                        hInstance: hinstance,
                        lpszClassName: disp_class.as_ptr(),
                        ..std::mem::zeroed()
                    };
                    RegisterClassW(&wc_disp);

                    // Register visible popup window class with MapleLink's embedded exe icon
                    // (`MAKEINTRESOURCEW(1)` — resource ID 1, not a real pointer).
                    let win_class = to_wide(CLASS_NAME);
                    let icon_res_id = std::ptr::without_provenance::<u16>(1);
                    let app_icon_big = LoadImageW(
                        hinstance,
                        icon_res_id,
                        IMAGE_ICON,
                        GetSystemMetrics(SM_CXICON),
                        GetSystemMetrics(SM_CYICON),
                        LR_DEFAULTCOLOR,
                    ) as HICON;
                    let app_icon_small = LoadImageW(
                        hinstance,
                        icon_res_id,
                        IMAGE_ICON,
                        GetSystemMetrics(SM_CXSMICON),
                        GetSystemMetrics(SM_CYSMICON),
                        LR_DEFAULTCOLOR,
                    ) as HICON;
                    let wc_win = WNDCLASSEXW {
                        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                        style: CS_HREDRAW | CS_VREDRAW,
                        lpfnWndProc: Some(popup_wndproc),
                        hInstance: hinstance,
                        hIcon: app_icon_big,
                        hIconSm: app_icon_small,
                        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                        hbrBackground: GetStockObject(BLACK_BRUSH),
                        lpszClassName: win_class.as_ptr(),
                        ..std::mem::zeroed()
                    };
                    RegisterClassExW(&wc_win);

                    let disp_hwnd = CreateWindowExW(
                        0,
                        disp_class.as_ptr(),
                        std::ptr::null(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        std::ptr::null_mut(),
                        hinstance,
                        std::ptr::null(),
                    );

                    // Store queue pointer in GWLP_USERDATA of dispatcher window
                    let q_ptr = Arc::into_raw(q_thread) as isize;
                    SetWindowLongPtrW(disp_hwnd, GWLP_USERDATA, q_ptr);

                    let _ = tx.send(disp_hwnd as usize);

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                })
                .expect("failed to spawn WebView2 STA thread");

            let dispatcher_hwnd = rx.recv().expect("WebView2 STA thread failed to initialize");
            StaHost {
                dispatcher_hwnd,
                queue,
            }
        })
    }

    fn post_to_sta(task: impl FnOnce() + Send + 'static) {
        let host = ensure_sta();
        if let Ok(mut q) = host.queue.lock() {
            q.push(Box::new(task));
        }
        unsafe {
            PostMessageW(host.dispatcher_hwnd as HWND, WM_APP_DISPATCH, 0, 0);
        }
    }

    unsafe extern "system" fn dispatcher_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_APP_DISPATCH {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Mutex<Vec<Task>>;
            if !ptr.is_null() {
                let tasks: Vec<Task> = {
                    let mutex = &*ptr;
                    let mut guard = mutex.lock().unwrap();
                    std::mem::take(&mut *guard)
                };
                for task in tasks {
                    task();
                }
            }
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe extern "system" fn popup_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SIZE => {
                let key = hwnd as usize;
                let label = HWND_TO_LABEL.with(|m| m.borrow().get(&key).cloned());
                if let Some(label) = label {
                    let mut rect: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rect);
                    WINDOWS.with(|w| {
                        if let Some(entry) = w.borrow().get(&label) {
                            set_controller_bounds(&entry.controller, rect);
                        }
                    });
                }
                return 0;
            }
            WM_DPICHANGED => {
                if lparam != 0 {
                    let suggested = &*(lparam as *const RECT);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return 0;
            }
            WM_DESTROY => {
                let key = hwnd as usize;
                let label = HWND_TO_LABEL.with(|m| m.borrow_mut().remove(&key));
                if let Some(label) = label {
                    let on_close = WINDOWS.with(|w| {
                        w.borrow_mut().remove(&label).and_then(|entry| {
                            let _ = entry.controller.Close();
                            entry.on_close
                        })
                    });
                    if let Some(cb) = on_close {
                        cb();
                    }
                }
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub fn open_window(opts: WebviewOptions) -> Result<(), String> {
        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let tx = Arc::new(Mutex::new(Some(tx)));

        post_to_sta(move || unsafe {
            let label = opts.label.clone();

            // Close existing window with same label first
            let existing_hwnd = WINDOWS.with(|w| w.borrow().get(&label).map(|e| e.hwnd));
            if let Some(hwnd) = existing_hwnd {
                DestroyWindow(hwnd);
            }

            let hinstance = GetModuleHandleW(std::ptr::null());
            let class_w = to_wide(CLASS_NAME);
            let title_w = to_wide(&opts.title);

            let style = if opts.resizable {
                WS_OVERLAPPEDWINDOW
            } else {
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
            };

            let (x, y, outer_w, outer_h) =
                compute_window_rect(std::ptr::null_mut(), style, opts.width, opts.height);

            let hwnd = CreateWindowExW(
                0,
                class_w.as_ptr(),
                title_w.as_ptr(),
                style,
                x,
                y,
                outer_w,
                outer_h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                if let Some(s) = tx.lock().unwrap().take() {
                    let _ = s.send(Err("CreateWindowExW failed".to_string()));
                }
                return;
            }

            if opts.visible {
                ShowWindow(hwnd, SW_SHOW);
            }

            let env_options = CoreWebView2EnvironmentOptions::default();
            if !opts.browser_args.is_empty() {
                env_options.set_additional_browser_arguments(opts.browser_args.clone());
            }
            if opts.enable_extensions {
                env_options.set_are_browser_extensions_enabled(true);
            }
            let env_opts_iface: ICoreWebView2EnvironmentOptions = env_options.into();

            // WebView2 appends `EBWebView\` inside `user_data_folder`, so passing
            // `data_dir` directly stores the profile at `%APPDATA%\com.maplelink.app\EBWebView`
            // (matching the legacy Tauri WebView2 profile path for GamaPass "remember me").
            let data_dir = opts
                .user_data_folder
                .clone()
                .unwrap_or_else(|| crate::runtime::AppDirs::resolve().data_dir);
            let _ = std::fs::create_dir_all(&data_dir);
            let data_dir_h = HSTRING::from(data_dir.as_path());

            let tx_env = tx.clone();
            let hwnd_val = hwnd as usize;
            let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |hr, env_opt| {
                    if hr.is_err() || env_opt.is_none() {
                        if let Some(s) = tx_env.lock().unwrap().take() {
                            let _ = s.send(Err(format!(
                                "CreateCoreWebView2EnvironmentWithOptions failed: {hr:?}"
                            )));
                        }
                        return Ok(());
                    }
                    let env = env_opt.unwrap();
                    let hwnd_win = hwnd_val as HWND;

                    let tx_ctrl = tx_env.clone();
                    let opts = opts;
                    let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(
                        Box::new(move |hr, ctrl_opt| {
                            if hr.is_err() || ctrl_opt.is_none() {
                                if let Some(s) = tx_ctrl.lock().unwrap().take() {
                                    let _ = s.send(Err(format!(
                                        "CreateCoreWebView2Controller failed: {hr:?}"
                                    )));
                                }
                                return Ok(());
                            }
                            let controller = ctrl_opt.unwrap();
                            let mut rect: RECT = std::mem::zeroed();
                            GetClientRect(hwnd_win, &mut rect);
                            set_controller_bounds(&controller, rect);
                            let _ = controller.SetIsVisible(true);

                            let core = match controller.CoreWebView2() {
                                Ok(c) => c,
                                Err(e) => {
                                    if let Some(s) = tx_ctrl.lock().unwrap().take() {
                                        let _ = s.send(Err(format!("CoreWebView2 failed: {e}")));
                                    }
                                    return Ok(());
                                }
                            };

                            // Settings: User-Agent, DevTools off in release, WebMessage enabled
                            if let Ok(settings) = core.Settings() {
                                let _ = settings.SetIsWebMessageEnabled(true);
                                let _ = settings.SetIsScriptEnabled(true);
                                let _ = settings.SetAreDefaultContextMenusEnabled(true);
                                #[cfg(not(debug_assertions))]
                                let _ = settings.SetAreDevToolsEnabled(false);

                                if let Some(ua) = &opts.user_agent {
                                    if let Ok(s2) = settings.cast::<ICoreWebView2Settings2>() {
                                        let h_ua = HSTRING::from(ua.as_str());
                                        let _ = s2.SetUserAgent(&h_ua);
                                    }
                                }
                            }

                            // Disable tracking prevention for Gamania cross-domain OAuth
                            if let Ok(core13) = core.cast::<ICoreWebView2_13>() {
                                if let Ok(profile) = core13.Profile() {
                                    if let Ok(profile3) = profile.cast::<ICoreWebView2Profile3>() {
                                        let _ = profile3.SetPreferredTrackingPreventionLevel(
                                            COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE,
                                        );
                                    }
                                }
                            }

                            // Register WebMessageReceived handler for JS -> Rust IPC
                            if let Some(on_msg) = opts.on_message.clone() {
                                let allowed_origins = opts.allowed_ipc_origins.clone();
                                let mut token = 0i64;
                                let h = WebMessageReceivedEventHandler::create(Box::new(
                                    move |_sender, args| {
                                        if let Some(args) = args {
                                            if !allowed_origins.is_empty() {
                                                let mut src_raw = PWSTR::null();
                                                let source = if args.Source(&mut src_raw).is_ok() {
                                                    take_pwstr(src_raw)
                                                } else {
                                                    String::new()
                                                };
                                                if !ipc_source_allowed(&source, &allowed_origins) {
                                                    tracing::warn!(
                                                        "native_webview: rejected IPC from untrusted source '{source}'"
                                                    );
                                                    return Ok(());
                                                }
                                            }
                                            let mut raw = PWSTR::null();
                                            if args.TryGetWebMessageAsString(&mut raw).is_ok() {
                                                let text = take_pwstr(raw);
                                                if let Ok(val) =
                                                    serde_json::from_str::<serde_json::Value>(&text)
                                                {
                                                    if let Some(cmd) =
                                                        val.get("cmd").and_then(|c| c.as_str())
                                                    {
                                                        let payload = val
                                                            .get("args")
                                                            .cloned()
                                                            .unwrap_or(serde_json::Value::Null);
                                                        on_msg(cmd.to_string(), payload);
                                                    }
                                                }
                                            }
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = core.add_WebMessageReceived(&h, &mut token);
                            }

                            // Default fail-safe popup blocker for elevated WebView2 windows
                            if opts.block_unmanaged_popups {
                                let mut token = 0i64;
                                let h = webview2_com::NewWindowRequestedEventHandler::create(
                                    Box::new(move |_sender, args| {
                                        if let Some(args) = args {
                                            let mut raw = PWSTR::null();
                                            if args.Uri(&mut raw).is_ok() {
                                                let uri = take_pwstr(raw);
                                                if uri.starts_with("https://") {
                                                    let _ =
                                                        crate::utils::shell_open::open_external_url(
                                                            &uri,
                                                        );
                                                }
                                            }
                                            let _ = args.SetHandled(true);
                                        }
                                        Ok(())
                                    }),
                                );
                                let _ = core.add_NewWindowRequested(&h, &mut token);
                            }

                            // Register NavigationStarting handler
                            if opts.on_navigation.is_some() || opts.on_page_load.is_some() {
                                let on_nav = opts.on_navigation.clone();
                                let on_load = opts.on_page_load.clone();
                                let mut token = 0i64;
                                let h = NavigationStartingEventHandler::create(Box::new(
                                    move |_sender, args| {
                                        if let Some(args) = args {
                                            let mut raw = PWSTR::null();
                                            if args.Uri(&mut raw).is_ok() {
                                                let uri = take_pwstr(raw);
                                                if let Some(nav_cb) = &on_nav {
                                                    if !nav_cb(&uri) {
                                                        let _ = args.SetCancel(true);
                                                        return Ok(());
                                                    }
                                                }
                                                if let Some(load_cb) = &on_load {
                                                    load_cb(uri, true);
                                                }
                                            }
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = core.add_NavigationStarting(&h, &mut token);
                            }

                            // Register NavigationCompleted handler
                            if let Some(on_load) = opts.on_page_load.clone() {
                                let mut token = 0i64;
                                let h = NavigationCompletedEventHandler::create(Box::new(
                                    move |sender, _args| {
                                        if let Some(wv) = sender {
                                            let mut raw = PWSTR::null();
                                            let _ = wv.Source(&mut raw);
                                            let uri = take_pwstr(raw);
                                            on_load(uri, false);
                                        }
                                        Ok(())
                                    },
                                ));
                                let _ = core.add_NavigationCompleted(&h, &mut token);
                            }

                            // Optionally block downloads (Beanfun Browser security)
                            if opts.block_downloads {
                                if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
                                    let mut token = 0i64;
                                    let h = DownloadStartingEventHandler::create(Box::new(
                                        move |_sender, args| {
                                            if let Some(args) = args {
                                                let _ = args.SetCancel(true);
                                                let _ = args.SetHandled(true);
                                            }
                                            Ok(())
                                        },
                                    ));
                                    let _ = core4.add_DownloadStarting(&h, &mut token);
                                }
                            }

                            // Store in registry before injecting scripts & navigating
                            let label_key = opts.label.clone();
                            HWND_TO_LABEL.with(|m| {
                                m.borrow_mut().insert(hwnd_win as usize, label_key.clone());
                            });
                            WINDOWS.with(|w| {
                                w.borrow_mut().insert(
                                    label_key,
                                    WindowEntry {
                                        hwnd: hwnd_win,
                                        controller: controller.clone(),
                                        on_close: opts.on_close.clone(),
                                    },
                                );
                            });

                            // Inject IPC bridge + optional init script, then navigate
                            let full_script = match &opts.init_script {
                                Some(s) if !s.is_empty() => format!("{IPC_BRIDGE_JS}\n{s}"),
                                _ => IPC_BRIDGE_JS.to_string(),
                            };
                            let h_script = HSTRING::from(full_script.as_str());
                            let target_url = opts.url.clone();
                            let core_nav = core.clone();
                            let tx_done = tx_ctrl.clone();
                            let script_done =
                                AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                                    Box::new(move |_hr, _id| {
                                        if !target_url.is_empty() && target_url != "about:blank" {
                                            let h_url = HSTRING::from(target_url.as_str());
                                            let _ = core_nav.Navigate(PCWSTR(h_url.as_ptr()));
                                        }
                                        if let Some(s) = tx_done.lock().unwrap().take() {
                                            let _ = s.send(Ok(()));
                                        }
                                        Ok(())
                                    }),
                                );
                            let _ = core.AddScriptToExecuteOnDocumentCreated(
                                PCWSTR(h_script.as_ptr()),
                                &script_done,
                            );
                            Ok(())
                        }),
                    );

                    // Support InPrivate (incognito) controller options — fail CLOSED so
                    // incognito isolation never silently degrades to a persistent disk profile.
                    let created = if opts.incognito {
                        match env.cast::<ICoreWebView2Environment10>() {
                            Ok(env10) => match env10.CreateCoreWebView2ControllerOptions() {
                                Ok(ctrl_opts) => {
                                    if let Err(e) = ctrl_opts.SetIsInPrivateModeEnabled(true) {
                                        Err(e)
                                    } else {
                                        create_controller_with_options(
                                            &env10,
                                            hwnd_win,
                                            &ctrl_opts,
                                            &ctrl_handler,
                                        )
                                    }
                                }
                                Err(e) => Err(e),
                            },
                            Err(e) => Err(e),
                        }
                    } else {
                        create_controller(&env, hwnd_win, &ctrl_handler)
                    };

                    if let Err(e) = created {
                        if let Some(s) = tx_env.lock().unwrap().take() {
                            let _ = s.send(Err(format!("CreateCoreWebView2Controller: {e}")));
                        }
                    }
                    Ok(())
                },
            ));

            let res = CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(data_dir_h.as_ptr()),
                &env_opts_iface,
                &env_handler,
            );
            if let Err(e) = res {
                if let Some(s) = tx.lock().unwrap().take() {
                    let _ = s.send(Err(format!(
                        "CreateCoreWebView2EnvironmentWithOptions error: {e}"
                    )));
                }
            }
        });

        match rx.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(inner) => inner,
            Err(_) => Err("Timed out creating native WebView2 window".to_string()),
        }
    }

    pub fn with_controller<T, F>(label: &str, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&ICoreWebView2Controller) -> Result<T, String> + Send + 'static,
    {
        if STA_HOST.get().is_none() {
            return Err(format!("webview '{label}' is not open"));
        }
        let label_owned = label.to_string();
        let (tx, rx) = mpsc::channel::<Result<T, String>>();
        post_to_sta(move || {
            let outcome = WINDOWS.with(|w| {
                let borrow = w.borrow();
                match borrow.get(&label_owned) {
                    Some(entry) => f(&entry.controller),
                    None => Err(format!("webview '{label_owned}' not found")),
                }
            });
            let _ = tx.send(outcome);
        });
        match rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(inner) => inner,
            Err(_) => Err(format!("webview '{label}' call timed out")),
        }
    }

    /// Run a closure with the controller without waiting for a synchronous return
    /// (used for async COM operations that complete via callback).
    pub fn with_controller_async<F>(label: &str, f: F) -> Result<(), String>
    where
        F: FnOnce(&ICoreWebView2Controller) + Send + 'static,
    {
        if STA_HOST.get().is_none() {
            return Err(format!("webview '{label}' is not open"));
        }
        let label_owned = label.to_string();
        post_to_sta(move || {
            WINDOWS.with(|w| {
                if let Some(entry) = w.borrow().get(&label_owned) {
                    f(&entry.controller);
                }
            });
        });
        Ok(())
    }

    pub fn navigate(label: &str, url: &str) -> Result<(), String> {
        let target = url.to_string();
        with_controller(label, move |ctrl| unsafe {
            let core = ctrl
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2: {e}"))?;
            let h = HSTRING::from(target.as_str());
            core.Navigate(PCWSTR(h.as_ptr()))
                .map_err(|e| format!("Navigate: {e}"))
        })
    }

    pub fn eval(label: &str, script: &str) -> Result<(), String> {
        let js = script.to_string();
        with_controller_async(label, move |ctrl| unsafe {
            if let Ok(core) = ctrl.CoreWebView2() {
                let h = HSTRING::from(js.as_str());
                let _ = core.ExecuteScript(PCWSTR(h.as_ptr()), None);
            }
        })
    }

    pub fn show(label: &str) {
        if STA_HOST.get().is_none() {
            return;
        }
        let label_owned = label.to_string();
        post_to_sta(move || unsafe {
            WINDOWS.with(|w| {
                if let Some(entry) = w.borrow().get(&label_owned) {
                    ShowWindow(entry.hwnd, SW_SHOW);
                    SetForegroundWindow(entry.hwnd);
                }
            });
        });
    }

    pub fn hide(label: &str) {
        if STA_HOST.get().is_none() {
            return;
        }
        let label_owned = label.to_string();
        post_to_sta(move || unsafe {
            WINDOWS.with(|w| {
                if let Some(entry) = w.borrow().get(&label_owned) {
                    ShowWindow(entry.hwnd, SW_HIDE);
                }
            });
        });
    }

    pub fn resize(label: &str, width: i32, height: i32) {
        if STA_HOST.get().is_none() {
            return;
        }
        let label_owned = label.to_string();
        post_to_sta(move || unsafe {
            WINDOWS.with(|w| {
                if let Some(entry) = w.borrow().get(&label_owned) {
                    let style = GetWindowLongW(entry.hwnd, GWL_STYLE) as WINDOW_STYLE;
                    let (x, y, outer_w, outer_h) =
                        compute_window_rect(entry.hwnd, style, width, height);
                    SetWindowPos(
                        entry.hwnd,
                        std::ptr::null_mut(),
                        x,
                        y,
                        outer_w,
                        outer_h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let mut rect: RECT = std::mem::zeroed();
                    GetClientRect(entry.hwnd, &mut rect);
                    set_controller_bounds(&entry.controller, rect);
                }
            });
        });
    }

    pub fn close(label: &str) {
        if STA_HOST.get().is_none() {
            return;
        }
        let label_owned = label.to_string();
        post_to_sta(move || unsafe {
            let hwnd = WINDOWS.with(|w| w.borrow().get(&label_owned).map(|e| e.hwnd));
            if let Some(hwnd) = hwnd {
                DestroyWindow(hwnd);
            }
        });
    }

    pub fn count_prefix(prefix: &str) -> usize {
        if STA_HOST.get().is_none() {
            return 0;
        }
        let pref = prefix.to_string();
        let (tx, rx) = mpsc::channel();
        post_to_sta(move || {
            let n = WINDOWS.with(|w| w.borrow().keys().filter(|k| k.starts_with(&pref)).count());
            let _ = tx.send(n);
        });
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or(0)
    }

    pub fn close_prefix(prefix: &str) {
        if STA_HOST.get().is_none() {
            return;
        }
        let pref = prefix.to_string();
        post_to_sta(move || unsafe {
            let hwnds: Vec<HWND> = WINDOWS.with(|w| {
                w.borrow()
                    .iter()
                    .filter(|(k, _)| k.starts_with(&pref))
                    .map(|(_, e)| e.hwnd)
                    .collect()
            });
            for hwnd in hwnds {
                DestroyWindow(hwnd);
            }
        });
    }

    pub fn close_all() {
        if STA_HOST.get().is_none() {
            return;
        }
        post_to_sta(move || unsafe {
            let hwnds: Vec<HWND> = WINDOWS.with(|w| w.borrow().values().map(|e| e.hwnd).collect());
            for hwnd in hwnds {
                DestroyWindow(hwnd);
            }
        });
    }

    pub fn exists(label: &str) -> bool {
        if STA_HOST.get().is_none() {
            return false;
        }
        let label_owned = label.to_string();
        let (tx, rx) = mpsc::channel();
        post_to_sta(move || {
            let found = WINDOWS.with(|w| w.borrow().contains_key(&label_owned));
            let _ = tx.send(found);
        });
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or(false)
    }
}

#[cfg(target_os = "windows")]
pub use win::*;

#[cfg(not(target_os = "windows"))]
pub fn open_window(_opts: WebviewOptions) -> Result<(), String> {
    Err("Native WebView2 popups are only supported on Windows".to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn navigate(_label: &str, _url: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn eval(_label: &str, _script: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn show(_label: &str) {}

#[cfg(not(target_os = "windows"))]
pub fn hide(_label: &str) {}

#[cfg(not(target_os = "windows"))]
pub fn resize(_label: &str, _width: i32, _height: i32) {}

#[cfg(not(target_os = "windows"))]
pub fn close(_label: &str) {}

#[cfg(not(target_os = "windows"))]
pub fn count_prefix(_prefix: &str) -> usize {
    0
}

#[cfg(not(target_os = "windows"))]
pub fn close_prefix(_prefix: &str) {}

#[cfg(not(target_os = "windows"))]
pub fn close_all() {}

#[cfg(not(target_os = "windows"))]
pub fn exists(_label: &str) -> bool {
    false
}
