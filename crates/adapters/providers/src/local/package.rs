use super::{
    Downloads, Package, Payload,
    catalog::{QWEN_FILES, QWEN_ROOT},
};
use crate::stream::produce;
use bzip2::read::BzDecoder;
use openless_domain_providers::validate_endpoint;
use openless_providers_contract::{
    LocalModelError::{self, *},
    LocalModelEvent,
};
use openless_values::BoxStream;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    future::poll_fn,
    io::{self, Read, Seek},
    path::Path,
    time::Duration,
};
use tempfile::{TempDir, tempfile_in};
use tokio::{io::AsyncWriteExt, sync::mpsc::Sender};

pub type Checksums = BTreeMap<String, [u8; 32]>;
const MAX_ARCHIVE: u64 = 8 << 30;
const MAX_EXPANDED: u64 = 16 << 30;

pub struct HttpsDownloads(reqwest::Client);
impl HttpsDownloads {
    pub fn new() -> Result<Self, LocalModelError> {
        reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map(Self)
            .map_err(|_| SourceUnavailable)
    }
}
impl Downloads for HttpsDownloads {
    fn fetch(&self, url: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>> {
        let client = self.0.clone();
        produce(move |output| async move {
            let mut res = client
                .get(url)
                .send()
                .await
                .map_err(|_| SourceUnavailable)?;
            if !res.status().is_success() {
                return Err(SourceUnavailable);
            }
            while let Some(chunk) = res.chunk().await.map_err(|_| SourceUnavailable)? {
                output.send(chunk.to_vec()).await.map_err(|_| Cancelled)?;
            }
            Ok(())
        })
    }
}

pub fn storage(error: io::Error) -> LocalModelError {
    if error.kind() == io::ErrorKind::StorageFull {
        InsufficientSpace
    } else {
        StorageUnavailable
    }
}

fn portable(path: &str) -> bool {
    path.len() <= 1024
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && !part.ends_with('.')
                && part.len() <= 255
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
                && !matches!(
                    part.split('.')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_uppercase()
                        .as_str(),
                    "CON"
                        | "AUX"
                        | "PRN"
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
        })
}
pub fn validate(package: &Package) -> Result<(), LocalModelError> {
    let model = &package.model;
    let mut ids = HashSet::new();
    if model.id.0.trim().is_empty()
        || model.version.trim().is_empty()
        || model.mirrors.is_empty()
        || model.mirrors.len() != package.urls.len()
        || model
            .mirrors
            .iter()
            .any(|m| m.id.0.trim().is_empty() || !ids.insert(&m.id.0))
        || package
            .urls
            .iter()
            .any(|url| !url.starts_with("https://") || validate_endpoint(url).is_err())
        || model
            .download_size
            .is_some_and(|n| n == 0 || n > MAX_ARCHIVE)
        || matches!(&package.payload,Payload::TarBz2{required} if required.is_empty()||!required.iter().all(|p|portable(p)))
    {
        return Err(InvalidPackage);
    }
    Ok(())
}

pub async fn download(
    package: Package,
    url: String,
    source: &dyn Downloads,
    root: &Path,
    events: &Sender<LocalModelEvent>,
) -> Result<(TempDir, Checksums), LocalModelError> {
    if matches!(package.payload, Payload::SherpaZipformer) {
        return zipformer(package, url, source, root, events).await;
    }
    let mut data = source.fetch(url);
    let stage = TempDir::new_in(root).map_err(storage)?;
    let dest = if matches!(package.payload, Payload::Whisper) {
        File::create_new(stage.path().join("model.bin"))
    } else {
        tempfile_in(root)
    };
    let mut file = tokio::fs::File::from_std(dest.map_err(storage)?);
    let mut hash = Sha256::new();
    let total_bytes = package.model.download_size;
    let mut received_bytes = 0;
    while let Some(chunk) = poll_fn(|cx| data.as_mut().poll_next(cx)).await {
        let chunk = chunk?;
        if chunk.is_empty() {
            continue;
        }
        received_bytes += chunk.len() as u64;
        if received_bytes > total_bytes.unwrap_or(MAX_ARCHIVE) {
            return Err(IntegrityFailure);
        }
        file.write_all(&chunk).await.map_err(storage)?;
        hash.update(chunk);
        events
            .send(LocalModelEvent::Downloading {
                received_bytes,
                total_bytes,
            })
            .await
            .map_err(|_| Cancelled)?;
    }
    file.flush().await.map_err(storage)?;
    events
        .send(LocalModelEvent::Verifying)
        .await
        .map_err(|_| Cancelled)?;
    if total_bytes.is_some_and(|n| received_bytes != n)
        || <[u8; 32]>::from(hash.finalize()) != package.sha256
    {
        return Err(IntegrityFailure);
    }
    if matches!(package.payload, Payload::Whisper) {
        file.sync_all().await.map_err(storage)?;
        return Ok((
            stage,
            Checksums::from([("model.bin".into(), package.sha256)]),
        ));
    }
    let file = file.into_std().await;
    tokio::task::spawn_blocking(move || extract(file, stage, &package.payload))
        .await
        .map_err(|_| StorageUnavailable)?
}

