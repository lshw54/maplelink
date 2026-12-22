//! MapleLE (`maple_le.dll`) file management & in-process DLL injection.
//!
//! Replaces legacy Locale Remulator (`LRProc.exe` + 4 files) with a single
//! gzip-compressed x64 `maple_le.dll` (~134 KB) extracted at runtime
//! and injected directly by MapleLink via `CreateProcessW(CREATE_SUSPENDED)` +
//! `CreateRemoteThread(LoadLibraryW)`.
//!
//! Spoofs the system locale to Traditional Chinese (`zh-TW`, LCID `0x0404` /
//! `1028`, ANSI code page `950`, UTC+8 bias `480`) with built-in NGS /
//! BlackCipher anti-cheat exclusions and IME hooking enabled.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::core::error::ProcessError;
use crate::utils::ascii_path;

/// Extracted MapleLE hook DLL filename (64-bit `maple_le.dll`).
pub const HOOK_DLL_NAME: &str = "maple_le.dll";

/// Legacy Locale Remulator (5 files) & pre-rename hook DLL removed on upgrade/extraction.
const LEGACY_LR_FILES: &[&str] = &[
    "LRProc.exe",
    "LRHookx32.dll",
    "LRHookx64.dll",
    "LRConfig.xml",
    "LRSubMenus.dll",
    "rslocalehook_hook.dll",
];

/// Traditional Chinese (Taiwan) locale parameters passed to MapleLE (`maple_le.dll`).
pub const TW_CODEPAGE: u32 = 950;
pub const TW_LCID: u32 = 0x0404; // 1028
pub const TW_BIAS_MINUTES: i32 = 480; // UTC+8 (Taipei), east-positive

/// Built-in anti-cheat / DRM / packer exclusions (originally from `rslocalehook-common`).
pub const DEFAULT_ANTICHEAT: &[&str] = &[
    // INCA nProtect GameGuard
    "gameguard",
    "gamemon",
    "npgg",
    "npprue",
    // Wellbia XIGNCODE3 / xHunter
    "xigncode",
    "xhunter",
    // AhnLab HackShield
    "hackshield",
    "hshield",
    "ehsvc",
    // Tencent TenProtect / Anti-Cheat Expert (ACE)
    "anticheatexpert",
    "ace-base",
    "ace-guard",
    "tenprotect",
    "tensafe",
    "tphelper",
    "qqprotect",
    // Epic EasyAntiCheat
    "easyanticheat",
    "eac_launcher",
    // BattlEye
    "battleye",
    "beservice",
    "beclient",
    "bedaisy",
    // Riot Vanguard
    "vgc",
    "vgk",
    "vgtray",
    // Even Balance PunkBuster
    "pnkbstr",
    // miHoYo mhyprot
    "mhyprot",
    // Denuvo Anti-Cheat
    "denuvo",
    // Game Protect Kit
    "sddyn",
    "sdictn",
    "sdgame",
    "gpk.",
    "gpe.",
    "gt",
    "gpkit",
    // Nexon Game Security (BlackCipher / MapleStory TW)
    "blackxchg",
    "blackcipher",
    "blackcall",
    "blackcat",
    "grap",
    "ngservice",
];

/// Shared roots to try when the per-user path is unsuitable or unwritable.
const ASCII_ROOTS: [&str; 3] = ["ProgramData", "ALLUSERSPROFILE", "SystemDrive"];

/// Folder we create under an [`ASCII_ROOTS`] entry. Kept in sync with the
/// uninstaller (`installer/hooks.nsh`), which deletes it.
const ASCII_FALLBACK_DIR: &str = "MapleLink";

/// The bundled x64 `maple_le.dll` imports the MSVC runtime.
#[cfg(any(target_os = "windows", test))]
const VC_RUNTIME_DLL: &str = "VCRUNTIME140.dll";

/// Gzip-compressed x64 `maple_le.dll` compiled from in-tree source
/// (`crates/maplelink-le`) by `build.rs` and embedded into `maplelink.exe`.
#[cfg(target_os = "windows")]
const EMBEDDED_HOOK_DLL_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/maple_le.dll.gz"));

#[cfg(not(target_os = "windows"))]
const EMBEDDED_HOOK_DLL_GZ: &[u8] = &[];

