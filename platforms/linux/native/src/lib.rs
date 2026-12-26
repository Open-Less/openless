//! Low-level Linux primitives shared by the desktop and command line hosts.
#![cfg(target_os = "linux")]

pub mod audio_server;
pub mod process;
