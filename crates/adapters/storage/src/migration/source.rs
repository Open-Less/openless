use super::*;
use rusqlite::OpenFlags;
use std::fs;

pub(super) fn file(path: &Path) -> Import<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => fs::read(path).map(Some).map_err(|_| SourceUnreadable),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(SourceUnreadable),
    }
}
fn exists(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
        [name],
        |r| r.get(0),
    )
}
const LISTS: [(&str, &str, MigrationScope); 5] = [
    ("dictionary_entry", "dictionary.json", Dictionary),
    ("style_pack", "style-packs.json", StylePacks),
    ("history_session", "history.json", History),
    ("correction_rule", "correction-rules.json", Corrections),
    ("usage_record", "service-usage.json", ActivityAndUsage),
];
fn read_tables(db: &Connection, src: &mut Legacy) -> rusqlite::Result<()> {
    if exists(db, "store_document")? {
        let mut stmt = db.prepare("SELECT name,payload FROM store_document")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(0)?;
            if name == "credentials.json" {
                continue;
            }
            let raw: String = r.get(1)?;
            let value = serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
            src.docs.insert(name, value);
        }
    }
    for (table, name, scope) in LISTS {
        if !exists(db, table)? {
            continue;
        }
        let order = if table == "usage_record" {
            "occurred_at_ms,id"
        } else {
            "seq,id"
        };
        let mut stmt = db.prepare(&format!("SELECT id,payload FROM {table} ORDER BY {order}"))?;
        let mut rows = stmt.query([])?;
        let mut list = vec![];
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let payload: Option<Value> = row
                .get::<_, String>(1)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());
            match payload {
                Some(v) if v["id"] == id => list.push(v),
                _ => src.count(scope, false),
            }
        }
        if !list.is_empty() {
            src.docs.insert(name.into(), Value::Array(list));
        }
    }
    if exists(db, "activity_day")? {
        let mut days = serde_json::Map::new();
        let mut stmt = db.prepare("SELECT date,count,chars,duration_ms FROM activity_day")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            days.insert(row.get(0)?,json!({"count":row.get::<_,i64>(1)?,"chars":row.get::<_,i64>(2)?,"durationMs":row.get::<_,i64>(3)?}));
        }
        if !days.is_empty() {
            src.docs.insert("activity.json".into(), days.into());
        }
    }
    // These release-specific projections have no current public read port.
    for table in [
        "activity_source",
        "activity_app_count",
        "source_document",
        "sync_binding",
        "sync_settings",
        "sync_anchor",
        "sync_intent",
        "sync_records",
        "sync_stage",
        "sync_outbox",
        "sync_conflicts",
    ] {
        if !exists(db, table)? {
            continue;
        }
        let mut stmt = db.prepare(&format!("SELECT * FROM {table}"))?;
        let names = stmt
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut rows = stmt.query([])?;
        let mut values = vec![];
        while let Some(row) = rows.next()? {
            let mut obj = serde_json::Map::new();
            for (i, name) in names.iter().enumerate() {
                use rusqlite::types::Value::*;
                let value = match row.get(i)? {
                    Null => Value::Null,
                    Integer(n) => json!(n),
                    Real(n) => json!(n),
                    Text(s) => json!(s),
                    Blob(b) => json!(b),
                };
                obj.insert(name.clone(), value);
            }
            values.push(Value::Object(obj));
        }
        if !values.is_empty() {
            if table.starts_with("sync_") {
                src.count(SyncState, false);
            }
            src.docs.insert(format!("legacy/{table}"), values.into());
        }
    }
    Ok(())
}
pub(super) fn load(root: &Path) -> Import<Legacy> {
    let mut src = Legacy::default();
    for name in ["preferences.json.sqlite3", "openless.sqlite3"] {
        let path = root.join(name);
        if !path.try_exists().map_err(|_| SourceUnreadable)? {
            continue;
        }
        if path.is_symlink() {
            return Err(SourceUnreadable);
        }
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| SourceUnreadable)?;
        db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")
            .map_err(|_| SourceUnreadable)?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|_| SourceUnreadable)?;
        if version > 3 {
            return Err(UnsupportedVersion);
        }
        read_tables(&db, &mut src).map_err(|_| SourceUnreadable)?;
    }
    for name in LISTS.iter().map(|(_, name, _)| *name).chain([
        "preferences.json",
        "ui-preferences.json",
        "desktop-onboarding.json",
        "app-style-routing.json",
        "vocab-presets.json",
        "activity.json",
        "activity-apps.json",
    ]) {
        if !src.docs.contains_key(name)
            && let Some(bytes) = file(&root.join(name))?
        {
            src.docs.insert(
                name.into(),
                serde_json::from_slice(&bytes).map_err(|_| SourceUnreadable)?,
            );
        }
    }
    // Optional display preferences are recoverable separately. An unreadable
    // customization must not lock a user out of their history and credentials.
    let expression = "expression-profile.json";
    let path = root.join(expression);
    if !src.docs.contains_key(expression)
        && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 512 * 1024)
        && let Ok(Some(bytes)) = file(&path)
        && let Ok(profile) = serde_json::from_slice(&bytes)
    {
        src.docs.insert(expression.into(), profile);
    }
    let typography = "typography.json";
    let profile = root.join(typography);
    if !src.docs.contains_key(typography)
        && fs::symlink_metadata(&profile).is_ok_and(|m| m.is_file() && m.len() <= 16_384)
        && let Ok(Some(bytes)) = file(&profile)
        && let Ok(value) = serde_json::from_slice(&bytes)
    {
        src.docs.insert(typography.into(), value);
    }
    for (_, name, _) in LISTS {
        if let Some(v) = src.docs.get_mut(name) {
            if name == "service-usage.json" && v.is_object() {
                if v["version"].as_u64().is_some_and(|x| x > 1) {
                    return Err(UnsupportedVersion);
                }
                *v = v["records"].take();
            }
            if !v.is_array() {
                return Err(SourceUnreadable);
            }
        }
    }
    for name in [
        "preferences.json",
        "ui-preferences.json",
        "desktop-onboarding.json",
        "activity.json",
    ] {
        if src.docs.get(name).is_some_and(|v| !v.is_object()) {
            return Err(SourceUnreadable);
        }
    }
    Ok(src)
}
