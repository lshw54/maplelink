//! MapleLE (`maple_le.dll`) — MapleLink's in-tree locale & IME emulation hook DLL.
//!
//! Derived from https://github.com/HikariCalyx/rslocalehook (`crates/hook/src/lib.rs`,
//! licensed under LGPL-3.0-only).
//! When injected into a target process this DLL installs inline detours (via the
//! `retour` crate) over the ANSI/Unicode Win32 APIs so that the process behaves
//! as if it were running under a different system locale, ANSI code page, time
//! zone, and IME environment.
//!
//! ## MapleLE IME & Typing Fixes (also upstreamable to `HikariCalyx/rslocalehook`)
//! 1. Proper `GCS_*` dispatch in `ImmGetCompositionStringA`:
//!    - String indices (`GCS_COMPSTR`, `GCS_RESULTSTR`, `GCS_COMPREADSTR`,
//!      `GCS_RESULTREADSTR`) are converted from UTF-16 via `ImmGetCompositionStringW`
//!      to the emulated code page and NUL-terminated when buffer space allows.
//!    - `GCS_CURSORPOS` and `GCS_DELTASTART` map the UTF-16 character index to the
//!      exact ANSI/DBCS byte offset in `GCS_COMPSTR` instead of dividing by 2 and
//!      passing a count to `WideCharToMultiByte`.
//!    - `GCS_COMPATTR` / `GCS_COMPREADATTR` expand each UTF-16 attribute byte to
//!      match the encoded 1-byte or 2-byte width in the target code page.
//!    - `GCS_COMPCLAUSE` / `GCS_RESULTCLAUSE` / `GCS_COMPREADCLAUSE` /
//!      `GCS_RESULTREADCLAUSE` remap every `u32` UTF-16 offset to its ANSI byte
//!      offset instead of corrupting `DWORD[]` through `WideCharToMultiByte`.
//! 2. Added `ImmGetCandidateListA` hook (converts `ImmGetCandidateListW` into a
//!    valid target-codepage ANSI `CANDIDATELIST` with exact byte offsets).
//! 3. Added `DefWindowProcA` hook:
//!    - Handles `WM_IME_COMPOSITION` (`GCS_RESULTSTR`) using `ImmGetCompositionStringW`
//!      and target code page -> `WM_IME_CHAR` (prevents `en-US` CP 1252 Windows
//!      from emitting `?` when an ANSI window delegates IME composition).
//!    - Splits DBCS `WM_IME_CHAR` (`wparam > 0xFF`) into lead + trail `WM_CHAR`
//!      messages on non-DBCS host systems (e.g. `en-US` CP 1252).
//! 4. Added missing ANSI DBCS & text hooks (`IsDBCSLeadByte`, `CharNextA`,
//!    `CharPrevA`, `SetWindowTextA`, `GetWindowTextA`, `DrawTextA`) and fixed
//!    explicit `count` handling in `DrawTextExA`.
//! 5. Big5 (`CP 950`) unmappable-char fallback: ONLY when `codepage == 950` and
//!    a character would otherwise turn into `?` (`used_default != 0`), retry that
//!    character through `LCMapStringW(0x0404, LCMAP_TRADITIONAL_CHINESE)` so
//!    Simplified IME input maps cleanly to Traditional Big5 instead of `?`.

#![allow(clippy::missing_safety_doc)]

mod common;

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use common::{Config, matches_any};
use retour::RawDetour;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_PATH_NOT_FOUND, GetLastError, HANDLE, HMODULE,
    HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, RECT, TRUE, WPARAM,
};
use windows_sys::Win32::Globalization::{
    CP_UTF7, CPINFO, GetACP, GetCPInfo, GetLocaleInfoA, GetLocaleInfoW, GetOEMCP,
    GetSystemDefaultLCID, GetSystemDefaultLangID, GetSystemDefaultUILanguage, GetThreadLocale,
    GetUserDefaultLCID, GetUserDefaultLangID, GetUserDefaultUILanguage, IsDBCSLeadByte,
    IsDBCSLeadByteEx, LCMAP_TRADITIONAL_CHINESE, LCMapStringW, MultiByteToWideChar,
    WideCharToMultiByte, lstrlenA, lstrlenW,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontA, CreateFontIndirectA, CreateFontIndirectW, CreateFontW, DRAWTEXTPARAMS, DrawTextA,
    DrawTextExA, DrawTextExW, DrawTextW, HDC, HFONT, LF_FACESIZE, LOGFONTA, LOGFONTW,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryA, CreateDirectoryW, CreateFileA, CreateFileW, GetFileAttributesW,
    INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::{GetConsoleCP, GetConsoleOutputCP};
use windows_sys::Win32::System::DataExchange::{GetClipboardData, SetClipboardData};
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, LoadLibraryExA, LoadLibraryExW,
};
use windows_sys::Win32::System::Memory::{GHND, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_TEXT, CF_UNICODETEXT};
use windows_sys::Win32::System::ProcessStatus::{
    EnumProcessModules, GetModuleInformation, MODULEINFO,
};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessA, CreateProcessW, GetCurrentProcess, PROCESS_INFORMATION,
    ResumeThread, STARTUPINFOA, STARTUPINFOW,
};
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows_sys::Win32::UI::Controls::EM_REPLACESEL;
use windows_sys::Win32::UI::Input::Ime::{
    CANDIDATELIST, GCS_COMPATTR, GCS_COMPCLAUSE, GCS_COMPREADATTR, GCS_COMPREADCLAUSE,
    GCS_COMPREADSTR, GCS_COMPSTR, GCS_CURSORPOS, GCS_DELTASTART, GCS_RESULTCLAUSE,
    GCS_RESULTREADCLAUSE, GCS_RESULTREADSTR, GCS_RESULTSTR, HIMC, ImmGetCandidateListA,
    ImmGetCandidateListW, ImmGetCompositionStringA, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CB_ADDSTRING, CB_DIR, CB_FINDSTRING, CB_FINDSTRINGEXACT, CB_INSERTSTRING, CB_SELECTSTRING,
    CharNextA, CharNextExA, CharPrevA, CharPrevExA, CreateWindowExA, CreateWindowExW,
    DefWindowProcA, DefWindowProcW, GWL_STYLE, GetWindowLongW, GetWindowTextA,
    GetWindowTextLengthW, GetWindowTextW, IsWindowUnicode, LB_ADDSTRING, LB_DIR, LB_FINDSTRING,
    LB_FINDSTRINGEXACT, LB_INSERTSTRING, LB_SELECTSTRING, MessageBoxA, MessageBoxW, SendMessageA,
    SendMessageW, SetWindowTextA, SetWindowTextW, WM_CHAR, WM_GETTEXT, WM_GETTEXTLENGTH,
    WM_IME_CHAR, WM_IME_COMPOSITION, WM_SETTEXT, WM_SETTINGCHANGE,
};
use windows_sys::core::{BOOL, PCSTR, PCWSTR, PSTR, PWSTR};

const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;
const MAX_PATH: usize = 260;
const CP_BIG5: u32 = 950;
const LCID_ZH_TW: u32 = 0x0404;
const DT_MODIFYSTRING: u32 = 0x0001_0000;
const LBS_OWNERDRAWFIXED: u32 = 0x0010;
const LBS_OWNERDRAWVARIABLE: u32 = 0x0020;
const LBS_HASSTRINGS: u32 = 0x0040;
const CBS_OWNERDRAWFIXED: u32 = 0x0010;
const CBS_OWNERDRAWVARIABLE: u32 = 0x0020;
const CBS_HASSTRINGS: u32 = 0x0200;

// ---------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------

static CONFIG: OnceLock<Config> = OnceLock::new();
static DLL_PATH: OnceLock<Option<String>> = OnceLock::new();
/// The process's real ANSI code page, captured before any hook is installed.
static ORIGINAL_ACP: AtomicU32 = AtomicU32::new(0);
/// Keeps every installed detour alive for the lifetime of the process.
static DETOURS: OnceLock<Mutex<Vec<RawDetour>>> = OnceLock::new();

/// `[start, end)` address ranges of modules excluded from the hooks.
static EXCLUDED_RANGES: OnceLock<Mutex<Vec<(usize, usize)>>> = OnceLock::new();
/// Fast gate: stays `false` until at least one excluded module is present.
static EXCLUSIONS_ACTIVE: AtomicBool = AtomicBool::new(false);

fn config() -> &'static Config {
    CONFIG.get_or_init(Config::from_env)
}

/// Capture our own loaded DLL's full path from the OS loader rather than
/// trusting the mutable `MAPLELE_DLL` environment variable.
fn init_dll_path(module: HMODULE) {
    let _ = DLL_PATH.get_or_init(|| {
        if module.is_null() {
            return None;
        }
        let mut cap = MAX_PATH;
        loop {
            let mut buf = vec![0u16; cap];
            let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) };
            if len == 0 {
                return None;
            }
            if (len as usize) < buf.len() {
                return Some(String::from_utf16_lossy(&buf[..len as usize]));
            }
            if cap >= 32_768 {
                return None;
            }
            cap *= 2;
        }
    });
}

fn dll_path() -> Option<&'static str> {
    DLL_PATH.get().and_then(|opt| opt.as_deref())
}

fn excluded_ranges() -> &'static Mutex<Vec<(usize, usize)>> {
    EXCLUDED_RANGES.get_or_init(|| Mutex::new(Vec::new()))
}

// Trampolines (addresses of the original, un-hooked functions).
static ORIG_GET_ACP: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_OEMCP: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_CONSOLE_CP: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_CONSOLE_OUTPUT_CP: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_CP_INFO: AtomicUsize = AtomicUsize::new(0);
static ORIG_MB2WC: AtomicUsize = AtomicUsize::new(0);
static ORIG_WC2MB: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_THREAD_LOCALE: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_SYS_LCID: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_USER_LCID: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_SYS_UILANG: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_USER_UILANG: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_SYS_LANGID: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_USER_LANGID: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_LOCALE_INFO_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_LOCALE_INFO_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_DBCS: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_DBCS_LEAD: AtomicUsize = AtomicUsize::new(0);
static ORIG_CHAR_NEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_CHAR_PREV: AtomicUsize = AtomicUsize::new(0);
static ORIG_CHAR_NEXT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CHAR_PREV_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_TZ: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_WINDOW_EX_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_DEF_WINDOW_PROC_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_MESSAGE_BOX_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_SEND_MESSAGE_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_WINDOW_TEXT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_WINDOW_TEXT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_DRAW_TEXT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_DRAW_TEXT_EX_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_FONT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_FONT_INDIRECT_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_CLIPBOARD: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_CLIPBOARD: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_DIRECTORY_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_FILE_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_PROCESS_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_CREATE_PROCESS_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_IMM_COMP_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_IMM_CAND_A: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_LIBRARY_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_LIBRARY_EX_A: AtomicUsize = AtomicUsize::new(0);

