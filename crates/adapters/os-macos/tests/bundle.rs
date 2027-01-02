#![cfg(target_os = "macos")]

use futures::executor::block_on;
use openless_lifecycle_contract::{ApplicationIdentity, RegistrationStatus, StartupRegistration};
use openless_os_macos::{BUNDLE_ID, Defaults, Installation, report_startup_failure};
use std::{fs, path::Path, process::Command};

fn check_bundle_preferences() {
    let key = std::env::var("OPENLESS_FIXTURE_KEY").unwrap();
    let app = Defaults::application();
    let same = Defaults::suite(BUNDLE_ID).unwrap();
    let isolated = Defaults::suite(&format!("com.openless.tests.{key}")).unwrap();
    assert_eq!(app.read(&key).unwrap(), None);
    assert_eq!(isolated.read(&key).unwrap(), None);

    app.write(&key, Some(b"bundle")).unwrap();
    let shared = same.read(&key);
    let independent = isolated.read(&key);
    app.write(&key, None).unwrap();
    assert_eq!(shared.unwrap(), Some(b"bundle".to_vec()));
    assert_eq!(independent.unwrap(), None);
    assert_eq!(same.read(&key).unwrap(), None);
}

#[test]
fn signed_bundle_requires_a_decodable_icon_and_rejects_tampering() {
    // Inspect the actual running bundle. Never register the test app as a login item.
    if let Some(mode) = std::env::var_os("OPENLESS_BUNDLE_FIXTURE") {
        let app = block_on(Installation.inspect()).unwrap();
        assert_eq!(app.identifier, "com.openless.app");
        assert_eq!(app.version, "2.3.4");
        assert!(app.packaged && app.icon_available);
        if mode == "valid" {
            assert!(app.signed);
            check_bundle_preferences();
            report_startup_failure("fixture executor");
            report_startup_failure("fixture preferences");
            // A valid first launch can register even if SMAppService has no record yet.
            assert_ne!(
                block_on(StartupRegistration::status(&Installation)).unwrap(),
                RegistrationStatus::Unsupported
            );
        } else {
            assert!(!app.signed);
            assert_eq!(
                block_on(StartupRegistration::status(&Installation)),
                Ok(RegistrationStatus::Unsupported)
            );
        }
        return;
    }

    let dir = tempfile::Builder::new()
        .prefix("OpenLessTest")
        .rand_bytes(16)
        .tempdir()
        .unwrap();
    let home = dir.path();
    fs::create_dir_all(home.join("Library/Preferences")).unwrap();
    let icon = home.join("fixture.icns");
    let bundle = home.join("OpenLess.app");
    let pack = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../apps/desktop/packaging/macos/bundle.sh");
    let mut assemble = Command::new("bash");
    assemble
        .arg(pack)
        .arg(std::env::current_exe().unwrap())
        .arg(&icon)
        .arg("2.3.4")
        .arg(&bundle)
        .env("APPLE_SIGNING_IDENTITY", "-");
    fs::write(&icon, b"invalid").unwrap();
    assert!(!assemble.output().unwrap().status.success());

    // One solid-color ic08 entry, independent of the production artwork.
    assert!(Command::new("python3").args(["-B","-c",r#"
import struct, sys, zlib
def u(n): return struct.pack(">I", n)
def chunk(kind, body):
    return u(len(body)) + kind + body + u(zlib.crc32(kind + body))
png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', u(256) * 2 + bytes([8, 6, 0, 0, 0]))
png += chunk(b'IDAT', zlib.compress((b'\0' + bytes([30, 80, 120, 255]) * 256) * 256)) + chunk(b'IEND', b'')
with open(sys.argv[1], 'wb') as f:
    f.write(b'icns' + u(len(png) + 16) + b'ic08' + u(len(png) + 8) + png)
"#]).arg(&icon).status().unwrap().success());
    let result = assemble.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for mode in ["valid", "tampered"] {
        if mode == "tampered" {
            fs::write(bundle.join("Contents/Resources/extra"), "unsigned").unwrap();
        }
        let probe = Command::new(bundle.join("Contents/MacOS/OpenLess"))
            .args([
                "--exact",
                "signed_bundle_requires_a_decodable_icon_and_rejects_tampering",
            ])
            .env("HOME", home)
            .env("CFFIXED_USER_HOME", home)
            .env_remove("OPENLESS_PROFILE")
            .env("OPENLESS_FIXTURE_KEY", home.file_name().unwrap())
            .env("OPENLESS_BUNDLE_FIXTURE", mode)
            .output()
            .unwrap();
        assert!(
            probe.status.success(),
            "{} {}",
            String::from_utf8_lossy(&probe.stdout),
            String::from_utf8_lossy(&probe.stderr)
        );
        if mode == "valid" {
            let log =
                fs::read_to_string(home.join("Library/Logs/com.openless.app/startup.log")).unwrap();
            assert!(log.contains("fixture executor") && log.contains("fixture preferences"));
        }
    }
}
