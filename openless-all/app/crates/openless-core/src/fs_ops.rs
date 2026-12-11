//! OS-specific filesystem primitives. Callers retain publication and recovery policy.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Create a new file without replacing an existing path, privately on Unix.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    create_private_file_opts(path, false)
}

/// Create a new read+write file without replacing an existing path, privately on Unix.
pub(crate) fn create_private_rw_file(path: &Path) -> io::Result<File> {
    create_private_file_opts(path, true)
}

fn create_private_file_opts(path: &Path, read: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).read(read).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Atomically persist `contents` to `path` via a sibling private temp file + `sync_all` + `rename`.
pub fn write_private_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let temporary = path.with_file_name(format!("{file_name}.tmp-{}-{seq}", std::process::id()));
    let write_result = (|| -> io::Result<()> {
        let mut file = create_private_file(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    #[cfg(windows)]
    if path.exists() {
        if let Err(error) = std::fs::remove_file(path) {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

/// Harden an existing directory. Callers decide whether failure is fatal.
pub(crate) fn set_private_directory_permissions(path: &Path) -> io::Result<()> {
    set_private_permissions(path, 0o700)
}

/// Restrict a persisted secret to its owner on Unix. Other hosts inherit the data-directory ACL.
pub fn set_private_file_permissions(path: &Path) -> io::Result<()> {
    set_private_permissions(path, 0o600)
}

fn set_private_permissions(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// Flush a directory entry on Unix; other platforms retain their no-op behavior.
pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path).and_then(|file| file.sync_all())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Windows requires write access when reopening a file for `sync_all`.
pub(crate) fn open_file_for_sync(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    options.write(true);
    options.open(path)
}
