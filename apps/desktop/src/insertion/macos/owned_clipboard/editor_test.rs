use super::*;
use std::process::Command;

#[test]
fn private_pasteboard_delivers_short_and_long_dictation_to_a_separate_appkit_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let probe = tmp.path().join("editor");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../platforms/macos/host/tests/clipboard-editor.m");
    let status = Command::new("/usr/bin/xcrun")
        .args(["clang", "-fobjc-arc", "-Werror", "-framework", "AppKit"])
        .arg(fixture)
        .arg("-o")
        .arg(&probe)
        .status()
        .unwrap();
    assert!(status.success(), "compile the AppKit test receiver");
    let name = autoreleasepool(|_| unsafe {
        // board() in test builds always returns pasteboardWithUniqueName.
        let board = board().expect("private test pasteboard");
        let name: *mut NSString = msg_send![board, name];
        assert!(!name.is_null());
        (&*name).to_string()
    });
    for input in [
        "你好，OpenLess。".to_owned(),
        "    fn main() { println!(\"🎙️ 中文与 English\"); }\n下一行 0.05% 00123\n".repeat(1_024),
        "短句，保持换行。\n".to_owned(),
    ] {
        let WriteOutcome::Written(saved) =
            write_text("sample-copy", None, WriteIntent::Explicit).unwrap()
        else {
            panic!("could not set private board");
        };
        let (ClipboardSnapshot::Text(previous), rev) = snapshot().unwrap() else {
            panic!("expected text on the private board");
        };
        assert_eq!(saved.revision, rev);
        let WriteOutcome::Written(receipt) =
            write_text(&input, Some(rev), WriteIntent::Transient).unwrap()
        else {
            panic!("stale test pasteboard");
        };
        let output = Command::new(&probe).arg(&name).output().unwrap();
        assert!(output.status.success(), "editor status {}", output.status);
        let snapshot: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let value = snapshot["value"].as_str().unwrap();
        assert!(
            value == format!("prefix{input}suffix"),
            "AppKit did not insert the whole {}-byte fixture exactly once",
            input.len()
        );
        crate::host_document::macos::assert_appkit_receipt(
            &input,
            value,
            snapshot["location"].as_u64().unwrap(),
            snapshot["length"].as_u64().unwrap(),
        );
        assert!(owns(&receipt), "a read must not invalidate the writer");
        assert!(matches!(
            write_text(&previous, Some(receipt.revision), WriteIntent::Restore),
            Ok(WriteOutcome::Written(_))
        ));
        assert_eq!(read_text().unwrap().as_deref(), Some("sample-copy"));
        assert_eq!(
            super::snapshot().unwrap().0,
            ClipboardSnapshot::Text(previous)
        );
    }
}
