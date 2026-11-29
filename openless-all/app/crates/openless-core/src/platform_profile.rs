//! Host-supplied capabilities, preference defaults and keyboard conventions.
use crate::shared_types::{HotkeyBinding, HotkeyCapability, PlatformCapabilities, ShortcutBinding};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct PlatformProfile {
    pub capabilities: PlatformCapabilities,
    pub hotkeys: HotkeyPlatformProfile,
    pub activity_apps_file: String,
    pub front_app_label_has_bundle_id: bool,
    pub local_asr_storage_namespace: String,
    pub preference_defaults: BTreeMap<String, serde_json::Value>,
}

impl Default for PlatformProfile {
    fn default() -> Self {
        Self {
            capabilities: Default::default(), hotkeys: Default::default(),
            activity_apps_file: "activity-apps.json".into(), front_app_label_has_bundle_id: false,
            local_asr_storage_namespace: "OpenLess".into(), preference_defaults: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct HotkeyPlatformProfile {
    pub capability: HotkeyCapability,
    pub default_dictation: HotkeyBinding,
    pub default_qa: Option<ShortcutBinding>,
    pub default_selection_polish: Option<ShortcutBinding>,
    pub default_skip_auto_style: ShortcutBinding,
    pub default_app_shortcut_modifiers: Vec<String>,
    pub sync_qa_hotkey: bool,
    pub fn_tap_needs_grace: bool,
    pub modifier_display_cmd: String,
    pub modifier_display_alt: String,
}

impl Default for HotkeyPlatformProfile {
    fn default() -> Self {
        Self {
            capability: Default::default(), default_dictation: Default::default(), default_qa: None,
            default_selection_polish: None,
            default_skip_auto_style: crate::shared_types::default_skip_auto_style_hotkey(),
            default_app_shortcut_modifiers: vec!["ctrl".into(), "shift".into()], sync_qa_hotkey: false,
            fn_tap_needs_grace: true, modifier_display_cmd: "Super".into(), modifier_display_alt: "Alt".into(),
        }
    }
}

pub trait ShortcutPlatformRules: Send + Sync {
    fn normalize_modifier_tag(&self, tag: &str) -> String { tag.trim().to_ascii_lowercase() }
    fn canonical_modifier_name(&self, tag: &str) -> String {
        match tag {
            "ctrl" | "control" => "Control", "alt" | "option" | "opt" => "Alt", "shift" => "Shift",
            "cmd" | "command" | "super" | "meta" | "win" => "Super", other => other,
        }.into()
    }
    fn allow_special_primary(&self, _binding: &ShortcutBinding) -> bool { false }
    fn validate_skip_auto_style(&self, _binding: &ShortcutBinding) -> Result<(), String> { Ok(()) }
    fn display_modifier(&self, tag: &str) -> &'static str {
        match tag { "cmd" | "super" => "Super", "ctrl" => "Ctrl", "alt" => "Alt", "shift" => "Shift", _ => "" }
    }
}

#[derive(Default, Debug)]
pub struct DefaultShortcutPlatformRules;
impl ShortcutPlatformRules for DefaultShortcutPlatformRules {}
