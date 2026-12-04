//! A private bus and fake login1 owners; never touches the user's system bus.
use super::*;
use dbus::{
    blocking::SyncConnection,
    channel::{MatchingReceiver, Sender},
};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
};
const NAME: &str = "org.freedesktop.login1";
const SESSION: &str = "/org/freedesktop/login1/session/test";
struct Daemon(std::process::Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn owner_replacement_rebinds_on_a_private_bus_without_reviving_capture() {
    let mut daemon = Daemon(
        Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut address = String::new();
    BufReader::new(daemon.0.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "session_lifecycle::bus_tests::isolated_owner_rebind_child",
            "--nocapture",
        ])
        .env("OPENLESS_LOGIN_TEST_BUS", address.trim())
        .env("DBUS_SYSTEM_BUS_ADDRESS", address.trim());
    let result =
        crate::active_window::bounded_probe_output(&mut child, Duration::from_secs(12), 65536)
            .expect("private login1 child timed out");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}
fn fake(
    address: &str,
    locked: Arc<AtomicBool>,
) -> (
    Arc<SyncConnection>,
    Arc<AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let connection = Arc::new(SyncConnection::new_address(address).unwrap());
    connection.request_name(NAME, false, false, true).unwrap();
    connection.start_receive(
        dbus::message::MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let member = message.member().unwrap().to_string();
            let reply = match member.as_str() {
                "GetSessionByPID" | "GetSession" => message
                    .method_return()
                    .append1(dbus::Path::new(SESSION).unwrap()),
                "Get" => {
                    let (_, property): (String, String) = message.read2().unwrap();
                    match property.as_str() {
                        "User" => message.method_return().append1(dbus::arg::Variant((
                            unsafe { libc::geteuid() },
                            dbus::Path::new("/org/freedesktop/login1/user/test").unwrap(),
                        ))),
                        "Active" => message.method_return().append1(dbus::arg::Variant(true)),
                        "LockedHint" => message
                            .method_return()
                            .append1(dbus::arg::Variant(locked.load(Ordering::Acquire))),
                        "PreparingForSleep" => {
                            message.method_return().append1(dbus::arg::Variant(false))
                        }
                        _ => panic!("unexpected login1 property"),
                    }
                }
                _ => panic!("unexpected login1 method"),
            };
            connection.send(reply).unwrap();
            true
        }),
    );
    let stop = Arc::new(AtomicBool::new(false));
    let finished = stop.clone();
    let worker = connection.clone();
    let thread = std::thread::spawn(move || {
        while !finished.load(Ordering::Acquire) {
            worker.process(Duration::from_millis(20)).unwrap();
        }
    });
    (connection, stop, thread)
}
#[test]
fn isolated_owner_rebind_child() {
    let Ok(address) = std::env::var("OPENLESS_LOGIN_TEST_BUS") else {
        return;
    };
    std::panic::set_hook(Box::new(|info| println!("private login1 fixture: {info}")));
    let (first, first_stop, first_thread) = fake(&address, Arc::new(AtomicBool::new(false)));
    let stop = Arc::new(AtomicBool::new(false));
    let watch_stop = stop.clone();
    let (tx, rx) = mpsc::channel();
    let watcher = std::thread::spawn(move || {
        watch(
            |event| {
                let _ = tx.send(event);
            },
            watch_stop,
        )
        .unwrap()
    });
    let mut state = SessionState::default();
    let initial = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(
        initial,
        SessionEvent::Rebound {
            active: true,
            locked: false,
            ..
        }
    ));
    assert!(!state.apply(initial));
    let old_capture = Arc::new(AtomicBool::new(false));
    let _old_native=admit_capture(&old_capture).unwrap();
    // The former owner stays connected and serves methods. NameOwnerChanged,
    // rather than a disconnected proxy, must invalidate this generation.
    first
        .send(
            dbus::Message::new_method_call(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ReleaseName",
            )
            .unwrap()
            .append1(NAME),
        )
        .unwrap();
    let lost = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(lost, SessionEvent::Lost);
    fence_capture(state.apply(lost));
    assert!(old_capture.load(Ordering::Acquire));
    let locked = Arc::new(AtomicBool::new(true));
    let (second, second_stop, second_thread) = fake(&address, locked.clone());
    let rebound = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(
        rebound,
        SessionEvent::Rebound { locked: true, .. }
    ));
    fence_capture(state.apply(rebound));
    assert!(capture_blocked());
    locked.store(false, Ordering::Release);
    second
        .send(
            dbus::Message::new_signal(
                SESSION,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
            )
            .unwrap()
            .append3(
                "org.freedesktop.login1.Session",
                dbus::arg::PropMap::new(),
                Vec::<String>::new(),
            ),
        )
        .unwrap();
    let unlocked = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    fence_capture(state.apply(unlocked));
    assert!(!capture_blocked());
    assert!(old_capture.load(Ordering::Acquire));
    let new_capture = Arc::new(AtomicBool::new(false));
    let _new_native=admit_capture(&new_capture).unwrap();
    assert!(!new_capture.load(Ordering::Acquire));
    stop.store(true, Ordering::Release);
    watcher.join().unwrap();
    first_stop.store(true, Ordering::Release);
    second_stop.store(true, Ordering::Release);
    first_thread.join().unwrap();
    second_thread.join().unwrap();
}
