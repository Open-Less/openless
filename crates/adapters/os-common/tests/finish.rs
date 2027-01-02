use futures::{FutureExt, future::poll_fn};
use openless_dictation_contract::*;
use openless_os_common::Input;

#[test]
fn plain_return_is_intercepted_as_one_authorized_pair_and_never_as_a_modifier_chord() {
    let input = Input::new(|| Ok(()), || {});
    let mut stream = input.listen(vec![Shortcut {
        gesture: Gesture::Toggle,
        chord: vec![Key::Named("F8".into())],
    }]);
    let enter = Key::Named("Enter".into());
    let mut observed = || {
        let mut edges = vec![];
        while let Some(Some(Ok(event))) = poll_fn(|cx| stream.as_mut().poll_next(cx)).now_or_never()
        {
            edges.push((event.key, event.pressed));
        }
        edges
    };
    for recording in [false, true] {
        input.recording(recording);
        for edge in [true, false] {
            assert!(!input.dispatch(enter.clone(), edge));
        }
    }
    // A held key that passed through before arming cannot be stolen mid-pair.
    assert!(!input.dispatch(enter.clone(), true));
    input.consume_enter(true);
    assert!(!input.dispatch(enter.clone(), true));
    assert!(!input.dispatch(enter.clone(), false));
    for key in [
        Key::Shift(Side::Left),
        Key::Alt(Side::Right),
        Key::Control(Side::Left),
        Key::Meta(Side::Right),
        Key::Named("Fn".into()),
    ] {
        assert!(!input.dispatch(key.clone(), true));
        assert!(!input.dispatch(enter.clone(), true));
        assert!(!input.dispatch(key, false));
        assert!(!input.dispatch(enter.clone(), false));
    }
    for edge in [true, false] {
        assert!(!input.dispatch_with_modifiers(enter.clone(), edge, true));
    }
    assert!(observed().is_empty());
    assert!(input.dispatch(enter.clone(), true));
    assert!(input.dispatch(enter.clone(), true));
    input.recording(false);
    assert!(input.dispatch(enter.clone(), false));
    assert_eq!(
        observed(),
        [(Key::FinishRecording, true), (Key::FinishRecording, false)]
    );
    assert!(!input.dispatch(enter.clone(), true));
    assert!(!input.dispatch(enter, false));
    assert!(observed().is_empty());
}

#[test]
fn registered_shift_return_passes_physical_chord_through_without_finish() {
    let input = Input::new(|| Ok(()), || {});
    let shift = Key::Shift(Side::Left);
    let enter = Key::Named("Enter".into());
    let mut stream = input.listen(vec![Shortcut {
        gesture: Gesture::Toggle,
        chord: vec![shift.clone(), enter.clone()],
    }]);
    input.recording(true);
    input.consume_enter(true);
    for (key, pressed) in [
        (shift.clone(), true),
        (enter.clone(), true),
        (enter, false),
        (shift, false),
    ] {
        assert!(!input.dispatch(key.clone(), pressed));
        let event = poll_fn(|cx| stream.as_mut().poll_next(cx))
            .now_or_never()
            .flatten()
            .unwrap()
            .unwrap();
        assert_eq!((event.key, event.pressed), (key, pressed));
    }
}
