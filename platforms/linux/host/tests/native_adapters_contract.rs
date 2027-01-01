#![cfg(target_os = "linux")]
//! Real private D-Bus round trips with synthetic portal/AT-SPI services. Never
//! touches the user's desktop, keyring, focus, input devices or microphone.
use dbus::{
    arg::{PropMap, Variant},
    blocking::{Connection, SyncConnection},
    channel::{MatchingReceiver, Sender},
    message::MatchRule,
};
use std::{
    io::{BufRead, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Barrier, Mutex,
    },
    time::{Duration, Instant},
};
const PATH: &str = "/org/openless/Field";
const CONTROL: &str = "org.openless.Test";
fn props(values: &[(&str, &str)]) -> PropMap {
    values
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                Variant(Box::new(v.to_string()) as Box<dyn dbus::arg::RefArg>),
            )
        })
        .collect()
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseMode {
    ReplyOk,
    UnknownObject,
    DropReply,
    ErrorFailed,
}
enum ImpostorCmd {
    Claim(mpsc::SyncSender<()>),
    Release(mpsc::SyncSender<()>),
    Stop,
}
struct Field {
    text: String,
    caret: i32,
    role: u32,
    reads: u32,
    writes: u32,
    session: dbus::Path<'static>,
    focused: bool,
    selection: Option<(i32, i32)>,
    lost_reply: bool,
    keep_caret_on_insert: bool,
    a11y_enabled: bool,
    tray_host_registered: bool,
    list_dictation_only: bool,
    block_list: bool,
    pending_list_path: Option<dbus::Path<'static>>,
    session_calls: u32,
    list_calls: u32,
    bind_calls: u32,
    request_closes: u32,
    close_mode: CloseMode,
    session_closes: u32,
    last_close_no_reply: bool,
    last_close_dest: String,
    last_close_path: String,
    impostor_tx: mpsc::Sender<ImpostorCmd>,
    impostor_closes: Arc<AtomicU32>,
}
fn offset(text: &str, index: i32) -> usize {
    if index < 0 {
        return text.len();
    }
    text.char_indices()
        .map(|(index, _)| index)
        .chain([text.len()])
        .nth(index as usize)
        .unwrap()
}

// The server publishing the synthetic AT-SPI object must also own the real
// X11 editor, so the client can compare its PID, keyboard focus and WM owner.
fn private_x11_editor() -> impl x11rb::connection::Connection {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{
            AtomEnum, ConnectionExt, CreateWindowAux, InputFocus, PropMode, WindowClass,
        },
        wrapper::ConnectionExt as _,
    };
    assert_eq!(std::env::var("OPENLESS_PRIVATE_XVFB").as_deref(), Ok("1"));
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let editor = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        editor,
        root,
        0,
        0,
        120,
        72,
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
    for (window, key, kind, value) in [
        (
            editor,
            b"_NET_WM_PID".as_slice(),
            AtomEnum::CARDINAL,
            std::process::id(),
        ),
        (
            root,
            b"_NET_ACTIVE_WINDOW".as_slice(),
            AtomEnum::WINDOW,
            editor,
        ),
    ] {
        let atom = conn.intern_atom(false, key).unwrap().reply().unwrap().atom;
        conn.change_property32(PropMode::REPLACE, window, atom, kind, &[value])
            .unwrap()
            .check()
            .unwrap();
    }
    conn
}

