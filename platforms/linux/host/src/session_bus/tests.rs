use super::*;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::process::{Child, Command, Stdio};

struct DaemonGuard(Child);
impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_private_daemon(socket_path: &Path) -> (DaemonGuard, String) {
    let config = socket_path.with_extension("conf");
    std::fs::write(
        &config,
        format!(
            "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>",
            socket_path.display()
        ),
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .arg("--nofork")
        .arg("--print-address=1")
        .arg(format!("--config-file={}", config.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    (DaemonGuard(daemon), address.trim().to_owned())
}

fn wait_until_in_flight(pool: &HandshakePool, expected: usize) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while pool.in_flight_count() != expected {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for in_flight_count == {expected} (actual: {})",
            pool.in_flight_count()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn address_resolution_allows_only_existing_local_unix_buses_and_never_autolaunches() {
    let temp = tempfile::tempdir().unwrap();
    let spaced = temp.path().join("run dir,1");
    std::fs::create_dir(&spaced).unwrap();
    let bus_socket = spaced.join("bus");

    assert!(resolve_session_address(None, None).is_none());
    assert!(resolve_session_address(None, Some(spaced.as_os_str())).is_none());

    // A regular file named `bus` is not an existing Unix socket.
    std::fs::write(&bus_socket, b"not-a-socket").unwrap();
    assert!(resolve_session_address(None, Some(spaced.as_os_str())).is_none());
    std::fs::remove_file(&bus_socket).unwrap();

    let _listener = UnixListener::bind(&bus_socket).unwrap();
    let runtime_resolved = resolve_session_address(None, Some(spaced.as_os_str())).unwrap();
    assert!(runtime_resolved.0.starts_with("unix:path="));
    assert!(runtime_resolved.0.contains("%20"));
    assert!(runtime_resolved.0.contains("%2c"));

    // Explicit empty DBUS_SESSION_BUS_ADDRESS must not fall back to XDG_RUNTIME_DIR.
    assert!(resolve_session_address(Some(OsStr::new("")), Some(spaced.as_os_str())).is_none());

    // Reject autolaunch, exec, network, server-only, relative, NUL, and nonexistent paths.
    for rejected in [
        "autolaunch:",
        "autolaunch:scope=install-path",
        "unixexec:path=/bin/true",
        "tcp:host=127.0.0.1,port=1234",
        "nonce-tcp:host=127.0.0.1,port=1234",
        "unix:tmpdir=/tmp",
        "unix:dir=/tmp",
        "unix:path=relative/bus",
        "unix:path=/nonexistent/openless-missing-bus",
        "unix:path=/tmp/bad%00bus",
        "unix:path=/tmp/bad%2",
    ] {
        assert!(
            resolve_session_address(Some(OsStr::new(rejected)), Some(spaced.as_os_str())).is_none(),
            "expected address to be rejected: {rejected}"
        );
    }

    // Strip autolaunch fallbacks while preserving a valid local socket entry.
    let mixed = format!("{};autolaunch:", runtime_resolved.0);
    assert_eq!(
        resolve_session_address(Some(OsStr::new(&mixed)), None),
        Some(runtime_resolved.clone())
    );

    // Abstract Unix sockets and unix:runtime=yes are supported locally.
    let abstract_addr =
        "unix:abstract=/tmp/openless-abstract-test,guid=0123456789abcdef0123456789abcdef";
    assert_eq!(
        resolve_session_address(Some(OsStr::new(abstract_addr)), None),
        Some(SessionAddress(abstract_addr.to_owned()))
    );
    assert_eq!(
        resolve_session_address(
            Some(OsStr::new("unix:runtime=yes")),
            Some(spaced.as_os_str())
        ),
        Some(runtime_resolved)
    );
    assert!(resolve_session_address(Some(OsStr::new("unix:runtime=yes")), None).is_none());
}

#[test]
fn stalled_authentication_is_bounded_and_shared_across_requests() {
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("stalled.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let stalled = resolve_session_address(
        Some(OsStr::new(&format!("unix:path={}", socket.display()))),
        None,
    )
    .unwrap();

    let healthy_sock = temp.path().join("healthy.sock");
    let (_daemon, healthy_raw) = start_private_daemon(&healthy_sock);
    let healthy = resolve_session_address(Some(OsStr::new(&healthy_raw)), None).unwrap();

    let mut bus = SessionBus::isolated();
    let start = Instant::now();
    for _ in 0..6 {
        assert!(bus
            .connect_to(stalled.clone(), Instant::now() + Duration::from_millis(40))
            .is_none());
        assert_eq!(
            bus.pool.in_flight_count(),
            1,
            "a single hung session must never occupy more than one handshake slot"
        );
    }
    assert!(start.elapsed() < Duration::from_secs(2));

    // A second concurrent caller waiting on the same hung session shares the
    // existing handshake and wakes promptly on cancellation.
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_flag = Arc::clone(&cancelled);
    let pool = Arc::clone(&bus.pool);
    let target = stalled.clone();
    let waiter = std::thread::spawn(move || {
        pool.connect(
            &target,
            Instant::now() + Duration::from_secs(10),
            Some(&cancel_flag),
        )
    });
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(bus.pool.in_flight_count(), 1);
    let cancel_start = Instant::now();
    cancelled.store(true, Ordering::Release);
    assert_eq!(
        waiter.join().unwrap().err(),
        Some(ConnectError::CancelledOrTimedOut)
    );
    assert!(cancel_start.elapsed() < Duration::from_secs(1));

    // A replacement healthy bus succeeds on the second slot even while the
    // first bus remains hung indefinitely.
    let conn = bus
        .connect_to(healthy.clone(), Instant::now() + Duration::from_secs(2))
        .expect("replacement bus must connect via the free second slot");
    assert!(conn.channel().is_connected());
    assert_eq!(bus.pool.in_flight_count(), 1);

    // Two distinct hung sessions saturate the cap so a third stalled socket
    // never spawns an unbounded third thread.
    let socket_2 = temp.path().join("stalled-2.sock");
    let listener_2 = UnixListener::bind(&socket_2).unwrap();
    let stalled_2 = resolve_session_address(
        Some(OsStr::new(&format!("unix:path={}", socket_2.display()))),
        None,
    )
    .unwrap();
    let socket_3 = temp.path().join("stalled-3.sock");
    let _listener_3 = UnixListener::bind(&socket_3).unwrap();
    let stalled_3 = resolve_session_address(
        Some(OsStr::new(&format!("unix:path={}", socket_3.display()))),
        None,
    )
    .unwrap();

    assert!(bus
        .connect_to(stalled_2, Instant::now() + Duration::from_millis(40))
        .is_none());
    assert_eq!(bus.pool.in_flight_count(), MAX_PENDING_HANDSHAKES);
    assert!(bus
        .connect_to(stalled_3, Instant::now() + Duration::from_millis(40))
        .is_none());
    assert_eq!(
        bus.pool.in_flight_count(),
        MAX_PENDING_HANDSHAKES,
        "pending handshake threads must stay strictly bounded"
    );

    drop(listener);
    drop(listener_2);
    wait_until_in_flight(&bus.pool, 0);
}
