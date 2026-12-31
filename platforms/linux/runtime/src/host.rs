use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn headless_mode(args: &[String], edition: Option<&str>) -> bool {
    args.iter().skip(1).any(|arg| arg == "--headless")
        || matches!(edition, Some("cli" | "cli-only" | "headless"))
}

pub struct InstanceGuard {
    _listener: UnixListener,
    _lease: Arc<crate::ctl::transport::SocketLease>,
    _data_lock: File,
}

/// The instance socket always lives inside the resolved runtime directory, so
/// every `openless-web.sock` consumer shares one layout with the control
/// socket.
pub fn web_socket_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("openless-web.sock")
}

fn repair_default_data_permissions(directory: &Path) -> io::Result<bool> {
    if !directory.is_absolute()
        || directory.file_name()
            != Some(std::ffi::OsStr::new(openless_linux_host::INSTALL_DIRECTORY))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Refusing to repair a non-default data directory",
        ));
    }
    let handle = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(directory)
    {
        Ok(handle) => handle,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let original = handle.metadata()?;
    if !original.is_dir() || original.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Default data directory is not owned by this user",
        ));
    }
    let same_directory = || {
        std::fs::symlink_metadata(directory).is_ok_and(|current| {
            current.is_dir() && current.dev() == original.dev() && current.ino() == original.ino()
        })
    };
    if !same_directory() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Data directory changed during permission inspection",
        ));
    }
    if original.mode() & 0o077 == 0 {
        return Ok(false);
    }
    if unsafe { libc::fchmod(handle.as_raw_fd(), 0o700) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if !same_directory() || handle.metadata()?.mode() & 0o777 != 0o700 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Default data permission repair could not be verified",
        ));
    }
    Ok(true)
}

fn lock_data_directory(directory: &Path) -> io::Result<File> {
    if !directory.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "OpenLess data directory must be absolute",
        ));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    let metadata = std::fs::symlink_metadata(directory)?;
    let uid = unsafe { libc::geteuid() };
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied,
            "OpenLess data directory must be user-owned, private (0700), and not a symlink; review its ownership and permissions explicitly"));
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(directory.join(".backend.lock"))?;
    let metadata = lock.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != uid
        || metadata.mode() & 0o077 != 0
        || metadata.nlink() != 1
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Unsafe backend data lock",
        ));
    }
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::new(io::ErrorKind::AddrInUse,
            "Another backend owns this data directory (possibly another login session); concurrent writers are refused"));
    }
    Ok(lock)
}

fn reject_live_legacy_instance(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.uid() == unsafe { libc::geteuid() } => {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Unsafe legacy backend socket",
                ));
            }
            if crate::ctl::transport::socket_is_active(path)? {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, "An older backend is still running; quit it normally before starting this version"));
            }
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(())
}

