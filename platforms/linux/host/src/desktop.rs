use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Duration;

const AUTOSTART_FILE: &str = "openless.desktop";
const NOTIFICATION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum DesktopError {
    InvalidInput(String),
    Io {
        operation: &'static str,
        source: io::Error,
    },
    Dbus(String),
    LauncherFailed {
        program: String,
        status: ExitStatus,
    },
    LauncherUnavailable(Vec<String>),
}

impl fmt::Display for DesktopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => f.write_str(message),
            Self::Io { operation, source } => write!(f, "{operation}: {source}"),
            Self::Dbus(message) => write!(f, "desktop notification D-Bus error: {message}"),
            Self::LauncherFailed { program, status } => {
                write!(f, "{program} exited unsuccessfully ({status})")
            }
            Self::LauncherUnavailable(errors) => {
                write!(
                    f,
                    "no desktop URL launcher was available: {}",
                    errors.join("; ")
                )
            }
        }
    }
}

impl std::error::Error for DesktopError {}

fn io_error(operation: &'static str, source: io::Error) -> DesktopError {
    DesktopError::Io { operation, source }
}

#[derive(Debug, Clone)]
pub struct AutostartManager {
    entry_path: PathBuf,
    executable: PathBuf,
}

impl AutostartManager {
    pub fn detect_gui() -> Result<Self, DesktopError> {
        let executable = std::env::var_os("OPENLESS_GUI_EXECUTABLE")
            .map(PathBuf::from)
            .ok_or_else(|| DesktopError::InvalidInput("No OpenLess desktop launcher is available".into()))?;
        Self::detect(executable)
    }

    pub fn detect(executable: PathBuf) -> Result<Self, DesktopError> {
        let config_home = autostart_config_home(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )?;
        Self::new(
            config_home.join("autostart").join(AUTOSTART_FILE),
            executable,
        )
    }

    pub fn new(entry_path: PathBuf, executable: PathBuf) -> Result<Self, DesktopError> {
        validate_executable(&executable)?;
        if !entry_path.is_absolute() {
            return Err(DesktopError::InvalidInput(
                "autostart entry path must be absolute".into(),
            ));
        }
        Ok(Self {
            entry_path,
            executable,
        })
    }

    pub fn entry_path(&self) -> &Path {
        &self.entry_path
    }

    pub fn is_enabled(&self) -> Result<bool, DesktopError> {
        match fs::symlink_metadata(&self.entry_path) {
            Ok(metadata) if metadata.file_type().is_symlink() => Err(DesktopError::InvalidInput(
                "refusing to trust a symlinked autostart entry".into(),
            )),
            Ok(metadata) if metadata.is_file() => Ok(true),
            Ok(_) => Err(DesktopError::InvalidInput(
                "autostart entry exists but is not a regular file".into(),
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_error("inspect autostart entry", error)),
        }
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), DesktopError> {
        self.set_enabled_with(enabled, true)
    }

    pub fn set_enabled_with(&self, enabled: bool, minimized: bool) -> Result<(), DesktopError> {
        if enabled {
            let _ = self.is_enabled()?;
            let contents = desktop_entry(&self.executable, minimized)?;
            atomic_write(&self.entry_path, contents.as_bytes(), Some(0o600))
        } else {
            match fs::symlink_metadata(&self.entry_path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    Err(DesktopError::InvalidInput(
                        "refusing to remove a symlinked autostart entry".into(),
                    ))
                }
                Ok(metadata) if metadata.is_file() => {
                    fs::remove_file(&self.entry_path)
                        .map_err(|error| io_error("remove autostart entry", error))?;
                    sync_parent(&self.entry_path)
                }
                Ok(_) => Err(DesktopError::InvalidInput(
                    "autostart entry exists but is not a regular file".into(),
                )),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(io_error("inspect autostart entry", error)),
            }
        }
    }

