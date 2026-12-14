use super::{Error, Typography, UiPreferences, FONTS, LOCALES, SCALES, STEPS, THEMES};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

#[cfg(any(target_os = "windows", target_os = "linux"))]
#[path = "chromium.rs"]
mod webview;
#[cfg(target_os = "macos")]
#[path = "webkit.rs"]
mod webview;

type Storage = BTreeMap<String, String>;
const KEYS: &[&str] = &[
    "ol.locale",
    "ol.theme",
    "ol-font-scale",
    "ol.typography.v1",
    "ol.typography.recent",
    "ol.desktopOnboarding.v1",
    "ol.hotkeyModeMigrationAck:1.2.7",
];

pub(super) fn exists(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("Unexpected reparse point in OpenLess storage".into());
                }
            }
            if meta.is_symlink() || !(meta.is_file() || meta.is_dir()) {
                return Err("Unexpected link or special file in OpenLess storage".into());
            }
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

fn child(root: &Path, relative: &str) -> Result<Option<std::path::PathBuf>, Error> {
    let mut path = root.to_owned();
    for part in relative.split('/') {
        path.push(part);
        if !exists(&path)? {
            return Ok(None);
        }
    }
    Ok(Some(path))
}

pub(super) fn check_database(path: &Path) -> Result<bool, Error> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        exists(Path::new(&file))?;
    }
    exists(path)
}

fn readonly(path: &Path) -> Result<Connection, Error> {
    check_database(path)?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}

fn native_document(dir: &Path, name: &str) -> Result<Option<Value>, Error> {
    for file in ["openless.sqlite3".to_owned(), format!("{name}.sqlite3")] {
        let path = dir.join(file);
        if !exists(&path)? {
            continue;
        }
        let db = readonly(&path)?;
        let has_documents: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='store_document')",
            [], |row| row.get(0),
        )?;
        if !has_documents {
            continue;
        }
        let raw: Option<String> = db
            .query_row(
                "SELECT payload FROM store_document WHERE name=?1",
                [name],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(text) = raw {
            return Ok(Some(serde_json::from_str(&text)?));
        }
    }
    let path = dir.join(name);
    if exists(&path)? {
        return Ok(Some(serde_json::from_slice(&fs::read(path)?)?));
    }
    Ok(None)
}

fn parse(storage: &Storage) -> UiPreferences {
    let mut prefs = UiPreferences::default();
    for (key, allowed, field) in [
        ("ol.locale", LOCALES, &mut prefs.locale),
        ("ol.theme", THEMES, &mut prefs.theme),
        ("ol-font-scale", SCALES, &mut prefs.font_scale),
    ] {
        if let Some(value) = storage.get(key).filter(|v| allowed.contains(&v.as_str())) {
            field.clone_from(value);
        }
    }
    prefs.hotkey_migration_ack_1_2_7 = storage
        .get("ol.hotkeyModeMigrationAck:1.2.7")
        .is_some_and(|s| s == "1");
    if let Some(fonts) = storage
        .get("ol.typography.v1")
        .filter(|raw| raw.encode_utf16().count() <= 16384)
        .and_then(|raw| serde_json::from_str::<Typography>(raw).ok())
        .filter(Typography::valid)
    {
        prefs.typography = fonts;
    }
    if let Some(recent) = storage
        .get("ol.typography.recent")
        .and_then(|raw| serde_json::from_str::<Vec<Value>>(raw).ok())
    {
        prefs.recent_fonts = recent
            .iter()
            .filter_map(Value::as_str)
            .filter(|font| FONTS.contains(font))
            .take(5)
            .map(str::to_owned)
            .collect();
    }
    let Some(guide) = storage
        .get("ol.desktopOnboarding.v1")
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(|v| v["version"] == 1)
    else {
        return prefs;
    };
    prefs.onboarding_completed = guide["finished"] == true;
    let step = match guide["step"].as_str() {
        Some("features") => "tutorialShortcut",
        Some(step) if STEPS.contains(&step) => step,
        _ if prefs.onboarding_completed => "finish",
        _ => "welcome",
    };
    prefs.onboarding_step = Some(step.into());
    let mut units = 0;
    for ch in guide["name"].as_str().unwrap_or_default().chars() {
        units += ch.len_utf16();
        if units > 40 {
            break;
        }
        prefs.onboarding_name.push(ch);
    }
    for &step in STEPS {
        if let Some(answer @ ("done" | "later")) = guide["answers"][step].as_str() {
            prefs.onboarding_answers.insert(step.into(), answer.into());
        }
    }
    prefs
}

