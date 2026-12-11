//! Windows remote input server shim delegating to `openless_desktop_tauri::remote_server`.
#![allow(unused_imports)]

use std::path::Path;

pub(crate) mod pin_persistence;

pub use openless_desktop_tauri::remote_server::*;

pub(crate) struct PlatformPinPersistence;

impl openless_desktop_tauri::hooks::PinPersistence for PlatformPinPersistence {
    fn load_or_create_pin_at_path(
        &self,
        path: &Path,
        generate_pin: fn() -> String,
    ) -> std::io::Result<String> {
        pin_persistence::load_or_create_pin_at_path(path, generate_pin)
    }

    fn persist_pin_atomically(&self, path: &Path, pin: &str) -> std::io::Result<()> {
        pin_persistence::persist_pin_atomically(path, pin)
    }
}
