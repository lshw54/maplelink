//! Opening external URLs / folders without handing them our admin token.
//!
//! MapleLink self-elevates at startup (needed for auto-paste and LR DLL
//! injection), so every process it spawns inherits the elevated token. A browser
//! launched that way writes its profile as Administrator, which leaves
//! admin-owned files in the user's real profile — the browser then fails to read
//! them back when it next runs normally, and presents as a wiped profile.
//!
//! Handing the target to `explorer.exe` instead lets the already-running,
//! non-elevated shell open it as the desktop user, so the browser stays
//! unelevated.

/// Resolve an executable under `%SystemRoot%\System32` via `GetSystemDirectoryW`
/// so elevated processes never rely on relative search order (which checks the
/// application's own folder before System32).
#[cfg(target_os = "windows")]
pub(crate) fn windows_system_exe(rel_path: &str) -> std::path::PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len > 0 && len < buf.len() {
        let dir = String::from_utf16_lossy(&buf[..len]);
        return std::path::PathBuf::from(dir).join(rel_path);
    }
    std::path::PathBuf::from(r"C:\Windows\System32").join(rel_path)
}

/// Resolve an executable under `%SystemRoot%` via `GetSystemWindowsDirectoryW`
/// (e.g., `explorer.exe`).
#[cfg(target_os = "windows")]
pub(crate) fn windows_dir_exe(name: &str) -> std::path::PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len > 0 && len < buf.len() {
        let dir = String::from_utf16_lossy(&buf[..len]);
        return std::path::PathBuf::from(dir).join(name);
    }
    std::path::PathBuf::from(r"C:\Windows").join(name)
}

/// Open `target` via the desktop shell so it does NOT inherit our elevated token.
///
/// `target` is passed to the shell verbatim, so callers must only pass trusted
/// values (our own paths) — anything user- or server-supplied must go through
/// [`open_external_url`], which enforces an http(s) scheme.
///
/// Note: `explorer.exe` returns immediately and its exit code does not reflect
/// whether the target opened, so only a spawn failure can be reported.
#[cfg(target_os = "windows")]
pub fn shell_open(target: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let explorer = windows_dir_exe("explorer.exe");
    match std::process::Command::new(&explorer)
        .arg(target)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
    {
        Ok(child) => {
            tracing::info!(
                "shell_open: handed to explorer.exe (pid={}) so it opens unelevated: {target}",
                child.id()
            );
            Ok(())
        }
        Err(e) => {
            tracing::warn!("shell_open: could not launch explorer.exe for {target}: {e}");
            Err(format!("failed to launch explorer.exe: {e}"))
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn shell_open(target: &str) -> Result<(), String> {
    tracing::info!("shell_open: {target}");
    open::that(target).map_err(|e| format!("failed to open target: {e}"))
}

/// Open an external web link, rejecting anything that isn't http(s).
///
/// The shell would happily launch a local executable or a `file:` path, and some
/// callers forward URLs parsed out of server responses, so the scheme is checked
/// before the string ever reaches the shell.
pub fn open_external_url(url: &str) -> Result<(), String> {
    if !is_http_url(url) {
        tracing::warn!("open_external_url: refusing non-http(s) target: {url}");
        return Err(format!("refusing to open non-http(s) URL: {url}"));
    }
    shell_open(url)
}

/// Whether `url` is a syntactically valid `http://` or `https://` URL without
/// whitespace, quotes, or control characters.
fn is_http_url(url: &str) -> bool {
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"')
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
}

#[cfg(test)]
mod tests {
    use super::is_http_url;

    #[test]
    fn accepts_http_and_https_any_case() {
        assert!(is_http_url("http://example.com"));
        assert!(is_http_url("https://example.com/a?b=c"));
        assert!(is_http_url("HTTPS://EXAMPLE.COM"));
    }

    #[test]
    fn rejects_everything_else() {
        // A local executable is the case that matters: the shell would run it.
        assert!(!is_http_url(r"C:\Windows\System32\calc.exe"));
        assert!(!is_http_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_http_url("javascript:alert(1)"));
        assert!(!is_http_url("\\\\evil-share\\payload.exe"));
        assert!(!is_http_url(""));
        // Scheme must be at the start, not merely present.
        assert!(!is_http_url(" https://example.com"));
        assert!(!is_http_url("nothttps://example.com"));
    }
}
