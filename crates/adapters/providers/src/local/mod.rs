mod catalog;
mod download;
mod package;
pub use catalog::{Package, Payload, WHISPER_TREE};
mod inspection;
mod runtime;
mod sherpa;
mod zipformer;
pub use download::HttpsDownloads;
pub use runtime::{SpeechModel, WhisperCli};
pub use sherpa::SherpaEngine;

use crate::stream::produce;
use openless_providers_contract::{LocalModelError::*, *};
use openless_values::*;
use package::{Checksums, storage};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::{NamedTempFile, TempDir};
use tokio::sync::mpsc::Sender;

pub struct Download {
    pub offset: u64,
    pub chunks: BoxStream<'static, Result<Vec<u8>, LocalModelError>>,
}

pub trait Downloads: Send + Sync {
    fn fetch(&self, url: String) -> BoxStream<'static, Result<Vec<u8>, LocalModelError>>;

    /// Return the requested suffix, or the entire object at offset zero.
    fn fetch_from(
        &self,
        url: String,
        _offset: u64,
    ) -> BoxFuture<'_, Result<Download, LocalModelError>> {
        Box::pin(async move {
            Ok(Download {
                offset: 0,
                chunks: self.fetch(url),
            })
        })
    }
}

pub trait SpeechEngine: Send + Sync {
    /// Reject unavailable engines and incompatible verified packages during
    /// channel probing, before accepting microphone input.
    fn check(&self, _model: &SpeechModel) -> Result<(), LocalModelError> {
        Ok(())
    }

    fn transcribe(
        &self,
        model: SpeechModel,
        pcm: NormalizedPcm,
        language: Option<LanguageTag>,
        vocabulary: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>>;
}

#[derive(Serialize, Deserialize, Clone)]
struct Receipt {
    generation: u64,
    archive: [u8; 32],
    files: Checksums,
    #[serde(skip)]
    pin: Arc<()>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Index {
    location: u64,
    serial: u64,
    installed: HashMap<String, Receipt>,
}
#[derive(Default)]
struct Pending(Vec<PathBuf>);
impl Drop for Pending {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_dir_all(path);
        }
    }
}
struct Store {
    _lock: File,
    index: PathBuf,
    roots: Mutex<HashMap<u64, PathBuf>>,
    default_location: LocationId,
    packages: Vec<Package>,
    downloads: Arc<dyn Downloads>,
    engine: Arc<dyn SpeechEngine>,
    state: Mutex<Index>,
    writer: tokio::sync::Mutex<()>,
}

pub struct LocalModels(Arc<Store>);
impl LocalModels {
    /// A picker may add another destination while the exclusive catalog is open.
    /// Never rebind a handle already used by a lease or pending relocation.
    pub fn grant(&self, id: LocationId, path: PathBuf) -> Result<(), LocalModelError> {
        if !path.is_absolute() || !path.is_dir() {
            return Err(StorageUnavailable);
        }
        let mut roots = self.0.roots.lock().map_err(|_| StorageUnavailable)?;
        match roots.entry(id.0) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(path);
                Ok(())
            }
            std::collections::hash_map::Entry::Occupied(entry) if entry.get() == &path => Ok(()),
            _ => Err(StorageUnavailable),
        }
    }

    /// Bind caller-approved opaque locations. The first is the initial default.
    /// Pass an application-private directory for durable catalog metadata.
    pub fn open(
        index: PathBuf,
        roots: Vec<(LocationId, PathBuf)>,
        packages: Vec<Package>,
        downloads: Arc<dyn Downloads>,
        engine: Arc<dyn SpeechEngine>,
    ) -> Result<Self, LocalModelError> {
        let mut ids = HashSet::new();
        for package in &packages {
            package::validate(package)?;
            if !ids.insert(&package.model.id.0) {
                return Err(InvalidPackage);
            }
        }
        let location = roots.first().ok_or(StorageUnavailable)?.0.0;
        let mut locations = HashMap::new();
        for (id, path) in roots {
            if locations.insert(id.0, path).is_some() {
                return Err(StorageUnavailable);
            }
        }
        fs::create_dir_all(&index).map_err(storage)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(index.join("catalog.lock"))
            .map_err(storage)?;
        lock.try_lock().map_err(|_| InUse)?;
        let state: Index = match File::open(index.join("catalog.json")) {
            Ok(file) => serde_json::from_reader(file).map_err(|_| StorageUnavailable)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Index {
                location,
                serial: 0,
                installed: HashMap::new(),
            },
            Err(e) => return Err(storage(e)),
        };
        if !locations.contains_key(&state.location) {
            return Err(StorageUnavailable);
        }
        Ok(Self(Arc::new(Store {
            _lock: lock,
            index,
            roots: Mutex::new(locations),
            default_location: LocationId(location),
            packages,
            downloads,
            engine,
            state: Mutex::new(state),
            writer: tokio::sync::Mutex::new(()),
        })))
    }
}

