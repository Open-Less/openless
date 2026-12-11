//! Immutable mapped-resource ownership and single-flight cache. Hosts open installed files on
//! their I/O worker. Never truncate/overwrite a mapped inode: install by atomic rename instead.
//! Trim drops CACHE references only; jobs and borrowed native views must retain their Arc owner.
mod cache;
pub use cache::{BoundedCache, CacheClass};
use memmap2::{Mmap, MmapOptions};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    sync::{Arc, OnceLock, Weak},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResourceKey {
    pub kind: String,
    pub locale: String,
    pub content_hash: String,
    pub format_version: u32,
}
enum ResourceStorage {
    Mapped(Mmap),
    Owned(Box<[u8]>),
}
pub struct ResourceOwner {
    mapping: ResourceStorage,
    key: ResourceKey,
}
impl ResourceOwner {
    /// # Safety
    /// Host guarantees a trusted, fully validated installation, immutable backing inode for the
    /// entire owner lifetime (including external processes), and a file opened read-only.
    /// New/untrusted packages require full hash/format validation BEFORE this method.
    /// Mapping is read-only/private, offset zero (OS page size independent), with no populate/lock.
    pub unsafe fn map_installed(
        file: &File,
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
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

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
pub struct ResourceRegistry {
    state: Mutex<RegistryState>,
    caches: Mutex<HashMap<CacheClass, BoundedCache>>,
}
impl Default for ResourceRegistry {
    fn default() -> Self {
        Self {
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
        while !leader {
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
    pub fn trim(&self, signal: MemorySignal) -> TrimReport {
        let mut s = self.state.lock();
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
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = crate::fs_ops::open_file(path).map_err(|_| "asset open")?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "asset read")?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("asset size".into());
    }
    std::str::from_utf8(&bytes).map_err(|_| "asset utf8")?;
    let digest = Sha256::digest(&bytes);
    let key = ResourceKey {
        kind: "dictionary".into(),
        locale: path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("asset name")?
            .into(),
        content_hash: hex::encode(digest),
        format_version: 1,
    };
    shared_registry().load(key.clone(), None, || {
        Ok(ResourceOwner {
            mapping: ResourceStorage::Owned(bytes.into_boxed_slice()),
            key,
        })
    })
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
