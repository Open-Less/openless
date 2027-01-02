use futures::{executor::block_on, future::poll_fn};
use openless_dictation_contract::*;
use openless_os_common::Input;
#[test]
fn raw_modifiers_retain_side_and_only_recording_consumes_escape() {
    let source = Input::new(|| Ok(()), || {});
    let mut events = source.listen(vec![Shortcut {
        chord: vec![Key::Control(Side::Right), Key::Shift(Side::Left)],
        gesture: Gesture::Hold,
    }]);
    assert!(!source.dispatch(Key::Control(Side::Left), true));
    assert!(!source.dispatch(Key::Control(Side::Right), true));
    assert!(!source.dispatch(Key::Control(Side::Right), true));
    assert!(!source.dispatch(Key::Control(Side::Right), false));
    assert!(!source.dispatch(Key::Escape, true));
    assert!(!source.dispatch(Key::Escape, false));
    source.recording(true);
    assert!(source.dispatch(Key::Escape, true));
    source.recording(false);
    assert!(source.dispatch(Key::Escape, false));
    for (key, pressed) in [
        (Key::Control(Side::Right), true),
        (Key::Control(Side::Right), false),
        (Key::Escape, true),
        (Key::Escape, false),
    ] {
        let event = block_on(poll_fn(|cx| events.as_mut().poll_next(cx)))
            .unwrap()
            .unwrap();
        assert_eq!((event.key, event.pressed), (key, pressed));
    }
    drop(events);
    source.recording(true);
    assert!(!source.dispatch(Key::Escape, true));
}
