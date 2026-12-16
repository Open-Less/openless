#[derive(Default)]
pub(crate) struct Values {
    pub locale: Option<String>,
    pub scale: Option<String>,
    pub typography: Option<String>,
    pub guide: Option<String>,
}

#[cfg(any(target_os = "macos", windows))]
const KEYS: [&str; 4] = [
    "ol.locale",
    "ol-font-scale",
    "ol.typography.v1",
    "ol.desktopOnboarding.v1",
];

#[cfg(any(target_os = "macos", windows))]
impl Values {
    fn accept(&mut self, index: usize, text: String) {
        if text.len() > 16384 {
            return;
        }
        match index {
            0 if crate::locale::LANGUAGES.iter().any(|(id, _)| *id == text) => {
                self.locale = Some(text)
            }
            1 if matches!(text.as_str(), "small" | "medium" | "large") => self.scale = Some(text),
            2 if text.starts_with('{') => self.typography = Some(text),
            3 if text.starts_with('{') => self.guide = Some(text),
            _ => {}
        }
    }
}
#[cfg(any(target_os = "macos", windows))]
fn utf16(bytes: &[u8]) -> Option<String> {
    if !bytes.len().is_multiple_of(2) || bytes.len() > 32768 {
        return None;
    }
    let units = bytes
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect::<Vec<_>>();
    String::from_utf16(&units).ok()
}
pub(crate) fn read(id: Option<&str>) -> Values {
    #[cfg(any(target_os = "macos", windows))]
    if let Some(id) = id {
        return read_storage(id).unwrap_or_default();
    }
    let _ = id;
    Values::default()
}

#[cfg(target_os = "macos")]
fn read_storage(id: &str) -> Option<Values> {
    use rusqlite::{Connection, OpenFlags, types::ValueRef};
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    fn find(dir: &Path, levels: usize, out: &mut Vec<PathBuf>) {
        if levels == 0 {
            return;
        }
        let Ok(files) = fs::read_dir(dir) else { return };
        for file in files.flatten().take(256) {
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_dir() {
                find(&file.path(), levels - 1, out);
            } else if kind.is_file()
                && file.file_name() == "localstorage.sqlite3"
                && dir.ends_with("LocalStorage")
            {
                out.push(file.path());
            }
        }
    }
    let root = PathBuf::from(std::env::var_os("HOME")?)
        .join("Library/WebKit")
        .join(id)
        .join("WebsiteData/Default");
    let mut stores = vec![];
    find(&root, 4, &mut stores);
    stores.sort_by_cached_key(|path| {
        std::cmp::Reverse(path.metadata().and_then(|m| m.modified()).ok())
    });
    for path in stores {
        let Ok(db) = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            continue;
        };
        let _ = db.busy_timeout(std::time::Duration::from_millis(50));
        let mut values = Values::default();
        for (i, key) in KEYS.into_iter().enumerate() {
            let value = db.query_row(
                "SELECT value FROM ItemTable WHERE key=?1 AND length(value)<=32768",
                [key],
                |row| {
                    Ok(match row.get_ref(0)? {
                        ValueRef::Text(bytes) => String::from_utf8(bytes.to_owned()).ok(),
                        ValueRef::Blob(bytes) => utf16(bytes),
                        _ => None,
                    })
                },
            );
            if let Ok(Some(text)) = value {
                values.accept(i, text)
            }
        }
        if values.locale.is_some()
            || values.scale.is_some()
            || values.typography.is_some()
            || values.guide.is_some()
        {
            return Some(values);
        }
    }
    None
}

#[cfg(windows)]
fn read_storage(id: &str) -> Option<Values> {
    use std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
    };
    let source = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join(id)
        .join("EBWebView/Default/Local Storage/leveldb");
    let mut options = rusty_leveldb::in_memory();
    options.create_if_missing = false;
    let root = Path::new("ui");
    options.env.mkdir(root).ok()?;
    let mut remaining = 64 * 1024 * 1024u64;
    for file in fs::read_dir(source).ok()? {
        let file = file.ok()?;
        if !file.file_type().ok()?.is_file() {
            continue;
        }
        let name = file.file_name();
        let text = name.to_str()?;
        if text != "CURRENT"
            && !text.starts_with("MANIFEST-")
            && ![".ldb", ".sst", ".log"]
                .iter()
                .any(|suffix| text.ends_with(suffix))
        {
            continue;
        }
        remaining = remaining.checked_sub(file.metadata().ok()?.len())?;
        let mut target = options.env.open_writable_file(&root.join(name)).ok()?;
        target.write_all(&fs::read(file.path()).ok()?).ok()?;
    }
    let mut db = rusty_leveldb::DB::open(root, options).ok()?;
    let mut values = Values::default();
    for origin in ["http://tauri.localhost", "https://tauri.localhost"] {
        for (i, key) in KEYS.into_iter().enumerate() {
            let Some(value) = db.get(format!("_{origin}\0\u{1}{key}").as_bytes()) else {
                continue;
            };
            let Some((flag, bytes)) = value.split_first() else {
                continue;
            };
            let text = match flag {
                0 => utf16(bytes),
                1 if bytes.len() <= 16384 => Some(bytes.iter().copied().map(char::from).collect()),
                _ => None,
            };
            if let Some(text) = text {
                values.accept(i, text)
            }
        }
    }
    Some(values)
}
