//! XDG Base Directory resolution for the Linux runtime.
//!
//! All directory decisions live here so the instance lock (`host.rs`), the
//! control socket (`ctl.rs`), file logging (`lib.rs`) and the backend config
//! agree on one resolved layout per process. The rules are pure functions of
//! an injected [`EnvSnapshot`]: resolution itself never touches the
//! filesystem. The only sanctioned write is [`prepare_runtime_dir`], which
//! creates and hardens the TMPDIR fallback directory before the instance
//! socket is bound.
use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxPaths {
    pub home_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub state_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub logs_dir: PathBuf,
    /// True when `runtime_dir` is the TMPDIR fallback instead of a trusted
    /// `XDG_RUNTIME_DIR`; only then does [`prepare_runtime_dir`] create it.
    pub uses_fallback_runtime: bool,
}

/// Everything [`LinuxPaths::from_probe`] needs, captured from the process
/// environment (or built by hand in tests).
#[derive(Debug, Clone, Default)]
pub(crate) struct EnvSnapshot {
    pub home: Option<String>,
    pub xdg_data: Option<String>,
    pub xdg_cache: Option<String>,
    pub xdg_state: Option<String>,
    pub xdg_runtime: Option<String>,
    pub tmp: Option<String>,
    pub openless_data: Option<String>,
    pub euid: u32,
    /// Observed metadata of `XDG_RUNTIME_DIR` when it is a non-empty absolute
    /// path; `None` when it is absent, relative, unreadable or not a
    /// directory.
    pub runtime_probe: Option<RuntimeDirProbe>,
}

/// The facts about a candidate `XDG_RUNTIME_DIR` that decide validity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimeDirProbe {
    pub is_symlink: bool,
    pub is_dir: bool,
    pub uid: u32,
    pub mode: u32,
}

impl LinuxPaths {
    /// Resolve the process-wide layout. Fails closed: without a usable
    /// absolute `HOME` no default can be trusted.
    pub(crate) fn current() -> io::Result<Self> {
        Self::from_probe(&EnvSnapshot::from_process())
    }

    #[cfg(test)]
    pub(crate) fn fixture(root: &Path) -> Self {
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let state_dir = root.join("state");
        Self {
            home_dir: root.join("home"),
            logs_dir: state_dir.join("logs"),
            data_dir,
            cache_dir,
            state_dir,
            runtime_dir: root.join("run").join("openless"),
            uses_fallback_runtime: false,
        }
    }

    pub(crate) fn from_probe(env: &EnvSnapshot) -> io::Result<Self> {
        let home = absolute_path(env.home.as_deref()).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "HOME must be a non-empty absolute path",
            )
        })?;
        let cache_home = xdg_root(env.xdg_cache.as_deref(), home.join(".cache"));
        let state_home = xdg_root(env.xdg_state.as_deref(), home.join(".local/state"));

        let cache_dir = cache_home.join(openless_linux_host::INSTALL_DIRECTORY);
        let state_dir = state_home.join(openless_linux_host::INSTALL_DIRECTORY);
        let (runtime_dir, uses_fallback_runtime) = resolve_runtime_dir(env);
        Ok(Self {
            home_dir: home,
            logs_dir: state_dir.join("logs"),
            data_dir: resolve_data_dir(env).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "OPENLESS_DATA_DIR must be a non-empty absolute path",
                )
            })?,
            cache_dir,
            state_dir,
            runtime_dir,
            uses_fallback_runtime,
        })
    }
}

impl EnvSnapshot {
    fn from_process() -> Self {
        let read = |key: &str| std::env::var(key).ok();
        let xdg_runtime = read("XDG_RUNTIME_DIR");
        let runtime_probe = xdg_runtime
            .as_deref()
            .and_then(|value| absolute_path(Some(value)))
            .and_then(|root| match std::fs::symlink_metadata(&root) {
                Ok(metadata) => Some(RuntimeDirProbe {
                    is_symlink: metadata.file_type().is_symlink(),
                    is_dir: metadata.is_dir(),
                    uid: metadata.uid(),
                    mode: metadata.mode(),
                }),
                Err(_) => None,
            });
        Self {
            home: read("HOME"),
            xdg_data: read("XDG_DATA_HOME"),
            xdg_cache: read("XDG_CACHE_HOME"),
            xdg_state: read("XDG_STATE_HOME"),
            xdg_runtime,
            tmp: read("TMPDIR"),
            openless_data: read("OPENLESS_DATA_DIR"),
            euid: unsafe { libc::geteuid() },
            runtime_probe,
        }
    }
}

