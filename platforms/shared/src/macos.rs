use super::*;

impl HostProfiles {
    pub fn macos(dev_build: bool) -> PlatformProfile {
        use HotkeyTrigger::*;
        let mut hotkeys = desktop_hotkeys(
            HotkeyAdapterKind::MacEventTap,
            vec![
                RightOption,
                LeftOption,
                RightControl,
                LeftControl,
                RightCommand,
                LeftCommand,
                LeftShift,
                RightShift,
                Fn,
                Custom,
            ],
            "授权辅助功能后，通常需要完全退出并重新打开 OpenLess。",
        );
        hotkeys.capability.requires_accessibility_permission = true;
        hotkeys.default_legacy_trigger = Fn;
        hotkeys.default_skip_auto_style_hotkey = single("LeftOption");
        hotkeys.fn_auto_toggle_uses_native_release_arbitration = true;
        hotkeys.fn_tap_needs_grace = false;
        let mut profile = Self::assemble(
            Self::desktop_capabilities(),
            hotkeys,
            HostShortcutRules::Macos,
        );
        profile.front_app_label_has_bundle_id = true;
        profile.supports_current_cursor_insertion = true;
        if dev_build {
            profile.local_asr_storage_namespace = "OpenLess Dev".into();
        }
        profile
    }
}