async fn zipformer(
    package: Package,
    url: String,
    source: &dyn Downloads,
    root: &Path,
    events: &Sender<LocalModelEvent>,
) -> Result<(TempDir, Checksums), LocalModelError> {
    let pinned = Package::sherpa_zipformer();
    if package.sha256 != pinned.sha256 || package.model.id != pinned.model.id {
        return Err(InvalidPackage);
    }
    let stage = TempDir::new_in(root).map_err(storage)?;
    let checksums = super::catalog::zipformer_checksums();
    let mut hash = Sha256::new();
    let mut received_bytes = 0;
    for &(name, size, _) in super::catalog::ZIPFORMER_FILES {
        let mut input = source.fetch(format!("{url}/{name}"));
        let file = File::create_new(stage.path().join(name)).map_err(storage)?;
        let mut file = tokio::fs::File::from_std(file);
        let mut remaining = size;
        let mut file_hash = Sha256::new();
        while let Some(chunk) = poll_fn(|cx| input.as_mut().poll_next(cx)).await {
            let data = chunk?;
            remaining = remaining
                .checked_sub(data.len() as u64)
                .ok_or(IntegrityFailure)?;
            hash.update(&data);
            file_hash.update(&data);
            file.write_all(&data).await.map_err(storage)?;
            received_bytes += data.len() as u64;
            events
                .send(LocalModelEvent::Downloading {
                    received_bytes,
                    total_bytes: pinned.model.download_size,
                })
                .await
                .map_err(|_| Cancelled)?;
        }
        if remaining != 0 || <[u8; 32]>::from(file_hash.finalize()) != checksums[name] {
            return Err(IntegrityFailure);
        }
        file.flush().await.map_err(storage)?;
        file.sync_all().await.map_err(storage)?;
    }
    events
        .send(LocalModelEvent::Verifying)
        .await
        .map_err(|_| Cancelled)?;
    if <[u8; 32]>::from(hash.finalize()) != pinned.sha256 {
        return Err(IntegrityFailure);
    }
    Ok((stage, checksums))
}

fn extract(
    mut file: File,
    stage: TempDir,
    payload: &Payload,
) -> Result<(TempDir, Checksums), LocalModelError> {
    file.rewind().map_err(storage)?;
    let mut archive = tar::Archive::new(BzDecoder::new(file).take(MAX_EXPANDED + (32 << 20)));
    let mut available = Checksums::new();
    let mut seen = HashSet::new();
    let mut remaining = MAX_EXPANDED;
    // Never use archive paths for writes until every component is portable.
    // Newly created private staging trees contain no links or existing files.
    for entry in archive.entries().map_err(|_| InvalidPackage)? {
        let mut entry = entry.map_err(|_| InvalidPackage)?;
        let path =
            String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| InvalidPackage)?;
        let kind = entry.header().entry_type();
        let name = if kind.is_dir() {
            path.strip_suffix('/').unwrap_or(&path)
        } else {
            &path
        };
        if !portable(name) || !seen.insert(name.to_ascii_lowercase()) || seen.len() > 8192 {
            return Err(InvalidPackage);
        }
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(InvalidPackage);
        }
        remaining = remaining.checked_sub(entry.size()).ok_or(InvalidPackage)?;
        let name = match payload {
            Payload::TarBz2 { required } if required.iter().any(|p| p == name) => name,
            Payload::SherpaQwen => {
                let (parent, file) = name.split_once('/').ok_or(InvalidPackage)?;
                if parent != QWEN_ROOT {
                    return Err(InvalidPackage);
                }
                if !QWEN_FILES.iter().any(|(required, _)| *required == file) {
                    continue;
                }
                file
            }
            _ => continue,
        };
        if entry.size() == 0 {
            return Err(InvalidPackage);
        }
        let output = stage.path().join(name);
        fs::create_dir_all(output.parent().ok_or(InvalidPackage)?).map_err(storage)?;
        let mut out = File::create_new(output).map_err(storage)?;
        let digest = copy_checked(&mut entry, &mut out)?;
        out.sync_all().map_err(storage)?;
        available.insert(name.to_owned(), digest);
    }
    let valid = match payload {
        Payload::TarBz2 { required } => required.len() == available.len(),
        Payload::SherpaQwen => QWEN_FILES
            .iter()
            .all(|(file, _)| available.contains_key(*file)),
        Payload::Whisper | Payload::SherpaZipformer => false,
    };
    if !valid {
        return Err(InvalidPackage);
    }
    Ok((stage, available))
}
fn copy_checked(
    reader: &mut impl Read,
    out: &mut impl io::Write,
) -> Result<[u8; 32], LocalModelError> {
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = reader.read(&mut buf).map_err(|_| IntegrityFailure)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(storage)?;
    }
    Ok(hash.finalize().into())
}

pub fn verify(
    root: &Path,
    files: &Checksums,
    destination: Option<&Path>,
) -> Result<(), LocalModelError> {
    if files.is_empty() {
        return Err(IntegrityFailure);
    }
    for (name, expected) in files {
        if !portable(name) {
            return Err(InvalidPackage);
        }
        let mut source = root.to_path_buf();
        for part in name.split('/') {
            source.push(part);
            if source.is_symlink() {
                return Err(IntegrityFailure);
            }
        }
        if root.is_symlink() || !source.is_file() {
            return Err(IntegrityFailure);
        }
        let mut input = File::open(source).map_err(storage)?;
        let digest = if let Some(target) = destination {
            let path = target.join(name);
            fs::create_dir_all(path.parent().ok_or(InvalidPackage)?).map_err(storage)?;
            let mut out = File::create_new(path).map_err(storage)?;
            let digest = copy_checked(&mut input, &mut out)?;
            out.sync_all().map_err(storage)?;
            digest
        } else {
            copy_checked(&mut input, &mut io::sink())?
        };
        if digest != *expected {
            return Err(IntegrityFailure);
        }
    }
    Ok(())
}
