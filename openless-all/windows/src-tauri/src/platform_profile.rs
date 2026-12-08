use super::*;

impl HostProfiles {
    pub fn windows() -> PlatformProfile {
        use HotkeyTrigger::*;
        let mut hotkeys = desktop_hotkeys(
            HotkeyAdapterKind::WindowsLowLevel,
            vec![RightControl, RightAlt, LeftControl, LeftShift, RightShift, MediaPlayPause, Custom],
            "默认建议使用“右Ctrl + 单击”；若更习惯按住说话，可在录音设置里切回“按住”。若无响应，可在权限页查看 hook 安装状态。",
        );
        hotkeys.default_legacy_trigger = RightControl;
        hotkeys.default_selection_polish_hotkey = Some(single("RightAlt"));
        hotkeys.default_skip_auto_style_hotkey = ShortcutBinding::unassigned();
        hotkeys.migrate_legacy_default_right_control_on_empty_selection = true;
        let mut profile = Self::assemble(
            PlatformCapabilities {
                supports_ime_input: true,
                supports_local_asr: true,
                ..Self::desktop_capabilities()
            },
            hotkeys,
            HostShortcutRules::Windows,
        );
        profile.default_asr_provider = "foundry-local-whisper".into();
        profile.supports_sherpa_fallback = true;
        // Older Windows buckets contain document titles with no recoverable app identity.
        profile.activity_apps_file = "activity-apps-v2.json".into();
        profile.deprecated_preference_keys = vec![
            "windowsSendinputInsertionOnly".into(),
            "windowsSendinputNewlineMode".into(),
        ];
        profile
    }
}
