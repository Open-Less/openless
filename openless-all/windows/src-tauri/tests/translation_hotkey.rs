//! Production native keyboard dispatch and pure gesture tests, without Tauri/model runtimes.
#![allow(dead_code)]
#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;
mod types {
    pub use openless_core::shared_types::{
        HotkeyAdapterKind, HotkeyBinding, HotkeyCapability, HotkeyInstallError, HotkeyMode,
        HotkeyTrigger, ShortcutBinding,
    };
}
mod shortcut_binding {
    pub use openless_core::{is_side_specific_modifier_tag, normalize_side_modifier_tag};
    pub fn parse_primary(primary: &str) -> Result<(), openless_core::ShortcutBindingError> {
        openless_core::validate_shortcut_binding(
            &crate::types::ShortcutBinding {
                primary: primary.into(),
                modifiers: vec![],
            },
            &crate::host_profiles::HostProfiles::windows(),
        )
    }
}
mod selection {
    // Selection capture is unrelated to keyboard classification in this test harness.
    pub fn prefetch_selection_workspace_capture() {}
}
// Dispatch unclaimed edges down the production keyboard hook's stock route.
mod ask_window {
    pub mod hotkey {
        pub enum Disposition { Stock, Pass, Consume }
        pub fn keyboard_edge(_: u16, _: bool, _: bool, _: bool) -> Disposition { Disposition::Stock }
    }
}
// The harness links production hotkey code; mirror its host profile here.
mod build_identity {
    pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
        crate::host_profiles::HostProfiles::windows()
    }
}
#[path = "../src/combo_events.rs"]
mod combo_hotkey;
#[path = "../src/hotkey.rs"]
mod hotkey;
#[path = "../src/side_aware_combo.rs"]
mod side_aware_combo;
use openless_tauri_shared::capsule::capsule_style_menu;
