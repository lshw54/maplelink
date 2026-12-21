//! MapleLE (`maple_le.dll`) shared config and child-process DLL injection
//! helpers, derived from `rslocalehook-common`
//! (https://github.com/HikariCalyx/rslocalehook, LGPL-3.0-only).

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, INFINITE, IsWow64Process, LPTHREAD_START_ROUTINE,
    WaitForSingleObject,
};
use windows_sys::core::BOOL;

/// Environment variable names used to hand the configuration to MapleLE.
pub mod env {
    pub const CODEPAGE: &str = "MAPLELE_CODEPAGE";
    pub const LCID: &str = "MAPLELE_LCID";
    pub const BIAS: &str = "MAPLELE_BIAS";
    pub const HOOK_IME: &str = "MAPLELE_HOOKIME";
    pub const HOOK_LCID: &str = "MAPLELE_HOOKLCID";
    /// Full path to the hook DLL, so a hooked child process can re-inject it.
    pub const DLL: &str = "MAPLELE_DLL";
    /// Newline-separated substrings; child processes whose command line matches
    /// one are launched without injecting the hook DLL.
    pub const NO_HOOK: &str = "MAPLELE_NOHOOK";
}

const NO_HOOK_SEPARATOR: char = '\n';

/// Locale emulation settings read from inherited environment variables.
#[derive(Debug, Clone)]
pub struct Config {
    pub codepage: u32,
    pub lcid: u32,
    pub bias: i32,
    pub hook_ime: bool,
    #[allow(dead_code)]
    pub hook_lcid: bool,
    pub no_hook: Vec<String>,
}

impl Config {
    pub fn from_env() -> Self {
        Config {
            codepage: read_u32(env::CODEPAGE).unwrap_or(0),
            lcid: read_u32(env::LCID).unwrap_or(0x0409),
            bias: std::env::var(env::BIAS)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            hook_ime: read_bool(env::HOOK_IME),
            hook_lcid: read_bool(env::HOOK_LCID),
            no_hook: std::env::var(env::NO_HOOK)
                .ok()
                .map(|value| {
                    value
                        .split(NO_HOOK_SEPARATOR)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn should_skip_injection(&self, target: &str) -> bool {
        matches_any(&self.no_hook, target)
    }
}

/// Case-insensitive substring match of `text` against any non-empty pattern.
pub fn matches_any(patterns: &[String], text: &str) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    patterns
        .iter()
        .filter(|p| !p.is_empty())
        .any(|p| lower.contains(&p.to_ascii_lowercase()))
}

fn read_u32(name: &str) -> Option<u32> {
    std::env::var(name).ok()?.parse().ok()
}

fn read_bool(name: &str) -> bool {
    matches!(std::env::var(name).as_deref(), Ok("1") | Ok("true"))
}

pub fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub const BUILD_IS_64BIT: bool = cfg!(target_pointer_width = "64");

pub unsafe fn process_is_32bit(process: *mut c_void) -> bool {
    unsafe {
        let mut is_wow64: BOOL = 0;
        if IsWow64Process(process, &mut is_wow64) == 0 {
            return false;
        }
        is_wow64 != 0
    }
}

/// Injects `dll_path` into an already-created suspended child process via
/// `CreateRemoteThread(LoadLibraryW)`.
pub unsafe fn inject(process: *mut c_void, dll_path: &str) -> Result<(), String> {
    unsafe {
        if process_is_32bit(process) == BUILD_IS_64BIT {
            return Err("target process bitness does not match the hook DLL".to_string());
        }

        let wide = to_wide(dll_path);
        let bytes = wide.len() * std::mem::size_of::<u16>();

        let remote = VirtualAllocEx(
            process,
            null(),
            bytes,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote.is_null() {
            return Err(format!("VirtualAllocEx failed (error {})", GetLastError()));
        }

        let mut written = 0usize;
        if WriteProcessMemory(process, remote, wide.as_ptr().cast(), bytes, &mut written) == 0 {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err(format!(
                "WriteProcessMemory failed (error {})",
                GetLastError()
            ));
        }

        let kernel32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
        if kernel32.is_null() {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err("GetModuleHandleW(kernel32.dll) failed".to_string());
        }
        let load_library = GetProcAddress(kernel32, c"LoadLibraryW".as_ptr().cast());
        let Some(load_library_fn) = load_library else {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err("GetProcAddress(LoadLibraryW) failed".to_string());
        };
        let start: LPTHREAD_START_ROUTINE = Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(*mut c_void) -> u32,
        >(load_library_fn));

        let thread = CreateRemoteThread(process, null(), 0, start, remote, 0, null_mut());
        if thread.is_null() {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err(format!(
                "CreateRemoteThread failed (error {})",
                GetLastError()
            ));
        }

        WaitForSingleObject(thread, INFINITE);

        let mut module = 0u32;
        GetExitCodeThread(thread, &mut module);
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        CloseHandle(thread);

        if module == 0 {
            return Err("LoadLibraryW failed inside the target process".to_string());
        }
        Ok(())
    }
}
