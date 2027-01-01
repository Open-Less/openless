use super::*;
use crate::selection::{
    self,
    bound_native::{Native, TextRange},
};

/// Opt-in only. Requires a disposable TextEdit document containing exactly
/// OpenLess-1739-🙂|尾 with the caret in front of the vertical bar.
#[test]
#[ignore = "requires an isolated foreground TextEdit document and Accessibility"]
fn textedit_whole_dictation() {
    let start = Instant::now();
    let target = selection::capture_dictation_origin(false);
    assert_eq!(
        selection::bundle_id_for_target(&target).as_deref(),
        Some("com.apple.TextEdit")
    );
    assert_eq!(target.initial_position(), Some((16, 0)));
    assert!(selection::dictation_destination_is_current(&target));
    let capture = start.elapsed();
    let contents = |expected: &str| {
        selection::borrow_frozen_macos_target(&target, |lease| {
            let (control, window) = unsafe { lease.ax_objects() };
            let native = FrozenSelectionNative { lease };
            native.guard(&control, &window).unwrap();
            let length = expected.encode_utf16().count() as u64;
            assert_eq!(native.text_length(&control), Some(length));
            let actual = native
                .text(&control, TextRange { start: 0, length })
                .unwrap();
            assert!(actual == expected, "unexpected test document contents");
            Ok(())
        })
        .unwrap()
    };
    contents("OpenLess-1739-🙂|尾");
    let text = if std::env::var_os("OPENLESS_TEST_STDIN").is_some() {
        use std::io::{Read, Write};
        println!("editor ready");
        std::io::stdout().flush().unwrap();
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).unwrap();
        assert!(!text.is_empty());
        text
    } else {
        "你好，GPUI。\n第二行🙂 00123".into()
    };
    let start = Instant::now();
    let epoch = openless_core::dictation_references::observed_input_epoch();
    let receipt = dictation_paste_baseline(&target, &text).expect("bound receipt");
    let prepared = start.elapsed();
    assert!(
        try_direct_dictation(&target, &text, epoch, &receipt, &Default::default(), || {
            false
        })
        .expect("guarded AX write")
    );
    let written = start.elapsed();
    assert!(observe_paste_receipt(&target, &text, &receipt, epoch));
    let confirmed = start.elapsed();
    contents(&format!("OpenLess-1739-🙂{text}|尾"));
    assert!(!selection::dictation_destination_is_current(&target));
    eprintln!("capture={capture:?} prepare={prepared:?} write={written:?} verified={confirmed:?}");
}

#[tokio::test]
#[ignore = "opens a disposable foreground AppKit application and requires Accessibility"]
async fn same_window_field_switch_blocks_the_original_write() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("Probe.app/Contents");
    std::fs::create_dir_all(app.join("MacOS")).unwrap();
    std::fs::write(
        app.join("Info.plist"),
        r#"<plist version="1.0"><dict>
        <key>CFBundleIdentifier</key><string>com.openless.test.focus</string>
        <key>CFBundleExecutable</key><string>probe</string>
        <key>CFBundlePackageType</key><string>APPL</string>
    </dict></plist>"#,
    )
    .unwrap();
    let executable = app.join("MacOS/probe");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../platforms/macos/host/tests/focus-editor.m");
    assert!(Command::new("/usr/bin/xcrun")
        .args(["clang", "-fobjc-arc", "-framework", "AppKit"])
        .arg(fixture)
        .arg("-o")
        .arg(&executable)
        .status()
        .unwrap()
        .success());
    let mut probe = Command::new(executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = probe.id() as i32;
    let mut input = probe.stdin.take().unwrap();
    let mut output = BufReader::new(probe.stdout.take().unwrap());
    let mut command = |byte, reply| {
        input.write_all(&[byte]).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), reply);
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while selection::current_front_app_pid() != Some(pid) {
        assert!(Instant::now() < deadline, "fixture did not become active");
        std::thread::sleep(Duration::from_millis(20));
    }
    let capture = || {
        let target = selection::capture_dictation_origin(false);
        assert_eq!(selection::process_for_target(&target), Some(pid));
        target
    };
    let text = "GPUI 新";
    let epoch = openless_core::dictation_references::observed_input_epoch();
    command(b'a', "ready");
    let first = capture();
    assert_eq!(first.initial_position(), Some((3, 3)));
    let proof = paste_baseline(&first, "old", text).unwrap();
    command(b'b', "ready");
    let second = capture();
    assert_eq!(second.initial_position(), first.initial_position());
    assert!(!selection::dictation_destination_is_current(&first));
    assert!(
        try_direct_dictation(&first, text, epoch, &proof, &Default::default(), || false).is_err()
    );
    assert!(paste_baseline(&second, "old", text).is_some());
    crate::core_adapters::finish_live_fixture_twice(second, text).await;
    command(b's', "ready");
    assert!(!selection::dictation_destination_is_current(&capture()));
    command(b'v', "verified");
    drop(input);
    assert!(probe.wait().unwrap().success());
}
