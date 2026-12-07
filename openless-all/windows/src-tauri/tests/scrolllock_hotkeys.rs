//! Execute shared hotkey matching and Windows key normalization without Tauri's
//! native ASR DLLs. Windows additionally exercises its production VK mapper.

#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;

mod types {
    pub use openless_core::shared_types::{
        HotkeyAdapterKind, HotkeyBinding, HotkeyCapability, HotkeyInstallError, HotkeyTrigger,
        ShortcutBinding,
    };
}

mod shortcut_binding {
    pub use openless_core::{is_side_specific_modifier_tag, normalize_side_modifier_tag};

    // The monitor needs input validation only; the native parser has its own app tests.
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

#[allow(dead_code)]
#[path = "../src/hotkey_events.rs"]
mod hotkey;

#[allow(dead_code)]
#[path = "../src/combo_events.rs"]
mod combo_hotkey;

// The monitor only needs the host profile; the production module is crate-private.
mod build_identity {
    pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
        crate::host_profiles::HostProfiles::windows()
    }
}

#[allow(dead_code)]
#[path = "../src/side_aware_combo.rs"]
mod side_aware_combo;
