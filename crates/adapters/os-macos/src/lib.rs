//! macOS bindings. Construct one document and input source for the host lifetime.
pub const BUNDLE_ID: &str = "com.openless.app";
#[cfg(target_os = "macos")]
pub mod audio;
#[cfg(target_os = "macos")]
mod system;
use openless_lifecycle_contract::{Directory, DirectoryLayout, PlatformError};
use openless_os_common::Locations;
pub use openless_os_common::{Attachments, Document, Instance, Keychain, SystemClock};
use openless_values::{BoxFuture, LocationId};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
pub use system::*;

pub struct Directories(Locations, PathBuf);
impl Directories {
    pub fn under(home: &Path) -> Self {
        let folder = |name: &str| home.join("Library").join(name).join(BUNDLE_ID);
        Self(
            Locations {
                data: folder("Application Support"),
                cache: folder("Caches"),
                logs: folder("Logs"),
                preferences: folder("Preferences"),
            },
            home.join(".openless/credentials.json"),
        )
    }
    pub fn legacy_credentials(&self) -> &Path {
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
#[cfg(target_os = "macos")]
mod editor;
#[cfg(target_os = "macos")]
pub use editor::*;
#[cfg(target_os = "macos")]
mod shell;
#[cfg(target_os = "macos")]
pub use shell::*;
#[cfg(target_os = "macos")]
mod history_preview;
#[cfg(target_os = "macos")]
pub use history_preview::history_heic_preview;
#[cfg(target_os = "macos")]
mod desktop;
#[cfg(target_os = "macos")]
pub use desktop::*;
#[cfg(target_os = "macos")]
mod displays;
#[cfg(target_os = "macos")]
pub use displays::Displays;
#[cfg(target_os = "macos")]
mod capture;
#[cfg(target_os = "macos")]
pub use capture::*;
pub use openless_os_common::{Shell, UiEffect, UiRequest, notification_text, tray_status};
#[cfg(target_os = "macos")]
mod updates;
#[cfg(target_os = "macos")]
pub use updates::{UPDATE_TARGET, install_update};
#[cfg(target_os = "macos")]
mod materials;
