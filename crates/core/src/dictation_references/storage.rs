//! A process lease owns temporary clipboard copies. Referenced files have a separate lifetime.
use super::{
    ClipboardContent, Collector, Reference, ReferenceKind, MAX_BYTES, MAX_REFERENCES,
    MAX_SESSION_BYTES,
};
use crate::fs_ops as fs;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const OWNER: &str = "openless.dictation-references.v1";
const COPY_MANIFEST: &str = ".openless-copy.json";
const COPY_LEASES_DIR: &str = ".leases";

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Collector {
    pub fn capture(
        &mut self,
        store: &ReferenceStore,
        elapsed_ms: u64,
        content: ClipboardContent,
        transcript_chars: Option<usize>,
    ) -> Option<String> {
        if self.references.len() >= MAX_REFERENCES || matches!(content, ClipboardContent::TooLarge)
        {
            return Some("tooLarge".into());
        }
        let mut notice = None;
        let materials = match content {
            ClipboardContent::Files(paths) => {
                let mut reserved = self.bytes;
                paths
                    .into_iter()
                    .enumerate()
                    .map(|(offset, path)| {
                        let meta = fs::symlink_metadata(&path);
                        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                        let directory = meta.as_ref().is_ok_and(|m| m.is_dir());
                        let n = self.references.len() as u32 + offset as u32 + 1;
                        let limit = n as usize > MAX_REFERENCES
                            || size > MAX_BYTES
                            || reserved.saturating_add(size) > MAX_SESSION_BYTES;
                        let copied = if limit || directory {
                            None
                        } else {
                            store
                                .files
                                .copy_with_receipt(&path)
                                .ok()
                                .map(|(copy, hash)| {
                                    self.copies.push((copy.clone(), hash));
                                    copy
                                })
                        };
                        if copied.is_some() {
                            reserved = reserved.saturating_add(size);
                        }
                        if limit {
                            notice = Some("tooLarge".into());
                        } else if copied.is_none() && !directory && notice.is_none() {
                            notice = Some("captureFailed".into());
                        }
                        Reference {
                            kind: if directory {
                                ReferenceKind::Directory
                            } else {
                                ReferenceKind::File
                            },
                            elapsed_ms,
                            sequence: 0,
                            name: format!(
                                "File {}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            original_only: copied.is_none(),
                            path: copied.unwrap_or(path),
                            source: "clipboard".into(),
                            size,
                            original_url: None,
                            inline: None,
                            transcript_chars: None,
                        }
                    })
                    .collect::<Vec<_>>()
            }
            ClipboardContent::Text(text) => {
                if text.is_empty() {
                    return None;
                }
                if text.len() as u64 > MAX_BYTES
                    || self.bytes.saturating_add(text.len() as u64) > MAX_SESSION_BYTES
                {
                    return Some("tooLarge".into());
                }
                let n = self.references.len() as u32 + 1;
                let Ok(path) = store.cache.write("txt", text.as_bytes()) else {
                    return Some("captureFailed".into());
                };
                self.copies
                    .push((path.clone(), fingerprint(text.as_bytes())));
                let link = url::Url::parse(text.trim())
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .map(|u| u.to_string());
                vec![Reference {
                    kind: if link.is_some() {
                        ReferenceKind::Link
                    } else {
                        ReferenceKind::ClipboardText
                    },
                    elapsed_ms,
                    sequence: 0,
                    path,
                    source: "clipboard".into(),
                    size: text.len() as u64,
                    name: format!("Copied text {n}"),
                    original_url: link,
                    inline: Some(text),
                    transcript_chars: None,
                    original_only: false,
                }]
            }
            ClipboardContent::Image(bytes, ext) => {
                if bytes.len() as u64 > MAX_BYTES
                    || self.bytes.saturating_add(bytes.len() as u64) > MAX_SESSION_BYTES
                {
                    return Some("tooLarge".into());
                }
                let n = self.references.len() as u32 + 1;
                let Ok(path) = store.cache.write(ext, &bytes) else {
                    return Some("captureFailed".into());
                };
                self.copies.push((path.clone(), fingerprint(&bytes)));
                vec![Reference {
                    kind: ReferenceKind::ClipboardImage,
                    elapsed_ms,
                    sequence: 0,
                    path,
                    source: "clipboard".into(),
                    size: bytes.len() as u64,
                    name: format!("Copied image {n}"),
                    original_url: None,
                    inline: None,
                    transcript_chars: None,
                    original_only: false,
                }]
            }
            ClipboardContent::TooLarge => return Some("tooLarge".into()),
        };
        for mut reference in materials {
            reference.transcript_chars = transcript_chars;
            let owned = (!reference.original_only).then(|| reference.path.clone());
            if self.push(reference).is_err() {
                if let Some(path) = owned {
                    if let Some((_, hash)) = self.copies.iter().find(|(p, _)| *p == path) {
                        release_copy(&path, hash);
                    }
                }
                notice = Some("tooLarge".into());
            }
        }
        notice
    }
    /// Consume an abandoned collection, never an archived or delivered one.
    pub fn discard_unpublished(self) {
        for (path, hash) in self.copies {
            if path
                .parent()
                .is_some_and(|dir| check_directory(dir, false).is_ok())
            {
                release_copy(&path, &hash);
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct CopyManifest {
    owner: String,
    created_ms: u64,
    next_sequence: u32,
    #[serde(default)]
    temporary: BTreeMap<String, String>,
}

fn is_regular_small_file(path: &Path, max_bytes: u64) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink() && m.len() <= max_bytes)
}

fn read_copy_manifest(dir: &Path) -> Option<CopyManifest> {
    let path = dir.join(COPY_MANIFEST);
    if !is_regular_small_file(&path, 512 * 1024) {
        return None;
    }
    fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<CopyManifest>(&bytes).ok())
        .filter(|manifest| manifest.owner == OWNER)
}

fn invalid_store() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "unsafe reference storage")
}

