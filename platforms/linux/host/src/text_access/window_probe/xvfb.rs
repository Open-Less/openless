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
    let delayed = pending().expect("actual missing PID can be checked again");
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
    let fresh = pending().unwrap();
    write_pid(AtomEnum::CARDINAL, &[pid]);
    assert!(
        matches!(fresh.observe(x11_focus, || true),Observation::Verified(w) if w.pid == pid && w.xid == editor)
    );
    assert!(pending().is_none());
    publish(0);
    assert!(x11_keyboard_owner().is_none());
    let awaiting_wm = pending().unwrap();
    publish(editor);
    access.active_window_changed();
    assert!(awaiting_wm
        .delay(awaiting_wm.started, access.probe_epoch())
        .is_some());
    assert!(
        matches!(awaiting_wm.observe(x11_focus, || true),Observation::Verified(w) if w.pid == pid && w.xid == editor)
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
    assert!(crossing == Some(provisional));
    // A different connection may see PropertyNotify later than GetProperty.
    // Exercise that ordering with real XIDs and a real keyboard receiver.
    let notified = TextAccess::default();
    let mut queries = 0;
    let super::InitialFocus { client: bound, .. } = notified.initial_keyboard_focus(
        pid,
        || {
            let sample = x11_focus();
            queries += 1;
            if queries == 1 {
                notified.active_window_changed();
            }
            sample
        },
        || true,
    );
    assert_eq!(queries, 3);
    let bound = bound.expect("matching field after a crossing initial notification");
    assert!(matches!(bound.confirm(1, x11_focus), Some(w) if w.xid == editor && w.pid == pid));
    assert!(bound.confirm(2, x11_focus).is_none());
    let original = KeyboardClient::original(pid, crossing, 0).unwrap();
    assert!(matches!(original.confirm(1, x11_focus), Some(w) if w.xid == editor && w.pid == pid));
    access.active_window_changed();
    let late =
        WindowProbe::for_incomplete_focus(pid, Some(provisional), before, access.probe_epoch())
            .expect("the original client was published once");
    assert!(
        matches!(late.observe(x11_focus, || true), Observation::Verified(w) if w.xid == editor && w.pid == pid)
    );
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

// Interleave a background accessibility notification between the last X11
// sample and publication of the frozen target. Use a rendezvous, not sleeps.
fn final_capture_interleaving(change_child: impl Fn()) {
    use super::super::{background_access_update, changed, KeyboardGrab, NativeTarget};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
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
        let field = NativeTarget {
            connection: bus.clone(),
            owner: String::new(),
            path: dbus::Path::new("/test/editor").unwrap(),
            x11_window: Some(owner),
            keyboard_client: KeyboardClient::track(owner.pid, x11_focus(), 0),
            native_x11: true,
            window_probe: None,
            checking_focus: false,
            captured: Instant::now(),
            epoch: 0,
            generation: access.generation.clone(),
            enabled: access.enabled.clone(),
            program: "fixture".into(),
            editable: true,
            alive: Arc::new(AtomicBool::new(false)),
            field: Arc::new(()),
            grab: Some(KeyboardGrab::Held(1)),
            blurred: Some(Instant::now()),
        };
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