/// Legacy reference `copy` candidates (`~/.openless/copy` and, when distinct,
/// `<data_dir>/.openless/copy`). Pure path composition; never touches disk.
pub(crate) fn legacy_reference_copy_roots(home: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let home_root = home.join(".openless").join("copy");
    let data_root = data_dir.join(".openless").join("copy");
    if data_root == home_root {
        vec![home_root]
    } else {
        vec![home_root, data_root]
    }
}

/// Non-empty absolute path, or `None`. Empty and relative values are ignored
/// exactly like the XDG Base Directory specification requires.
fn absolute_path(value: Option<&str>) -> Option<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && !path.as_os_str().is_empty())
}

/// Pure data-dir rule shared by [`LinuxPaths::from_probe`] and
/// [`data_dir_from_env`]. `OPENLESS_DATA_DIR` is an explicit deployment/test
/// override of the data root only; it is used verbatim and never nested under
/// `INSTALL_DIRECTORY`.
fn resolve_data_dir(env: &EnvSnapshot) -> Option<PathBuf> {
    if let Some(dir) = override_data_root(env.openless_data.as_deref()) {
        return Some(dir);
    }
    let data_root = absolute_path(env.xdg_data.as_deref())
        .or_else(|| absolute_path(env.home.as_deref()).map(|home| home.join(".local/share")))?;
    Some(data_root.join(openless_linux_host::INSTALL_DIRECTORY))
}

/// Read-only convenience for callers that only need the data directory:
/// pure environment reading, no filesystem access. With an invalid `HOME`
/// and no valid `OPENLESS_DATA_DIR`/`XDG_DATA_HOME` it returns an empty
/// `PathBuf` (the same permissive fallback the old hand-spliced resolver
/// had).
pub(crate) fn data_dir_from_env() -> PathBuf {
    resolve_data_dir(&EnvSnapshot::from_process()).unwrap_or_default()
}

fn xdg_root(value: Option<&str>, home_fallback: PathBuf) -> PathBuf {
    absolute_path(value).unwrap_or(home_fallback)
}

/// `OPENLESS_DATA_DIR` overrides the data root only when it is absolute and
/// free of `..` components.
fn override_data_root(value: Option<&str>) -> Option<PathBuf> {
    absolute_path(value).filter(|path| !path.components().any(|c| c == Component::ParentDir))
}

/// `XDG_RUNTIME_DIR` when set, absolute and non-empty.
pub(crate) fn xdg_runtime_dir(value: Option<&str>) -> Option<PathBuf> {
    absolute_path(value)
}

/// A `XDG_RUNTIME_DIR` candidate is trusted only when it is a real directory
/// (never a symlink), owned by this user and exactly 0700.
pub(crate) fn is_valid_xdg_runtime_dir(probe: Option<RuntimeDirProbe>, euid: u32) -> bool {
    let Some(probe) = probe else {
        return false;
    };
    !probe.is_symlink && probe.is_dir && probe.uid == euid && probe.mode & 0o777 == 0o700
}

/// Fallback root per user: `$TMPDIR/openless-<uid>` (a relative or missing
/// `TMPDIR` falls back to `/tmp`).
pub(crate) fn fallback_runtime_dir(tmp: Option<&str>, uid: u32) -> PathBuf {
    let root = absolute_path(tmp).unwrap_or_else(|| PathBuf::from("/tmp"));
    root.join(format!("openless-{uid}"))
}

static FALLBACK_WARNED: std::sync::Once = std::sync::Once::new();

