//! Real X11 focus changes and a private AT-SPI responder. No second
//! focused=1 is sent after the key is released.
use super::{editor_field, x11_focus, x11_keyboard_owner, KeyboardClient, TextAccess};
use crate::text_access::{InsertionTarget, Position, WindowListener, ACCESSIBLE, EDITABLE, TEXT};
use dbus::{
    blocking::{Connection as Bus, SyncConnection},
    channel::{MatchingReceiver, Sender},
    message::MatchRule,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Success,
    LateAnnouncement,
    SecondAnnouncement,
    Blur,
    Defunct,
    OtherWindow,
    OtherChild,
    SwitchBack,
    NewGrab,
}

fn editor_service(access: TextAccess, case: Case) -> Bus {
    let bus = Bus::new_session().unwrap();
    bus.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, conn| {
            assert_eq!(message.path().unwrap().to_string(), "/test/editor");
            let interface = message.interface().unwrap().to_string();
            let method = message.member().unwrap().to_string();
            let reply = match (interface.as_str(), method.as_str()) {
                (ACCESSIBLE, "GetState") => {
                    assert!(access.target.try_lock().is_ok());
                    if case == Case::NewGrab {
                        access.note_x11_grab(7);
                        access.finish_x11_grab(7);
                    }
                    let focus = match case {
                        Case::Blur => 0,
                        Case::Defunct => (1 << 12) | (1 << 6),
                        _ => 1 << 12,
                    };
                    message
                        .method_return()
                        .append1(vec![(1u32 << 7) | (1 << 8) | focus, 0])
                }
                (ACCESSIBLE, "GetRole") => message.method_return().append1(61u32),
                (ACCESSIBLE, "GetInterfaces") => {
                    message.method_return().append1(vec![TEXT, EDITABLE])
                }
                ("org.freedesktop.DBus.Properties", "Get") => {
                    message.method_return().append1(dbus::arg::Variant(0i32))
                }
                (TEXT, "GetNSelections") => message.method_return().append1(0i32),
                _ => panic!("unexpected editor call {interface}.{method}"),
            };
            conn.send(reply).unwrap();
            true
        }),
    );
    bus
}

// Pump both connections while the focus worker waits for ordered markers
// and GetState replies. No field mutex can be held across a round trip.
fn run_worker(
    keys: &impl Connection,
    watch: &WindowListener,
    bus: &Bus,
    work: impl FnOnce() + Send,
) {
    std::thread::scope(|scope| {
        let worker = scope.spawn(work);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !worker.is_finished() {
            assert!(Instant::now() < deadline, "focus worker did not finish");
            if let Some(event) = keys.poll_for_event().unwrap() {
                assert!(watch.dispatch(&event));
            }
            bus.process(Duration::from_millis(1)).unwrap();
        }
        worker.join().unwrap();
    });
}

