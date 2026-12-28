//! Shared by desktop build scripts; the installed binary never reads these overrides at runtime.
use std::env;

pub fn emit(default_id: &str, desktop: bool) {
    for key in ["OPENLESS_BUNDLE_ID", "OPENLESS_APP_DIR_NAME"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let value = |key: &str, default: &str| match desktop.then(|| env::var(key)) {
        None | Some(Err(env::VarError::NotPresent)) => default.to_owned(),
        Some(Ok(value)) => value,
        Some(Err(_)) => panic!("{key} must be valid UTF-8"),
    };
    let id = value("OPENLESS_BUNDLE_ID", default_id);
    let directory = value("OPENLESS_APP_DIR_NAME", "OpenLess");
    assert!(
        valid_id(&id),
        "OPENLESS_BUNDLE_ID must be a dot-separated bundle identifier"
    );
    assert!(
        valid_directory(&directory),
        "OPENLESS_APP_DIR_NAME must be a single portable directory name"
    );
    if desktop {
        // A single override would still share either app state or login credentials.
        let official =
            id.eq_ignore_ascii_case(default_id) || directory.eq_ignore_ascii_case("OpenLess");
        assert!(
            !official || (id == default_id && directory == "OpenLess"),
            "set both OPENLESS_BUNDLE_ID and OPENLESS_APP_DIR_NAME to distinct values for a personal installation"
        );
    }
    let legacy = if id == default_id && directory == "OpenLess" {
        ".openless".to_owned()
    } else {
        // Never import or remove the official installation's legacy plaintext credentials.
        format!(".{directory}.{id}")
    };
    println!("cargo:rustc-env=OPENLESS_BUILD_BUNDLE_ID={id}");
    println!("cargo:rustc-env=OPENLESS_BUILD_DIRECTORY={directory}");
    println!("cargo:rustc-env=OPENLESS_BUILD_LEGACY_DIR={legacy}");
}

fn valid_id(id: &str) -> bool {
    id.contains('.')
        && id.len() <= 180
        && id
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn valid_directory(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s == s.trim()
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s
            .chars()
            .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
        && !matches!(
            s.split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_components_and_invalid_identifiers() {
        for name in [
            "", ".", "..", "/tmp", "a/b", "a\\b", "NUL", "con.txt", "x.", "a\nb",
        ] {
            assert!(!valid_directory(name), "{name:?}");
        }
        assert!(valid_directory("OpenLess Local"));
        assert!(valid_id("com.openless.app.local"));
        for id in ["", "com..x", "com.x/other", "com.x\ny", "com.x "] {
            assert!(!valid_id(id), "{id:?}");
        }
    }
}