/// Decompress and cache the embedded MapleLE DLL bytes once per process.
pub fn hook_dll_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let mut decoder = flate2::read::GzDecoder::new(EMBEDDED_HOOK_DLL_GZ);
        let mut out = Vec::with_capacity(300 * 1024);
        decoder
            .read_to_end(&mut out)
            .expect("embedded maple_le.dll.gz must be valid gzip");
        out
    })
}

/// Replace one file atomically. Each extraction uses its own staging file
/// because the UI and the headless launcher can run at the same time.
fn sync_lr_file(lr_dir: &Path, filename: &str, data: &[u8]) -> io::Result<()> {
    let dest = lr_dir.join(filename);
    let result = (|| {
        let staged = lr_dir.join(format!("{filename}.{}.tmp", uuid::Uuid::new_v4()));
        let mut file = fs::File::create_new(&staged)?;
        let write_result = file.write_all(data);
        drop(file);

        let result = write_result.and_then(|()| fs::rename(&staged, &dest));
        if result.is_err() {
            let _ = fs::remove_file(&staged);
        }
        result
    })();

    // An existing hook can be locked by a running game, and a shared directory
    // prepared by the elevated UI can be read-only for the headless launcher.
    // In either case only allow the existing file if it matches this build.
    result.or_else(|error| {
        if lr_file_matches(&dest, data) {
            Ok(())
        } else {
            Err(error)
        }
    })
}

fn lr_file_matches(path: &Path, data: &[u8]) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == data.len() as u64)
        && fs::read(path).is_ok_and(|bytes| bytes == data)
}

fn lr_dir_candidates(app_data_dir: &Path, fallback_root: &str) -> Vec<PathBuf> {
    let mut candidates = vec![app_data_dir.join("lr")];
    if !fallback_root.is_empty() {
        let root = Path::new(fallback_root);
        match check_lr_dir(root) {
            Ok(()) => candidates.push(root.join(ASCII_FALLBACK_DIR).join("lr")),
            Err(error) => {
                tracing::warn!(dir = %root.display(), "ignoring invalid LR fallback directory: {error}");
            }
        }
    }
    for var in ASCII_ROOTS {
        if let Some(root) = ascii_path::env_root(var) {
            let dir = root.join(ASCII_FALLBACK_DIR).join("lr");
            if !candidates.contains(&dir) {
                candidates.push(dir);
            }
        }
    }
    candidates.retain(|dir| dir.is_absolute() && ascii_path::is_ascii(dir));
    candidates
}

/// Validate a custom LR fallback directory (must be an existing absolute ASCII
/// directory whose canonical target is also ASCII).
pub(crate) fn check_lr_dir(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute()
        || !ascii_path::is_ascii(dir)
        || dir
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(u8::is_ascii_control)
        || !ascii_path::is_ascii(&fs::canonicalize(dir)?)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Locale hook directory must be an absolute ASCII directory",
        ));
    }
    if !fs::metadata(dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "Locale hook needs a folder",
        ));
    }
    Ok(())
}