pub(super) fn refocus(
    root: u32,
    history: u32,
    editor: u32,
    child: u32,
    focus: impl Fn(u32),
    publish: impl Fn(u32),
) {
    let bus = Arc::new(SyncConnection::new_session().unwrap());
    for case in [
        Case::Blur,
        Case::Defunct,
        Case::OtherWindow,
        Case::OtherChild,
        Case::SwitchBack,
        Case::NewGrab,
        Case::LateAnnouncement,
        Case::SecondAnnouncement,
        Case::Success,
    ] {
        focus(child);
        publish(editor);
        let access = TextAccess::default();
        access.enabled.store(true, Ordering::Release);
        let (keys, _) = x11rb::connect(None).unwrap();
        let watch = access.watch_active_window(&keys, root).unwrap();
        let service = editor_service(access.clone(), case);
        let generation = access.window_generation.load(Ordering::Acquire);
        let owner = x11_keyboard_owner().unwrap();
        let client = KeyboardClient::original(owner.pid, x11_focus(), generation).unwrap();
        let mut original = editor_field(&access, bus.clone(), owner, client);
        original.owner = service.unique_name().to_string();
        *access.target.lock().unwrap() = Some(original.clone());
        access.note_x11_grab(6);
        let frozen = InsertionTarget {
            access: access.clone(),
            target: original.clone(),
            position: Position {
                count: 0,
                caret: 0,
                selection: None,
            },
            window_generation: generation,
        };
        assert!(frozen.check_window().is_ok());
        focus(history);
        publish(history);
        keys.get_input_focus().unwrap().reply().unwrap();
        assert!(watch.dispatch(&keys.poll_for_event().unwrap().unwrap()));
        assert!(!original.alive.load(Ordering::Acquire));
        assert!(access.target.lock().unwrap().is_none());

        // The return activation happens while press 6 is still held.
        let signal = access.signal_epoch();
        focus(child);
        let late = matches!(case, Case::LateAnnouncement | Case::SecondAnnouncement);
        for xid in [0, history, 0] {
            publish(xid);
        }
        if !late {
            publish(editor);
        }
        run_worker(&keys, &watch, &service, || {
            let mut fresh = editor_field(&access, bus.clone(), owner, client);
            fresh.owner.clone_from(&original.owner);
            let mut initial = access.initial_keyboard_focus(owner.pid, signal, x11_focus, || {
                panic!("premature focus check")
            });
            assert!(
                initial.observed.is_none() && initial.client.is_none() && initial.probe.is_none()
            );
            assert!(initial.deferred.is_some());
            fresh.x11_window = None;
            fresh.keyboard_client = None;
            fresh.deferred_focus = initial.deferred;
            *initial.current = Some(fresh);
        });
        assert_eq!(access.status()["targetAvailable"], false);
        assert!(access.focused_target().is_err());
        assert!(access.capture_insertion().is_err());
        assert!(frozen.check_window().is_err());
        let wait = access.next_focus_wait(0);
        assert!(!wait.is_zero() && wait <= Duration::from_millis(20));
        access.finish_x11_grab(99);
        assert_eq!(access.next_focus_wait(0), wait);
        if late {
            publish(editor);
            keys.get_input_focus().unwrap().reply().unwrap();
            assert!(watch.dispatch(&keys.poll_for_event().unwrap().unwrap()));
            assert_eq!(access.status()["targetAvailable"], false);
            assert_eq!(access.next_focus_wait(0), wait);
            if case == Case::SecondAnnouncement {
                publish(editor);
                keys.get_input_focus().unwrap().reply().unwrap();
                assert!(watch.dispatch(&keys.poll_for_event().unwrap().unwrap()));
                assert!(access.target.lock().unwrap().is_none());
            }
        }
        match case {
            Case::OtherWindow => focus(history),
            Case::OtherChild => focus(editor),
            Case::SwitchBack => {
                publish(history);
                publish(editor);
            }
            _ => {}
        }
        access.finish_x11_grab(6);
        assert_eq!(access.status()["targetAvailable"], false);
        run_worker(&keys, &watch, &service, || {
            access.next_focus_wait(0);
        });
        let valid = matches!(case, Case::Success | Case::LateAnnouncement);
        assert_eq!(access.status()["targetAvailable"], valid, "{case:?}");
        assert!(frozen.check_window().is_err());
        assert!(frozen
            .insert("must not write", &AtomicBool::new(false))
            .is_err());
        if !valid {
            assert!(access.target.lock().unwrap().is_none(), "{case:?}");
            continue;
        }
        access.note_x11_grab(7);
        run_worker(&keys, &watch, &service, || {
            let next = access
                .capture_insertion()
                .expect("next press captures the fresh editor");
            assert!(!Arc::ptr_eq(&original.field, &next.target.field));
            assert!(next.check_window().is_ok());
        });
        access.finish_x11_grab(7);
    }
}

// A PID update on the client does not generate a root PropertyNotify.
// Advance only the test field's age, driving the production scheduler and
// capture path without sleeps or a second AT-SPI focus notification.
pub(super) fn late_pid(root: u32, publish_pid: impl Fn(), clear_pid: impl Fn()) {
    let pid = std::process::id();
    let bus = Arc::new(SyncConnection::new_session().unwrap());
    for expired in [true, false] {
        let access = TextAccess::default();
        access.enabled.store(true, Ordering::Release);
        let (keys, _) = x11rb::connect(None).unwrap();
        let watch = access.watch_active_window(&keys, root).unwrap();
        let service = editor_service(access.clone(), Case::Success);
        let generation = access.window_generation.load(Ordering::Acquire);
        let owner = service.unique_name().to_string();
        run_worker(&keys, &watch, &service, || {
            let mut initial =
                access.initial_keyboard_focus(pid, access.signal_epoch(), x11_focus, || {
                    panic!("no PID yet")
                });
            let client = initial.client.unwrap();
            let mut field = editor_field(
                &access,
                bus.clone(),
                client.expected_window().unwrap(),
                client,
            );
            field.owner.clone_from(&owner);
            field.x11_window = initial.observed.and_then(|sample| sample.owner());
            field.window_probe = initial.probe;
            assert!(field.window_probe.is_some() && field.x11_window.is_none());
            *initial.current = Some(field);
        });
        let tick = |ms| {
            run_worker(&keys, &watch, &service, || {
                {
                    let mut current = access.target.lock().unwrap();
                    let probe = current.as_mut().unwrap().window_probe.as_mut().unwrap();
                    probe.started = Instant::now() - Duration::from_millis(ms);
                }
                access.next_focus_wait(0);
            });
        };
        for ms in [4, 16, 48] {
            tick(ms);
            assert_eq!(access.status()["targetAvailable"], false);
            assert!(access.capture_insertion().is_err());
        }
        publish_pid();
        assert!(access.capture_insertion().is_err());
        tick(if expired { 80 } else { 64 });
        assert_eq!(access.window_generation.load(Ordering::Acquire), generation);
        assert_eq!(access.status()["targetAvailable"], !expired);
        if expired {
            assert!(access.capture_insertion().is_err());
        } else {
            access.note_x11_grab(1);
            run_worker(&keys, &watch, &service, || {
                let target = access.capture_insertion().expect("late PID verified");
                assert!(target.check_window().is_ok());
            });
            access.finish_x11_grab(1);
        }
        clear_pid();
    }
}
