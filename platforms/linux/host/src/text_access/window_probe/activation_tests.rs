use super::{InitialFocus, KeyboardClient, TextAccess, X11Focus, X11Window};

const EDITOR: X11Focus = X11Focus {
    keyboard: 33,
    client: 22,
    pid: Some(71),
    active: 22,
};

#[test]
fn readiness_needs_a_published_window_and_current_keyboard_generation() {
    let window = EDITOR.owner();
    let mut client = KeyboardClient::track(
        71,
        Some(X11Focus {
            pid: None,
            ..EDITOR
        }),
        5,
    )
    .unwrap();
    assert!(!client.is_published(5, window));
    client.verified_pid();
    assert!(!client.is_published(5, None));
    assert!(!client.is_published(6, window));
    assert!(!client.is_published(5, Some(X11Window { pid: 71, xid: 23 })));
    assert!(!client.is_published(5, Some(X11Window { pid: 70, xid: 22 })));
    assert!(client.is_published(5, window));
}

#[test]
fn initial_gtk_focus_state_may_lag_one_verified_keyboard_read() {
    for (first, second, expected, samples) in [
        (Some(true), None, true, 1),
        (Some(false), Some(true), true, 2),
        (Some(false), Some(false), false, 2),
        (Some(false), None, false, 2),
        (None, Some(true), false, 1),
    ] {
        let access = TextAccess::default();
        let mut reads = 0;
        let mut calls = 0;
        let InitialFocus { client, .. } = access.initial_keyboard_focus(
            71,
            access.probe_epoch(),
            || {
                assert!(access.target.try_lock().is_ok());
                reads += 1;
                if reads == 1 {
                    access.active_window_changed();
                }
                Some(EDITOR)
            },
            || {
                assert!(access.target.try_lock().is_ok());
                calls += 1;
                if calls == 1 {
                    first
                } else {
                    second
                }
            },
        );
        assert_eq!(calls, samples);
        assert_eq!(client.is_some(), expected);
        if let Some(client) = client {
            assert_eq!(reads, samples + 2);
            assert!(client.is_published(1, EDITOR.owner()));
        }
    }
}

#[test]
fn pending_gtk_focus_never_follows_a_new_owner_grab_or_window() {
    for interference in 0..6 {
        let access = TextAccess::default();
        let mut reads = 0;
        let mut calls = 0;
        let InitialFocus { client, .. } = access.initial_keyboard_focus(
            71,
            access.probe_epoch(),
            || {
                reads += 1;
                if reads == 1 {
                    access.active_window_changed();
                }
                match (reads, interference) {
                    (3, 0) => None,
                    (3, 1) => Some(X11Focus {
                        keyboard: 34,
                        ..EDITOR
                    }),
                    (4, 2) => Some(X11Focus {
                        client: 21,
                        ..EDITOR
                    }),
                    (4, 3) => Some(X11Focus {
                        pid: Some(72),
                        ..EDITOR
                    }),
                    _ => Some(EDITOR),
                }
            },
            || {
                calls += 1;
                if calls == 1 && interference == 4 {
                    access.note_x11_grab(1);
                    access.finish_x11_grab(1);
                }
                if calls == 2 && interference == 5 {
                    access.active_window_changed();
                }
                Some(calls == 2)
            },
        );
        assert!(client.is_none(), "interference {interference}");
    }
}

#[test]
fn stale_nonzero_hint_is_only_a_provisional_anchor_for_one_exact_publication() {
    use super::{Observation, WindowProbe};
    let access = TextAccess::default();
    let epoch = access.probe_epoch();
    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let probe = WindowProbe::for_incomplete_focus(71, Some(stale), epoch, epoch).unwrap();
    let client = KeyboardClient::track(71, Some(stale), 0).unwrap();
    assert!(stale.owner().is_none());
    assert!(!client.is_published(0, stale.owner()));
    assert!(!client.is_published(0, EDITOR.owner()));
    assert!(client.still_pending(Some(stale)));
    assert!(client.confirm(0, || Some(stale)).is_none());
    assert!(matches!(
        probe.observe(|| Some(stale), || panic!("stale WM hint")),
        Observation::Missing
    ));
    for changed in [
        X11Focus {
            active: 98,
            ..stale
        },
        X11Focus { active: 0, ..stale },
        X11Focus {
            keyboard: 34,
            ..EDITOR
        },
        X11Focus {
            client: 44,
            active: 44,
            ..EDITOR
        },
        X11Focus {
            pid: Some(72),
            ..EDITOR
        },
    ] {
        assert!(!client.still_pending(Some(changed)));
        assert!(client.confirm(1, || Some(changed)).is_none());
        assert!(matches!(
            probe.observe(|| Some(changed), || panic!("changed receiver")),
            Observation::Changed
        ));
    }
    assert!(matches!(
        probe.observe(|| Some(EDITOR), || true),
        Observation::Verified(w) if Some(w) == EDITOR.owner()
    ));
    assert!(client.confirm(1, || Some(EDITOR)).is_some());
    assert!(client
        .confirm(2, || panic!("second notification"))
        .is_none());
}

#[test]
fn epoch_is_checked_after_the_keyboard_read_before_retrying_gtk() {
    for grab in [false, true] {
        let access = TextAccess::default();
        let mut reads = 0;
        let mut calls = 0;
        let InitialFocus { client, .. } = access.initial_keyboard_focus(
            71,
            access.probe_epoch(),
            || {
                reads += 1;
                match reads {
                    1 => access.active_window_changed(),
                    3 if grab => {
                        access.note_x11_grab(1);
                        access.finish_x11_grab(1);
                    }
                    3 => access.active_window_changed(),
                    _ => {}
                }
                Some(EDITOR)
            },
            || {
                calls += 1;
                Some(false)
            },
        );
        assert!(client.is_none());
        assert_eq!((reads, calls), (3, 1));
    }
}

