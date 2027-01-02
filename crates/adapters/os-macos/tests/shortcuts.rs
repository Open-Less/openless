#![cfg(target_os = "macos")]

use openless_dictation_contract::{Gesture, HotkeySource, Key, Shortcut};
use openless_os_common::Input;
use openless_os_macos::{capture_shortcut, shortcut};

unsafe extern "C" {
    fn ol_key_event(kind: u32, code: i64, flags: u64) -> bool;
}

#[test]
fn shortcut_recorder_preserves_extended_physical_key_names() {
    const DOWN: u32 = 10;
    const UP: u32 = 11;
    const FLAGS_CHANGED: u32 = 12;
    for (code, name) in [
        (176, "MacDictationKey"),
        (57, "CapsLock"),
        (105, "F13"),
        (90, "F20"),
        (27, "-"),
        (42, "\\"),
        (39, "'"),
        (44, "/"),
        (124, "ArrowRight"),
        (123, "ArrowLeft"),
        (125, "ArrowDown"),
        (126, "ArrowUp"),
    ] {
        capture_shortcut(true);
        // Feed synthetic virtual keycodes directly without installing a tap.
        unsafe {
            if code == 57 {
                ol_key_event(FLAGS_CHANGED, code, 1 << 16);
            } else {
                ol_key_event(DOWN, code, 0);
                ol_key_event(UP, code, 0);
            }
        }
        assert_eq!(shortcut(), Some(vec![Key::Named(name.into())]));
    }
    capture_shortcut(true);
    assert!(!unsafe { ol_key_event(DOWN, 176, 1 << 20) });
    assert!(!unsafe { ol_key_event(DOWN, 177, 0) });
    assert!(shortcut().is_none());
    capture_shortcut(false);
}

#[test]
fn system_action_passes_through_unless_bound() {
    let input = Input::new(|| Ok(()), || {});
    let key = Key::Named("MacDictationKey".into());
    let _stream = input.listen(vec![Shortcut {
        chord: vec![key.clone()],
        gesture: Gesture::Toggle,
    }]);
    assert!(!input.intercept_registered(Key::Named("F13".into()), true));
    assert!(input.intercept_registered(key.clone(), true));
    assert!(input.intercept_registered(key, false));
}
