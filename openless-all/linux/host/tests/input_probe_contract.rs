#![cfg(target_os = "linux")]
use std::io::BufRead;
use std::process::{Command, Stdio};

#[test]
fn desktop_startup_reconciles_updated_addon_only_for_a_running_input_method() {
    let runtime = include_str!("../../runtime/src/lib.rs");
    let desktop_start = runtime
        .find("    if !cli_headless {\n        let text_access")
        .unwrap();
    let probe_start = runtime
        .find("startup_probe::Probe::new(\"fcitx5\", || {")
        .unwrap();
    let probe_end = runtime[probe_start..]
        .find("startup_probe::Probe::new(\"ibus-status\"")
        .unwrap()
        + probe_start;
    let probe = &runtime[probe_start..probe_end];
    let running_guard = probe
        .find("if openless_linux_host::fcitx5_owner().is_some() {")
        .unwrap();
    let prepare = probe
        .find("openless_linux_host::prepare_fcitx5(&plan, &data_dir())")
        .unwrap();
    assert!(desktop_start < probe_start);
    assert!(running_guard < prepare);
    assert!(probe.contains("LinuxResourceLayout::detect(None)"));
    assert!(probe.contains("FcitxPluginInstallPlan::for_layout("));
    assert!(probe.contains("std::env::var_os(\"HOME\")"));
    assert!(!probe.contains("reload_running_fcitx5("));
    let fcitx = include_str!("../src/fcitx5.rs");
    let prepare_body = fcitx
        .split("pub fn prepare_fcitx5(")
        .nth(1)
        .unwrap();
    assert!(prepare_body.contains("reload_fcitx5_if_plugin_updated(plan, data_dir)"));
}

#[test]
fn probe_child() {
    if std::env::var_os("OPENLESS_PROBE_BUS_TEST").is_none() { return; }
    let status = openless_linux_host::plugin_diagnostics();
    assert_eq!(status["daemonRunning"], false);
    assert_eq!(status["loaded"], false);
    assert_eq!(status["insertionReady"], false);
    assert!(!openless_linux_host::fcitx5_available(), "legacy status probe must not activate Fcitx5 either");
}

#[test]
fn settings_probe_never_activates_an_installed_fcitx_service() {
    let root = std::env::temp_dir().join(format!("openless-probe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("services")).unwrap();
    let marker = root.join("ACTIVATED");
    std::fs::write(root.join("services/org.fcitx.Fcitx5.service"), format!(
        "[D-BUS Service]\nName=org.fcitx.Fcitx5\nExec=/usr/bin/touch {}\n", marker.display(),
    )).unwrap();
    let config = root.join("bus.conf");
    std::fs::write(&config, format!(r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><servicedir>{}/services</servicedir>
<policy context="default"><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#, root.display())).unwrap();
    let mut daemon = Command::new("dbus-daemon").arg("--nofork").arg("--print-address=1")
        .arg(format!("--config-file={}", config.display())).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut address = String::new();
    std::io::BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let status = Command::new(std::env::current_exe().unwrap()).args(["--exact", "probe_child", "--nocapture"])
        .env("OPENLESS_PROBE_BUS_TEST", "1").env("DBUS_SESSION_BUS_ADDRESS", address.trim()).status();
    let activated = marker.exists();
    let _ = daemon.kill(); let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(root);
    assert!(status.unwrap().success());
    assert!(!activated, "read-only settings diagnostics auto-started the user's input method");
}
