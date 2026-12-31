#![cfg(target_os = "macos")]

//! macOS primitives linked by the desktop composition root.

pub mod ax;
pub mod event_tap;
pub mod microphone_mode;
pub mod permissions;
pub mod workspace;
pub mod shortcuts;