impl Store {
    fn package(&self, id: &LocalModelId) -> Result<&Package, LocalModelError> {
        self.packages
            .iter()
            .find(|p| p.model.id == *id)
            .ok_or(RuntimeUnavailable)
    }
    fn root(&self, id: u64) -> Result<PathBuf, LocalModelError> {
        self.roots
            .lock()
            .map_err(|_| StorageUnavailable)?
            .get(&id)
            .cloned()
            .ok_or(StorageUnavailable)
    }
    fn folder(&self, location: u64, generation: u64) -> Result<PathBuf, LocalModelError> {
        Ok(self
            .root(location)?
            .join(format!("openless-model-{generation}")))
    }
    fn persist(&self, index: Index) -> Result<(), LocalModelError> {
        let mut new = NamedTempFile::new_in(&self.index).map_err(storage)?;
        serde_json::to_writer(&mut new, &index).map_err(|_| StorageUnavailable)?;
        new.as_file().sync_all().map_err(storage)?;
        let mut current = self.state.lock().map_err(|_| StorageUnavailable)?;
        new.persist(self.index.join("catalog.json"))
            .map_err(|e| storage(e.error))?;
        *current = index;
        Ok(())
    }

    async fn change(
        &self,
        change: LocalModelChange,
        events: &Sender<LocalModelEvent>,
    ) -> Result<(), LocalModelError> {
        let _writer = self.writer.try_lock().map_err(|_| InUse)?;
        let mut index = self.state.lock().map_err(|_| StorageUnavailable)?.clone();
        let mut pending = Pending::default();
        let mut retired = Vec::new();
        // The live and candidate indexes each hold one pin. Additional pins
        // belong to leases or outstanding inference streams.
        let in_use = |receipt: &Receipt| Arc::strong_count(&receipt.pin) > 2;
        match change {
            LocalModelChange::Install { model, mirror } => {
                let package = self.package(&model)?;
                let selected = match mirror {
                    Some(m) => package
                        .model
                        .mirrors
                        .iter()
                        .position(|entry| entry.id == m)
                        .ok_or(SourceUnavailable)?,
                    None => 0,
                };
                if let Some(old) = index.installed.get(&model.0) {
                    if in_use(old) {
                        return Err(InUse);
                    }
                    retired.push(self.folder(index.location, old.generation)?);
                }
                let root = self.root(index.location)?;
                fs::create_dir_all(&root).map_err(storage)?;
                let (stage, files) = package::download(
                    package.clone(),
                    package.urls[selected].clone(),
                    self.downloads.as_ref(),
                    &root,
                    events,
                )
                .await?;
                let generation = self.publish(&mut index, stage, &mut pending)?;
                index.installed.insert(
                    model.0,
                    Receipt {
                        generation,
                        files,
                        archive: package.sha256,
                        pin: Arc::default(),
                    },
                );
            }
            LocalModelChange::Remove(model) => {
                let old = index.check(&model)?;
                if in_use(old) {
                    return Err(InUse);
                }
                retired.push(self.folder(index.location, old.generation)?);
                index.installed.remove(&model.id.0);
            }
            LocalModelChange::Relocate { destination } => {
                if destination.0 == index.location {
                    return Ok(());
                }
                if index.installed.values().any(in_use) {
                    return Err(InUse);
                }
                let root = self.root(destination.0)?;
                fs::create_dir_all(&root).map_err(storage)?;
                let old = index.location;
                index.location = destination.0;
                for (id, mut receipt) in std::mem::take(&mut index.installed) {
                    let source = self.folder(old, receipt.generation)?;
                    retired.push(source.clone());
                    let stage = TempDir::new_in(&root).map_err(storage)?;
                    let stage = tokio::task::spawn_blocking(move || {
                        package::verify(&source, &receipt.files, Some(stage.path()))?;
                        Ok::<_, LocalModelError>((stage, receipt.files))
                    })
                    .await
                    .map_err(|_| StorageUnavailable)??;
                    receipt.files = stage.1;
                    receipt.generation = self.publish(&mut index, stage.0, &mut pending)?;
                    index.installed.insert(id, receipt);
                }
            }
        }
        self.persist(index)?;
        // After the atomic catalog swap no reader can see the old generation.
        pending.0.clear();
        for path in retired {
            let _ = fs::remove_dir_all(path);
        }
        Ok(())
    }