// ---------------------------------------------------------------------------
// Function pointer type aliases
// ---------------------------------------------------------------------------

type FnRetU32 = unsafe extern "system" fn() -> u32;
type FnRetU16 = unsafe extern "system" fn() -> u16;
type FnGetCpInfo = unsafe extern "system" fn(u32, *mut CPINFO) -> BOOL;
type FnMb2Wc = unsafe extern "system" fn(u32, u32, PCSTR, i32, PWSTR, i32) -> i32;
type FnWc2Mb = unsafe extern "system" fn(u32, u32, PCWSTR, i32, PSTR, i32, PCSTR, *mut BOOL) -> i32;
type FnGetLocaleInfoA = unsafe extern "system" fn(u32, u32, PSTR, i32) -> i32;
type FnGetLocaleInfoW = unsafe extern "system" fn(u32, u32, PWSTR, i32) -> i32;
type FnIsDbcs = unsafe extern "system" fn(u32, u8) -> BOOL;
type FnIsDbcsLead = unsafe extern "system" fn(u8) -> BOOL;
type FnCharNextExA = unsafe extern "system" fn(u16, PCSTR, u32) -> PSTR;
type FnCharPrevExA = unsafe extern "system" fn(u16, PCSTR, PCSTR, u32) -> PSTR;
type FnCharNextA = unsafe extern "system" fn(PCSTR) -> PSTR;
type FnCharPrevA = unsafe extern "system" fn(PCSTR, PCSTR) -> PSTR;
type FnGetTz = unsafe extern "system" fn(*mut TIME_ZONE_INFORMATION) -> u32;
type FnCreateWindowExA = unsafe extern "system" fn(
    u32,
    PCSTR,
    PCSTR,
    u32,
    i32,
    i32,
    i32,
    i32,
    HWND,
    *mut c_void,
    *mut c_void,
    *const c_void,
) -> HWND;
type FnDefWindowProcA = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
type FnMessageBoxA = unsafe extern "system" fn(HWND, PCSTR, PCSTR, u32) -> i32;
type FnSendMessageA = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
type FnSetWindowTextA = unsafe extern "system" fn(HWND, PCSTR) -> BOOL;
type FnGetWindowTextA = unsafe extern "system" fn(HWND, PSTR, i32) -> i32;
type FnDrawTextA = unsafe extern "system" fn(HDC, PCSTR, i32, *mut RECT, u32) -> i32;
type FnDrawTextExA =
    unsafe extern "system" fn(HDC, PSTR, i32, *mut RECT, u32, *const DRAWTEXTPARAMS) -> i32;
type FnCreateFontA = unsafe extern "system" fn(
    i32,
    i32,
    i32,
    i32,
    i32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    PCSTR,
) -> HFONT;
type FnCreateFontIndirectA = unsafe extern "system" fn(*const LOGFONTA) -> HFONT;
type FnGetClipboard = unsafe extern "system" fn(u32) -> HANDLE;
type FnSetClipboard = unsafe extern "system" fn(u32, HANDLE) -> HANDLE;
type FnCreateDirectoryA = unsafe extern "system" fn(PCSTR, *const SECURITY_ATTRIBUTES) -> BOOL;
type FnCreateFileA = unsafe extern "system" fn(
    PCSTR,
    u32,
    u32,
    *const SECURITY_ATTRIBUTES,
    u32,
    u32,
    HANDLE,
) -> HANDLE;
type FnImmGetCompositionStringA = unsafe extern "system" fn(HIMC, u32, *mut c_void, u32) -> i32;
type FnImmGetCandidateListA = unsafe extern "system" fn(HIMC, u32, *mut CANDIDATELIST, u32) -> u32;
type FnLoadLibraryExW = unsafe extern "system" fn(PCWSTR, HANDLE, u32) -> HMODULE;
type FnLoadLibraryExA = unsafe extern "system" fn(PCSTR, HANDLE, u32) -> HMODULE;
type FnCreateProcessW = unsafe extern "system" fn(
    PCWSTR,
    PWSTR,
    *const SECURITY_ATTRIBUTES,
    *const SECURITY_ATTRIBUTES,
    BOOL,
    u32,
    *const c_void,
    PCWSTR,
    *const STARTUPINFOW,
    *mut PROCESS_INFORMATION,
) -> BOOL;
type FnCreateProcessA = unsafe extern "system" fn(
    PCSTR,
    PSTR,
    *const SECURITY_ATTRIBUTES,
    *const SECURITY_ATTRIBUTES,
    BOOL,
    u32,
    *const c_void,
    PCSTR,
    *const STARTUPINFOA,
    *mut PROCESS_INFORMATION,
) -> BOOL;

macro_rules! orig {
    ($cell:ident, $ty:ty) => {
        core::mem::transmute::<usize, $ty>($cell.load(Ordering::Relaxed))
    };
}

// ---------------------------------------------------------------------------
// Caller-based bypass for excluded modules
// ---------------------------------------------------------------------------

unsafe fn consider_module(module: HMODULE) {
    if module.is_null() {
        return;
    }
    let patterns = &config().no_hook;
    if patterns.is_empty() {
        return;
    }

    let mut name = [0u16; MAX_PATH];
    let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
    if len == 0 {
        return;
    }
    let file = String::from_utf16_lossy(&name[..len as usize]);
    if !matches_any(patterns, &file) {
        return;
    }

    let mut info = MODULEINFO {
        lpBaseOfDll: null_mut(),
        SizeOfImage: 0,
        EntryPoint: null_mut(),
    };
    let ok = unsafe {
        GetModuleInformation(
            GetCurrentProcess(),
            module,
            &mut info,
            std::mem::size_of::<MODULEINFO>() as u32,
        )
    };
    if ok == 0 || info.lpBaseOfDll.is_null() || info.SizeOfImage == 0 {
        return;
    }

    let start = info.lpBaseOfDll as usize;
    let end = start + info.SizeOfImage as usize;
    if let Ok(mut ranges) = excluded_ranges().lock()
        && !ranges.iter().any(|&(s, e)| s == start && e == end)
    {
        ranges.push((start, end));
    }
    EXCLUSIONS_ACTIVE.store(true, Ordering::Relaxed);
}

