#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

fn configure_cli<'a>(cmd: &'a mut Command, root: &Path) -> &'a mut Command {
    // Every XDG root points inside the isolated home so the child can never
    // write into the real ~/.cache, ~/.local or ~/.config, and XDG_RUNTIME_DIR
    // is created 0700 by prepare_isolated_dirs as the spec requires.
    cmd.env("OPENLESS_DATA_DIR", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("home/data"))
        .env("XDG_CACHE_HOME", root.join("home/cache"))
        .env("XDG_STATE_HOME", root.join("home/state"))
        .env("XDG_CONFIG_HOME", root.join("home/config"))
        .env_remove("OPENLESS_CTL_SOCKET")
        .env_remove("OPENLESS_EDITION")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
}

fn prepare_isolated_dirs(root: &Path) {
    for name in ["data", "run", "home"] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + timeout;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("command timed out after {timeout:?}: {cmd:?}");
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

fn send_raw_ctl(socket: &Path, request: &Value) -> Value {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut payload = serde_json::to_vec(request).unwrap();
    payload.push(b'\n');
    stream.write_all(&payload).unwrap();
    stream.flush().unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(line.trim()).unwrap()
}

struct DaemonGuard {
    child: Option<Child>,
    socket: std::path::PathBuf,
}

impl DaemonGuard {
    fn wait_exit(&mut self, timeout: Duration) -> std::process::ExitStatus {
        let child = self.child.as_mut().expect("daemon child present");
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                self.child = None;
                return status;
            }
            if Instant::now() >= deadline {
                panic!("daemon did not exit within {timeout:?}");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if let Ok(mut stream) = UnixStream::connect(&self.socket) {
                let _ = stream.write_all(b"{\"cmd\":\"shutdown\"}\n");
                let _ = stream.flush();
            }
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn cold_start_cancel_intent_exits_cleanly_without_leaving_daemon() {
    let dir = tempfile::tempdir().unwrap();
    prepare_isolated_dirs(dir.path());
    for flag in ["--cancel-dictation", "--cancel"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
        cmd.arg(flag);
        configure_cli(&mut cmd, dir.path());
        let output = run_with_timeout(&mut cmd, Duration::from_secs(5));
        assert!(output.status.success(), "{flag}: {output:?}");
        assert!(
            !dir.path().join("run/openless/openless-ctl.sock").exists(),
            "{flag} left control socket behind"
        );
        assert!(
            !dir.path().join("run/openless/openless-web.sock").exists(),
            "{flag} left instance socket behind"
        );
    }
}

#[test]
fn cold_start_toggle_intent_fails_cleanly_when_login_bus_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    prepare_isolated_dirs(dir.path());
    let missing_bus = format!(
        "unix:path={}",
        dir.path().join("missing-system.sock").display()
    );
    for flag in ["--toggle-dictation", "--toggle-qa"] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
        cmd.arg(flag);
        configure_cli(&mut cmd, dir.path()).env("DBUS_SYSTEM_BUS_ADDRESS", &missing_bus);
        let output = run_with_timeout(&mut cmd, Duration::from_secs(10));
        assert!(!output.status.success(), "{flag}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        if flag == "--toggle-qa" {
            assert_eq!(output.status.code(), Some(2));
            assert!(stderr.contains(openless_core::qa_service::VOICE_QUESTIONS_UNAVAILABLE));
        }
        assert!(
            stderr.contains("OpenLess:"),
            "{flag} must report startup/intent error: {stderr}"
        );
        assert!(
            !dir.path().join("run/openless/openless-ctl.sock").exists(),
            "{flag} left control socket behind"
        );
        assert!(
            !dir.path().join("run/openless/openless-web.sock").exists(),
            "{flag} left instance socket behind"
        );
    }
}

#[test]
fn cold_start_toggle_intent_fails_cleanly_when_ctl_socket_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    prepare_isolated_dirs(dir.path());
    let blocker = dir.path().join("not-a-dir");
    fs::write(&blocker, b"").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
    cmd.arg("--toggle-dictation");
    configure_cli(&mut cmd, dir.path()).env("OPENLESS_CTL_SOCKET", blocker.join("ctl.sock"));
    let output = run_with_timeout(&mut cmd, Duration::from_secs(10));
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("control socket unavailable"),
        "expected control socket failure, got: {stderr}"
    );
    assert!(
        !dir.path().join("run/openless/openless-web.sock").exists(),
        "left instance socket behind"
    );
}

