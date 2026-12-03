use std::time::{Duration, Instant};
use openless_tauri_shared::shift_translation::*;
fn context(count: u8) -> ShiftTranslationContext {
    ShiftTranslationContext {
        session_id: openless_core::SessionId::new(),
        preferences_revision: 1,
        tap_count: count,
        held_recording_key: None,
    }
}
fn edge(
    g: &mut ShiftTranslationGesture,
    c: Option<ShiftTranslationContext>,
    key: u16,
    down: bool,
    ms: u64,
    epoch: Instant,
) -> Option<ShiftTranslationContext> {
    g.observe(
        c,
        key,
        key == 56 || key == 60,
        down,
        false,
        epoch + Duration::from_millis(ms),
    )
}
#[test]
fn complete_taps_toggle_both_directions_with_the_same_count() {
    for count in [1, 2, 3, 255] {
        let c = Some(context(count));
        let mut g = ShiftTranslationGesture::default();
        let epoch = Instant::now();
        let mut toggles = 0;
        for index in 0..u64::from(count) * 2 {
            let key = if index % 2 == 0 { 56 } else { 60 };
            assert_eq!(edge(&mut g, c, key, true, index * 200, epoch), None);
            if edge(&mut g, c, key, false, index * 200 + 100, epoch).is_some() {
                toggles += 1;
            }
            assert_eq!(toggles, (index + 1) / u64::from(count));
        }
        assert_eq!(toggles, 2);
    }
}
#[test]
fn combinations_repeat_hold_mouse_and_both_sides_do_not_toggle() {
    let epoch = Instant::now();
    let c = Some(context(1));
    for companion in [56, 60, 59, 10, 500] {
        let mut g = ShiftTranslationGesture::default();
        edge(&mut g, c, 56, true, 0, epoch);
        edge(&mut g, c, companion, true, 10, epoch);
        edge(&mut g, c, companion, false, 20, epoch);
        assert_eq!(edge(&mut g, c, 56, false, 100, epoch), None);
    }
    for companion in [59, 10, 500] {
        let mut g = ShiftTranslationGesture::default();
        edge(&mut g, c, companion, true, 0, epoch);
        edge(&mut g, c, 56, true, 10, epoch);
        edge(&mut g, c, companion, false, 20, epoch);
        assert_eq!(edge(&mut g, c, 56, false, 100, epoch), None);
    }
    let mut g = ShiftTranslationGesture::default();
    edge(&mut g, c, 56, true, 0, epoch);
    assert_eq!(edge(&mut g, c, 56, false, 351, epoch), None);
    assert_eq!(g.observe(c, 56, true, true, true, epoch), None);
    assert_eq!(edge(&mut g, c, 56, false, 100, epoch), None);
}
#[test]
fn releasing_the_recording_controller_discards_a_partial_shift_tap() {
    let epoch = Instant::now();
    let c = Some(ShiftTranslationContext {
        held_recording_key: Some(63),
        ..context(1)
    });
    let mut gesture = ShiftTranslationGesture::default();
    edge(&mut gesture, None, 63, true, 0, epoch);
    edge(&mut gesture, c, 56, true, 10, epoch);
    assert_eq!(edge(&mut gesture, c, 63, false, 20, epoch), None);
    assert_eq!(edge(&mut gesture, c, 56, false, 30, epoch), None);
}

#[test]
fn expired_sequences_settings_changes_and_session_changes_discard_partial_input() {
    let epoch = Instant::now();
    let c = context(2);
    let mut g = ShiftTranslationGesture::default();
    edge(&mut g, Some(c), 56, true, 0, epoch);
    edge(&mut g, Some(c), 56, false, 50, epoch);
    edge(&mut g, Some(c), 56, true, 451, epoch);
    assert_eq!(edge(&mut g, Some(c), 56, false, 500, epoch), None);
    let changed = ShiftTranslationContext {
        preferences_revision: 2,
        tap_count: 1,
        ..c
    };
    edge(&mut g, Some(c), 56, true, 600, epoch);
    assert_eq!(edge(&mut g, Some(changed), 56, false, 650, epoch), None);
    let next = Some(context(1));
    edge(&mut g, Some(changed), 56, true, 700, epoch);
    assert_eq!(edge(&mut g, next, 56, false, 750, epoch), None);
    edge(&mut g, None, 56, true, 800, epoch);
    assert_eq!(edge(&mut g, next, 56, false, 850, epoch), None);
    edge(&mut g, next, 56, true, 900, epoch);
    g.reset();
    assert_eq!(edge(&mut g, next, 56, false, 950, epoch), None);
    edge(&mut g, next, 56, true, 1000, epoch);
    assert_eq!(edge(&mut g, next, 56, false, 1050, epoch), next);
}
