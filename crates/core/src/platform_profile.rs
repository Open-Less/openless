//! Capabilities and policies supplied by the host before Core opens repositories.

use crate::app_catalog::AppCatalogEnricher;
use crate::shared_types::{
    HotkeyAdapterKind, HotkeyCapability, HotkeyTrigger, PlatformCapabilities, ShortcutBinding,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopPlatform {
    MacOs,
    Windows,
    Linux,
}

pub trait ShortcutPlatformRules: Send + Sync + std::fmt::Debug {
    fn cmd_maps_to_ctrl(&self) -> bool;
    fn symbol_implies_shift(&self) -> bool {
        false
    }
    /// Whether the host accepts an additional opaque trigger identifier.
    /// Legacy wire identifiers are interpreted by the host, not by Core.
    fn supports_trigger(&self, trigger: &str) -> bool;
    fn rejects_single_modifier_skip_auto_style(&self) -> bool;
    /// Physical key code that legacy `HotkeyTrigger::Fn` resolves to for both
    /// `effective_codes` and physical conflict equivalence.
    fn legacy_fn_key_code(&self) -> &'static str;
    fn cmd_display_label(&self) -> &'static str;
    fn alt_display_label(&self) -> &'static str;
    fn app_shortcut_modifiers(&self) -> Vec<String>;
}

/// Context-free wire defaults, not a native platform implementation.
#[derive(Debug)]
struct PortableShortcutRules;
impl ShortcutPlatformRules for PortableShortcutRules {
    fn cmd_maps_to_ctrl(&self) -> bool {
        false
    }
    fn supports_trigger(&self, _trigger: &str) -> bool {
        false
    }
    fn rejects_single_modifier_skip_auto_style(&self) -> bool {
        false
    }
    fn legacy_fn_key_code(&self) -> &'static str {
        "Fn"
    }
    fn cmd_display_label(&self) -> &'static str {
        "Super"
    }
    fn alt_display_label(&self) -> &'static str {
        "Alt"
    }
    fn app_shortcut_modifiers(&self) -> Vec<String> {
        vec!["ctrl".into(), "shift".into()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyPlatformProfile {
    pub capability: HotkeyCapability,
    pub default_legacy_trigger: HotkeyTrigger,
    pub default_selection_polish_hotkey: Option<ShortcutBinding>,
    pub default_skip_auto_style_hotkey: ShortcutBinding,
    /// A saved binding can outlive the host surface that handled it.
    pub supports_qa_hotkey: bool,
    pub supports_less_computer_hotkeys: bool,
    pub fn_auto_toggle_uses_native_release_arbitration: bool,
    pub fn_tap_needs_grace: bool,
    pub migrate_legacy_default_right_control_on_empty_selection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreferenceExtensionSpec {
    pub key: String,
    pub editable: bool,
    pub syncable: bool,
}
impl PreferenceExtensionSpec {
    pub(crate) fn permits_sync(&self) -> bool {
        self.editable
            && self.syncable
            && !crate::local_documents::registry::excluded_extension_key(&self.key)
    }
}

#[derive(Clone, Debug)]
pub struct PlatformProfile {
    pub capabilities: PlatformCapabilities,
    /// The host can run Sherpa for automatic cloud ASR fallback.
    pub supports_sherpa_fallback: bool,
    /// Ordinary dictation can bind to the active editor at delivery time.
    pub supports_current_cursor_insertion: bool,
    pub default_asr_provider: String,
    pub activity_apps_file: String,
    pub front_app_label_has_bundle_id: bool,
    /// Applied to snapshots only; remote cache bytes remain authoritative and unchanged.
    pub app_catalog_enricher: Option<Arc<dyn AppCatalogEnricher>>,
    pub local_asr_storage_namespace: String,
    pub deprecated_preference_keys: Vec<String>,
    pub preference_extensions: Vec<PreferenceExtensionSpec>,
    pub hotkeys: HotkeyPlatformProfile,
    pub shortcut_rules: Arc<dyn ShortcutPlatformRules>,
}

impl PlatformProfile {
    pub fn with_capabilities(mut self, capabilities: PlatformCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Invalid or ambiguous declarations grant no visibility, edit or sync rights.
    pub fn with_preference_extensions(mut self, extensions: Vec<PreferenceExtensionSpec>) -> Self {
        self.preference_extensions = extensions;
        self.preference_extensions = self.declared_extensions().cloned().collect();
        self
    }

    pub(crate) fn declared_extensions(&self) -> impl Iterator<Item = &PreferenceExtensionSpec> {
        self.preference_extensions
            .iter()
            .filter(|spec| self.preference_extension(&spec.key).is_some())
    }

    pub(crate) fn preference_extension(&self, key: &str) -> Option<&PreferenceExtensionSpec> {
        let mut matches = self
            .preference_extensions
            .iter()
            .filter(|spec| spec.key == key);
        let spec = matches.next()?;
        (matches.next().is_none()
            && !key.trim().is_empty()
            && !key.contains('~')
            && crate::local_documents::identifier(key).is_ok()
            && !self.deprecated_preference_keys.iter().any(|old| old == key)
            && !crate::compat_v1_wire::is_preference_alias(key)
            && !crate::compat_v1_wire::is_retired_preference_key(key)
            && crate::local_documents::registry::preference_field(key).is_none())
        .then_some(spec)
    }

    /// Platform-independent defaults for context-free wire DTOs and data-only tools.
    /// Hosts must inject their own profile when opening repositories or decoding configuration.
    /// These historical wire defaults deliberately remain stable.
    pub fn portable() -> Self {
        Self {
            capabilities: PlatformCapabilities::default(),
            supports_sherpa_fallback: false,
            supports_current_cursor_insertion: false,
            default_asr_provider: "volcengine".into(),
            activity_apps_file: "activity-apps.json".into(),
            front_app_label_has_bundle_id: false,
            app_catalog_enricher: None,
            local_asr_storage_namespace: "OpenLess".into(),
            deprecated_preference_keys: Vec::new(),
            preference_extensions: Vec::new(),
            hotkeys: HotkeyPlatformProfile {
                capability: HotkeyCapability {
                    adapter: HotkeyAdapterKind::Unavailable,
                    available_triggers: Vec::new(),
                    requires_accessibility_permission: false,
                    supports_modifier_only_trigger: false,
                    supports_side_specific_modifiers: false,
                    explicit_fallback_available: false,
                    status_hint: None,
                },
                default_legacy_trigger: HotkeyTrigger::RightOption,
                default_selection_polish_hotkey: None,
                default_skip_auto_style_hotkey: ShortcutBinding {
                    primary: "LeftAlt".into(),
                    modifiers: Vec::new(),
                },
                supports_qa_hotkey: false,
                supports_less_computer_hotkeys: false,
                fn_auto_toggle_uses_native_release_arbitration: false,
                fn_tap_needs_grace: true,
                migrate_legacy_default_right_control_on_empty_selection: false,
            },
            shortcut_rules: Arc::new(PortableShortcutRules),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_names_cannot_be_declared_even_through_the_public_vector() {
        for key in ["dictationReferenceKey", "lowMemoryBackgroundEnabled"] {
            let spec = PreferenceExtensionSpec {
                key: key.into(),
                editable: true,
                syncable: true,
            };
            let mut profile =
                PlatformProfile::portable().with_preference_extensions(vec![spec.clone()]);
            assert!(profile.preference_extensions.is_empty());
            profile.preference_extensions.push(spec);
            assert!(profile.preference_extension(key).is_none());
            assert!(profile.declared_extensions().next().is_none());
        }
    }

    #[test]
    fn invalid_or_ambiguous_extension_declarations_grant_no_rights() {
        let extensions = [
            "",
            "   ",
            "a/b",
            "a~b",
            "\n",
            "..",
            "showCapsule",
            "windowsSendinputNewlineMode",
            "twice",
            "twice",
            "allowed",
        ]
        .map(|key| PreferenceExtensionSpec {
            key: key.into(),
            editable: true,
            syncable: true,
        });
        let profile = PlatformProfile::portable().with_preference_extensions(extensions.into());
        assert_eq!(profile.preference_extensions.len(), 1);
        assert_eq!(profile.preference_extensions[0].key, "allowed");
    }
}