pub fn claim_single_instance(paths: &crate::paths::LinuxPaths) -> io::Result<InstanceGuard> {
    // Older versions bound directly in XDG_RUNTIME_DIR / TMPDIR; refuse to
    // start while such a backend is still alive.
    let legacy = crate::paths::xdg_runtime_dir(std::env::var("XDG_RUNTIME_DIR").ok().as_deref())
        .unwrap_or_else(|| {
            crate::paths::fallback_runtime_dir(
                std::env::var("TMPDIR").ok().as_deref(),
                unsafe { libc::geteuid() },
            )
        })
        .join("openless-web.sock");
    reject_live_legacy_instance(&legacy)?;
    // Create and harden the TMPDIR fallback directory before binding; a
    // trusted XDG_RUNTIME_DIR needs no preparation (its `openless` child is
    // created 0700 by `transport::bind`).
    crate::paths::prepare_runtime_dir(paths)?;
    let path = web_socket_path(&paths.runtime_dir);
    let (listener, lease) = crate::ctl::transport::bind(&path)?;
    if std::env::var_os("OPENLESS_DATA_DIR").is_none()
        && repair_default_data_permissions(&paths.data_dir)?
    {
        eprintln!("[linux] repaired this user's default data directory permissions to 0700; child files were not changed");
    }
    let data_lock = lock_data_directory(&paths.data_dir)?;
    Ok(InstanceGuard {
        _listener: listener,
        _lease: lease,
        _data_lock: data_lock,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn explicit_headless_and_cli_editions_disable_presentation() {
        let args = vec!["openless".into()];
        assert!(!super::headless_mode(&args, None));
        for edition in ["cli", "cli-only", "headless"] {
            assert!(super::headless_mode(&args, Some(edition)));
        }
        assert!(super::headless_mode(
            &["openless".into(), "--headless".into()],
            Some("desktop")
        ));
    }

    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use crate::paths::{EnvSnapshot, RuntimeDirProbe};
    #[test]
    fn fallback_runtime_is_per_uid_and_socket_lives_inside_it() {
        assert_ne!(
            crate::paths::fallback_runtime_dir(None, 1000),
            crate::paths::fallback_runtime_dir(None, 1001)
        );
        assert_eq!(
            web_socket_path(&crate::paths::fallback_runtime_dir(
                Some("/run/user/1000"),
                1000
            )),
            PathBuf::from("/run/user/1000/openless-1000/openless-web.sock")
        );
        assert_eq!(
            web_socket_path(Path::new("/run/user/1000/openless")),
            PathBuf::from("/run/user/1000/openless/openless-web.sock")
        );
    }
    #[test]
    fn traversable_runtime_parent_is_rejected_and_falls_back_without_chmod() {
        let uid = unsafe { libc::geteuid() };
        let root =
            std::env::temp_dir().join(format!("openless-runtime-parent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o711)).unwrap();
        let metadata = std::fs::symlink_metadata(&root).unwrap();
        let env = EnvSnapshot {
            home: Some(root.to_string_lossy().to_string()),
            xdg_runtime: Some(root.to_string_lossy().to_string()),
            tmp: Some(root.join("tmp").to_string_lossy().to_string()),
            euid: uid,
            runtime_probe: Some(RuntimeDirProbe {
                is_symlink: metadata.file_type().is_symlink(),
                is_dir: metadata.is_dir(),
                uid: metadata.uid(),
                mode: metadata.mode(),
            }),
            ..EnvSnapshot::default()
        };
        let paths = crate::paths::LinuxPaths::from_probe(&env).unwrap();
        assert!(paths.uses_fallback_runtime, "0711 XDG_RUNTIME_DIR is not trusted");
        assert_ne!(paths.runtime_dir, root.join("openless"));
        assert_eq!(
            std::fs::metadata(&root).unwrap().mode() & 0o777,
            0o711,
            "the parent directory's permissions are never changed"
        );
        crate::paths::prepare_runtime_dir(&paths).unwrap();
        assert_eq!(
            std::fs::metadata(&paths.runtime_dir).unwrap().mode() & 0o777,
            0o700,
            "the fallback directory itself is private"
        );
        let (listener, lease) = crate::ctl::transport::bind(&web_socket_path(&paths.runtime_dir))
            .unwrap();
        drop(listener);
        drop(lease);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn live_old_backend_is_never_unlinked_or_ignored() {
        const CHILD: &str = "OPENLESS_TEST_LEGACY_LISTENER_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "host::tests::live_old_backend_is_never_unlinked_or_ignored",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let root =
            std::env::temp_dir().join(format!("openless-legacy-socket-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("openless-web.sock");
        let listener = UnixListener::bind(&path).unwrap();
        assert_eq!(
            reject_live_legacy_instance(&path).unwrap_err().kind(),
            io::ErrorKind::AddrInUse
        );
        assert!(path.exists());
        drop(listener);
        reject_live_legacy_instance(&path).unwrap();
        assert!(path.exists(), "legacy artifacts are not ours to delete");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn default_permissions_are_repaired_without_touching_child_files() {
        let root =
            std::env::temp_dir().join(format!("openless-default-repair-{}", uuid::Uuid::new_v4()));
        let directory = root.join(openless_linux_host::INSTALL_DIRECTORY);
        assert!(!repair_default_data_permissions(&directory).unwrap());
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o775)).unwrap();
        let child = directory.join("existing-config");
        std::fs::write(&child, b"test data, never parsed").unwrap();
        std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o664)).unwrap();
        assert!(repair_default_data_permissions(&directory).unwrap());
        assert_eq!(std::fs::metadata(&directory).unwrap().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&child).unwrap().mode() & 0o777, 0o664);
        assert!(!repair_default_data_permissions(&directory).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn permission_repair_refuses_symlinks_and_arbitrary_custom_roots() {
        let root =
            std::env::temp_dir().join(format!("openless-repair-refusal-{}", uuid::Uuid::new_v4()));
        let target = root.join("shared-project");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o775)).unwrap();
        let link = root.join(openless_linux_host::INSTALL_DIRECTORY);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(repair_default_data_permissions(&link).is_err());
        assert!(repair_default_data_permissions(&target).is_err());
        assert_eq!(std::fs::metadata(&target).unwrap().mode() & 0o777, 0o775);
        assert!(
            lock_data_directory(&target).is_err(),
            "custom shared roots stay strict"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn data_lock_excludes_concurrent_sessions_and_releases() {
        const CHILD: &str = "OPENLESS_TEST_DATA_LOCK_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "host::tests::data_lock_excludes_concurrent_sessions_and_releases",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let root =
            std::env::temp_dir().join(format!("openless-data-lock-{}", uuid::Uuid::new_v4()));
        let first = lock_data_directory(&root).unwrap();
        assert_eq!(
            lock_data_directory(&root).unwrap_err().kind(),
            io::ErrorKind::AddrInUse
        );
        let other = root.join("other-profile");
        let independent = lock_data_directory(&other).unwrap();
        drop(first);
        drop(lock_data_directory(&root).unwrap());
        drop(independent);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn shared_and_symlink_data_roots_are_rejected() {
        let root =
            std::env::temp_dir().join(format!("openless-data-perms-{}", uuid::Uuid::new_v4()));
        drop(lock_data_directory(&root).unwrap());
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            lock_data_directory(&root).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let link = root.with_extension("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(lock_data_directory(&link).is_err());
        std::fs::remove_file(link).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
