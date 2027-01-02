//! Desktop window loop and host-side capabilities shared by the native shells.
//! Windows and Linux share the facade, renderer, input, editor, audio, tray and IPC.
//! Native GUI acceptance, file dialogs, tutorial playback, interactive shortcut
//! capture and signed installation remain pending on their respective hosts.
//! Windows still needs UI Automation and TSF coverage beyond Win32 edit controls.
//! Linux needs Wayland portal integration for compositor-authorized global shortcuts
//! and input outside the current Fcitx integration.
#![forbid(unsafe_code)]
mod effects;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "windows/mod.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod platform;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod portable;
mod profile;
mod resources;
mod runtime;

use openless_adapter_storage::ApprovedDirectories;
use openless_desktop_services::{Actions, Diagnostics};
use openless_facade::*;
use openless_lifecycle_contract::*;
use openless_os_common::{Attachments, UiRequest};
pub use openless_os_common::{Capture, Shell, UiEffect};
use platform as os;
pub use platform::{
    DeviceClock, Editor, PLATFORM, UPDATE_TARGET, report_startup_failure, shell, startup,
};
pub use profile::Profile;
pub use resources::{SyncDisclosure, catalog, defaults, sync_disclosure};
pub use runtime::{Instance, run};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, &'static str>;

pub struct Host {
    pub directories: Arc<ApprovedDirectories>,
    pub isolated: bool,
    pub attachments: Arc<Attachments>,
    pub actions: Arc<Actions>,
    pub grant_model: Box<dyn Fn(LocationId, PathBuf) -> Result<()> + Send + Sync>,
    pub diagnostics: Arc<Diagnostics>,
}

pub struct Connected {
    pub core: Arc<dyn CoreFacade>,
    pub host: Host,
    pub seed: u64,
}
