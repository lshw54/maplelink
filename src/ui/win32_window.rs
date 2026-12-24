//! Native Win32 / DWM window helpers for GPUI windows.
//!
//! Handles four OS-level behaviours that GPUI 0.3.0 doesn't expose directly:
//! 1. Suppressing Windows 11's 1px native DWM border hairline (`DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`)
//!    and keeping rounded DWM corners (`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`).
//! 2. True hide-to-tray (`ShowWindow(SW_HIDE)`) and restore-from-tray (`SW_SHOW` + `SW_RESTORE` +
//!    `SetForegroundWindow`) without leaving a taskbar button behind.
//! 3. Physical-pixel window position reading, on-screen monitor validation, restoration, and
//!    edge clamping when a window grows near a monitor edge.
//! 4. Exact client-size resizing using the live Win32 non-client frame offset, bypassing a
//!    GPUI 0.3.0 bug where `WindowBorderOffset::update` runs on `WM_SETTINGCHANGE`/`WM_DPICHANGED`
//!    while minimized (`IsIconic`), poisoning the cached border offset to `SM_CXMINIMIZED × SM_CYMINIMIZED`
//!    (e.g. `237×39`) and widening the window by ~215px on subsequent resizes.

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

/// Convert a desired logical `(width, height)` into physical device pixels
/// using the same rounding semantics as GPUI's `Size<Pixels>::to_device_pixels`.
pub(crate) fn logical_to_physical_client_size(
    logical_w: f32,
    logical_h: f32,
    scale_factor: f32,
) -> (i32, i32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let w = (logical_w * scale).round().max(1.0) as i32;
    let h = (logical_h * scale).round().max(1.0) as i32;
    (w, h)
}

/// Compute the outer Win32 window dimensions required to achieve `target_client`
/// given the window's live outer and client dimensions.
///
/// Returns `None` if `current_client` is empty/invalid (such as a minimized
/// window whose `GetClientRect` is `0×0` and `GetWindowRect` is the iconic
/// placeholder `SM_CXMINIMIZED × SM_CYMINIMIZED`) or if the computed frame
/// offset is negative.
pub(crate) fn compute_outer_window_size(
    target_client: (i32, i32),
    current_outer: (i32, i32),
    current_client: (i32, i32),
) -> Option<(i32, i32)> {
    let (target_cw, target_ch) = target_client;
    let (outer_w, outer_h) = current_outer;
    let (client_w, client_h) = current_client;
    if target_cw <= 0 || target_ch <= 0 || client_w <= 0 || client_h <= 0 {
        return None;
    }
    let border_w = outer_w - client_w;
    let border_h = outer_h - client_h;
    if border_w < 0 || border_h < 0 {
        return None;
    }
    Some((target_cw + border_w, target_ch + border_h))
}

/// Whether the live physical client dimensions have drifted beyond 1 device
/// pixel from the target physical client dimensions.
pub(crate) fn client_size_drifted(actual_client: (i32, i32), target_client: (i32, i32)) -> bool {
    (actual_client.0 - target_client.0).abs() > 1 || (actual_client.1 - target_client.1).abs() > 1
}

/// Return `true` if the window is currently minimized (`IsIconic`) or
/// maximized (`IsZoomed`), so programmatic fixed-size resizes should be
/// deferred until the window returns to normal restored state.
#[cfg(target_os = "windows")]
pub fn is_window_minimized_or_maximized(window: &Window) -> bool {
    let Some(hwnd) = hwnd_from_window(window) else {
        return false;
    };
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};
        IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_window_minimized_or_maximized(_window: &Window) -> bool {
    false
}

/// Read the window's live physical client size `(width, height)` and live
/// per-window DPI scale factor directly from Win32.
///
/// Returns `None` while minimized/maximized or when the client rect is empty.
#[cfg(target_os = "windows")]
pub fn get_client_size_and_scale(window: &Window) -> Option<((i32, i32), f32)> {
    let hwnd = hwnd_from_window(window)?;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, IsIconic, IsZoomed};

        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            return None;
        }
        let mut cr: RECT = std::mem::zeroed();
        if GetClientRect(hwnd, &mut cr) == 0 {
            return None;
        }
        let cw = cr.right - cr.left;
        let ch = cr.bottom - cr.top;
        if cw <= 0 || ch <= 0 {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        Some(((cw, ch), scale))
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_client_size_and_scale(_window: &Window) -> Option<((i32, i32), f32)> {
    None
}

/// Resize a non-minimized, non-maximized Win32 window to exact logical client
/// dimensions `(logical_w, logical_h)` using live `GetWindowRect - GetClientRect`
/// non-client frame measurements and live `GetDpiForWindow` scaling.
///
/// Must be called outside any active GPUI `App` borrow because `SetWindowPos`
/// synchronously emits `WM_SIZE` / `WM_MOVE`.
///
/// Returns `true` if `SetWindowPos` was invoked to change the window size.
#[cfg(target_os = "windows")]
pub fn resize_client_hwnd(
    raw_hwnd: usize,
    logical_w: f32,
    logical_h: f32,
    keep_on_screen: bool,
) -> bool {
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = raw_hwnd as HWND;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, IsIconic, IsZoomed, SetWindowPos, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOZORDER,
        };

        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            return false;
        }

        let mut wr: RECT = std::mem::zeroed();
        let mut cr: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut wr) == 0 || GetClientRect(hwnd, &mut cr) == 0 {
            return false;
        }

        let current_outer = (wr.right - wr.left, wr.bottom - wr.top);
        let current_client = (cr.right - cr.left, cr.bottom - cr.top);
        if current_client.0 <= 0 || current_client.1 <= 0 {
            return false;
        }

        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        let target_client = logical_to_physical_client_size(logical_w, logical_h, scale);

        if !client_size_drifted(current_client, target_client) {
            apply_borderless_dwm_hwnd(raw_hwnd);
            if keep_on_screen {
                keep_on_screen_hwnd(raw_hwnd);
            }
            return false;
        }

        let Some((outer_w, outer_h)) =
            compute_outer_window_size(target_client, current_outer, current_client)
        else {
            return false;
        };

        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            outer_w,
            outer_h,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }

    apply_borderless_dwm_hwnd(raw_hwnd);
    if keep_on_screen {
        keep_on_screen_hwnd(raw_hwnd);
    }
    true
}

