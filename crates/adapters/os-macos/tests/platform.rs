use futures::executor::block_on;
use openless_lifecycle_contract::*;
use openless_os_macos::{BUNDLE_ID, Directories};
use std::fs;

#[test]
fn separate_bundle_scopes_keep_cleanup_out_of_data_and_logs() {
    let home = tempfile::tempdir().unwrap();
    let dirs = Directories::under(home.path());
    for (kind, native, marker) in [
        (Directory::ApplicationData, "Application Support", "db"),
        (Directory::Cache, "Caches", "cache"),
        (Directory::Logs, "Logs", "log"),
        (Directory::Preferences, "Preferences", "prefs"),
    ] {
        let id = block_on(dirs.locate(kind)).unwrap();
        fs::write(dirs.resolve(id).unwrap().join("probe"), marker).unwrap();
        let official = home.path().join("Library").join(native).join(BUNDLE_ID);
        assert_eq!(fs::read_to_string(official.join("probe")).unwrap(), marker);
    }
    let cache = dirs
        .resolve(block_on(dirs.locate(Directory::Cache)).unwrap())
        .unwrap();
    fs::remove_dir_all(cache).unwrap();
    for (kind, expected) in [(Directory::ApplicationData, "db"), (Directory::Logs, "log")] {
        assert_eq!(
            fs::read_to_string(
                dirs.resolve(block_on(dirs.locate(kind)).unwrap())
                    .unwrap()
                    .join("probe")
            )
            .unwrap(),
            expected
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn unbundled_process_cannot_register_and_defaults_are_isolated() {
    use openless_os_macos::{Defaults, Installation};
    let identity = block_on(Installation.inspect()).unwrap();
    assert!(!identity.packaged);
    assert_eq!(
        block_on(StartupRegistration::status(&Installation)),
        Ok(RegistrationStatus::Unsupported)
    );
    assert_eq!(
        block_on(Installation.set_enabled(true)),
        Ok(RegistrationStatus::Unsupported)
    );
    let scope = format!("com.openless.tests.{}", std::process::id());
    let defaults = Defaults::suite(&scope).unwrap();
    let key = "test-value";
    assert_eq!(defaults.read(key).unwrap(), None);
    defaults.write(key, Some(b"isolated")).unwrap();
    assert_eq!(
        Defaults::suite(&scope)
            .unwrap()
            .read(key)
            .unwrap()
            .as_deref(),
        Some(b"isolated".as_slice())
    );
    defaults.write(key, None).unwrap();
    assert_eq!(defaults.read(key).unwrap(), None);
}