fn remove_legacy_files_in_dir(dir: &Path) -> usize {
    if crate::utils::fs_guard::is_reparse_point(dir) || !dir.is_dir() {
        return 0;
    }
    let mut removed = 0;
    for filename in LEGACY_LR_FILES {
        let path = dir.join(filename);
        if !crate::utils::fs_guard::is_reparse_point(&path)
            && path.exists()
            && fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

/// Remove legacy Locale Remulator files (`LRProc.exe`, `LRHookx32/64.dll`,
/// `LRConfig.xml`, `LRSubMenus.dll`, `rslocalehook_hook.dll`) from all known
/// extraction directories (including non-ASCII user profiles from older builds).
/// Preserves the active `maple_le.dll` and removes empty `lr` folders.
pub fn cleanup_legacy_lr_files(app_data_dir: &Path, fallback_root: &str) -> usize {
    let mut dirs = vec![app_data_dir.join("lr")];
    if !fallback_root.is_empty() {
        let dir = Path::new(fallback_root).join(ASCII_FALLBACK_DIR).join("lr");
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    for var in ASCII_ROOTS {
        if let Some(root) = ascii_path::env_root(var) {
            let dir = root.join(ASCII_FALLBACK_DIR).join("lr");
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }

    let mut total_removed = 0;
    for dir in dirs {
        if crate::utils::fs_guard::is_reparse_point(&dir) {
            tracing::warn!(dir = %dir.display(), "skipping legacy LR cleanup on reparse point");
            continue;
        }
        let removed = remove_legacy_files_in_dir(&dir);
        total_removed += removed;
        if removed > 0 {
            tracing::info!(dir = %dir.display(), removed, "cleaned legacy LR files");
        }
        // Only succeeds if the folder is now completely empty (never deletes maple_le.dll).
        if fs::remove_dir(&dir).is_ok() {
            if let Some(parent) = dir.parent() {
                if parent != app_data_dir
                    && parent.file_name().and_then(|n| n.to_str()) == Some(ASCII_FALLBACK_DIR)
                {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
    }
    total_removed
}

fn prepare_lr_dir(dir: &Path) -> io::Result<()> {
    if crate::utils::fs_guard::is_reparse_point(dir) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to stage MapleLE in reparse point: {}",
                dir.display()
            ),
        ));
    }
    fs::create_dir_all(dir)?;
    if crate::utils::fs_guard::is_reparse_point(dir) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to stage MapleLE in reparse point: {}",
                dir.display()
            ),
        ));
    }
    check_lr_dir(dir)?;
    let dest = dir.join(HOOK_DLL_NAME);
    if crate::utils::fs_guard::is_reparse_point(&dest) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to overwrite reparse point: {}", dest.display()),
        ));
    }
    let dll = hook_dll_bytes();
    sync_lr_file(dir, HOOK_DLL_NAME, dll)
        .map_err(|error| io::Error::new(error.kind(), format!("{HOOK_DLL_NAME}: {error}")))?;
    let _ = remove_legacy_files_in_dir(dir);
    Ok(())
}

/// Extract MapleLE (`maple_le.dll`) into the best available directory and return
/// its full path.
pub fn ensure_lr_files_in(
    app_data_dir: &Path,
    fallback_root: &str,
) -> Result<PathBuf, ProcessError> {
    prepare_lr_from_candidates(
        app_data_dir,
        &lr_dir_candidates(app_data_dir, fallback_root),
    )
}

fn prepare_lr_from_candidates(
    app_data_dir: &Path,
    candidates: &[PathBuf],
) -> Result<PathBuf, ProcessError> {
    let mut failures = Vec::new();
    for dir in candidates {
        match prepare_lr_dir(dir) {
            Ok(()) => {
                tracing::debug!(dir = %dir.display(), "MapleLE DLL ready");
                return Ok(dir.join(HOOK_DLL_NAME));
            }
            Err(error) => {
                tracing::warn!(dir = %dir.display(), "could not prepare MapleLE DLL: {error}");
                failures.push(format!("{}: {error}", dir.display()));
            }
        }
    }

    let primary = app_data_dir.join("lr");
    let reason = if failures.is_empty() {
        "No absolute ASCII directory is available for MapleLE".to_owned()
    } else {
        format!("Failed to prepare MapleLE: {}", failures.join("; "))
    };
    Err(ProcessError::SpawnFailed {
        path: primary.display().to_string(),
        reason,
    })
}

/// Prepare MapleLE (`maple_le.dll`) for the in-app launcher without blocking the
/// async runtime.
pub async fn ensure_lr_files(
    app_data_dir: PathBuf,
    fallback_root: String,
) -> Result<PathBuf, ProcessError> {
    tokio::task::spawn_blocking(move || ensure_lr_files_in(&app_data_dir, &fallback_root))
        .await
        .map_err(|error| ProcessError::SpawnFailed {
            path: HOOK_DLL_NAME.to_owned(),
            reason: format!("MapleLE extraction task failed: {error}"),
        })?
}

/// Report readiness only when a current `maple_le.dll` exists.
#[cfg(target_os = "windows")]
pub fn find_lr_proc(app_data_dir: &Path, fallback_root: &str) -> Option<PathBuf> {
    lr_proc_in(&lr_dir_candidates(app_data_dir, fallback_root))
}

