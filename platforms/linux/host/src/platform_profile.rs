use super::*;

impl HostProfiles {
    pub fn linux() -> PlatformProfile {
        use HotkeyTrigger::*;
        let hotkeys = desktop_hotkeys(
            HotkeyAdapterKind::Fcitx5,
            vec![RightAlt, RightControl, LeftControl, LeftCommand, LeftShift, RightShift, Custom],
            "Linux 优先使用已启用的桌面快捷键和 Fcitx5 插件，在 X11 上可使用系统快捷键。请在权限页查看各项注册状态。",
        );
        let mut profile = Self::assemble(
            Self::desktop_capabilities(),
            hotkeys,
            HostShortcutRules::Linux,
        );
        profile.app_catalog_enricher = Some(Arc::new(linux_catalog::LinuxCatalogEnricher));
        profile
    }
}
