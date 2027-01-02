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

#[cfg(target_os = "macos")]
#[test]
fn heic_history_preview_is_bounded_decodable_and_ignores_non_image_sources() {
    use openless_os_macos::history_heic_preview;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("original.png");
    let target = root.path().join("approved.heic");
    let pixels = image::RgbImage::from_pixel(1536, 768, image::Rgb([40, 98, 220]));
    pixels.save(&source).unwrap();
    let result = std::process::Command::new("/usr/bin/sips")
        .current_dir(root.path())
        .env("HOME", root.path())
        .env("CFFIXED_USER_HOME", root.path())
        .args([
            "-s",
            "format",
            "heic",
            "original.png",
            "--out",
            "approved.heic",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let original = fs::read(target).unwrap();
    let bytes = history_heic_preview(&original).expect("valid macOS HEIC");
    assert!(bytes.len() <= 4 * 1024 * 1024);
    let preview = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .unwrap()
        .to_rgb8();
    assert_eq!(preview.dimensions(), (1024, 512));
    let [red, _, blue] = preview.get_pixel(120, 105).0;
    assert!(red < 70 && blue > 190);
    assert!(history_heic_preview(&fs::read(source).unwrap()).is_none());
    assert!(history_heic_preview(&original[..24]).is_none());
}

#[test]
fn official_credential_fallback_is_scoped_to_the_resolved_home() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join(".openless");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("credentials.json"), b"synthetic").unwrap();
    let dirs = Directories::under(home.path());
    assert_eq!(fs::read(dirs.legacy_credentials()).unwrap(), b"synthetic");
}