#[test]
fn service_child() {
    if std::env::var_os("OPENLESS_NATIVE_SERVER").is_none() {
        return;
    }
    let _editor =
        (std::env::var("OPENLESS_PRIVATE_XVFB").as_deref() == Ok("1")).then(private_x11_editor);
    let connection = SyncConnection::new_session().unwrap();
    for name in [
        CONTROL,
        "org.freedesktop.portal.Desktop",
        "org.a11y.Bus",
        "org.a11y.atspi.Registry",
        "org.kde.StatusNotifierWatcher",
    ] {
        connection.request_name(name, false, true, false).unwrap();
    }
    let impostor_closes = Arc::new(AtomicU32::new(0));
    let impostor_closes_thread = impostor_closes.clone();
    let (impostor_tx, impostor_rx) = mpsc::channel::<ImpostorCmd>();
    let impostor_handle = std::thread::spawn(move || {
        let impostor = SyncConnection::new_session().unwrap();
        let closes = impostor_closes_thread;
        impostor.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |message, connection| {
                if message.interface().as_deref() == Some("org.freedesktop.portal.Session")
                    && message.member().as_deref() == Some("Close")
                {
                    closes.fetch_add(1, Ordering::AcqRel);
                    if !message.get_no_reply() {
                        let path = message.path().map(|p| p.to_string()).unwrap_or_default();
                        let _ =
                            connection.send(dbus::MethodErr::no_path(&path).to_message(&message));
                    }
                    return true;
                }
                true
            }),
        );
        loop {
            while let Ok(cmd) = impostor_rx.try_recv() {
                match cmd {
                    ImpostorCmd::Claim(done) => {
                        impostor
                            .request_name("org.freedesktop.portal.Desktop", false, true, false)
                            .unwrap();
                        let _ = done.send(());
                    }
                    ImpostorCmd::Release(done) => {
                        impostor
                            .release_name("org.freedesktop.portal.Desktop")
                            .unwrap();
                        let _ = done.send(());
                    }
                    ImpostorCmd::Stop => return,
                }
            }
            if impostor.process(Duration::from_millis(20)).is_err() {
                return;
            }
        }
    });
    let field = Arc::new(Mutex::new(Field {
        text: "原始 text".into(),
        caret: 7,
        role: 79,
        reads: 0,
        writes: 0,
        session: dbus::Path::new("/empty").unwrap(),
        focused: false,
        selection: None,
        lost_reply: false,
        keep_caret_on_insert: false,
        a11y_enabled: true,
        tray_host_registered: true,
        list_dictation_only: false,
        block_list: false,
        pending_list_path: None,
        session_calls: 0,
        list_calls: 0,
        bind_calls: 0,
        request_closes: 0,
        close_mode: CloseMode::ReplyOk,
        session_closes: 0,
        last_close_no_reply: false,
        last_close_dest: String::new(),
        last_close_path: String::new(),
        impostor_tx,
        impostor_closes,
    }));
    let run = Arc::new(AtomicBool::new(true));
    let running = run.clone();
    let field_for_stop = field.clone();
    connection.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let interface = message.interface().unwrap().to_string();
            let method = message.member().unwrap().to_string();
            let mut field = field.lock().unwrap();
            let reply = match (interface.as_str(), method.as_str()) {
                ("org.freedesktop.DBus.Properties", "Get") => {
                    let (interface, name): (String, String) = message.read2().unwrap();
                    if matches!(
                        interface.as_str(),
                        "org.freedesktop.portal.GlobalShortcuts"
                            | "org.freedesktop.portal.RemoteDesktop"
                    ) && name == "version"
                    {
                        message.method_return().append1(Variant(2u32))
                    } else if interface == "org.freedesktop.portal.RemoteDesktop"
                        && name == "AvailableDeviceTypes"
                    {
                        message.method_return().append1(Variant(1u32))
                    } else if interface == "org.a11y.Status" && name == "IsEnabled" {
                        message.method_return().append1(Variant(field.a11y_enabled))
                    } else if interface == "org.kde.StatusNotifierWatcher"
                        && name == "IsStatusNotifierHostRegistered"
                    {
                        message
                            .method_return()
                            .append1(Variant(field.tray_host_registered))
                    } else {
                        message
                            .method_return()
                            .append1(Variant(if name == "CharacterCount" {
                                field.text.chars().count() as i32
                            } else {
                                field.caret
                            }))
                    }
                }
                ("org.freedesktop.portal.GlobalShortcuts", "CreateSession") => {
                    field.session_calls += 1;
                    let options: PropMap = message.read1().unwrap();
                    let sender = message
                        .sender()
                        .unwrap()
                        .to_string()
                        .trim_start_matches(':')
                        .replace('.', "_");
                    field.session = dbus::Path::new(format!(
                        "/org/freedesktop/portal/desktop/session/{sender}/{}",
                        options["session_handle_token"].0.as_str().unwrap()
                    ))
                    .unwrap();
                    let path = dbus::Path::new(format!(
                        "/org/freedesktop/portal/desktop/request/{sender}/{}",
                        options["handle_token"].0.as_str().unwrap()
                    ))
                    .unwrap();
                    connection
                        .send(message.method_return().append1(path.clone()))
                        .unwrap();
                    connection
                        .send(
                            dbus::Message::new_signal(
                                path.to_string(),
                                "org.freedesktop.portal.Request",
                                "Response",
                            )
                            .unwrap()
                            .append2(0u32, props(&[("session_handle", &field.session)])),
                        )
                        .unwrap();
                    return true;
                }
                ("org.freedesktop.portal.GlobalShortcuts", "ListShortcuts") => {
                    field.list_calls += 1;
                    let (_, options): (dbus::Path<'static>, PropMap) = message.read2().unwrap();
                    let sender = message
                        .sender()
                        .unwrap()
                        .to_string()
                        .trim_start_matches(':')
                        .replace('.', "_");
                    let path = dbus::Path::new(format!(
                        "/org/freedesktop/portal/desktop/request/{sender}/{}",
                        options["handle_token"].0.as_str().unwrap()
                    ))
                    .unwrap();
                    connection
                        .send(message.method_return().append1(path.clone()))
                        .unwrap();
                    if field.block_list {
                        field.pending_list_path = Some(path);
                        return true;
                    }
                    let mut result = PropMap::new();
                    let shortcuts = if field.list_dictation_only {
                        vec![(
                            "dictation".to_string(),
                            props(&[
                                ("description", "Dictation"),
                                ("trigger_description", "Ctrl+Alt+Space"),
                            ]),
                        )]
                    } else {
                        Vec::new()
                    };
                    result.insert("shortcuts".into(), Variant(Box::new(shortcuts)));
                    connection
                        .send(
                            dbus::Message::new_signal(
                                path.to_string(),
                                "org.freedesktop.portal.Request",
                                "Response",
                            )
                            .unwrap()
                            .append2(0u32, result),
                        )
                        .unwrap();
                    return true;
                }
                ("org.freedesktop.portal.Request", "Close") => {
                    field.request_closes += 1;
                    if !message.get_no_reply() {
                        connection.send(message.method_return()).unwrap();
                    }
                    return true;
                }
                ("org.freedesktop.portal.GlobalShortcuts", "BindShortcuts") => {
                    field.bind_calls += 1;
                    let (_, shortcuts, _, options): (
                        dbus::Path<'static>,
                        Vec<(String, PropMap)>,
                        String,
                        PropMap,
                    ) = message.read4().unwrap();
                    assert!(shortcuts.iter().any(|(id, _)| id == "dictation"));
                    let sender = message
                        .sender()
                        .unwrap()
                        .to_string()
                        .trim_start_matches(':')
                        .replace('.', "_");
                    let path = dbus::Path::new(format!(
                        "/org/freedesktop/portal/desktop/request/{sender}/{}",
                        options["handle_token"].0.as_str().unwrap()
                    ))
                    .unwrap();
                    connection
                        .send(message.method_return().append1(path.clone()))
                        .unwrap();
                    let mut result = PropMap::new();
                    result.insert(
                        "shortcuts".into(),
                        Variant(Box::new(vec![(
                            "dictation".to_string(),
                            props(&[
                                ("description", "Dictation"),
                                ("trigger_description", "Ctrl+Alt+Space"),
                            ]),
                        )])),
                    );
                    connection
                        .send(
                            dbus::Message::new_signal(
                                path.to_string(),
                                "org.freedesktop.portal.Request",
                                "Response",
                            )
                            .unwrap()
                            .append2(0u32, result),
                        )
                        .unwrap();
                    return true;
                }
                ("org.freedesktop.portal.Session", "Close") => {
                    field.session_closes += 1;
                    field.last_close_no_reply = message.get_no_reply();
                    field.last_close_dest = message
                        .destination()
                        .map(|d| d.to_string())
                        .unwrap_or_default();
                    field.last_close_path =
                        message.path().map(|p| p.to_string()).unwrap_or_default();
                    // Real xdg-desktop-portal does NOT emit org.freedesktop.portal.Session.Closed
                    // when the client itself invokes Session.Close().
                    if !message.get_no_reply() {
                        match field.close_mode {
                            CloseMode::ReplyOk => {
                                connection.send(message.method_return()).unwrap();
                            }
                            CloseMode::UnknownObject => {
                                connection
                                    .send(
                                        dbus::MethodErr::no_path(&field.last_close_path)
                                            .to_message(&message),
                                    )
                                    .unwrap();
                            }
                            CloseMode::DropReply => {}
                            CloseMode::ErrorFailed => {
                                connection
                                    .send(
                                        dbus::MethodErr::failed("portal refused close")
                                            .to_message(&message),
                                    )
                                    .unwrap();
                            }
                        }
                    }
                    return true;
                }
                ("org.a11y.Bus", "GetAddress") => message
                    .method_return()
                    .append1(std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap()),
                ("org.a11y.atspi.Registry", "RegisterEvent") => message.method_return(),
                ("org.a11y.atspi.Accessible", "GetRole") => {
                    message.method_return().append1(field.role)
                }
                ("org.a11y.atspi.Accessible", "GetState") => message.method_return().append1(vec![
                    (1u32 << 7) | (1u32 << 8) | (u32::from(field.focused) << 12),
                    0,
                ]),
                ("org.a11y.atspi.Accessible", "GetInterfaces") => message
                    .method_return()
                    .append1(vec!["org.a11y.atspi.Text", "org.a11y.atspi.EditableText"]),
                ("org.a11y.atspi.Text", "GetNSelections") => message
                    .method_return()
                    .append1(i32::from(field.selection.is_some())),
                ("org.a11y.atspi.Text", "SetCaretOffset") => {
                    let next: i32 = message.read1().unwrap();
                    assert!((0..=field.text.chars().count() as i32).contains(&next));
                    assert!(field.focused && field.selection.is_none());
                    field.caret = next;
                    message.method_return().append1(true)
                }
                ("org.a11y.atspi.Text", "GetSelection") => {
                    let (start, end) = field.selection.unwrap();
                    message.method_return().append2(start, end)
                }
                ("org.a11y.atspi.Text", "GetText") => {
                    let (start, end): (i32, i32) = message.read2().unwrap();
                    field.reads += 1;
                    message.method_return().append1(
                        field.text[offset(&field.text, start)..offset(&field.text, end)].to_owned(),
                    )
                }
                ("org.a11y.atspi.EditableText", "SetTextContents") => {
                    field.text = message.read1().unwrap();
                    field.writes += 1;
                    field.caret = field.text.chars().count() as i32;
                    message.method_return().append1(true)
                }
                ("org.a11y.atspi.EditableText", "InsertText") => {
                    let (position, text, length): (i32, String, i32) = message.read3().unwrap();
                    assert_eq!(length, text.len() as i32);
                    let at = offset(&field.text, position);
                    field.text.insert_str(at, &text);
                    if !std::mem::take(&mut field.keep_caret_on_insert) {
                        field.caret = position + text.chars().count() as i32;
                    }
                    field.writes += 1;
                    if std::mem::take(&mut field.lost_reply) {
                        return true;
                    }
                    message.method_return().append1(true)
                }
                ("org.a11y.atspi.EditableText", "DeleteText") => {
                    let (start, end): (i32, i32) = message.read2().unwrap();
                    let range = offset(&field.text, start)..offset(&field.text, end);
                    field.text.replace_range(range, "");
                    field.caret = start;
                    field.selection = None;
                    field.writes += 1;
                    message.method_return().append1(true)
                }
                (CONTROL, "Focus" | "Blur") => {
                    field.focused = method == "Focus";
                    connection
                        .send(
                            dbus::Message::new_signal(
                                PATH,
                                "org.a11y.atspi.Event.Object",
                                "StateChanged",
                            )
                            .unwrap()
                            .append3("focused", i32::from(field.focused), 0i32)
                            .append2(Variant(0i32), PropMap::new()),
                        )
                        .unwrap();
                    message.method_return()
                }
                (CONTROL, "SetSelection") => {
                    field.selection = Some(message.read2().unwrap());
                    message.method_return()
                }
                (CONTROL, "LoseReply") => {
                    field.lost_reply = true;
                    message.method_return()
                }
                (CONTROL, "Trigger") => {
                    let pressed: bool = message.read1().unwrap();
                    connection
                        .send(
                            dbus::Message::new_signal(
                                "/org/freedesktop/portal/desktop",
                                "org.freedesktop.portal.GlobalShortcuts",
                                if pressed { "Activated" } else { "Deactivated" },
                            )
                            .unwrap()
                            .append3(field.session.clone(), "dictation", 1u64)
                            .append1(PropMap::new()),
                        )
                        .unwrap();
                    message.method_return()
                }
                (CONTROL, "KeepNextCaret") => {
                    field.keep_caret_on_insert = true;
                    message.method_return()
                }
                (CONTROL, "Caret") => message.method_return().append1(field.caret),
                (CONTROL, "SetText") => {
                    field.text = message.read1().unwrap();
                    field.caret = field.text.chars().count() as i32;
                    message.method_return()
                }
                (CONTROL, "SetRole") => {
                    field.role = message.read1().unwrap();
                    message.method_return()
                }
                (CONTROL, "SetA11yEnabled") => {
                    field.a11y_enabled = message.read1().unwrap();
                    message.method_return()
                }
                (CONTROL, "SetTrayHost") => {
                    field.tray_host_registered = message.read1().unwrap();
                    message.method_return()
                }
                (CONTROL, "SetListDictationOnly") => {
                    field.list_dictation_only = message.read1().unwrap();
                    message.method_return()
                }
                (CONTROL, "SetBlockList") => {
                    field.block_list = message.read1().unwrap();
                    message.method_return()
                }
                (CONTROL, "ReleaseList") => {
                    if let Some(path) = field.pending_list_path.take() {
                        let mut result = PropMap::new();
                        let shortcuts = if field.list_dictation_only {
                            vec![(
                                "dictation".to_string(),
                                props(&[
                                    ("description", "Dictation"),
                                    ("trigger_description", "Ctrl+Alt+Space"),
                                ]),
                            )]
                        } else {
                            Vec::new()
                        };
                        result.insert("shortcuts".into(), Variant(Box::new(shortcuts)));
                        connection
                            .send(
                                dbus::Message::new_signal(
                                    path.to_string(),
                                    "org.freedesktop.portal.Request",
                                    "Response",
                                )
                                .unwrap()
                                .append2(0u32, result),
                            )
                            .unwrap();
                    }
                    message.method_return()
                }
                (CONTROL, "SetCloseMode") => {
                    let mode: String = message.read1().unwrap();
                    field.close_mode = match mode.as_str() {
                        "ok" => CloseMode::ReplyOk,
                        "unknown_object" => CloseMode::UnknownObject,
                        "drop_reply" => CloseMode::DropReply,
                        "error_failed" => CloseMode::ErrorFailed,
                        other => panic!("Unknown CloseMode {other}"),
                    };
                    message.method_return()
                }
                (CONTROL, "CloseStats") => message
                    .method_return()
                    .append3(
                        field.session_closes,
                        field.last_close_no_reply,
                        field.last_close_dest.clone(),
                    )
                    .append1(field.last_close_path.clone()),
                (CONTROL, "PortalOwner") => message
                    .method_return()
                    .append1(connection.unique_name().to_string()),
                (CONTROL, "EmitClosed") => {
                    connection
                        .send(
                            dbus::Message::new_signal(
                                field.session.to_string(),
                                "org.freedesktop.portal.Session",
                                "Closed",
                            )
                            .unwrap()
                            .append1(PropMap::new()),
                        )
                        .unwrap();
                    message.method_return()
                }
                (CONTROL, "TransferPortalOwner") => {
                    field.impostor_closes.store(0, Ordering::Release);
                    connection
                        .release_name("org.freedesktop.portal.Desktop")
                        .unwrap();
                    let (done_tx, done_rx) = mpsc::sync_channel(1);
                    field.impostor_tx.send(ImpostorCmd::Claim(done_tx)).unwrap();
                    done_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                    message.method_return()
                }
                (CONTROL, "RestorePortalOwner") => {
                    let (done_tx, done_rx) = mpsc::sync_channel(1);
                    field
                        .impostor_tx
                        .send(ImpostorCmd::Release(done_tx))
                        .unwrap();
                    done_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                    connection
                        .request_name("org.freedesktop.portal.Desktop", false, true, false)
                        .unwrap();
                    let closes = field.impostor_closes.swap(0, Ordering::AcqRel);
                    message.method_return().append1(closes)
                }
                (CONTROL, "ReleasePortalOwner") => {
                    connection
                        .release_name("org.freedesktop.portal.Desktop")
                        .unwrap();
                    message.method_return()
                }
                (CONTROL, "ReclaimPortalOwner") => {
                    connection
                        .request_name("org.freedesktop.portal.Desktop", false, true, false)
                        .unwrap();
                    message.method_return()
                }
                (CONTROL, "RequestStats") => message.method_return().append1(field.request_closes),
                (CONTROL, "PortalStats") => message.method_return().append3(
                    field.session_calls,
                    field.list_calls,
                    field.bind_calls,
                ),
                (CONTROL, "Stats") => {
                    message
                        .method_return()
                        .append3(field.reads, field.writes, field.text.clone())
                }
                (CONTROL, "Stop") => {
                    running.store(false, Ordering::Release);
                    message.method_return()
                }
                _ => panic!("Unexpected synthetic service call {interface}.{method}"),
            };
            if !message.get_no_reply() {
                connection.send(reply).unwrap();
            }
            true
        }),
    );
    println!("NATIVE_SERVICE_READY");
    let _ = std::io::stdout().flush();
    while run.load(Ordering::Acquire) {
        connection.process(Duration::from_secs(1)).unwrap();
    }
    let _ = field_for_stop
        .lock()
        .unwrap()
        .impostor_tx
        .send(ImpostorCmd::Stop);
    let _ = impostor_handle.join();
}