unsafe fn scan_loaded_modules() {
    if config().no_hook.is_empty() {
        return;
    }
    let process = unsafe { GetCurrentProcess() };
    let mut needed = 0u32;
    unsafe { EnumProcessModules(process, null_mut(), 0, &mut needed) };
    if needed == 0 {
        return;
    }
    let count = needed as usize / std::mem::size_of::<HMODULE>();
    let mut modules: Vec<HMODULE> = vec![null_mut(); count];
    let ok = unsafe {
        EnumProcessModules(
            process,
            modules.as_mut_ptr(),
            (modules.len() * std::mem::size_of::<HMODULE>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return;
    }
    for module in modules {
        unsafe { consider_module(module) };
    }
}

#[inline(never)]
fn caller_excluded() -> bool {
    if !EXCLUSIONS_ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    let mut frame: *mut c_void = null_mut();
    let captured = unsafe { RtlCaptureStackBackTrace(2, 1, &mut frame, null_mut()) };
    if captured < 1 {
        return false;
    }
    let address = frame as usize;
    excluded_ranges()
        .lock()
        .map(|ranges| ranges.iter().any(|&(s, e)| address >= s && address < e))
        .unwrap_or(false)
}

macro_rules! bypass {
    ($cell:ident, $ty:ty, $($arg:expr),* $(,)?) => {
        if caller_excluded() {
            let original = unsafe { orig!($cell, $ty) };
            return unsafe { original($($arg),*) };
        }
    };
}

// ---------------------------------------------------------------------------
// String conversion helpers (use trampolines to avoid re-entering hooks)
// ---------------------------------------------------------------------------

/// Invoke raw `WideCharToMultiByte` (trampoline when installed, or Win32 API
/// directly in unit tests).
#[allow(clippy::too_many_arguments)]
unsafe fn raw_wc2mb(
    cp: u32,
    flags: u32,
    wc: PCWSTR,
    cch: i32,
    mb: PSTR,
    cb: i32,
    default_char: PCSTR,
    used_default: *mut BOOL,
) -> i32 {
    let addr = ORIG_WC2MB.load(Ordering::Relaxed);
    if addr != 0 {
        let wc2mb: FnWc2Mb = unsafe { core::mem::transmute(addr) };
        unsafe { wc2mb(cp, flags, wc, cch, mb, cb, default_char, used_default) }
    } else {
        unsafe { WideCharToMultiByte(cp, flags, wc, cch, mb, cb, default_char, used_default) }
    }
}

unsafe fn ansi_to_wide(ptr: PCSTR, code_page: u32) -> Option<Vec<u16>> {
    if ptr.is_null() {
        return None;
    }
    let len = unsafe { lstrlenA(ptr) };
    if len <= 0 {
        return Some(vec![0u16]);
    }
    unsafe { ansi_slice_to_wide(ptr, len, code_page) }
}

unsafe fn ansi_slice_to_wide(ptr: PCSTR, byte_len: i32, code_page: u32) -> Option<Vec<u16>> {
    if ptr.is_null() {
        return None;
    }
    let len = if byte_len < 0 {
        unsafe { lstrlenA(ptr) }
    } else {
        byte_len
    };
    if len <= 0 {
        return Some(vec![0u16]);
    }
    let mb2wc = unsafe { orig!(ORIG_MB2WC, FnMb2Wc) };
    let needed = unsafe { mb2wc(code_page, 0, ptr, len, null_mut(), 0) };
    if needed <= 0 {
        return Some(vec![0u16]);
    }
    let needed_usize = needed as usize;
    let mut buf = vec![0u16; needed_usize + 1];
    let written = unsafe { mb2wc(code_page, 0, ptr, len, buf.as_mut_ptr(), needed) };
    let written = (written.max(0) as usize).min(needed_usize);
    buf[written] = 0;
    buf.truncate(written + 1);
    Some(buf)
}

/// Convert a UTF-16 slice (without trailing NUL) into bytes in `code_page`.
///
/// When `code_page == 950` (Big5 Traditional Chinese) and one or more
/// characters cannot be represented in Big5 (`used_default != 0`, which would
/// otherwise turn into `?`), those specific unmappable characters are retried
/// through `LCMapStringW(0x0404, LCMAP_TRADITIONAL_CHINESE)` so Simplified
/// Chinese IME input converts cleanly to Traditional Big5 instead of `?`.
/// Characters that already map directly to Big5 are never modified.
unsafe fn wide_slice_to_codepage_bytes(wide: &[u16], code_page: u32) -> Vec<u8> {
    if wide.is_empty() {
        return Vec::new();
    }
    let mut used_default: BOOL = 0;
    let used_ptr = if code_page >= CP_UTF7 {
        null_mut()
    } else {
        &mut used_default as *mut BOOL
    };

    let needed = unsafe {
        raw_wc2mb(
            code_page,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            null_mut(),
            0,
            null(),
            used_ptr,
        )
    };
    if needed <= 0 {
        return Vec::new();
    }

    // Fast path: everything mapped cleanly (or non-Big5 target).
    if code_page != CP_BIG5 || used_default == 0 {
        let mut out = vec![0u8; needed as usize];
        let written = unsafe {
            raw_wc2mb(
                code_page,
                0,
                wide.as_ptr(),
                wide.len() as i32,
                out.as_mut_ptr(),
                needed,
                null(),
                null_mut(),
            )
        };
        out.truncate(written.max(0) as usize);
        return out;
    }

    // Big5 fallback path: only remap individual UTF-16 code units that failed
    // Big5 encoding (e.g. Simplified '会' -> Traditional '會') so already-valid
    // Traditional characters remain untouched.
    let mut normalized = Vec::with_capacity(wide.len());
    for &unit in wide {
        let mut ch_default: BOOL = 0;
        let mut tmp = [0u8; 4];
        unsafe {
            raw_wc2mb(
                code_page,
                0,
                &unit as *const u16,
                1,
                tmp.as_mut_ptr(),
                tmp.len() as i32,
                null(),
                &mut ch_default,
            );
        }
        if ch_default != 0 {
            let mut trad = [0u16; 2];
            let mapped = unsafe {
                LCMapStringW(
                    LCID_ZH_TW,
                    LCMAP_TRADITIONAL_CHINESE,
                    &unit as *const u16,
                    1,
                    trad.as_mut_ptr(),
                    trad.len() as i32,
                )
            };
            if mapped > 0 {
                normalized.extend_from_slice(&trad[..mapped as usize]);
                continue;
            }
        }
        normalized.push(unit);
    }

    let needed2 = unsafe {
        raw_wc2mb(
            code_page,
            0,
            normalized.as_ptr(),
            normalized.len() as i32,
            null_mut(),
            0,
            null(),
            null_mut(),
        )
    };
    if needed2 <= 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; needed2 as usize];
    let written = unsafe {
        raw_wc2mb(
            code_page,
            0,
            normalized.as_ptr(),
            normalized.len() as i32,
            out.as_mut_ptr(),
            needed2,
            null(),
            null_mut(),
        )
    };
    out.truncate(written.max(0) as usize);
    out
}

/// Returns the encoded byte length of each UTF-16 code unit in `wide` under
/// `code_page` (using the same Big5 Traditional fallback as string conversion).
unsafe fn wide_unit_byte_widths(wide: &[u16], code_page: u32) -> Vec<usize> {
    let mut widths = Vec::with_capacity(wide.len());
    for &unit in wide {
        let encoded = unsafe { wide_slice_to_codepage_bytes(&[unit], code_page) };
        widths.push(encoded.len().max(1));
    }
    widths
}

unsafe fn wide_ptr_to_string(ptr: PCWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let len = unsafe { lstrlenW(ptr) }.max(0) as usize;
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}

unsafe fn ansi_ptr_to_string(ptr: PCSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let len = unsafe { lstrlenA(ptr) }.max(0) as usize;
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf8_lossy(slice).into_owned()
}

// ---------------------------------------------------------------------------
// Code page hooks
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_get_acp() -> u32 {
    bypass!(ORIG_GET_ACP, FnRetU32,);
    config().codepage
}
unsafe extern "system" fn hook_get_oemcp() -> u32 {
    bypass!(ORIG_GET_OEMCP, FnRetU32,);
    config().codepage
}
unsafe extern "system" fn hook_get_console_cp() -> u32 {
    bypass!(ORIG_GET_CONSOLE_CP, FnRetU32,);
    config().codepage
}
unsafe extern "system" fn hook_get_console_output_cp() -> u32 {
    bypass!(ORIG_GET_CONSOLE_OUTPUT_CP, FnRetU32,);
    config().codepage
}

unsafe extern "system" fn hook_get_cp_info(_code_page: u32, cp_info: *mut CPINFO) -> BOOL {
    bypass!(ORIG_GET_CP_INFO, FnGetCpInfo, _code_page, cp_info);
    let orig = unsafe { orig!(ORIG_GET_CP_INFO, FnGetCpInfo) };
    unsafe { orig(config().codepage, cp_info) }
}

unsafe extern "system" fn hook_mb2wc(
    code_page: u32,
    flags: u32,
    mb: PCSTR,
    cb: i32,
    wc: PWSTR,
    cch: i32,
) -> i32 {
    bypass!(ORIG_MB2WC, FnMb2Wc, code_page, flags, mb, cb, wc, cch);
    let code_page = if code_page >= CP_UTF7 {
        code_page
    } else {
        config().codepage
    };
    let orig = unsafe { orig!(ORIG_MB2WC, FnMb2Wc) };
    unsafe { orig(code_page, flags, mb, cb, wc, cch) }
}

unsafe extern "system" fn hook_wc2mb(
    code_page: u32,
    flags: u32,
    wc: PCWSTR,
    cch: i32,
    mb: PSTR,
    cb: i32,
    default_char: PCSTR,
    used_default: *mut BOOL,
) -> i32 {
    bypass!(
        ORIG_WC2MB,
        FnWc2Mb,
        code_page,
        flags,
        wc,
        cch,
        mb,
        cb,
        default_char,
        used_default
    );
    let code_page = if code_page >= CP_UTF7 {
        code_page
    } else {
        config().codepage
    };
    let orig = unsafe { orig!(ORIG_WC2MB, FnWc2Mb) };
    unsafe {
        orig(
            code_page,
            flags,
            wc,
            cch,
            mb,
            cb,
            default_char,
            used_default,
        )
    }
}

// ---------------------------------------------------------------------------
// Locale id hooks
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_get_thread_locale() -> u32 {
    bypass!(ORIG_GET_THREAD_LOCALE, FnRetU32,);
    config().lcid
}
unsafe extern "system" fn hook_get_system_default_lcid() -> u32 {
    bypass!(ORIG_GET_SYS_LCID, FnRetU32,);
    config().lcid
}
unsafe extern "system" fn hook_get_user_default_lcid() -> u32 {
    bypass!(ORIG_GET_USER_LCID, FnRetU32,);
    config().lcid
}
unsafe extern "system" fn hook_get_system_default_ui_language() -> u16 {
    bypass!(ORIG_GET_SYS_UILANG, FnRetU16,);
    config().lcid as u16
}
unsafe extern "system" fn hook_get_user_default_ui_language() -> u16 {
    bypass!(ORIG_GET_USER_UILANG, FnRetU16,);
    config().lcid as u16
}
unsafe extern "system" fn hook_get_system_default_langid() -> u16 {
    bypass!(ORIG_GET_SYS_LANGID, FnRetU16,);
    config().lcid as u16
}
unsafe extern "system" fn hook_get_user_default_langid() -> u16 {
    bypass!(ORIG_GET_USER_LANGID, FnRetU16,);
    config().lcid as u16
}

unsafe extern "system" fn hook_get_locale_info_a(
    locale: u32,
    lc_type: u32,
    data: PSTR,
    cch: i32,
) -> i32 {
    bypass!(
        ORIG_GET_LOCALE_INFO_A,
        FnGetLocaleInfoA,
        locale,
        lc_type,
        data,
        cch
    );
    let orig = unsafe { orig!(ORIG_GET_LOCALE_INFO_A, FnGetLocaleInfoA) };
    unsafe { orig(config().lcid, lc_type, data, cch) }
}

unsafe extern "system" fn hook_get_locale_info_w(
    locale: u32,
    lc_type: u32,
    data: PWSTR,
    cch: i32,
) -> i32 {
    bypass!(
        ORIG_GET_LOCALE_INFO_W,
        FnGetLocaleInfoW,
        locale,
        lc_type,
        data,
        cch
    );
    let orig = unsafe { orig!(ORIG_GET_LOCALE_INFO_W, FnGetLocaleInfoW) };
    unsafe { orig(config().lcid, lc_type, data, cch) }
}

// ---------------------------------------------------------------------------
// DBCS / character traversal hooks
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_is_dbcs_lead_byte_ex(code_page: u32, test: u8) -> BOOL {
    bypass!(ORIG_IS_DBCS, FnIsDbcs, code_page, test);
    let code_page = if code_page >= CP_UTF7 {
        code_page
    } else {
        config().codepage
    };
    let orig = unsafe { orig!(ORIG_IS_DBCS, FnIsDbcs) };
    unsafe { orig(code_page, test) }
}

unsafe extern "system" fn hook_is_dbcs_lead_byte(test: u8) -> BOOL {
    bypass!(ORIG_IS_DBCS_LEAD, FnIsDbcsLead, test);
    let orig_ex = unsafe { orig!(ORIG_IS_DBCS, FnIsDbcs) };
    unsafe { orig_ex(config().codepage, test) }
}

unsafe extern "system" fn hook_char_next_ex_a(code_page: u16, current: PCSTR, flags: u32) -> PSTR {
    bypass!(ORIG_CHAR_NEXT, FnCharNextExA, code_page, current, flags);
    let code_page = if code_page as u32 >= CP_UTF7 {
        code_page
    } else {
        config().codepage as u16
    };
    let orig = unsafe { orig!(ORIG_CHAR_NEXT, FnCharNextExA) };
    unsafe { orig(code_page, current, flags) }
}

unsafe extern "system" fn hook_char_prev_ex_a(
    code_page: u16,
    start: PCSTR,
    current: PCSTR,
    flags: u32,
) -> PSTR {
    bypass!(
        ORIG_CHAR_PREV,
        FnCharPrevExA,
        code_page,
        start,
        current,
        flags
    );
    let code_page = if code_page as u32 >= CP_UTF7 {
        code_page
    } else {
        config().codepage as u16
    };
    let orig = unsafe { orig!(ORIG_CHAR_PREV, FnCharPrevExA) };
    unsafe { orig(code_page, start, current, flags) }
}

unsafe extern "system" fn hook_char_next_a(current: PCSTR) -> PSTR {
    bypass!(ORIG_CHAR_NEXT_A, FnCharNextA, current);
    let orig_ex = unsafe { orig!(ORIG_CHAR_NEXT, FnCharNextExA) };
    unsafe { orig_ex(config().codepage as u16, current, 0) }
}

unsafe extern "system" fn hook_char_prev_a(start: PCSTR, current: PCSTR) -> PSTR {
    bypass!(ORIG_CHAR_PREV_A, FnCharPrevA, start, current);
    let orig_ex = unsafe { orig!(ORIG_CHAR_PREV, FnCharPrevExA) };
    unsafe { orig_ex(config().codepage as u16, start, current, 0) }
}

// ---------------------------------------------------------------------------
// Time zone hook
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_get_time_zone_information(tz: *mut TIME_ZONE_INFORMATION) -> u32 {
    bypass!(ORIG_GET_TZ, FnGetTz, tz);
    let orig = unsafe { orig!(ORIG_GET_TZ, FnGetTz) };
    let result = unsafe { orig(tz) };
    if result != TIME_ZONE_ID_INVALID && !tz.is_null() {
        unsafe { (*tz).Bias = -config().bias };
    }
    result
}

// ---------------------------------------------------------------------------
// Window / message text hooks
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hook_create_window_ex_a(
    ex_style: u32,
    class_name: PCSTR,
    window_name: PCSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: *mut c_void,
    instance: *mut c_void,
    param: *const c_void,
) -> HWND {
    bypass!(
        ORIG_CREATE_WINDOW_EX_A,
        FnCreateWindowExA,
        ex_style,
        class_name,
        window_name,
        style,
        x,
        y,
        width,
        height,
        parent,
        menu,
        instance,
        param
    );
    let cp = config().codepage;

    let class_is_atom = (class_name as usize) < 0x10000;
    let class_wide = if class_is_atom {
        None
    } else {
        unsafe { ansi_to_wide(class_name, cp) }
    };
    let window_wide = unsafe { ansi_to_wide(window_name, cp) };

    let class_ptr: PCWSTR = if class_is_atom {
        class_name as PCWSTR
    } else {
        class_wide.as_ref().map_or(null(), |v| v.as_ptr())
    };
    let window_ptr: PCWSTR = window_wide.as_ref().map_or(null(), |v| v.as_ptr());

    unsafe {
        CreateWindowExW(
            ex_style, class_ptr, window_ptr, style, x, y, width, height, parent, menu, instance,
            param,
        )
    }
}

unsafe extern "system" fn hook_def_window_proc_a(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    bypass!(
        ORIG_DEF_WINDOW_PROC_A,
        FnDefWindowProcA,
        hwnd,
        msg,
        wparam,
        lparam
    );
    if unsafe { IsWindowUnicode(hwnd) } != 0 {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let settings = config();
    if settings.hook_ime {
        let orig_send = unsafe { orig!(ORIG_SEND_MESSAGE_A, FnSendMessageA) };
        if msg == WM_IME_COMPOSITION && (lparam as u32 & GCS_RESULTSTR) != 0 {
            let himc = unsafe { ImmGetContext(hwnd) };
            if !himc.is_null() {
                if let Some(wide) = unsafe { read_imm_comp_wide(himc, GCS_RESULTSTR) } {
                    let ansi = unsafe { wide_slice_to_codepage_bytes(&wide, settings.codepage) };
                    let is_dbcs = unsafe { orig!(ORIG_IS_DBCS, FnIsDbcs) };
                    let mut i = 0usize;
                    while i < ansi.len() {
                        let b0 = ansi[i];
                        let ch = if i + 1 < ansi.len()
                            && unsafe { is_dbcs(settings.codepage, b0) } != 0
                        {
                            let b1 = ansi[i + 1];
                            i += 2;
                            ((b0 as usize) << 8) | (b1 as usize)
                        } else {
                            i += 1;
                            b0 as usize
                        };
                        unsafe { orig_send(hwnd, WM_IME_CHAR, ch, 1) };
                    }
                }
                unsafe { ImmReleaseContext(hwnd, himc) };
            }
            let remaining = lparam & !(GCS_RESULTSTR as isize);
            if remaining == 0 {
                return 0;
            }
            let orig_def = unsafe { orig!(ORIG_DEF_WINDOW_PROC_A, FnDefWindowProcA) };
            return unsafe { orig_def(hwnd, msg, wparam, remaining) };
        }

        // On non-DBCS hosts (e.g. en-US CP 1252), Windows DefWindowProcA does
        // not split a DBCS WM_IME_CHAR (wparam > 0xFF) into lead + trail WM_CHAR.
        if msg == WM_IME_CHAR && wparam > 0xFF {
            let lead = (wparam >> 8) & 0xFF;
            let trail = wparam & 0xFF;
            unsafe {
                orig_send(hwnd, WM_CHAR, lead, lparam);
                orig_send(hwnd, WM_CHAR, trail, lparam);
            }
            return 0;
        }
    }

    let orig = unsafe { orig!(ORIG_DEF_WINDOW_PROC_A, FnDefWindowProcA) };
    unsafe { orig(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn hook_message_box_a(
    hwnd: HWND,
    text: PCSTR,
    caption: PCSTR,
    style: u32,
) -> i32 {
    bypass!(
        ORIG_MESSAGE_BOX_A,
        FnMessageBoxA,
        hwnd,
        text,
        caption,
        style
    );
    let cp = config().codepage;
    let text_w = unsafe { ansi_to_wide(text, cp) };
    let caption_w = unsafe { ansi_to_wide(caption, cp) };
    unsafe {
        MessageBoxW(
            hwnd,
            text_w.as_ref().map_or(null(), |v| v.as_ptr()),
            caption_w.as_ref().map_or(null(), |v| v.as_ptr()),
            style,
        )
    }
}

unsafe extern "system" fn hook_set_window_text_a(hwnd: HWND, text: PCSTR) -> BOOL {
    bypass!(ORIG_SET_WINDOW_TEXT_A, FnSetWindowTextA, hwnd, text);
    let cp = config().codepage;
    match unsafe { ansi_to_wide(text, cp) } {
        Some(wide) => unsafe { SetWindowTextW(hwnd, wide.as_ptr()) },
        None => unsafe { SetWindowTextW(hwnd, null()) },
    }
}

unsafe extern "system" fn hook_get_window_text_a(hwnd: HWND, buf: PSTR, max_count: i32) -> i32 {
    bypass!(
        ORIG_GET_WINDOW_TEXT_A,
        FnGetWindowTextA,
        hwnd,
        buf,
        max_count
    );
    if buf.is_null() || max_count <= 0 {
        return 0;
    }
    let wlen = unsafe { GetWindowTextLengthW(hwnd) };
    if wlen <= 0 {
        unsafe { *buf = 0 };
        return 0;
    }
    let mut wbuf = vec![0u16; wlen as usize + 1];
    let got = unsafe { GetWindowTextW(hwnd, wbuf.as_mut_ptr(), wbuf.len() as i32) };
    if got <= 0 {
        unsafe { *buf = 0 };
        return 0;
    }
    let got = (got as usize).min(wbuf.len());
    let cp = config().codepage;
    let ansi = unsafe { wide_slice_to_codepage_bytes(&wbuf[..got], cp) };
    let copy_len = ansi.len().min((max_count as usize).saturating_sub(1));
    unsafe {
        std::ptr::copy_nonoverlapping(ansi.as_ptr(), buf, copy_len);
        *buf.add(copy_len) = 0;
    }
    copy_len as i32
}

unsafe extern "system" fn hook_send_message_a(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    bypass!(
        ORIG_SEND_MESSAGE_A,
        FnSendMessageA,
        hwnd,
        msg,
        wparam,
        lparam
    );
    let cp = config().codepage;
    match msg {
        WM_SETTEXT | WM_SETTINGCHANGE | EM_REPLACESEL | CB_DIR | LB_DIR => {
            let wide = unsafe { ansi_to_wide(lparam as PCSTR, cp) };
            match wide {
                Some(buf) => unsafe { SendMessageW(hwnd, msg, wparam, buf.as_ptr() as LPARAM) },
                None => unsafe { SendMessageW(hwnd, msg, wparam, lparam) },
            }
        }
        CB_ADDSTRING | CB_INSERTSTRING | CB_FINDSTRING | CB_SELECTSTRING | CB_FINDSTRINGEXACT => {
            // Owner-drawn combo boxes without CBS_HASSTRINGS pass arbitrary item
            // data in `lparam`, not a string pointer.
            let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
            let owner_draw_no_strings = (style & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE)) != 0
                && (style & CBS_HASSTRINGS) == 0;
            if owner_draw_no_strings {
                let orig = unsafe { orig!(ORIG_SEND_MESSAGE_A, FnSendMessageA) };
                return unsafe { orig(hwnd, msg, wparam, lparam) };
            }
            let wide = unsafe { ansi_to_wide(lparam as PCSTR, cp) };
            match wide {
                Some(buf) => unsafe { SendMessageW(hwnd, msg, wparam, buf.as_ptr() as LPARAM) },
                None => unsafe { SendMessageW(hwnd, msg, wparam, lparam) },
            }
        }
        LB_ADDSTRING | LB_INSERTSTRING | LB_SELECTSTRING | LB_FINDSTRING | LB_FINDSTRINGEXACT => {
            // Owner-drawn list boxes without LBS_HASSTRINGS pass arbitrary item
            // data in `lparam`, not a string pointer.
            let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
            let owner_draw_no_strings = (style & (LBS_OWNERDRAWFIXED | LBS_OWNERDRAWVARIABLE)) != 0
                && (style & LBS_HASSTRINGS) == 0;
            if owner_draw_no_strings {
                let orig = unsafe { orig!(ORIG_SEND_MESSAGE_A, FnSendMessageA) };
                return unsafe { orig(hwnd, msg, wparam, lparam) };
            }
            let wide = unsafe { ansi_to_wide(lparam as PCSTR, cp) };
            match wide {
                Some(buf) => unsafe { SendMessageW(hwnd, msg, wparam, buf.as_ptr() as LPARAM) },
                None => unsafe { SendMessageW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_GETTEXT => unsafe { ansi_out_string(hwnd, msg, wparam, lparam, cp) },
        WM_GETTEXTLENGTH => unsafe { ansi_get_text_length(hwnd, cp) },
        _ => {
            let orig = unsafe { orig!(ORIG_SEND_MESSAGE_A, FnSendMessageA) };
            unsafe { orig(hwnd, msg, wparam, lparam) }
        }
    }
}

unsafe fn ansi_out_string(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    cp: u32,
) -> LRESULT {
    let ansi_buf = lparam as *mut u8;
    let ansi_max = wparam as i32;
    if ansi_buf.is_null() || ansi_max <= 0 {
        return 0;
    }

    let wlen = unsafe { SendMessageW(hwnd, WM_GETTEXTLENGTH, 0, 0) };
    if wlen <= 0 {
        unsafe { *ansi_buf = 0 };
        return 0;
    }
    let mut wbuf = vec![0u16; wlen as usize + 1];
    let got = unsafe { SendMessageW(hwnd, msg, wbuf.len(), wbuf.as_mut_ptr() as LPARAM) };
    if got <= 0 {
        unsafe { *ansi_buf = 0 };
        return 0;
    }
    let got = (got as usize).min(wbuf.len());
    let ansi = unsafe { wide_slice_to_codepage_bytes(&wbuf[..got], cp) };
    let copy_len = ansi.len().min((ansi_max as usize).saturating_sub(1));
    unsafe {
        std::ptr::copy_nonoverlapping(ansi.as_ptr(), ansi_buf, copy_len);
        *ansi_buf.add(copy_len) = 0;
    }
    copy_len as LRESULT
}

unsafe fn ansi_get_text_length(hwnd: HWND, cp: u32) -> LRESULT {
    let wlen = unsafe { SendMessageW(hwnd, WM_GETTEXTLENGTH, 0, 0) };
    if wlen <= 0 {
        return wlen;
    }
    let mut wbuf = vec![0u16; wlen as usize + 1];
    let got = unsafe { SendMessageW(hwnd, WM_GETTEXT, wbuf.len(), wbuf.as_mut_ptr() as LPARAM) };
    if got <= 0 {
        return 0;
    }
    let got = (got as usize).min(wbuf.len());
    let ansi = unsafe { wide_slice_to_codepage_bytes(&wbuf[..got], cp) };
    ansi.len() as LRESULT
}

unsafe extern "system" fn hook_draw_text_a(
    hdc: HDC,
    text: PCSTR,
    count: i32,
    rect: *mut RECT,
    format: u32,
) -> i32 {
    bypass!(
        ORIG_DRAW_TEXT_A,
        FnDrawTextA,
        hdc,
        text,
        count,
        rect,
        format
    );
    let cp = config().codepage;
    if let Some(mut wide) = unsafe { ansi_slice_to_wide(text, count, cp) } {
        let wlen = wide.len().saturating_sub(1) as i32;
        if (format & DT_MODIFYSTRING) != 0 {
            // DrawTextW with DT_MODIFYSTRING may append up to 4 extra UTF-16 code units.
            wide.resize(wlen as usize + 5, 0);
        }
        return unsafe { DrawTextW(hdc, wide.as_ptr(), wlen, rect, format) };
    }
    let orig = unsafe { orig!(ORIG_DRAW_TEXT_A, FnDrawTextA) };
    unsafe { orig(hdc, text, count, rect, format) }
}

unsafe extern "system" fn hook_draw_text_ex_a(
    hdc: HDC,
    text: PSTR,
    count: i32,
    rect: *mut RECT,
    format: u32,
    params: *const DRAWTEXTPARAMS,
) -> i32 {
    bypass!(
        ORIG_DRAW_TEXT_EX_A,
        FnDrawTextExA,
        hdc,
        text,
        count,
        rect,
        format,
        params
    );
    let cp = config().codepage;
    if let Some(mut wide) = unsafe { ansi_slice_to_wide(text as PCSTR, count, cp) } {
        let wlen = wide.len().saturating_sub(1) as i32;
        if (format & DT_MODIFYSTRING) != 0 {
            // DrawTextExW with DT_MODIFYSTRING may append up to 4 extra UTF-16 code units.
            wide.resize(wlen as usize + 5, 0);
        }
        return unsafe { DrawTextExW(hdc, wide.as_mut_ptr(), wlen, rect, format, params) };
    }
    let orig = unsafe { orig!(ORIG_DRAW_TEXT_EX_A, FnDrawTextExA) };
    unsafe { orig(hdc, text, count, rect, format, params) }
}

// ---------------------------------------------------------------------------
// Font hooks
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hook_create_font_a(
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u32,
    underline: u32,
    strike_out: u32,
    char_set: u32,
    out_precision: u32,
    clip_precision: u32,
    quality: u32,
    pitch_and_family: u32,
    face_name: PCSTR,
) -> HFONT {
    bypass!(
        ORIG_CREATE_FONT_A,
        FnCreateFontA,
        height,
        width,
        escapement,
        orientation,
        weight,
        italic,
        underline,
        strike_out,
        char_set,
        out_precision,
        clip_precision,
        quality,
        pitch_and_family,
        face_name
    );
    let cp = config().codepage;
    let face = unsafe { ansi_to_wide(face_name, cp) };
    unsafe {
        CreateFontW(
            height,
            width,
            escapement,
            orientation,
            weight,
            italic,
            underline,
            strike_out,
            char_set,
            out_precision,
            clip_precision,
            quality,
            pitch_and_family,
            face.as_ref().map_or(null(), |v| v.as_ptr()),
        )
    }
}

unsafe extern "system" fn hook_create_font_indirect_a(logfont: *const LOGFONTA) -> HFONT {
    bypass!(ORIG_CREATE_FONT_INDIRECT_A, FnCreateFontIndirectA, logfont);
    if logfont.is_null() {
        return null_mut();
    }
    let cp = config().codepage;
    let src = unsafe { &*logfont };

    let mut dst: LOGFONTW = LOGFONTW {
        lfHeight: src.lfHeight,
        lfWidth: src.lfWidth,
        lfEscapement: src.lfEscapement,
        lfOrientation: src.lfOrientation,
        lfWeight: src.lfWeight,
        lfItalic: src.lfItalic,
        lfUnderline: src.lfUnderline,
        lfStrikeOut: src.lfStrikeOut,
        lfCharSet: src.lfCharSet,
        lfOutPrecision: src.lfOutPrecision,
        lfClipPrecision: src.lfClipPrecision,
        lfQuality: src.lfQuality,
        lfPitchAndFamily: src.lfPitchAndFamily,
        lfFaceName: [0u16; LF_FACESIZE as usize],
    };

    let face_len = src
        .lfFaceName
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(src.lfFaceName.len());
    if face_len > 0 {
        let mb2wc = unsafe { orig!(ORIG_MB2WC, FnMb2Wc) };
        let written = unsafe {
            mb2wc(
                cp,
                0,
                src.lfFaceName.as_ptr() as PCSTR,
                face_len as i32,
                dst.lfFaceName.as_mut_ptr(),
                (LF_FACESIZE as i32) - 1,
            )
        };
        let end = (written.max(0) as usize).min(dst.lfFaceName.len() - 1);
        dst.lfFaceName[end] = 0;
    }

    unsafe { CreateFontIndirectW(&dst) }
}

// ---------------------------------------------------------------------------
// Clipboard hooks
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_get_clipboard_data(format: u32) -> HANDLE {
    bypass!(ORIG_GET_CLIPBOARD, FnGetClipboard, format);
    let orig = unsafe { orig!(ORIG_GET_CLIPBOARD, FnGetClipboard) };
    if format == CF_TEXT as u32 {
        let wide_handle = unsafe { orig(CF_UNICODETEXT as u32) };
        if !wide_handle.is_null() {
            let max_units = unsafe { GlobalSize(wide_handle) } / 2;
            let wide = unsafe { GlobalLock(wide_handle) } as PCWSTR;
            if !wide.is_null() {
                let converted = if max_units > 0 {
                    let raw = unsafe { std::slice::from_raw_parts(wide, max_units) };
                    let len = raw.iter().position(|&u| u == 0).unwrap_or(raw.len());
                    let mut out =
                        unsafe { wide_slice_to_codepage_bytes(&raw[..len], config().codepage) };
                    out.push(0);
                    Some(out)
                } else {
                    None
                };
                unsafe { GlobalUnlock(wide_handle) };
                if let Some(ansi) = converted {
                    let global = unsafe { GlobalAlloc(GHND, ansi.len()) };
                    if !global.is_null() {
                        let dst = unsafe { GlobalLock(global) } as *mut u8;
                        if !dst.is_null() {
                            unsafe {
                                std::ptr::copy_nonoverlapping(ansi.as_ptr(), dst, ansi.len());
                                GlobalUnlock(global);
                            }
                            return global;
                        }
                    }
                }
            }
        }
    }
    unsafe { orig(format) }
}

unsafe extern "system" fn hook_set_clipboard_data(format: u32, mem: HANDLE) -> HANDLE {
    bypass!(ORIG_SET_CLIPBOARD, FnSetClipboard, format, mem);
    let orig = unsafe { orig!(ORIG_SET_CLIPBOARD, FnSetClipboard) };
    if format == CF_TEXT as u32 && !mem.is_null() {
        let max_bytes = unsafe { GlobalSize(mem) };
        let ansi = unsafe { GlobalLock(mem) } as PCSTR;
        if !ansi.is_null() {
            let converted = if max_bytes > 0 {
                let raw = unsafe { std::slice::from_raw_parts(ansi, max_bytes) };
                let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                let capped = len.min(i32::MAX as usize) as i32;
                unsafe { ansi_slice_to_wide(ansi, capped, config().codepage) }
            } else {
                None
            };
            unsafe { GlobalUnlock(mem) };
            if let Some(wide) = converted {
                let bytes = wide.len() * 2;
                let global = unsafe { GlobalAlloc(GHND, bytes) };
                if !global.is_null() {
                    let dst = unsafe { GlobalLock(global) } as *mut u16;
                    if !dst.is_null() {
                        unsafe {
                            std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                            GlobalUnlock(global);
                        }
                        return unsafe { orig(CF_UNICODETEXT as u32, global) };
                    }
                }
            }
        }
    }
    unsafe { orig(format, mem) }
}

// ---------------------------------------------------------------------------
// File-system hooks (ANSI paths are in the emulated code page, with host-ACP
// fallback for paths returned by unhooked OS APIs such as C:\Users\<zh-CN>\...)
// ---------------------------------------------------------------------------

/// Count how many path components exist from the root down to the deepest
/// existing ancestor (or the path itself). Used to disambiguate between an
/// emulated-codepage path and a host-codepage path (e.g. GBK `C:\Users\奶龙\...`
/// vs Big5-garbled `C:\Users\纇椆\...`) without creating bogus folders.
unsafe fn existing_path_depth(wide_nul: &[u16]) -> usize {
    let mut end = wide_nul.len();
    while end > 0 && wide_nul[end - 1] == 0 {
        end -= 1;
    }
    if end == 0 {
        return 0;
    }
    let mut probe = Vec::with_capacity(end + 1);
    let mut cur = end;
    loop {
        while cur > 0 && (wide_nul[cur - 1] == b'\\' as u16 || wide_nul[cur - 1] == b'/' as u16) {
            cur -= 1;
        }
        if cur == 0 {
            return 0;
        }
        // Stop before checking a bare drive letter like `C:`.
        if cur == 2 && wide_nul[1] == b':' as u16 {
            return 0;
        }
        probe.clear();
        probe.extend_from_slice(&wide_nul[..cur]);
        probe.push(0);
        if unsafe { GetFileAttributesW(probe.as_ptr()) } != INVALID_FILE_ATTRIBUTES {
            return wide_nul[..cur]
                .iter()
                .filter(|&&c| c == b'\\' as u16 || c == b'/' as u16)
                .count()
                + 1;
        }
        match wide_nul[..cur]
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
        {
            Some(sep) if sep > 0 => cur = sep,
            _ => return 0,
        }
    }
}

/// Resolve an ANSI filesystem path into `(primary_wide, optional_fallback_wide)`.
///
/// Pure-ASCII paths and paths where `ORIGINAL_ACP == emul_cp` take the fast
/// single-path branch. When a path contains non-ASCII bytes on a host whose
/// native ANSI code page differs (e.g. zh-CN CP 936 running a zh-TW CP 950
/// game), compares the deepest existing filesystem prefix under both code pages
/// so OS-provided user/temp paths (like `C:\Users\奶龙（管理员）\...`) resolve
/// cleanly instead of turning into mojibake.
unsafe fn resolve_ansi_path(ptr: PCSTR, emul_cp: u32) -> Option<(Vec<u16>, Option<Vec<u16>>)> {
    if ptr.is_null() {
        return None;
    }
    let len = unsafe { lstrlenA(ptr) };
    if len <= 0 {
        return Some((vec![0u16], None));
    }
    let raw = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    let has_non_ascii = raw.iter().any(|&b| b >= 0x80);
    let emul = unsafe { ansi_slice_to_wide(ptr, len, emul_cp) }?;
    if !has_non_ascii {
        return Some((emul, None));
    }
    let orig_cp = ORIGINAL_ACP.load(Ordering::Relaxed);
    if orig_cp == 0 || orig_cp == emul_cp {
        return Some((emul, None));
    }
    let Some(orig) = (unsafe { ansi_slice_to_wide(ptr, len, orig_cp) }) else {
        return Some((emul, None));
    };
    if orig == emul {
        return Some((emul, None));
    }
    let emul_depth = unsafe { existing_path_depth(&emul) };
    let orig_depth = unsafe { existing_path_depth(&orig) };
    if orig_depth > emul_depth {
        Some((orig, Some(emul)))
    } else {
        Some((emul, Some(orig)))
    }
}

unsafe extern "system" fn hook_create_directory_a(
    path: PCSTR,
    security: *const SECURITY_ATTRIBUTES,
) -> BOOL {
    bypass!(ORIG_CREATE_DIRECTORY_A, FnCreateDirectoryA, path, security);
    let cp = config().codepage;
    let Some((primary, fallback)) = (unsafe { resolve_ansi_path(path, cp) }) else {
        return unsafe { CreateDirectoryW(null(), security) };
    };
    let ok = unsafe { CreateDirectoryW(primary.as_ptr(), security) };
    if ok == 0
        && let Some(fb) = fallback
    {
        let err = unsafe { GetLastError() };
        if err == ERROR_PATH_NOT_FOUND || err == ERROR_INVALID_NAME {
            return unsafe { CreateDirectoryW(fb.as_ptr(), security) };
        }
    }
    ok
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hook_create_file_a(
    file_name: PCSTR,
    desired_access: u32,
    share_mode: u32,
    security: *const SECURITY_ATTRIBUTES,
    creation_disposition: u32,
    flags_and_attributes: u32,
    template_file: HANDLE,
) -> HANDLE {
    bypass!(
        ORIG_CREATE_FILE_A,
        FnCreateFileA,
        file_name,
        desired_access,
        share_mode,
        security,
        creation_disposition,
        flags_and_attributes,
        template_file
    );
    let cp = config().codepage;
    let Some((primary, fallback)) = (unsafe { resolve_ansi_path(file_name, cp) }) else {
        return unsafe {
            CreateFileW(
                null(),
                desired_access,
                share_mode,
                security,
                creation_disposition,
                flags_and_attributes,
                template_file,
            )
        };
    };
    let handle = unsafe {
        CreateFileW(
            primary.as_ptr(),
            desired_access,
            share_mode,
            security,
            creation_disposition,
            flags_and_attributes,
            template_file,
        )
    };
    if handle == INVALID_HANDLE_VALUE
        && let Some(fb) = fallback
    {
        let err = unsafe { GetLastError() };
        if err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND || err == ERROR_INVALID_NAME {
            return unsafe {
                CreateFileW(
                    fb.as_ptr(),
                    desired_access,
                    share_mode,
                    security,
                    creation_disposition,
                    flags_and_attributes,
                    template_file,
                )
            };
        }
    }
    handle
}

// ---------------------------------------------------------------------------
// Child-process propagation hooks
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hook_create_process_w(
    app: PCWSTR,
    cmd: PWSTR,
    proc_attrs: *const SECURITY_ATTRIBUTES,
    thread_attrs: *const SECURITY_ATTRIBUTES,
    inherit: BOOL,
    flags: u32,
    environment: *const c_void,
    cwd: PCWSTR,
    startup: *const STARTUPINFOW,
    info: *mut PROCESS_INFORMATION,
) -> BOOL {
    let orig = unsafe { orig!(ORIG_CREATE_PROCESS_W, FnCreateProcessW) };

    let mut target = unsafe { wide_ptr_to_string(app) };
    if !target.is_empty() {
        target.push(' ');
    }
    target.push_str(&unsafe { wide_ptr_to_string(cmd as PCWSTR) });
    if caller_excluded() || config().should_skip_injection(&target) {
        return unsafe {
            orig(
                app,
                cmd,
                proc_attrs,
                thread_attrs,
                inherit,
                flags,
                environment,
                cwd,
                startup,
                info,
            )
        };
    }

    let created = unsafe {
        orig(
            app,
            cmd,
            proc_attrs,
            thread_attrs,
            inherit,
            flags | CREATE_SUSPENDED,
            environment,
            cwd,
            startup,
            info,
        )
    };
    if created == 0 || info.is_null() {
        return created;
    }
    unsafe { propagate_and_resume(info, flags) };
    TRUE
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hook_create_process_a(
    app: PCSTR,
    cmd: PSTR,
    proc_attrs: *const SECURITY_ATTRIBUTES,
    thread_attrs: *const SECURITY_ATTRIBUTES,
    inherit: BOOL,
    flags: u32,
    environment: *const c_void,
    cwd: PCSTR,
    startup: *const STARTUPINFOA,
    info: *mut PROCESS_INFORMATION,
) -> BOOL {
    let orig = unsafe { orig!(ORIG_CREATE_PROCESS_A, FnCreateProcessA) };

    let mut target = unsafe { ansi_ptr_to_string(app) };
    if !target.is_empty() {
        target.push(' ');
    }
    target.push_str(&unsafe { ansi_ptr_to_string(cmd as PCSTR) });
    if caller_excluded() || config().should_skip_injection(&target) {
        return unsafe {
            orig(
                app,
                cmd,
                proc_attrs,
                thread_attrs,
                inherit,
                flags,
                environment,
                cwd,
                startup,
                info,
            )
        };
    }

    let created = unsafe {
        orig(
            app,
            cmd,
            proc_attrs,
            thread_attrs,
            inherit,
            flags | CREATE_SUSPENDED,
            environment,
            cwd,
            startup,
            info,
        )
    };
    if created == 0 || info.is_null() {
        return created;
    }
    unsafe { propagate_and_resume(info, flags) };
    TRUE
}

unsafe fn propagate_and_resume(info: *mut PROCESS_INFORMATION, original_flags: u32) {
    if let Some(dll) = dll_path() {
        let process = unsafe { (*info).hProcess };
        let _ = unsafe { common::inject(process, dll) };
    }
    if original_flags & CREATE_SUSPENDED == 0 {
        let thread = unsafe { (*info).hThread };
        unsafe { ResumeThread(thread) };
    }
}

// ---------------------------------------------------------------------------
// LoadLibrary hooks (track excluded modules loaded at runtime)
// ---------------------------------------------------------------------------

unsafe extern "system" fn hook_load_library_ex_w(
    name: PCWSTR,
    file: HANDLE,
    flags: u32,
) -> HMODULE {
    let orig = unsafe { orig!(ORIG_LOAD_LIBRARY_EX_W, FnLoadLibraryExW) };
    let module = unsafe { orig(name, file, flags) };
    if !module.is_null() {
        unsafe { consider_module(module) };
    }
    module
}

unsafe extern "system" fn hook_load_library_ex_a(name: PCSTR, file: HANDLE, flags: u32) -> HMODULE {
    let orig = unsafe { orig!(ORIG_LOAD_LIBRARY_EX_A, FnLoadLibraryExA) };
    let module = unsafe { orig(name, file, flags) };
    if !module.is_null() {
        unsafe { consider_module(module) };
    }
    module
}

// ---------------------------------------------------------------------------
// IME hooks (properly typed per GCS_* index + ImmGetCandidateListA)
// ---------------------------------------------------------------------------

/// Read a UTF-16 string from `ImmGetCompositionStringW` for a string `index`.
unsafe fn read_imm_comp_wide(himc: HIMC, index: u32) -> Option<Vec<u16>> {
    let wsize = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
    if wsize <= 0 {
        return None;
    }
    let wchars = (wsize as usize) / 2;
    let mut wide = vec![0u16; wchars];
    let actual = unsafe {
        ImmGetCompositionStringW(
            himc,
            index,
            wide.as_mut_ptr() as *mut c_void,
            (wchars * 2) as u32,
        )
    };
    if actual <= 0 {
        return None;
    }
    wide.truncate((actual as usize) / 2);
    Some(wide)
}

unsafe extern "system" fn hook_imm_get_composition_string_a(
    himc: HIMC,
    index: u32,
    buf: *mut c_void,
    buf_len: u32,
) -> i32 {
    bypass!(
        ORIG_IMM_COMP_A,
        FnImmGetCompositionStringA,
        himc,
        index,
        buf,
        buf_len
    );
    let cp = config().codepage;

    match index {
        // String values: UTF-16 -> target ANSI code page.
        GCS_COMPSTR | GCS_RESULTSTR | GCS_COMPREADSTR | GCS_RESULTREADSTR => {
            let wsize = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
            if wsize < 0 {
                return wsize;
            }
            if wsize == 0 {
                if !buf.is_null() && buf_len > 0 {
                    unsafe { *(buf as *mut u8) = 0 };
                }
                return 0;
            }
            let Some(wide) = (unsafe { read_imm_comp_wide(himc, index) }) else {
                return 0;
            };
            let ansi = unsafe { wide_slice_to_codepage_bytes(&wide, cp) };
            if buf.is_null() || buf_len == 0 {
                return ansi.len() as i32;
            }
            let copy_len = ansi.len().min(buf_len as usize);
            unsafe {
                std::ptr::copy_nonoverlapping(ansi.as_ptr(), buf as *mut u8, copy_len);
                if copy_len < buf_len as usize {
                    *(buf as *mut u8).add(copy_len) = 0;
                }
            }
            copy_len as i32
        }

        // Cursor / delta positions: UTF-16 char offset -> ANSI byte offset.
        GCS_CURSORPOS | GCS_DELTASTART => {
            let wpos = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
            if wpos <= 0 {
                return wpos;
            }
            let Some(wide) = (unsafe { read_imm_comp_wide(himc, GCS_COMPSTR) }) else {
                return wpos;
            };
            let prefix_len = (wpos as usize).min(wide.len());
            let ansi_prefix = unsafe { wide_slice_to_codepage_bytes(&wide[..prefix_len], cp) };
            ansi_prefix.len() as i32
        }

        // Attribute arrays: expand each 1-byte UTF-16 attribute to 1 or 2 bytes
        // matching the encoded byte width of the corresponding character.
        GCS_COMPATTR | GCS_COMPREADATTR => {
            let str_index = if index == GCS_COMPATTR {
                GCS_COMPSTR
            } else {
                GCS_COMPREADSTR
            };
            let attr_len = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
            if attr_len <= 0 {
                return attr_len;
            }
            let mut wattrs = vec![0u8; attr_len as usize];
            let actual = unsafe {
                ImmGetCompositionStringW(
                    himc,
                    index,
                    wattrs.as_mut_ptr() as *mut c_void,
                    attr_len as u32,
                )
            };
            if actual <= 0 {
                return actual;
            }
            wattrs.truncate(actual as usize);

            let ansi_attrs = if let Some(wide) = unsafe { read_imm_comp_wide(himc, str_index) } {
                let widths = unsafe { wide_unit_byte_widths(&wide, cp) };
                expand_attrs_by_widths(&wattrs, &widths)
            } else {
                wattrs
            };

            if buf.is_null() || buf_len == 0 {
                return ansi_attrs.len() as i32;
            }
            let copy_len = ansi_attrs.len().min(buf_len as usize);
            unsafe {
                std::ptr::copy_nonoverlapping(ansi_attrs.as_ptr(), buf as *mut u8, copy_len);
            }
            copy_len as i32
        }

        // Clause offset arrays (`DWORD[]`): map each UTF-16 char offset to the
        // corresponding ANSI byte offset.
        GCS_COMPCLAUSE | GCS_RESULTCLAUSE | GCS_COMPREADCLAUSE | GCS_RESULTREADCLAUSE => {
            let str_index = match index {
                GCS_COMPCLAUSE => GCS_COMPSTR,
                GCS_RESULTCLAUSE => GCS_RESULTSTR,
                GCS_COMPREADCLAUSE => GCS_COMPREADSTR,
                _ => GCS_RESULTREADSTR,
            };
            let raw_bytes = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
            if raw_bytes <= 0 {
                return raw_bytes;
            }
            let count = (raw_bytes as usize) / 4;
            let mut wclauses = vec![0u32; count];
            let actual = unsafe {
                ImmGetCompositionStringW(
                    himc,
                    index,
                    wclauses.as_mut_ptr() as *mut c_void,
                    (count * 4) as u32,
                )
            };
            if actual <= 0 {
                return actual;
            }
            wclauses.truncate((actual as usize) / 4);

            let ansi_clauses = if let Some(wide) = unsafe { read_imm_comp_wide(himc, str_index) } {
                let widths = unsafe { wide_unit_byte_widths(&wide, cp) };
                remap_clauses_by_widths(&wclauses, &widths)
            } else {
                wclauses
            };

            let total_bytes = ansi_clauses.len() * 4;
            if buf.is_null() || buf_len == 0 {
                return total_bytes as i32;
            }
            let copy_bytes = total_bytes.min(buf_len as usize);
            unsafe {
                std::ptr::copy_nonoverlapping(
                    ansi_clauses.as_ptr() as *const u8,
                    buf as *mut u8,
                    copy_bytes,
                );
            }
            copy_bytes as i32
        }

        // Any other index: pass through untouched to original ImmGetCompositionStringA.
        _ => {
            let orig = unsafe { orig!(ORIG_IMM_COMP_A, FnImmGetCompositionStringA) };
            unsafe { orig(himc, index, buf, buf_len) }
        }
    }
}

/// Expand per-UTF-16-unit attribute bytes to per-ANSI-byte attributes.
fn expand_attrs_by_widths(wattrs: &[u8], widths: &[usize]) -> Vec<u8> {
    let mut out = Vec::with_capacity(widths.iter().sum());
    for (i, &w) in widths.iter().enumerate() {
        let attr = wattrs.get(i).copied().unwrap_or(0);
        for _ in 0..w {
            out.push(attr);
        }
    }
    out
}

/// Map UTF-16 clause boundaries (`DWORD[]`) to ANSI byte boundaries.
fn remap_clauses_by_widths(wclauses: &[u32], widths: &[usize]) -> Vec<u32> {
    let mut prefix = Vec::with_capacity(widths.len() + 1);
    let mut acc = 0u32;
    prefix.push(0);
    for &w in widths {
        acc = acc.saturating_add(w as u32);
        prefix.push(acc);
    }
    wclauses
        .iter()
        .map(|&off| {
            let idx = (off as usize).min(widths.len());
            prefix[idx]
        })
        .collect()
}

/// Build an ANSI Win32 `CANDIDATELIST` byte buffer from header fields and
/// already-encoded NUL-terminated candidate byte strings.
fn build_ansi_candidate_list(
    style: u32,
    selection: u32,
    page_start: u32,
    page_size: u32,
    candidates: &[Vec<u8>],
) -> Vec<u8> {
    let count = candidates.len();
    // Win32 CANDIDATELIST layout:
    //   0..4:   dwSize
    //   4..8:   dwStyle
    //   8..12:  dwCount
    //   12..16: dwSelection
    //   16..20: dwPageStart
    //   20..24: dwPageSize
    //   24..:   dwOffset[count.max(1)]
    let offset_slots = count.max(1);
    let header_size = 24 + offset_slots * 4;
    let strings_size: usize = candidates.iter().map(|c| c.len() + 1).sum();
    let total_size = header_size + strings_size;

    let mut out = vec![0u8; total_size];
    out[0..4].copy_from_slice(&(total_size as u32).to_le_bytes());
    out[4..8].copy_from_slice(&style.to_le_bytes());
    out[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    out[12..16].copy_from_slice(&selection.to_le_bytes());
    out[16..20].copy_from_slice(&page_start.to_le_bytes());
    out[20..24].copy_from_slice(&page_size.to_le_bytes());

    let mut cursor = header_size;
    for (i, cand) in candidates.iter().enumerate() {
        let off_pos = 24 + i * 4;
        out[off_pos..off_pos + 4].copy_from_slice(&(cursor as u32).to_le_bytes());
        out[cursor..cursor + cand.len()].copy_from_slice(cand);
        out[cursor + cand.len()] = 0;
        cursor += cand.len() + 1;
    }
    out
}

unsafe extern "system" fn hook_imm_get_candidate_list_a(
    himc: HIMC,
    index: u32,
    cand_list: *mut CANDIDATELIST,
    buf_len: u32,
) -> u32 {
    bypass!(
        ORIG_IMM_CAND_A,
        FnImmGetCandidateListA,
        himc,
        index,
        cand_list,
        buf_len
    );
    let cp = config().codepage;

    let wsize = unsafe { ImmGetCandidateListW(himc, index, null_mut(), 0) };
    if wsize < 28 {
        return 0;
    }
    let mut raw = vec![0u8; wsize as usize];
    let got =
        unsafe { ImmGetCandidateListW(himc, index, raw.as_mut_ptr() as *mut CANDIDATELIST, wsize) };
    if got < 28 {
        return 0;
    }

    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
    };
    let style = read_u32(4);
    let count = read_u32(8) as usize;
    let selection = read_u32(12);
    let page_start = read_u32(16);
    let page_size = read_u32(20);

    let max_offsets = (got as usize).saturating_sub(24) / 4;
    let safe_count = count.min(max_offsets);
    let mut ansi_candidates = Vec::with_capacity(safe_count);

    for i in 0..safe_count {
        let byte_off = read_u32(24 + i * 4) as usize;
        if byte_off >= got as usize {
            ansi_candidates.push(Vec::new());
            continue;
        }
        let mut units = Vec::new();
        let mut pos = byte_off;
        while pos + 1 < got as usize {
            let u = u16::from_le_bytes([raw[pos], raw[pos + 1]]);
            if u == 0 {
                break;
            }
            units.push(u);
            pos += 2;
        }
        let encoded = unsafe { wide_slice_to_codepage_bytes(&units, cp) };
        ansi_candidates.push(encoded);
    }

    let built =
        build_ansi_candidate_list(style, selection, page_start, page_size, &ansi_candidates);
    let needed = built.len() as u32;
    if cand_list.is_null() || buf_len == 0 {
        return needed;
    }
    if buf_len < needed {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(built.as_ptr(), cand_list as *mut u8, built.len());
    }
    needed
}

// ---------------------------------------------------------------------------
// Installation
// ---------------------------------------------------------------------------

macro_rules! attach {
    ($list:expr, $target:expr, $hook:expr, $cell:ident) => {{
        let detour = unsafe { RawDetour::new($target as *const (), $hook as *const ()) }?;
        $cell.store(detour.trampoline() as *const () as usize, Ordering::Relaxed);
        unsafe { detour.enable() }?;
        $list.push(detour);
    }};
}

fn install() -> Result<(), retour::Error> {
    let settings = config();
    let mut list: Vec<RawDetour> = Vec::new();

    // Code pages.
    attach!(list, GetACP, hook_get_acp, ORIG_GET_ACP);
    attach!(list, GetOEMCP, hook_get_oemcp, ORIG_GET_OEMCP);
    attach!(list, GetConsoleCP, hook_get_console_cp, ORIG_GET_CONSOLE_CP);
    attach!(
        list,
        GetConsoleOutputCP,
        hook_get_console_output_cp,
        ORIG_GET_CONSOLE_OUTPUT_CP
    );
    attach!(list, GetCPInfo, hook_get_cp_info, ORIG_GET_CP_INFO);
    attach!(list, MultiByteToWideChar, hook_mb2wc, ORIG_MB2WC);
    attach!(list, WideCharToMultiByte, hook_wc2mb, ORIG_WC2MB);

    // Locale ids.
    attach!(
        list,
        GetThreadLocale,
        hook_get_thread_locale,
        ORIG_GET_THREAD_LOCALE
    );
    attach!(
        list,
        GetSystemDefaultLCID,
        hook_get_system_default_lcid,
        ORIG_GET_SYS_LCID
    );
    attach!(
        list,
        GetUserDefaultLCID,
        hook_get_user_default_lcid,
        ORIG_GET_USER_LCID
    );
    attach!(
        list,
        GetSystemDefaultUILanguage,
        hook_get_system_default_ui_language,
        ORIG_GET_SYS_UILANG
    );
    attach!(
        list,
        GetUserDefaultUILanguage,
        hook_get_user_default_ui_language,
        ORIG_GET_USER_UILANG
    );
    attach!(
        list,
        GetSystemDefaultLangID,
        hook_get_system_default_langid,
        ORIG_GET_SYS_LANGID
    );
    attach!(
        list,
        GetUserDefaultLangID,
        hook_get_user_default_langid,
        ORIG_GET_USER_LANGID
    );
    attach!(
        list,
        GetLocaleInfoA,
        hook_get_locale_info_a,
        ORIG_GET_LOCALE_INFO_A
    );
    attach!(
        list,
        GetLocaleInfoW,
        hook_get_locale_info_w,
        ORIG_GET_LOCALE_INFO_W
    );

    // DBCS / traversal (both Ex and non-Ex variants for en-US CP 1252 hosts).
    attach!(
        list,
        IsDBCSLeadByteEx,
        hook_is_dbcs_lead_byte_ex,
        ORIG_IS_DBCS
    );
    attach!(
        list,
        IsDBCSLeadByte,
        hook_is_dbcs_lead_byte,
        ORIG_IS_DBCS_LEAD
    );
    attach!(list, CharNextExA, hook_char_next_ex_a, ORIG_CHAR_NEXT);
    attach!(list, CharPrevExA, hook_char_prev_ex_a, ORIG_CHAR_PREV);
    attach!(list, CharNextA, hook_char_next_a, ORIG_CHAR_NEXT_A);
    attach!(list, CharPrevA, hook_char_prev_a, ORIG_CHAR_PREV_A);

    // Time zone.
    attach!(
        list,
        GetTimeZoneInformation,
        hook_get_time_zone_information,
        ORIG_GET_TZ
    );

    // Windows / messages / text rendering.
    attach!(
        list,
        CreateWindowExA,
        hook_create_window_ex_a,
        ORIG_CREATE_WINDOW_EX_A
    );
    attach!(
        list,
        DefWindowProcA,
        hook_def_window_proc_a,
        ORIG_DEF_WINDOW_PROC_A
    );
    attach!(list, MessageBoxA, hook_message_box_a, ORIG_MESSAGE_BOX_A);
    attach!(list, SendMessageA, hook_send_message_a, ORIG_SEND_MESSAGE_A);
    attach!(
        list,
        SetWindowTextA,
        hook_set_window_text_a,
        ORIG_SET_WINDOW_TEXT_A
    );
    attach!(
        list,
        GetWindowTextA,
        hook_get_window_text_a,
        ORIG_GET_WINDOW_TEXT_A
    );
    attach!(list, DrawTextA, hook_draw_text_a, ORIG_DRAW_TEXT_A);
    attach!(list, DrawTextExA, hook_draw_text_ex_a, ORIG_DRAW_TEXT_EX_A);

    // Fonts.
    attach!(list, CreateFontA, hook_create_font_a, ORIG_CREATE_FONT_A);
    attach!(
        list,
        CreateFontIndirectA,
        hook_create_font_indirect_a,
        ORIG_CREATE_FONT_INDIRECT_A
    );

    // Clipboard.
    attach!(
        list,
        GetClipboardData,
        hook_get_clipboard_data,
        ORIG_GET_CLIPBOARD
    );
    attach!(
        list,
        SetClipboardData,
        hook_set_clipboard_data,
        ORIG_SET_CLIPBOARD
    );

    // File system.
    attach!(
        list,
        CreateDirectoryA,
        hook_create_directory_a,
        ORIG_CREATE_DIRECTORY_A
    );
    attach!(list, CreateFileA, hook_create_file_a, ORIG_CREATE_FILE_A);

    // Child-process propagation.
    attach!(
        list,
        CreateProcessW,
        hook_create_process_w,
        ORIG_CREATE_PROCESS_W
    );
    attach!(
        list,
        CreateProcessA,
        hook_create_process_a,
        ORIG_CREATE_PROCESS_A
    );

    // Module tracking for the caller-bypass (only matters with --no-hook).
    if !settings.no_hook.is_empty() {
        attach!(
            list,
            LoadLibraryExW,
            hook_load_library_ex_w,
            ORIG_LOAD_LIBRARY_EX_W
        );
        attach!(
            list,
            LoadLibraryExA,
            hook_load_library_ex_a,
            ORIG_LOAD_LIBRARY_EX_A
        );
    }

    // IME (composition string + candidate list).
    if settings.hook_ime {
        attach!(
            list,
            ImmGetCompositionStringA,
            hook_imm_get_composition_string_a,
            ORIG_IMM_COMP_A
        );
        attach!(
            list,
            ImmGetCandidateListA,
            hook_imm_get_candidate_list_a,
            ORIG_IMM_CAND_A
        );
    }

    if let Err(existing) = DETOURS.set(Mutex::new(list)) {
        std::mem::forget(existing);
    }

    // Record any already-loaded excluded modules (e.g. statically imported anti-cheat).
    unsafe { scan_loaded_modules() };
    Ok(())
}

// ---------------------------------------------------------------------------
// DLL entry point
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        ORIGINAL_ACP.store(unsafe { GetACP() }, Ordering::Relaxed);
        let _ = config();
        init_dll_path(module as HMODULE);
        let _ = install();
    }
    TRUE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big5_preserves_traditional_and_remaps_simplified_fallback() {
        // Traditional "不會" -> Big5 A4 A3 B7 7C
        let trad: Vec<u16> = "不會".encode_utf16().collect();
        let trad_bytes = unsafe { wide_slice_to_codepage_bytes(&trad, CP_BIG5) };
        assert_eq!(trad_bytes, vec![0xA4, 0xA3, 0xB7, 0x7C]);

        // Simplified "不会" -> '会' is not in Big5; fallback maps it to '會' (B7 7C) instead of '?'
        let simp: Vec<u16> = "不会".encode_utf16().collect();
        let simp_bytes = unsafe { wide_slice_to_codepage_bytes(&simp, CP_BIG5) };
        assert_eq!(simp_bytes, vec![0xA4, 0xA3, 0xB7, 0x7C]);

        // Simplified "不错" -> "不錯" (A4 A3 BF F9)
        let simp2: Vec<u16> = "不错".encode_utf16().collect();
        let simp2_bytes = unsafe { wide_slice_to_codepage_bytes(&simp2, CP_BIG5) };
        assert_eq!(simp2_bytes, vec![0xA4, 0xA3, 0xBF, 0xF9]);
    }

    #[test]
    fn attrs_and_clauses_expand_for_dbcs_widths() {
        // "A不會" -> widths [1, 2, 2]
        let widths = vec![1, 2, 2];
        assert_eq!(
            expand_attrs_by_widths(&[0, 1, 2], &widths),
            vec![0, 1, 1, 2, 2]
        );
        assert_eq!(remap_clauses_by_widths(&[0, 1, 3], &widths), vec![0, 1, 5]);
    }

    #[test]
    fn candidate_list_layout_matches_win32_struct() {
        let cands = vec![vec![0xA4, 0xA3], vec![0xB7, 0x7C]];
        let buf = build_ansi_candidate_list(1, 0, 0, 5, &cands);
        let read_u32 = |o: usize| u32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]);
        assert_eq!(read_u32(0) as usize, buf.len());
        assert_eq!(read_u32(4), 1); // dwStyle
        assert_eq!(read_u32(8), 2); // dwCount
        let off0 = read_u32(24) as usize;
        let off1 = read_u32(28) as usize;
        assert_eq!(off0, 32); // 24 + 2 * 4
        assert_eq!(&buf[off0..off0 + 3], &[0xA4, 0xA3, 0x00]);
        assert_eq!(&buf[off1..off1 + 3], &[0xB7, 0x7C, 0x00]);
    }

    #[test]
    fn existing_path_depth_prefers_real_zh_cn_folder_over_mojibake() {
        let root = std::env::temp_dir().join(format!("rslh_depth_test_{}", std::process::id()));
        let zh_cn_dir = root.join("奶龙（管理员）").join("AppData");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&zh_cn_dir).unwrap();

        let real_path: Vec<u16> = zh_cn_dir
            .join("new_file.tmp")
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mojibake_path: Vec<u16> = root
            .join("纇椆ㄗ奪燴埜ㄘ")
            .join("AppData")
            .join("new_file.tmp")
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let real_depth = unsafe { existing_path_depth(&real_path) };
        let fake_depth = unsafe { existing_path_depth(&mojibake_path) };
        let _ = std::fs::remove_dir_all(&root);

        assert!(
            real_depth > fake_depth,
            "expected real zh-CN path depth ({real_depth}) > mojibake depth ({fake_depth})"
        );
    }
}