/// Create and harden the fallback runtime directory when (and only when) the
/// resolved layout uses it. A trusted `XDG_RUNTIME_DIR` is never chmod-ed
/// here; its `<root>/openless` child is created 0700 by `transport::bind`.
/// Only a regular, user-owned directory is ever chmod-ed to 0700; a symlink
/// or non-directory at that path is refused.
pub(crate) fn prepare_runtime_dir(paths: &LinuxPaths) -> io::Result<()> {
    if !paths.uses_fallback_runtime {
        return Ok(());
    }
    ensure_fallback_runtime_dir(&paths.runtime_dir, unsafe { libc::geteuid() })
}

fn ensure_fallback_runtime_dir(dir: &Path, uid: u32) -> io::Result<()> {
    if let Ok(metadata) = std::fs::symlink_metadata(dir) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() || metadata.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "OpenLess fallback runtime path is not a user-owned regular directory",
            ));
        }
    }
    std::fs::create_dir_all(dir)?;
    let metadata = std::fs::symlink_metadata(dir)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() || metadata.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "OpenLess fallback runtime directory is not a user-owned regular directory",
        ));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    FALLBACK_WARNED.call_once(|| {
        eprintln!(
            "[linux] XDG_RUNTIME_DIR is missing or unsafe; using fallback runtime directory {}",
            dir.display()
        );
    });
    Ok(())
}

/// Pure runtime-dir rule: a trusted (absolute, real, user-owned, 0700)
/// `XDG_RUNTIME_DIR` yields `<root>/openless`; anything else falls back to
/// `$TMPDIR/openless-<uid>` without touching the filesystem.
fn resolve_runtime_dir(env: &EnvSnapshot) -> (PathBuf, bool) {
    let trusted = xdg_runtime_dir(env.xdg_runtime.as_deref())
        .filter(|_| is_valid_xdg_runtime_dir(env.runtime_probe, env.euid));
    match trusted {
        Some(root) => (root.join("openless"), false),
        None => (fallback_runtime_dir(env.tmp.as_deref(), env.euid), true),
    }
}

/// Move legacy `<data_dir>/logs` log artefacts (`openless.log*`, `level`) to
/// the new `<state_dir>/logs` location without ever overwriting data.
pub(crate) fn migrate_legacy_logs(old_logs: &Path, new_logs: &Path) -> io::Result<()> {
    if old_logs == new_logs {
        return Ok(());
    }
    std::fs::create_dir_all(new_logs)?;
    let entries = match std::fs::read_dir(old_logs) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let is_log_artefact =
            name.to_string_lossy().starts_with("openless.log") || name == OsStr::new("level");
        if !is_log_artefact {
            continue;
        }
        let target = new_logs.join(&name);
        if target.exists() {
            let mut suffix = format!("{}.legacy", name.to_string_lossy());
            while new_logs.join(&suffix).exists() {
                suffix = format!(
                    "{}.legacy.{}",
                    name.to_string_lossy(),
                    next_legacy_index(&suffix)
                );
            }
            move_file(&entry.path(), &new_logs.join(suffix))?;
        } else {
            move_file(&entry.path(), &target)?;
        }
    }
    // Removing a no-longer-empty directory fails; that is acceptable and the
    // leftover files stay untouched.
    let _ = std::fs::remove_dir(old_logs);
    Ok(())
}

fn next_legacy_index(suffix: &str) -> usize {
    suffix
        .rsplit_once('.')
        .and_then(|(_, tail)| tail.parse::<usize>().ok())
        .unwrap_or(1)
        + 1
}

