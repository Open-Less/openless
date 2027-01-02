use futures::executor::block_on;
use openless_lifecycle_contract::*;
use openless_os_linux::{Autostart, Directories};
use std::{fs, path::PathBuf};

#[test]
fn xdg_absolute_overrides_relative_fallback_and_autostart_preserve_user_files() {
    let base = tempfile::tempdir().unwrap();
    let home = base.path();
    let dirs = Directories::under(home, |key| match key {
        "XDG_DATA_HOME" => Some(home.join("data override")),
        "XDG_CONFIG_HOME" => Some(home.join("config override")),
        "XDG_CACHE_HOME" => Some(PathBuf::from("relative")),
        _ => None,
    });
    for (kind, official, marker) in [
        (Directory::ApplicationData, "data override", "db"),
        (Directory::Preferences, "config override", "prefs"),
        (Directory::Cache, ".cache", "cache"),
        (Directory::Logs, ".local/state", "log"),
    ] {
        let id = block_on(dirs.locate(kind)).unwrap();
        fs::write(dirs.resolve(id).unwrap().join("sample"), marker).unwrap();
        assert_eq!(
            fs::read_to_string(home.join(official).join("openless/sample")).unwrap(),
            marker
        );
    }
    let exe = home.join("App $name 100%").join("openless");
    let registration = Autostart::new(&dirs, &exe).unwrap();
    assert_eq!(
        block_on(registration.status()),
        Ok(RegistrationStatus::Disabled)
    );
    assert_eq!(
        block_on(registration.set_enabled(true)),
        Ok(RegistrationStatus::Enabled)
    );
    let entry = home.join("config override/autostart/openless.desktop");
    let content = fs::read_to_string(&entry).unwrap();
    let fields: std::collections::HashMap<_, _> = content
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    assert_eq!(fields["Type"], "Application");
    assert_eq!(fields["Icon"], "openless");
    assert_eq!(
        fields["Exec"],
        format!(r#""{}/App \\$name 100%%/openless""#, home.display())
    );
    assert_eq!(
        block_on(registration.set_enabled(false)),
        Ok(RegistrationStatus::Disabled)
    );
    fs::write(&entry, "[Desktop Entry]\nExec=other\n").unwrap();
    assert!(block_on(registration.set_enabled(false)).is_err());
    assert_eq!(
        fs::read_to_string(entry).unwrap(),
        "[Desktop Entry]\nExec=other\n"
    );
}

#[test]
fn clearing_cache_preserves_data_when_xdg_roots_coincide() {
    let home = tempfile::tempdir().unwrap();
    let dirs = Directories::under(home.path(), |_| Some(home.path().to_owned()));
    let locate = |kind| dirs.resolve(block_on(dirs.locate(kind)).unwrap()).unwrap();
    for kind in [
        Directory::ApplicationData,
        Directory::Preferences,
        Directory::Logs,
    ] {
        fs::write(locate(kind).join("saved"), b"saved").unwrap();
    }
    fs::remove_dir_all(locate(Directory::Cache)).unwrap();
    for kind in [
        Directory::ApplicationData,
        Directory::Preferences,
        Directory::Logs,
    ] {
        assert_eq!(fs::read(locate(kind).join("saved")).unwrap(), b"saved");
    }
}