    fn publish(
        &self,
        index: &mut Index,
        stage: TempDir,
        pending: &mut Pending,
    ) -> Result<u64, LocalModelError> {
        // Skip orphaned staging generations after interruption or relocation.
        loop {
            index.serial = index.serial.checked_add(1).ok_or(StorageUnavailable)?;
            let destination = self.folder(index.location, index.serial)?;
            if destination.try_exists().map_err(storage)? {
                continue;
            }
            fs::rename(stage.path(), &destination).map_err(storage)?;
            pending.0.push(destination);
            return Ok(index.serial);
        }
    }
}
impl Index {
    fn check(&self, model: &InstalledModel) -> Result<&Receipt, LocalModelError> {
        let receipt = self.installed.get(&model.id.0).ok_or(NotFound)?;
        if self.location != model.location.0 || receipt.generation != model.generation.0 {
            return Err(StaleGeneration);
        }
        Ok(receipt)
    }
}
impl LocalModelCatalog for LocalModels {
    fn browse(
        &self,
        page: PageRequest,
    ) -> BoxFuture<'_, Result<LocalModelCatalogPage, LocalModelError>> {
        Box::pin(async move {
            let state = self.0.state.lock().map_err(|_| StorageUnavailable)?;
            let location = LocationId(state.location);
            let after = match page.after {
                Some(cursor) => {
                    self.0
                        .packages
                        .iter()
                        .position(|p| p.model.id.0 == cursor.0)
                        .ok_or(NotFound)?
                        + 1
                }
                None => 0,
            };
            let items: Vec<_> = self
                .0
                .packages
                .iter()
                .skip(after)
                .take(page.limit.get() as usize)
                .map(|p| {
                    let mut m = p.model.clone();
                    m.installed = state.installed.get(&m.id.0).map(|r| InstalledModel {
                        id: m.id.clone(),
                        location,
                        generation: Generation(r.generation),
                    });
                    m
                })
                .collect();
            let next = items
                .last()
                .filter(|_| after + items.len() < self.0.packages.len())
                .map(|m| PageCursor(m.id.0.clone()));
            Ok(LocalModelCatalogPage {
                default_location: self.0.default_location,
                location,
                models: Page { items, next },
            })
        })
    }
    fn inspect(
        &self,
        model: LocalModelId,
    ) -> BoxFuture<'_, Result<LocalModelDetails, LocalModelError>> {
        Box::pin(self.inspect_model(model))
    }
    fn test(
        &self,
        model: InstalledModel,
    ) -> BoxFuture<'_, Result<LocalModelTest, LocalModelError>> {
        Box::pin(self.test_sample(model))
    }
    fn change(
        &self,
        change: LocalModelChange,
    ) -> BoxStream<'static, Result<LocalModelEvent, LocalModelError>> {
        let store = self.0.clone();
        produce(move |events| async move {
            store.change(change, &events).await?;
            events
                .send(LocalModelEvent::Complete)
                .await
                .map_err(|_| Cancelled)
        })
    }
}
