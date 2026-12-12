//! Shared Tauri desktop runtime layer for OpenLess (`openless-macos` & `openless-windows`).
//!
//! All `#[tauri::command]` definitions live inside submodules (`commands::*` and
//! `qa_harness_server`), never at the crate root, so generated `#[macro_export]`
//! companions (`__cmd__*`) can be glob-reexported cleanly by platform host crates.

pub mod commands;
pub mod hooks;
pub mod native;
pub mod qa_adapter;
#[cfg(feature = "qa-harness")]
pub mod qa_harness_server;
pub mod remote_server;
pub mod tauri_events;
