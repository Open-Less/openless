//! Exercise the macOS side-aware key monitor with the host event types.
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
            &openless_core::PlatformProfile::macos(false),
        )
    }
}

use openless_macos_lib::hotkey;

use openless_macos_lib::combo_hotkey;

// The monitor only needs the host profile; the production module is crate-private.
mod build_identity {
    pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
        openless_core::PlatformProfile::macos(false)
    }
}

#[allow(dead_code)]
#[path = "../src/side_aware_combo.rs"]
mod side_aware_combo;
