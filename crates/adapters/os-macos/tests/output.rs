#![cfg(target_os = "macos")]

use std::process::Command;

#[test]
fn foreground_notifications_and_recording_output_use_fake_devices() {
    let scratch = tempfile::tempdir().unwrap();
    let executable = scratch.path().join("output");
    let compiler = Command::new("/usr/bin/clang")
        .args([
            "-fobjc-arc",
            "-fblocks",
            "-framework",
            "AppKit",
            "-framework",
            "AVFoundation",
            "-framework",
            "UserNotifications",
            "tests/output.m",
            "-o",
        ])
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiler.status.success(),
        "{}",
        String::from_utf8_lossy(&compiler.stderr)
    );
    let test = Command::new(executable)
        .current_dir(scratch.path())
        .env("HOME", scratch.path())
        .env("CFFIXED_USER_HOME", scratch.path())
        .output()
        .unwrap();
    assert!(
        test.status.success(),
        "{}",
        String::from_utf8_lossy(&test.stderr)
    );
}
