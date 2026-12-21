//! Native Win32 / DWM window helpers for GPUI windows.
//!
//! Handles three OS-level behaviours that GPUI 0.3.0 doesn't expose directly:
//! 1. Suppressing Windows 11's 1px native DWM border hairline (`DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`)
//!    and keeping rounded DWM corners (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`).
//! 2. True hide-to-tray (`ShowWindow(SW_HIDE)`) and restore-from-tray (`SW_SHOW` + `SW_RESTORE` +
//!    `SetForegroundWindow`) without leaving a taskbar button behind.
//! 3. Physical-pixel window position reading, on-screen monitor validation, restoration, and
//!    edge clamping when a window grows near a monitor edge.

use gpui::Window;

#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::HWND;

/// Extract the underlying Win32 `HWND` from a GPUI [`Window`].
#[cfg(target_os = "windows")]
pub fn hwnd_from_window(window: &Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as HWND),
        _ => None,
    }
}

/// Extract the underlying Win32 `HWND` as a `Send`-safe integer handle so
/// callers can defer `SetWindowPos`/`ShowWindow` onto GPUI's foreground
/// executor outside any active `App` `RefCell` borrow.
#[cfg(target_os = "windows")]
pub fn raw_hwnd_from_window(window: &Window) -> Option<usize> {
    hwnd_from_window(window).map(|h| h as usize)
}

#[cfg(not(target_os = "windows"))]
pub fn raw_hwnd_from_window(_window: &Window) -> Option<usize> {
    None
}

/// Remove the Windows 11 1px native DWM border hairline and apply rounded DWM
/// corners so the OS shadow follows the borderless UI cleanly.
///
/// Safe no-op on Windows 10 (where these attributes return `E_INVALIDARG`).
#[cfg(target_os = "windows")]
pub fn apply_borderless_dwm_hwnd(raw_hwnd: usize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWA_BORDER_COLOR: u32 = 34;
        const DWMWCP_ROUND: u32 = 2;
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

        let round: u32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        let none: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &none as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_borderless_dwm_hwnd(_raw_hwnd: usize) {}

#[cfg(target_os = "windows")]
pub fn apply_borderless_dwm(window: &Window) {
    if let Some(raw) = raw_hwnd_from_window(window) {
        apply_borderless_dwm_hwnd(raw);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_borderless_dwm(_window: &Window) {}

/// Hide the window completely from the taskbar so it remains resident only in
/// the system tray. Must be called outside any active GPUI `App` borrow.
#[cfg(target_os = "windows")]
pub fn hide_to_tray_hwnd(raw_hwnd: usize) {
    if raw_hwnd == 0 {
        return;
    }
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        ShowWindow(raw_hwnd as HWND, SW_HIDE);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_to_tray_hwnd(_raw_hwnd: usize) {}

/// Unhide, restore (if minimized), and bring the window to the foreground from
/// the system tray. Must be called outside any active GPUI `App` borrow.
#[cfg(target_os = "windows")]
pub fn show_from_tray_hwnd(raw_hwnd: usize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    apply_borderless_dwm_hwnd(raw_hwnd);
}

#[cfg(not(target_os = "windows"))]
pub fn show_from_tray_hwnd(_raw_hwnd: usize) {}

/// Read the window's current physical top-left position `(x, y)` on screen.
///
/// Returns `None` if the window is currently hidden or minimized (`IsIconic`),
/// preventing Windows' `-32000, -32000` minimized sentinel coordinates from
/// ever overwriting the saved position.
#[cfg(target_os = "windows")]
pub fn get_window_position(window: &Window) -> Option<(i32, i32)> {
    let hwnd = hwnd_from_window(window)?;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowRect, IsIconic, IsWindowVisible,
        };

        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return None;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        // Guard against Windows minimized sentinel coordinates.
        if rect.left <= -30_000 || rect.top <= -30_000 {
            return None;
        }
        Some((rect.left, rect.top))
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_window_position(_window: &Window) -> Option<(i32, i32)> {
    None
}

/// Restore the window to a previously saved physical `(x, y)` position,
/// clamping it inside that monitor's work area. Must be called outside any
/// active GPUI `App` borrow because `SetWindowPos` synchronously emits `WM_MOVE`.
#[cfg(target_os = "windows")]
pub fn restore_window_position_hwnd(raw_hwnd: usize, x: i32, y: i32) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONULL,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        };

        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
        if monitor.is_null() {
            tracing::info!("saved window position ({x}, {y}) is off-screen, keeping centered");
            return;
        }

        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut mi) == 0 {
            return;
        }

        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return;
        }
        let win_w = (rect.right - rect.left).max(1) as u32;
        let win_h = (rect.bottom - rect.top).max(1) as u32;

        let work = mi.rcWork;
        let work_w = (work.right - work.left).max(1) as u32;
        let work_h = (work.bottom - work.top).max(1) as u32;

        let (nx, ny) = crate::commands::system::clamp_into(
            (x, y),
            (win_w, win_h),
            (work.left, work.top),
            (work_w, work_h),
        )
        .unwrap_or((x, y));

        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            nx,
            ny,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn restore_window_position_hwnd(_raw_hwnd: usize, _x: i32, _y: i32) {}

/// Slide a visible window back inside its current monitor's work area if a
/// dynamic resize pushed its bottom or right edge off-screen. Must be called
/// outside any active GPUI `App` borrow because `SetWindowPos` synchronously
/// emits `WM_MOVE`.
#[cfg(target_os = "windows")]
pub fn keep_on_screen_hwnd(raw_hwnd: usize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowRect, IsIconic, IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE,
            SWP_NOZORDER,
        };

        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut mi) == 0 {
            return;
        }

        let win_w = (rect.right - rect.left).max(1) as u32;
        let win_h = (rect.bottom - rect.top).max(1) as u32;
        let work = mi.rcWork;
        let work_w = (work.right - work.left).max(1) as u32;
        let work_h = (work.bottom - work.top).max(1) as u32;

        if let Some((nx, ny)) = crate::commands::system::clamp_into(
            (rect.left, rect.top),
            (win_w, win_h),
            (work.left, work.top),
            (work_w, work_h),
        ) {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                nx,
                ny,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn keep_on_screen_hwnd(_raw_hwnd: usize) {}