#[cfg(any(target_os = "windows", test))]
fn lr_proc_in(candidates: &[PathBuf]) -> Option<PathBuf> {
    let expected = hook_dll_bytes();
    candidates
        .iter()
        .find(|dir| {
            check_lr_dir(dir).is_ok() && lr_file_matches(&dir.join(HOOK_DLL_NAME), expected)
        })
        .map(|dir| dir.join(HOOK_DLL_NAME))
}

/// Resolve an ASCII-safe temp directory for the locale-hooked child process.
///
/// On Simplified Chinese Windows with a Chinese username (e.g.
/// `C:\Users\奶龙（管理员）\AppData\Local\Temp`), characters like `龙` / `员`
/// cannot be encoded in Big5 (`CP 950`) and turn into `?` when converted via
/// the hooked `CP_ACP`, breaking temp-file creation in the game and BlackCipher
/// (NGS). Redirecting `TEMP` / `TMP` to an ASCII folder next to `hook_dll`
/// (e.g. `C:\ProgramData\MapleLink\tmp`) prevents any code-page mangling.
fn ascii_temp_dir_for_hook(current: &str, hook_dll: &Path) -> Option<String> {
    if current.is_ascii() && !current.is_empty() {
        return None;
    }
    if let Some(short) = ascii_path::ascii_safe(Path::new(current)) {
        return Some(short.to_string_lossy().into_owned());
    }
    let candidate = hook_dll
        .parent()
        .and_then(|p| p.parent())
        .or_else(|| hook_dll.parent())
        .map(|base| base.join("tmp"))?;
    if !ascii_path::is_ascii(&candidate) {
        return None;
    }
    if fs::create_dir_all(&candidate).is_ok() {
        return Some(candidate.to_string_lossy().into_owned());
    }
    None
}