#[test]
fn running_headless_daemon_handles_forwarded_cli_intents_and_rejects_show_main() {
    let dir = tempfile::tempdir().unwrap();
    prepare_isolated_dirs(dir.path());
    let socket = dir.path().join("run/openless/openless-ctl.sock");
    let mut daemon_cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
    configure_cli(&mut daemon_cmd, dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut daemon = DaemonGuard {
        child: Some(daemon_cmd.spawn().unwrap()),
        socket: socket.clone(),
    };

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = daemon.child.as_mut().unwrap().try_wait().unwrap() {
            daemon.child = None;
            panic!("daemon exited early with {status}");
        }
        let mut status_cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
        status_cmd.args(["ctl", "status", "--json"]);
        configure_cli(&mut status_cmd, dir.path());
        let output = run_with_timeout(&mut status_cmd, Duration::from_secs(5));
        if output.status.success() {
            let status: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(status["headless"], true, "{status}");
            break;
        }
        if Instant::now() >= deadline {
            panic!("daemon did not become ready: {output:?}");
        }
        thread::sleep(Duration::from_millis(50));
    }

    for args in [
        &["--cancel-dictation"][..],
        &["--cancel"][..],
        &["--minimized", "--cancel-dictation"][..],
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
        cmd.args(args);
        configure_cli(&mut cmd, dir.path());
        let output = run_with_timeout(&mut cmd, Duration::from_secs(10));
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    let cancel_reply = send_raw_ctl(
        &socket,
        &json!({"cmd": "desktop_launch", "intent": {"kind": "cli", "intent": "cancel_dictation"}}),
    );
    assert_eq!(
        cancel_reply,
        json!({"ok": true, "outcome": {"type": "noop"}})
    );

    let show_main_reply = send_raw_ctl(
        &socket,
        &json!({"cmd": "desktop_launch", "intent": {"kind": "show_main"}}),
    );
    assert_eq!(show_main_reply["ok"], false, "{show_main_reply}");
    assert!(
        show_main_reply["error"]
            .as_str()
            .is_some_and(|message| message.contains("headless")),
        "{show_main_reply}"
    );

    let mut stop_cmd = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
    stop_cmd.args(["ctl", "stop"]);
    configure_cli(&mut stop_cmd, dir.path());
    let stop_output = run_with_timeout(&mut stop_cmd, Duration::from_secs(10));
    assert!(!stop_output.status.success(), "no-session stop must fail");
    assert!(
        !stop_output.stderr.is_empty(),
        "no-session stop must report an error"
    );

    let mut daemon_stop = Command::new(env!("CARGO_BIN_EXE_openless-cli"));
    daemon_stop.args(["ctl", "daemon", "stop"]);
    configure_cli(&mut daemon_stop, dir.path());
    let output = run_with_timeout(&mut daemon_stop, Duration::from_secs(5));
    assert!(output.status.success(), "{output:?}");
    assert!(daemon.wait_exit(Duration::from_secs(15)).success());
}

#[test]
fn launcher_script_preserves_cli_intents_and_supports_short_version() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let lib = dir.path().join("lib/openless");
    let share = dir.path().join("share/openless");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&lib).unwrap();
    fs::create_dir_all(&share).unwrap();

    let launcher = bin.join("openless");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/openless");
    fs::copy(&source, &launcher).unwrap();
    // Another test can fork while this script is being copied. Invoke the
    // package's interpreter directly so an inherited writable fd cannot
    // race execve(launcher) with ETXTBSY.
    let run_launcher = || {
        let mut command = Command::new("bash");
        command.arg(&launcher);
        command
    };
    fs::write(share.join("version"), "OpenLess 9.9.9-test\n").unwrap();
    fs::write(share.join("edition"), "cli\n").unwrap();

    let stub = "#!/usr/bin/env bash\nprintf '%s\\n' \"$@\"\n";
    let cli_bin = lib.join("openless-cli");
    fs::write(&cli_bin, stub).unwrap();
    fs::set_permissions(&cli_bin, fs::Permissions::from_mode(0o755)).unwrap();

    for flag in ["-V", "--version"] {
        let mut cmd = run_launcher();
        cmd.arg(flag);
        configure_cli(&mut cmd, dir.path());
        let output = run_with_timeout(&mut cmd, Duration::from_secs(5));
        assert!(output.status.success(), "{flag}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "OpenLess 9.9.9-test\n"
        );
        assert!(!dir.path().join("data").exists(), "{flag} created data dir");
    }

    let mut help_cmd = run_launcher();
    help_cmd.arg("--help");
    configure_cli(&mut help_cmd, dir.path());
    let help = run_with_timeout(&mut help_cmd, Duration::from_secs(5));
    assert!(help.status.success(), "{help:?}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("Desktop renderer: GPUI"));
    assert!(!String::from_utf8_lossy(&help.stdout).contains("--toggle-qa"));
    assert!(!dir.path().join("data").exists());

    for (args, expected) in [
        (&[][..], "--headless\n"),
        (
            &["--toggle-dictation"][..],
            "--headless\n--toggle-dictation\n",
        ),
        (
            &["--cancel-dictation"][..],
            "--headless\n--cancel-dictation\n",
        ),
        (&["--cancel"][..], "--headless\n--cancel\n"),
        (&["--toggle-qa"][..], "--headless\n--toggle-qa\n"),
        (
            &["--headless", "--toggle-dictation"][..],
            "--headless\n--toggle-dictation\n",
        ),
    ] {
        let mut cmd = run_launcher();
        cmd.args(args);
        configure_cli(&mut cmd, dir.path());
        let output = run_with_timeout(&mut cmd, Duration::from_secs(5));
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{args:?}"
        );
    }

    fs::write(share.join("edition"), "ui\n").unwrap();
    let gui_bin = lib.join("openless");
    fs::hard_link(&cli_bin, &gui_bin).unwrap();

    let mut ui_cmd = run_launcher();
    ui_cmd.arg("--toggle-dictation");
    configure_cli(&mut ui_cmd, dir.path());
    let ui_out = run_with_timeout(&mut ui_cmd, Duration::from_secs(5));
    assert!(ui_out.status.success(), "{ui_out:?}");
    assert_eq!(
        String::from_utf8_lossy(&ui_out.stdout),
        "--toggle-dictation\n"
    );

    let mut env_cli = run_launcher();
    env_cli.arg("--toggle-dictation");
    configure_cli(&mut env_cli, dir.path()).env("OPENLESS_EDITION", "cli");
    let env_out = run_with_timeout(&mut env_cli, Duration::from_secs(5));
    assert!(env_out.status.success(), "{env_out:?}");
    assert_eq!(
        String::from_utf8_lossy(&env_out.stdout),
        "--headless\n--toggle-dictation\n"
    );
}
