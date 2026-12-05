//! Platform decisions supplied by the host before Core opens its repositories.

use std::sync::Arc;

use crate::shared_types::{
    HotkeyAdapterKind, HotkeyCapability, HotkeyTrigger, PlatformCapabilities, ShortcutBinding,
};

pub trait ShortcutPlatformRules: Send + Sync + std::fmt::Debug {
    fn cmd_maps_to_ctrl(&self) -> bool;
    fn supports_mac_dictation_key(&self) -> bool;
    fn rejects_single_modifier_skip_auto_style(&self) -> bool;
    fn legacy_fn_key_code(&self) -> &'static str;
    fn cmd_display_label(&self) -> &'static str;
    fn alt_display_label(&self) -> &'static str;
    fn app_shortcut_modifiers(&self) -> Vec<String>;
    fn supports_less_computer_hotkeys(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct WithoutLessComputerHotkeys(Arc<dyn ShortcutPlatformRules>);

impl ShortcutPlatformRules for WithoutLessComputerHotkeys {
    fn cmd_maps_to_ctrl(&self) -> bool {
        self.0.cmd_maps_to_ctrl()
    }

    fn supports_mac_dictation_key(&self) -> bool {
        self.0.supports_mac_dictation_key()
    }

    fn rejects_single_modifier_skip_auto_style(&self) -> bool {
        self.0.rejects_single_modifier_skip_auto_style()
    }

    fn legacy_fn_key_code(&self) -> &'static str {
        self.0.legacy_fn_key_code()
    }

    fn cmd_display_label(&self) -> &'static str {
        self.0.cmd_display_label()
    }