/// Build the UTF-16 double-NUL-terminated environment block passed to
/// `CreateProcessW(..., CREATE_UNICODE_ENVIRONMENT, ...)` for MapleLE.
///
/// Using an explicit child environment block avoids mutating MapleLink's own
/// process environment (thread-safe across concurrent tasks).
pub(crate) fn build_hook_env_block(hook_dll: &Path) -> Vec<u16> {
    let mut vars: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (k, v) in std::env::vars() {
        vars.insert(k.to_ascii_uppercase(), (k, v));
    }
    for key in ["TEMP", "TMP"] {
        if let Some((orig_k, orig_v)) = vars.get(key).cloned() {
            if let Some(safe) = ascii_temp_dir_for_hook(&orig_v, hook_dll) {
                tracing::info!(
                    var = %orig_k,
                    from = %orig_v,
                    to = %safe,
                    "redirected non-ASCII temp directory to ASCII path for MapleLE"
                );
                vars.insert(key.to_string(), (orig_k, safe));
            }
        }
    }
    let no_hook = DEFAULT_ANTICHEAT.join("\n");
    let overrides = [
        ("MAPLELE_CODEPAGE", TW_CODEPAGE.to_string()),
        ("MAPLELE_LCID", TW_LCID.to_string()),
        ("MAPLELE_BIAS", TW_BIAS_MINUTES.to_string()),
        ("MAPLELE_HOOKIME", "1".to_string()),
        ("MAPLELE_HOOKLCID", "0".to_string()),
        ("MAPLELE_NOHOOK", no_hook),
    ];
    for (k, v) in overrides {
        vars.insert(k.to_ascii_uppercase(), (k.to_string(), v));
    }

    let mut block: Vec<u16> = Vec::with_capacity(4096);
    for (_, (k, v)) in vars {
        block.extend(k.encode_utf16());
        block.push(b'=' as u16);
        block.extend(v.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

/// Spawn `executable` suspended, inject MapleLE (`maple_le.dll`) via
/// `LoadLibraryW`, resume its main thread, and return the real game PID.
#[cfg(target_os = "windows")]
pub fn spawn_with_locale_hook(
    executable: &str,
    raw_args: Option<&str>,
    working_dir: &str,
    hook_dll: &Path,
    breakaway_from_job: bool,
) -> Result<u32, ProcessError> {
    use std::ffi::OsStr;
    use std::mem;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, CreateRemoteThread, GetExitCodeThread, ResumeThread, TerminateProcess,
        WaitForSingleObject, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED,
        CREATE_UNICODE_ENVIRONMENT, INFINITE, LPTHREAD_START_ROUTINE, PROCESS_INFORMATION,
        STARTUPINFOW,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe fn inject_dll(process: HANDLE, dll_path: &Path) -> Result<(), String> {
        let dll_wide = to_wide_null(&dll_path.to_string_lossy());
        let byte_len = dll_wide.len() * mem::size_of::<u16>();

        let kernel32_name = to_wide_null("kernel32.dll");
        let kernel32 = GetModuleHandleW(kernel32_name.as_ptr());
        if kernel32.is_null() {
            return Err(format!(
                "GetModuleHandleW(kernel32) failed ({})",
                GetLastError()
            ));
        }
        let load_library = GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8);
        let Some(load_library_fn) = load_library else {
            return Err(format!(
                "GetProcAddress(LoadLibraryW) failed ({})",
                GetLastError()
            ));
        };

        let remote = VirtualAllocEx(
            process,
            null(),
            byte_len,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote.is_null() {
            return Err(format!("VirtualAllocEx failed ({})", GetLastError()));
        }

        let wrote = WriteProcessMemory(
            process,
            remote,
            dll_wide.as_ptr() as *const _,
            byte_len,
            null_mut(),
        );
        if wrote == 0 {
            let err = GetLastError();
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err(format!("WriteProcessMemory failed ({err})"));
        }

        let start: LPTHREAD_START_ROUTINE = Some(mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        >(load_library_fn));
        let thread = CreateRemoteThread(process, null(), 0, start, remote, 0, null_mut());
        if thread.is_null() {
            let err = GetLastError();
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return Err(format!("CreateRemoteThread failed ({err})"));
        }

        WaitForSingleObject(thread, INFINITE);
        let mut module = 0u32;
        GetExitCodeThread(thread, &mut module);
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        CloseHandle(thread);

        if module == 0 {
            return Err("LoadLibraryW returned NULL inside target process".to_string());
        }
        Ok(())
    }

    // Lock `hook_dll` against concurrent write/delete and verify its SHA-256
    // matches the embedded MapleLE binary before injecting it into the child.
    let expected_hash: [u8; 32] = {
        use sha2::Digest;
        sha2::Sha256::digest(hook_dll_bytes()).into()
    };
    let _dll_lock = crate::utils::fs_guard::open_locked_and_verify_sha256(hook_dll, &expected_hash)
        .map_err(|e| ProcessError::SpawnFailed {
            path: hook_dll.display().to_string(),
            reason: format!("MapleLE DLL integrity check failed: {e}"),
        })?;

    let full_cmd = match raw_args.map(str::trim).filter(|a| !a.is_empty()) {
        Some(args) => format!("\"{executable}\" {args}"),
        None => format!("\"{executable}\""),
    };

    let application = to_wide_null(executable);
    let working_w = to_wide_null(working_dir);
    let env_block = build_hook_env_block(hook_dll);

    let base_flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_PROCESS_GROUP;
    let first_flags = if breakaway_from_job {
        base_flags | CREATE_BREAKAWAY_FROM_JOB
    } else {
        base_flags
    };

    let mut cmd_w = to_wide_null(&full_cmd);
    let mut si: STARTUPINFOW = unsafe { mem::zeroed() };
    si.cb = mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { mem::zeroed() };

    let mut ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            cmd_w.as_mut_ptr(),
            null(),
            null(),
            0,
            first_flags,
            env_block.as_ptr() as *const _,
            if working_dir.is_empty() {
                null()
            } else {
                working_w.as_ptr()
            },
            &si,
            &mut pi,
        )
    };

    if ok == 0 && breakaway_from_job && unsafe { GetLastError() } == 5 {
        tracing::warn!("CreateProcessW with BREAKAWAY_FROM_JOB denied, retrying without");
        cmd_w = to_wide_null(&full_cmd);
        si = unsafe { mem::zeroed() };
        si.cb = mem::size_of::<STARTUPINFOW>() as u32;
        pi = unsafe { mem::zeroed() };
        ok = unsafe {
            CreateProcessW(
                application.as_ptr(),
                cmd_w.as_mut_ptr(),
                null(),
                null(),
                0,
                base_flags,
                env_block.as_ptr() as *const _,
                if working_dir.is_empty() {
                    null()
                } else {
                    working_w.as_ptr()
                },
                &si,
                &mut pi,
            )
        };
    }

    if ok == 0 {
        let err = io::Error::last_os_error();
        return Err(ProcessError::SpawnFailed {
            path: executable.to_string(),
            reason: format!("CreateProcessW failed: {err}"),
        });
    }

    if let Err(reason) = unsafe { inject_dll(pi.hProcess, hook_dll) } {
        unsafe {
            TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
        }
        return Err(ProcessError::SpawnFailed {
            path: hook_dll.display().to_string(),
            reason: format!("MapleLE injection failed: {reason}"),
        });
    }

    unsafe {
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }

    let pid = pi.dwProcessId;
    tracing::info!(
        pid,
        dll = %hook_dll.display(),
        game = executable,
        "launched game with MapleLE (maple_le.dll: CP950 / zh-TW / IME)"
    );
    Ok(pid)
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_with_locale_hook(
    executable: &str,
    _raw_args: Option<&str>,
    _working_dir: &str,
    _hook_dll: &Path,
    _breakaway_from_job: bool,
) -> Result<u32, ProcessError> {
    Err(ProcessError::SpawnFailed {
        path: executable.to_string(),
        reason: "MapleLE launch is only supported on Windows".to_string(),
    })
}

/// Catch a missing runtime before Windows loads `maple_le.dll`.
/// The game directory and inherited PATH also support app-local runtimes.
#[cfg(target_os = "windows")]
pub fn check_launch_runtime(game_path: &Path) -> Result<(), ProcessError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        tracing::warn!("could not resolve the Windows system directory for the LR runtime check");
        return Ok(());
    }

    let system_dir = PathBuf::from(OsString::from_wide(&buffer[..len]));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(system_dir)
        .chain(game_path.parent().map(Path::to_path_buf))
        .chain(std::env::split_paths(&path).filter(|dir| dir.is_absolute()));
    let result = check_runtime_in(dirs);
    if let Err(error) = &result {
        tracing::warn!(game = %game_path.display(), "LR launch prerequisite failed: {error}");
    }
    result
}

