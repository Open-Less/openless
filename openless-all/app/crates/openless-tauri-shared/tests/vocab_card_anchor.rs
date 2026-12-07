use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, Ordering};
use openless_tauri_shared::vocab_card_placement::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn screen() -> Screen {
    Screen {
        bounds: rect(-1920, 0, 0, 1080),
        work: rect(-1880, 0, 0, 1040),
        scale: 1.0,
    }
}

fn snapshot() -> AnchorSnapshot {
    AnchorSnapshot {
        window: 1,
        process_id: 2,
        window_rect: rect(-1800, 100, -100, 900),
        anchor: Some(rect(-1000, 300, -1000, 320)),
        screen_rect: Some(screen().bounds),
        captured_at: Instant::now(),
    }
}

#[test]
fn zero_width_caret_is_valid_but_empty_or_nonfinite_geometry_is_not() {
    assert!(Rect::from_xywh(-100.0, 20.0, 0.0, 20.0).is_some());
    assert!(Rect::from_xywh(0.0, 0.0, 1.0, 0.0).is_none());
    assert!(Rect::from_xywh(f64::NAN, 0.0, 1.0, 20.0).is_none());
    assert!(Rect::from_xywh(0.0, 0.0, -1.0, 20.0).is_none());
}

#[test]
fn places_below_caret_on_negative_coordinate_monitor() {
    let placement = place_card(screen(), snapshot().anchor, 320.0, 108.0, 24.0).unwrap();
    assert_eq!((placement.x, placement.y), (-1000, 332));
}

#[test]
fn flips_above_input_near_bottom_and_clamps_right_edge() {
    let placement = place_card(
        screen(),
        Some(rect(-100, 950, -80, 980)),
        320.0,
        108.0,
        24.0,
    )
    .unwrap();
    assert_eq!((placement.x, placement.y), (-320, 830));
}

#[test]
fn fallback_corner_uses_work_area_not_monitor_bottom() {
    let placement = place_card(screen(), None, 320.0, 108.0, 24.0).unwrap();
    assert_eq!((placement.x, placement.y), (-344, 908));
}

#[test]
fn scales_size_and_gap_by_the_target_monitor_only() {
    for scale in [1.25, 1.5, 2.0] {
        let monitor = Screen { scale, ..screen() };
        let placement = place_card(monitor, snapshot().anchor, 320.0, 108.0, 24.0).unwrap();
        assert_eq!(placement.width, (320.0 * scale).round() as u32);
        assert_eq!(placement.y, 320 + (12.0 * scale).round() as i32);
    }
}

#[test]
fn offscreen_anchor_and_invalid_work_area_degrade_safely() {
    let monitor = Screen {
        work: rect(0, 0, 0, 0),
        ..screen()
    };
    let a = place_card(monitor, Some(rect(100, 100, 101, 120)), 320.0, 108.0, 24.0);
    let b = place_card(monitor, None, 320.0, 108.0, 24.0);
    assert_eq!(a, b);
}

#[test]
fn card_larger_than_work_area_keeps_all_actions_on_screen() {
    let monitor = Screen {
        work: rect(-100, 0, 0, 100),
        ..screen()
    };
    let p = place_card(monitor, None, 320.0, 252.0, 24.0).unwrap();
    assert_eq!((p.width, p.height, p.x, p.y), (100, 100, -100, 0));
}

#[test]
fn stopped_or_previous_observer_cannot_overwrite_new_anchor() {
    let mut registry = AnchorRegistry::default();
    registry.begin(1);
    assert!(registry.update(1, snapshot()));
    registry.stop();
    assert!(!registry.update(1, snapshot()));
    registry.begin(2);
    assert!(registry.update(2, snapshot()));
    assert!(!registry.update(1, snapshot()));
    registry.invalidate(1);
    assert!(registry.get(2).unwrap().anchor.is_some());
}

#[test]
fn stopping_retains_original_screen_but_revokes_near_input_placement() {
    let mut registry = AnchorRegistry::default();
    registry.begin(1);
    registry.update(1, snapshot());
    registry.stop();
    let stored = registry.get(1).unwrap();
    assert!(stored.anchor.is_none());
    assert_eq!(stored.screen_rect, Some(screen().bounds));
}

#[test]
fn resolving_one_item_does_not_drop_other_items_from_the_same_observation() {
    let mut registry = AnchorRegistry::default();
    registry.begin(1);
    registry.update(1, snapshot());
    registry.begin(2);
    registry.retain(&[1]);
    assert!(registry.get(1).is_some());
    registry.retain(&[]);
    assert!(registry.get(1).is_none());
}

#[test]
fn old_snapshot_falls_back_to_original_screen() {
    let mut registry = AnchorRegistry::default();
    registry.begin(1);
    let mut capture = snapshot();
    capture.captured_at -= Duration::from_secs(6);
    registry.update(1, capture);
    assert!(registry.get(1).unwrap().anchor.is_none());
}

#[test]
fn queued_show_and_hide_are_obsolete_even_after_a_new_session_returns_idle() {
    let epoch = PresentationEpoch::default();
    let old_show = epoch.next();
    let old_hide = epoch.next();
    let next_session = epoch.next();
    assert!(!epoch.is_current(old_show));
    assert!(!epoch.is_current(old_hide));
    assert!(epoch.is_current(next_session));
}
#[test]
fn duplicate_hide_keeps_a_live_cleanup_until_the_window_is_restored() {
    let epoch = PresentationEpoch::default();
    let visible = AtomicBool::new(true);
    let first = epoch.request_hide(&visible).unwrap();
    let second = epoch.request_hide(&visible).unwrap();
    assert!(!epoch.is_current(first));
    assert!(epoch.is_current(second));
    assert!(visible.load(Ordering::SeqCst));
    visible.store(false, Ordering::SeqCst);
    assert!(epoch.request_hide(&visible).is_none());
}

#[test]
fn hiding_before_show_still_cancels_the_queued_show() {
    let epoch = PresentationEpoch::default();
    let show = epoch.next();
    assert!(epoch.request_hide(&AtomicBool::new(false)).is_none());
    assert!(!epoch.is_current(show));
}

#[test]
fn target_handoff_is_consumed_by_session_not_by_elapsed_time() {
    let mut targets = TargetHandoff::default();
    targets.remember(1, "original target");
    // No wall-clock expiry: long recording/polishing cannot evict the active session.
    assert_eq!(targets.take(1), Some("original target"));
    assert_eq!(targets.take(1), None);
    let mut targets = TargetHandoff::default();
    for session in 1..=5 {
        targets.remember(session, session);
    }
    assert_eq!(targets.take(1), None);
    assert_eq!(targets.take(5), Some(5));
}
