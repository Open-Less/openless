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
    HotkeySource::recording(&source, true);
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
    let mut events = source.listen(vec![Shortcut {
        chord: vec![Key::Named("Ctrl".into()), Key::Named("k".into())],
        gesture: Gesture::Toggle,
    }]);
    for key in [Key::Control(Side::Right), Key::Named("K".into())] {
        source.dispatch(key.clone(), true);
        let event = futures::FutureExt::now_or_never(poll_fn(|cx| events.as_mut().poll_next(cx)))
            .flatten()
            .unwrap()
            .unwrap();
        assert_eq!(event.key, key);
    }
    drop(events);
    source.recording(true);
    assert!(!source.dispatch(Key::Escape, true));
}

#[test]
fn shift_letter_is_never_interpreted_as_a_standalone_translation_tap() {
    use openless_domain_dictation::{Engine, Settings};
    use openless_values::LanguageTag;
    let source = Input::new(|| Ok(()), || {});
    let shift = Key::Shift(Side::Right);
    let mut events = source.listen(vec![Shortcut {
        chord: vec![shift.clone()],
        gesture: Gesture::Toggle,
    }]);
    let mut engine = Engine::new(Settings {
        quick_translate: Some((LanguageTag("en".into()), 1)),
        ..Default::default()
    })
    .unwrap();
    engine
        .command(DictationCommand::Start {
            activation: Activation::Manual,
            target: DictationTarget {
                style: StyleTarget::Automatic,
                translate_to: None,
            },
        })
        .unwrap();
    source.recording(true);
    for (key, down) in [
        (shift.clone(), true),
        (Key::Named("A".into()), true),
        (Key::Named("A".into()), false),
        (shift.clone(), false),
    ] {
        assert!(!source.dispatch(key, down));
    }
    while let Some(Some(Ok(event))) =
        futures::FutureExt::now_or_never(poll_fn(|cx| events.as_mut().poll_next(cx)))
    {
        engine.key(event).unwrap();
    }
    assert!(
        matches!(engine.state(),DictationState::Listening{target,..} if target.translate_to.is_none())
    );
    for down in [true, false] {
        source.dispatch(shift.clone(), down);
        let event = block_on(poll_fn(|cx| events.as_mut().poll_next(cx)))
            .unwrap()
            .unwrap();
        engine.key(event).unwrap();
    }
    assert!(
        matches!(engine.state(),DictationState::Listening{target,..} if target.translate_to.is_some())
    );
}