#[cfg(any(target_os = "windows", test))]
fn check_runtime_in(dirs: impl IntoIterator<Item = PathBuf>) -> Result<(), ProcessError> {
    if dirs
        .into_iter()
        .any(|dir| dir.join(VC_RUNTIME_DLL).is_file())
    {
        Ok(())
    } else {
        Err(ProcessError::MissingVcRuntime)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn check_launch_runtime(_game_path: &Path) -> Result<(), ProcessError> {
    Ok(())
}

/// Check if the system locale is Traditional Chinese.
///
/// Returns `true` for zh-TW, zh-HK, zh-MO, zh-CHT, zh-Hant locales,
/// meaning locale hooking is not needed.
#[cfg(target_os = "windows")]
pub fn is_system_locale_chinese_traditional() -> bool {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH = 85
    let len = unsafe {
        windows_sys::Win32::Globalization::GetSystemDefaultLocaleName(
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };

    if len <= 0 {
        return false;
    }

    let locale_name = OsString::from_wide(&buf[..((len - 1) as usize)])
        .to_string_lossy()
        .to_lowercase();

    matches!(
        locale_name.as_str(),
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-cht" | "zh-hant"
    )
}

/// Stub for non-Windows platforms — always returns `false`.
#[cfg(not(target_os = "windows"))]
pub fn is_system_locale_chinese_traditional() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIXED_CHINESE_PROFILE: &str = "简体用户（管理員）";

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("maplelink_lr_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn embedded_hook_dll_decompresses_to_valid_x64_pe() {
        let bytes = hook_dll_bytes();
        assert!(bytes.len() > 100_000);
        assert_eq!(&bytes[0..2], b"MZ");
        let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().unwrap()) as usize;
        assert_eq!(&bytes[pe_off..pe_off + 4], b"PE\0\0");
        let machine = u16::from_le_bytes(bytes[pe_off + 4..pe_off + 6].try_into().unwrap());
        assert_eq!(machine, 0x8664); // AMD64
    }

    #[test]
    fn env_block_sets_tw_cp950_and_ngs_exclusions() {
        let block = build_hook_env_block(Path::new(r"C:\ProgramData\MapleLink\lr\maple_le.dll"));
        assert!(block.ends_with(&[0, 0]));
        let decoded = String::from_utf16_lossy(&block);
        assert!(decoded.contains("MAPLELE_CODEPAGE=950\0"));
        assert!(decoded.contains("MAPLELE_LCID=1028\0"));
        assert!(decoded.contains("MAPLELE_BIAS=480\0"));
        assert!(decoded.contains("MAPLELE_HOOKIME=1\0"));
        assert!(decoded.contains("blackcipher"));
        assert!(decoded.contains("blackxchg"));
    }

    #[test]
    fn missing_runtime_reports_an_actionable_process_error() {
        let system_dir = scratch();
        let game_dir = scratch();
        let dirs = [system_dir, game_dir.clone()];

        assert!(matches!(
            check_runtime_in(dirs.clone()),
            Err(ProcessError::MissingVcRuntime)
        ));
        fs::write(game_dir.join(VC_RUNTIME_DLL), b"runtime fixture").unwrap();
        assert!(check_runtime_in(dirs).is_ok());
    }

    #[test]
    fn writes_a_missing_file() {
        let dir = scratch();
        sync_lr_file(&dir, "f.bin", b"hello").unwrap();
        assert_eq!(fs::read(dir.join("f.bin")).unwrap(), b"hello");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn rewrites_when_content_changed_at_same_length() {
        let dir = scratch();
        fs::write(dir.join("f.bin"), b"AAAA").unwrap();
        sync_lr_file(&dir, "f.bin", b"BBBB").unwrap();
        assert_eq!(fs::read(dir.join("f.bin")).unwrap(), b"BBBB");
    }

    #[test]
    fn an_ascii_profile_prefers_app_data() {
        let primary = scratch();
        let fallback = scratch();
        let dirs = lr_dir_candidates(&primary, fallback.to_str().unwrap());
        assert_eq!(dirs.first(), Some(&primary.join("lr")));
        assert_eq!(
            dirs.get(1),
            Some(&fallback.join(ASCII_FALLBACK_DIR).join("lr"))
        );
    }

    #[test]
    fn non_ascii_profiles_are_never_candidates() {
        let root = scratch();
        for profile in [
            MIXED_CHINESE_PROFILE,
            "测试 user",
            "Dj小明",
            "繁體",
            "ＭａｐｌｅＬｉｎｋ",
        ] {
            let requested = root.join(profile).join("AppData").join("Roaming");
            let candidates = lr_dir_candidates(&requested, "");
            assert!(!candidates.contains(&requested.join("lr")));
            for dir in candidates {
                assert!(dir.is_absolute() && ascii_path::is_ascii(&dir));
                assert!(dir.ends_with(Path::new(ASCII_FALLBACK_DIR).join("lr")));
            }
        }
    }

    #[test]
    fn a_chinese_profile_prefers_the_configured_backup_folder() {
        let root = scratch();
        let app_data = root.join(MIXED_CHINESE_PROFILE).join("AppData/Roaming");
        let fallback = root.join("LR Backup");
        fs::create_dir(&fallback).unwrap();
        let dirs = lr_dir_candidates(&app_data, fallback.to_str().unwrap());
        let expected = fallback.join(ASCII_FALLBACK_DIR).join("lr");

        assert_eq!(dirs.first(), Some(&expected));
        let chosen = prepare_lr_from_candidates(&app_data, &dirs[..1]).unwrap();
        assert_eq!(chosen, expected.join(HOOK_DLL_NAME));
        assert_eq!(lr_proc_in(&dirs[..1]), Some(chosen));
    }

    #[test]
    fn a_removed_backup_folder_is_skipped() {
        let root = scratch();
        let fallback = root.join("Missing Backup");
        let automatic = lr_dir_candidates(&root, "");
        assert_eq!(
            lr_dir_candidates(&root, fallback.to_str().unwrap()),
            automatic
        );
    }

    #[test]
    fn readiness_rejects_a_legacy_bundle_under_a_chinese_profile() {
        let legacy = scratch()
            .join(MIXED_CHINESE_PROFILE)
            .join("AppData/Roaming/com.maplelink.app/lr");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join(HOOK_DLL_NAME), hook_dll_bytes()).unwrap();

        assert_eq!(lr_proc_in(&[legacy]), None);
    }

    #[test]
    fn readiness_requires_the_complete_current_bundle() {
        let dir = scratch();
        fs::write(dir.join(HOOK_DLL_NAME), b"stale").unwrap();
        assert_eq!(lr_proc_in(std::slice::from_ref(&dir)), None);

        prepare_lr_dir(&dir).unwrap();
        assert_eq!(
            lr_proc_in(std::slice::from_ref(&dir)),
            Some(dir.join(HOOK_DLL_NAME)),
        );

        fs::write(dir.join(HOOK_DLL_NAME), b"old").unwrap();
        assert_eq!(lr_proc_in(&[dir]), None);
    }

    #[test]
    fn extraction_retries_if_a_directory_exists_but_cannot_hold_the_bundle() {
        let root = scratch();
        let app_data = root
            .join(MIXED_CHINESE_PROFILE)
            .join("AppData/Roaming/com.maplelink.app");
        let blocked = root.join("blocked");
        fs::create_dir_all(blocked.join(HOOK_DLL_NAME)).unwrap();
        let backup = root.join("backup");
        let legacy = app_data.join("lr");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join(HOOK_DLL_NAME), b"legacy").unwrap();

        let chosen = prepare_lr_from_candidates(
            &app_data,
            &[blocked.clone(), legacy.clone(), backup.clone()],
        )
        .unwrap();
        assert_eq!(chosen, backup.join(HOOK_DLL_NAME));
        assert_eq!(lr_proc_in(&[blocked, backup]), Some(chosen));
        assert_eq!(fs::read(legacy.join(HOOK_DLL_NAME)).unwrap(), b"legacy");
    }

    #[test]
    fn extraction_reports_failed_locations_and_never_uses_a_chinese_path() {
        let root = scratch();
        let app_data = root.join("简体用户");
        let blocked = root.join("wall");
        fs::write(&blocked, b"x").unwrap();

        let error = prepare_lr_from_candidates(
            &app_data,
            &[
                blocked.join("first"),
                blocked.join("second"),
                app_data.join("lr"),
            ],
        )
        .unwrap_err();
        let ProcessError::SpawnFailed { path, reason } = error else {
            panic!("unexpected preparation error: {error}");
        };
        assert_eq!(path, app_data.join("lr").display().to_string());
        assert!(
            reason.contains("first") && reason.contains("second"),
            "{reason}"
        );
        assert!(reason.contains("absolute ASCII directory"), "{reason}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_locked_file_is_reused_only_if_it_matches_the_embedded_copy() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = scratch();
        let file = dir.join("f.bin");
        fs::write(&file, b"current").unwrap();
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();

        sync_lr_file(&dir, "f.bin", b"current").unwrap();
        assert!(sync_lr_file(&dir, "f.bin", b"changed").is_err());
        assert_eq!(fs::read(file).unwrap(), b"current");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn an_ascii_junction_to_a_chinese_directory_is_rejected() {
        let root = scratch();
        let target = root.join(MIXED_CHINESE_PROFILE);
        fs::create_dir(&target).unwrap();
        let junction = root.join("alias");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&target)
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");

        let result = check_lr_dir(&junction);
        fs::remove_dir(&junction).unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn non_ascii_temp_dir_redirects_to_ascii_sibling_of_hook_dll() {
        let root = scratch();
        let hook_dll = root.join("lr").join(HOOK_DLL_NAME);
        fs::create_dir_all(hook_dll.parent().unwrap()).unwrap();

        // Pure ASCII temp dir is left untouched.
        assert_eq!(ascii_temp_dir_for_hook("C:\\Temp", &hook_dll), None);

        // Non-ASCII zh-CN profile temp path (no 8.3 alias since it doesn't exist)
        // redirects to the ASCII `tmp` folder beside `lr/`.
        let redirected =
            ascii_temp_dir_for_hook(r"C:\Users\奶龙（管理员）\AppData\Local\Temp", &hook_dll)
                .expect("should redirect non-ASCII temp path");
        assert!(
            redirected.is_ascii(),
            "expected ASCII path, got {redirected}"
        );
        assert!(Path::new(&redirected).is_dir());
    }
}
