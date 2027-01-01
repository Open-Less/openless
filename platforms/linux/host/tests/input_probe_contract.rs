#![cfg(target_os = "linux")]
use openless_core::{BackendErrorCode, PermissionState};
use openless_linux_host::{open_permission_settings_async, LinuxPlatformState};
use std::io::BufRead;
use std::process::{Command, Stdio};

#[tokio::test]
async fn probe_child() {
    if std::env::var_os("OPENLESS_PROBE_BUS_TEST").is_none() {
        return;
    }
    let status = openless_linux_host::plugin_diagnostics();
    assert_eq!(status["daemonRunning"], false);
    assert_eq!(status["loaded"], false);
    assert_eq!(status["insertionReady"], false);
    assert!(
        !openless_linux_host::fcitx5_available(),
        "legacy status probe must not activate Fcitx5 either"
    );

    let state = LinuxPlatformState::default();
    state.refresh_desktop().await;
    assert_eq!(state.permissions().accessibility, PermissionState::Unknown);
    assert!(!state.capabilities().supports_desktop_hotkey);
    assert!(!state.capabilities().supports_ime_input);

    let headless = LinuxPlatformState { headless: true, ..Default::default() };
    assert_eq!(headless.permissions().accessibility, PermissionState::Unsupported);
    assert!(!headless.capabilities().supports_tray);

    let matrix = state.matrix();
    assert_eq!(matrix["atspi"]["discoverable"], true);
    assert_eq!(matrix["atspi"]["authorized"], serde_json::Value::Null);
    assert_eq!(matrix["atspi"]["available"], false);
    assert_eq!(matrix["globalShortcuts"]["discoverable"], false);
    assert_eq!(matrix["ibusEngine"]["discoverable"], false);
    assert_eq!(matrix["statusNotifierTray"]["discoverable"], false);
    let headless_open = open_permission_settings_async("microphone".into(), true).await
        .expect_err("headless settings launch must fail with actionable context");
    assert_eq!(headless_open.code, BackendErrorCode::Unsupported);
}

#[test]
fn settings_probe_never_activates_an_installed_fcitx_service() {
    let root = std::env::temp_dir().join(format!("openless-probe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("services")).unwrap();
    let services = [
        ("org.fcitx.Fcitx5", root.join("ACTIVATED_FCITX")),
        ("org.a11y.Bus", root.join("ACTIVATED_ATSPI")),
        (
            "org.freedesktop.portal.Desktop",
            root.join("ACTIVATED_PORTAL"),
        ),
        ("org.kde.StatusNotifierWatcher", root.join("ACTIVATED_TRAY")),
        ("org.freedesktop.IBus", root.join("ACTIVATED_IBUS")),
    ];
    for (name, marker) in &services {
        std::fs::write(
            root.join(format!("services/{name}.service")),
            format!(
                "[D-BUS Service]\nName={name}\nExec=/usr/bin/touch {}\n",
                marker.display(),
            ),
        )
        .unwrap();
    }
    let config = root.join("bus.conf");
    std::fs::write(
        &config,
        format!(
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><servicedir>{}/services</servicedir>
<policy context="default"><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#,
            root.display()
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
    std::io::BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "probe_child", "--nocapture"])
        .env("OPENLESS_PROBE_BUS_TEST", "1")
        .env("DISPLAY", ":99")
        .env_remove("WAYLAND_DISPLAY")
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
        .status();
    let activated: Vec<&str> = services
        .iter()
        .filter(|(_, marker)| marker.exists())
        .map(|(name, _)| *name)
        .collect();
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(root);
    assert!(status.unwrap().success());
    assert!(
        activated.is_empty(),
        "read-only permission/capability diagnostics auto-started desktop services: {activated:?}"
    );
}
