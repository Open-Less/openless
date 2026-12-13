use super::{child, readonly, utf16, Error, Storage, KEYS};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusqlite::{types::Value, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(super) fn read(dir: &Path) -> Result<Storage, Error> {
    let library = PathBuf::from(env::var_os("HOME").ok_or("Missing HOME")?).join("Library");
    if dir != library.join("Application Support/OpenLess") {
        return Ok(Storage::new());
    }
    let Some(root) = child(&library, "WebKit/com.openless.app/WebsiteData")? else {
        return Ok(Storage::new());
    };
    // WebKit hashes both the top and client origin with the store's salt.
    if let Some(salt) = child(&root, "Default/salt")? {
        let hash = Sha256::new()
            .chain_update(b"tauri://localhost")
            .chain_update(fs::read(salt)?)
            .finalize();
        let id = URL_SAFE_NO_PAD.encode(hash);
        let relative = format!("Default/{id}/{id}/LocalStorage/localstorage.sqlite3");
        if let Some(path) = child(&root, &relative)? {
            return read_items(&path);
        }
    }
    if let Some(path) = child(&root, "LocalStorage/tauri_localhost_0.localstorage")? {
        return read_items(&path);
    }
    Ok(Storage::new())
}

fn read_items(path: &Path) -> Result<Storage, Error> {
    let db = readonly(path)?;
    let mut storage = Storage::new();
    let mut query = db.prepare("SELECT value FROM ItemTable WHERE key = ?1")?;
    for &key in KEYS {
        let value: Option<Value> = query.query_row([key], |row| row.get(0)).optional()?;
        let text = match value {
            None => continue,
            Some(Value::Text(text)) => text,
            Some(Value::Blob(bytes)) => utf16(&bytes).ok_or("Invalid WebKit UTF-16 value")?,
            _ => return Err("Unexpected WebKit value type".into()),
        };
        storage.insert(key.into(), text);
    }
    Ok(storage)
}
