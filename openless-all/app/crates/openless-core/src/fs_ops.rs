//! OS-specific filesystem primitives. Callers retain publication and recovery policy.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// Create a new file without replacing an existing path, privately on Unix.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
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
