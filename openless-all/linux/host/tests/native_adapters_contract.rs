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
    io::BufRead,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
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

#[test]
fn service_child() {
    if std::env::var_os("OPENLESS_NATIVE_SERVER").is_none() {
        return;
    }
    let connection = SyncConnection::new_session().unwrap();
    for name in [
        CONTROL,
        "org.freedesktop.portal.Desktop",
        "org.a11y.Bus",
        "org.a11y.atspi.Registry",
    ] {
        connection.request_name(name, false, true, false).unwrap();
    }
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
    }));
    let run = Arc::new(AtomicBool::new(true));
    let running = run.clone();
    connection.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let interface = message.interface().unwrap().to_string();
            let method = message.member().unwrap().to_string();
            let mut field = field.lock().unwrap();
            let reply = match (interface.as_str(), method.as_str()) {
                ("org.freedesktop.DBus.Properties", "Get") => {
                    let (interface, name): (String, String) = message.read2().unwrap();
                    if interface == "org.freedesktop.portal.GlobalShortcuts" {
                        message.method_return().append1(Variant(2u32))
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
                ("org.freedesktop.portal.GlobalShortcuts", "BindShortcuts") => {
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
                    if !message.get_no_reply() {
                        connection.send(message.method_return()).unwrap();
                    }
                    connection
                        .send(
                            dbus::Message::new_signal(
                                message.path().unwrap().to_string(),
                                "org.freedesktop.portal.Session",
                                "Closed",
                            )
                            .unwrap()
                            .append1(PropMap::new()),
                        )
                        .unwrap();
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
                    field.caret = position + text.chars().count() as i32;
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
                (CONTROL, "SetText") => {
                    field.text = message.read1().unwrap();
                    field.caret = field.text.chars().count() as i32;
                    message.method_return()
                }
                (CONTROL, "SetRole") => {
                    field.role = message.read1().unwrap();
                    message.method_return()
                }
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
    while run.load(Ordering::Acquire) {
        connection.process(Duration::from_secs(1)).unwrap();
    }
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
    // Capturing a replacement must release the compositor's old binding, not
    // merely swallow the signal. Restore from the new preferences on close.
    global.suspend_for_capture().unwrap();
    assert_eq!(global.status()["enabled"], false);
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
    let inserter = openless_linux_host::LinuxTextInserter::new(access.clone());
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
    session.finish(" 加入 Unicode".into()).await.unwrap();
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 1);
    assert_eq!(text, "原始 text 加入 Unicode");
    assert!(session.finish("duplicate".into()).await.is_err());
    let field = access.capture_field().unwrap();
    let original = field.original().to_string();
    let _: () = proxy
        .method_call(CONTROL, "SetText", ("externally modified",))
        .unwrap();
    assert!(field.replace(&original, "must not overwrite").is_err());
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 1);
    assert_eq!(text, "externally modified");
    let field = access.capture_field().unwrap();
    field.replace(field.original(), "完整替换").unwrap();
    let (_, writes, text): (u32, u32, String) = proxy.method_call(CONTROL, "Stats", ()).unwrap();
    assert_eq!(writes, 2);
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
    assert_eq!(writes, 4);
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
    assert!(std::env::var_os("OPENLESS_REAL_TEXT_PROBE").is_some());
    let control = Connection::new_session().unwrap();
    let proxy = control.with_proxy(
        "org.openless.RealTextProbe",
        "/org/openless/Probe",
        Duration::from_secs(3),
    );
    let access = Arc::new(openless_linux_host::TextAccess::default());
    access.enable().unwrap();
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
    assert!(stale.replace(stale.original(), "禁止覆盖").is_err());
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "用户另行修改");
    let _: () = proxy
        .method_call("org.openless.RealTextProbe", "CaretEnd", ())
        .unwrap();
    use openless_core::TextInserter;
    let target = openless_linux_host::LinuxTextInserter::new(access.clone())
        .capture_target_for_session(openless_core::SessionId::new())
        .unwrap();
    let session = target
        .inserter
        .begin(
            openless_core::SessionId::new(),
            Arc::new(openless_core::DictationContext::default()),
        )
        .await
        .unwrap();
    session.finish(" 加入 Unicode".into()).await.unwrap();
    let (value,): (String,) = proxy
        .method_call("org.openless.RealTextProbe", "Text", ())
        .unwrap();
    assert_eq!(value, "用户另行修改 加入 Unicode");
    access.disable();
    assert!(field.replace(field.original(), "revoked").is_err());
}

#[test]
fn private_bus_portal_and_accessibility_contracts() {
    let root = std::env::temp_dir().join(format!("openless-native-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let config = root.join("bus.conf");
    std::fs::write(&config,r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><policy context="default"><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#).unwrap();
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
    let mut server = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "service_child", "--nocapture"])
        .env("OPENLESS_NATIVE_SERVER", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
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
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "client_child", "--nocapture"])
        .env("OPENLESS_NATIVE_CLIENT", "1")
        .env_remove("OPENLESS_GUI_EXECUTABLE")
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
        .status();
    let _ = server.kill();
    let _ = server.wait();
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(root);
    assert!(status.unwrap().success());
}
