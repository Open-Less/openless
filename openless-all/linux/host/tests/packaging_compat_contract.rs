use std::{path::Path, process::Command};
fn gate(root: &Path) -> bool {
    Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/check-system-libs.sh"))
        .arg(root)
        .output()
        .unwrap()
        .status
        .success()
}
#[test]
fn package_rejects_system_abis_and_disguised_library_symlinks() {
    let directory = tempfile::tempdir().unwrap();
    assert!(gate(directory.path()));
    for library in [
        "libdbus-1.so.3",
        "libpipewire-0.3.so.0",
        "libc.so.6",
        "libstdc++.so.6",
    ] {
        let path = directory.path().join(library);
        std::fs::write(&path, b"fixture").unwrap();
        assert!(!gate(directory.path()));
        std::fs::remove_file(path).unwrap();
    }
    std::os::unix::fs::symlink(
        "/usr/lib/libdbus-1.so.3",
        directory.path().join("disguised.so"),
    )
    .unwrap();
    assert!(!gate(directory.path()));
}
#[test]
fn project_addon_is_not_mistaken_for_a_system_library() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("libopenless.so"), b"fixture").unwrap();
    assert!(gate(directory.path()));
    let package = include_str!("../../scripts/package-linux-qt.sh");
    assert!(package.contains("check-system-libs.sh\" \"$DEB_ROOT"));
    assert!(package.contains("check-system-libs.sh\" \"$RPM_ROOT"));
}
#[test]
fn default_insertion_never_launches_ydotool() {
    for source in [
        include_str!("../src/native_insertion.rs"),
        include_str!("../src/clipboard_fallback.rs"),
        include_str!("../src/ibus.rs"),
    ] {
        assert!(!source.contains("Command::new(\"ydotool\")"));
        assert!(!source.contains("/dev/uinput"));
    }
}
