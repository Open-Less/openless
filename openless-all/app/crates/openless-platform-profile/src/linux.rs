use super::*;

impl HostProfiles {
    pub fn linux() -> PlatformProfile {
        use HotkeyTrigger::*;
        let mut hotkeys = desktop_hotkeys(
            HotkeyAdapterKind::Fcitx5,
            vec![RightAlt, RightControl, LeftControl, LeftCommand, LeftShift, RightShift, Custom],
            "Linux 使用 fcitx5 插件监听热键和提交文字。鼠标/侧别组合键需 evdev 读取 /dev/input/event*；若无权限请将用户加入 input 组（sudo usermod -aG input $USER）后重新登录。",
        );
        hotkeys.supports_qa_hotkey = true;
        let mut profile = Self::assemble(
            Self::desktop_capabilities(),
            hotkeys,
            HostShortcutRules::Generic,
        );
        profile.resolve_activity_desktop_entries = true;
        profile.app_catalog_enricher = Some(Arc::new(linux_catalog::LinuxCatalogEnricher));
        profile
    }
}
