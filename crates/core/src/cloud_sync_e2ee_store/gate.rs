//! Shared write barrier and durable logical generation. Guards hold no mutex across await.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::cloud_sync_e2ee_documents::{DocumentError, DocumentResult, SyncScope};
use openless_sync_client::types::Revision;

static GATES: OnceLock<Mutex<BTreeMap<PathBuf, Weak<SyncWriteGate>>>> = OnceLock::new();

/// Host entry point before constructing any repository. Reuses the registered Arc exactly.
pub fn open_for_data_dir(data_dir: &Path) -> DocumentResult<Arc<SyncWriteGate>> {
    crate::fs_ops::create_dir_all(data_dir.join("encrypted-sync"))
        .map_err(|_| DocumentError::JournalUnavailable)?;
    let root = crate::fs_ops::canonicalize(data_dir)
        .map_err(|_| DocumentError::JournalUnavailable)?;
    let mut registry = GATES
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map_err(|_| DocumentError::RecoveryRequired)?;
    if let Some(gate) = registry.get(&root).and_then(Weak::upgrade) {
        return Ok(gate);
    }
    let gate = SyncWriteGate::open(root.join("encrypted-sync/generation.json"))?;
    registry.insert(root, Arc::downgrade(&gate));
    Ok(gate)
}

fn absolute_normalized(path: &Path) -> DocumentResult<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| DocumentError::JournalUnavailable)?
            .join(path)
    };
    let mut output = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !output.pop() {
                    return Err(DocumentError::InvalidDocument);
                }
            }
            value => output.push(value.as_os_str()),
        }
    }
    Ok(output)
}

/// Resolve the nearest existing ancestor, retaining every not-yet-created descendant.
fn resolved_path(path: &Path) -> DocumentResult<PathBuf> {
    let mut ancestor = path.to_path_buf();
    let mut suffix = Vec::new();
    loop {
        match crate::fs_ops::canonicalize(&ancestor) {
            Ok(mut resolved) => {
                for part in suffix.iter().rev() {
                    resolved.push(part);
                }
                return absolute_normalized(&resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if crate::fs_ops::symlink_metadata(&ancestor)
                    .is_ok_and(|metadata| metadata.file_type().is_symlink())
                {
                    return Err(DocumentError::InvalidDocument);
                }
                suffix.push(
                    ancestor
                        .file_name()
                        .ok_or(DocumentError::InvalidDocument)?
                        .to_os_string(),
                );
                if !ancestor.pop() {
                    return Err(DocumentError::InvalidDocument);
                }
            }
            Err(_) => return Err(DocumentError::JournalUnavailable),
        }
    }
}

pub(crate) fn gate_for_path(path: &Path) -> DocumentResult<Option<Arc<SyncWriteGate>>> {
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| DocumentError::JournalUnavailable)?
            .join(path)
    };
    let lexical = absolute_normalized(&absolute)?;
    let parent = absolute.parent().map(resolved_path).transpose()?;
    let final_is_symlink = crate::fs_ops::symlink_metadata(&absolute)
        .is_ok_and(|metadata| metadata.file_type().is_symlink());
    let resolved = resolved_path(&absolute)?;
    let ancestors: Vec<_> = absolute
        .ancestors()
        .filter_map(|ancestor| crate::fs_ops::canonicalize(ancestor).ok())
        .collect();
    let registry = GATES
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .map_err(|_| DocumentError::RecoveryRequired)?;
    if final_is_symlink
        && parent
            .as_ref()
            .is_some_and(|parent| registry.keys().any(|root| parent.starts_with(root)))
    {
        return Err(DocumentError::InvalidDocument);
    }
    let lexical_root = registry
        .keys()
        .filter(|root| lexical.starts_with(root))
        .max_by_key(|root| root.components().count());
    if lexical_root.is_some_and(|root| !resolved.starts_with(root)) {
        return Err(DocumentError::InvalidDocument);
    }
    for ancestor in &ancestors {
        if registry
            .keys()
            .any(|root| ancestor.starts_with(root) && !resolved.starts_with(root))
        {
            return Err(DocumentError::InvalidDocument);
        }
    }
    let found = registry
        .iter()
        .filter(|(root, _)| resolved.starts_with(root))
        .max_by_key(|(root, _)| root.components().count());
    match found {
        Some((_, weak)) => weak
            .upgrade()
            .map(Some)
            .ok_or(DocumentError::RecoveryRequired),
        None => Ok(None),
    }
}

pub fn recovery_pending_for_path(path: &Path) -> bool {
    match gate_for_path(path) {
        Ok(Some(gate)) => gate.pending_restore_active(),
        Ok(None) => false,
        Err(_) => true,
    }
}

