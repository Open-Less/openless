#![cfg(target_os = "linux")]

use std::{
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[test]
fn help_and_version_never_start_a_daemon_or_create_local_state() {
    let dir = tempfile::tempdir().unwrap();
    for (flag, expected) in [
        ("--help", "openless-cli ctl --help"),
        ("-h", "openless-cli ctl --help"),
        ("--version", openless_linux_host::update_check::app_version()),
        ("-V", openless_linux_host::update_check::app_version()),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_openless-cli"))
            .arg(flag)
            .env("OPENLESS_DATA_DIR", dir.path().join("data"))
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("HOME", dir.path())
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{flag} started a long-running process");
            }
            thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{flag}: {output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }
}