#[test]
fn focus_signal_epoch_includes_metadata_and_rejects_grabs_and_second_events() {
    for grab in [false, true] {
        let access = TextAccess::default();
        let before = access.probe_epoch();
        if grab {
            access.note_x11_grab(7);
            access.finish_x11_grab(7);
        } else {
            access.active_window_changed();
            access.active_window_changed();
        }
        let result = access.initial_keyboard_focus(
            71,
            before,
            || Some(EDITOR),
            || panic!("invalidated before publication"),
        );
        assert!(result.observed.is_none() && result.client.is_none());
    }
}

#[test]
fn stale_at_48ms_keeps_one_verification_for_the_60ms_announcement() {
    use super::{Observation, ProbeEpoch, WindowProbe, ATTEMPTS_MS, LIMIT};
    use std::time::Duration;
    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let before = ProbeEpoch {
        stream: 8,
        listening: true,
        window: 10,
        grab: 0,
    };
    let mut probe =
        WindowProbe::for_incomplete_focus(71, Some(stale), Some(before), Some(before)).unwrap();
    let mut client = KeyboardClient::track(71, Some(stale), before.window);
    let at = |ms| probe.started + Duration::from_millis(ms);
    for ms in ATTEMPTS_MS {
        assert_eq!(probe.delay(at(ms), Some(before)), Some(Duration::ZERO));
        assert!(matches!(
            probe.observe(|| Some(stale), || panic!("still pending")),
            Observation::Missing
        ));
        probe.attempt += 1;
    }
    for ms in (48..60).step_by(2) {
        assert_eq!(
            probe.delay(at(ms), Some(before)),
            Some(Duration::from_millis(2))
        );
    }
    let announced = ProbeEpoch {
        window: 11,
        ..before
    };
    assert!(!KeyboardClient::window_changed(
        &mut client,
        announced.window,
        at(60),
        false
    ));
    assert_eq!(probe.delay(at(60), Some(announced)), Some(Duration::ZERO));
    let Observation::Verified(window) = probe.observe(|| Some(EDITOR), || true) else {
        panic!("exact editor")
    };
    assert!(client.unwrap().is_published(announced.window, Some(window)));
    assert_eq!(probe.delay(probe.started + LIMIT, Some(announced)), None);
    for invalid in [
        ProbeEpoch {
            window: 12,
            ..announced
        },
        ProbeEpoch {
            stream: 9,
            ..announced
        },
        ProbeEpoch {
            grab: 1,
            ..announced
        },
    ] {
        assert_eq!(probe.delay(at(61), Some(invalid)), None);
    }
    assert!(KeyboardClient::window_changed(
        &mut client,
        12,
        at(61),
        true
    ));
    assert!(client.is_none());
}

#[test]
fn standalone_handoff_can_verify_late_metadata_without_a_property_listener() {
    use super::{Observation, WindowProbe, ATTEMPTS_MS, LIMIT};
    use std::time::Duration;
    let access = TextAccess::default();
    let before = access.probe_epoch();
    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let mut probe = WindowProbe::for_incomplete_focus(71, Some(stale), before, before).unwrap();
    probe.attempt = ATTEMPTS_MS.len();
    let at = |ms| probe.started + Duration::from_millis(ms);
    assert_eq!(probe.delay(at(48), before), Some(Duration::from_millis(16)));
    assert_eq!(probe.delay(at(64), before), Some(Duration::ZERO));
    assert!(matches!(
        probe.observe(|| Some(EDITOR), || true),
        Observation::Verified(_)
    ));
    assert_eq!(probe.delay(probe.started + LIMIT, before), None);
}

#[test]
fn standalone_provisional_receiver_expires_even_without_a_generation_change() {
    use super::LIMIT;
    use std::time::{Duration, Instant};
    for active in [0, 99] {
        let stale = X11Focus { active, ..EDITOR };
        let mut client = KeyboardClient::track(71, Some(stale), 4).unwrap();
        let start = client.publication_started.unwrap();
        let deadline = start + LIMIT;
        assert!(client
            .at_generation(4, deadline - Duration::from_nanos(1))
            .is_some());
        assert!(client.at_generation(4, deadline).is_none());
        assert!(client.at_generation(5, deadline).is_none());

        // A matching owner first seen after expiry must not revive the binding.
        client.publication_started = Some(Instant::now() - LIMIT);
        assert!(client.confirm(4, || Some(EDITOR)).is_none());
        assert!(!client.still_pending(Some(stale)));
    }
}

#[test]
fn discovery_expiry_does_not_expire_an_announced_pid_or_a_verified_capture() {
    use super::LIMIT;
    use std::time::Instant;
    let missing_pid = X11Focus {
        pid: None,
        ..EDITOR
    };
    let waiting = KeyboardClient::track(71, Some(missing_pid), 4).unwrap();
    let later = Instant::now() + LIMIT;
    assert!(waiting
        .at_generation(4, later)
        .unwrap()
        .confirm(4, || Some(EDITOR))
        .is_some());
    assert!(waiting.at_generation(5, later).is_none());

    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let client = KeyboardClient::track(71, Some(stale), 4).unwrap();
    let deadline = client.publication_started.unwrap() + LIMIT;
    assert!(client.confirm(4, || Some(EDITOR)).is_some());
    let frozen = client.published();
    assert!(frozen.at_generation(4, deadline).is_some());
    assert!(frozen.at_generation(5, deadline).is_none());
    assert!(frozen.confirm(4, || Some(stale)).is_none());
}
