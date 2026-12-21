//! Immutable mapped-resource ownership and single-flight cache. Hosts open installed files on
//! their I/O worker. Never truncate/overwrite a mapped inode: install by atomic rename instead.
//! Trim drops CACHE references only; jobs and borrowed native views must retain their Arc owner.
mod cache;
pub mod warmup;
pub use cache::{BoundedCache, CacheClass};
use memmap2::{Mmap, MmapOptions};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, Weak},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResourceKey {
    pub kind: String,
    pub locale: String,
    pub content_hash: String,
    pub format_version: u32,
}
/// Parsed immutable generations share the same content identities as their mapped inputs.
/// The lock also provides single-flight construction; weak entries do not pin cold assets.
pub(crate) fn parsed_generation<T: Send + Sync + 'static>(
    keys: Vec<ResourceKey>,
    build: impl FnOnce() -> std::io::Result<T>,
) -> std::io::Result<Arc<T>> {
    type Parsed = Weak<dyn std::any::Any + Send + Sync>;
    type ParsedKey = (std::any::TypeId, Vec<ResourceKey>);
    static PARSED: OnceLock<Mutex<HashMap<ParsedKey, Parsed>>> = OnceLock::new();
    let keys = (std::any::TypeId::of::<T>(), keys);
    let mut cache = PARSED.get_or_init(Default::default).lock();
    cache.retain(|_, v| v.strong_count() > 0);
    if let Some(value) = cache.get(&keys).and_then(Weak::upgrade) {
        if let Ok(value) = value.downcast::<T>() {
            return Ok(value);
        }
    }
    let value = Arc::new(build()?);
    if cache.len() < 128 {
        let erased: Arc<dyn std::any::Any + Send + Sync> = value.clone();
        cache.insert(keys, Arc::downgrade(&erased));
    }
    Ok(value)
}

