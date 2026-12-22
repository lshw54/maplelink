//! Filesystem containment, reparse-point guards, and TOCTOU-resistant file locking.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

#[cfg(target_os = "windows")]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// Returns `true` if `path` exists as a symlink, NTFS junction, or any other
/// reparse point (or if probing its metadata fails with an error other than
/// `NotFound`).
pub fn is_reparse_point(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return true;
            }
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::fs::MetadataExt;
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                    return true;
                }
            }
            false
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

/// Returns `true` if `target` is outside `root` or if any path component
/// beneath `root` up to and including `target` is a symlink or NTFS reparse point.
pub fn any_reparse_point_between(root: &Path, target: &Path) -> bool {
    if is_reparse_point(root) {
        return true;
    }
    let Ok(rel) = target.strip_prefix(root) else {
        return true;
    };
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        if is_reparse_point(&cur) {
            return true;
        }
    }
    false
}

/// Remove a file or directory tree without ever traversing into a symlink or
/// NTFS reparse point / directory junction.
pub fn safe_remove_path(path: &Path) -> io::Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if is_reparse_point(path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to remove reparse point: {}", path.display()),
        ));
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            safe_remove_path(&entry.path())?;
        }
        std::fs::remove_dir(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Compute the SHA-256 digest of a file on disk by streaming in 64 KiB chunks.
pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    sha256_reader(&mut file)
}

/// Compute the SHA-256 digest of an already-open reader.
pub fn sha256_reader<R: Read>(reader: &mut R) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

/// Open `path` without allowing concurrent writers or deleters (on Windows,
/// `FILE_SHARE_READ` only), verify it is not a reparse point, and check its
/// SHA-256 digest matches `expected`.
///
/// Holding the returned [`File`] handle open across `Command::spawn` or
/// `LoadLibraryW` prevents another process from overwriting, renaming, or
/// replacing the binary between verification and execution.
pub fn open_locked_and_verify_sha256(path: &Path, expected: &[u8; 32]) -> io::Result<File> {
    if is_reparse_point(path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to execute reparse point: {}", path.display()),
        ));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (0x1): readers / CreateProcess / LoadLibrary succeed,
        // while concurrent writers or deleters get ERROR_SHARING_VIOLATION.
        opts.share_mode(0x0000_0001);
    }
    let mut file = opts.open(path)?;
    let actual = sha256_reader(&mut file)?;
    if &actual != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("SHA-256 verification failed for {}", path.display()),
        ));
    }
    Ok(file)
}
