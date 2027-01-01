use super::{InitialFocus, KeyboardClient, TextAccess, X11Focus, X11Window};

const EDITOR: X11Focus = X11Focus {
    previous: None,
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
    let mut probe = WindowProbe::for_incomplete_focus(71, Some(stale), epoch, epoch).unwrap();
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
    let cleared = X11Focus { active: 0, ..stale };
    assert!(!client.still_pending(Some(cleared)));
    assert!(client.confirm(1, || Some(cleared)).is_none());
    assert!(matches!(
        probe.observe(|| Some(cleared), || panic!("clear cannot authorize")),
        Observation::Missing
    ));
    assert!(matches!(
        probe.observe(|| Some(stale), || panic!("returned to previous WM client")),
        Observation::Changed
    ));
    for changed in [
        X11Focus {
            active: 98,
            ..stale
        },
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
        Observation::Verified(w) if w == EDITOR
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
fn completed_openbox_activation_during_metadata_requires_fresh_field_validation() {
    for grab in [false, true] {
        let access = TextAccess::default();
        let before = access.probe_epoch();
        // The PID, role, state and interface queries precede the first X11 read.
        access.active_window_changed();
        if grab {
            access.note_x11_grab(7);
            access.finish_x11_grab(7);
        }
        access.active_window_changed();
        let mut reads = 0;
        let mut checks = 0;
        let result = access.initial_keyboard_focus(
            71,
            before,
            || {
                reads += 1;
                Some(EDITOR)
            },
            || {
                checks += 1;
                Some(true)
            },
        );
        if grab {
            assert!(result.observed.is_none() && result.client.is_none());
            assert_eq!(checks, 0);
        } else {
            assert_eq!((reads, checks), (3, 1));
            let bound = result.client.unwrap();
            assert!(bound.is_published(2, EDITOR.owner()));
            drop(result);
            access.active_window_changed();
            assert!(bound
                .confirm(3, || panic!("post-publication notification"))
                .is_none());
        }
    }
}

#[test]
fn queued_activation_cannot_cross_a_later_switch_or_an_unfocused_gtk_reply() {
    for interference in 0..5 {
        let access = TextAccess::default();
        let signal = access.probe_epoch();
        let mut reads = 0;
        let result = access.initial_keyboard_focus(
            71,
            signal,
            || {
                reads += 1;
                if reads == 1 {
                    for _ in 0..7 {
                        access.active_window_changed();
                    }
                }
                if reads == 2 && interference == 0 {
                    access.active_window_changed();
                }
                if reads == 3 && interference == 1 {
                    return Some(X11Focus {
                        keyboard: 88,
                        ..EDITOR
                    });
                }
                Some(EDITOR)
            },
            || match interference {
                0 => panic!("switch after barrier"),
                2 => None,
                3 => Some(false),
                4 => {
                    access.note_x11_grab(2);
                    access.finish_x11_grab(2);
                    Some(true)
                }
                _ => Some(true),
            },
        );
        assert!(result.client.is_none() && result.observed.is_none());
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
        held: false,
        stream: 8,
        listening: true,
        window: 10,
        grab: 0,
    };
    let mut probe =
        WindowProbe::for_incomplete_focus(71, Some(stale), Some(before), Some(before)).unwrap();
    let mut client = KeyboardClient::track(71, Some(stale), before.window);
    let started = probe.started;
    let at = |ms| started + Duration::from_millis(ms);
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
    assert!(!client
        .unwrap()
        .is_published(announced.window, window.owner()));
    client = Some(client.unwrap().published());
    assert!(client
        .unwrap()
        .is_published(announced.window, window.owner()));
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
    let started = probe.started;
    let at = |ms| started + Duration::from_millis(ms);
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

#[test]
fn initial_openbox_clear_requires_two_stable_reads_of_the_same_receiver() {
    let crossing = X11Focus {
        previous: Some(0),
        ..EDITOR
    };
    let cleared = X11Focus {
        active: 0,
        previous: Some(99),
        ..EDITOR
    };
    let crossed_from_old = X11Focus {
        previous: Some(99),
        ..EDITOR
    };
    for first in [crossing, cleared, crossed_from_old, EDITOR] {
        let access = TextAccess::default();
        let mut reads = 0;
        let result = access.initial_keyboard_focus(
            71,
            access.probe_epoch(),
            || {
                reads += 1;
                if reads == 1 {
                    access.active_window_changed();
                    access.active_window_changed();
                    Some(first)
                } else {
                    Some(EDITOR)
                }
            },
            || Some(true),
        );
        assert_eq!(reads, 3);
        assert!(result.observed == Some(EDITOR));
        let bound = result.client.unwrap();
        assert!(bound.is_published(2, EDITOR.owner()));
        assert!(bound.confirm(3, || panic!("published")).is_none());
    }
    for (first, next, changes) in [
        (
            EDITOR,
            Some(X11Focus {
                keyboard: 40,
                ..EDITOR
            }),
            3,
        ),
        (EDITOR, None, 2),
        (
            X11Focus {
                pid: Some(72),
                ..EDITOR
            },
            Some(EDITOR),
            4,
        ),
        (
            X11Focus {
                active: 99,
                ..EDITOR
            },
            Some(X11Focus {
                active: 98,
                ..EDITOR
            }),
            4,
        ),
        (
            crossing,
            Some(X11Focus {
                client: 40,
                active: 40,
                ..EDITOR
            }),
            5,
        ),
        (crossing, None, 2),
        (cleared, Some(cleared), 2),
        (
            crossing,
            Some(X11Focus {
                keyboard: 34,
                ..EDITOR
            }),
            2,
        ),
        (
            crossing,
            Some(X11Focus {
                pid: Some(72),
                ..EDITOR
            }),
            2,
        ),
        (
            cleared,
            Some(X11Focus {
                client: 42,
                active: 42,
                ..EDITOR
            }),
            2,
        ),
    ] {
        let access = TextAccess::default();
        let mut initial = true;
        let result = access.initial_keyboard_focus(
            71,
            access.probe_epoch(),
            || {
                if std::mem::take(&mut initial) {
                    for _ in 0..changes {
                        access.active_window_changed();
                    }
                    Some(first)
                } else {
                    next
                }
            },
            || panic!("unverified receiver"),
        );
        assert!(result.client.is_none() && result.observed.is_none());
    }
}

#[test]
fn openbox_probe_needs_a_witnessed_clear_and_only_accepts_the_original_editor() {
    use super::{Observation, WindowProbe, LIMIT};
    let access = TextAccess::default();
    let epoch = access.probe_epoch();
    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let clear = X11Focus {
        active: 0,
        ..EDITOR
    };
    let mut probe = WindowProbe::for_incomplete_focus(71, Some(stale), epoch, epoch).unwrap();
    let unwitnessed = probe;
    access.active_window_changed();
    assert!(matches!(
        probe.observe(|| Some(clear), || panic!("clear")),
        Observation::Missing
    ));
    access.active_window_changed();
    assert!(unwitnessed
        .delay(probe.started, access.probe_epoch())
        .is_none());
    assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
    assert!(probe
        .delay(probe.started + LIMIT, access.probe_epoch())
        .is_none());
    let mut grab = access.probe_epoch().unwrap();
    grab.grab += 1;
    assert!(probe.delay(probe.started, Some(grab)).is_none());
    let mut stream = access.probe_epoch().unwrap();
    stream.stream += 1;
    assert!(probe.delay(probe.started, Some(stream)).is_none());
    for wrong in [
        None,
        Some(stale),
        Some(X11Focus {
            active: 77,
            ..EDITOR
        }),
        Some(X11Focus {
            previous: Some(77),
            ..EDITOR
        }),
        Some(X11Focus {
            keyboard: 34,
            ..EDITOR
        }),
        Some(X11Focus {
            client: 44,
            active: 44,
            ..EDITOR
        }),
        Some(X11Focus {
            pid: Some(72),
            ..EDITOR
        }),
    ] {
        assert!(matches!(
            probe.observe(|| wrong, || panic!("wrong receiver")),
            Observation::Changed
        ));
    }
    assert!(
        matches!(probe.observe(|| Some(EDITOR), || true), Observation::Verified(field) if field == EDITOR)
    );
    access.active_window_changed();
    assert!(probe.delay(probe.started, access.probe_epoch()).is_none());
}

#[test]
fn a_clear_consumes_the_event_but_never_removes_the_publication_deadline() {
    use super::LIMIT;
    let stale = X11Focus {
        active: 99,
        ..EDITOR
    };
    let client = KeyboardClient::track(71, Some(stale), 8).unwrap();
    let start = client.publication_started.unwrap();
    let pending = client.at_generation(9, start).unwrap();
    assert!(!pending.is_published(9, EDITOR.owner()));
    assert!(pending.at_generation(9, start + LIMIT).is_none());
    assert!(pending.at_generation(10, start).is_none());
    assert!(pending
        .confirm(9, || Some(X11Focus {
            active: 0,
            ..EDITOR
        }))
        .is_none());
    assert!(pending.confirm(9, || Some(EDITOR)).is_some());
    let published = pending.published();
    assert!(published.at_generation(9, start + LIMIT).is_some());
    assert!(published.at_generation(10, start).is_none());
}

#[test]
fn every_new_editor_is_proved_after_the_marker_independent_of_queue_depth() {
    for count in [0, 1, 2, 3, 4, 17, 513] {
        let access = TextAccess::default();
        let signal = access.signal_epoch();
        let mut reads = 0;
        let mut checks = 0;
        let result = access.initial_keyboard_focus(
            71,
            signal,
            || {
                assert!(access.target.try_lock().is_ok());
                reads += 1;
                if reads == 1 {
                    for _ in 0..count {
                        access.active_window_changed();
                    }
                    return Some(X11Focus {
                        previous: Some(99),
                        ..EDITOR
                    });
                }
                Some(EDITOR)
            },
            || {
                assert!(access.target.try_lock().is_ok());
                checks += 1;
                Some(true)
            },
        );
        assert_eq!((reads, checks), (3, 1));
        let bound = result.client.unwrap();
        assert!(bound.is_published(count, EDITOR.owner()));
        assert!(result.probe.is_none() && result.deferred.is_none());
        drop(result);
        access.active_window_changed();
        assert!(bound
            .confirm(count + 1, || panic!("published binding must be revoked"))
            .is_none());
    }
}

#[test]
fn queued_notifications_never_spend_a_new_probes_publication_allowance() {
    use super::Observation;
    for active in [0, 99] {
        let access = TextAccess::default();
        let signal = access.signal_epoch();
        let initial = X11Focus { active, ..EDITOR };
        let mut reads = 0;
        let mut probe = access
            .initial_keyboard_focus(
                71,
                signal,
                || {
                    reads += 1;
                    if reads == 1 {
                        for _ in 0..9 {
                            access.active_window_changed();
                        }
                    }
                    Some(initial)
                },
                || panic!("no announced editor"),
            )
            .probe
            .unwrap();
        assert_eq!(probe.epoch.window, 9);
        assert_eq!(reads, 2);
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
        assert!(
            matches!(probe.observe(|| Some(EDITOR), || true), Observation::Verified(f) if f == EDITOR)
        );
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_none());
    }
}

#[test]
fn backlog_cannot_hide_a_change_after_the_marker_even_when_the_same_editor_returns() {
    for substitute in [
        None,
        Some(X11Focus {
            keyboard: 35,
            ..EDITOR
        }),
        Some(X11Focus {
            client: 44,
            active: 44,
            ..EDITOR
        }),
        Some(X11Focus {
            pid: Some(72),
            ..EDITOR
        }),
        Some(X11Focus {
            pid: None,
            ..EDITOR
        }),
        Some(X11Focus {
            previous: Some(0),
            ..EDITOR
        }),
        Some(EDITOR),
    ] {
        for change_at in [2, 3] {
            let access = TextAccess::default();
            let signal = access.signal_epoch();
            for _ in 0..6 {
                access.active_window_changed();
            }
            let mut reads = 0;
            let result = access.initial_keyboard_focus(
                71,
                signal,
                || {
                    reads += 1;
                    if reads == change_at {
                        if substitute == Some(EDITOR) {
                            access.active_window_changed();
                            access.active_window_changed();
                        }
                        return substitute;
                    }
                    Some(EDITOR)
                },
                || Some(true),
            );
            assert!(result.client.is_none() && result.probe.is_none() && result.observed.is_none());
        }
    }
}

#[test]
fn announced_window_can_gain_its_pid_at_60ms_without_a_root_event() {
    use super::{Observation, ProbeEpoch, WindowProbe, LIMIT};
    use std::time::Duration;
    let epoch = ProbeEpoch {
        listening: true,
        ..TextAccess::default().probe_epoch().unwrap()
    };
    let missing = X11Focus {
        pid: None,
        ..EDITOR
    };
    let mut probe =
        WindowProbe::for_incomplete_focus(71, Some(missing), Some(epoch), Some(epoch)).unwrap();
    let start = probe.started;
    let delay =
        |probe: &WindowProbe, ms| probe.delay(start + Duration::from_millis(ms), Some(epoch));
    for ms in [4, 16, 48] {
        assert_eq!(delay(&probe, ms), Some(Duration::ZERO));
        assert!(matches!(
            probe.observe(|| Some(missing), || panic!("missing PID")),
            Observation::Missing
        ));
        probe.attempt += 1;
    }
    assert_eq!(delay(&probe, 60), Some(Duration::from_millis(4)));
    assert_eq!(delay(&probe, 64), Some(Duration::ZERO));
    assert!(
        matches!(probe.observe(|| Some(EDITOR), || true), Observation::Verified(editor) if editor == EDITOR)
    );
    assert!(probe.delay(start + LIMIT, Some(epoch)).is_none());
    assert!(probe
        .delay(
            start + Duration::from_millis(64),
            Some(ProbeEpoch {
                window: epoch.window + 1,
                ..epoch
            })
        )
        .is_none());
}

#[test]
fn notification_during_registration_keeps_only_a_read_only_probe() {
    use super::{Observation, LIMIT};

    let old = X11Focus {
        active: 99,
        ..EDITOR
    };
    let clear = X11Focus {
        active: 0,
        ..EDITOR
    };
    let crossing = X11Focus {
        previous: Some(99),
        ..clear
    };
    for (sample, changes, later) in [
        (old, 1, 0),
        (crossing, 0, 2),
        (crossing, 1, 1),
        (crossing, 2, 0),
        (clear, 1, 1),
        (
            X11Focus {
                previous: Some(0),
                ..EDITOR
            },
            2,
            0,
        ),
        (
            X11Focus {
                previous: Some(99),
                ..EDITOR
            },
            1,
            0,
        ),
    ] {
        let access = TextAccess::default();
        let mut count = 0;
        let focus = access.initial_keyboard_focus(
            71,
            access.signal_epoch(),
            || {
                count += 1;
                if count == 1 {
                    return Some(old);
                }
                for _ in 0..changes {
                    access.active_window_changed();
                }
                Some(sample)
            },
            || panic!("publication cannot prove the field"),
        );
        assert_eq!(count, 2);
        let mut probe = focus.probe.unwrap();
        assert!(focus.observed.and_then(X11Focus::owner).is_none());
        assert!(!focus.client.unwrap().is_published(changes, EDITOR.owner()));
        drop(focus);
        for _ in 0..later {
            access.active_window_changed();
        }
        assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
        assert!(probe
            .delay(probe.started + LIMIT, access.probe_epoch())
            .is_none());
        let mut fresh = [Some(EDITOR), Some(EDITOR)].into_iter();
        assert!(matches!(
            probe.observe(|| fresh.next().unwrap(), || true),
            Observation::Verified(value) if value == EDITOR
        ));
        assert_eq!(fresh.len(), 0);
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_none());
    }
}

#[test]
fn a_registration_race_never_reanchors_a_different_receiver() {
    let old = X11Focus {
        active: 99,
        ..EDITOR
    };
    let clear = X11Focus {
        active: 0,
        previous: Some(99),
        ..EDITOR
    };
    for (sample, changes, press) in [
        (X11Focus { pid: None, ..clear }, 1, false),
        (
            X11Focus {
                pid: Some(72),
                ..clear
            },
            1,
            false,
        ),
        (
            X11Focus {
                keyboard: 34,
                ..clear
            },
            1,
            false,
        ),
        (
            X11Focus {
                client: 42,
                ..clear
            },
            1,
            false,
        ),
        (
            X11Focus {
                previous: Some(77),
                ..clear
            },
            1,
            false,
        ),
        (old, 2, false),
        (clear, 3, false),
        (clear, 1, true),
    ] {
        let access = TextAccess::default();
        let mut initial = true;
        let focus = access.initial_keyboard_focus(
            71,
            access.signal_epoch(),
            || {
                if std::mem::take(&mut initial) {
                    return Some(old);
                }
                for _ in 0..changes {
                    access.active_window_changed();
                }
                if press {
                    access.note_x11_grab(8);
                    access.finish_x11_grab(8);
                }
                Some(sample)
            },
            || panic!("conflicting receiver"),
        );
        assert!(focus.probe.is_none() && focus.client.is_none() && focus.observed.is_none());
    }
}

#[test]
fn a_clear_already_drained_by_the_marker_cannot_fund_a_later_switch() {
    use super::Observation;
    let history = X11Focus {
        active: 99,
        ..EDITOR
    };
    let clear = X11Focus {
        active: 0,
        ..EDITOR
    };
    for registration in [
        clear,
        X11Focus {
            previous: Some(0),
            ..EDITOR
        },
    ] {
        let access = TextAccess::default();
        let mut initial = true;
        let focus = access.initial_keyboard_focus(
            71,
            access.signal_epoch(),
            || {
                if std::mem::take(&mut initial) {
                    access.active_window_changed();
                    Some(history)
                } else {
                    Some(registration)
                }
            },
            || panic!("unpublished receiver"),
        );
        let mut probe = focus.probe.unwrap();
        assert!(focus.observed.and_then(X11Focus::owner).is_none());
        drop(focus);
        if registration == clear {
            assert!(matches!(
                probe.observe(|| Some(clear), || panic!("still no owner")),
                Observation::Missing
            ));
        }
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_none());
    }
}
