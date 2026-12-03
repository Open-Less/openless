#![cfg(target_os = "linux")]

use openless_core::BackendErrorCode;
use openless_linux_host::{
    fcitx5_available, fcitx5_commit_text, fcitx5_selection_text, fcitx5_surrounding_text,
    set_fcitx5_hotkeys, Fcitx5HotkeyListener,
};

/// Exercise the real fcitx5 DBus object and listener lifecycle.
#[test]
#[ignore = "requires a running fcitx5 DBus service"]
fn fcitx5_dbus_methods_and_listener_have_stable_platform_semantics() {
    assert!(fcitx5_available(), "fcitx5 service should answer DBus Ping");
    set_fcitx5_hotkeys(Vec::new()).expect("clear the legacy fcitx5 hotkey list");

    let listener = Fcitx5HotkeyListener::start().expect("start fcitx5 hotkey listener");
    assert!(listener.take_error().is_none());

    for (member, is_press) in [
        ("DictationKeyEvent", true),
        ("DictationKeyEvent", false),
        ("DictationKeyCombined", true),
        ("TranslationModifierEvent", true),
    ] {
        let status = std::process::Command::new("dbus-send")
            .args([
                "--session",
                "--type=signal",
                "/openless",
                &format!("org.fcitx.Fcitx.OpenLess1.{member}"),
                "uint32:65",
                "uint32:0",
                &format!("boolean:{is_press}"),
            ])
            .status()
            .expect("emit fcitx5 contract signal");
        assert!(status.success());
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    let mut events = Vec::new();
    assert_eq!(listener.drain(|event| events.push(event)), 4);
    assert!(matches!(
        events[0],
        openless_linux_host::LinuxHotkeyEvent::DictationPressed { .. }
    ));
    assert!(matches!(
        events[1],
        openless_linux_host::LinuxHotkeyEvent::DictationReleased { .. }
    ));
    assert!(matches!(
        events[2],
        openless_linux_host::LinuxHotkeyEvent::DictationCombined { .. }
    ));
    assert!(matches!(
        events[3],
        openless_linux_host::LinuxHotkeyEvent::TranslationPressed { .. }
    ));
    drop(listener);

    // 光标上下文：方法必须存在且能回答。没有焦点输入上下文时返回
    // `Ok(None)`（应用不支持 / 没有焦点），不应报错 —— 这是宿主每次听写都会
    // 走的一条路径，报错会污染日志并且让「不支持」看起来像故障。
    match fcitx5_surrounding_text() {
        Ok(Some(surrounding)) => {
            assert!(
                surrounding.cursor <= surrounding.text.chars().count(),
                "cursor offset must be inside the reported text"
            );
        }
        Ok(None) => {}
        Err(error) => panic!("surrounding text must not fail without focus: {error:?}"),
    }
    match fcitx5_selection_text() {
        Ok(_) => {}
        Err(error) => assert!(
            matches!(
                error.code,
                BackendErrorCode::Platform | BackendErrorCode::Unsupported
            ),
            "unexpected fcitx5 selection error: {error:?}"
        ),
    }
    if let Err(error) = fcitx5_commit_text("openless fcitx5 contract") {
        assert!(
            matches!(
                error.code,
                BackendErrorCode::Platform | BackendErrorCode::Unsupported
            ),
            "unexpected fcitx5 commit error: {error:?}"
        );
    }
}