    pub fn sync_minimized(&self, minimized: bool) -> Result<(), DesktopError> {
        match fs::symlink_metadata(&self.entry_path) {
            Ok(metadata) if metadata.is_file() => {
                let contents = desktop_entry(&self.executable, minimized)?;
                atomic_write(&self.entry_path, contents.as_bytes(), Some(0o600))
            }
            Ok(_) => Err(DesktopError::InvalidInput(
                "autostart entry exists but is not a regular file".into(),
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error("inspect autostart entry", error)),
        }
    }
}

fn validate_executable(executable: &Path) -> Result<(), DesktopError> {
    if !executable.is_absolute() {
        return Err(DesktopError::InvalidInput(
            "autostart executable must be absolute".into(),
        ));
    }
    let value = executable.as_os_str().to_string_lossy();
    if value.contains(['\n', '\r', '\0']) {
        return Err(DesktopError::InvalidInput(
            "autostart executable contains a forbidden control character".into(),
        ));
    }
    Ok(())
}

/// Pure XDG autostart config-home resolution: empty or relative
/// `XDG_CONFIG_HOME` is ignored in favor of `$HOME/.config`; a relative or
/// missing `HOME` fails closed.
fn autostart_config_home(
    xdg_config: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, DesktopError> {
    if let Some(path) = xdg_config.map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Ok(path);
    }
    let home = home.map(PathBuf::from).filter(|p| p.is_absolute()).ok_or_else(|| {
        DesktopError::InvalidInput(
            "neither an absolute XDG_CONFIG_HOME nor an absolute HOME is available".into(),
        )
    })?;
    Ok(home.join(".config"))
}

fn desktop_entry(executable: &Path, minimized: bool) -> Result<String, DesktopError> {
    validate_executable(executable)?;
    let escaped = executable
        .as_os_str()
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        // Desktop Entry field codes: a literal `%` in the Exec line (including
        // inside the executable path itself) must be written as `%%`.
        .replace('%', "%%");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=OpenLess\nComment=Start OpenLess in the background\nExec=\"{escaped}\"{}\nTryExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        if minimized { " --minimized" } else { "" },
        // TryExec takes the raw absolute path; it is a plain value, not a
        // command line, so it needs neither quoting nor field-code escaping.
        executable.display()
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification<'a> {
    pub summary: &'a str,
    pub body: &'a str,
    pub icon: &'a str,
    pub timeout_ms: i32,
}

#[derive(Debug,Clone)]
pub struct NotificationHandle { pub id: u32, owner: String }
fn replacement_id(previous: Option<&NotificationHandle>, owner: &str) -> u32 {
    previous.filter(|previous| previous.owner == owner).map_or(0,|previous| previous.id)
}
pub fn notify(request: Notification<'_>) -> Result<u32, DesktopError> {
    notify_replacing(request,None).map(|handle| handle.id)
}
#[cfg(test)]
mod notification_tests {
    use super::*;
    #[test]
    fn replacement_ids_never_cross_notification_server_generations() {
        let old = NotificationHandle { id:42,owner:":1.3".into() };
        assert_eq!(replacement_id(None,":1.3"),0);
        assert_eq!(replacement_id(Some(&old),":1.3"),42);
        assert_eq!(replacement_id(Some(&old),":1.4"),0);
    }
}
#[cfg(target_os = "linux")]
pub fn notify_replacing(request: Notification<'_>, previous: Option<&NotificationHandle>) -> Result<NotificationHandle, DesktopError> {
    use dbus::arg::PropMap;
    use dbus::blocking::Connection;

    if request.summary.contains('\0') || request.body.contains('\0') {
        return Err(DesktopError::InvalidInput(
            "notification text contains a NUL byte".into(),
        ));
    }
    let connection =
        Connection::new_session().map_err(|error| DesktopError::Dbus(error.to_string()))?;
    let (owner,): (String,) = connection.with_proxy("org.freedesktop.DBus","/org/freedesktop/DBus",NOTIFICATION_TIMEOUT)
        .method_call("org.freedesktop.DBus","GetNameOwner",("org.freedesktop.Notifications",))
        .map_err(|error| DesktopError::Dbus(error.to_string()))?;
    let proxy = connection.with_proxy(
        owner.clone(),
        "/org/freedesktop/Notifications",
        NOTIFICATION_TIMEOUT,
    );
    let hints: PropMap = std::collections::HashMap::new();
    let (id,): (u32,) = proxy
        .method_call(
            "org.freedesktop.Notifications",
            "Notify",
            (
                "OpenLess",
                replacement_id(previous,&owner),
                request.icon,
                request.summary,
                request.body,
                Vec::<String>::new(),
                hints,
                request.timeout_ms,
            ),
        )
        .map_err(|error| DesktopError::Dbus(error.to_string()))?;
    Ok(NotificationHandle { id,owner })
}

#[cfg(not(target_os = "linux"))]
pub fn notify_replacing(_request: Notification<'_>, _previous: Option<&NotificationHandle>) -> Result<NotificationHandle, DesktopError> {
    Err(DesktopError::InvalidInput(
        "desktop notifications are supported only on Linux".into(),
    ))
}

pub fn open_external(url: &str) -> Result<(), DesktopError> {
    validate_external_url(url)?;
    #[cfg(target_os = "linux")]
    if open_uri_via_portal(url).is_ok() {
        return Ok(());
    }
    open_external_with(url, &[("xdg-open", &[]), ("gio", &["open"])])
}

#[cfg(target_os = "linux")]
const PORTAL_TIMEOUT: Duration = Duration::from_secs(3);

/// Opens http/https URLs through the XDG Desktop Portal `OpenURI` interface so
/// the desktop environment picks the browser. Returns a diagnostic message when
/// the portal or session bus is unavailable, letting callers fall back to the
/// bounded launcher commands in `open_external_with`.
#[cfg(target_os = "linux")]
fn open_uri_via_portal(url: &str) -> Result<(), String> {
    use dbus::arg::{PropMap, Variant};
    let connection = dbus::blocking::SyncConnection::new_session()
        .map_err(|error| format!("session bus unavailable: {error}"))?;
    let dbus_proxy =
        connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", PORTAL_TIMEOUT);
    let (owner,): (String,) = dbus_proxy
        .method_call(
            "org.freedesktop.DBus",
            "GetNameOwner",
            ("org.freedesktop.portal.Desktop",),
        )
        .map_err(|error| format!("desktop portal unavailable: {error}"))?;
    let mut options: PropMap = PropMap::new();
    if let Some(token) = crate::portal_context::activation() {
        options.insert("activation_token".into(), Variant(Box::new(token)));
    }
    let portal =
        connection.with_proxy(owner.as_str(), "/org/freedesktop/portal/desktop", PORTAL_TIMEOUT);
    let _: (dbus::Path<'static>,) = portal
        .method_call(
            "org.freedesktop.portal.OpenURI",
            "OpenURI",
            (crate::portal_context::parent().as_str(), url, options),
        )
        .map_err(|error| format!("portal OpenURI failed: {error}"))?;
    Ok(())
}

pub fn open_local_file(path: &Path) -> Result<(), DesktopError> {
    validate_local_path(path)?;
    let mut unavailable = Vec::new();
    for (program, prefix) in [("xdg-open", &[][..]), ("gio", &["open"][..])] {
        match Command::new(program)
            .args(prefix)
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                return Err(DesktopError::LauncherFailed {
                    program: program.into(),
                    status,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                unavailable.push(format!("{program}: {error}"));
            }
            Err(error) => return Err(io_error("launch local file handler", error)),
        }
    }
    Err(DesktopError::LauncherUnavailable(unavailable))
}

/// Absolute, existing, non-symlink regular file or real directory — exactly the
/// path shapes a desktop file manager may be asked to reveal or open.
fn validate_local_path(path: &Path) -> Result<(), DesktopError> {
    if !path.is_absolute() {
        return Err(DesktopError::InvalidInput(
            "local file path must be absolute".into(),
        ));
    }
    let metadata =
        fs::symlink_metadata(path).map_err(|error| io_error("inspect local file", error))?;
    if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return Err(DesktopError::InvalidInput(
            "local path must be a regular non-symlink file or directory".into(),
        ));
    }
    Ok(())
}

fn validate_external_url(url: &str) -> Result<(), DesktopError> {
    openless_core::validate_external_url(url).map_err(DesktopError::InvalidInput)
}

fn open_external_with(url: &str, launchers: &[(&str, &[&str])]) -> Result<(), DesktopError> {
    let activation=crate::activation::launch_token();
    let mut unavailable = Vec::new();
    for (program, prefix) in launchers {
        let mut command=Command::new(program);
        if let Some(token)=&activation{command.env("XDG_ACTIVATION_TOKEN",token);}
        match command
            .args(*prefix)
            .arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                return Err(DesktopError::LauncherFailed {
                    program: (*program).into(),
                    status,
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                unavailable.push(format!("{program}: {error}"));
            }
            Err(error) => return Err(io_error("start desktop URL launcher", error)),
        }
    }
    Err(DesktopError::LauncherUnavailable(unavailable))
}

pub fn validate_save_path(path: &Path) -> Result<PathBuf, DesktopError> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(DesktopError::InvalidInput(
            "save destination must be an absolute file path".into(),
        ));
    }
    let parent = path.parent().ok_or_else(|| {
        DesktopError::InvalidInput("save destination has no parent directory".into())
    })?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|error| io_error("resolve save destination directory", error))?;
    if !canonical_parent.is_dir() {
        return Err(DesktopError::InvalidInput(
            "save destination parent is not a directory".into(),
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(DesktopError::InvalidInput(
            "refusing to overwrite a symlink".into(),
        )),
        Ok(metadata) if !metadata.is_file() => Err(DesktopError::InvalidInput(
            "save destination exists but is not a regular file".into(),
        )),
        Ok(_) => Ok(canonical_parent.join(path.file_name().expect("checked above"))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(canonical_parent.join(path.file_name().expect("checked above")))
        }
        Err(error) => Err(io_error("inspect save destination", error)),
    }
}

pub fn atomic_save(path: &Path, bytes: &[u8]) -> Result<PathBuf, DesktopError> {
    let validated = validate_save_path(path)?;
    atomic_write(&validated, bytes, Some(0o600))?;
    Ok(validated)
}

fn atomic_write(path: &Path, bytes: &[u8], unix_mode: Option<u32>) -> Result<(), DesktopError> {
    let parent = path.parent().ok_or_else(|| {
        DesktopError::InvalidInput("atomic-write destination has no parent".into())
    })?;
    fs::create_dir_all(parent).map_err(|error| io_error("create destination directory", error))?;
    let file_name = path.file_name().ok_or_else(|| {
        DesktopError::InvalidInput("atomic-write destination has no filename".into())
    })?;
    let temp = parent.join(format!(
        ".{}.tmp-{}",
        file_name.to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| io_error("create temporary file", error))?;
        #[cfg(unix)]
        if let Some(mode) = unix_mode {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|error| io_error("set temporary file permissions", error))?;
        }
        file.write_all(bytes)
            .map_err(|error| io_error("write temporary file", error))?;
        file.sync_all()
            .map_err(|error| io_error("sync temporary file", error))?;
        fs::rename(&temp, path).map_err(|error| io_error("replace destination", error))?;
        sync_parent(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn sync_parent(path: &Path) -> Result<(), DesktopError> {
    let parent = path
        .parent()
        .ok_or_else(|| DesktopError::InvalidInput("destination has no parent directory".into()))?;
    File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| io_error("sync destination directory", error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "openless-desktop-{name}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn autostart_is_atomic_and_round_trips() {
        let root = temp_dir("autostart");
        let entry = root.join("config/autostart/openless.desktop");
        let manager =
            AutostartManager::new(entry.clone(), PathBuf::from("/opt/Open Less/openless")).unwrap();
        assert!(!manager.is_enabled().unwrap());
        manager.set_enabled(true).unwrap();
        assert!(manager.is_enabled().unwrap());
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains("Exec=\"/opt/Open Less/openless\" --minimized"));
        assert!(text.contains("TryExec=/opt/Open Less/openless"));
        assert_eq!(text.matches("[Desktop Entry]").count(), 1);
        manager.set_enabled(false).unwrap();
        assert!(!manager.is_enabled().unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn desktop_entry_escapes_field_codes_but_keeps_tryexec_raw() {
        let entry = desktop_entry(Path::new("/opt/50% off/openless"), true).unwrap();
        assert!(
            entry.contains("Exec=\"/opt/50%% off/openless\" --minimized"),
            "field codes must be doubled in Exec: {entry}"
        );
        assert!(entry.contains("TryExec=/opt/50% off/openless"), "{entry}");
        assert!(!entry.contains("TryExec=/opt/50%%"), "{entry}");
    }

    #[test]
    fn autostart_config_home_ignores_empty_or_relative_xdg_and_fails_closed_without_absolute_home() {
        use std::ffi::OsStr;
        assert_eq!(
            autostart_config_home(Some(OsStr::new("/xdg/config")), Some(OsStr::new("/home/u"))).unwrap(),
            PathBuf::from("/xdg/config")
        );
        for xdg in [None, Some(OsStr::new("")), Some(OsStr::new("relative/config"))] {
            assert_eq!(
                autostart_config_home(xdg, Some(OsStr::new("/home/u"))).unwrap(),
                PathBuf::from("/home/u/.config")
            );
        }
        for (xdg, home) in [
            (None, None),
            (None, Some(OsStr::new(""))),
            (None, Some(OsStr::new("relative/home"))),
            (Some(OsStr::new("relative/config")), Some(OsStr::new("relative/home"))),
        ] {
            assert!(autostart_config_home(xdg, home).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn autostart_refuses_to_replace_or_remove_symlinks() {
        use std::os::unix::fs::symlink;
        let root = temp_dir("autostart-symlink");
        let target = root.join("target");
        fs::write(&target, b"keep").unwrap();
        let entry = root.join("openless.desktop");
        symlink(&target, &entry).unwrap();
        let manager = AutostartManager::new(entry, PathBuf::from("/usr/bin/openless")).unwrap();
        assert!(manager.set_enabled(false).is_err());
        assert!(manager.set_enabled(true).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn save_path_is_canonical_and_atomic() {
        let root = temp_dir("save");
        let nested = root.join("nested");
        fs::create_dir(&nested).unwrap();
        let destination = nested.join("export.json");
        let saved = atomic_save(&destination, b"first").unwrap();
        assert!(saved.is_absolute());
        assert_eq!(fs::read(&destination).unwrap(), b"first");
        atomic_save(&destination, b"second").unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"second");
        assert_eq!(fs::read_dir(&nested).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unsafe_save_and_url_inputs_are_rejected() {
        assert!(validate_save_path(Path::new("relative.txt")).is_err());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("https://example.test/\nattack").is_err());
        assert!(validate_external_url("https://example.test/path").is_ok());
        assert!(validate_external_url("http://").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(open_external("file:///etc/passwd").is_err());
        assert!(open_external("https://example.test/\nattack").is_err());
    }

    #[test]
    fn local_paths_accept_files_and_directories_but_not_symlinks_or_missing_paths() {
        let root = temp_dir("local-path");
        let directory = root.join("models");
        fs::create_dir(&directory).unwrap();
        let file = root.join("model.bin");
        fs::write(&file, b"x").unwrap();
        assert!(validate_local_path(Path::new("relative/model.bin")).is_err());
        assert!(validate_local_path(&root.join("missing.bin")).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = root.join("link.bin");
            symlink(&file, &link).unwrap();
            assert!(validate_local_path(&link).is_err());
        }
        assert!(validate_local_path(&file).is_ok());
        assert!(validate_local_path(&directory).is_ok());
        fs::remove_dir_all(root).unwrap();
    }
}
