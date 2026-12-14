// Prevents additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    openless_tauri_shared::build_identity::initialize(option_env!("OPENLESS_BUILD_ID"));
    openless_windows_lib::run();
}
