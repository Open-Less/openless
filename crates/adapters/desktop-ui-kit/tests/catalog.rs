use openless_desktop_ui_kit::Messages;

#[test]
fn locale_selection_preserves_shortcuts_plurals_and_desktop_copy() {
    let english = Messages::new("en-GB", &[]);
    assert_eq!(
        english.message("shiftTranslation.times", &[("count", "1".into())]),
        "1 tap"
    );
    assert_eq!(
        english.message("shiftTranslation.times", &[("count", "8".into())]),
        "8 taps"
    );
    let chinese = Messages::new("zh_CN", &[("zh-CN", r#"{"extra":{"day":"第 {{n}} 天"}}"#)]);
    assert_eq!(
        chinese.message("extra.day", &[("n", "5".into())]),
        "第 5 天"
    );
    assert_eq!(
        chinese.message("desktopGuide.tutorialShortcutTitle", &[("key", "⌥".into())]),
        "按下 ⌥ 使用"
    );
    assert_eq!(chinese.message("overview.weekDays.6", &[]), "六");
    assert_eq!(
        chinese.message("ledger.peak", &[("count", "32".into())]),
        "峰值 32/天"
    );
    assert_eq!(
        chinese.message("settings.generalPages.capsuleDesc", &[]),
        "设置录音胶囊、实时字幕和文字大小。"
    );
    assert_eq!(
        Messages::new("zh-Hant-HK", &[]).message("desktopGuide.title", &[]),
        "Hi，這裡是 OpenLess"
    );
    assert_eq!(Messages::new("fr-FR", &[]).language("ja"), Some("japonais"));
    assert_eq!(
        Messages::new("de", &[]).category("coding"),
        Some("Programmieren")
    );
}
