use futures::executor::block_on;
use openless_lifecycle_contract::*;
use openless_os_windows::{Directories, RunEntry};
use std::fs;

#[test]
fn portable_preferences_roam_without_recordings_logs_or_cache() {
    let home = tempfile::tempdir().unwrap();
    let local = home.path().join("local");
    let roaming = home.path().join("roaming");
    let dirs = Directories::under(&local, &roaming);
    for (kind, marker) in [
        (Directory::ApplicationData, "recordings"),
        (Directory::Logs, "logs"),
        (Directory::Cache, "cache"),
        (Directory::Preferences, "prefs"),
    ] {
        let id = block_on(dirs.locate(kind)).unwrap();
        fs::write(dirs.resolve(id).unwrap().join("sample"), marker).unwrap();
    }
    fs::remove_dir_all(local).unwrap();
    let prefs = dirs
        .resolve(block_on(dirs.locate(Directory::Preferences)).unwrap())
        .unwrap();
    assert_eq!(fs::read_to_string(prefs.join("sample")).unwrap(), "prefs");
    assert_eq!(roaming.read_dir().unwrap().count(), 1);
}

#[test]
fn quoted_run_value_never_executes_a_prefix_or_accepts_extra_switches() {
    let startup = RunEntry::new(r"C:\Program Files\OpenLess\OpenLess.exe").unwrap();
    assert_eq!(
        startup.command(),
        r#""C:\Program Files\OpenLess\OpenLess.exe""#
    );
    assert!(!startup.matches(r#""C:\Program Files\OpenLess\OpenLess.exe" --other"#));
    assert!(RunEntry::new("relative.exe").is_err());
    assert!(RunEntry::new("C:\\evil\".exe").is_err());
}
