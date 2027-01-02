//! Windows desktop adapters.
#[cfg(target_os = "windows")]
pub mod audio;
use openless_lifecycle_contract::*;
use openless_os_common::Locations;
pub use openless_os_common::{Attachments, Document, Instance, Keychain, SystemClock};
use openless_values::{BoxFuture, LocationId};
use std::path::Path;

pub struct Directories(Locations, std::path::PathBuf);
impl Directories {
    pub fn under(local: &Path, roaming: &Path) -> Self {
        let local = local.join("OpenLess");
        Self(
            Locations {
                data: local.join("Data"),
                cache: local.join("Cache"),
                logs: local.join("Logs"),
                preferences: roaming.join("com.openless.app"),
            },
            roaming.join("OpenLess"),
        )
    }
    pub fn legacy(&self) -> &Path {
        &self.1
    }
    pub fn resolve(&self, id: LocationId) -> Option<&Path> {
        self.0.resolve(id)
    }
}
impl DirectoryLayout for Directories {
    fn locate(&self, dir: Directory) -> BoxFuture<'_, Result<LocationId, PlatformError>> {
        self.0.locate(dir)
    }
}
pub struct RunEntry(String);
impl RunEntry {
    pub fn new(path: &str) -> Result<Self, PlatformError> {
        let bytes = path.as_bytes();
        if !(bytes.len() > 3
            && bytes[0].is_ascii_alphabetic()
            && &bytes[1..3] == b":\\"
            && path.to_lowercase().ends_with(".exe"))
            || path.contains(['"', '\0', '\n', '\r'])
        {
            return Err(PlatformError::Unsupported);
        }
        let value = format!("\"{path}\"");
        if value.encode_utf16().count() > 260 {
            return Err(PlatformError::Unsupported);
        }
        Ok(Self(value))
    }
    pub fn command(&self) -> &str {
        &self.0
    }
    pub fn matches(&self, command: &str) -> bool {
        self.0.eq_ignore_ascii_case(command)
    }
}
#[cfg(target_os = "windows")]
mod native;
#[cfg(target_os = "windows")]
pub use native::*;

#[cfg(any(test, target_os = "windows"))]
mod registry;
