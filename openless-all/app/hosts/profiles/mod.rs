//! Host-owned assembly. Shared by native entry points, the legacy Tauri host,
//! and cross-platform compatibility tests; never included in Core production.
#![allow(dead_code)]

use openless_core::shared_types::{
    HotkeyAdapterKind, HotkeyCapability, HotkeyTrigger, ShortcutBinding,
};
use openless_core::{HotkeyPlatformProfile, PlatformCapabilities, PlatformProfile};
use std::sync::Arc;

#[path = "../../../android/rust/src/platform_profile.rs"]
mod android;
#[path = "../../../harmony/rust/src/platform_profile.rs"]
mod harmony;
mod ios;
#[path = "../../../linux/host/src/platform_profile.rs"]
mod linux;
#[path = "../../../linux/host/src/app_catalog.rs"]
pub mod linux_catalog;
#[path = "../../../macos/src-tauri/src/platform_profile.rs"]
mod macos;
#[path = "../../../windows/src-tauri/src/platform_profile.rs"]
mod windows;

#[path = "../platform_policy.rs"]
pub(crate) mod platform_policy;

pub struct HostProfiles;

/// Source-compatibility facade for callers migrating the old Core factories.
/// Import this trait at the Host boundary; Core has no platform constructors.
pub trait HostProfileFactories {
    fn macos(dev_build: bool) -> PlatformProfile {
        HostProfiles::macos(dev_build)
    }
    fn windows() -> PlatformProfile {
        HostProfiles::windows()
    }
    fn linux() -> PlatformProfile {
        HostProfiles::linux()
    }
    fn android(local_asr: bool) -> PlatformProfile {
        HostProfiles::android(local_asr)
    }
    fn ios() -> PlatformProfile {
        HostProfiles::ios()
    }
    fn harmony() -> PlatformProfile {
        HostProfiles::harmony()
    }
}
impl HostProfileFactories for PlatformProfile {}

#[derive(Clone, Copy, Debug)]
pub enum HostShortcutRules {
    Macos,
    Windows,
    Generic,
}

impl openless_core::ShortcutPlatformRules for HostShortcutRules {
    fn cmd_maps_to_ctrl(&self) -> bool {
        matches!(self, Self::Windows)
    }
    fn supports_less_computer_hotkeys(&self) -> bool {
        !matches!(self, Self::Macos)
    }
    fn supports_trigger(&self, trigger: &str) -> bool {
        matches!(self, Self::Macos) && trigger == "MacDictationKey"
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
        vec![
            if matches!(self, Self::Macos) {
                "cmd"
            } else {
                "ctrl"
            }
            .into(),
            "shift".into(),
        ]
    }
}

impl HostProfiles {
    fn assemble(
        capabilities: PlatformCapabilities,
        hotkeys: HotkeyPlatformProfile,
        rules: HostShortcutRules,
    ) -> PlatformProfile {
        platform_policy::install();
        PlatformProfile {
            capabilities,
            hotkeys,
            shortcut_rules: Arc::new(rules),
            ..PlatformProfile::portable()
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

    fn mobile(capabilities: PlatformCapabilities) -> PlatformProfile {
        let hotkeys = HotkeyPlatformProfile {
            capability: HotkeyCapability {
                status_hint: Some(
                    "移动端不支持全局热键；请使用应用内录音按钮或悬浮窗（需授权）。".into(),
                ),
                ..PlatformProfile::portable().hotkeys.capability
            },
            ..PlatformProfile::portable().hotkeys
        };
        Self::assemble(capabilities, hotkeys, HostShortcutRules::Generic)
    }
}

fn single(primary: &str) -> ShortcutBinding {
    ShortcutBinding {
        primary: primary.into(),
        modifiers: Vec::new(),
    }
}

fn desktop_hotkeys(
    adapter: HotkeyAdapterKind,
    available_triggers: Vec<HotkeyTrigger>,
    hint: &str,
) -> HotkeyPlatformProfile {
    HotkeyPlatformProfile {
        capability: HotkeyCapability {
            adapter,
            available_triggers,
            requires_accessibility_permission: false,
            supports_modifier_only_trigger: true,
            supports_side_specific_modifiers: true,
            explicit_fallback_available: false,
            status_hint: Some(hint.into()),
        },
        ..PlatformProfile::portable().hotkeys
    }
}
