//! The production Win32 clipboard setter and ownership receipt check on Windows runners.
#![cfg(target_os = "windows")]
#[allow(dead_code)]
#[path = "../../src/insertion/owned_clipboard.rs"]
mod owned_clipboard;