fn move_file(source: &Path, target: &Path) -> io::Result<()> {
    match std::fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(error) if error.raw_os_error() == Some(libc::EXDEV) => {
            std::fs::copy(source, target)?;
            std::fs::remove_file(source)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn probe(uid: u32, mode: u32) -> Option<RuntimeDirProbe> {
        Some(RuntimeDirProbe {
            is_symlink: false,
            is_dir: true,
            uid,
            mode,
        })
    }

    fn home_env(home: &str) -> EnvSnapshot {
        // A trusted XDG_RUNTIME_DIR keeps the pure resolution tests from
        // touching the filesystem at all.
        EnvSnapshot {
            home: Some(home.to_string()),
            xdg_runtime: Some("/run/user/1000".into()),
            runtime_probe: probe(1000, 0o700),
            euid: 1000,
            ..EnvSnapshot::default()
        }
    }

    #[test]
    fn runtime_dir_validity_requires_private_user_owned_real_directory() {
        assert!(is_valid_xdg_runtime_dir(probe(1000, 0o700), 1000));
        assert!(!is_valid_xdg_runtime_dir(probe(1000, 0o755), 1000));
        assert!(!is_valid_xdg_runtime_dir(probe(1000, 0o711), 1000));
        assert!(!is_valid_xdg_runtime_dir(probe(1001, 0o700), 1000));
        assert!(!is_valid_xdg_runtime_dir(
            Some(RuntimeDirProbe {
                is_symlink: true,
                is_dir: false,
                uid: 1000,
                mode: 0o700,
            }),
            1000
        ));
        assert!(!is_valid_xdg_runtime_dir(
            Some(RuntimeDirProbe {
                is_symlink: false,
                is_dir: false,
                uid: 1000,
                mode: 0o700,
            }),
            1000
        ));
        assert!(!is_valid_xdg_runtime_dir(None, 1000));
    }

    #[test]
    fn xdg_runtime_values_must_be_absolute_and_non_empty() {
        assert_eq!(
            xdg_runtime_dir(Some("/run/user/1000")),
            Some(PathBuf::from("/run/user/1000"))
        );
        assert_eq!(xdg_runtime_dir(Some("")), None);
        assert_eq!(xdg_runtime_dir(Some("run/user")), None);
        assert_eq!(xdg_runtime_dir(None), None);
    }

    #[test]
    fn fallback_runtime_root_is_per_uid_and_uses_absolute_tmp_only() {
        assert_eq!(
            fallback_runtime_dir(None, 1000),
            PathBuf::from("/tmp/openless-1000")
        );
        assert_eq!(
            fallback_runtime_dir(Some("relative/tmp"), 1000),
            PathBuf::from("/tmp/openless-1000")
        );
        assert_eq!(
            fallback_runtime_dir(Some("/run/fallback"), 1001),
            PathBuf::from("/run/fallback/openless-1001")
        );
        assert_ne!(
            fallback_runtime_dir(None, 1000),
            fallback_runtime_dir(None, 1001)
        );
    }

    #[test]
    fn home_must_be_absolute_and_non_empty() {
        for home in [None, Some(""), Some("relative/home")] {
            let error = LinuxPaths::from_probe(&EnvSnapshot {
                home: home.map(str::to_string),
                euid: 1000,
                ..EnvSnapshot::default()
            })
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn defaults_follow_the_xdg_base_directory_specification() {
        let paths = LinuxPaths::from_probe(&home_env("/home/user")).unwrap();
        let install = openless_linux_host::INSTALL_DIRECTORY;
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/user/.local/share").join(install)
        );
        assert_eq!(
            paths.cache_dir,
            PathBuf::from("/home/user/.cache").join(install)
        );
        assert_eq!(
            paths.state_dir,
            PathBuf::from("/home/user/.local/state").join(install)
        );
        assert_eq!(paths.home_dir, PathBuf::from("/home/user"));
        assert_eq!(paths.logs_dir, paths.state_dir.join("logs"));
    }

    #[test]
    fn xdg_roots_override_home_fallbacks_but_ignore_empty_or_relative_values() {
        let env = EnvSnapshot {
            home: Some("/home/user".into()),
            xdg_data: Some("/xdg/data".into()),
            xdg_cache: Some("/xdg/cache".into()),
            xdg_state: Some("/xdg/state".into()),
            xdg_runtime: Some("/run/user/1000".into()),
            euid: 1000,
            runtime_probe: probe(1000, 0o700),
            ..EnvSnapshot::default()
        };
        let paths = LinuxPaths::from_probe(&env).unwrap();
        let install = openless_linux_host::INSTALL_DIRECTORY;
        assert_eq!(paths.data_dir, PathBuf::from("/xdg/data").join(install));
        assert_eq!(paths.cache_dir, PathBuf::from("/xdg/cache").join(install));
        assert_eq!(paths.state_dir, PathBuf::from("/xdg/state").join(install));
        assert_eq!(paths.runtime_dir, PathBuf::from("/run/user/1000/openless"));

        let env = EnvSnapshot {
            xdg_data: Some("".into()),
            xdg_cache: Some("relative/cache".into()),
            ..env.clone()
        };
        let paths = LinuxPaths::from_probe(&env).unwrap();
        let install = openless_linux_host::INSTALL_DIRECTORY;
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/user/.local/share").join(install)
        );
        assert_eq!(
            paths.cache_dir,
            PathBuf::from("/home/user/.cache").join(install)
        );
    }

    #[test]
    fn openless_data_dir_overrides_only_the_data_root_verbatim() {
        let env = EnvSnapshot {
            openless_data: Some("/isolated/data".into()),
            ..home_env("/home/user")
        };
        let paths = LinuxPaths::from_probe(&env).unwrap();
        assert_eq!(paths.data_dir, PathBuf::from("/isolated/data"));
        assert_eq!(
            paths.cache_dir,
            PathBuf::from("/home/user/.cache").join(openless_linux_host::INSTALL_DIRECTORY)
        );
        assert_eq!(
            paths.state_dir,
            PathBuf::from("/home/user/.local/state").join(openless_linux_host::INSTALL_DIRECTORY)
        );
    }

    #[test]
    fn unsafe_openless_data_dir_values_are_ignored() {
        for value in ["", "relative/data", "/data/../escape"] {
            let env = EnvSnapshot {
                openless_data: Some(value.to_string()),
                ..home_env("/home/user")
            };
            let paths = LinuxPaths::from_probe(&env).unwrap();
            assert_eq!(
                paths.data_dir,
                PathBuf::from("/home/user/.local/share")
                    .join(openless_linux_host::INSTALL_DIRECTORY),
                "OPENLESS_DATA_DIR={value:?} must fall back"
            );
        }
    }

    #[test]
    fn data_dir_rule_is_shared_and_degrades_to_an_empty_path() {
        let override_env = EnvSnapshot {
            openless_data: Some("/isolated/data".into()),
            ..home_env("/home/user")
        };
        assert_eq!(
            resolve_data_dir(&override_env),
            Some(PathBuf::from("/isolated/data"))
        );
        let xdg_env = EnvSnapshot {
            xdg_data: Some("/xdg/data".into()),
            ..home_env("/home/user")
        };
        assert_eq!(
            resolve_data_dir(&xdg_env),
            Some(PathBuf::from("/xdg/data").join(openless_linux_host::INSTALL_DIRECTORY))
        );
        // Without HOME and any XDG data root there is nothing trustworthy.
        assert_eq!(resolve_data_dir(&EnvSnapshot::default()), None);
    }

    #[test]
    fn unsafe_xdg_runtime_dir_falls_back_without_creating_anything() {
        let root = std::env::temp_dir().join(format!(
            "openless-paths-fallback-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let env = EnvSnapshot {
            home: Some("/home/user".into()),
            xdg_runtime: Some("/run/user/1000".into()),
            tmp: Some(root.to_string_lossy().to_string()),
            euid: unsafe { libc::geteuid() },
            runtime_probe: None,
            ..EnvSnapshot::default()
        };
        let paths = LinuxPaths::from_probe(&env).unwrap();
        let expected = root.join(format!("openless-{}", env.euid));
        assert_eq!(paths.runtime_dir, expected);
        assert!(paths.uses_fallback_runtime);
        assert!(
            !expected.exists(),
            "pure resolution must not create the fallback directory"
        );
        assert_eq!(
            LinuxPaths::from_probe(&env).unwrap().runtime_dir,
            expected,
            "repeated resolution must be idempotent"
        );
        prepare_runtime_dir(&paths).unwrap();
        let metadata = std::fs::metadata(&expected).unwrap();
        assert_eq!(metadata.mode() & 0o777, 0o700);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn trusted_xdg_runtime_needs_no_preparation() {
        let env = home_env("/home/user");
        let paths = LinuxPaths::from_probe(&env).unwrap();
        assert!(!paths.uses_fallback_runtime);
        assert_eq!(paths.runtime_dir, PathBuf::from("/run/user/1000/openless"));
        prepare_runtime_dir(&paths).unwrap();
    }

    #[test]
    fn fallback_refuses_symlinks_files_and_foreign_ownership() {
        let uid = unsafe { libc::geteuid() };
        let root = std::env::temp_dir().join(format!(
            "openless-paths-refuse-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();

        let file = root.join(format!("openless-{uid}"));
        std::fs::write(&file, b"not a directory").unwrap();
        assert!(ensure_fallback_runtime_dir(&file, uid).is_err());

        std::fs::remove_file(&file).unwrap();
        let target = root.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert!(ensure_fallback_runtime_dir(&file, uid).is_err());

        std::fs::remove_file(&file).unwrap();
        ensure_fallback_runtime_dir(&file, uid).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o700);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_fallback_runtime_dir(&file, uid).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().mode() & 0o777,
            0o700,
            "our own fallback directory is re-hardened to 0700"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_logs_move_without_overwriting_existing_targets() {
        let root = std::env::temp_dir().join(format!(
            "openless-paths-migrate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let old_logs = root.join("data").join("logs");
        let new_logs = root.join("state").join("logs");
        std::fs::create_dir_all(&old_logs).unwrap();
        std::fs::create_dir_all(&new_logs).unwrap();
        std::fs::write(old_logs.join("openless.log"), b"current").unwrap();
        std::fs::write(old_logs.join("openless.log.1"), b"older").unwrap();
        std::fs::write(old_logs.join("level"), b"debug").unwrap();
        std::fs::write(old_logs.join("unrelated.txt"), b"keep").unwrap();

        migrate_legacy_logs(&old_logs, &new_logs).unwrap();
        assert_eq!(
            std::fs::read(new_logs.join("openless.log")).unwrap(),
            b"current"
        );
        assert_eq!(
            std::fs::read(new_logs.join("openless.log.1")).unwrap(),
            b"older"
        );
        assert_eq!(std::fs::read(new_logs.join("level")).unwrap(), b"debug");
        assert_eq!(
            std::fs::read(old_logs.join("unrelated.txt")).unwrap(),
            b"keep",
            "unrelated artefacts stay behind"
        );
        assert!(!old_logs.join("openless.log").exists());

        // A second migration must not clobber already-migrated files.
        std::fs::write(old_logs.join("openless.log"), b"old-again").unwrap();
        std::fs::write(new_logs.join("openless.log"), b"newer").unwrap();
        migrate_legacy_logs(&old_logs, &new_logs).unwrap();
        assert_eq!(
            std::fs::read(new_logs.join("openless.log")).unwrap(),
            b"newer",
            "existing targets are never overwritten"
        );
        assert_eq!(
            std::fs::read(new_logs.join("openless.log.legacy")).unwrap(),
            b"old-again"
        );

        std::fs::write(old_logs.join("openless.log"), b"oldest").unwrap();
        migrate_legacy_logs(&old_logs, &new_logs).unwrap();
        assert_eq!(
            std::fs::read(new_logs.join("openless.log.legacy.2")).unwrap(),
            b"oldest"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_migration_is_a_noop_for_equal_or_missing_directories() {
        let root = std::env::temp_dir().join(format!(
            "openless-paths-migrate-noop-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        migrate_legacy_logs(&root, &root).unwrap();
        let missing = root.join("never-created");
        let new_logs = root.join("state").join("logs");
        migrate_legacy_logs(&missing, &new_logs).unwrap();
        assert!(
            std::fs::read_dir(&new_logs).unwrap().next().is_none(),
            "a missing legacy directory migrates nothing"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_reference_copy_roots_cover_home_and_distinct_data_without_duplicates() {
        let home = Path::new("/home/u");
        let data = Path::new("/data/u");
        assert_eq!(
            legacy_reference_copy_roots(home, data),
            vec![
                PathBuf::from("/home/u/.openless/copy"),
                PathBuf::from("/data/u/.openless/copy"),
            ]
        );
        assert_eq!(
            legacy_reference_copy_roots(home, home),
            vec![PathBuf::from("/home/u/.openless/copy")]
        );
    }
}