struct Observation {
    gate: Arc<SyncWriteGate>,
    wrote: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
}
thread_local! { static OBSERVATIONS: RefCell<Vec<Observation>> = const { RefCell::new(Vec::new()) }; }
struct ObservationGuard;
impl Drop for ObservationGuard {
    fn drop(&mut self) {
        OBSERVATIONS.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

fn backend_error(error: DocumentError) -> crate::BackendError {
    crate::BackendError::new(
        if error == DocumentError::SourceChanged {
            crate::BackendErrorCode::Busy
        } else {
            crate::BackendErrorCode::InvalidState
        },
        error.to_string(),
    )
}

pub(crate) fn with_registered_mutation<T>(
    path: &Path,
    origin: ChangeOrigin,
    operation: impl FnOnce() -> Result<T, crate::BackendError>,
) -> Result<T, crate::BackendError> {
    with_registered_mutation_deciding(path, || operation().map(|value| (value, origin)))
}

pub(crate) fn with_registered_mutation_deciding<T>(
    path: &Path,
    operation: impl FnOnce() -> Result<(T, ChangeOrigin), crate::BackendError>,
) -> Result<T, crate::BackendError> {
    let Some(gate) = gate_for_path(path).map_err(backend_error)? else {
        return operation().map(|(value, _)| value);
    };
    let permit = gate.begin_mutation().map_err(backend_error)?;
    let wrote = Arc::new(AtomicBool::new(false));
    let dirty = Arc::new(AtomicBool::new(false));
    OBSERVATIONS.with(|stack| {
        stack.borrow_mut().push(Observation {
            gate,
            wrote: Arc::clone(&wrote),
            dirty: Arc::clone(&dirty),
        })
    });
    let observation = ObservationGuard;
    let result = operation();
    drop(observation);
    match result {
        Ok((value, origin)) => {
            if dirty.load(Ordering::Acquire) {
                permit.commit(origin).map_err(backend_error)?;
            } else {
                permit.abort_unmodified().map_err(backend_error)?;
            }
            Ok(value)
        }
        Err(error) => {
            if !wrote.load(Ordering::Acquire)
                && error.code != crate::BackendErrorCode::OutcomeUnknown
            {
                permit.abort_unmodified().map_err(backend_error)?;
            }
            Err(error)
        }
    }
}

pub(crate) fn with_optional_mutation<T>(
    path: Option<&Path>,
    origin: ChangeOrigin,
    operation: impl FnOnce() -> Result<T, crate::BackendError>,
) -> Result<T, crate::BackendError> {
    match path {
        Some(path) => with_registered_mutation(path, origin, operation),
        None => operation(),
    }
}

fn tracked_file(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(
            "preferences.json"
                | "history.json"
                | "activity.json"
                | "dictionary.json"
                | "correction-rules.json"
                | "style-packs.json"
                | "vocab-presets.json"
        )
    )
}

pub(crate) fn begin_unobserved_atomic(
    path: &Path,
) -> Result<Option<MutationPermit>, crate::BackendError> {
    if !tracked_file(path) {
        return Ok(None);
    }
    let Some(gate) = gate_for_path(path).map_err(backend_error)? else {
        return Ok(None);
    };
    let observed = OBSERVATIONS.with(|stack| {
        stack
            .borrow()
            .iter()
            .any(|entry| Arc::ptr_eq(&entry.gate, &gate))
    });
    if observed {
        return Ok(None);
    }
    // The persistence fallback advances generation as User without an explicit origin.
    let mut permit = gate.begin_mutation().map_err(backend_error)?;
    permit.implicit_write = true;
    Ok(Some(permit))
}

pub(crate) fn note_successful_write(path: &Path) {
    if !tracked_file(path) {
        return;
    }
    if let Ok(Some(gate)) = gate_for_path(path) {
        OBSERVATIONS.with(|stack| {
            let stack = stack.borrow();
            let matching: Vec<_> = stack
                .iter()
                .filter(|entry| Arc::ptr_eq(&entry.gate, &gate))
                .collect();
            for entry in &matching {
                entry.wrote.store(true, Ordering::Release);
            }
            if let Some(owner) = matching.last() {
                owner.dirty.store(true, Ordering::Release);
            }
        });
    }
}

pub(crate) fn require_exclusive(
    path: &Path,
    permit: &ExclusivePermit,
) -> Result<(), crate::BackendError> {
    let gate = gate_for_path(path)
        .map_err(backend_error)?
        .ok_or_else(|| backend_error(DocumentError::Unsupported))?;
    if !permit.belongs_to(&gate) {
        return Err(backend_error(DocumentError::InvalidDocument));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeOrigin {
    User,
    Restore,
    Recovery,
    LocalOnly,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncChange {
    pub generation: Revision,
    pub origin: ChangeOrigin,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GateRestoreReceipt {
    pub operation_id: String,
    pub scope_id: String,
    pub scope: SyncScope,
    pub generation: Revision,
    pub committed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuarantinedRecoveryMarker {
    pub quarantine_id: String,
    pub reason: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_scope_id: Option<String>,
    #[serde(default)]
    pub preserved_journal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRestoreInfo {
    pub operation_id: String,
    pub scope_id: String,
    pub scope: SyncScope,
    pub journal_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateRecoveryState {
    Clean,
    SyncMetadataDirty {
        metadata_fault: bool,
        identity_fault: bool,
        io_fault: bool,
        incomplete_mutations: usize,
    },
    PendingRestore(PendingRestoreInfo),
    Quarantined(QuarantinedRecoveryMarker),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PendingRestore {
    operation_id: String,
    scope_id: String,
    scope: SyncScope,
    journal_ready: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PersistedState {
    schema_version: u32,
    generation: Revision,
    incomplete_mutations: BTreeSet<String>,
    pending_restore: Option<PendingRestore>,
    completed_restores: BTreeMap<String, GateRestoreReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quarantined_recovery: Option<QuarantinedRecoveryMarker>,
}

struct State {
    stored: PersistedState,
    active_tracked: BTreeSet<String>,
    active_degraded: BTreeSet<String>,
    exclusive: bool,
    exclusive_lease: Weak<ExclusiveLease>,
    io_fault: bool,
    degraded_writes_occurred: bool,
    metadata_fault: bool,
    metadata_fault_has_journal: bool,
    identity_fault: bool,
    epoch: u64,
    pending_change: Option<ChangeOrigin>,
    // Process-local evidence only. A reopened generation has no known commit time.
    user_commit: Option<(Revision, i64)>,
}

pub struct SyncWriteGate {
    path: PathBuf,
    state: Mutex<State>,
    changes: watch::Sender<SyncChange>,
    /// Sync recovery fence: true whenever cloud sync cannot trust generation / must recover.
    runtime_blocked: AtomicBool,
    /// Atomic restore fence: true only while an exclusive restore is running OR an unresolved
    /// non-quarantined pending restore (or metadata fault alongside a live restore journal) exists.
    restore_fenced: AtomicBool,
    /// Unresolved pending restore on disk (inhibits constructor salvage/migration of originals).
    pending_restore_flag: AtomicBool,
}

fn contains_existing_sync_state(directory: &Path) -> DocumentResult<bool> {
    for root in [
        directory.to_path_buf(),
        directory.with_file_name(crate::cloud_sync_e2ee::LIMITED_LOCAL_ROOT),
    ] {
        match crate::fs_ops::read_dir(root) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.map_err(|_| DocumentError::JournalUnavailable)?;
                    if entry.file_name().to_str().is_none_or(is_owned_sync_entry) {
                        return Ok(true);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(DocumentError::JournalUnavailable),
        }
    }
    Ok(false)
}

fn directory_has_restore_journal(directory: &Path) -> bool {
    match crate::fs_ops::read_dir(directory) {
        Ok(entries) => entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("restore-") && name.ends_with(".bin"))
        }),
        Err(_) => false,
    }
}

fn default_persisted_state() -> PersistedState {
    PersistedState {
        schema_version: 1,
        generation: Revision::new(0),
        incomplete_mutations: BTreeSet::new(),
        pending_restore: None,
        completed_restores: BTreeMap::new(),
        quarantined_recovery: None,
    }
}

fn has_active_writers(state: &State) -> bool {
    !state.active_tracked.is_empty() || !state.active_degraded.is_empty()
}

fn sync_recovery_needed(state: &State) -> bool {
    state.io_fault
        || state.degraded_writes_occurred
        || state.metadata_fault
        || state.identity_fault
        || orphaned(state)
        || state.stored.pending_restore.is_some()
        || state.stored.quarantined_recovery.is_some()
}

fn pending_restore_on_disk(state: &State) -> bool {
    state.stored.pending_restore.is_some()
        || (state.metadata_fault && state.metadata_fault_has_journal)
}

fn restore_fence_needed(state: &State) -> bool {
    state.exclusive || pending_restore_on_disk(state)
}

impl SyncWriteGate {
    pub fn open(state_path: PathBuf) -> DocumentResult<Arc<Self>> {
        let initialized_path = state_path.with_extension("initialized");
        let directory = state_path
            .parent()
            .ok_or(DocumentError::JournalUnavailable)?;

        let mut io_fault = false;
        let mut metadata_fault = false;
        let mut metadata_fault_has_journal = false;

        let is_symlink = crate::fs_ops::symlink_metadata(&state_path)
            .is_ok_and(|metadata| metadata.file_type().is_symlink());

        let stored = if is_symlink {
            log::warn!("[e2ee-gate] generation state path is a symlink; opening fenced without touching disk");
            metadata_fault = true;
            io_fault = true;
            metadata_fault_has_journal = directory_has_restore_journal(directory);
            default_persisted_state()
        } else {
            match crate::fs_ops::read(&state_path) {
                Ok(bytes) => match decode(&bytes) {
                    Ok(parsed) => parsed,
                    Err(_) => {
                        log::warn!("[e2ee-gate] corrupt or unreadable generation state; opening fenced without overwriting");
                        metadata_fault = true;
                        io_fault = true;
                        metadata_fault_has_journal = directory_has_restore_journal(directory);
                        default_persisted_state()
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let existing = crate::fs_ops::exists(&initialized_path).unwrap_or(false)
                        || (directory.file_name().and_then(|name| name.to_str())
                            == Some("encrypted-sync")
                            && contains_existing_sync_state(directory).unwrap_or(true));
                    if existing {
                        log::warn!("[e2ee-gate] generation counter missing over existing sync state; opening fenced without resetting");
                        metadata_fault = true;
                        io_fault = true;
                        metadata_fault_has_journal = directory_has_restore_journal(directory);
                        default_persisted_state()
                    } else {
                        let initial = default_persisted_state();
                        let init_ok = crate::persistence::atomic_write(
                            &initialized_path,
                            b"openless-sync-generation-v1",
                        )
                        .is_ok();
                        let persist_ok = init_ok && persist(&state_path, &initial).is_ok();
                        if !persist_ok {
                            log::warn!("[e2ee-gate] failed to initialize generation state; opening fenced");
                            metadata_fault = true;
                            io_fault = true;
                            metadata_fault_has_journal = directory_has_restore_journal(directory);
                        }
                        initial
                    }
                }
                Err(_) => {
                    log::warn!("[e2ee-gate] cannot read generation state; opening fenced without overwriting");
                    metadata_fault = true;
                    io_fault = true;
                    metadata_fault_has_journal = directory_has_restore_journal(directory);
                    default_persisted_state()
                }
            }
        };

        if !metadata_fault
            && !crate::fs_ops::exists(&initialized_path).unwrap_or(false)
            && crate::persistence::atomic_write(&initialized_path, b"openless-sync-generation-v1")
                .is_err()
        {
            io_fault = true;
        }

        let (changes, _) = watch::channel(SyncChange {
            generation: stored.generation,
            origin: ChangeOrigin::Recovery,
        });
        let initial_state = State {
            stored,
            active_tracked: BTreeSet::new(),
            active_degraded: BTreeSet::new(),
            exclusive: false,
            exclusive_lease: Weak::new(),
            io_fault,
            degraded_writes_occurred: false,
            metadata_fault,
            metadata_fault_has_journal,
            identity_fault: false,
            epoch: 0,
            pending_change: None,
            user_commit: None,
        };
        let runtime_blocked = AtomicBool::new(sync_recovery_needed(&initial_state));
        let restore_fenced = AtomicBool::new(restore_fence_needed(&initial_state));
        let pending_restore_flag = AtomicBool::new(pending_restore_on_disk(&initial_state));
        Ok(Arc::new(Self {
            runtime_blocked,
            restore_fenced,
            pending_restore_flag,
            path: state_path,
            state: Mutex::new(initial_state),
            changes,
        }))
    }

    pub fn generation(&self) -> DocumentResult<Revision> {
        let state = self.lock()?;
        if sync_recovery_needed(&state) {
            return Err(DocumentError::RecoveryRequired);
        }
        Ok(state.stored.generation)
    }

    pub(super) fn user_commit_ms(&self, generation: Revision) -> Option<i64> {
        let state = self.lock().ok()?;
        if state.stored.generation != generation
            || has_active_writers(&state)
            || self.runtime_blocked.load(Ordering::Acquire)
        {
            return None;
        }
        let (committed, millis) = state.user_commit?;
        (committed == generation).then_some(millis)
    }

    /// Optimistic read token; no writes or restore may be in flight at either observation.
    pub fn coherent_generation(&self) -> DocumentResult<(Revision, u64)> {
        let state = self.lock()?;
        if sync_recovery_needed(&state) {
            return Err(DocumentError::RecoveryRequired);
        }
        if state.exclusive || has_active_writers(&state) {
            return Err(DocumentError::SourceChanged);
        }
        Ok((state.stored.generation, state.epoch))
    }

    pub fn subscribe(&self) -> watch::Receiver<SyncChange> {
        self.changes.subscribe()
    }

    /// Public metadata only; recovery visits these registered scopes, never scans user files.
    pub fn registered_recovery_scopes(&self) -> DocumentResult<Vec<SyncScope>> {
        let state = self.lock()?;
        let mut scopes = Vec::new();
        if let Some(pending) = &state.stored.pending_restore {
            scopes.push(pending.scope.clone());
        }
        for receipt in state.stored.completed_restores.values() {
            if !scopes.contains(&receipt.scope) {
                scopes.push(receipt.scope.clone());
            }
        }
        Ok(scopes)
    }

    /// True whenever cloud sync requires recovery/reconciliation before trusting local generation.
    pub fn recovery_required(&self) -> DocumentResult<bool> {
        Ok(self.runtime_blocked.load(Ordering::Acquire))
    }

    /// Lock-free check: true only while an atomic restore is running OR an unresolved,
    /// non-quarantined pending restore blocks runtime work.
    pub fn restore_fence_active(&self) -> bool {
        self.restore_fenced.load(Ordering::Acquire)
    }

    /// Lock-free check: true only while an unresolved pending restore exists on disk.
    pub fn pending_restore_active(&self) -> bool {
        self.pending_restore_flag.load(Ordering::Acquire)
    }

    pub fn recovery_state(&self) -> DocumentResult<GateRecoveryState> {
        let state = self.lock()?;
        if let Some(pending) = &state.stored.pending_restore {
            return Ok(GateRecoveryState::PendingRestore(PendingRestoreInfo {
                operation_id: pending.operation_id.clone(),
                scope_id: pending.scope_id.clone(),
                scope: pending.scope.clone(),
                journal_ready: pending.journal_ready,
            }));
        }
        if let Some(marker) = &state.stored.quarantined_recovery {
            return Ok(GateRecoveryState::Quarantined(marker.clone()));
        }
        if sync_recovery_needed(&state) {
            return Ok(GateRecoveryState::SyncMetadataDirty {
                metadata_fault: state.metadata_fault,
                identity_fault: state.identity_fault,
                io_fault: state.io_fault || state.degraded_writes_occurred,
                incomplete_mutations: state
                    .stored
                    .incomplete_mutations
                    .difference(&state.active_tracked)
                    .count(),
            });
        }
        Ok(GateRecoveryState::Clean)
    }

    pub fn pending_restore_info(&self) -> DocumentResult<Option<PendingRestoreInfo>> {
        let state = self.lock()?;
        Ok(state.stored.pending_restore.as_ref().map(|pending| {
            PendingRestoreInfo {
                operation_id: pending.operation_id.clone(),
                scope_id: pending.scope_id.clone(),
                scope: pending.scope.clone(),
                journal_ready: pending.journal_ready,
            }
        }))
    }

    pub(crate) fn is_metadata_faulted(&self) -> bool {
        self.state
            .lock()
            .map_or(true, |state| state.metadata_fault)
    }

    pub(crate) fn is_identity_faulted(&self) -> bool {
        self.state
            .lock()
            .map_or(true, |state| state.identity_fault)
    }

    pub(crate) fn mark_identity_fault(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.identity_fault = true;
            self.refresh_runtime_flag(&state);
        } else {
            self.runtime_blocked.store(true, Ordering::Release);
        }
    }

    fn refresh_runtime_flag(&self, state: &State) {
        self.runtime_blocked
            .store(sync_recovery_needed(state), Ordering::Release);
        self.restore_fenced
            .store(restore_fence_needed(state), Ordering::Release);
        self.pending_restore_flag
            .store(pending_restore_on_disk(state), Ordering::Release);
    }

    /// Acquire before reading data for a read-modify-write. Only commit after its save succeeds.
    ///
    /// - Strictly rejects overlapping exclusive atomic restores (`SourceChanged`).
    /// - Strictly protects unresolved pending restores (`RecoveryRequired`) so a later replay
    ///   cannot silently overwrite new edits or history.
    /// - Allows ordinary local edits when only sync metadata/cache is dirty, faulted, or
    ///   quarantined while keeping mutual exclusion active and preserving the sync fence.
    pub fn begin_mutation(self: &Arc<Self>) -> DocumentResult<MutationPermit> {
        let mut state = self.lock()?;
        if state.exclusive {
            return Err(DocumentError::SourceChanged);
        }
        if pending_restore_on_disk(&state) {
            return Err(DocumentError::RecoveryRequired);
        }
        let id = uuid::Uuid::new_v4().to_string();
        state.epoch = state
            .epoch
            .checked_add(1)
            .ok_or(DocumentError::RecoveryRequired)?;
        if sync_recovery_needed(&state) {
            state.active_degraded.insert(id.clone());
            self.refresh_runtime_flag(&state);
            return Ok(MutationPermit {
                gate: Arc::clone(self),
                id,
                degraded: true,
                implicit_write: false,
                finished: false,
            });
        }
        let mut next = state.stored.clone();
        next.incomplete_mutations.insert(id.clone());
        if self.save(&mut state, next).is_err() {
            // Transient sync generation write fault must not block local editing;
            // `save` has already fenced cloud sync via `io_fault`.
            state.active_degraded.insert(id.clone());
            self.refresh_runtime_flag(&state);
            return Ok(MutationPermit {
                gate: Arc::clone(self),
                id,
                degraded: true,
                implicit_write: false,
                finished: false,
            });
        }
        state.active_tracked.insert(id.clone());
        self.refresh_runtime_flag(&state);
        Ok(MutationPermit {
            gate: Arc::clone(self),
            id,
            degraded: false,
            implicit_write: false,
            finished: false,
        })
    }

    pub fn try_exclusive(self: &Arc<Self>) -> DocumentResult<ExclusivePermit> {
        let mut state = self.lock()?;
        if sync_recovery_needed(&state) {
            return Err(DocumentError::RecoveryRequired);
        }
        if state.exclusive || has_active_writers(&state) {
            return Err(DocumentError::SourceChanged);
        }
        state.epoch = state
            .epoch
            .checked_add(1)
            .ok_or(DocumentError::RecoveryRequired)?;
        state.exclusive = true;
        self.refresh_runtime_flag(&state);
        let lease = Arc::new(ExclusiveLease {
            gate: Arc::clone(self),
        });
        state.exclusive_lease = Arc::downgrade(&lease);
        Ok(ExclusivePermit { lease })
    }

    /// For startup journal recovery or a strict full-store reconciliation after an uncertain save.
    pub fn try_exclusive_recovery(self: &Arc<Self>) -> DocumentResult<ExclusivePermit> {
        let mut state = self.lock()?;
        if state.exclusive || has_active_writers(&state) {
            return Err(DocumentError::SourceChanged);
        }
        if state.metadata_fault || state.identity_fault {
            return Err(DocumentError::RecoveryRequired);
        }
        let stored = decode(
            &crate::fs_ops::read(&self.path).map_err(|_| DocumentError::JournalUnavailable)?,
        )?;
        state.stored = stored;
        state.epoch = state
            .epoch
            .checked_add(1)
            .ok_or(DocumentError::RecoveryRequired)?;
        state.exclusive = true;
        self.refresh_runtime_flag(&state);
        let lease = Arc::new(ExclusiveLease {
            gate: Arc::clone(self),
        });
        state.exclusive_lease = Arc::downgrade(&lease);
        Ok(ExclusivePermit { lease })
    }

    /// Exclusive recovery lease that may also run when `generation.json` or `device-id`
    /// is faulted so uncertain sync artifacts can be isolated into preserved quarantine.
    pub(crate) fn try_exclusive_for_quarantine(self: &Arc<Self>) -> DocumentResult<ExclusivePermit> {
        let mut state = self.lock()?;
        if state.exclusive || has_active_writers(&state) {
            return Err(DocumentError::SourceChanged);
        }
        state.epoch = state
            .epoch
            .checked_add(1)
            .ok_or(DocumentError::RecoveryRequired)?;
        state.exclusive = true;
        self.refresh_runtime_flag(&state);
        let lease = Arc::new(ExclusiveLease {
            gate: Arc::clone(self),
        });
        state.exclusive_lease = Arc::downgrade(&lease);
        Ok(ExclusivePermit { lease })
    }

    pub(crate) fn clone_exclusive_for_metadata(&self) -> DocumentResult<ExclusivePermit> {
        self.lock()?
            .exclusive_lease
            .upgrade()
            .map(|lease| ExclusivePermit { lease })
            .ok_or(DocumentError::SourceChanged)
    }

    fn lock(&self) -> DocumentResult<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| {
            self.runtime_blocked.store(true, Ordering::Release);
            self.restore_fenced.store(true, Ordering::Release);
            self.pending_restore_flag.store(true, Ordering::Release);
            DocumentError::RecoveryRequired
        })
    }

    fn save(&self, state: &mut State, next: PersistedState) -> DocumentResult<()> {
        if let Err(error) = persist(&self.path, &next) {
            state.io_fault = true;
            self.refresh_runtime_flag(state);
            return Err(error);
        }
        state.stored = next;
        Ok(())
    }

    fn publish(&self, generation: Revision, origin: ChangeOrigin) {
        if origin != ChangeOrigin::LocalOnly {
            self.changes.send_if_modified(|current| {
                if generation < current.generation
                    || *current == (SyncChange { generation, origin })
                {
                    return false;
                }
                *current = SyncChange { generation, origin };
                true
            });
        }
    }
}

fn orphaned(state: &State) -> bool {
    state.stored.incomplete_mutations != state.active_tracked
}

/// Return whether `name` is an OpenLess-managed entry under `encrypted-sync/`.
pub(crate) fn is_owned_sync_entry(name: &str) -> bool {
    matches!(
        name,
        "generation.json"
            | "generation.initialized"
            | "device-id"
            | "unlock-disabled"
            | "protected"
            | "local-migration-protected"
            | "cloud-v2"
            | "quarantine"
    ) || (name.starts_with("restore-") && name.ends_with(".bin"))
        || name.ends_with(".enc")
        || (name.starts_with('.') && name.ends_with(".tmp"))
        || name.contains(".tmp-")
}

/// True when `directory` holds any OpenLess-managed file directly or inside
/// owned nested subdirectories (such as `protected/cloud-v2/*.enc`); foreign
/// files and empty owned subdirectories are ignored, while symlinks or
/// non-UTF-8 names with owned paths fail closed.
pub(crate) fn contains_owned_sync_entry(directory: &Path) -> DocumentResult<bool> {
    contains_owned_sync_entry_depth(directory, 0)
}

fn contains_owned_sync_entry_depth(directory: &Path, depth: usize) -> DocumentResult<bool> {
    const MAX_OWNED_SCAN_DEPTH: usize = 4;
    for entry in crate::fs_ops::read_dir(directory).map_err(|_| DocumentError::JournalUnavailable)? {
        let entry = entry.map_err(|_| DocumentError::JournalUnavailable)?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            return Ok(true);
        };
        if !is_owned_sync_entry(name) {
            continue;
        }
        let path = entry.path();
        let metadata = crate::fs_ops::symlink_metadata(&path)
            .map_err(|_| DocumentError::JournalUnavailable)?;
        if metadata.file_type().is_symlink() {
            return Ok(true);
        }
        if metadata.is_dir() {
            if depth >= MAX_OWNED_SCAN_DEPTH {
                return Ok(true);
            }
            if contains_owned_sync_entry_depth(&path, depth + 1)? {
                return Ok(true);
            }
        } else {
            return Ok(true);
        }
    }
    Ok(false)
}

fn decode(bytes: &[u8]) -> DocumentResult<PersistedState> {
    if bytes.len() > 1024 * 1024 {
        return Err(DocumentError::JournalUnavailable);
    }
    let state: PersistedState =
        serde_json::from_slice(bytes).map_err(|_| DocumentError::JournalUnavailable)?;
    if state.schema_version != 1 {
        return Err(DocumentError::Unsupported);
    }
    Ok(state)
}

fn persist(path: &std::path::Path, state: &PersistedState) -> DocumentResult<()> {
    let bytes = serde_json::to_vec(state).map_err(|_| DocumentError::JournalUnavailable)?;
    if bytes.len() > 1024 * 1024 {
        return Err(DocumentError::JournalUnavailable);
    }
    crate::persistence::atomic_write(path, &bytes).map_err(|_| DocumentError::JournalUnavailable)
}

pub struct MutationPermit {
    gate: Arc<SyncWriteGate>,
    id: String,
    degraded: bool,
    implicit_write: bool,
    finished: bool,
}

impl MutationPermit {
    pub fn commit(mut self, origin: ChangeOrigin) -> DocumentResult<Revision> {
        let (generation, publish) = {
            let mut state = self.gate.lock()?;
            if self.degraded {
                state.active_degraded.remove(&self.id);
                if origin != ChangeOrigin::LocalOnly {
                    state.degraded_writes_occurred = true;
                }
                state.epoch = state.epoch.saturating_add(1);
                self.gate.refresh_runtime_flag(&state);
                self.finished = true;
                return Ok(state.stored.generation);
            }
            if !state.active_tracked.contains(&self.id) {
                return Err(DocumentError::RecoveryRequired);
            }
            if state.io_fault {
                state.active_tracked.remove(&self.id);
                if origin != ChangeOrigin::LocalOnly {
                    state.degraded_writes_occurred = true;
                }
                state.epoch = state.epoch.saturating_add(1);
                self.gate.refresh_runtime_flag(&state);
                self.finished = true;
                return Ok(state.stored.generation);
            }
            let mut next = state.stored.clone();
            if origin != ChangeOrigin::LocalOnly {
                next.generation = next
                    .generation
                    .checked_next()
                    .map_err(|_| DocumentError::RecoveryRequired)?;
            }
            next.incomplete_mutations.remove(&self.id);
            if self.gate.save(&mut state, next).is_err() {
                // Local repository already committed; keep sync fenced via io_fault +
                // orphaned incomplete_mutations instead of reporting a local save failure.
                state.active_tracked.remove(&self.id);
                if origin != ChangeOrigin::LocalOnly {
                    state.degraded_writes_occurred = true;
                }
                state.epoch = state.epoch.saturating_add(1);
                self.gate.refresh_runtime_flag(&state);
                self.finished = true;
                return Ok(state.stored.generation);
            }
            state.active_tracked.remove(&self.id);
            self.gate.refresh_runtime_flag(&state);
            if origin != ChangeOrigin::LocalOnly {
                // Multiple generation advances before writers drain cannot be attributed
                // to a single edit. An unmodified outer permit may still abort normally.
                state.user_commit = (origin == ChangeOrigin::User
                    && !self.implicit_write
                    && state.pending_change.is_none()
                    && !self.gate.runtime_blocked.load(Ordering::Acquire))
                .then(|| {
                    (
                        state.stored.generation,
                        crate::timestamps::epoch_millis(jiff::Timestamp::now()),
                    )
                });
                state.pending_change = Some(origin);
            }
            let publish = if !has_active_writers(&state) {
                state.pending_change.take()
            } else {
                None
            };
            self.finished = true;
            (state.stored.generation, publish)
        };
        if let Some(origin) = publish {
            self.gate.publish(generation, origin);
        }
        Ok(generation)
    }

    pub fn abort_unmodified(mut self) -> DocumentResult<()> {
        let (generation, publish) = {
            let mut state = self.gate.lock()?;
            if self.degraded {
                state.active_degraded.remove(&self.id);
                self.gate.refresh_runtime_flag(&state);
                self.finished = true;
                return Ok(());
            }
            let mut next = state.stored.clone();
            next.incomplete_mutations.remove(&self.id);
            if self.gate.save(&mut state, next).is_err() {
                state.active_tracked.remove(&self.id);
                self.gate.refresh_runtime_flag(&state);
                self.finished = true;
                return Ok(());
            }
            state.active_tracked.remove(&self.id);
            self.gate.refresh_runtime_flag(&state);
            let publish = if !has_active_writers(&state) {
                state.pending_change.take()
            } else {
                None
            };
            self.finished = true;
            (state.stored.generation, publish)
        };
        if let Some(origin) = publish {
            self.gate.publish(generation, origin);
        }
        Ok(())
    }
}

impl Drop for MutationPermit {
    fn drop(&mut self) {
        if !self.finished {
            if let Ok(mut state) = self.gate.state.lock() {
                if self.degraded {
                    state.active_degraded.remove(&self.id);
                } else {
                    state.active_tracked.remove(&self.id);
                }
                state.degraded_writes_occurred = true;
                state.io_fault = true;
                self.gate.refresh_runtime_flag(&state);
            }
        }
    }
}

#[derive(Clone)]
pub struct ExclusivePermit {
    lease: Arc<ExclusiveLease>,
}
struct ExclusiveLease {
    gate: Arc<SyncWriteGate>,
}

impl ExclusivePermit {
    pub fn belongs_to(&self, gate: &Arc<SyncWriteGate>) -> bool {
        Arc::ptr_eq(&self.lease.gate, gate)
    }

    pub fn generation(&self) -> DocumentResult<Revision> {
        Ok(self.lease.gate.lock()?.stored.generation)
    }

    pub fn pending_restore(&self) -> DocumentResult<bool> {
        Ok(self.lease.gate.lock()?.stored.pending_restore.is_some())
    }

    pub(crate) fn is_quarantined(&self) -> DocumentResult<bool> {
        Ok(self
            .lease
            .gate
            .lock()?
            .stored
            .quarantined_recovery
            .is_some())
    }

    /// Record an observed recovery epoch after all stores and credentials validate.
    /// Does NOT silently clear a `PendingRestore` or `Quarantined` fence.
    pub(crate) fn accept_reconciled_capture(&self) -> DocumentResult<Revision> {
        let generation = {
            let mut state = self.lease.gate.lock()?;
            if state.stored.pending_restore.is_some()
                || state.stored.quarantined_recovery.is_some()
                || state.metadata_fault
                || state.identity_fault
            {
                return Err(DocumentError::RecoveryRequired);
            }
            let needs_bump = !state.stored.incomplete_mutations.is_empty()
                || state.io_fault
                || state.degraded_writes_occurred;
            if !needs_bump {
                return Ok(state.stored.generation);
            }
            let mut next = state.stored.clone();
            next.generation = next
                .generation
                .checked_next()
                .map_err(|_| DocumentError::RecoveryRequired)?;
            next.incomplete_mutations.clear();
            self.lease.gate.save(&mut state, next)?;
            state.io_fault = false;
            state.degraded_writes_occurred = false;
            self.lease.gate.refresh_runtime_flag(&state);
            state.stored.generation
        };
        self.lease.gate.publish(generation, ChangeOrigin::Recovery);
        Ok(generation)
    }

    /// Persist a preserved quarantine marker after all uncertain artifacts have been
    /// copied/moved to `encrypted-sync/quarantine/<id>/`. Unblocks local runtime and editing
    /// while KEEPING the cloud sync fence (`recovery_required == true`) active.
    pub(crate) fn commit_quarantine(
        &self,
        marker: QuarantinedRecoveryMarker,
        clear_identity_fault: bool,
    ) -> DocumentResult<Revision> {
        let mut state = self.lease.gate.lock()?;
        let initialized_path = self.lease.gate.path.with_extension("initialized");
        crate::persistence::atomic_write(&initialized_path, b"openless-sync-generation-v1")
            .map_err(|_| DocumentError::JournalUnavailable)?;
        let base_generation = if state.metadata_fault {
            Revision::new(0)
        } else {
            state.stored.generation
        };
        let next_generation = base_generation
            .checked_next()
            .map_err(|_| DocumentError::RecoveryRequired)?;
        let next = PersistedState {
            schema_version: 1,
            generation: next_generation,
            incomplete_mutations: BTreeSet::new(),
            pending_restore: None,
            completed_restores: if state.metadata_fault {
                BTreeMap::new()
            } else {
                state.stored.completed_restores.clone()
            },
            quarantined_recovery: Some(marker),
        };
        self.lease.gate.save(&mut state, next)?;
        state.metadata_fault = false;
        state.metadata_fault_has_journal = false;
        if clear_identity_fault {
            state.identity_fault = false;
        }
        state.io_fault = false;
        state.degraded_writes_occurred = false;
        self.lease.gate.refresh_runtime_flag(&state);
        Ok(state.stored.generation)
    }

    /// Explicitly lift the quarantined sync fence after all local stores & credentials validate.
    pub(crate) fn accept_quarantined_reconciliation(
        &self,
        quarantine_id: &str,
    ) -> DocumentResult<Revision> {
        let generation = {
            let mut state = self.lease.gate.lock()?;
            if !state
                .stored
                .quarantined_recovery
                .as_ref()
                .is_some_and(|marker| marker.quarantine_id == quarantine_id)
            {
                return Err(DocumentError::StalePreview);
            }
            if state.stored.pending_restore.is_some()
                || state.metadata_fault
                || state.identity_fault
            {
                return Err(DocumentError::RecoveryRequired);
            }
            let mut next = state.stored.clone();
            next.generation = next
                .generation
                .checked_next()
                .map_err(|_| DocumentError::RecoveryRequired)?;
            next.incomplete_mutations.clear();
            next.quarantined_recovery = None;
            self.lease.gate.save(&mut state, next)?;
            state.io_fault = false;
            state.degraded_writes_occurred = false;
            self.lease.gate.refresh_runtime_flag(&state);
            state.stored.generation
        };
        self.lease.gate.publish(generation, ChangeOrigin::Recovery);
        Ok(generation)
    }

    pub fn mark_restore_pending(
        &self,
        operation_id: &str,
        scope_id: &str,
        scope: &SyncScope,
    ) -> DocumentResult<()> {
        let mut state = self.lease.gate.lock()?;
        if let Some(pending) = &state.stored.pending_restore {
            if pending.operation_id != operation_id
                || pending.scope_id != scope_id
                || &pending.scope != scope
            {
                return Err(DocumentError::RecoveryRequired);
            }
            return Ok(());
        }
        let mut next = state.stored.clone();
        next.pending_restore = Some(PendingRestore {
            operation_id: operation_id.into(),
            scope_id: scope_id.into(),
            scope: scope.clone(),
            journal_ready: false,
        });
        self.lease.gate.save(&mut state, next)?;
        self.lease.gate.refresh_runtime_flag(&state);
        Ok(())
    }

    pub fn mark_journal_ready(&self, operation_id: &str, scope_id: &str) -> DocumentResult<()> {
        let mut state = self.lease.gate.lock()?;
        let mut next = state.stored.clone();
        let pending = next
            .pending_restore
            .as_mut()
            .ok_or(DocumentError::RecoveryRequired)?;
        if pending.operation_id != operation_id || pending.scope_id != scope_id {
            return Err(DocumentError::RecoveryRequired);
        }
        pending.journal_ready = true;
        self.lease.gate.save(&mut state, next)?;
        self.lease.gate.refresh_runtime_flag(&state);
        Ok(())
    }

    pub fn recover_without_journal(&self, scope_id: &str) -> DocumentResult<()> {
        let operation = {
            let state = self.lease.gate.lock()?;
            let Some(pending) = &state.stored.pending_restore else {
                return Ok(());
            };
            if pending.scope_id != scope_id || pending.journal_ready {
                return Err(DocumentError::RecoveryRequired);
            }
            pending.operation_id.clone()
        };
        self.finish_restore(&operation, scope_id, false).map(|_| ())
    }

    pub fn completed_restore(
        &self,
        operation_id: &str,
        scope_id: &str,
    ) -> DocumentResult<Option<GateRestoreReceipt>> {
        Ok(self
            .lease
            .gate
            .lock()?
            .stored
            .completed_restores
            .get(scope_id)
            .filter(|receipt| receipt.operation_id == operation_id)
            .cloned())
    }

    pub(crate) fn forget_completed_scope_without_journal(
        &self,
        scope_id: &str,
    ) -> DocumentResult<()> {
        let mut state = self.lease.gate.lock()?;
        if state
            .stored
            .pending_restore
            .as_ref()
            .is_some_and(|pending| pending.scope_id == scope_id)
        {
            return Err(DocumentError::RecoveryRequired);
        }
        if state.stored.completed_restores.contains_key(scope_id) {
            let mut next = state.stored.clone();
            next.completed_restores.remove(scope_id);
            self.lease.gate.save(&mut state, next)?;
        }
        Ok(())
    }

    pub(crate) fn forget_completed_restore(
        &self,
        operation_id: &str,
        scope_id: &str,
    ) -> DocumentResult<()> {
        let mut state = self.lease.gate.lock()?;
        if state
            .stored
            .completed_restores
            .get(scope_id)
            .is_some_and(|receipt| receipt.operation_id == operation_id)
        {
            let mut next = state.stored.clone();
            next.completed_restores.remove(scope_id);
            self.lease.gate.save(&mut state, next)?;
        }
        Ok(())
    }

    pub fn finish_restore(
        &self,
        operation_id: &str,
        scope_id: &str,
        committed: bool,
    ) -> DocumentResult<GateRestoreReceipt> {
        if let Some(receipt) = self.completed_restore(operation_id, scope_id)? {
            if receipt.committed != committed {
                return Err(DocumentError::RecoveryRequired);
            }
            return Ok(receipt);
        }
        let receipt = {
            let mut state = self.lease.gate.lock()?;
            let pending = state
                .stored
                .pending_restore
                .as_ref()
                .ok_or(DocumentError::RecoveryRequired)?;
            if pending.operation_id != operation_id || pending.scope_id != scope_id {
                return Err(DocumentError::RecoveryRequired);
            }
            let scope = pending.scope.clone();
            let mut next = state.stored.clone();
            if committed {
                next.generation = next
                    .generation
                    .checked_next()
                    .map_err(|_| DocumentError::RecoveryRequired)?;
            }
            next.pending_restore = None;
            let receipt = GateRestoreReceipt {
                operation_id: operation_id.into(),
                scope_id: scope_id.into(),
                scope,
                generation: next.generation,
                committed,
            };
            next.completed_restores
                .insert(scope_id.to_string(), receipt.clone());
            self.lease.gate.save(&mut state, next)?;
            self.lease.gate.refresh_runtime_flag(&state);
            receipt
        };
        if committed {
            self.lease
                .gate
                .publish(receipt.generation, ChangeOrigin::Restore);
        }
        Ok(receipt)
    }
}

impl Drop for ExclusiveLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.gate.state.lock() {
            state.exclusive = false;
            match state.epoch.checked_add(1) {
                Some(next) => state.epoch = next,
                None => {
                    state.io_fault = true;
                }
            }
            self.gate.refresh_runtime_flag(&state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("sync-gate-fixture-{}", uuid::Uuid::new_v4()));
            crate::fs_ops::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = crate::fs_ops::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn user_commit_is_bound_to_one_generation_and_lost_on_reopen() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let path = temp.0.join("preferences.json");
        let mut previous = Revision::new(0);
        for bytes in [b"{}".as_slice(), b"{ }"] {
            let before = crate::timestamps::epoch_millis(jiff::Timestamp::now());
            with_registered_mutation(&path, ChangeOrigin::User, || {
                crate::persistence::atomic_write(&path, bytes)
            })
            .unwrap();
            let after = crate::timestamps::epoch_millis(jiff::Timestamp::now());
            let current = gate.generation().unwrap();
            assert_eq!(current, previous.checked_next().unwrap());
            assert_eq!(gate.user_commit_ms(previous), None);
            let time = gate.user_commit_ms(current).unwrap();
            assert!((before..=after).contains(&time));
            assert_eq!(gate.user_commit_ms(current), Some(time));
            previous = current;
        }
        drop(gate);
        let reopened = open_for_data_dir(&temp.0).unwrap();
        assert_eq!(reopened.generation().unwrap(), previous);
        assert_eq!(reopened.user_commit_ms(previous), None);
    }

    #[test]
    fn non_user_and_overlapping_generation_advances_have_no_user_time() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        crate::persistence::atomic_write(&temp.0.join("preferences.json"), b"{}").unwrap();
        assert_eq!(gate.generation().unwrap(), Revision::new(1));
        assert_eq!(gate.user_commit_ms(Revision::new(1)), None);
        for origin in [
            ChangeOrigin::LocalOnly,
            ChangeOrigin::Restore,
            ChangeOrigin::Recovery,
        ] {
            let generation = gate.begin_mutation().unwrap().commit(origin).unwrap();
            assert_eq!(gate.user_commit_ms(generation), None);
        }
        let first = gate.begin_mutation().unwrap();
        let second = gate.begin_mutation().unwrap();
        let one = first.commit(ChangeOrigin::User).unwrap();
        assert_eq!(gate.user_commit_ms(one), None);
        let two = second.commit(ChangeOrigin::User).unwrap();
        assert_eq!(gate.user_commit_ms(one), None);
        assert_eq!(gate.user_commit_ms(two), None);
    }

    #[test]
    fn nested_completion_flushes_only_after_last_abort_or_local_only_commit() {
        for local_only in [false, true] {
            let temp = Temp::new();
            let gate = open_for_data_dir(&temp.0).unwrap();
            let changes = gate.subscribe();
            let outer = gate.begin_mutation().unwrap();
            let inner = gate.begin_mutation().unwrap();
            inner.commit(ChangeOrigin::User).unwrap();
            assert!(!changes.has_changed().unwrap());
            if local_only {
                outer.commit(ChangeOrigin::LocalOnly).unwrap();
            } else {
                outer.abort_unmodified().unwrap();
            }
            assert!(changes.has_changed().unwrap());
            assert_eq!(changes.borrow().generation, gate.generation().unwrap());
        }
    }
    #[test]
    fn exclusive_clones_hold_barrier_and_rollback_changes_capture_epoch() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let before = gate.coherent_generation().unwrap();
        let first = gate.try_exclusive().unwrap();
        let last = first.clone();
        drop(first);
        assert!(gate.begin_mutation().is_err());
        drop(last);
        let after = gate.coherent_generation().unwrap();
        assert_eq!(before.0, after.0);
        assert_ne!(before.1, after.1);
    }
    #[test]
    fn delayed_old_notification_cannot_move_watch_backwards() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        gate.publish(Revision::new(2), ChangeOrigin::User);
        gate.publish(Revision::new(1), ChangeOrigin::User);
        assert_eq!(gate.subscribe().borrow().generation, Revision::new(2));
    }
    #[test]
    fn aliases_missing_descendants_and_escaping_symlinks_cannot_bypass_gate() {
        if !crate::fs_ops::test_adapter::supports_symlinks() { return; }
        let temp = Temp::new();
        let root = temp.0.join("data");
        crate::fs_ops::create_dir(&root).unwrap();
        let gate = open_for_data_dir(&root).unwrap();
        let alias = temp.0.join("alias");
        crate::fs_ops::test_adapter::symlink(&root, &alias).unwrap();
        let permit = gate.try_exclusive().unwrap();
        for path in [
            alias.join("preferences.json"),
            alias.join("missing/nested/preferences.json"),
        ] {
            assert!(with_registered_mutation(&path, ChangeOrigin::User, || {
                crate::persistence::atomic_write(&path, b"{}")
            })
            .is_err());
            assert!(!path.exists());
        }
        crate::fs_ops::test_adapter::symlink(temp.0.join("outside"), root.join("escape")).unwrap();
        assert!(gate_for_path(&root.join("escape/preferences.json")).is_err());
        drop(permit);
        assert_eq!(gate.generation().unwrap(), Revision::new(0));
    }
    #[test]
    fn unfinished_mutation_survives_reopen_and_only_reconciliation_clears_it() {
        let temp = Temp::new();
        let path = temp.0.join("state.json");
        let gate = SyncWriteGate::open(path.clone()).unwrap();
        drop(gate.begin_mutation().unwrap());
        drop(gate);
        let gate = SyncWriteGate::open(path).unwrap();
        assert!(gate.recovery_required().unwrap());
        let permit = gate.try_exclusive_recovery().unwrap();
        permit.accept_reconciled_capture().unwrap();
        drop(permit);
        assert_eq!(gate.generation().unwrap(), Revision::new(1));
        assert!(!gate.recovery_required().unwrap());
    }
    #[test]
    fn persist_rejects_unreadable_size_before_replacing_existing_state() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let path = temp.0.join("encrypted-sync/generation.json");
        let before = crate::fs_ops::read(&path).unwrap();
        let mut state = gate.lock().unwrap().stored.clone();
        state.incomplete_mutations.insert("x".repeat(1024 * 1024));
        assert!(persist(&path, &state).is_err());
        assert_eq!(crate::fs_ops::read(&path).unwrap(), before);
        assert!(decode(&before).is_ok());
    }
    #[test]
    fn lost_counter_never_resets_an_initialized_gate_or_existing_protected_state() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let path = temp.0.join("encrypted-sync/generation.json");
        gate.begin_mutation()
            .unwrap()
            .commit(ChangeOrigin::User)
            .unwrap();
        drop(gate);
        crate::fs_ops::remove_file(&path).unwrap();
        let reopened = SyncWriteGate::open(path.clone()).unwrap();
        assert!(!path.exists(), "lost counter must never recreate generation=0");
        assert!(reopened.recovery_required().unwrap());
        assert!(!reopened.restore_fence_active());
        assert_eq!(reopened.generation().unwrap_err(), DocumentError::RecoveryRequired);
        assert!(matches!(
            reopened.try_exclusive(),
            Err(DocumentError::RecoveryRequired)
        ));
        assert!(matches!(
            reopened.try_exclusive_recovery(),
            Err(DocumentError::RecoveryRequired)
        ));
        // Local edits still proceed while sync remains strictly fenced.
        reopened
            .begin_mutation()
            .unwrap()
            .commit(ChangeOrigin::User)
            .unwrap();
        assert!(!path.exists());
        assert!(reopened.recovery_required().unwrap());

        let other = Temp::new();
        crate::fs_ops::create_dir(other.0.join("encrypted-sync")).unwrap();
        crate::fs_ops::write(other.0.join("encrypted-sync/fixture.enc"), b"ciphertext").unwrap();
        let fenced = open_for_data_dir(&other.0).unwrap();
        assert!(!other.0.join("encrypted-sync/generation.json").exists());
        assert!(fenced.recovery_required().unwrap());
        assert_eq!(fenced.generation().unwrap_err(), DocumentError::RecoveryRequired);
        assert!(!fenced.restore_fence_active());
    }

    #[test]
    fn foreign_decoy_files_do_not_block_first_initialization() {
        let temp = Temp::new();
        let directory = temp.0.join("encrypted-sync");
        crate::fs_ops::create_dir(&directory).unwrap();
        for decoy in ["Ak9AD813Sq.docx", "!antsec baitfile description.txt"] {
            crate::fs_ops::write(directory.join(decoy), b"decoy").unwrap();
        }
        assert!(open_for_data_dir(&temp.0).is_ok());
        assert!(directory.join("generation.json").is_file());
        for name in [
            "generation.json",
            "device-id",
            "protected",
            "cloud-v2",
            "x.enc",
            "restore-a.bin",
        ] {
            assert!(is_owned_sync_entry(name), "{name}");
        }
        for name in ["Ak9AD813Sq.pdf", "desktop.ini", "notes.txt"] {
            assert!(!is_owned_sync_entry(name), "{name}");
        }
    }

    #[test]
    fn v2_cloud_cache_is_recognized_as_owned_sync_entry_without_false_positives() {
        let temp = Temp::new();
        let sync_dir = temp.0.join("encrypted-sync");
        let cloud_v2 = sync_dir.join("protected/cloud-v2");
        crate::fs_ops::create_dir_all(&cloud_v2).unwrap();

        // Empty cloud-v2 or foreign decoys inside cloud-v2 do not count as ciphertext.
        assert!(!contains_owned_sync_entry(&sync_dir.join("protected")).unwrap());
        crate::fs_ops::write(cloud_v2.join("desktop.ini"), b"decoy").unwrap();
        assert!(!contains_owned_sync_entry(&sync_dir.join("protected")).unwrap());

        // A single V2 ciphertext entry inside protected/cloud-v2/ must be detected.
        let v2_cache = cloud_v2.join("account-v2.enc");
        crate::fs_ops::write(&v2_cache, b"v2-ciphertext").unwrap();
        assert!(contains_owned_sync_entry(&sync_dir.join("protected")).unwrap());

        // Missing generation.json over protected/cloud-v2/*.enc opens fenced without resetting.
        let fenced = open_for_data_dir(&temp.0).unwrap();
        assert!(fenced.recovery_required().unwrap());
        assert_eq!(fenced.generation().unwrap_err(), DocumentError::RecoveryRequired);
        assert!(!sync_dir.join("generation.json").exists());
        assert_eq!(crate::fs_ops::read(&v2_cache).unwrap(), b"v2-ciphertext");

        // Direct cloud-v2 directory under encrypted-sync/ is also recognized as owned state.
        let direct = Temp::new();
        let direct_v2 = direct.0.join("encrypted-sync/cloud-v2");
        crate::fs_ops::create_dir_all(&direct_v2).unwrap();
        crate::fs_ops::write(direct_v2.join("state.enc"), b"v2-direct").unwrap();
        let direct_gate = open_for_data_dir(&direct.0).unwrap();
        assert!(direct_gate.recovery_required().unwrap());
        assert!(!direct.0.join("encrypted-sync/generation.json").exists());
    }

    #[test]
    fn lost_counter_never_resets_over_a_retained_limited_policy_root() {
        let temp = Temp::new();
        let limited = temp.0.join(crate::cloud_sync_e2ee::LIMITED_LOCAL_ROOT);
        crate::fs_ops::create_dir_all(&limited).unwrap();
        let ciphertext = limited.join("fixture.enc");
        crate::fs_ops::write(&ciphertext, b"retained-limited-ciphertext").unwrap();
        let fenced = open_for_data_dir(&temp.0).unwrap();
        assert!(fenced.recovery_required().unwrap());
        assert_eq!(fenced.generation().unwrap_err(), DocumentError::RecoveryRequired);
        assert!(!fenced.restore_fence_active());
        assert!(!temp.0.join("encrypted-sync/generation.json").exists());
        assert_eq!(
            crate::fs_ops::read(ciphertext).unwrap(),
            b"retained-limited-ciphertext"
        );
    }

    #[test]
    fn corrupt_generation_with_live_restore_journal_fences_edits_until_quarantined() {
        let temp = Temp::new();
        let sync_dir = temp.0.join("encrypted-sync");
        crate::fs_ops::create_dir_all(&sync_dir).unwrap();
        crate::fs_ops::write(sync_dir.join("generation.json"), b"{corrupt").unwrap();
        crate::fs_ops::write(sync_dir.join("restore-scope1.bin"), b"OLSJRNL1broken").unwrap();

        let gate = open_for_data_dir(&temp.0).unwrap();
        assert!(gate.recovery_required().unwrap());
        assert!(gate.restore_fence_active());
        assert!(recovery_pending_for_path(&temp.0.join("preferences.json")));
        assert!(matches!(
            gate.begin_mutation(),
            Err(DocumentError::RecoveryRequired)
        ));
        assert_eq!(
            crate::fs_ops::read(sync_dir.join("generation.json")).unwrap(),
            b"{corrupt"
        );

        let permit = gate.try_exclusive_for_quarantine().unwrap();
        let quarantine_id = uuid::Uuid::new_v4().to_string();
        permit
            .commit_quarantine(
                QuarantinedRecoveryMarker {
                    quarantine_id: quarantine_id.clone(),
                    reason: "gate_metadata_fault".into(),
                    created_at: "2026-12-25T00:00:00Z".into(),
                    previous_operation_id: None,
                    previous_scope_id: None,
                    preserved_journal: true,
                },
                false,
            )
            .unwrap();
        drop(permit);

        // Local edits are unblocked while cloud sync remains fenced across reopen.
        assert!(gate.recovery_required().unwrap());
        assert!(!gate.restore_fence_active());
        assert_eq!(gate.generation().unwrap_err(), DocumentError::RecoveryRequired);
        gate.begin_mutation()
            .unwrap()
            .commit(ChangeOrigin::User)
            .unwrap();
        drop(gate);

        let reopened = open_for_data_dir(&temp.0).unwrap();
        assert!(reopened.recovery_required().unwrap());
        assert!(!reopened.restore_fence_active());
        let permit = reopened.try_exclusive_recovery().unwrap();
        assert_eq!(
            permit.accept_reconciled_capture().unwrap_err(),
            DocumentError::RecoveryRequired
        );
        assert_eq!(
            permit.accept_quarantined_reconciliation("stale"),
            Err(DocumentError::StalePreview)
        );
        let generation = permit
            .accept_quarantined_reconciliation(&quarantine_id)
            .unwrap();
        assert_eq!(
            permit.accept_quarantined_reconciliation(&quarantine_id),
            Err(DocumentError::StalePreview)
        );
        drop(permit);
        assert!(generation.get() >= 2);
        assert_eq!(reopened.user_commit_ms(generation), None);
        assert!(!reopened.recovery_required().unwrap());
        assert_eq!(reopened.generation().unwrap(), generation);
    }

    #[test]
    fn degraded_local_edits_keep_exclusive_mutex_and_bump_generation_on_reconciliation() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        drop(gate.begin_mutation().unwrap());
        assert!(gate.recovery_required().unwrap());
        assert!(!gate.restore_fence_active());

        // Local edits proceed while sync is dirty, and still enforce exclusive mutex.
        let degraded = gate.begin_mutation().unwrap();
        assert!(matches!(
            gate.try_exclusive_recovery(),
            Err(DocumentError::SourceChanged)
        ));
        degraded.commit(ChangeOrigin::User).unwrap();
        assert!(gate.recovery_required().unwrap());

        let permit = gate.try_exclusive_recovery().unwrap();
        let reconciled = permit.accept_reconciled_capture().unwrap();
        drop(permit);
        assert_eq!(reconciled, Revision::new(1));
        assert_eq!(gate.user_commit_ms(reconciled), None);
        assert!(!gate.recovery_required().unwrap());
        assert_eq!(gate.generation().unwrap(), Revision::new(1));
    }

    #[test]
    fn runtime_recovery_flag_does_not_wait_for_state_lock_or_file_io() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let held = gate.state.lock().unwrap();
        assert!(!gate.recovery_required().unwrap());
        drop(held);
        drop(gate.begin_mutation().unwrap());
        let held = gate.state.lock().unwrap();
        assert!(gate.recovery_required().unwrap());
        drop(held);
    }
    #[test]
    fn inner_success_followed_by_outer_failure_keeps_an_uncertain_outer_intent() {
        let temp = Temp::new();
        let gate = open_for_data_dir(&temp.0).unwrap();
        let path = temp.0.join("preferences.json");
        let result: Result<(), crate::BackendError> =
            with_registered_mutation(&path, ChangeOrigin::User, || {
                with_registered_mutation(&path, ChangeOrigin::User, || {
                    crate::persistence::atomic_write(&path, b"{}")
                })?;
                Err(crate::BackendError::new(
                    crate::BackendErrorCode::Persistence,
                    "later outer step failed",
                ))
            });
        assert!(result.is_err());
        assert!(gate.recovery_required().unwrap());
        assert_eq!(crate::fs_ops::read(path).unwrap(), b"{}");
        let permit = gate.try_exclusive_recovery().unwrap();
        assert_eq!(permit.generation().unwrap(), Revision::new(1));
        assert_eq!(gate.user_commit_ms(Revision::new(1)), None);
        assert!(!gate.lock().unwrap().stored.incomplete_mutations.is_empty());
    }
    #[test]
    fn aliased_root_with_final_or_intermediate_escape_cannot_bypass_held_exclusive() {
        if !crate::fs_ops::test_adapter::supports_symlinks() { return; }
        let temp = Temp::new();
        let root = temp.0.join("data");
        crate::fs_ops::create_dir(&root).unwrap();
        let gate = open_for_data_dir(&root).unwrap();
        let alias = temp.0.join("alias");
        crate::fs_ops::test_adapter::symlink(&root, &alias).unwrap();
        let outside = temp.0.join("outside");
        crate::fs_ops::create_dir(&outside).unwrap();
        crate::fs_ops::write(outside.join("preferences.json"), b"outside").unwrap();
        crate::fs_ops::test_adapter::symlink(
            outside.join("preferences.json"),
            root.join("preferences.json"),
        )
        .unwrap();
        crate::fs_ops::test_adapter::symlink(&outside, root.join("escape")).unwrap();
        let _permit = gate.try_exclusive().unwrap();
        for path in [
            alias.join("preferences.json"),
            alias.join("escape/preferences.json"),
        ] {
            assert!(with_registered_mutation(&path, ChangeOrigin::User, || {
                crate::persistence::atomic_write(&path, b"changed")
            })
            .is_err());
        }
        assert_eq!(
            crate::fs_ops::read(outside.join("preferences.json")).unwrap(),
            b"outside"
        );
        assert_eq!(gate.generation().unwrap(), Revision::new(0));
    }
    #[test]
    fn managed_final_link_into_a_nested_registered_root_never_borrows_its_permit() {
        if !crate::fs_ops::test_adapter::supports_symlinks() { return; }
        let temp = Temp::new();
        let outer = open_for_data_dir(&temp.0).unwrap();
        let nested = temp.0.join("child");
        let inner = open_for_data_dir(&nested).unwrap();
        let target = nested.join("existing.json");
        crate::fs_ops::write(&target, b"child").unwrap();
        let link = temp.0.join("preferences.json");
        crate::fs_ops::test_adapter::symlink(&target, &link).unwrap();
        let _permit = outer.try_exclusive().unwrap();
        assert!(with_registered_mutation(&link, ChangeOrigin::User, || {
            crate::persistence::atomic_write(&link, b"outer")
        })
        .is_err());
        assert!(crate::fs_ops::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(crate::fs_ops::read(target).unwrap(), b"child");
        assert_eq!(outer.generation().unwrap(), Revision::new(0));
        assert_eq!(inner.generation().unwrap(), Revision::new(0));
    }
}
