use anyhow::{Context, Result, ensure};
use openless_core::store;
use rusqlite::{Connection, OpenFlags};
use std::{fs, path::Path};

const PENDING: &str = ".gpui-import-ready";
const ASSETS: &[&str] = &[
    "recordings",
    "quick-notes",
    "style-pack-assets",
    "activity-app-icons",
    "history-materials",
    "dictation-references",
];
const DOCUMENTS: &[&str] = &[
    "preferences.json",
    "desktop-onboarding.json",
    "vocab-presets.json",
    "active-vocab-group.json",
    "expression-profile.json",
    "input-app-catalog-cache.json",
    "app-style-routing.json",
    "history.json",
    "dictionary.json",
    "correction-rules.json",
    "style-packs.json",
    "activity.json",
    "activity-apps.json",
    "activity-apps-v2.json",
    "service-usage.json",
];

pub fn available(dir: &Path) -> bool {
    env!("OPENLESS_APP_ID") == "com.openless.app.gpui.dev"
        && dir
            .file_name()
            .is_some_and(|name| name == env!("OPENLESS_DATA_DIR_NAME"))
        && dir.with_file_name("OpenLess").is_dir()
}

fn copy_assets(src: &Path, dst: &Path, depth: u8) -> Result<()> {
    ensure!(depth <= 6, "Unexpected media directory depth");
    let meta = src.symlink_metadata()?;
    ensure!(!meta.is_symlink(), "Linked media is not supported");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "Unexpected media link");
    }
    if meta.is_dir() {
        fs::create_dir(dst)?;
        for item in fs::read_dir(src)? {
            let item = item?;
            copy_assets(&item.path(), &dst.join(item.file_name()), depth + 1)?;
        }
    } else if meta.is_file() {
        fs::copy(src, dst)?;
    }
    Ok(())
}

fn prepare(source: &Path, stage: &Path) -> Result<()> {
    let database = store::database_path(source);
    let snapshot = stage.join("source.sqlite3");
    if database.try_exists()? {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let file = source.join(format!("{}{suffix}", store::DB_FILE_NAME));
            if file.try_exists()? {
                ensure!(
                    file.symlink_metadata()?.is_file(),
                    "Invalid source database"
                );
            }
        }
        let db = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let version: i32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            (1..=store::SCHEMA_VERSION).contains(&version),
            "Incompatible profile version"
        );
        db.execute(
            "VACUUM INTO ?1",
            [snapshot.to_str().context("Invalid profile path")?],
        )?;
        let copy = Connection::open(&snapshot)?;
        copy.pragma_update(None, "trusted_schema", false)?;
        let check: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        ensure!(check == "ok", "OpenLess data could not be verified");
        // The development profile only imports local product data. Device and sync records stay private.
        let mut keys = copy.prepare("SELECT name FROM store_document")?;
        let names = keys
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(keys);
        for name in names {
            if !DOCUMENTS.contains(&name.as_str()) {
                copy.execute("DELETE FROM store_document WHERE name=?1", [name])?;
            }
        }
        if version >= 2 {
            copy.execute("DELETE FROM source_document WHERE name NOT IN (SELECT name FROM store_document) AND name NOT IN ('history.json','dictionary.json','correction-rules.json','style-packs.json','activity.json','activity-apps.json','activity-apps-v2.json','service-usage.json')",[])?;
        }
        drop(copy);
        fs::rename(&snapshot, store::database_path(stage))?;
    } else {
        ensure!(
            DOCUMENTS.iter().any(|name| source.join(name).is_file()),
            "No local OpenLess data found"
        );
    }
    for name in DOCUMENTS.iter().copied().chain(["history.json.wal"]) {
        let file = source.join(name);
        if file.try_exists()? {
            ensure!(
                file.symlink_metadata()?.is_file(),
                "Invalid legacy document"
            );
            fs::copy(file, stage.join(name))?;
        }
    }
    store::import_local_documents(stage, DOCUMENTS)?;
    if let Some(serde_json::Value::String(raw)) = store::document_json(stage, "preferences.json") {
        let mut prefs: serde_json::Value = serde_json::from_str(&raw)?;
        for key in [
            "remoteInputEnabled",
            "launchAtLogin",
            "autoUpdateCheck",
            "startMinimized",
        ] {
            prefs[key] = false.into();
        }
        for key in ["remoteInputPin", "localAsrModelsBaseDir"] {
            prefs[key] = "".into();
        }
        store::write_document_payload(stage, "preferences.json", &serde_json::to_vec(&prefs)?)?;
    }
    for name in ASSETS {
        let from = source.join(name);
        if from.try_exists()? {
            copy_assets(&from, &stage.join(name), 0)?;
        }
    }
    let mut ui = crate::preferences::read_original(source).map_err(anyhow::Error::msg)?;
    ui.onboarding_completed = true;
    ui.autostart_initialized = true;
    crate::preferences::load(stage).map_err(anyhow::Error::msg)?;
    ui.save(stage).map_err(anyhow::Error::msg)?;
    Ok(())
}

