//! Shared Tauri IPC commands and command state types.
//!
//! Host crates (`openless-macos` / `openless-windows`) glob-reexport submodules
//! (`pub use openless_desktop_tauri::commands::channels::*;` etc.) so both the
//! `pub` command functions and their generated `__cmd__*` macros remain
//! available under `commands::<name>` for `tauri::generate_handler!`.

use std::sync::Arc;

use parking_lot::Mutex;
use tauri::State;

pub use serde::Serialize;
pub use tauri::{AppHandle, Emitter, Window};

pub use openless_core::shared_types::{PolishMode, StylePack, UserPreferences};
pub use openless_tauri_shared::recorder::{AudioConsumer, Recorder};

pub mod channels;
pub mod cloud_sync;
pub mod cloud_sync_e2ee;
pub mod experimental_asr;
pub mod foundry_asr;
pub mod github_oauth;
pub mod local_asr;
pub mod marketplace;
pub mod providers;
pub mod remote_input;
#[cfg(debug_assertions)]
pub mod selection_polish;
pub mod sherpa_asr;
pub mod siwc;
pub mod voice_edit;

pub use channels::*;
pub use cloud_sync::*;
pub use cloud_sync_e2ee::*;
pub use experimental_asr::*;
pub use foundry_asr::*;
pub use github_oauth::*;
pub use local_asr::*;
pub use marketplace::*;
pub use providers::*;
pub use remote_input::*;
#[cfg(debug_assertions)]
pub use selection_polish::*;
#[allow(unused_imports)]
pub use sherpa_asr::*;
pub use siwc::*;
pub use voice_edit::*;

pub type CoreState<'a> = State<'a, Arc<openless_core::OpenLessBackend>>;
pub type CoordinatorOpsState<'a> = State<'a, Arc<dyn crate::hooks::DesktopCoordinatorOps>>;

pub struct MicrophoneMonitorState {
    pub operation: Mutex<()>,
    pub recorder: Mutex<Option<Recorder>>,
}

impl MicrophoneMonitorState {
    pub fn new(recorder: Option<Recorder>) -> Self {
        Self {
            operation: Mutex::new(()),
            recorder: Mutex::new(recorder),
        }
    }
}

pub type TrayMicrophoneMenuState = Mutex<Vec<TrayMicrophoneMenuItem>>;

pub struct TrayMicrophoneMenuItem {
    pub id: String,
    pub device_name: String,
    pub item: tauri::menu::CheckMenuItem<tauri::Wry>,
}

pub fn sync_tray_microphone_selection(items: &[TrayMicrophoneMenuItem], device_name: &str) {
    for item in items {
        let _ = item.item.set_checked(item.device_name == device_name);
    }
}

pub struct LevelProbeConsumer;

impl AudioConsumer for LevelProbeConsumer {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

pub fn ensure_main_window(window: &Window) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("credential access is only allowed from the main window".to_string())
    }
}

/// UUID-v4 literal validation: 36 chars + 4 `-` separators (8-4-4-4-12) +
/// ASCII hex only.
pub fn is_valid_session_id(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        let is_dash_position = matches!(i, 8 | 13 | 18 | 23);
        if is_dash_position {
            if *b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Local style pack id whitelist: `[A-Za-z0-9._-]`, length 1..=128.
pub fn is_valid_local_pack_id(s: &str) -> bool {
    if s.is_empty() || s.len() > 128 {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

pub fn open_path_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    crate::hooks::hooks().open_path_in_file_manager(path)
}