fn check_directory(dir: &Path, create: bool) -> io::Result<()> {
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(invalid_store());
    }
    for path in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => {}
            Ok(m) if m.file_type().is_symlink() && fs::is_system_directory_alias(path)? => {}
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                fs::create_private_directory(path)?;
                if !fs::symlink_metadata(path)?.is_dir() {
                    return Err(invalid_store());
                }
            }
            _ => return Err(invalid_store()),
        }
    }
    Ok(())
}

fn store_lock(dir: &Path) -> io::Result<fs::File> {
    check_directory(dir, false)?;
    let path = dir.join(".startup.lock");
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.is_empty() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(invalid_store()),
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    lock.lock()?;
    Ok(lock)
}

fn write_copy_manifest(dir: &Path, manifest: &CopyManifest) -> io::Result<()> {
    let path = dir.join(COPY_MANIFEST);
    match fs::symlink_metadata(&path) {
        Ok(_) if read_copy_manifest(dir).is_some() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(invalid_store()),
    }
    let bytes = serde_json::to_vec(manifest)?;
    if bytes.len() > 512 * 1024 {
        return Err(invalid_store());
    }
    let staging = dir.join(format!(".{}.next", uuid::Uuid::new_v4()));
    let mut file = fs::create_private_file(&staging)?;
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::rename(&staging, &path));
    if result.is_err() {
        release_copy(&staging, &fingerprint(&bytes));
    }
    result
}