pub fn stage(dir: &Path) -> Result<()> {
    ensure!(
        available(dir),
        "A separate OpenLess development profile is required"
    );
    let source = dir.with_file_name("OpenLess");
    ensure!(
        source.symlink_metadata()?.is_dir() && dir.canonicalize()? != source.canonicalize()?,
        "Invalid data directory"
    );
    let next = dir.join(PENDING);
    ensure!(!next.try_exists()?, "Restart to finish the pending import");
    let id = uuid::Uuid::new_v4().to_string();
    let temp = dir.join(format!(".gpui-copy-{id}"));
    let mut creator = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        creator.mode(0o700);
    }
    creator.create(&temp)?;
    let result = prepare(&source, &temp).and_then(|()| {
        fs::write(temp.join("backup-id"), id)?;
        fs::rename(&temp, next)?;
        Ok(())
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(temp);
    }
    result
}

// Called with the development instance lock held, before opening any repositories.
// A rename removes its source, so a restart can resume at the first remaining item.
pub fn activate(dir: &Path) -> Result<()> {
    let next = dir.join(PENDING);
    if !next.try_exists()? {
        return Ok(());
    }
    ensure!(
        env!("OPENLESS_APP_ID") == "com.openless.app.gpui.dev" && next.symlink_metadata()?.is_dir(),
        "Invalid import destination"
    );
    let id = uuid::Uuid::parse_str(&fs::read_to_string(next.join("backup-id"))?)?;
    let backup = dir.join(format!(".gpui-previous-{id}"));
    if !backup.try_exists()? {
        fs::create_dir(&backup)?;
    }
    ensure!(backup.symlink_metadata()?.is_dir(), "Invalid backup path");
    let archived = next.join("archived");
    if !archived.try_exists()? {
        for name in DOCUMENTS {
            let filename = format!("{name}.migrated.bak");
            if dir.join(&filename).try_exists()? {
                fs::rename(dir.join(&filename), backup.join(&filename))?;
            }
        }
        for name in [
            "history.json.wal",
            "openless.sqlite3",
            "openless.sqlite3-wal",
            "openless.sqlite3-shm",
            "openless.sqlite3-journal",
            "ui-preferences.sqlite3",
            "ui-preferences.sqlite3-wal",
            "ui-preferences.sqlite3-shm",
            "ui-preferences.sqlite3-journal",
        ]
        .into_iter()
        .chain(ASSETS.iter().copied())
        .chain(DOCUMENTS.iter().copied())
        {
            let old = dir.join(name);
            if old.try_exists()? {
                fs::rename(old, backup.join(name))?;
            }
        }
        fs::write(&archived, [])?;
    }
    for name in [
        "openless.sqlite3",
        "openless.sqlite3-wal",
        "ui-preferences.sqlite3",
        "ui-preferences.sqlite3-wal",
    ]
    .into_iter()
    .chain(ASSETS.iter().copied())
    {
        if next.join(name).try_exists()? {
            fs::rename(next.join(name), dir.join(name))?;
        }
    }
    fs::rename(&next, backup.join("import-receipt"))?;
    Ok(())
}