pub(super) fn import(dir: &Path) -> Result<UiPreferences, Error> {
    let mut prefs = parse(&webview::read(dir)?);
    if let Some(doc) = native_document(dir, "preferences.json")? {
        if let Some(theme) = doc["themeMode"].as_str().filter(|s| THEMES.contains(s)) {
            prefs.theme = theme.into();
        }
    }
    if let Some(doc) = native_document(dir, "desktop-onboarding.json")? {
        prefs.onboarding_completed |= doc["finished"] == true;
        prefs.autostart_initialized = doc["autostartInitialized"] == true;
        if let Some(records) = doc["tutorials"].as_object() {
            prefs.tutorials = records
                .iter()
                .map(|(id, record)| (id.clone(), record.clone()))
                .collect();
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(path) = child(dir, "typography.json")?
        && let Ok(typography) = serde_json::from_slice::<Typography>(&fs::read(path)?)
        && typography.valid()
    {
        prefs.typography = typography;
    }
    Ok(prefs)
}

fn utf16(bytes: &[u8]) -> Option<String> {
    if bytes.len() % 2 != 0 {
        return None;
    }
    let words = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    char::decode_utf16(words)
        .collect::<Result<String, _>>()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::load;
    use std::path::PathBuf;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Result<Self, Error> {
            let path = std::env::temp_dir().join(format!("openless-ui-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn restores_legacy_guide_and_filters_invalid_web_preferences() {
        let storage = Storage::from([
            ("ol.locale".into(), "zh-TW".into()),
            ("ol-font-scale".into(), "extra".into()),
            ("ol.typography.recent".into(), r#"["song",null,"other","mono"]"#.into()),
            ("ol.desktopOnboarding.v1".into(), r#"{"version":1,"step":"features","name":"用户","answers":{"mode":"later","finish":"bad"},"finished":true}"#.into()),
        ]);
        let prefs = parse(&storage);
        assert_eq!(prefs.locale, "zh-TW");
        assert_eq!(prefs.font_scale, "large");
        assert_eq!(prefs.recent_fonts, ["song", "mono"]);
        assert_eq!(prefs.onboarding_step.as_deref(), Some("tutorialShortcut"));
        assert_eq!(prefs.onboarding_name, "用户");
        assert_eq!(prefs.onboarding_answers.len(), 1);
        assert!(prefs.onboarding_completed);
    }

    #[test]
    fn completed_guide_survives_missing_or_retired_step() {
        for guide in [
            r#"{"version":1,"finished":true}"#,
            r#"{"version":1,"finished":true,"step":"retired"}"#,
        ] {
            let prefs = parse(&Storage::from([(
                "ol.desktopOnboarding.v1".into(),
                guide.into(),
            )]));
            assert!(prefs.onboarding_completed);
            assert_eq!(prefs.onboarding_step.as_deref(), Some("finish"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn optional_typography_cannot_block_onboarding_import() -> Result<(), Error> {
        let dir = TestDir::new()?;
        fs::write(
            dir.0.join("desktop-onboarding.json"),
            r#"{"finished":true}"#,
        )?;
        for raw in ["{", r#"{"version":1,"width":"invalid","fonts":{}}"#] {
            fs::write(dir.0.join("typography.json"), raw)?;
            let prefs = import(&dir.0)?;
            assert!(prefs.onboarding_completed);
            assert_eq!(prefs.typography, Typography::default());
        }
        Ok(())
    }

    #[test]
    fn committed_read_and_queued_saves_during_another_writer() -> Result<(), Error> {
        use crate::preferences::{flush_saves, save_background};

        let dir = TestDir::new()?;
        let other = dir.0.join("other");
        let mut first = load(&dir.0)?;
        let mut second = load(&other)?;
        let db = Connection::open(dir.0.join("ui-preferences.sqlite3"))?;
        db.execute_batch("BEGIN IMMEDIATE; UPDATE ui_preferences SET payload='invalid'")?;
        assert_eq!(load(&dir.0)?, first);
        first.theme = "dark".into();
        save_background(&dir.0, &first, |_| {})?;
        second.locale = "ja".into();
        save_background(&other, &second, |_| {})?;
        first.theme = "light".into();
        save_background(&dir.0, &first, |_| {})?;
        let mut invalid = first.clone();
        invalid.theme = "invalid".into();
        assert!(save_background(&dir.0, &invalid, |_| {}).is_err());
        db.execute_batch("ROLLBACK")?;
        flush_saves();
        assert_eq!(load(&dir.0)?, first);
        assert_eq!(load(&other)?, second);
        Ok(())
    }

    #[test]
    fn failed_import_retries_and_committed_preferences_win() -> Result<(), Error> {
        let dir = TestDir::new()?;
        let old = dir.0.join("desktop-onboarding.json");
        fs::write(&old, "{")?;
        assert!(load(&dir.0).is_err());
        fs::write(&old, r#"{"finished":true,"autostartInitialized":true}"#)?;
        let mut prefs = load(&dir.0)?;
        assert!(prefs.onboarding_completed && prefs.autostart_initialized);
        prefs.onboarding_completed = false;
        prefs.theme = "dark".into();
        prefs.save(&dir.0)?;
        fs::write(&old, "{")?;
        assert_eq!(load(&dir.0)?, prefs);
        let mut invalid = prefs.clone();
        invalid.locale = "unknown".into();
        assert!(invalid.save(&dir.0).is_err());
        assert_eq!(load(&dir.0)?, prefs);
        Ok(())
    }
}