fn fingerprint(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

fn remove_unchanged(path: &Path, hash: &str) -> io::Result<bool> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || metadata.len() > MAX_BYTES || fingerprint(&fs::read(path)?) != hash {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

fn release_copy(path: &Path, hash: &str) {
    if let Err(error) = remove_unchanged(path, hash) {
        log::warn!(
            "[references] could not release unpublished copy: {:?}",
            error.kind()
        );
    }
}

fn available_copy_name(
    dir: &Path,
    sequence: u32,
    extension: &str,
    lifetime: Lifetime,
) -> io::Result<String> {
    let name = format!("copy{sequence}.{extension}");
    for leaf in [&name, &format!(".{name}")] {
        match fs::symlink_metadata(dir.join(leaf)) {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(match lifetime {
        // Caches may be evicted along with their manifest. An old attachment
        // URL must not point at a later clipboard image after a counter reset.
        Lifetime::UntilRestart => format!(
            ".copy{sequence}-{}.{extension}",
            uuid::Uuid::new_v4().simple()
        ),
        Lifetime::Attachment => format!(".{name}"),
    })
}

fn clear_flat_owned_files(dir: &Path, manifest: &CopyManifest) -> io::Result<usize> {
    let mut removed = 0;
    for (name, hash) in &manifest.temporary {
        let leaf = name.strip_prefix('.').unwrap_or(name);
        let Some((stem, ext)) = leaf.split_once('.') else {
            continue;
        };
        let stem = match stem.split_once('-') {
            Some((prefix, id)) if id.len() == 32 && uuid::Uuid::parse_str(id).is_ok() => prefix,
            Some(_) => continue,
            None => stem,
        };
        let Some(n) = stem
            .strip_prefix("copy")
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if stem != format!("copy{n}")
            || ext.is_empty()
            || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            continue;
        }
        let path = dir.join(name);
        if remove_unchanged(&path, hash)? {
            removed += 1;
        }
    }
    Ok(removed)
}

fn live_process(dir: &Path) -> io::Result<bool> {
    check_directory(dir, false)?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(id) = path
            .file_name()
            .and_then(|v| v.to_str())
            .and_then(|name| name.strip_prefix("run-"))
            .and_then(|s| s.strip_suffix(".lease"))
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
        else {
            continue;
        };
        if !is_regular_small_file(&path, 64) {
            continue;
        }
        let file = fs::OpenOptions::new().read(true).write(true).open(&path)?;
        if file.try_lock().is_err() {
            return Ok(true);
        }
        drop(file);
        if fs::read(&path)?.as_slice() == id.as_bytes() {
            fs::remove_file(path)?;
        }
    }
    Ok(false)
}

#[derive(Debug, Clone)]
pub struct ReferenceStore {
    cache: CopyDirectory,
    files: CopyDirectory,
}

impl ReferenceStore {
    pub fn open(data: &Path, cache: &Path) -> io::Result<Self> {
        if data == cache
            || !crate::desktop_paths::usable(data)
            || !crate::desktop_paths::usable(cache)
        {
            return Err(invalid_store());
        }
        Ok(Self {
            cache: CopyDirectory::open(cache.join("copy"), Lifetime::UntilRestart)?,
            files: CopyDirectory::open(data.join("References"), Lifetime::Attachment)?,
        })
    }
}

#[derive(Debug, Clone)]
struct CopyDirectory {
    root: PathBuf,
    lifetime: Lifetime,
    _lease: Arc<fs::File>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifetime {
    UntilRestart,
    Attachment,
}

impl CopyDirectory {
    fn open(root: PathBuf, lifetime: Lifetime) -> io::Result<Self> {
        check_directory(&root, true)?;
        let _startup = store_lock(&root)?;
        let leases = root.join(COPY_LEASES_DIR);
        check_directory(&leases, true)?;
        let live = live_process(&leases)?;
        reclaim(&root, now_epoch_ms(), 0, live)?;
        let id = uuid::Uuid::new_v4();
        let path = leases.join(format!("run-{id}.lease"));
        let mut lease = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        lease.write_all(id.as_bytes())?;
        lease.lock()?;
        Ok(Self {
            root,
            lifetime,
            _lease: Arc::new(lease),
        })
    }

    fn write(&self, extension: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let dir = &self.root;
        check_directory(dir, false)?;
        if bytes.len() as u64 > MAX_BYTES
            || extension.is_empty()
            || !extension.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reference too large or invalid extension",
            ));
        }
        let _lock = store_lock(dir)?;
        let mut manifest = read_copy_manifest(dir).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "not an OpenLess copy directory",
            )
        })?;
        let mut n = manifest.next_sequence.max(1);
        loop {
            let filename = match available_copy_name(dir, n, extension, self.lifetime) {
                Ok(name) => name,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    n = n.checked_add(1).ok_or_else(invalid_store)?;
                    continue;
                }
                Err(err) => return Err(err),
            };
            let path = dir.join(&filename);
            match fs::create_hidden_private_file(&path) {
                Ok(mut file) => {
                    manifest.next_sequence = n.saturating_add(1);
                    if self.lifetime == Lifetime::UntilRestart {
                        manifest.temporary.insert(filename, fingerprint(bytes));
                    } else {
                        manifest.temporary.remove(&filename);
                    }
                    // Record ownership before filling the exclusive reservation so a
                    // restart can reclaim completed temporary writes after a crash.
                    if let Err(error) = write_copy_manifest(dir, &manifest) {
                        drop(file);
                        release_copy(&path, &fingerprint(&[]));
                        return Err(error);
                    }
                    let written = file.write_all(bytes).and_then(|_| file.sync_all());
                    drop(file);
                    if let Err(error) = written {
                        release_copy(&path, &fingerprint(bytes));
                        return Err(error);
                    }
                    return Ok(path);
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    n = n.checked_add(1).ok_or_else(invalid_store)?;
                }
                Err(err) => return Err(err),
            }
        }
    }
    fn copy_with_receipt(&self, source: &Path) -> io::Result<(PathBuf, String)> {
        check_directory(source.parent().ok_or_else(invalid_store)?, false)?;
        let meta = fs::symlink_metadata(source)?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reference too large or not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        fs::open_file(source)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        let ext = source
            .extension()
            .and_then(|v| v.to_str())
            .filter(|v| v.bytes().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let copy = self.write(ext, &bytes)?;
        Ok((copy, fingerprint(&bytes)))
    }
}

