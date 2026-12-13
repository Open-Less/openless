use super::{child, exists, readonly, utf16, Error, Storage, KEYS};
use rusqlite::OptionalExtension;
use rusty_leveldb::{in_memory, LdbIterator, DB};
use std::{fs, io, path::Path};

#[cfg(windows)]
pub(super) fn read(dir: &Path) -> Result<Storage, Error> {
    use std::{env, path::PathBuf};
    let roaming = PathBuf::from(env::var_os("APPDATA").ok_or("Missing APPDATA")?);
    if dir != roaming.join("OpenLess") {
        return Ok(Storage::new());
    }
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?);
    read_profile(&local, "com.openless.app/EBWebView/Default")
}

#[cfg(target_os = "linux")]
pub(super) fn read(dir: &Path) -> Result<Storage, Error> {
    read_profile(dir, "QtWebEngine/Default")
}

fn allowed(origin: &str) -> bool {
    #[cfg(windows)]
    {
        matches!(origin, "http://tauri.localhost" | "https://tauri.localhost")
    }
    #[cfg(target_os = "linux")]
    {
        origin
            .strip_prefix("http://127.0.0.1:")
            .is_some_and(|port| {
                port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|n| n > 0)
            })
    }
}

// Opening a LevelDB can replay journals and compact tables. Run recovery only on a memory copy.
fn snapshot(path: &Path) -> Result<DB, Error> {
    let mut options = in_memory();
    options.create_if_missing = false;
    options.paranoid_checks = true;
    let root = Path::new("openless-storage-snapshot");
    let mut remaining = 128 * 1024 * 1024_u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let number = name.strip_prefix("MANIFEST-").or_else(|| {
            name.split_once('.')
                .and_then(|(id, ext)| matches!(ext, "ldb" | "sst" | "log").then_some(id))
        });
        if name != "CURRENT"
            && !number.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        if !exists(&entry.path())? {
            return Err("OpenLess WebView storage changed during import".into());
        }
        let mut source = fs::File::open(entry.path())?;
        let size = source.metadata()?.len();
        remaining = remaining
            .checked_sub(size)
            .ok_or("OpenLess WebView snapshot exceeds 128 MiB")?;
        let mut dest = options.env.open_writable_file(&root.join(name))?;
        if io::copy(&mut io::Read::take(&mut source, size + 1), &mut dest)? != size {
            return Err("OpenLess WebView storage changed during import".into());
        }
    }
    Ok(DB::open(root, options)?)
}

// LocalStorageAreaWriteMetaData field 1 is a protobuf int64 last_modified timestamp.
fn modified(raw: &[u8]) -> Option<u64> {
    let mut value = 0;
    for (index, byte) in raw.strip_prefix(&[8])?.iter().copied().take(9).enumerate() {
        value |= u64::from(byte & 127) << (7 * index);
        if byte < 128 {
            return Some(value);
        }
    }
    None
}

fn decode(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, data) => utf16(data),
        (1, data) => Some(data.iter().copied().map(char::from).collect()),
        _ => None,
    }
}

fn read_profile(root: &Path, relative: &str) -> Result<Storage, Error> {
    let Some(profile) = child(root, relative)? else {
        return Ok(Storage::new());
    };
    if let Some(file) = child(&profile, "LocalStorage")? {
        let storage = read_sqlite(&file)?;
        if !storage.is_empty() {
            return Ok(storage);
        }
    }
    let Some(path) = child(&profile, "Local Storage/leveldb")? else {
        return Ok(Storage::new());
    };
    if !exists(&path.join("CURRENT"))? && fs::read_dir(&path)?.next().is_none() {
        return Ok(Storage::new());
    }
    let mut db = snapshot(&path)?;
    let mut iter = db.new_iter()?;
    let mut origins = Vec::new();
    while let Some((key, value)) = iter.next() {
        let Some(origin) = key
            .strip_prefix(b"META:")
            .and_then(|v| std::str::from_utf8(v).ok())
        else {
            continue;
        };
        if allowed(origin) {
            origins.push((
                modified(&value).ok_or("Invalid OpenLess origin metadata")?,
                origin.to_owned(),
            ));
        }
    }
    drop(iter);
    origins.sort_unstable();
    let snapshot = db.get_snapshot();
    // The Qt host binds a new loopback port on launch. Use the newest origin with UI state.
    for (_, origin) in origins.into_iter().rev() {
        let mut storage = Storage::new();
        for &key in KEYS {
            let name = format!("_{origin}\0\x01{key}");
            if let Some(value) = db.get_at(&snapshot, name.as_bytes())? {
                storage.insert(
                    key.to_owned(),
                    decode(&value).ok_or("Invalid OpenLess WebView value")?,
                );
            }
        }
        if !storage.is_empty() {
            return Ok(storage);
        }
    }
    Ok(Storage::new())
}

fn read_sqlite(path: &Path) -> Result<Storage, Error> {
    let db = readonly(path)?;
    let mut maps = db
        .prepare("SELECT row_id, storage_key FROM maps ORDER BY last_modified DESC, row_id DESC")?;
    let mut entries = db.prepare(
        "SELECT value_compression_type, value FROM map_entries WHERE map_id=?1 AND key=?2",
    )?;
    let mut rows = maps.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let bytes: Vec<u8> = row.get(1)?;
        let Ok(origin) = std::str::from_utf8(&bytes) else {
            continue;
        };
        if !allowed(origin.strip_suffix('/').unwrap_or(origin)) {
            continue;
        }
        let mut storage = Storage::new();
        for &key in KEYS {
            let encoded = format!("\x01{key}");
            let entry: Option<(i64, Vec<u8>)> = entries
                .query_row(rusqlite::params![id, encoded.as_bytes()], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?;
            if let Some((codec, bytes)) = entry {
                let data = decompress(codec, bytes)?;
                storage.insert(
                    key.to_owned(),
                    decode(&data).ok_or("Invalid Chromium UI preference")?,
                );
            }
        }
        if !storage.is_empty() {
            return Ok(storage);
        }
    }
    Ok(Storage::new())
}

fn decompress(codec: i64, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    const LIMIT: usize = 1024 * 1024;
    match codec {
        0 => Ok(bytes),
        1 => Ok(zstd::bulk::decompress(&bytes, LIMIT)?),
        2 if snap::raw::decompress_len(&bytes)? <= LIMIT => {
            Ok(snap::raw::Decoder::new().decompress_vec(&bytes)?)
        }
        _ => Err("Unsupported or oversized compressed Chromium preference".into()),
    }
}