#[cfg(not(target_os = "windows"))]
pub fn resize_client_hwnd(
    _raw_hwnd: usize,
    _logical_w: f32,
    _logical_h: f32,
    _keep_on_screen: bool,
) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_to_physical_matches_gpui_rounding_across_dpis() {
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, 1.0),
            (340, 380)
        );
        assert_eq!(
            logical_to_physical_client_size(350.0, 502.0, 1.25),
            (438, 628)
        );
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, 1.5),
            (510, 570)
        );
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, 1.75),
            (595, 665)
        );
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, 2.0),
            (680, 760)
        );
        // Invalid scale falls back safely to 1.0
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, 0.0),
            (340, 380)
        );
        assert_eq!(
            logical_to_physical_client_size(340.0, 380.0, f32::NAN),
            (340, 380)
        );
    }

    #[test]
    fn compute_outer_window_size_preserves_live_border_and_rejects_minimized() {
        // Normal 150% DPI GPUI borderless window: 22px horizontal frame, 11px bottom frame
        assert_eq!(
            compute_outer_window_size((510, 570), (747, 609), (725, 598)),
            Some((532, 581))
        );
        // Minimized window reports iconic placeholder outer rect (237×39) and 0×0 client rect
        assert_eq!(
            compute_outer_window_size((510, 570), (237, 39), (0, 0)),
            None
        );
        // Negative border (corrupted measurement) is rejected
        assert_eq!(
            compute_outer_window_size((510, 570), (500, 560), (510, 570)),
            None
        );
    }

    #[test]
    fn client_size_drift_tolerance_is_one_device_pixel() {
        assert!(!client_size_drifted((510, 570), (510, 570)));
        assert!(!client_size_drifted((511, 569), (510, 570)));
        assert!(client_size_drifted((512, 570), (510, 570)));
        assert!(client_size_drifted((725, 598), (510, 570)));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resize_client_hwnd_skips_minimized_and_recovers_drifted_client_size() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetClientRect, SetWindowPos, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_MINIMIZE, WS_MINIMIZEBOX, WS_SYSMENU,
        };

        let class_name: Vec<u16> = OsStr::new("STATIC")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let title: Vec<u16> = OsStr::new("MapleLinkResizeTest")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            // 1. Invisible non-minimized window with MapleLink's exact style flags
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_SYSMENU | WS_MINIMIZEBOX,
                100,
                100,
                500,
                500,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null(), "CreateWindowExW failed");
            let raw = hwnd as usize;

            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let expected = logical_to_physical_client_size(340.0, 380.0, scale);

            // Resize to compact main (340×380 logical)
            assert!(resize_client_hwnd(raw, 340.0, 380.0, false));
            let mut cr: RECT = std::mem::zeroed();
            assert_ne!(GetClientRect(hwnd, &mut cr), 0);
            assert_eq!((cr.right - cr.left, cr.bottom - cr.top), expected);

            // Calling again at the same target size is a no-op
            assert!(!resize_client_hwnd(raw, 340.0, 380.0, false));

            // Simulate external OS/DPI widening (like the 725×598 bug)
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                747,
                609,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            assert_ne!(GetClientRect(hwnd, &mut cr), 0);
            assert!(client_size_drifted(
                (cr.right - cr.left, cr.bottom - cr.top),
                expected
            ));

            // resize_client_hwnd recovers the exact compact client dimensions
            assert!(resize_client_hwnd(raw, 340.0, 380.0, false));
            assert_ne!(GetClientRect(hwnd, &mut cr), 0);
            assert_eq!((cr.right - cr.left, cr.bottom - cr.top), expected);

            DestroyWindow(hwnd);

            // 2. Invisible minimized window (WS_MINIMIZE, no WS_VISIBLE -> zero UI flash)
            let min_hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_SYSMENU | WS_MINIMIZEBOX | WS_MINIMIZE,
                100,
                100,
                500,
                500,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!min_hwnd.is_null(), "CreateWindowExW (minimized) failed");
            assert!(!resize_client_hwnd(min_hwnd as usize, 340.0, 380.0, false));
            DestroyWindow(min_hwnd);
        }
    }
}
