//! The production Win32 clipboard setter and ownership receipt check on Windows runners.
#![cfg(target_os = "windows")]

#[path = "../../src/insertion"]
mod insertion {
    #[allow(dead_code)]
    pub mod owned_clipboard;
}
