//! Shared host profile assembly used by Core's in-crate compatibility tests.

use openless_core::shared_types::{
    HotkeyAdapterKind, HotkeyCapability, HotkeyTrigger, ShortcutBinding,
};
use openless_core::{HotkeyPlatformProfile, PlatformCapabilities, PlatformProfile};
use std::sync::Arc;

#[path = "../../openless-platform-profile/src/android.rs"]
mod android;
#[path = "../../openless-platform-profile/src/harmony.rs"]
mod harmony;
#[path = "../../openless-platform-profile/src/ios.rs"]
mod ios;
#[path = "../../openless-platform-profile/src/linux.rs"]
mod linux;
#[path = "../../openless-platform-profile/src/linux_catalog.rs"]
pub mod linux_catalog;
#[path = "../../openless-platform-profile/src/macos.rs"]
mod macos;
#[path = "../../openless-platform-profile/src/windows.rs"]
mod windows;
#[path = "../../openless-platform-profile/src/platform_policy.rs"]
pub mod platform_policy;

include!("../../openless-platform-profile/src/assembly.rs");