    fn alt_display_label(&self) -> &'static str {
        self.0.alt_display_label()
    }

    fn app_shortcut_modifiers(&self) -> Vec<String> {
        self.0.app_shortcut_modifiers()
    }

    fn supports_less_computer_hotkeys(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub enum BuiltinShortcutPlatformRules {
    Macos,
    Windows,
    Generic,
}

impl BuiltinShortcutPlatformRules {
    pub fn macos() -> Self {
        Self::Macos
    }
    pub fn windows() -> Self {
        Self::Windows
    }
    pub fn linux() -> Self {
        Self::Generic
    }
    pub fn mobile() -> Self {
        Self::Generic
    }
}

impl ShortcutPlatformRules for BuiltinShortcutPlatformRules {
    fn cmd_maps_to_ctrl(&self) -> bool {
        matches!(self, Self::Windows)
    }
    fn supports_mac_dictation_key(&self) -> bool {
        matches!(self, Self::Macos)
    }
    fn rejects_single_modifier_skip_auto_style(&self) -> bool {
        matches!(self, Self::Windows)
    }
    fn legacy_fn_key_code(&self) -> &'static str {
        if matches!(self, Self::Windows) {
            "ControlRight"
        } else {
            "Fn"
        }
    }
    fn cmd_display_label(&self) -> &'static str {
        match self {
            Self::Macos => "Cmd",
            Self::Windows => "Ctrl",
            Self::Generic => "Super",
        }
    }
    fn alt_display_label(&self) -> &'static str {
        if matches!(self, Self::Macos) {
            "Option"
        } else {
            "Alt"
        }
    }
    fn app_shortcut_modifiers(&self) -> Vec<String> {
        let primary = if matches!(self, Self::Macos) {
            "cmd"
        } else {
            "ctrl"
        };
        vec![primary.into(), "shift".into()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyPlatformProfile {
    pub capability: HotkeyCapability,
    pub default_legacy_trigger: HotkeyTrigger,
    pub default_selection_polish_hotkey: Option<ShortcutBinding>,
    pub default_skip_auto_style_hotkey: ShortcutBinding,
    pub supports_qa_hotkey: bool,
    pub fn_auto_toggle_uses_native_release_arbitration: bool,
    pub fn_tap_needs_grace: bool,
    pub migrate_legacy_default_right_control_on_empty_selection: bool,
}

impl HotkeyPlatformProfile {
    fn new(adapter: HotkeyAdapterKind) -> Self {
        use HotkeyAdapterKind::*;
        use HotkeyTrigger::*;
        let (available_triggers, hint) = match adapter {
            MacEventTap => (vec![RightOption, LeftOption, RightControl, LeftControl, RightCommand, LeftCommand, LeftShift, RightShift, Fn, Custom],
                "授权辅助功能后，通常需要完全退出并重新打开 OpenLess。"),
            WindowsLowLevel => (vec![RightControl, RightAlt, LeftControl, LeftShift, RightShift, MediaPlayPause, Custom],
                "默认建议使用“右Ctrl + 单击”；若更习惯按住说话，可在录音设置里切回“按住”。若无响应，可在权限页查看 hook 安装状态。"),
            Fcitx5 => (vec![RightAlt, RightControl, LeftControl, LeftCommand, LeftShift, RightShift, Custom],
                "Linux 使用 fcitx5 插件监听热键和提交文字。鼠标/侧别组合键需 evdev 读取 /dev/input/event*；若无权限请将用户加入 input 组（sudo usermod -aG input $USER）后重新登录。"),
            Unavailable => (Vec::new(), "移动端不支持全局热键；请使用应用内录音按钮或悬浮窗（需授权）。"),
        };
        let mac = adapter == MacEventTap;
        let windows = adapter == WindowsLowLevel;
        let single = |primary: &str| ShortcutBinding {
            primary: primary.into(),
            modifiers: Vec::new(),
        };
        Self {
            capability: HotkeyCapability {
                adapter,
                available_triggers,
                requires_accessibility_permission: mac,
                supports_modifier_only_trigger: adapter != Unavailable,
                supports_side_specific_modifiers: adapter != Unavailable,
                explicit_fallback_available: false,
                status_hint: Some(hint.into()),
            },
            default_legacy_trigger: match adapter {
                WindowsLowLevel => RightControl,
                MacEventTap => Fn,
                _ => RightOption,
            },
            default_selection_polish_hotkey: windows.then(|| single("RightAlt")),
            default_skip_auto_style_hotkey: match adapter {
                MacEventTap => single("LeftOption"),
                WindowsLowLevel => ShortcutBinding::unassigned(),
                _ => single("LeftAlt"),
            },
            supports_qa_hotkey: adapter == Fcitx5,
            fn_auto_toggle_uses_native_release_arbitration: mac,
            fn_tap_needs_grace: !mac,
            migrate_legacy_default_right_control_on_empty_selection: windows,
        }
    }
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
            && !crate::cloud_sync_e2ee_documents::registry::excluded_extension_key(&self.key)
    }
}

#[derive(Clone, Debug)]
pub struct PlatformProfile {
    pub capabilities: PlatformCapabilities,
    /// The host can run Sherpa for automatic cloud ASR fallback.
    pub supports_sherpa_fallback: bool,
    pub default_asr_provider: String,
    pub activity_apps_file: String,
    pub front_app_label_has_bundle_id: bool,
    pub enrich_linux_app_catalog: bool,
    pub local_asr_storage_namespace: String,
    pub deprecated_preference_keys: Vec<String>,
    pub preference_extensions: Vec<PreferenceExtensionSpec>,
    pub hotkeys: HotkeyPlatformProfile,
    pub shortcut_rules: Arc<dyn ShortcutPlatformRules>,
}

impl PlatformProfile {
    fn new(
        capabilities: PlatformCapabilities,
        adapter: HotkeyAdapterKind,
        rules: BuiltinShortcutPlatformRules,
    ) -> Self {
        Self {
            capabilities,
            supports_sherpa_fallback: false,
            default_asr_provider: "volcengine".into(),
            activity_apps_file: "activity-apps.json".into(),
            front_app_label_has_bundle_id: false,
            enrich_linux_app_catalog: false,
            local_asr_storage_namespace: "OpenLess".into(),
            deprecated_preference_keys: Vec::new(),
            preference_extensions: Vec::new(),
            hotkeys: HotkeyPlatformProfile::new(adapter),
            shortcut_rules: Arc::new(rules),
        }
    }

    fn desktop_capabilities() -> PlatformCapabilities {
        PlatformCapabilities {
            platform: "desktop".into(),
            supports_overlay: true,
            supports_desktop_hotkey: true,
            supports_tray: true,
            supports_auto_update: true,
            supports_voice_edit: true,
            ..PlatformCapabilities::default()
        }
    }

    pub fn macos(dev_build: bool) -> Self {
        let mut profile = Self::new(
            Self::desktop_capabilities(),
            HotkeyAdapterKind::MacEventTap,
            BuiltinShortcutPlatformRules::macos(),
        );
        profile.front_app_label_has_bundle_id = true;
        if dev_build {
            profile.local_asr_storage_namespace = "OpenLess Dev".into();
        }
        profile
    }

    pub fn windows() -> Self {
        let mut profile = Self::new(
            PlatformCapabilities {
                supports_ime_input: true,
                supports_local_asr: true,
                ..Self::desktop_capabilities()
            },
            HotkeyAdapterKind::WindowsLowLevel,
            BuiltinShortcutPlatformRules::windows(),
        );
        profile.default_asr_provider = crate::local_asr_catalog::FOUNDRY_PROVIDER_ID.into();
        profile.supports_sherpa_fallback = true;
        // Older Windows buckets contain document titles with no recoverable app identity.
        profile.activity_apps_file = "activity-apps-v2.json".into();
        profile.deprecated_preference_keys = vec![
            "windowsSendinputInsertionOnly".into(),
            "windowsSendinputNewlineMode".into(),
        ];
        profile
    }

    pub fn linux() -> Self {
        let mut profile = Self::new(
            Self::desktop_capabilities(),
            HotkeyAdapterKind::Fcitx5,
            BuiltinShortcutPlatformRules::linux(),
        );
        profile.enrich_linux_app_catalog = true;
        profile
    }

    pub fn android(supports_local_asr: bool) -> Self {
        let mut profile = Self::mobile(PlatformCapabilities {
            platform: "android".into(),
            supports_local_asr,
            supports_overlay: true,
            supports_in_app_dictation: true,
            supports_auto_update: true,
            supports_voice_edit: true,
            ..PlatformCapabilities::default()
        });
        profile.supports_sherpa_fallback = supports_local_asr;
        profile
    }

    pub fn ios() -> Self {
        Self::mobile(PlatformCapabilities {
            platform: "ios".into(),
            supports_ime_input: true,
            supports_local_asr: true,
            supports_in_app_dictation: true,
            ..PlatformCapabilities::default()
        })
    }

    pub fn harmony() -> Self {
        Self::mobile(PlatformCapabilities {
            platform: "harmony".into(),
            supports_ime_input: true,
            supports_in_app_dictation: true,
            ..PlatformCapabilities::default()
        })
    }

    fn mobile(capabilities: PlatformCapabilities) -> Self {
        Self::new(
            capabilities,
            HotkeyAdapterKind::Unavailable,
            BuiltinShortcutPlatformRules::mobile(),
        )
    }

    pub fn with_capabilities(mut self, capabilities: PlatformCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Ignore legacy Less Computer bindings on hosts that no longer run them.
    pub fn without_less_computer_hotkeys(mut self) -> Self {
        self.shortcut_rules = Arc::new(WithoutLessComputerHotkeys(self.shortcut_rules));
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
            && crate::cloud_sync_e2ee_documents::identifier(key).is_ok()
            && !self.deprecated_preference_keys.iter().any(|old| old == key)
            && !crate::compat_v1_wire::is_preference_alias(key)
            && !crate::compat_v1_wire::is_retired_preference_key(key)
            && crate::cloud_sync_e2ee_documents::registry::preference_field(key).is_none())
        .then_some(spec)
    }

    /// Compatibility bridge for callers without an injected host. Remove in Step 7.
    #[doc(hidden)]
    pub fn current_host_transitional() -> Self {
        if cfg!(target_os = "macos") {
            Self::macos(false)
        } else if cfg!(target_os = "windows") {
            Self::windows()
        } else if cfg!(target_os = "android") {
            Self::android(cfg!(target_arch = "aarch64"))
        } else if cfg!(target_os = "ios") {
            // Legacy PlatformCapabilities::current() exposed a data-only mobile host.
            Self::ios().with_capabilities(PlatformCapabilities {
                platform: "mobile".into(),
                ..Default::default()
            })
        } else if cfg!(target_env = "ohos") {
            Self::harmony()
        } else {
            Self::linux()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_names_cannot_be_declared_even_through_the_public_vector() {
        for key in ["dictationReferenceKey", "lowMemoryBackgroundEnabled"] {
            let spec = PreferenceExtensionSpec { key: key.into(), editable: true, syncable: true };
            let mut profile = PlatformProfile::linux().with_preference_extensions(vec![spec.clone()]);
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
        let profile = PlatformProfile::linux().with_preference_extensions(extensions.into());
        assert_eq!(profile.preference_extensions.len(), 1);
        assert_eq!(profile.preference_extensions[0].key, "allowed");
    }

    #[test]
    fn named_profiles_describe_desktop_and_mobile_hosts_on_any_target() {
        use HotkeyAdapterKind::*;
        for (profile, platform, adapter, local_asr, ime) in [
            (
                PlatformProfile::macos(false),
                "desktop",
                MacEventTap,
                false,
                false,
            ),
            (
                PlatformProfile::windows(),
                "desktop",
                WindowsLowLevel,
                true,
                true,
            ),
            (PlatformProfile::linux(), "desktop", Fcitx5, false, false),
            (
                PlatformProfile::android(false),
                "android",
                Unavailable,
                false,
                false,
            ),
            (
                PlatformProfile::android(true),
                "android",
                Unavailable,
                true,
                false,
            ),
            (PlatformProfile::ios(), "ios", Unavailable, true, true),
            (
                PlatformProfile::harmony(),
                "harmony",
                Unavailable,
                false,
                true,
            ),
        ] {
            assert_eq!(profile.capabilities.platform, platform);
            assert_eq!(profile.capabilities.supports_local_asr, local_asr);
            assert_eq!(profile.capabilities.supports_ime_input, ime);
            assert_eq!(profile.hotkeys.capability.adapter, adapter);
            let windows = adapter == WindowsLowLevel;
            assert_eq!(
                profile.default_asr_provider,
                if windows {
                    crate::local_asr_catalog::FOUNDRY_PROVIDER_ID
                } else {
                    "volcengine"
                }
            );
            assert_eq!(
                profile.front_app_label_has_bundle_id,
                adapter == MacEventTap
            );
            assert_eq!(
                profile.hotkeys.default_legacy_trigger,
                match adapter {
                    WindowsLowLevel => HotkeyTrigger::RightControl,
                    MacEventTap => HotkeyTrigger::Fn,
                    _ => HotkeyTrigger::RightOption,
                }
            );
            assert_eq!(
                profile
                    .hotkeys
                    .default_selection_polish_hotkey
                    .as_ref()
                    .map(|binding| binding.primary.as_str()),
                windows.then_some("RightAlt")
            );
            assert_eq!(
                profile.hotkeys.default_skip_auto_style_hotkey.primary,
                match adapter {
                    WindowsLowLevel => "",
                    MacEventTap => "LeftOption",
                    _ => "LeftAlt",
                }
            );
            assert_eq!(
                profile
                    .hotkeys
                    .migrate_legacy_default_right_control_on_empty_selection,
                windows
            );
            assert_eq!(profile.hotkeys.supports_qa_hotkey, adapter == Fcitx5);
            assert_eq!(profile.deprecated_preference_keys.is_empty(), !windows);
        }
    }
}
