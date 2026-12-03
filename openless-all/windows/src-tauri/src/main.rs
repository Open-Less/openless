// Prevents additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    openless_tauri_shared::build_identity::initialize(option_env!("OPENLESS_BUILD_ID"));
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--platform-change-e2e")) {
        return;
    }
    openless_windows_lib::run();
}
