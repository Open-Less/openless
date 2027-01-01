mod held_grab;

use super::{KeyboardClient, Observation, TextAccess, WindowProbe};
use crate::active_window::{
    read_keyboard_client, read_window_property, x11_focus, x11_keyboard_owner, PropertyError,
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ConnectionExt, CreateWindowAux, InputFocus, PropMode, WindowClass,
    },
    wrapper::ConnectionExt as _,
};

#[test]
#[ignore = "requires a private Xvfb display without a window manager"]
fn real_property_replies_distinguish_late_registration_from_errors() {
    assert_eq!(std::env::var("OPENLESS_PRIVATE_XVFB").as_deref(), Ok("1"));
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let active = b"_NET_ACTIVE_WINDOW";
    let owner = b"_NET_WM_PID";
    assert!(matches!(
        read_window_property(&conn, root, active, AtomEnum::WINDOW),
        Ok(None)
    ));
    let atom = |name: &[u8]| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let active_atom = atom(active);
    let pid_atom = atom(owner);
    let pid = std::process::id();
    let editor = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        editor,
        root,
        0,
        0,
        100,
        80,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.map_window(editor).unwrap().check().unwrap();
    conn.set_input_focus(InputFocus::POINTER_ROOT, editor, x11rb::CURRENT_TIME)
        .unwrap()
        .check()
        .unwrap();
    let publish = |client| {
        conn.change_property32(
            PropMode::REPLACE,
            root,
            active_atom,
            AtomEnum::WINDOW,
            &[client],
        )
        .unwrap()
        .check()
        .unwrap()
    };
    let write_pid = |kind: AtomEnum, values: &[u32]| {
        conn.change_property32(PropMode::REPLACE, editor, pid_atom, kind, values)
            .unwrap()
            .check()
            .unwrap()
    };
    let read_pid = || read_window_property(&conn, editor, owner, AtomEnum::CARDINAL);
    let access = TextAccess::default();
    let epoch = access.probe_epoch();
    let pending = || WindowProbe::for_incomplete_focus(pid, x11_focus(), epoch, epoch);

    publish(editor);
    assert!(matches!(read_pid(), Ok(None)));
    assert!(x11_keyboard_owner().is_none());
    let mut delayed = pending().expect("actual missing PID can be checked again");
    for (kind, values) in [
        (AtomEnum::WINDOW, &[pid][..]),
        (AtomEnum::CARDINAL, &[pid, pid][..]),
    ] {
        write_pid(kind, values);
        assert!(matches!(read_pid(), Err(PropertyError::Invalid)));
        assert!(pending().is_none());
        assert!(matches!(
            delayed.observe(x11_focus, || panic!("malformed property")),
            Observation::Changed
        ));
    }
    conn.change_property8(
        PropMode::REPLACE,
        editor,
        pid_atom,
        AtomEnum::CARDINAL,
        &[1],
    )
    .unwrap()
    .check()
    .unwrap();
    assert!(matches!(read_pid(), Err(PropertyError::Invalid)));
    assert!(pending().is_none());
    write_pid(AtomEnum::CARDINAL, &[0]);
    assert!(pending().is_none());

    // Simulate a fresh activation, first without a PID, then without the WM hint.
    conn.delete_property(editor, pid_atom)
        .unwrap()
        .check()
        .unwrap();
    held_grab::late_pid(
        root,
        || write_pid(AtomEnum::CARDINAL, &[pid]),
        || {
            conn.delete_property(editor, pid_atom)
                .unwrap()
                .check()
                .unwrap()
        },
    );
    println!(
        "PASS X11 late PID through focus worker and capture after 48ms, expiry at 80ms rejected"
    );
    let mut fresh = pending().unwrap();
    write_pid(AtomEnum::CARDINAL, &[pid]);
    assert!(
        matches!(fresh.observe(x11_focus, || true),Observation::Verified(w) if w.pid == Some(pid) && w.client == editor)
    );
    assert!(pending().is_none());
    publish(0);
    assert!(x11_keyboard_owner().is_none());
    let mut awaiting_wm = pending().unwrap();
    publish(editor);
    access.active_window_changed();
    assert!(awaiting_wm
        .delay(awaiting_wm.started, access.probe_epoch())
        .is_some());
    assert!(
        matches!(awaiting_wm.observe(x11_focus, || true),Observation::Verified(w) if w.pid == Some(pid) && w.client == editor)
    );

    // A GTK key receiver can be a child with no WM properties of its own.
    // The initial publication can land before the AT-SPI handler returns.
    let child = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        child,
        editor,
        0,
        0,
        60,
        40,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.map_window(child).unwrap().check().unwrap();
    publish(0);
    conn.set_input_focus(InputFocus::POINTER_ROOT, child, x11rb::CURRENT_TIME)
        .unwrap()
        .check()
        .unwrap();
    {
        let delete_active = || {
            conn.delete_property(root, active_atom)
                .unwrap()
                .check()
                .unwrap()
        };
        let absent_access = TextAccess::default();
        let initial = absent_access.probe_epoch();
        delete_active();
        assert!(matches!(
            read_window_property(&conn, root, active, AtomEnum::WINDOW),
            Ok(None)
        ));
        let absent = x11_focus().expect("absent WM hint preserves the keyboard ancestry");
        assert_eq!(
            (absent.keyboard, absent.client, absent.pid),
            (child, editor, Some(pid))
        );
        assert!(absent.owner().is_none());
        assert!(x11_keyboard_owner().is_none());
        let client = KeyboardClient::original(pid, Some(absent), 0).unwrap();
        let mut probe =
            WindowProbe::for_incomplete_focus(pid, Some(absent), initial, initial).unwrap();
        assert!(client.confirm(0, x11_focus).is_none());
        assert!(matches!(
            probe.observe(x11_focus, || panic!("no announced owner")),
            Observation::Missing
        ));
        publish(editor);
        absent_access.active_window_changed();
        assert!(probe
            .delay(probe.started, absent_access.probe_epoch())
            .is_some());
        assert!(matches!(client.confirm(1, x11_focus), Some(w) if w.xid == editor && w.pid == pid));
        assert!(
            matches!(probe.observe(x11_focus, || true), Observation::Verified(w) if w.client == editor && w.pid == Some(pid))
        );
        assert!(client.confirm(2, x11_focus).is_none());

        for (kind, values) in [
            (AtomEnum::CARDINAL, &[editor][..]),
            (AtomEnum::WINDOW, &[editor, editor][..]),
        ] {
            conn.change_property32(PropMode::REPLACE, root, active_atom, kind, values)
                .unwrap()
                .check()
                .unwrap();
            assert!(matches!(
                read_window_property(&conn, root, active, AtomEnum::WINDOW),
                Err(PropertyError::Invalid)
            ));
            assert!(x11_focus().is_none());
            assert!(pending().is_none());
            assert!(read_keyboard_client(&conn, root, 0).is_none());
        }

        delete_active();
        let anchor = x11_focus().unwrap();
        assert!(anchor == absent);
        let other = KeyboardClient::original(pid, Some(anchor), 0).unwrap();
        let mut waiting =
            WindowProbe::for_incomplete_focus(pid, Some(anchor), initial, initial).unwrap();
        publish(child);
        assert!(read_keyboard_client(&conn, root, 0).is_none());
        assert!(other.confirm(1, x11_focus).is_none());
        assert!(matches!(
            waiting.observe(x11_focus, || panic!("different announced client")),
            Observation::Changed
        ));
        publish(0);
        println!("PASS X11 absent active property");
    }
    let before = access.probe_epoch();
    let provisional = x11_focus().expect("PID-bearing parent of the keyboard XID");
    assert!(provisional.owner().is_none());
    assert_eq!(
        (provisional.keyboard, provisional.client, provisional.pid),
        (child, editor, Some(pid))
    );
    let first_hint = read_window_property(&conn, root, active, AtomEnum::WINDOW)
        .unwrap()
        .unwrap();
    assert_eq!(first_hint, 0);
    publish(editor);
    let crossing = read_keyboard_client(&conn, root, first_hint);
    let published = crossing.unwrap();
    assert_eq!(published.previous, Some(0));
    assert!(published.announced());
    assert!(published.settled() == x11_focus().unwrap());
    // A different connection may see PropertyNotify later than GetProperty.
    // Exercise that ordering with real XIDs and a real keyboard receiver.
    let notified = TextAccess::default();
    let mut queries = 0;
    let super::InitialFocus { client: bound, .. } = notified.initial_keyboard_focus(
        pid,
        notified.probe_epoch(),
        || {
            let sample = x11_focus();
            queries += 1;
            if queries == 1 {
                notified.active_window_changed();
            }
            sample
        },
        || Some(true),
    );
    assert_eq!(queries, 3);
    let bound = bound.expect("matching field after a crossing initial notification");
    assert!(matches!(bound.confirm(1, x11_focus), Some(w) if w.xid == editor && w.pid == pid));
    assert!(bound.confirm(2, x11_focus).is_none());
    let original = KeyboardClient::original(pid, Some(provisional), 0).unwrap();
    assert!(matches!(original.confirm(1, x11_focus), Some(w) if w.xid == editor && w.pid == pid));
    access.active_window_changed();
    let mut late =
        WindowProbe::for_incomplete_focus(pid, Some(provisional), before, access.probe_epoch())
            .expect("the original client was published once");
    assert!(
        matches!(late.observe(x11_focus, || true), Observation::Verified(w) if w.client == editor && w.pid == Some(pid))
    );
    activation_ordering(&conn, root, editor, child, pid_atom, publish);
    listener_lifecycle(root);
    final_capture_interleaving(|| {
        conn.set_input_focus(InputFocus::POINTER_ROOT, editor, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
    });
    assert!(original.confirm(1, x11_focus).is_none());
    assert!(bound.confirm(1, x11_focus).is_none());
    println!("PASS X11 announced editor crossing one initial event and refusing a different child");
    assert!(matches!(
        late.observe(x11_focus, || panic!("keyboard child changed")),
        Observation::Changed
    ));
    access.active_window_changed();
    assert!(WindowProbe::for_incomplete_focus(
        pid,
        Some(provisional),
        before,
        access.probe_epoch()
    )
    .is_none());
    println!("PASS X11 keyboard child, first parent publication and changed child refusal");

    conn.destroy_window(editor).unwrap().check().unwrap();
    assert!(matches!(read_pid(), Err(PropertyError::Query)));
    assert!(pending().is_none());
    println!("PASS X11 late PID, first WM publication, malformed properties and destroyed window");
}

fn editor_field(
    access: &TextAccess,
    bus: std::sync::Arc<dbus::blocking::SyncConnection>,
    owner: super::X11Window,
    client: KeyboardClient,
) -> super::super::NativeTarget {
    use std::sync::{atomic::AtomicBool, Arc};
    use std::time::Instant;
    super::super::NativeTarget {
        connection: bus,
        owner: String::new(),
        path: dbus::Path::new("/test/editor").unwrap(),
        x11_window: Some(owner),
        keyboard_client: Some(client),
        native_x11: true,
        window_probe: None,
        deferred_focus: None,
        checking_focus: false,
        captured: Instant::now(),
        epoch: 0,
        generation: access.generation.clone(),
        enabled: access.enabled.clone(),
        program: "fixture".into(),
        editable: true,
        alive: Arc::new(AtomicBool::new(true)),
        field: Arc::new(()),
        grab: None,
        blurred: None,
    }
}

// Interleave a background accessibility notification between the last X11
// sample and publication of the frozen target. Use a rendezvous, not sleeps.
fn final_capture_interleaving(change_child: impl Fn()) {
    use super::super::{background_access_update, changed, KeyboardGrab};
    use std::sync::{atomic::Ordering, mpsc, Arc};
    use std::time::{Duration, Instant};

    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    enum Signal {
        Background,
        OtherField,
        AnotherGrab,
        WindowSwitch,
        Timeout,
        OtherChild,
    }
    use Signal::*;
    let bus = Arc::new(dbus::blocking::SyncConnection::new_session().unwrap());
    for signal in [
        Background,
        OtherField,
        AnotherGrab,
        WindowSwitch,
        Timeout,
        OtherChild,
    ] {
        let access = TextAccess::default();
        access.enabled.store(true, Ordering::Release);
        let owner = x11_keyboard_owner().unwrap();
        let mut field = editor_field(
            &access,
            bus.clone(),
            owner,
            KeyboardClient::track(owner.pid, x11_focus(), 0).unwrap(),
        );
        field.alive.store(false, Ordering::Release);
        field.grab = Some(KeyboardGrab::Held(1));
        field.blurred = Some(Instant::now());
        *access.target.lock().unwrap() = Some(field.clone());
        access.note_x11_grab(1);
        let serial = access.grabs.lock().unwrap().serial();
        let mut reads = 0;
        let mut waits = 0;
        let (tx, rx) = mpsc::channel();
        let worker = access.clone();
        let result = std::thread::scope(|scope| {
            scope.spawn(move || {
                rx.recv_timeout(Duration::from_secs(2))
                    .expect("capture waited for classification");
                if signal == Timeout {
                    return;
                }
                if signal == WindowSwitch {
                    worker.active_window_changed();
                    return;
                }
                if signal == AnotherGrab {
                    worker.note_x11_grab(2);
                }
                // Use the production classifier with an injected GUI sender.
                // The keyboard window and process data come from the X server.
                let editor = worker
                    .target
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .keyboard_client
                    .unwrap();
                let gui = owner.pid.wrapping_add(1);
                let window = editor.expected_window();
                assert!(background_access_update(gui, Some(gui), window, || {
                    editor.confirm(worker.window_generation.load(Ordering::Acquire), x11_focus)
                }));
                let mut guard = worker.target.lock().unwrap();
                let live = guard.as_mut().unwrap();
                if signal == OtherField {
                    live.field = Arc::new(());
                }
                live.retain_background_target(window);
                assert!(!live.alive.load(Ordering::Acquire));
                worker.focus_changed.notify_all();
            });
            access.confirm_capture(
                &field,
                serial,
                0,
                Some(owner),
                |client, generation| {
                    reads += 1;
                    if signal == OtherChild && reads == 2 {
                        change_child();
                    }
                    let sampled = client
                        .unwrap()
                        .confirm(generation, x11_focus)
                        .ok_or_else(changed)?;
                    if reads == 1 {
                        let mut guard = access.target.try_lock().expect("read must be unlocked");
                        assert!(guard.as_mut().unwrap().begin_focus_check().is_some());
                    }
                    Ok(Some(sampled))
                },
                || {
                    waits += 1;
                    tx.send(()).unwrap();
                },
            )
        });
        assert_eq!(waits, 1, "{signal:?}");
        assert_eq!(
            reads,
            if matches!(signal, Background | OtherChild) {
                2
            } else {
                1
            },
            "{signal:?}"
        );
        assert_eq!(result.is_ok(), signal == Background, "{signal:?}");
    }
    println!("PASS X11 focus classification during final capture: same editor only, changed field, grab, generation, timeout and child rejected");
}

// A real, different top-level XID with the same PID makes any PID-only
// recovery observable. Keep the original child focused throughout activation.
fn activation_ordering(
    conn: &impl Connection,
    root: u32,
    editor: u32,
    child: u32,
    pid_atom: u32,
    publish: impl Fn(u32),
) {
    use super::super::{InsertionTarget, Position};
    use super::InitialFocus;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use x11rb::protocol::Event;

    let history = conn.generate_id().unwrap();
    conn.create_window(
        0,
        history,
        root,
        0,
        0,
        80,
        40,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.map_window(history).unwrap().check().unwrap();
    let pid = std::process::id();
    conn.change_property32(
        PropMode::REPLACE,
        history,
        pid_atom,
        AtomEnum::CARDINAL,
        &[pid],
    )
    .unwrap()
    .check()
    .unwrap();
    let focus = |window| {
        conn.set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap()
    };
    focus(history);
    publish(history);
    assert!(x11_keyboard_owner().is_some_and(|w| w.xid == history));
    focus(child);
    let stale = x11_focus().expect("keyboard moved before WM published the editor");
    assert_eq!(
        (stale.keyboard, stale.client, stale.active),
        (child, editor, history)
    );
    assert!(stale.owner().is_none() && x11_keyboard_owner().is_none());
    let access = TextAccess::default();
    let epoch = access.probe_epoch();
    let mut probe = WindowProbe::for_incomplete_focus(pid, Some(stale), epoch, epoch).unwrap();
    let provisional = KeyboardClient::track(pid, Some(stale), 0).unwrap();
    assert!(provisional.confirm(0, x11_focus).is_none());
    assert!(matches!(
        probe.observe(x11_focus, || panic!("stale")),
        Observation::Missing
    ));
    publish(editor);
    let direct = read_keyboard_client(conn, root, history).unwrap();
    assert_eq!(direct.previous, Some(history));
    assert!(direct.announced() && direct.settled() == x11_focus().unwrap());
    assert!(matches!(
        probe.observe(x11_focus, || true),
        Observation::Verified(w) if w.client == editor && w.pid == Some(pid)
    ));
    assert!(provisional.confirm(1, x11_focus).is_some());
    focus(editor);
    assert!(provisional.confirm(1, x11_focus).is_none());
    focus(history);
    publish(history);
    assert!(provisional.confirm(1, x11_focus).is_none());
    focus(child);
    publish(editor);
    assert!(provisional.confirm(2, x11_focus).is_none());
    println!("PASS X11 stale nonzero active window, exact GTK child and same-PID switch refusal");

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Late,
        Openbox,
        QueuedOpenbox,
        DuringRead,
        SwitchAfterBarrier,
        InitialMap,
        Burst,
        Replaced,
        WrongPid,
        Grab,
        Child,
        Switch,
        Twice,
    }
    let bus = std::sync::Arc::new(dbus::blocking::SyncConnection::new_session().unwrap());
    for case in [
        Case::Late,
        Case::Openbox,
        Case::QueuedOpenbox,
        Case::DuringRead,
        Case::SwitchAfterBarrier,
        Case::InitialMap,
        Case::Burst,
        Case::Replaced,
        Case::WrongPid,
        Case::Grab,
        Case::Child,
        Case::Switch,
        Case::Twice,
    ] {
        focus(child);
        let active_atom = conn
            .intern_atom(true, b"_NET_ACTIVE_WINDOW")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        if case == Case::InitialMap {
            conn.delete_property(root, active_atom)
                .unwrap()
                .check()
                .unwrap();
        } else {
            publish(history);
        }
        let (keys, _) = x11rb::connect(None).unwrap();
        let access = TextAccess::default();
        access.enabled.store(true, Ordering::Release);
        let watch = access.watch_active_window(&keys, root).unwrap();
        let registered = access.window_generation.load(Ordering::Acquire);
        assert_eq!(registered, 1);
        let before = access.probe_epoch();
        let backlog: &[u32] = match case {
            Case::Late => &[editor],
            Case::Openbox | Case::QueuedOpenbox | Case::DuringRead => &[0, editor],
            Case::Twice => &[editor, editor],
            Case::InitialMap => &[history, 0, editor],
            _ => &[editor, 0, history, 0, editor],
        };
        let changes = backlog.len() as u64;
        let announced = registered + changes;
        let mut hint = None;
        for (index, &xid) in backlog.iter().enumerate() {
            if matches!(
                (case, index),
                (Case::Openbox, 1) | (Case::DuringRead, 0) | (Case::InitialMap, 1)
            ) {
                hint = read_window_property(conn, root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)
                    .unwrap();
                assert_eq!(hint, Some(if case == Case::Openbox { 0 } else { history }));
            }
            publish(xid);
        }
        let mut crossing = hint.map(|previous| {
            let sample = read_keyboard_client(conn, root, previous).unwrap();
            assert!(sample.announced() && sample.previous == Some(previous));
            sample
        });
        let valid = matches!(
            case,
            Case::Late
                | Case::Openbox
                | Case::QueuedOpenbox
                | Case::DuringRead
                | Case::Twice
                | Case::InitialMap
                | Case::Burst
        );
        // Hold the real notification until the focus worker has read the
        // announced owner and sent its marker. Dispatch in server order.
        let (checking, checked) = std::sync::mpsc::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        let bound = std::thread::scope(|scope| {
            let access = &access;
            let bus = &bus;
            let reader = scope.spawn(move || {
                let mut reads = 0;
                let mut checks = 0;
                let InitialFocus {
                    mut current,
                    client,
                    observed,
                    ..
                } = access.initial_keyboard_focus(
                    pid,
                    before,
                    || {
                        reads += 1;
                        let sample = crossing.take().or_else(x11_focus);
                        if matches!(case, Case::QueuedOpenbox | Case::Burst) && reads == 1 {
                            let owner = sample.unwrap();
                            assert!(owner.announced() && owner.previous.is_none());
                            assert_eq!(
                                access.window_generation.load(Ordering::Acquire),
                                registered
                            );
                        }
                        sample
                    },
                    || {
                        checks += 1;
                        if case == Case::SwitchAfterBarrier {
                            checking.send(()).unwrap();
                            paused.recv_timeout(Duration::from_secs(2)).unwrap();
                        }
                        Some(true)
                    },
                );
                if let Some(client) = client {
                    assert_eq!((reads, checks), (3, 1));
                    *current = Some(editor_field(
                        access,
                        bus.clone(),
                        observed.unwrap().owner().unwrap(),
                        client,
                    ));
                }
                client
            });
            let read_through_marker = |notifications: u64| {
                let deadline = Instant::now() + Duration::from_secs(2);
                let mut events = Vec::new();
                loop {
                    assert!(Instant::now() < deadline, "missing marker {case:?}");
                    let Some(event) = keys.poll_for_event().unwrap() else {
                        std::thread::yield_now();
                        continue;
                    };
                    let marker = matches!(event, Event::ClientMessage(_));
                    assert!(marker || matches!(event, Event::PropertyNotify(_)));
                    events.push(event);
                    if marker {
                        break;
                    }
                }
                assert_eq!(events.len() as u64, notifications + 1, "{case:?}");
                events
            };
            let events = read_through_marker(changes);
            assert!(access.target.try_lock().unwrap().is_none());
            assert_eq!(access.status()["targetAvailable"], false);
            assert!(!reader.is_finished());
            match case {
                Case::Grab => {
                    access.note_x11_grab(3);
                    access.finish_x11_grab(3);
                }
                Case::Replaced => {
                    let (replacement, _) = x11rb::connect(None).unwrap();
                    let _listener = access.watch_active_window(&replacement, root).unwrap();
                }
                Case::WrongPid => {
                    conn.change_property32(
                        PropMode::REPLACE,
                        editor,
                        pid_atom,
                        AtomEnum::CARDINAL,
                        &[pid + 1],
                    )
                    .unwrap()
                    .check()
                    .unwrap();
                }
                Case::Child => focus(editor),
                Case::Switch => {
                    focus(history);
                    publish(history);
                }
                _ => {}
            }
            for event in events {
                assert!(watch.dispatch(&event));
            }
            if valid || case == Case::SwitchAfterBarrier {
                // Any switch after the first marker invalidates the claim,
                // even when the receiver returns before the second read.
                let queued = if case == Case::SwitchAfterBarrier {
                    checked.recv_timeout(Duration::from_secs(2)).unwrap();
                    focus(history);
                    publish(history);
                    focus(child);
                    publish(editor);
                    resume.send(()).unwrap();
                    2
                } else {
                    0
                };
                for event in read_through_marker(queued) {
                    assert!(watch.dispatch(&event));
                }
            }
            reader.join().unwrap()
        });
        if case == Case::WrongPid {
            conn.change_property32(
                PropMode::REPLACE,
                editor,
                pid_atom,
                AtomEnum::CARDINAL,
                &[pid],
            )
            .unwrap()
            .check()
            .unwrap();
        }
        assert_eq!(bound.is_some(), valid, "{case:?}");
        assert_eq!(access.status()["targetAvailable"], valid);
        if let Some(client) = bound {
            let owner = x11_keyboard_owner().unwrap();
            assert!(client.is_published(announced, Some(owner)));
            assert!(client.confirm(announced, x11_focus).is_some());
            access.note_x11_grab(4);
            let frozen = InsertionTarget {
                access: access.clone(),
                target: access.target.lock().unwrap().clone().unwrap(),
                position: Position {
                    count: 0,
                    caret: 0,
                    selection: None,
                },
                window_generation: announced,
            };
            assert!(frozen.check_window().is_ok());
            publish(editor);
            keys.get_input_focus().unwrap().reply().unwrap();
            assert!(watch.dispatch(&keys.poll_for_event().unwrap().unwrap()));
            assert!(access.target.lock().unwrap().is_none());
            assert_eq!(access.status()["targetAvailable"], false);
            assert!(access.capture_insertion().is_err());
            assert!(frozen.check_window().is_err());
            assert_eq!(
                access.window_generation.load(Ordering::Acquire),
                announced + 1
            );
            assert!(client.confirm(announced + 1, x11_focus).is_none());
            assert!(access.check_window(Some(owner), announced).is_err());
        }
    }
    openbox_probe(conn, root, history, editor, &publish);
    held_grab::refocus(root, history, editor, child, focus, &publish);
    println!("PASS X11 arbitrary initial backlog, rebased probe and held publication with strict post-marker refusal");
    println!("PASS X11 held-grab refocus: old capture rejected, next press verified, intervening changes refused");
    conn.destroy_window(history).unwrap().check().unwrap();
    assert!(matches!(
        read_window_property(conn, history, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW),
        Err(PropertyError::Query)
    ));
    assert!(read_keyboard_client(conn, history, editor).is_none());
    println!("PASS X11 queued PropertyNotify before publication, second event, grab, switch and child refusal");
}

// Keep the server's focus and XIDs unchanged. Revocation must come from the
// listener lifetime alone, even if the editor looks identical after a gap.
fn listener_lifecycle(root: u32) {
    use super::super::{InsertionTarget, Position};
    use std::sync::{atomic::Ordering, Arc};
    use x11rb::protocol::xproto::{ChangeWindowAttributesAux, EventMask};

    let bus = Arc::new(dbus::blocking::SyncConnection::new_session().unwrap());
    let access = TextAccess::default();
    access.enabled.store(true, Ordering::Release);
    let owner = x11_keyboard_owner().unwrap();
    let freeze = || {
        let generation = access.window_generation.load(Ordering::Acquire);
        let client = KeyboardClient::track(owner.pid, x11_focus(), generation).unwrap();
        let target = editor_field(&access, bus.clone(), owner, client);
        *access.target.lock().unwrap() = Some(target.clone());
        assert_eq!(access.status()["targetAvailable"], true);
        InsertionTarget {
            access: access.clone(),
            target,
            position: Position {
                count: 0,
                caret: 0,
                selection: None,
            },
            window_generation: generation,
        }
    };
    let revoked = |frozen: InsertionTarget| {
        assert!(frozen.check_window().is_err());
        assert!(!frozen.target.alive.load(Ordering::Acquire));
        assert_eq!(access.status()["targetAvailable"], false);
        assert!(access.capture_insertion().is_err());
    };

    let (keys, _) = x11rb::connect(None).unwrap();
    keys.change_window_attributes(
        root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
    )
    .unwrap()
    .check()
    .unwrap();
    let standalone = freeze();
    let first = access.watch_active_window(&keys, root).unwrap();
    revoked(standalone);
    let mask = keys
        .get_window_attributes(root)
        .unwrap()
        .reply()
        .unwrap()
        .your_event_mask;
    assert_eq!(
        mask,
        EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE
    );

    let previous = freeze();
    let (new_keys, _) = x11rb::connect(None).unwrap();
    let replacement = access.watch_active_window(&new_keys, root).unwrap();
    revoked(previous);
    let active = freeze();
    drop(first);
    assert!(active.check_window().is_ok());
    drop(replacement);
    revoked(active);
    assert!(access.probe_epoch().is_none());

    // Fcitx5 succeeds during reconnect backoff, with no X11 worker left
    // to call handoff. The old receiver must stay revoked across this gap.
    let gap = access.window_generation.load(Ordering::Acquire);
    access.fcitx5_hotkeys_applied();
    assert!(access.check_window(Some(owner), gap).is_err());
    assert!(access.capture_insertion().is_err());
    let fresh =
        access.initial_keyboard_focus(owner.pid, access.probe_epoch(), x11_focus, || Some(true));
    assert!(fresh.client.is_some());
    drop(fresh);
    let direct = freeze();
    access.fcitx5_hotkeys_applied();
    assert!(direct.check_window().is_ok());

    let (reconnected, _) = x11rb::connect(None).unwrap();
    let listener = access.watch_active_window(&reconnected, root).unwrap();
    revoked(direct);
    let before_handoff = freeze();
    listener.handoff();
    revoked(before_handoff);
    let fresh =
        access.initial_keyboard_focus(owner.pid, access.probe_epoch(), x11_focus, || Some(true));
    assert!(fresh.client.is_some());
    drop(fresh);
    let fcitx = freeze();
    let (returned, _) = x11rb::connect(None).unwrap();
    let _watch = access.watch_active_window(&returned, root).unwrap();
    revoked(fcitx);
    println!(
        "PASS X11 listener replacement, disconnect, Fcitx5 handoff and root mask preservation"
    );
}

// Drive the same probe verification and field publication as the AT-SPI
// worker. The fixture supplies the GTK focus reply and controls WM timing.
fn openbox_probe(
    conn: &impl Connection,
    root: u32,
    history: u32,
    editor: u32,
    publish: impl Fn(u32),
) {
    use std::sync::{atomic::Ordering, Arc};
    use std::time::{Duration, Instant};
    use x11rb::protocol::Event;
    let pid = std::process::id();
    let bus = Arc::new(dbus::blocking::SyncConnection::new_session().unwrap());
    for (destination, third, clear_during_registration) in [
        (history, None, false),
        (editor, Some(0), false),
        (editor, Some(history), false),
        (editor, None, false),
        (editor, None, true),
    ] {
        publish(history);
        let access = TextAccess::default();
        access.enabled.store(true, Ordering::Release);
        let (keys, _) = x11rb::connect(None).unwrap();
        let watch = access.watch_active_window(&keys, root).unwrap();
        let change = |xid| {
            publish(xid);
            keys.get_input_focus().unwrap().reply().unwrap();
            let event = keys.poll_for_event().unwrap().unwrap();
            assert!(matches!(event, Event::PropertyNotify(_)));
            assert!(watch.dispatch(&event));
        };
        let signal = access.probe_epoch();
        for xid in [editor, 0, history] {
            publish(xid);
        }
        let generation = access.window_generation.load(Ordering::Acquire) + 3;
        let pump = |count: usize| {
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut markers = 0;
            while markers < count {
                assert!(Instant::now() < deadline, "missing idle probe marker");
                if let Some(event) = keys.poll_for_event().unwrap() {
                    markers += usize::from(matches!(event, Event::ClientMessage(_)));
                    assert!(watch.dispatch(&event));
                } else {
                    std::thread::yield_now();
                }
            }
        };
        let (field, probe) = std::thread::scope(|scope| {
            // Deliver the real clear between the two WM reads of sample two.
            let (sampled, request) = std::sync::mpsc::channel();
            let (cleared, ready) = std::sync::mpsc::channel();
            let mut initial_read = true;
            let sample = move || {
                if !clear_during_registration || std::mem::take(&mut initial_read) {
                    return x11_focus();
                }
                let (client, _) = x11rb::connect(None).unwrap();
                let top =
                    read_window_property(&client, root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)
                        .unwrap()
                        .unwrap();
                assert_eq!(top, history);
                sampled.send(()).unwrap();
                ready.recv_timeout(Duration::from_secs(2)).unwrap();
                read_keyboard_client(&client, root, top)
            };
            let worker = scope.spawn(|| {
                let mut initial =
                    access.initial_keyboard_focus(pid, signal, sample, || panic!("stale"));
                let probe = initial.probe.unwrap();
                assert_eq!(probe.epoch.window, generation);
                let client = initial
                    .client
                    .unwrap()
                    .at_generation(
                        access.window_generation.load(Ordering::Acquire),
                        Instant::now(),
                    )
                    .unwrap();
                let mut field = editor_field(
                    &access,
                    bus.clone(),
                    client.expected_window().unwrap(),
                    client,
                );
                field.x11_window = None;
                field.window_probe = Some(probe);
                *initial.current = Some(field.clone());
                (field, probe)
            });
            pump(1);
            if clear_during_registration {
                request.recv_timeout(Duration::from_secs(2)).unwrap();
                change(0);
                cleared.send(()).unwrap();
            }
            worker.join().unwrap()
        });
        assert!(access.capture_insertion().is_err());
        if !clear_during_registration {
            change(0);
        }
        let cleared = read_keyboard_client(conn, root, history).unwrap();
        assert_eq!((cleared.previous, cleared.active), (Some(history), 0));
        assert!(cleared.owner().is_none());
        assert!(read_keyboard_client(conn, root, editor).is_none());
        if !clear_during_registration {
            std::thread::scope(|scope| {
                scope.spawn(|| access.verify_probe(&field, probe, || panic!("only a clear")));
                pump(1);
            });
        }
        assert_eq!(access.status()["targetAvailable"], false);
        let pending = access
            .target
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .window_probe
            .unwrap();
        assert!(pending.cleared);
        change(destination);
        assert_eq!(access.status()["targetAvailable"], false);
        assert!(access
            .target
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .keyboard_client
            .is_none());

        if let Some(next) = third {
            change(next);
            assert!(access
                .target
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .window_probe
                .is_none());
            assert!(access.capture_insertion().is_err());
            assert_eq!(access.status()["targetAvailable"], false);
            continue;
        }
        if destination != editor {
            std::thread::scope(|scope| {
                scope.spawn(|| access.verify_probe(&field, pending, || panic!("foreign client")));
                pump(1);
            });
            assert!(access.target.lock().unwrap().is_none());
            continue;
        }
        assert!(pending
            .delay(Instant::now(), access.probe_epoch())
            .is_some());
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| access.verify_probe(&field, pending, || true));
            pump(2);
            reader.join().unwrap();
        });
        assert_eq!(access.status()["targetAvailable"], true);
        let bound = access
            .target
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .keyboard_client
            .unwrap();
        assert!(bound.confirm(generation + 2, x11_focus).is_some());
        change(history);
        assert_eq!(access.status()["targetAvailable"], false);
        assert!(access.capture_insertion().is_err());
        publish(editor);
    }
    println!("PASS X11 Openbox clear then editor during initial focus and idle probe, foreign and third events rejected");
    println!("PASS X11 clear during the second keyboard sample preserved only a read-only probe");
}
