//! Freedesktop integration. Ignore relative XDG overrides, including empty values.
#[cfg(target_os = "linux")]
pub mod audio;
use openless_lifecycle_contract::*;
use openless_os_common::Locations;
pub use openless_os_common::{Attachments, Document, Instance, Keychain, SystemClock};
use openless_values::{BoxFuture, LocationId};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub struct Directories {
    app: Locations,
    config: PathBuf,
}
impl Directories {
    pub fn under(home: &Path, get: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let root = |key, fallback| {
            get(key)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
        };
        let config = root("XDG_CONFIG_HOME", ".config");
        let mut app = Locations {
            preferences: config.join("openless"),
            data: root("XDG_DATA_HOME", ".local/share").join("openless"),
            cache: root("XDG_CACHE_HOME", ".cache").join("openless"),
            logs: root("XDG_STATE_HOME", ".local/state").join("openless"),
        };
        // XDG base directories may coincide. Cache cleanup must leave user data intact.
        if [&app.data, &app.preferences, &app.logs]
            .iter()
            .any(|path| path.starts_with(&app.cache))
        {
            app.cache.push("Cache");
        }
        Self { app, config }
    }
    pub fn current() -> Result<Self, PlatformError> {
        let home = std::env::home_dir()
            .filter(|p| p.is_absolute())
            .ok_or(PlatformError::Unavailable)?;
        Ok(Self::under(&home, |key| {
            std::env::var_os(key).map(PathBuf::from)
        }))
    }
    pub fn resolve(&self, id: LocationId) -> Option<&Path> {
        self.app.resolve(id)
    }
}
impl DirectoryLayout for Directories {
    fn locate(&self, dir: Directory) -> BoxFuture<'_, Result<LocationId, PlatformError>> {
        self.app.locate(dir)
    }
}

pub struct Autostart {
    entry: PathBuf,
    contents: String,
}
impl Autostart {
    pub fn new(dirs: &Directories, exe: &Path) -> Result<Self, PlatformError> {
        let name = exe
            .to_str()
            .filter(|s| exe.is_absolute() && !s.contains(char::is_control))
            .ok_or(PlatformError::Unsupported)?;
        // Desktop files unescape twice, first as a string and then as an Exec line.
        let mut escaped = String::new();
        for ch in name.chars() {
            match ch {
                '%' => escaped.push('%'),
                '\\' => escaped.push_str(r"\\\"),
                '"' | '$' | '`' => escaped.push_str(r"\\"),
                _ => {}
            }
            escaped.push(ch);
        }
        let contents = format!(
            "[Desktop Entry]\nType=Application\nName=OpenLess\nIcon=openless\nExec=\"{escaped}\"\nTerminal=false\n"
        );
        Ok(Self {
            entry: dirs.config.join("autostart/openless.desktop"),
            contents,
        })
    }
    fn inspect(&self) -> Result<RegistrationStatus, PlatformError> {
        match fs::symlink_metadata(&self.entry) {
            Ok(meta)
                if meta.is_file()
                    && meta.len() < 65536
                    && fs::read_to_string(&self.entry).is_ok_and(|text| text == self.contents) =>
            {
                Ok(RegistrationStatus::Enabled)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(RegistrationStatus::Disabled)
            }
            _ => Err(PlatformError::PermissionDenied),
        }
    }
}
impl StartupRegistration for Autostart {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        Box::pin(async { self.inspect() })
    }
    fn set_enabled(&self, on: bool) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        Box::pin(async move {
            let status = self.inspect()?;
            if on != (status == RegistrationStatus::Enabled) {
                if on {
                    let dir = self.entry.parent().unwrap();
                    fs::create_dir_all(dir).map_err(|_| PlatformError::Unavailable)?;
                    let mut stage = tempfile::NamedTempFile::new_in(dir)
                        .map_err(|_| PlatformError::Unavailable)?;
                    stage
                        .write_all(self.contents.as_bytes())
                        .map_err(|_| PlatformError::Unavailable)?;
                    stage
                        .persist_noclobber(&self.entry)
                        .map_err(|_| PlatformError::PermissionDenied)?;
                } else {
                    fs::remove_file(&self.entry).map_err(|_| PlatformError::PermissionDenied)?;
                }
            }
            self.inspect()
        })
    }
}
#[cfg(target_os = "linux")]
mod native;
#[cfg(target_os = "linux")]
pub use native::*;
