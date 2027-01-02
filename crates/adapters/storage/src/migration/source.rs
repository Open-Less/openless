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
const OBJECTS: [(&str, MigrationScope); 7] = [
    ("preferences.json", Preferences),
    ("ui-preferences.json", Preferences),
    ("desktop-onboarding.json", Preferences),
    ("app-style-routing.json", StylePacks),
    ("vocab-presets.json", Dictionary),
    ("activity.json", ActivityAndUsage),
    ("activity-apps.json", ActivityAndUsage),
];

fn document(src: &mut Legacy, name: &str, value: Option<Value>) {
    let list = LISTS.iter().find(|(_, key, _)| *key == name);
    let object = OBJECTS.iter().find(|(key, _)| *key == name);
    let valid = value.filter(|v| {
        if name == "service-usage.json" && v.is_object() {
            // Keep versioned envelopes intact until the compatibility check.
            return true;
        }
        (list.is_none() || v.is_array()) && (object.is_none() || v.is_object())
    });
    if let Some(value) = valid {
        src.docs.insert(name.to_owned(), value);
    } else {
        let scope = list
            .map(|(_, _, scope)| *scope)
            .or_else(|| object.map(|(_, scope)| *scope));
        src.malformed(scope.unwrap_or(Preferences));
    }
}

fn read_tables(db: &Connection, src: &mut Legacy) -> rusqlite::Result<()> {
    if exists(db, "store_document")? {
        let mut stmt = db.prepare("SELECT name,payload FROM store_document")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let Ok(name) = r.get::<_, String>(0) else {
                src.malformed(Preferences);
                continue;
            };
            if name == "credentials.json" {
                continue;
            }
            // Row conversion failures are local. Statement and cursor failures still
            // propagate, leaving a locked or unavailable source retryable.
            let value = r
                .get_ref(1)?
                .as_str()
                .ok()
                .and_then(|raw| serde_json::from_str(raw).ok());
            document(src, &name, value);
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
            let id = row.get::<_, String>(0);
            let payload: Option<Value> = row
                .get_ref(1)?
                .as_str()
                .ok()
                .and_then(|raw| serde_json::from_str(raw).ok());
            match (id, payload) {
                (Ok(id), Some(v)) if v["id"] == id => list.push(v),
                _ => src.malformed(scope),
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
            let (Ok(date), Ok(count), Ok(chars), Ok(duration)) = (
                row.get::<_, String>(0),
                row.get::<_, u64>(1),
                row.get::<_, u64>(2),
                row.get::<_, u64>(3),
            ) else {
                src.malformed(ActivityAndUsage);
                continue;
            };
            days.insert(
                date,
                json!({"count":count,"chars":chars,"durationMs":duration}),
            );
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
                use rusqlite::types::ValueRef::*;
                let value = match row.get_ref(i)? {
                    Null => Value::Null,
                    Integer(n) => json!(n),
                    Real(n) => json!(n),
                    Text(s) => match std::str::from_utf8(s) {
                        Ok(text) => json!(text),
                        Err(_) => json!(s),
                    },
                    Blob(b) => json!(b),
                };
                obj.insert(name.clone(), value);
            }
            // These raw duplicates can contain old keys or a pairing PIN. Leave
            // the original evidence in the source, outside the local archive.
            if table == "source_document"
                && matches!(
                    obj.get("name").and_then(Value::as_str),
                    Some("credentials.json" | "preferences.json")
                )
            {
                continue;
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
    for name in LISTS
        .iter()
        .map(|(_, name, _)| *name)
        .chain(OBJECTS.map(|(name, _)| name))
    {
        if !src.docs.contains_key(name)
            && let Some(bytes) = file(&root.join(name))?
        {
            document(&mut src, name, serde_json::from_slice(&bytes).ok());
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
    if let Some(usage) = src.docs.get_mut("service-usage.json")
        && usage.is_object()
    {
        if usage["version"].as_u64().is_some_and(|x| x > 1) {
            return Err(UnsupportedVersion);
        }
        if usage["records"].is_array() {
            *usage = usage["records"].take();
        } else {
            src.docs.remove("service-usage.json");
            src.malformed(ActivityAndUsage);
        }
    }
    Ok(src)
}