// Called under the directory lock. Do not reuse an expired URL for a different clipboard image.
fn reclaim(dir: &Path, now_ms: u64, retention_ms: u64, busy: bool) -> io::Result<usize> {
    let mut manifest = read_copy_manifest(dir).unwrap_or_else(|| CopyManifest {
        owner: OWNER.into(),
        created_ms: now_ms,
        next_sequence: 1,
        temporary: BTreeMap::new(),
    });
    if busy || now_ms.saturating_sub(manifest.created_ms) < retention_ms {
        return Ok(0);
    }
    let removed = clear_flat_owned_files(dir, &manifest)?;
    manifest.temporary.clear();
    manifest.created_ms = now_ms;
    write_copy_manifest(dir, &manifest)?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation_references::{expired, render, tests::reference, PreparedMaterials};
    const RETENTION_MS: u64 = 7 * 24 * 60 * 60 * 1000;

    fn assert_cache_file(path: &Path, root: &Path, sequence: u32, ext: &str) {
        assert_eq!(path.parent(), Some(root));
        let filename = path.file_name().unwrap().to_str().unwrap();
        let id = filename
            .strip_prefix(&format!(".copy{sequence}-"))
            .unwrap()
            .strip_suffix(&format!(".{ext}"))
            .unwrap();
        assert_eq!(uuid::Uuid::parse_str(id).unwrap().simple().to_string(), id);
    }

    fn captured_paths(base: &Path) -> [PathBuf; 2] {
        serde_json::from_slice(&fs::read(base.join("delivered.json")).unwrap()).unwrap()
    }

    #[test]
    fn references_cache_eviction_never_recycles_a_delivered_image_url() {
        let data = crate::testing::TestDataDir::new("evicted-references");
        let cache = data.path().join("cache");
        let store = ReferenceStore::open(data.path(), &cache).unwrap();
        let previous = store.cache.write("png", b"old picture").unwrap();
        assert_cache_file(&previous, &cache.join("copy"), 1, "png");
        drop(store);
        fs::remove_dir_all(&cache).unwrap();
        let store = ReferenceStore::open(data.path(), &cache).unwrap();
        let next = store.cache.write("png", b"new picture").unwrap();
        assert_cache_file(&next, &cache.join("copy"), 1, "png");
        assert_ne!(previous, next);
        assert!(!previous.exists());
        assert_eq!(fs::read(&next).unwrap(), b"new picture");
    }

    #[test]
    fn references_restart_in_fresh_processes() {
        const CHILD: &str = "OPENLESS_TEST_REFERENCE_RUN";
        if let Some(token) = std::env::var_os(CHILD) {
            let id = uuid::Uuid::parse_str(token.to_str().unwrap()).unwrap();
            let base = std::env::temp_dir().join(format!("openless-core-restart-{}", id.simple()));
            let cache = base.join("cache");
            let data = base.join("data");
            let file = data.join("References/.copy1.txt");
            let original = base.join("original.txt");
            let first = !original.exists();
            let store = ReferenceStore::open(&data, &cache).unwrap();
            if first {
                fs::write(&original, b"original").unwrap();
                let mut collector = Collector::default();
                for item in [
                    ClipboardContent::Image(b"pixels".to_vec(), "png"),
                    ClipboardContent::Text("temporary".into()),
                    ClipboardContent::Files(vec![original.clone()]),
                ] {
                    assert_eq!(collector.capture(&store, 0, item, None), None);
                }
                let paths = [&collector.references[0].path, &collector.references[1].path];
                fs::write(
                    base.join("delivered.json"),
                    serde_json::to_vec(&paths).unwrap(),
                )
                .unwrap();
            }
            let [image, text] = captured_paths(&base);
            assert_cache_file(&image, &cache.join("copy"), 1, "png");
            assert_cache_file(&text, &cache.join("copy"), 2, "txt");
            if first {
                assert_eq!(fs::read(&image).unwrap(), b"pixels");
                assert_eq!(fs::read(&text).unwrap(), b"temporary");
            } else {
                assert!(!image.exists() && !text.exists());
            }
            assert_eq!(fs::read(file).unwrap(), b"original");
            assert_eq!(fs::read(original).unwrap(), b"original");
            assert!(!base.join(".openless").exists());
            println!(
                "pid={} initial={first} image={} text={}",
                std::process::id(),
                image.exists(),
                text.exists()
            );
            return;
        }
        let root = crate::testing::TestDataDir::new("restart");
        let base = root.path();
        let token = base
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("openless-core-restart-")
            .unwrap();
        for first in [true, false] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .env(CHILD, token)
                .args([
                    "--exact",
                    "dictation_references::storage::tests::references_restart_in_fresh_processes",
                    "--nocapture",
                ])
                .status()
                .unwrap();
            assert!(status.success());
            let [image, text] = captured_paths(base);
            assert_eq!(image.exists(), first);
            assert_eq!(text.exists(), first);
            assert_eq!(
                fs::read(base.join("data/References/.copy1.txt")).unwrap(),
                b"original"
            );
        }
    }

    #[test]
    fn references_restart_clears_images_and_text_but_preserves_file_urls_and_user_changes() {
        let base = std::env::temp_dir().join(format!("素材 # 100% {}", uuid::Uuid::new_v4()));
        let cache = base.join("cache");
        let data = base.join("support");
        let root = cache.join("copy");
        let first = ReferenceStore::open(&data, &cache).unwrap();
        let original = base.join("source.txt");
        fs::write(&original, b"file").unwrap();
        let mut collector = Collector::default();
        for content in [
            ClipboardContent::Text("inline".into()),
            ClipboardContent::Image(b"image".to_vec(), "png"),
            ClipboardContent::Files(vec![original.clone()]),
        ] {
            assert_eq!(collector.capture(&first, 1, content, None), None);
        }
        let urls = collector.references[1..]
            .iter()
            .map(render)
            .collect::<Vec<_>>();
        let changed = first.cache.write("txt", b"before").unwrap();
        fs::write(&changed, b"user edit").unwrap();
        let foreign = root.join(".leases").join("notes.txt");
        fs::write(&foreign, b"private").unwrap();
        let concurrent = ReferenceStore::open(&data, &cache).unwrap();
        assert!(collector.references[0].path.exists());
        assert!(collector.references[1].path.exists());
        drop((first, concurrent));
        assert_eq!(fs::read(&collector.references[1].path).unwrap(), b"image");
        assert!(collector.references[0].path.starts_with(&root));
        assert!(collector.references[1].path.starts_with(&root));
        assert!(collector.references[2]
            .path
            .starts_with(data.join("References")));
        let restarted = ReferenceStore::open(&data, &cache).unwrap();
        assert!(!collector.references[0].path.exists());
        for (url, bytes) in urls.iter().zip([b"image".as_slice(), b"file".as_slice()]) {
            assert!(url.starts_with("file:///") && url.contains("%23") && url.contains("%25"));
            assert!(
                url.contains("%20") && url.contains("%E7%B4%A0%E6%9D%90") && url.contains("/.copy")
            );
            let path = url::Url::parse(url).unwrap().to_file_path().unwrap();
            if bytes == b"image" {
                assert!(!path.exists());
            } else {
                assert_eq!(fs::read(path).unwrap(), bytes);
            }
        }
        assert_eq!(fs::read(changed).unwrap(), b"user edit");
        assert_eq!(fs::read(original).unwrap(), b"file");
        assert_eq!(fs::read(foreign).unwrap(), b"private");
        drop(restarted);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn references_mixed_names_reserve_slots_and_clean_only_unchanged_owned_files() {
        let root = std::env::temp_dir().join(format!("refs-{}", uuid::Uuid::new_v4()));
        let store = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let mut manifest = read_copy_manifest(&root).unwrap();
        for name in ["copy1.txt", ".copy2.txt", "copy4.txt", "..copy5.txt"] {
            fs::write(root.join(name), b"original").unwrap();
            if name != ".copy2.txt" {
                manifest
                    .temporary
                    .insert(name.into(), fingerprint(b"original"));
            }
        }
        write_copy_manifest(&root, &manifest).unwrap();
        fs::write(root.join("copy4.txt"), b"edited").unwrap();
        let new = store.write("txt", b"new").unwrap();
        assert_cache_file(&new, &root, 3, "txt");
        drop(store);
        let restarted = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        assert!(!new.exists() && !root.join("copy1.txt").exists());
        assert_eq!(fs::read(root.join(".copy2.txt")).unwrap(), b"original");
        assert_eq!(fs::read(root.join("copy4.txt")).unwrap(), b"edited");
        assert_eq!(fs::read(root.join("..copy5.txt")).unwrap(), b"original");
        drop(restarted);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn references_failed_manifest_publication_releases_only_its_reservation() {
        let root = std::env::temp_dir().join(format!("refs-{}", uuid::Uuid::new_v4()));
        let store = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let foreign = root.join("copy1.txt");
        fs::write(&foreign, b"mine").unwrap();
        let mut manifest = read_copy_manifest(&root).unwrap();
        let padding = 512 * 1024 - serde_json::to_vec(&manifest).unwrap().len() - 32;
        manifest
            .temporary
            .insert("x".repeat(padding), String::new());
        write_copy_manifest(&root, &manifest).unwrap();
        let before = fs::read(root.join(COPY_MANIFEST)).unwrap();
        assert!(store.write("txt", b"temporary").is_err());
        assert!(!fs::read_dir(&root).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".copy2")
        }));
        assert_eq!(fs::read(&foreign).unwrap(), b"mine");
        assert_eq!(fs::read(root.join(COPY_MANIFEST)).unwrap(), before);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn references_durable_reuse_cancels_stale_temporary_ownership() {
        let root = std::env::temp_dir().join(format!("refs-{}", uuid::Uuid::new_v4()));
        let store = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let mut manifest = read_copy_manifest(&root).unwrap();
        manifest
            .temporary
            .insert(".copy1.png".into(), fingerprint(b"same"));
        write_copy_manifest(&root, &manifest).unwrap();
        let files = CopyDirectory::open(root.clone(), Lifetime::Attachment).unwrap();
        let path = files.write("png", b"same").unwrap();
        drop(files);
        drop(store);
        let restarted = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"same");
        drop(restarted);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn references_reject_unsafe_roots_and_foreign_manifest() {
        assert!(CopyDirectory::open("relative".into(), Lifetime::UntilRestart).is_err());
        let base = std::env::temp_dir().join(format!("refs-{}", uuid::Uuid::new_v4()));
        assert!(CopyDirectory::open(base.join("../copy"), Lifetime::UntilRestart).is_err());
        fs::create_dir(&base).unwrap();
        let foreign = base.join(COPY_MANIFEST);
        fs::write(&foreign, b"foreign").unwrap();
        assert!(CopyDirectory::open(base.clone(), Lifetime::UntilRestart).is_err());
        assert_eq!(fs::read(&foreign).unwrap(), b"foreign");
        if fs::test_adapter::supports_symlinks() {
            let link = base.join("link");
            fs::test_adapter::symlink(&base, &link).unwrap();
            assert!(CopyDirectory::open(link.join("copy"), Lifetime::UntilRestart).is_err());
            assert!(!base.join("copy").exists());
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn references_process_lifetime_sweeps_only_unlocked_owned_previous_runs() {
        let root =
            std::env::temp_dir().join(format!("openless-process-refs-{}", uuid::Uuid::new_v4()));
        let first = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let copy1 = first.write("png", b"local copy 1").unwrap();
        assert_cache_file(&copy1, &root, 1, "png");
        let foreign = root.join("foreign");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("original.pdf"), b"original").unwrap();
        let legacy = root.join("unleased-legacy");
        fs::create_dir(&legacy).unwrap();
        let concurrent = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        assert!(copy1.exists(), "a live other process owns this copy");
        let copy2 = concurrent.write("png", b"current").unwrap();
        assert_cache_file(&copy2, &root, 2, "png");
        let clone = first.clone();
        drop(first);
        let third = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        assert!(copy1.exists(), "all process store clones retain the lease");
        drop((clone, concurrent, third));
        let next_launch = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        assert!(!copy1.exists(), "restart clears prior owned copies");
        assert!(!copy2.exists(), "restart clears prior owned copies");
        let fresh = next_launch.write("png", b"fresh").unwrap();
        assert_cache_file(&fresh, &root, 3, "png");
        assert!(!copy1.exists() && !copy2.exists());
        assert_eq!(
            reclaim(
                &root,
                now_epoch_ms().saturating_add(RETENTION_MS),
                RETENTION_MS,
                false
            )
            .unwrap(),
            1
        );
        assert!(!fresh.exists());
        let after_expiry = next_launch.write("png", b"after expiry").unwrap();
        assert_cache_file(&after_expiry, &root, 4, "png");
        assert!(!fresh.exists());
        assert!(foreign.join("original.pdf").exists());
        assert!(
            legacy.exists(),
            "unknown legacy process ownership cannot authorize deletion"
        );
        drop(next_launch);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_storage_cleanup_expiry_and_original_ownership() {
        let root = std::env::temp_dir().join(format!("openless-refs-{}", uuid::Uuid::new_v4()));
        let store = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let foreign = root.join("foreign");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("user.txt"), b"user original").unwrap();
        let path = store.write("txt", b"copy").unwrap();
        let mut r = reference(1, 0);
        r.path = path;
        r.original_only = false;
        let restored = read_copy_manifest(&root).unwrap();
        assert_eq!(restored.temporary.len(), 1);
        let (leaf, hash) = restored.temporary.first_key_value().unwrap();
        assert_eq!(root.join(leaf), r.path);
        assert_eq!(hash, &fingerprint(b"copy"));
        assert!(!expired(&r));
        let created = restored.created_ms;
        assert_eq!(
            reclaim(&root, created + RETENTION_MS - 1, RETENTION_MS, false).unwrap(),
            0
        );
        assert_eq!(
            reclaim(&root, created + RETENTION_MS, RETENTION_MS, true).unwrap(),
            0
        );
        assert!(!expired(&r));
        assert_eq!(
            reclaim(&root, created + RETENTION_MS, RETENTION_MS, false).unwrap(),
            1
        );
        assert!(expired(&r));
        assert!(render(&r).contains("expired"));
        assert_eq!(
            fs::read(foreign.join("user.txt")).unwrap(),
            b"user original"
        );
        assert!(store.write("../bad", b"copy").is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_text_files_are_visible_to_model_without_reading_original_paths() {
        let root =
            std::env::temp_dir().join(format!("references-model-files-{}", uuid::Uuid::new_v4()));
        let store = CopyDirectory::open(root.clone(), Lifetime::UntilRestart).unwrap();
        let path = store.write("log", b"compiler: missing symbol").unwrap();
        let mut file = reference(1, 0);
        file.path = path.clone();
        file.original_only = false;
        file.transcript_chars = Some(1);
        let prepared = PreparedMaterials::new("看看", vec![file.clone()], 0);
        assert!(prepared.model_input.contains("compiler: missing symbol"));
        assert!(!prepared
            .model_input
            .contains(&path.to_string_lossy().to_string()));
        let expected_url = url::Url::from_file_path(&path).unwrap().to_string();
        assert!(prepared
            .display(&prepared.marked_text)
            .contains(&expected_url));
        file.original_only = true;
        let original = PreparedMaterials::new("看看", vec![file], 0);
        assert!(!original.model_input.contains("compiler: missing symbol"));
        fs::remove_dir_all(root).unwrap();
    }
}