enum ResourceStorage {
    Mapped(Mmap),
    Owned(Box<[u8]>),
    /// Rime owns its mappings internally. The opaque generation lease pins that native owner;
    /// it is NOT a duplicate mmap or a claim that all bytes are resident.
    Native(NativeRimeOwner),
}
struct NativeRimeOwner {
    generation: u64,
    bytes: usize,
    retire: extern "C" fn(u64),
}
impl Drop for NativeRimeOwner {
    fn drop(&mut self) {
        (self.retire)(self.generation);
    }
}
pub struct ResourceOwner {
    mapping: ResourceStorage,
    key: ResourceKey,
}
impl ResourceOwner {
    pub(crate) fn owned(key: ResourceKey, bytes: Vec<u8>) -> Self {
        Self {
            mapping: ResourceStorage::Owned(bytes.into_boxed_slice()),
            key,
        }
    }
    /// # Safety
    /// Host guarantees a trusted, fully validated installation, immutable backing inode for the
    /// entire owner lifetime (including external processes), and a file opened read-only.
    /// New/untrusted packages require full hash/format validation BEFORE this method.
    /// Mapping is read-only/private, offset zero (OS page size independent), with no populate/lock.
    pub unsafe fn map_installed(
        file: &std::fs::File,
        key: ResourceKey,
        expected_len: u64,
        validate_header: impl FnOnce(&[u8]) -> Result<(), String>,
    ) -> Result<Self, String> {
        let len = file.metadata().map_err(|_| "resource metadata")?.len();
        if len == 0 || len != expected_len || len > isize::MAX as u64 {
            return Err("resource length".into());
        }
        let mapping = unsafe { MmapOptions::new().map_copy_read_only(file) }
            .map_err(|_| "resource mapping")?;
        validate_header(&mapping[..mapping.len().min(4096)])?;
        Ok(Self {
            mapping: ResourceStorage::Mapped(mapping),
            key,
        })
    }
    pub fn bytes(&self, offset: usize, len: usize) -> Option<&[u8]> {
        let bytes: &[u8] = match &self.mapping {
            ResourceStorage::Mapped(m) => m,
            ResourceStorage::Owned(b) => b,
            ResourceStorage::Native(_) => return None,
        };
        bytes.get(offset..offset.checked_add(len)?)
    }
    pub fn key(&self) -> &ResourceKey {
        &self.key
    }
    pub fn len(&self) -> usize {
        match &self.mapping {
            ResourceStorage::Mapped(m) => m.len(),
            ResourceStorage::Owned(b) => b.len(),
            ResourceStorage::Native(n) => n.bytes,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

static OPTIONAL_PUBLICATION: OnceLock<Mutex<()>> = OnceLock::new();

enum FlightState {
    Loading,
    Ready {
        weak: Weak<ResourceOwner>,
        cache: Option<Arc<ResourceOwner>>,
    },
    Failed(String),
}
struct Flight {
    state: Mutex<FlightState>,
    ready: Condvar,
}
#[derive(Default)]
struct RegistryState {
    entries: HashMap<ResourceKey, Arc<Flight>>,
    epoch: u64,
    optional_allowed: bool,
}
struct VerifiedInstall {
    stamp: [u64; 7],
    key: ResourceKey,
    owner: Weak<ResourceOwner>,
}
pub struct ResourceRegistry {
    // Separate from registry/trim locks. Only installation I/O waits for verification.
    manifest: Mutex<HashMap<(std::path::PathBuf, bool), VerifiedInstall>>,
    state: Mutex<RegistryState>,
    caches: Mutex<HashMap<CacheClass, BoundedCache>>,
}
impl Default for ResourceRegistry {
    fn default() -> Self {
        Self {
            manifest: Mutex::default(),
            state: Mutex::new(RegistryState {
                optional_allowed: true,
                ..Default::default()
            }),
            caches: Mutex::new(
                [
                    CacheClass::LmContext,
                    CacheClass::UserHotIndex,
                    CacheClass::CandidateSnapshot,
                    CacheClass::Glyph,
                ]
                .into_iter()
                .map(|c| (c, BoundedCache::new(c)))
                .collect(),
            ),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionalTicket {
    epoch: u64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemorySignal {
    VisibleIdle,
    Hidden,
    Background,
    Moderate,
    Critical,
    ExtensionStopping,
}
#[derive(Default, Debug, Serialize, PartialEq, Eq)]
pub struct TrimReport {
    /// File mapping bytes no longer held by any owner; NOT measured RSS/PSS.
    pub unmapped_bytes: usize,
    pub cache_freed_bytes: usize,
    pub deferred_bytes: usize,
    /// Native Rime retirement is acknowledged on its serialized domain. Never count a requested
    /// retirement as unmapped bytes (and never equate mapped file sizes with RSS/PSS).
    pub native_retirement_bytes: usize,
    /// Loaders still own their transient allocations; byte budget belongs to their host job.
    pub in_flight_loads: usize,
    pub invalidated_epoch: u64,
}
impl ResourceRegistry {
    /// Key/model/editor activity cancels prior optional publication WITHOUT lifting pressure or
    /// growing caches. Host resets its idle clock separately before requesting another ticket.
    pub fn invalidate_optional(&self) -> u64 {
        let mut s = self.state.lock();
        s.epoch = s.epoch.checked_add(1).expect("resource epoch exhausted");
        s.epoch
    }
    pub fn cache_insert(&self, class: CacheClass, key: u64, value: Vec<u8>) -> bool {
        self.caches
            .lock()
            .get_mut(&class)
            .expect("fixed cache classes")
            .insert(key, value)
    }
    pub fn cache_get(&self, class: CacheClass, key: u64) -> Option<Vec<u8>> {
        self.caches.lock().get(&class)?.get(key).map(<[u8]>::to_vec)
    }
    /// Call only after core-ready + first LOCAL snapshot, at least 200 ms since last key,
    /// no capture startup, and budget admission. Execute actual loading on the host's single I/O
    /// worker, never UI/Rime. Revalidate the ticket at publication even for uncancellable loaders.
    pub fn optional_ticket(
        &self,
        first_local_snapshot: bool,
        idle_ms: u64,
        capture_starting: bool,
        budget_admitted: bool,
    ) -> Option<OptionalTicket> {
        let s = self.state.lock();
        (s.optional_allowed
            && first_local_snapshot
            && idle_ms >= 200
            && !capture_starting
            && budget_admitted)
            .then_some(OptionalTicket { epoch: s.epoch })
    }
    pub fn load(
        &self,
        key: ResourceKey,
        optional: Option<OptionalTicket>,
        loader: impl FnOnce() -> Result<ResourceOwner, String>,
    ) -> Result<Arc<ResourceOwner>, String> {
        let (flight, epoch, leader) = {
            let mut s = self.state.lock();
            if optional.is_some_and(|t| t.epoch != s.epoch || !s.optional_allowed) {
                return Err("stale optional load".into());
            }
            // Bound metadata too. Failed loads are shared until explicit pressure eviction.
            s.entries.retain(|_, f| match &*f.state.lock() {
                FlightState::Ready { weak, cache } => cache.is_some() || weak.strong_count() > 0,
                _ => true,
            });
            if s.entries.len() >= 128 && !s.entries.contains_key(&key) {
                return Err("resource registry full".into());
            }
            let leader = !s.entries.contains_key(&key);
            let f = s
                .entries
                .entry(key.clone())
                .or_insert_with(|| {
                    Arc::new(Flight {
                        state: Mutex::new(FlightState::Loading),
                        ready: Condvar::new(),
                    })
                })
                .clone();
            (f, s.epoch, leader)
        };
        let mut state = flight.state.lock();
        if !leader {
            loop {
                match &*state {
                    FlightState::Loading => flight.ready.wait(&mut state),
                    FlightState::Failed(e) => return Err(e.clone()),
                    FlightState::Ready { weak, .. } => {
                        if let Some(owner) = weak.upgrade() {
                            drop(state);
                            let s = self.state.lock();
                            if optional.is_some_and(|t| t.epoch != s.epoch || !s.optional_allowed) {
                                return Err("stale optional load".into());
                            }
                            return Ok(owner);
                        }
                        return Err("resource expired; request again".into());
                    }
                }
            }
        }
        drop(state);
        // No registry/flight lock across I/O/parser. Panic must not strand waiters forever.
        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader))
            .map_err(|_| "resource loader panicked".to_string())
            .and_then(|r| r)
            .and_then(|owner| {
                if owner.key == key {
                    Ok(Arc::new(owner))
                } else {
                    Err("resource key mismatch".into())
                }
            });
        let mut s = self.state.lock();
        let loaded = if optional.is_some_and(|t| t.epoch != s.epoch || !s.optional_allowed) {
            // Retire only after I/O completes: old waiters are notified below, while a
            // fresh epoch can retry without overlapping the old loader.
            s.entries.remove(&key);
            Err("stale optional load".into())
        } else {
            loaded
        };
        let mut state = flight.state.lock();
        *state = match &loaded {
            Ok(owner) => FlightState::Ready {
                weak: Arc::downgrade(owner),
                cache: (epoch == s.epoch).then(|| owner.clone()),
            },
            Err(e) => FlightState::Failed(e.clone()),
        };
        flight.ready.notify_all();
        loaded
    }
    pub(crate) fn publish_optional<T>(
        &self,
        ticket: OptionalTicket,
        publish: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let _publication = OPTIONAL_PUBLICATION.get_or_init(Default::default).lock();
        let state = self.state.lock();
        if ticket.epoch != state.epoch || !state.optional_allowed {
            return Err("stale optional load".into());
        }
        publish()
    }

    pub fn trim(&self, signal: MemorySignal) -> TrimReport {
        let _publication = OPTIONAL_PUBLICATION.get_or_init(Default::default).lock();
        let mut s = self.state.lock();
        let mut lm = crate::ime_compact_lm::active_guard();
        let mut bundle = crate::ime_compact_lm::active_bundle_guard();
        if signal != MemorySignal::VisibleIdle {
            *lm = None;
            *bundle = None;
        }
        s.epoch = s.epoch.checked_add(1).expect("resource epoch exhausted");
        s.optional_allowed = signal == MemorySignal::VisibleIdle;
        let mut report = TrimReport {
            invalidated_epoch: s.epoch,
            ..Default::default()
        };
        report.cache_freed_bytes = self
            .caches
            .lock()
            .values_mut()
            .map(|c| c.trim(signal))
            .sum();
        if signal == MemorySignal::VisibleIdle {
            return report;
        }
        for flight in s.entries.values() {
            let mut state = flight.state.lock();
            if matches!(*state, FlightState::Loading) {
                report.in_flight_loads += 1;
            }
            if let FlightState::Ready { cache, weak } = &mut *state {
                // Hidden/Moderate evict optional models first, preserve basic dictionary cache.
                let optional = weak.upgrade().is_some_and(|o| {
                    o.key.kind != "dictionary" || matches!(o.mapping, ResourceStorage::Owned(_))
                });
                if !optional && matches!(signal, MemorySignal::Hidden | MemorySignal::Moderate) {
                    continue;
                }
                if let Some(owner) = cache.take() {
                    if Arc::strong_count(&owner) == 1 {
                        match owner.mapping {
                            ResourceStorage::Mapped(_) => report.unmapped_bytes += owner.len(),
                            ResourceStorage::Owned(_) => report.cache_freed_bytes += owner.len(),
                            ResourceStorage::Native(_) => {
                                report.native_retirement_bytes += owner.len()
                            }
                        }
                    } else {
                        report.deferred_bytes += owner.len();
                    }
                } else if let Some(owner) = weak.upgrade() {
                    report.deferred_bytes += owner.len();
                }
            }
        }
        // Never remove a Loading entry: that would allow a second concurrent loader after trim.
        s.entries.retain(|_, f| match &*f.state.lock() {
            FlightState::Loading => true,
            FlightState::Ready { weak, cache } => cache.is_some() || weak.strong_count() > 0,
            FlightState::Failed(_) => false,
        });
        report
    }
}
/// Portable installed assets use the host filesystem contract (which need not expose an fd).
/// Retain verified immutable bytes in the same Registry as native mappings, without bypassing
/// the host sandbox or relying on an installer never mutating an inode. Content identity, not
/// path/mtime, separates generations. Run on the resource worker, never the editor queue.
pub fn installed_lexicon(path: &std::path::Path) -> Result<Arc<ResourceOwner>, String> {
    installed_asset(path, None, false)
}
fn installed_asset(
    path: &std::path::Path,
    ticket: Option<OptionalTicket>,
    model: bool,
) -> Result<Arc<ResourceOwner>, String> {
    installed_asset_in(shared_registry(), path, ticket, model)
}
fn installed_asset_in(
    registry: &ResourceRegistry,
    path: &std::path::Path,
    ticket: Option<OptionalTicket>,
    model: bool,
) -> Result<Arc<ResourceOwner>, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut manifest = registry.manifest.lock();
    let install = (path.to_owned(), model);
    let mut file = crate::fs_ops::open_file(path).map_err(|_| "asset open")?;
    let stamp = file.installation_stamp();
    if let Some(verified) = manifest
        .get(&install)
        .filter(|v| Some(v.stamp) == stamp && v.key.format_version == 1)
    {
        if let Some(owner) = verified.owner.upgrade() {
            let state = registry.state.lock();
            if ticket.is_some_and(|t| t.epoch != state.epoch || !state.optional_allowed) {
                return Err("stale optional load".into());
            }
            return Ok(owner);
        }
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "asset read")?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("asset size".into());
    }
    if model {
        crate::ime_reranker::rank32::Model::load(&bytes).map_err(|_| "model format")?;
    } else {
        std::str::from_utf8(&bytes).map_err(|_| "asset utf8")?;
    }
    let digest = Sha256::digest(&bytes);
    let key = ResourceKey {
        kind: if model { "rank32" } else { "dictionary" }.into(),
        locale: path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("asset name")?
            .into(),
        content_hash: hex::encode(digest),
        format_version: 1,
    };
    if file.installation_stamp() != stamp {
        return Err("asset changed during verification".into());
    }
    let owner = registry.load(key.clone(), ticket, || {
        Ok(ResourceOwner {
            mapping: ResourceStorage::Owned(bytes.into_boxed_slice()),
            key,
        })
    })?;
    if let Some(stamp) = stamp {
        if manifest.len() >= 128 {
            manifest.clear();
        }
        manifest.insert(
            install,
            VerifiedInstall {
                stamp,
                key: owner.key().clone(),
                owner: Arc::downgrade(&owner),
            },
        );
    }
    Ok(owner)
}

/// Native Rime's public C API cannot accept a Rust mmap. Instead retain the REAL native
/// generation in this Registry. Native sessions must hold an acquired Arc lease until destroyed;
/// a pressure eviction then retires only idle generations, without a second mapping/copy.
/// `generation` is a process-unique installation/deployment epoch, NOT a semantic schema ID or
/// a content hash. Any deploy/reinitialize must mint a new epoch, even for the same filenames.
pub fn native_rime_generation(
    registry: &ResourceRegistry,
    generation: u64,
    mapped_file_bytes: usize,
    retire: extern "C" fn(u64),
) -> Result<Arc<ResourceOwner>, String> {
    if generation == 0 || mapped_file_bytes == 0 {
        return Err("invalid native Rime generation".into());
    }
    let key = ResourceKey {
        kind: "rime_main_resources".into(),
        locale: "native".into(),
        content_hash: format!("native-deployment-epoch:{generation}"),
        format_version: 1,
    };
    // A deployment supersedes idle native cache references, but never live session leases.
    // Do not remove Loading entries: concurrent callers must still join their flight.
    {
        let mut state = registry.state.lock();
        state.entries.retain(|old_key, flight| {
            if old_key.kind != key.kind
                || old_key
                    .content_hash
                    .strip_prefix("native-deployment-epoch:")
                    .and_then(|epoch| epoch.parse::<u64>().ok())
                    .is_none_or(|epoch| epoch >= generation)
            {
                return true;
            }
            match &mut *flight.state.lock() {
                FlightState::Ready { weak, cache } => {
                    cache.take();
                    weak.strong_count() > 0
                }
                FlightState::Loading => true,
                FlightState::Failed(_) => false,
            }
        });
    }
    registry.load(key.clone(), None, || {
        Ok(ResourceOwner {
            mapping: ResourceStorage::Native(NativeRimeOwner {
                generation,
                bytes: mapped_file_bytes,
                retire,
            }),
            key,
        })
    })
}

/// ABI helpers used by both mobile Rust hosts. An opaque token is exactly one strong Arc.
/// Native code must never dereference it and must release it exactly once after session destroy.
pub fn acquire_native_rime(
    generation: u64,
    bytes: usize,
    retire: extern "C" fn(u64),
) -> *const ResourceOwner {
    native_rime_generation(shared_registry(), generation, bytes, retire)
        .map(Arc::into_raw)
        .unwrap_or(std::ptr::null())
}
/// # Safety
/// `token` must be an unreleased token returned by acquire_native_rime, from this Rust host.
pub unsafe fn release_native_rime(token: *const ResourceOwner) {
    if !token.is_null() {
        drop(unsafe { Arc::from_raw(token) });
    }
}

/// Observation only: do not create/load resources just to answer capabilities.
pub fn active_native_generation() -> Option<u64> {
    let registry = shared_registry();
    let state = registry.state.lock();
    state
        .entries
        .iter()
        .filter_map(|(key, flight)| {
            if key.kind != "rime_main_resources" {
                return None;
            }
            let live = match &*flight.state.lock() {
                FlightState::Ready { weak, .. } => weak.strong_count() > 0,
                _ => false,
            };
            live.then(|| {
                key.content_hash
                    .strip_prefix("native-deployment-epoch:")?
                    .parse()
                    .ok()
            })
            .flatten()
        })
        .max()
}
pub fn shared_registry() -> &'static ResourceRegistry {
    static REGISTRY: OnceLock<ResourceRegistry> = OnceLock::new();
    REGISTRY.get_or_init(ResourceRegistry::default)
}
/// Shared JNI / N-API contract: explicit symbolic lifecycle signals, not assumed Android numeric
/// trim ordering. Hidden does NOT stop authorized recording. Background releases cache refs only.
pub fn memory_signal_json(signal: &str) -> String {
    if signal.len() > 64 {
        return "{\"ok\":false,\"error\":\"invalid_memory_signal\"}".into();
    }
    match serde_json::from_str::<MemorySignal>(signal) {
        Ok(signal) => {
            serde_json::json!({"ok": true, "report": shared_registry().trim(signal)}).to_string()
        }
        Err(_) => "{\"ok\":false,\"error\":\"invalid_memory_signal\"}".into(),
    }
}
#[cfg(test)]
mod tests;
