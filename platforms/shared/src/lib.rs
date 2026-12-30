//! Platform profiles used by native entry points and compatibility checks.
#![cfg_attr(test, allow(dead_code))]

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

/// Builds platform profiles without registering process-wide ports.
pub struct HostProfiles;

#[derive(Clone, Copy, Debug)]
pub enum HostShortcutRules {
    Macos,
    Windows,
    Linux,
    Generic,
}

impl openless_core::ShortcutPlatformRules for HostShortcutRules {
    fn cmd_maps_to_ctrl(&self) -> bool {
        matches!(self, Self::Windows)
    }
    fn symbol_implies_shift(&self) -> bool {
        matches!(self, Self::Linux)
    }
    fn supports_trigger(&self, trigger: &str) -> bool {
        matches!(self, Self::Macos) && trigger == "MacDictationKey"
    }
    fn rejects_single_modifier_skip_auto_style(&self) -> bool {
        matches!(self, Self::Windows)
    }
    fn legacy_fn_key_code(&self) -> &'static str {
        match self {
            Self::Windows | Self::Linux => "ControlRight",
            Self::Macos | Self::Generic => "Fn",
        }
    }
    fn cmd_display_label(&self) -> &'static str {
        match self {
            Self::Macos => "Cmd",
            Self::Windows => "Ctrl",
            Self::Linux | Self::Generic => "Super",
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
