//! Platform profiles used by native entry points and compatibility checks.
#![allow(dead_code)]

use openless_core::shared_types::{
    HotkeyAdapterKind, HotkeyCapability, HotkeyTrigger, ShortcutBinding,
};
use openless_core::{HotkeyPlatformProfile, PlatformCapabilities, PlatformProfile};
use std::sync::Arc;

mod android;
mod harmony;
mod ios;
mod linux;
pub mod linux_catalog;
mod macos;
mod windows;
pub mod platform_policy;

include!("assembly.rs");