#[tokio::test]
async fn client_child() {
    if std::env::var_os("OPENLESS_NATIVE_CLIENT").is_none() {
        return;
    }
    let control = Connection::new_session().unwrap();
    let proxy = control.with_proxy(CONTROL, PATH, Duration::from_secs(3));
    let global = openless_linux_host::GlobalShortcuts::default();
    global.set_waker(std::thread::current());
    let prefs = openless_core::UserPreferences::default_for_profile(
        &openless_linux_host::default_linux_platform_profile(),
    );
    global.enable(&prefs).unwrap();
    assert_eq!(global.status()["enabled"], true);
    assert_eq!(global.status()["shortcuts"][0]["trigger"], "Ctrl+Alt+Space");
    let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
    let press = wait_event(&global);
    assert!(global.owns(&press));
    assert!(!global.owns(&openless_linux_host::LinuxHotkeyEvent::QaPressed));
    let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
    let _: () = proxy.method_call(CONTROL, "Trigger", (false,)).unwrap();
    let release = wait_event(&global);
    match (press, release) {
        (
            openless_linux_host::LinuxHotkeyEvent::DictationPressed { press_id: a, .. },
            openless_linux_host::LinuxHotkeyEvent::DictationReleased { press_id: b, .. },
        ) => assert_eq!(a, b),
        _ => panic!("portal did not preserve recording edges"),
    }
    // Capturing a replacement must release the compositor's old binding via a
    // synchronous, owner-pinned Session.Close reply even when the portal never
    // emits Session.Closed.
    let (closes_before, _, _, _): (u32, bool, String, String) =
        proxy.method_call(CONTROL, "CloseStats", ()).unwrap();
    let (portal_owner,): (String,) = proxy.method_call(CONTROL, "PortalOwner", ()).unwrap();
    global.suspend_for_capture().unwrap();
    let (closes_after, last_no_reply, last_dest, _): (u32, bool, String, String) =
        proxy.method_call(CONTROL, "CloseStats", ()).unwrap();
    assert_eq!(closes_after, closes_before + 1);
    assert!(
        !last_no_reply,
        "suspend_for_capture must require a synchronous Session.Close reply"
    );
    assert_eq!(
        last_dest, portal_owner,
        "suspend_for_capture must pin Session.Close to the portal unique owner"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], false);
    assert!(global.enable(&prefs).is_err());
    assert!(global.finish_capture());
    global.enable(&prefs).unwrap();
    let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
    assert!(matches!(
        wait_event(&global),
        openless_linux_host::LinuxHotkeyEvent::DictationPressed { .. }
    ));
    let _: () = proxy.method_call(CONTROL, "Trigger", (false,)).unwrap();
    assert!(matches!(
        wait_event(&global),
        openless_linux_host::LinuxHotkeyEvent::DictationReleased { .. }
    ));
    global.disable();
    assert_eq!(global.status()["enabled"], false);

    assert!(
        global.restore(&prefs).is_err(),
        "an empty stored shortcut list must require explicit authorization"
    );
    assert_eq!(global.status()["enabled"], false);

    // Partial restore: ListShortcuts returns only the persisted dictation
    // binding rather than the full request, so restore must stay passive
    // (no BindShortcuts re-prompt), report partial status, pair edges, and
    // keep the same binding set when HotkeyMode switches to Hold.
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (true,))
        .unwrap();
    let (sessions_before, lists_before, binds_before): (u32, u32, u32) =
        proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    global.restore(&prefs).unwrap();
    let (sessions_after, lists_after, binds_after): (u32, u32, u32) =
        proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(sessions_after, sessions_before + 1);
    assert_eq!(lists_after, lists_before + 1);
    assert_eq!(
        binds_after, binds_before,
        "restore must not call BindShortcuts or re-prompt"
    );
    let restored = global.status();
    assert_eq!(restored["enabled"], true);
    assert_eq!(restored["authorizing"], false);
    assert_eq!(restored["reauthorizationRequired"], false);
    assert_eq!(restored["partial"], true);
    assert!(restored["error"].is_null());
    assert_eq!(restored["shortcuts"].as_array().unwrap().len(), 1);
    assert_eq!(restored["shortcuts"][0]["id"], "dictation");
    assert_eq!(restored["shortcuts"][0]["trigger"], "Ctrl+Alt+Space");
    let missing = restored["missingShortcuts"].as_array().unwrap();
    assert!(!missing.iter().any(|id| id.as_str() == Some("qa")));
    for unauthorized in ["translation", "switch_style", "open_app"] {
        assert!(missing.iter().any(|id| id.as_str() == Some(unauthorized)));
        assert!(!global.has_shortcut(unauthorized));
    }
    assert!(global.has_shortcut("dictation"));
    let assert_dictation_pair = |label: &str| {
        let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
        let press = wait_event(&global);
        assert!(
            global.owns(&press),
            "{label}: dictation press should be owned"
        );
        assert!(!global.owns(&openless_linux_host::LinuxHotkeyEvent::QaPressed));
        let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
        let _: () = proxy.method_call(CONTROL, "Trigger", (false,)).unwrap();
        let release = wait_event(&global);
        match (press, release) {
            (
                openless_linux_host::LinuxHotkeyEvent::DictationPressed { press_id: a, .. },
                openless_linux_host::LinuxHotkeyEvent::DictationReleased { press_id: b, .. },
            ) => assert_eq!(a, b, "{label}: Activated/Deactivated press_id mismatch"),
            _ => panic!("{label}: restored portal session did not preserve recording edges"),
        }
    };
    assert_dictation_pair("partial restore");
    let mut hold_prefs = prefs.clone();
    assert_eq!(
        hold_prefs.hotkey.mode,
        openless_core::shared_types::HotkeyMode::Toggle
    );
    hold_prefs.hotkey.mode = openless_core::shared_types::HotkeyMode::Hold;
    global.check_preferences(&hold_prefs);
    let (sessions_hold, lists_hold, binds_hold): (u32, u32, u32) =
        proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(
        (sessions_hold, lists_hold, binds_hold),
        (sessions_after, lists_after, binds_after),
        "changing HotkeyMode to Hold must not rebuild the same bindings"
    );
    let after_hold = global.status();
    assert_eq!(after_hold["enabled"], true);
    assert_eq!(after_hold["partial"], true);
    assert_eq!(after_hold["reauthorizationRequired"], false);
    assert!(global.has_shortcut("dictation"));
    assert!(!global.has_shortcut("qa"));
    assert_dictation_pair("hold mode");
    global.disable();
    assert_eq!(global.status()["enabled"], false);
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (false,))
        .unwrap();

    let access = Arc::new(openless_linux_host::TextAccess::default());
    assert_eq!(access.status()["enabled"], false);
    access.enable().unwrap();
    let _: () = proxy.method_call(CONTROL, "Focus", ()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while access.status()["targetAvailable"] != true {
        assert!(Instant::now() < deadline, "focus metadata was not captured");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (reads, _, _): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(reads, 0, "focus observer read document text");
    use openless_core::TextInserter;
    let inserter = openless_linux_host::LinuxTextInserter::new(access.clone(), Default::default(), Default::default());
    let target = inserter
        .capture_target_for_session(openless_core::SessionId::new())
        .unwrap();
    target.host_context.capture(false).await.unwrap();
    let (reads, _, _): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(reads, 0, "insertion capture read document text");
    let session = target
        .inserter
        .begin(
            openless_core::SessionId::new(),
            Arc::new(openless_core::DictationContext::default()),
        )
        .await
        .unwrap();
    assert!(!session.supports_streaming());
    let _: () = proxy.method_call(CONTROL, "KeepNextCaret", ()).unwrap();
    session.finish(" 加入 Unicode".into()).await.unwrap();
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 1);
    assert_eq!(text, "原始 text 加入 Unicode");
    let (caret,): (i32,) = proxy.method_call(CONTROL, "Caret", ()).unwrap();
    assert_eq!(caret as usize, text.chars().count());
    assert!(session.finish("duplicate".into()).await.is_err());
    let id = openless_core::SessionId::new();
    let next = inserter.capture_target_for_session(id).unwrap();
    let session = next
        .inserter
        .begin(id, Arc::new(openless_core::DictationContext::default()))
        .await
        .unwrap();
    session
        .finish("\n    next_变量(); 🚀".into())
        .await
        .unwrap();
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 2);
    assert_eq!(text, "原始 text 加入 Unicode\n    next_变量(); 🚀");
    let field = access.capture_field().unwrap();
    let original = field.original().to_string();
    let _: () = proxy
        .method_call(CONTROL, "SetText", ("externally modified",))
        .unwrap();
    assert!(field.replace(&original, "must not overwrite").is_err());
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 2);
    assert_eq!(text, "externally modified");
    let field = access.capture_field().unwrap();
    field.replace(field.original(), "完整替换").unwrap();
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 3);
    assert_eq!(text, "完整替换");
    let _: () = proxy
        .method_call(CONTROL, "SetSelection", (1i32, 3i32))
        .unwrap();
    let stale = access.capture_selection().unwrap();
    let _: () = proxy
        .method_call(CONTROL, "SetSelection", (0i32, 2i32))
        .unwrap();
    assert_eq!(
        stale
            .replace(stale.original(), "not written")
            .unwrap_err()
            .code,
        openless_core::BackendErrorCode::InvalidState
    );
    let selection = access.capture_selection().unwrap();
    let _: () = proxy.method_call(CONTROL, "LoseReply", ()).unwrap();
    for _ in 0..2 {
        assert_eq!(
            selection
                .replace(selection.original(), "🙂")
                .unwrap_err()
                .code,
            openless_core::BackendErrorCode::OutcomeUnknown
        );
    }
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 5);
    assert_eq!(text, "🙂替换");
    let revoked = access.capture_field().unwrap();
    let _: () = proxy.method_call(CONTROL, "Blur", ()).unwrap();
    assert!(revoked.replace(revoked.original(), "revoked").is_err());
    access.disable();
    access.enable().unwrap();
    let _: () = proxy.method_call(CONTROL, "SetRole", (40u32,)).unwrap();
    let _: () = proxy.method_call(CONTROL, "Focus", ()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        access.capture_field().is_err(),
        "password controls must be excluded"
    );
    access.disable();

    // Verify native Linux permission & capability discovery over the private D-Bus.
    use openless_core::domains::PlatformApi;
    use openless_core::{
        shared_types::{HotkeyAdapterKind, HotkeyStatusState},
        PermissionState,
    };
    let global = Arc::new(global);
    let state = openless_linux_host::LinuxPlatformState {
        text_access: Some(access.clone()),
        global_shortcuts: Some(global.clone()),
        ..Default::default()
    };
    let platform = openless_linux_host::LinuxPlatformApi::with_live_state(
        openless_linux_host::default_linux_platform_profile().capabilities,
        state.clone(),
    );
    let _: () = proxy
        .method_call(CONTROL, "SetA11yEnabled", (true,))
        .unwrap();
    let _: () = proxy.method_call(CONTROL, "SetTrayHost", (true,)).unwrap();
    state.refresh_desktop().await;
    assert_eq!(
        platform.permission_snapshot().await.unwrap().accessibility,
        PermissionState::Granted
    );
    assert!(platform.request_permission(openless_core::permissions::PermissionTarget::Accessibility).await.is_ok());
    let caps = platform.capabilities().await.unwrap();
    assert!(caps.supports_tray);
    assert!(!caps.supports_desktop_hotkey);

    global.enable(&prefs).unwrap();
    let caps_with_portal = platform.capabilities().await.unwrap();
    assert!(caps_with_portal.supports_desktop_hotkey);
    let portal_status = platform.hotkey_status().await.unwrap();
    assert_eq!(portal_status.adapter, HotkeyAdapterKind::XdgGlobalShortcuts);
    assert_eq!(portal_status.state, HotkeyStatusState::Installed);
    assert_eq!(
        portal_status.last_error.as_ref().map(|e| e.code.as_str()),
        Some("registration_failed"),
        "partial portal authorization without Fcitx5 fallback must surface partial registration status"
    );
    let matrix = state.matrix();
    assert_eq!(matrix["globalShortcuts"]["discoverable"], true);
    assert_eq!(matrix["globalShortcuts"]["available"], true);
    assert_eq!(matrix["hotkeys"]["globalShortcuts"]["partial"], true);
    assert_eq!(matrix["remoteDesktopKeyboard"]["discoverable"], true);
    assert_eq!(matrix["statusNotifierTray"]["discoverable"], true);
    assert_eq!(matrix["atspi"]["discoverable"], true);
    assert_eq!(matrix["atspi"]["authorized"], true);
    global.disable();
    assert_eq!(
        platform.hotkey_status().await.unwrap().state,
        HotkeyStatusState::Failed
    );
    assert!(
        !platform
            .capabilities()
            .await
            .unwrap()
            .supports_desktop_hotkey
    );

    let _: () = proxy
        .method_call(CONTROL, "SetA11yEnabled", (false,))
        .unwrap();
    let _: () = proxy.method_call(CONTROL, "SetTrayHost", (false,)).unwrap();
    state.refresh_desktop().await;
    let denied = platform.permission_snapshot().await.unwrap();
    assert_eq!(denied.microphone, PermissionState::Unsupported);
    assert_eq!(denied.accessibility, PermissionState::Denied);
    assert!(!platform.capabilities().await.unwrap().supports_tray);
    let request_err = platform
        .request_permission(openless_core::permissions::PermissionTarget::Accessibility)
        .await
        .unwrap_err();
    assert!(!request_err.message.is_empty());
    assert_eq!(
        platform.permission_snapshot().await.unwrap().accessibility,
        PermissionState::Denied,
        "failed guidance request must never fabricate a granted accessibility state"
    );

    verify_restore_cancellation_and_wakes(&control, &prefs).await;
    verify_suspend_close_contracts(&control, &prefs).await;
    verify_restore_preference_race_contracts(&control, &prefs).await;
}
async fn verify_restore_cancellation_and_wakes(
    control: &Connection,
    prefs: &openless_core::UserPreferences,
) {
    let proxy = control.with_proxy(CONTROL, PATH, Duration::from_secs(3));
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (true,))
        .unwrap();
    let _: () = proxy
        .method_call(CONTROL, "SetBlockList", (false,))
        .unwrap();
    let global = Arc::new(openless_linux_host::GlobalShortcuts::default());

    let g = global.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        g.set_waker(std::thread::current());
        ready_tx.send(()).unwrap();
        let started = Instant::now();
        loop {
            let status = g.status();
            assert!(
                !(status["enabled"] == true && status["authorizing"] == true),
                "status exposed enabled=true while authorizing=true: {status}"
            );
            if status["enabled"] == true && status["authorizing"] == false {
                return status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "timed out waiting for restore wake"
            );
            std::thread::park_timeout(Duration::from_secs(5));
        }
    });
    ready_rx.recv().unwrap();
    global
        .restore_with_cancel(prefs, Arc::new(AtomicBool::new(false)))
        .unwrap();
    let live_status = waiter.join().unwrap();
    assert_eq!(live_status["partial"], true);
    assert!(live_status["error"].is_null());

    // Pre-cancelled restore must not touch the portal or tear down the live session.
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert!(global
        .restore_with_cancel(prefs, Arc::new(AtomicBool::new(true)))
        .is_err());
    let after: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(
        after, before,
        "pre-cancelled restore must not call the portal"
    );
    assert_eq!(global.status()["enabled"], true);
    assert!(global.status()["error"].is_null());
    assert!(global.has_shortcut("dictation"));
    let _: () = proxy.method_call(CONTROL, "Trigger", (true,)).unwrap();
    assert!(matches!(
        wait_event(&global),
        openless_linux_host::LinuxHotkeyEvent::DictationPressed { .. }
    ));
    let _: () = proxy.method_call(CONTROL, "Trigger", (false,)).unwrap();
    assert!(matches!(
        wait_event(&global),
        openless_linux_host::LinuxHotkeyEvent::DictationReleased { .. }
    ));

    // check_preferences must wake consumers only after last_error is populated.
    let mut rebound_prefs = prefs.clone();
    rebound_prefs.dictation_hotkey = openless_core::shared_types::ShortcutBinding {
        primary: "F13".into(),
        modifiers: vec![],
    };
    let g = global.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        g.set_waker(std::thread::current());
        ready_tx.send(()).unwrap();
        let started = Instant::now();
        std::thread::park_timeout(Duration::from_secs(5));
        (g.status(), started.elapsed())
    });
    ready_rx.recv().unwrap();
    global.check_preferences(&rebound_prefs);
    let (changed_status, changed_elapsed) = waiter.join().unwrap();
    assert!(
        changed_elapsed < Duration::from_secs(2),
        "check_preferences did not wake consumer"
    );
    assert_eq!(changed_status["enabled"], false);
    assert_eq!(changed_status["reauthorizationRequired"], true);
    let expected_err = "Shortcut settings changed; authorize the updated desktop shortcuts again";
    assert_eq!(changed_status["error"], expected_err);

    // Pre-cancelled restore while disabled must not call the portal or overwrite last_error.
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert!(global
        .restore_with_cancel(prefs, Arc::new(AtomicBool::new(true)))
        .is_err());
    let after: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(after, before);
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["error"], expected_err);

    // Blocked ListShortcuts cancelled via disable() must flip the shared token,
    // wake consumers on start and completion, reject concurrent restore, send
    // Request.Close, preserve last_error, and ignore the delayed Response.
    let _: () = proxy.method_call(CONTROL, "SetBlockList", (true,)).unwrap();
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    let (closes_before,): (u32,) = proxy.method_call(CONTROL, "RequestStats", ()).unwrap();
    let g = global.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (auth_tx, auth_rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        g.set_waker(std::thread::current());
        ready_tx.send(()).unwrap();
        let started = Instant::now();
        while g.status()["authorizing"] != true {
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "timed out waiting for authorizing=true wake"
            );
            std::thread::park_timeout(Duration::from_secs(5));
        }
        auth_tx.send(()).unwrap();
        let wait_done = Instant::now();
        while g.status()["authorizing"] == true {
            assert!(
                wait_done.elapsed() < Duration::from_secs(3),
                "timed out waiting for authorizing=false wake"
            );
            std::thread::park_timeout(Duration::from_secs(5));
        }
        g.status()
    });
    ready_rx.recv().unwrap();
    let shared_cancel = Arc::new(AtomicBool::new(false));
    let restore_global = global.clone();
    let restore_prefs = prefs.clone();
    let restore_cancel = shared_cancel.clone();
    let restore_thread = std::thread::spawn(move || {
        restore_global.restore_with_cancel(&restore_prefs, restore_cancel)
    });
    auth_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    wait_list_calls(&proxy, before.1 + 1).await;
    assert!(
        global
            .restore_with_cancel(prefs, Arc::new(AtomicBool::new(false)))
            .is_err(),
        "concurrent restore must be rejected while authorizing"
    );
    let cancel_started = Instant::now();
    global.disable();
    assert!(
        shared_cancel.load(Ordering::Acquire),
        "disable must flip the shared restore token"
    );
    assert!(restore_thread.join().unwrap().is_err());
    assert!(cancel_started.elapsed() < Duration::from_secs(3));
    let after_cancel = waiter.join().unwrap();
    assert_eq!(after_cancel["enabled"], false);
    assert_eq!(after_cancel["authorizing"], false);
    assert_eq!(after_cancel["error"], expected_err);
    wait_request_closes(&proxy, closes_before + 1).await;
    let _: () = proxy.method_call(CONTROL, "ReleaseList", ()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(global.status()["enabled"], false);
    assert!(!global.has_shortcut("dictation"));

    // Blocked ListShortcuts cancelled directly via the external token (without disable()).
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    let (closes_before,): (u32,) = proxy.method_call(CONTROL, "RequestStats", ()).unwrap();
    let ext_cancel = Arc::new(AtomicBool::new(false));
    let restore_global = global.clone();
    let restore_prefs = prefs.clone();
    let restore_cancel = ext_cancel.clone();
    let restore_thread = std::thread::spawn(move || {
        restore_global.restore_with_cancel(&restore_prefs, restore_cancel)
    });
    wait_list_calls(&proxy, before.1 + 1).await;
    let cancel_started = Instant::now();
    ext_cancel.store(true, Ordering::Release);
    assert!(restore_thread.join().unwrap().is_err());
    assert!(cancel_started.elapsed() < Duration::from_secs(3));
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["authorizing"], false);
    assert_eq!(global.status()["error"], expected_err);
    wait_request_closes(&proxy, closes_before + 1).await;
    let _: () = proxy.method_call(CONTROL, "ReleaseList", ()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(global.status()["enabled"], false);

    // check_preferences cancels an in-flight blocked restore with updated bindings.
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    let (closes_before,): (u32,) = proxy.method_call(CONTROL, "RequestStats", ()).unwrap();
    let restore_global = global.clone();
    let restore_prefs = prefs.clone();
    let restore_thread = std::thread::spawn(move || {
        restore_global.restore_with_cancel(&restore_prefs, Arc::new(AtomicBool::new(false)))
    });
    wait_list_calls(&proxy, before.1 + 1).await;
    let cancel_started = Instant::now();
    global.check_preferences(&rebound_prefs);
    assert!(restore_thread.join().unwrap().is_err());
    assert!(cancel_started.elapsed() < Duration::from_secs(3));
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["authorizing"], false);
    assert_eq!(global.status()["error"], expected_err);
    wait_request_closes(&proxy, closes_before + 1).await;
    let _: () = proxy.method_call(CONTROL, "ReleaseList", ()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(global.status()["enabled"], false);

    // Unblocking restores cleanly and disable() wakes consumers immediately.
    let _: () = proxy
        .method_call(CONTROL, "SetBlockList", (false,))
        .unwrap();
    global
        .restore_with_cancel(prefs, Arc::new(AtomicBool::new(false)))
        .unwrap();
    assert_eq!(global.status()["enabled"], true);
    assert!(global.status()["error"].is_null());
    let g = global.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        g.set_waker(std::thread::current());
        ready_tx.send(()).unwrap();
        let started = Instant::now();
        std::thread::park_timeout(Duration::from_secs(5));
        (g.status(), started.elapsed())
    });
    ready_rx.recv().unwrap();
    global.disable();
    let (disabled_status, disabled_elapsed) = waiter.join().unwrap();
    assert!(
        disabled_elapsed < Duration::from_secs(2),
        "disable did not wake consumer"
    );
    assert_eq!(disabled_status["enabled"], false);
    assert_eq!(disabled_status["authorizing"], false);
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (false,))
        .unwrap();
}
async fn verify_suspend_close_contracts(
    control: &Connection,
    prefs: &openless_core::UserPreferences,
) {
    let proxy = control.with_proxy(CONTROL, PATH, Duration::from_secs(3));
    let global = openless_linux_host::GlobalShortcuts::default();
    global.set_waker(std::thread::current());

    // 1. UnknownObject from the still-active pinned owner proves the session
    //    was already closed on the portal and allows capture to proceed.
    let _: () = proxy
        .method_call(CONTROL, "SetCloseMode", ("unknown_object",))
        .unwrap();
    global.enable(prefs).unwrap();
    global.suspend_for_capture().unwrap();
    assert_eq!(global.status()["enabled"], false);
    assert!(global.finish_capture());
    let _: () = proxy.method_call(CONTROL, "SetCloseMode", ("ok",)).unwrap();

    // 2. Explicit D-Bus error reply must never fabricate a successful release.
    let _: () = proxy
        .method_call(CONTROL, "SetCloseMode", ("error_failed",))
        .unwrap();
    global.enable(prefs).unwrap();
    assert!(
        global.suspend_for_capture().is_err(),
        "failed Session.Close must not fabricate capture release"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
    let _: () = proxy.method_call(CONTROL, "SetCloseMode", ("ok",)).unwrap();

    // 3. Dropped Session.Close reply must fail within the bounded timeout and
    //    never fabricate success.
    let _: () = proxy
        .method_call(CONTROL, "SetCloseMode", ("drop_reply",))
        .unwrap();
    global.enable(prefs).unwrap();
    let started = Instant::now();
    assert!(
        global.suspend_for_capture().is_err(),
        "unanswered Session.Close must time out rather than fabricating success"
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(2) && elapsed < Duration::from_secs(6),
        "suspend_for_capture timeout was not bounded as expected: {elapsed:?}"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
    let _: () = proxy.method_call(CONTROL, "SetCloseMode", ("ok",)).unwrap();

    // 4. Portal owner replaced by another connection: Close must never be sent
    //    to the replacement owner and suspend_for_capture must fail.
    global.enable(prefs).unwrap();
    let _: () = proxy
        .method_call(CONTROL, "TransferPortalOwner", ())
        .unwrap();
    assert!(
        global.suspend_for_capture().is_err(),
        "owner change must reject unconfirmed capture suspension"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
    let (impostor_closes,): (u32,) = proxy
        .method_call(CONTROL, "RestorePortalOwner", ())
        .unwrap();
    assert_eq!(
        impostor_closes, 0,
        "Session.Close must never be sent to a replacement portal owner"
    );

    // 5. Portal owner vanished completely (NameHasNoOwner): must fail and mark
    //    reauthorization required rather than fabricating success.
    global.enable(prefs).unwrap();
    let _: () = proxy
        .method_call(CONTROL, "ReleasePortalOwner", ())
        .unwrap();
    assert!(
        global.suspend_for_capture().is_err(),
        "missing portal owner must reject unconfirmed capture suspension"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
    let _: () = proxy
        .method_call(CONTROL, "ReclaimPortalOwner", ())
        .unwrap();

    // 6. Portal-initiated Session.Closed signal before capture leaves shortcuts
    //    released; suspend_for_capture succeeds while preserving reauth status.
    global.enable(prefs).unwrap();
    let _: () = proxy.method_call(CONTROL, "EmitClosed", ()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while global.status()["enabled"] == true {
        assert!(
            Instant::now() < deadline,
            "Session.Closed signal was not observed"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(global.status()["recoveryReason"], "session_closed");
    global.suspend_for_capture().unwrap();
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
}
async fn verify_restore_preference_race_contracts(
    control: &Connection,
    prefs: &openless_core::UserPreferences,
) {
    let proxy = control.with_proxy(CONTROL, PATH, Duration::from_secs(3));
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (true,))
        .unwrap();
    let _: () = proxy
        .method_call(CONTROL, "SetBlockList", (false,))
        .unwrap();
    let global = Arc::new(openless_linux_host::GlobalShortcuts::default());
    let mut rebound_prefs = prefs.clone();
    rebound_prefs.dictation_hotkey = openless_core::shared_types::ShortcutBinding {
        primary: "F16".into(),
        modifiers: vec![],
    };
    let expected_err = "Shortcut settings changed; authorize the updated desktop shortcuts again";

    // Deterministic pre-execute race: restore is reserved and the worker thread
    // is spawned and paused BEFORE run_reserved_restore() starts D-Bus IO.
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let token = global
        .reserve_restore(prefs, cancel.clone())
        .unwrap()
        .expect("should reserve restore");
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let entered_thread = entered.clone();
    let release_thread = release.clone();
    let restore_global = global.clone();
    let restore_cancel = cancel.clone();
    let restore_thread = std::thread::spawn(move || {
        entered_thread.wait();
        release_thread.wait();
        restore_global.run_reserved_restore(token, restore_cancel)
    });
    entered.wait();
    assert!(global.check_preferences_changed(&rebound_prefs));
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(global.status()["authorizing"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert_eq!(global.status()["error"], expected_err);
    release.wait();
    assert!(restore_thread.join().unwrap().is_err());
    let after: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(
        after, before,
        "restore cancelled before start must not touch the portal or resurrect old bindings"
    );
    assert_eq!(global.status()["enabled"], false);
    assert!(!global.has_shortcut("dictation"));
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert_eq!(global.status()["error"], expected_err);

    // Re-authorizing the updated bindings immediately succeeds without a stuck slot.
    global.enable(&rebound_prefs).unwrap();
    assert_eq!(global.status()["enabled"], true);
    assert_eq!(global.status()["reauthorizationRequired"], false);
    global.disable();

    // In-flight reserved restore blocked in ListShortcuts: concurrent enable must
    // be rejected (no duplicate dialog), preference change must cancel and send
    // Request.Close, delayed Response must be ignored, and stale disable_if_token
    // must never tear down a newer session.
    let _: () = proxy.method_call(CONTROL, "SetBlockList", (true,)).unwrap();
    let before: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    let (closes_before,): (u32,) = proxy.method_call(CONTROL, "RequestStats", ()).unwrap();
    let cancel_in_flight = Arc::new(AtomicBool::new(false));
    let stale_token = global
        .reserve_restore(prefs, cancel_in_flight.clone())
        .unwrap()
        .expect("should reserve in-flight restore");
    let restore_global = global.clone();
    let restore_cancel = cancel_in_flight.clone();
    let restore_thread = std::thread::spawn(move || {
        restore_global.run_reserved_restore(stale_token, restore_cancel)
    });
    wait_list_calls(&proxy, before.1 + 1).await;
    assert!(
        global.enable(&rebound_prefs).is_err(),
        "concurrent enable must be rejected while restore is active to prevent duplicate dialogs"
    );
    let during: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
    assert_eq!(
        during.2, before.2,
        "rejected concurrent enable must not call BindShortcuts"
    );
    assert!(global.check_preferences_changed(&rebound_prefs));
    assert!(cancel_in_flight.load(Ordering::Acquire));
    wait_request_closes(&proxy, closes_before + 1).await;
    let _: () = proxy.method_call(CONTROL, "ReleaseList", ()).unwrap();
    assert!(restore_thread.join().unwrap().is_err());
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["authorizing"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.has_shortcut("dictation"));

    let _: () = proxy
        .method_call(CONTROL, "SetBlockList", (false,))
        .unwrap();
    global.enable(&rebound_prefs).unwrap();
    assert_eq!(global.status()["enabled"], true);
    // Late cleanup from the invalidated restore token must never disable the new session.
    global.disable_if_token(stale_token);
    assert_eq!(global.status()["enabled"], true);
    assert!(global.has_shortcut("dictation"));
    global.disable();
    let _: () = proxy
        .method_call(CONTROL, "SetListDictationOnly", (false,))
        .unwrap();
}
async fn wait_list_calls(proxy: &dbus::blocking::Proxy<'_, &Connection>, expected: u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let current: (u32, u32, u32) = proxy.method_call(CONTROL, "PortalStats", ()).unwrap();
        if current.1 == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "blocked ListShortcuts did not reach portal"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
async fn wait_request_closes(proxy: &dbus::blocking::Proxy<'_, &Connection>, expected: u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (current,): (u32,) = proxy.method_call(CONTROL, "RequestStats", ()).unwrap();
        if current == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "cancelled request did not send Request.Close"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
fn wait_event(
    global: &openless_linux_host::GlobalShortcuts,
) -> openless_linux_host::LinuxHotkeyEvent {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let events = global.drain();
        if !events.is_empty() {
            assert_eq!(events.len(), 1);
            return events[0];
        }
        assert!(Instant::now() < deadline, "portal event did not arrive");
        std::thread::park_timeout(Duration::from_millis(50));
    }
}
#[tokio::test]
#[ignore = "requires the isolated GTK/Wayland text probe, never the user's desktop"]
async fn real_gtk_field() {
    use openless_core::{BackendErrorCode, InsertOutcome, SessionId, TextInserter};

    assert_eq!(
        std::env::var("OPENLESS_REAL_TEXT_PROBE").as_deref(),
        Ok("1"),
        "run with platforms/linux/scripts/test-real-gtk-field.sh"
    );
    assert_eq!(std::env::var("GDK_BACKEND").as_deref(), Ok("wayland"));
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
    assert!(std::env::var_os("DISPLAY").is_none());
    let control = Connection::new_session().unwrap();
    let proxy = control.with_proxy(
        "org.openless.RealTextProbe",
        "/org/openless/Probe",
        Duration::from_secs(3),
    );
    let access = Arc::new(openless_linux_host::TextAccess::default());
    access.enable().unwrap();
    let (ready,): (bool,) = proxy
        .method_call("org.openless.RealTextProbe", "Ready", ())
        .unwrap();
    assert!(ready, "the fixture must start on its non-editable button");
    assert!(access.capture_field().is_err());
    let _: () = proxy
        .method_call("org.openless.RealTextProbe", "Focus", ())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while access.status()["targetAvailable"] != true {
        assert!(
            Instant::now() < deadline,
            "real GTK field focus was not recognized"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let field = access.capture_field().unwrap();
    assert_eq!(field.original(), "原始 text");
    field.replace(field.original(), "全字段替换 中文").unwrap();
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "全字段替换 中文");
    let stale = access.capture_field().unwrap();
    let _: () = proxy
        .method_call("org.openless.RealTextProbe", "SetText", ("用户另行修改",))
        .unwrap();
    let stale_error = stale
        .replace(stale.original(), "禁止覆盖")
        .expect_err("an external edit invalidates the captured value");
    assert_eq!(stale_error.code, BackendErrorCode::InvalidState);
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "用户另行修改");
    let _: () = proxy
        .method_call("org.openless.RealTextProbe", "CaretEnd", ())
        .unwrap();
    let id = SessionId::new();
    let target = openless_linux_host::LinuxTextInserter::new(access.clone(), Default::default(), Default::default())
        .capture_target_for_session(id)
        .unwrap();
    let session = target
        .inserter
        .begin(id, Arc::new(openless_core::DictationContext::default()))
        .await
        .unwrap();
    assert_eq!(
        session.finish(" 加入 Unicode".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "用户另行修改 加入 Unicode");
    let revoked = access.capture_field().unwrap();
    access.disable();
    let revoked_error = revoked
        .replace(revoked.original(), "revoked")
        .expect_err("disabling access revokes an unused capture");
    assert_eq!(revoked_error.code, BackendErrorCode::InvalidState);
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "用户另行修改 加入 Unicode");
}

#[test]
fn disconnect_client_child() {
    if std::env::var_os("OPENLESS_NATIVE_DISCONNECT_CLIENT").is_none() {
        return;
    }
    let global = openless_linux_host::GlobalShortcuts::default();
    global.set_waker(std::thread::current());
    let prefs = openless_core::UserPreferences::default_for_profile(
        &openless_linux_host::default_linux_platform_profile(),
    );
    global.enable(&prefs).unwrap();
    assert_eq!(global.status()["enabled"], true);
    println!("DISCONNECT_SESSION_READY");
    let _ = std::io::stdout().flush();
    let mut ack = String::new();
    std::io::stdin().read_line(&mut ack).unwrap();
    let err = global
        .suspend_for_capture()
        .expect_err("disconnected session bus must never fabricate a confirmed capture release");
    assert!(
        err.message.contains("connection failed"),
        "expected transport disconnect error, got: {err}"
    );
    assert_eq!(global.status()["enabled"], false);
    assert_eq!(global.status()["reauthorizationRequired"], true);
    assert!(!global.finish_capture());
}

fn spawn_private_bus_and_server() -> (std::path::PathBuf, String, Child, Child) {
    let root = std::env::temp_dir().join(format!("openless-native-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let config = root.join("bus.conf");
    std::fs::write(
        &config,
        r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><policy context="default"><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#,
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .args(["--nofork", "--print-address=1"])
        .arg(format!("--config-file={}", config.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut address = String::new();
    std::io::BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let address = address.trim().to_string();
    let mut server = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "service_child", "--nocapture"])
        .env("OPENLESS_NATIVE_SERVER", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = std::io::BufReader::new(server.stdout.take().unwrap());
    let mut line = String::new();
    loop {
        line.clear();
        assert!(
            output.read_line(&mut line).unwrap() > 0,
            "synthetic native service exited"
        );
        if line.contains("NATIVE_SERVICE_READY") {
            break;
        }
    }
    (root, address, daemon, server)
}

#[test]
fn private_bus_portal_and_accessibility_contracts() {
    let (root, address, mut daemon, mut server) = spawn_private_bus_and_server();
    let mut client = Command::new(std::env::current_exe().unwrap());
    let x11 = std::env::var("OPENLESS_PRIVATE_XVFB").as_deref() == Ok("1");
    if x11 {
        client.env_remove("WAYLAND_DISPLAY");
    } else {
        // The private bus alone provides no X server. Never use a developer's
        // :99 or another session's keyboard to stand in for the fixture.
        client
            .env_remove("DISPLAY")
            .env("WAYLAND_DISPLAY", root.join("private-wayland"));
    }
    let status = client
        .args(["--exact", "client_child", "--nocapture"])
        .env("OPENLESS_NATIVE_CLIENT", "1")
        .env("PATH", "/nonexistent-openless-path")
        .env_remove("OPENLESS_GUI_EXECUTABLE")
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .status();
    let _ = server.kill();
    let _ = server.wait();
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(root);
    assert!(status.unwrap().success());
    if x11 {
        println!("PASS portal and AT-SPI writeback with the same X11 keyboard owner");
    }
}

#[test]
fn portal_suspend_disconnect_never_fabricates_success() {
    let (root, address, mut daemon, mut server) = spawn_private_bus_and_server();
    let mut client = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "disconnect_client_child", "--nocapture"])
        .env("OPENLESS_NATIVE_DISCONNECT_CLIENT", "1")
        .env("DISPLAY", ":99")
        .env_remove("WAYLAND_DISPLAY")
        .env("PATH", "/nonexistent-openless-path")
        .env_remove("OPENLESS_GUI_EXECUTABLE")
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut client_out = std::io::BufReader::new(client.stdout.take().unwrap());
    let mut line = String::new();
    loop {
        line.clear();
        assert!(
            client_out.read_line(&mut line).unwrap() > 0,
            "disconnect client exited before establishing session"
        );
        if line.contains("DISCONNECT_SESSION_READY") {
            break;
        }
    }
    // Kill the D-Bus daemon BEFORE the synthetic service so the client observes
    // a genuine bus disconnect rather than NameOwnerChanged from service exit.
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = server.kill();
    let _ = server.wait();
    {
        let mut stdin = client.stdin.take().unwrap();
        stdin.write_all(b"DAEMON_KILLED\n").unwrap();
        stdin.flush().unwrap();
    }
    let status = client.wait();
    let _ = std::fs::remove_dir_all(root);
    assert!(status.unwrap().success());
}
