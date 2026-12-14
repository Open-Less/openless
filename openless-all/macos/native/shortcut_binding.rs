//! macOS shortcut binding policy wrapper over `openless_tauri_shared::shortcut_binding`.
#![allow(unused_imports)]

use crate::types::ShortcutBinding;
use global_hotkey::hotkey::HotKey;
pub use openless_tauri_shared::shortcut_binding::{
    binding_requires_mouse_hook, binding_requires_side_aware_hook, bindings_overlap,
    is_side_specific_modifier_tag, legacy_modifier_trigger, normalize_side_modifier_tag,
    parse_primary, reject_side_specific_non_dictation, ShortcutBindingError,
    ShortcutPlatformPolicy, SIDE_SPECIFIC_NON_DICTATION_MSG,
};

const POLICY: ShortcutPlatformPolicy =
    ShortcutPlatformPolicy::macos(crate::macos_dictation_key::PRIMARY);

pub fn validate_binding(binding: &ShortcutBinding) -> Result<(), ShortcutBindingError> {
    openless_tauri_shared::shortcut_binding::validate_binding_with(binding, POLICY)
}

pub fn parse_global_hotkey(binding: &ShortcutBinding) -> Result<HotKey, ShortcutBindingError> {
    openless_tauri_shared::shortcut_binding::parse_global_hotkey_with(binding, POLICY)
}
