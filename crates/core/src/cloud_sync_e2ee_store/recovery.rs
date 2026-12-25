//! Local sync recovery reporting, preserved quarantine isolation, and candidate replay.
//!
//! When an interrupted local restore or sync metadata/identity anomaly cannot be resolved
//! automatically, this module isolates the uncertain sync artifacts into
//! `<data_dir>/encrypted-sync/quarantine/<quarantine-id>/` without deleting user data or
//! silently clearing the cloud sync fence. Local runtime (dictation) and local editing
//! immediately resume while cloud sync stays fenced until explicit reconciliation.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use openless_sync_client::types::{DocumentKind, DocumentSet, LogicalDocument, Revision};
use serde::{Deserialize, Serialize};

use crate::cloud_sync_e2ee_documents::{
    export_snapshot, open_sealed_journal, same_logical_image, secret_rows, validate_sync_documents,
    DocumentError, DocumentResult, SecretJson, SyncScope, ValidatedSyncDocuments,
};

use super::gate::{GateRecoveryState, QuarantinedRecoveryMarker};
use super::{journal, native, state, CoreSyncStore, ExclusivePermit};

const QUARANTINE_DIR_NAME: &str = "quarantine";
const MANIFEST_FILE_NAME: &str = "manifest.json";
const SCOPE_FILE_NAME: &str = "scope.json";
const LOCAL_SNAPSHOT_DIR_NAME: &str = "local-snapshot";
const MAX_SNAPSHOT_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SNAPSHOT_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalRecoveryKind {
    Healthy,
    SyncMetadataDirty,
    PendingRestore,
    Quarantined,
    IdentityUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineRecord {
    pub quarantine_id: String,
    pub created_at: String,
    pub reason: String,
    pub previous_operation_id: Option<String>,
    pub previous_scope_id: Option<String>,
    pub preserved_journal: bool,
    pub preserved_local_snapshot: bool,
    pub preserved_protected_cache: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRecoveryReport {
    pub kind: LocalRecoveryKind,
    pub sync_fenced: bool,
    pub active_restore_in_progress: bool,
    pub local_runtime_available: bool,
    pub local_editing_available: bool,
    pub pending_operation_id: Option<String>,
    pub pending_scope_id: Option<String>,
    pub pending_journal_ready: bool,
    pub can_retry_recovery: bool,
    pub can_quarantine: bool,
    pub can_accept_quarantined_local: bool,
    pub active_quarantine_id: Option<String>,
    pub quarantines: Vec<QuarantineRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateImageMatch {
    MatchesBefore,
    MatchesAfter,
    MatchesBoth,
    Diverged,
    LocalUnreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantinedCandidateSummary {
    pub quarantine_id: String,
    pub operation_id: String,
    pub scope_id: String,
    pub durable_phase_committed: bool,
    pub before_document_count: usize,
    pub after_document_count: usize,
    pub local_match: CandidateImageMatch,
    pub journal_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuarantinedRecoveryChoice {
    /// Apply the authenticated `before` image from the quarantined journal while preserving
    /// every local dictation history record created after quarantine.
    RestoreBeforePreservingHistory,
    /// Apply the authenticated `after` image from the quarantined journal while preserving
    /// every local dictation history record created after quarantine.
    RestoreAfterPreservingHistory,
    /// Keep the current local state as-is after verifying all local stores and credentials,
    /// lifting the quarantined sync fence while retaining quarantine evidence on disk.
    KeepCurrentLocal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuarantineManifest {
    schema_version: u32,
    quarantine_id: String,
    created_at: String,
    reason: String,
    #[serde(default)]
    previous_operation_id: Option<String>,
    #[serde(default)]
    previous_scope_id: Option<String>,
    #[serde(default)]
    journal_file: Option<String>,
    #[serde(default)]
    preserved_local_snapshot: bool,
    #[serde(default)]
    preserved_protected_cache: bool,
}

impl QuarantineManifest {
    fn to_record(&self) -> QuarantineRecord {
        QuarantineRecord {
            quarantine_id: self.quarantine_id.clone(),
            created_at: self.created_at.clone(),
            reason: self.reason.clone(),
            previous_operation_id: self.previous_operation_id.clone(),
            previous_scope_id: self.previous_scope_id.clone(),
            preserved_journal: self.journal_file.is_some(),
            preserved_local_snapshot: self.preserved_local_snapshot,
            preserved_protected_cache: self.preserved_protected_cache,
        }
    }
}

fn validate_quarantine_id(id: &str) -> DocumentResult<()> {
    let parsed = uuid::Uuid::parse_str(id).map_err(|_| DocumentError::InvalidDocument)?;
    if parsed.get_version() != Some(uuid::Version::Random) || parsed.to_string() != id {
        return Err(DocumentError::InvalidDocument);
    }
    Ok(())
}

fn sync_root(data_dir: &Path) -> PathBuf {
    data_dir.join("encrypted-sync")
}

fn quarantine_root(data_dir: &Path) -> PathBuf {
    sync_root(data_dir).join(QUARANTINE_DIR_NAME)
}

fn write_private_durable(path: &Path, bytes: &[u8]) -> DocumentResult<()> {
    let parent = path.parent().ok_or(DocumentError::JournalUnavailable)?;
    crate::fs_ops::create_dir_all(parent).map_err(|_| DocumentError::JournalUnavailable)?;
    let temp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> DocumentResult<()> {
        let mut file = crate::fs_ops::create_private_file(&temp)
            .map_err(|_| DocumentError::JournalUnavailable)?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| DocumentError::JournalUnavailable)?;
        crate::fs_ops::rename(&temp, path).map_err(|_| DocumentError::JournalUnavailable)?;
        crate::fs_ops::sync_directory(parent).map_err(|_| DocumentError::JournalUnavailable)
    })();
    if result.is_err() {
        let _ = crate::fs_ops::remove_file(&temp);
    }
    result
}

fn copy_regular_file_bounded(src: &Path, dst: &Path, max_bytes: u64) -> DocumentResult<Option<u64>> {
    let metadata = match crate::fs_ops::symlink_metadata(src) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(DocumentError::JournalUnavailable),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > max_bytes {
        return Ok(None);
    }
    let bytes = crate::fs_ops::read(src).map_err(|_| DocumentError::JournalUnavailable)?;
    if bytes.len() as u64 > max_bytes {
        return Ok(None);
    }
    write_private_durable(dst, &bytes)?;
    Ok(Some(bytes.len() as u64))
}

fn move_file_into_quarantine(src: &Path, dst: &Path) -> DocumentResult<bool> {
    let metadata = match crate::fs_ops::symlink_metadata(src) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DocumentError::JournalUnavailable),
    };
    if metadata.file_type().is_symlink() {
        // Never follow a symlink; unlink only the symlink entry itself.
        let _ = crate::fs_ops::remove_file(src);
        return Ok(false);
    }
    if !metadata.is_file() {
        return Ok(false);
    }
    let bytes = crate::fs_ops::read(src).map_err(|_| DocumentError::JournalUnavailable)?;
    write_private_durable(dst, &bytes)?;
    crate::fs_ops::remove_file(src).map_err(|_| DocumentError::JournalUnavailable)?;
    if let Some(parent) = src.parent() {
        let _ = crate::fs_ops::sync_directory(parent);
    }
    Ok(true)
}

fn move_dir_into_quarantine(src: &Path, dst: &Path) -> DocumentResult<bool> {
    let metadata = match crate::fs_ops::symlink_metadata(src) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DocumentError::JournalUnavailable),
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Ok(false);
    }
    crate::fs_ops::create_dir_all(dst).map_err(|_| DocumentError::JournalUnavailable)?;
    let _ = crate::fs_ops::set_private_directory_permissions(dst);
    let mut moved_any = false;
    for entry in crate::fs_ops::read_dir(src).map_err(|_| DocumentError::JournalUnavailable)? {
        let entry = entry.map_err(|_| DocumentError::JournalUnavailable)?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let entry_meta = crate::fs_ops::symlink_metadata(&src_path)
            .map_err(|_| DocumentError::JournalUnavailable)?;
        if entry_meta.file_type().is_symlink() {
            let _ = crate::fs_ops::remove_file(&src_path);
        } else if entry_meta.is_dir() {
            if move_dir_into_quarantine(&src_path, &dst_path)? {
                moved_any = true;
            }
        } else if entry_meta.is_file() && move_file_into_quarantine(&src_path, &dst_path)? {
            moved_any = true;
        }
    }
    let _ = crate::fs_ops::remove_dir_all(src);
    if let Some(parent) = src.parent() {
        let _ = crate::fs_ops::sync_directory(parent);
    }
    Ok(moved_any)
}

fn preserve_local_snapshot(data_dir: &Path, quarantine_dir: &Path) -> bool {
    const SNAPSHOT_FILES: &[&str] = &[
        "openless.sqlite3",
        "openless.sqlite3-wal",
        "openless.sqlite3-shm",
        "preferences.json",
        "dictionary.json",
        "correction-rules.json",
        "history.json",
        "activity.json",
        "style-packs.json",
        "vocab-presets.json",
        "app-style-routing.json",
    ];
    let snapshot_dir = quarantine_dir.join(LOCAL_SNAPSHOT_DIR_NAME);
    if crate::fs_ops::create_dir_all(&snapshot_dir).is_err() {
        return false;
    }
    let _ = crate::fs_ops::set_private_directory_permissions(&snapshot_dir);
    let mut copied_total: u64 = 0;
    let mut copied_any = false;
    for name in SNAPSHOT_FILES {
        let remaining = MAX_SNAPSHOT_TOTAL_BYTES.saturating_sub(copied_total);
        if remaining == 0 {
            break;
        }
        let src = data_dir.join(name);
        let dst = snapshot_dir.join(name);
        if let Ok(Some(bytes)) =
            copy_regular_file_bounded(&src, &dst, MAX_SNAPSHOT_FILE_BYTES.min(remaining))
        {
            copied_total = copied_total.saturating_add(bytes);
            copied_any = true;
        }
    }
    if !copied_any {
        let _ = crate::fs_ops::remove_dir_all(&snapshot_dir);
    }
    copied_any
}

fn load_manifest(dir: &Path) -> Option<QuarantineManifest> {
    let manifest_path = dir.join(MANIFEST_FILE_NAME);
    let meta = crate::fs_ops::symlink_metadata(&manifest_path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES as u64 {
        return None;
    }
    let bytes = crate::fs_ops::read(&manifest_path).ok()?;
    let manifest: QuarantineManifest = serde_json::from_slice(&bytes).ok()?;
    if manifest.schema_version != 1 {
        return None;
    }
    validate_quarantine_id(&manifest.quarantine_id).ok()?;
    Some(manifest)
}

fn list_quarantines_in(data_dir: &Path) -> Vec<QuarantineRecord> {
    let root = quarantine_root(data_dir);
    let Ok(entries) = crate::fs_ops::read_dir(&root) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = crate::fs_ops::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Some(manifest) = load_manifest(&path) {
            records.push(manifest.to_record());
        }
    }
    records.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.quarantine_id.cmp(&b.quarantine_id)));
    records
}

fn load_quarantined_scope(quarantine_dir: &Path) -> DocumentResult<SyncScope> {
    let scope_path = quarantine_dir.join(SCOPE_FILE_NAME);
    let meta = crate::fs_ops::symlink_metadata(&scope_path)
        .map_err(|_| DocumentError::RecoveryRequired)?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES as u64 {
        return Err(DocumentError::RecoveryRequired);
    }
    let bytes = crate::fs_ops::read(&scope_path).map_err(|_| DocumentError::JournalUnavailable)?;
    let scope: SyncScope =
        serde_json::from_slice(&bytes).map_err(|_| DocumentError::RecoveryRequired)?;
    crate::cloud_sync_e2ee_documents::validate_scope(&scope)?;
    Ok(scope)
}

impl CoreSyncStore {
    pub fn recovery_report(&self) -> DocumentResult<LocalRecoveryReport> {
        let active_restore_in_progress = self.inner.restoring.load(std::sync::atomic::Ordering::Acquire);
        let gate_state = self.inner.gate.recovery_state()?;
        let sync_fenced = self.inner.gate.recovery_required()?;
        let local_runtime_available = self.ensure_runtime_available().is_ok();
        let local_editing_available =
            !active_restore_in_progress && !self.inner.gate.restore_fence_active();
        let quarantines = list_quarantines_in(&self.inner.data_dir);
        let identity_unavailable = self.is_identity_unavailable();

        let (
            kind,
            pending_operation_id,
            pending_scope_id,
            pending_journal_ready,
            can_retry_recovery,
            can_quarantine,
            can_accept_quarantined_local,
            active_quarantine_id,
        ) = match gate_state {
            GateRecoveryState::PendingRestore(info) => (
                LocalRecoveryKind::PendingRestore,
                Some(info.operation_id),
                Some(info.scope_id),
                info.journal_ready,
                !identity_unavailable,
                true,
                false,
                None,
            ),
            GateRecoveryState::Quarantined(marker) => (
                if identity_unavailable {
                    LocalRecoveryKind::IdentityUnavailable
                } else {
                    LocalRecoveryKind::Quarantined
                },
                marker.previous_operation_id,
                marker.previous_scope_id,
                marker.preserved_journal,
                false,
                identity_unavailable,
                !identity_unavailable,
                Some(marker.quarantine_id),
            ),
            GateRecoveryState::SyncMetadataDirty {
                metadata_fault,
                identity_fault,
                ..
            } => {
                if identity_unavailable || identity_fault {
                    (
                        LocalRecoveryKind::IdentityUnavailable,
                        None,
                        None,
                        false,
                        false,
                        true,
                        false,
                        None,
                    )
                } else {
                    (
                        LocalRecoveryKind::SyncMetadataDirty,
                        None,
                        None,
                        false,
                        !metadata_fault,
                        true,
                        false,
                        None,
                    )
                }
            }
            GateRecoveryState::Clean => {
                if identity_unavailable {
                    (
                        LocalRecoveryKind::IdentityUnavailable,
                        None,
                        None,
                        false,
                        false,
                        true,
                        false,
                        None,
                    )
                } else {
                    (
                        LocalRecoveryKind::Healthy,
                        None,
                        None,
                        false,
                        false,
                        false,
                        false,
                        None,
                    )
                }
            }
        };

        Ok(LocalRecoveryReport {
            kind,
            sync_fenced,
            active_restore_in_progress,
            local_runtime_available,
            local_editing_available,
            pending_operation_id,
            pending_scope_id,
            pending_journal_ready,
            can_retry_recovery,
            can_quarantine,
            can_accept_quarantined_local,
            active_quarantine_id,
            quarantines,
        })
    }

    pub fn list_quarantined_recoveries(&self) -> Vec<QuarantineRecord> {
        list_quarantines_in(&self.inner.data_dir)
    }

    /// Isolates an uncertain interrupted local restore, corrupt/missing sync counter, or
    /// broken device-identity cache into `<data_dir>/encrypted-sync/quarantine/<id>/`.
    ///
    /// - Preserves every original sync artifact (journals, `generation.json`, `protected/`
    ///   when identity-faulted) plus a local DB/document safety copy; never deletes user data.
    /// - Moves live `restore-*.bin` files into quarantine so a later replay can never silently
    ///   overwrite new edits or dictation history.
    /// - Keeps the cloud sync fence active (`recovery_required == true`) while immediately
    ///   unblocking local runtime (dictation) and ordinary local editing.
    pub async fn quarantine_uncertain_recovery(&self) -> DocumentResult<QuarantineRecord> {
        let store = self.clone();
        self.spawn_owned(async move {
            let _metadata = store.inner.metadata.lock().await;
            let _runtime = store.begin_runtime_restore()?;
            let permit = store.inner.gate.try_exclusive_for_quarantine()?;
            let gate_state = store.inner.gate.recovery_state()?;
            let identity_fault =
                store.is_identity_unavailable() || store.inner.gate.is_identity_faulted();

            match &gate_state {
                GateRecoveryState::Clean if !identity_fault => {
                    return Err(DocumentError::InvalidDocument);
                }
                GateRecoveryState::Quarantined(existing) if !identity_fault => {
                    let existing_dir =
                        quarantine_root(&store.inner.data_dir).join(&existing.quarantine_id);
                    if let Some(manifest) = load_manifest(&existing_dir) {
                        return Ok(manifest.to_record());
                    }
                    return Ok(QuarantineRecord {
                        quarantine_id: existing.quarantine_id.clone(),
                        created_at: existing.created_at.clone(),
                        reason: existing.reason.clone(),
                        previous_operation_id: existing.previous_operation_id.clone(),
                        previous_scope_id: existing.previous_scope_id.clone(),
                        preserved_journal: existing.preserved_journal,
                        preserved_local_snapshot: false,
                        preserved_protected_cache: false,
                    });
                }
                _ => {}
            }

            let pending_info = store.inner.gate.pending_restore_info()?;
            let reason = if identity_fault {
                "device_identity_fault"
            } else if store.inner.gate.is_metadata_faulted() {
                "gate_metadata_fault"
            } else if let Some(info) = &pending_info {
                if info.journal_ready {
                    "uncertain_interrupted_restore"
                } else {
                    "interrupted_restore_unready"
                }
            } else {
                "sync_metadata_dirty"
            };

            let quarantine_id = uuid::Uuid::new_v4().to_string();
            let created_at = chrono::Utc::now().to_rfc3339();
            let data_dir = store.inner.data_dir.clone();
            let pending_scope = pending_info.as_ref().map(|info| info.scope.clone());
            let pending_operation_id = pending_info.as_ref().map(|info| info.operation_id.clone());
            let pending_scope_id = pending_info.as_ref().map(|info| info.scope_id.clone());

            let (record, new_device_id) = tokio::task::spawn_blocking({
                let quarantine_id = quarantine_id.clone();
                let created_at = created_at.clone();
                let reason = reason.to_string();
                let pending_scope = pending_scope.clone();
                let pending_operation_id = pending_operation_id.clone();
                let pending_scope_id = pending_scope_id.clone();
                move || -> DocumentResult<(QuarantineRecord, Option<String>)> {
                    let sync_dir = sync_root(&data_dir);
                    let q_dir = quarantine_root(&data_dir).join(&quarantine_id);
                    crate::fs_ops::create_dir_all(&q_dir)
                        .map_err(|_| DocumentError::JournalUnavailable)?;
                    let _ = crate::fs_ops::set_private_directory_permissions(&q_dir);

                    // 1. Copy generation.json verbatim (if present and regular file).
                    let _ = copy_regular_file_bounded(
                        &sync_dir.join("generation.json"),
                        &q_dir.join("generation.json"),
                        1024 * 1024,
                    )?;

                    // 2. Move every live restore-*.bin journal out of encrypted-sync/ into quarantine.
                    let mut journal_file: Option<String> = None;
                    if let Ok(entries) = crate::fs_ops::read_dir(&sync_dir) {
                        for entry in entries.flatten() {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if name.starts_with("restore-") && name.ends_with(".bin") {
                                let moved = move_file_into_quarantine(
                                    &entry.path(),
                                    &q_dir.join(&name),
                                )?;
                                if moved {
                                    let is_pending = pending_scope_id
                                        .as_deref()
                                        .is_some_and(|sid| name == format!("restore-{sid}.bin"));
                                    if is_pending || journal_file.is_none() {
                                        journal_file = Some(name);
                                    }
                                }
                            }
                        }
                    }

                    // 3. Persist non-secret SyncScope routing metadata if a pending scope existed,
                    //    enabling authenticated candidate inspection/retry after quarantine.
                    if let Some(scope) = &pending_scope {
                        let scope_bytes = serde_json::to_vec_pretty(scope)
                            .map_err(|_| DocumentError::InvalidDocument)?;
                        write_private_durable(&q_dir.join(SCOPE_FILE_NAME), &scope_bytes)?;
                    }

                    // 4. Preserve a bounded local safety snapshot of SQLite / legacy store docs.
                    let preserved_local_snapshot = preserve_local_snapshot(&data_dir, &q_dir);

                    // 5. If device-id was missing/corrupt, move orphaned device-bound ciphertext
                    //    and corrupt device-id into quarantine BEFORE minting a clean device-id.
                    let mut preserved_protected_cache = false;
                    let mut created_device_id = None;
                    if identity_fault {
                        for dir_name in ["protected", "local-migration-protected", "cloud-v2"] {
                            if move_dir_into_quarantine(
                                &sync_dir.join(dir_name),
                                &q_dir.join(dir_name),
                            )? {
                                preserved_protected_cache = true;
                            }
                        }
                        let _ = move_file_into_quarantine(
                            &sync_dir.join("device-id"),
                            &q_dir.join("device-id.corrupt"),
                        )?;
                        let fresh_id = uuid::Uuid::new_v4().to_string();
                        write_private_durable(&sync_dir.join("device-id"), fresh_id.as_bytes())?;
                        created_device_id = Some(fresh_id);
                    }

                    // 6. Write redacted manifest last so a partial quarantine dir is never mistaken
                    //    for a complete quarantine record.
                    let manifest = QuarantineManifest {
                        schema_version: 1,
                        quarantine_id,
                        created_at,
                        reason,
                        previous_operation_id: pending_operation_id,
                        previous_scope_id: pending_scope_id,
                        journal_file,
                        preserved_local_snapshot,
                        preserved_protected_cache,
                    };
                    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
                        .map_err(|_| DocumentError::InvalidDocument)?;
                    write_private_durable(&q_dir.join(MANIFEST_FILE_NAME), &manifest_bytes)?;
                    let _ = crate::fs_ops::sync_directory(&sync_dir);
                    Ok((manifest.to_record(), created_device_id))
                }
            })
            .await
            .map_err(|_| DocumentError::JournalUnavailable)??;

            if let Some(fresh_id) = new_device_id {
                store.install_recovered_device_identity(&fresh_id)?;
            }

            let marker = QuarantinedRecoveryMarker {
                quarantine_id: record.quarantine_id.clone(),
                reason: record.reason.clone(),
                created_at: record.created_at.clone(),
                previous_operation_id: record.previous_operation_id.clone(),
                previous_scope_id: record.previous_scope_id.clone(),
                preserved_journal: record.preserved_journal,
            };
            permit.commit_quarantine(marker, identity_fault)?;
            log::warn!(
                "[e2ee-recovery] stage=quarantined reason={} preserved_journal={} preserved_snapshot={} preserved_protected={}",
                record.reason,
                record.preserved_journal,
                record.preserved_local_snapshot,
                record.preserved_protected_cache,
            );
            Ok(record)
        })
        .await
    }

    /// Authenticates a preserved quarantined journal and compares its before/after candidate
    /// images against the current local state without mutating any files.
    pub async fn inspect_quarantined_recovery(
        &self,
        quarantine_id: &str,
    ) -> DocumentResult<QuarantinedCandidateSummary> {
        validate_quarantine_id(quarantine_id)?;
        let q_dir = quarantine_root(&self.inner.data_dir).join(quarantine_id);
        let manifest = load_manifest(&q_dir).ok_or(DocumentError::RecoveryRequired)?;
        let Some(journal_name) = manifest.journal_file.as_deref() else {
            return Err(DocumentError::RecoveryRequired);
        };
        let scope = load_quarantined_scope(&q_dir)?;
        let journal_path = q_dir.join(journal_name);
        let sealed = tokio::task::spawn_blocking(move || journal::load_sealed_journal_file(&journal_path))
            .await
            .map_err(|_| DocumentError::JournalUnavailable)??
            .ok_or(DocumentError::RecoveryRequired)?;

        let protector = self.extensions().journal_protector().await?;
        let opened = open_sealed_journal(&scope, &sealed, protector.as_ref())?;
        let before = self.normalize_receiver_documents(validate_sync_documents(
            opened.before,
            opened.observed_revision,
        )?)?;
        let after = self.normalize_receiver_documents(validate_sync_documents(
            opened.after,
            opened.observed_revision,
        )?)?;

        let local_match = match self.capture_current_for_inspection(&scope).await {
            Ok(current) => {
                let matches_before = same_logical_image(current.documents(), before.documents());
                let matches_after = same_logical_image(current.documents(), after.documents());
                match (matches_before, matches_after) {
                    (true, true) => CandidateImageMatch::MatchesBoth,
                    (true, false) => CandidateImageMatch::MatchesBefore,
                    (false, true) => CandidateImageMatch::MatchesAfter,
                    (false, false) => CandidateImageMatch::Diverged,
                }
            }
            Err(_) => CandidateImageMatch::LocalUnreadable,
        };

        Ok(QuarantinedCandidateSummary {
            quarantine_id: quarantine_id.to_string(),
            operation_id: opened.operation_id,
            scope_id: state::scope_id(&scope)?,
            durable_phase_committed: opened.committed,
            before_document_count: before.documents().documents.len(),
            after_document_count: after.documents().documents.len(),
            local_match,
            journal_available: true,
        })
    }

    /// Explicitly resolves a quarantined state: either keeping current local data (after
    /// validating all local stores & credentials) or replaying a chosen authenticated
    /// candidate (`before` / `after`) while preserving every local dictation history record
    /// added after quarantine.
    pub async fn retry_quarantined_recovery(
        &self,
        quarantine_id: &str,
        choice: QuarantinedRecoveryChoice,
    ) -> DocumentResult<()> {
        validate_quarantine_id(quarantine_id)?;
        if choice == QuarantinedRecoveryChoice::KeepCurrentLocal {
            return self.reconcile_quarantined_local_state().await;
        }
        let quarantine_id = quarantine_id.to_string();
        let store = self.clone();
        self.spawn_owned(async move {
            let _metadata = store.inner.metadata.lock().await;
            let _runtime = store.begin_runtime_restore()?;
            store.runtime_effects()?;
            if store.is_identity_unavailable() {
                return Err(DocumentError::RecoveryRequired);
            }
            let q_dir = quarantine_root(&store.inner.data_dir).join(&quarantine_id);
            let manifest = load_manifest(&q_dir).ok_or(DocumentError::RecoveryRequired)?;
            let journal_name = manifest
                .journal_file
                .as_deref()
                .ok_or(DocumentError::RecoveryRequired)?;
            let scope = load_quarantined_scope(&q_dir)?;
            // Forbid writing under a mismatched device identity.
            store.validate_local_scope(&scope)?;
            let journal_path = q_dir.join(journal_name);
            let sealed = tokio::task::spawn_blocking(move || {
                journal::load_sealed_journal_file(&journal_path)
            })
            .await
            .map_err(|_| DocumentError::JournalUnavailable)??
            .ok_or(DocumentError::RecoveryRequired)?;

            let protector = store.extensions().journal_protector().await?;
            let opened = open_sealed_journal(&scope, &sealed, protector.as_ref())?;
            let permit = store.inner.gate.try_exclusive_recovery()?;
            if permit.pending_restore()? {
                return Err(DocumentError::RecoveryRequired);
            }

            let candidate_set = match choice {
                QuarantinedRecoveryChoice::RestoreBeforePreservingHistory => opened.before,
                QuarantinedRecoveryChoice::RestoreAfterPreservingHistory => opened.after,
                QuarantinedRecoveryChoice::KeepCurrentLocal => unreachable!(),
            };
            let candidate = store.normalize_receiver_documents(validate_sync_documents(
                candidate_set,
                opened.observed_revision,
            )?)?;
            let candidate = native::canonicalize_native_documents(candidate)?;

            // Preserve all current local dictation history rows so history written after
            // quarantine is NEVER lost or overwritten.
            let pre_existing_history_ids: BTreeSet<String> = store
                .inner
                .repositories
                .history
                .sync_snapshot(&permit)
                .map_err(|_| DocumentError::CaptureFailed)?
                .into_iter()
                .map(|row| row.id)
                .collect();
            let desired = store.merge_candidate_preserving_local_history(
                candidate,
                &permit,
                choice == QuarantinedRecoveryChoice::RestoreBeforePreservingHistory,
                &opened.local_before,
            )?;

            store.replace_native(&scope, &desired, &permit, true).await?;
            if choice == QuarantinedRecoveryChoice::RestoreBeforePreservingHistory {
                store.restore_recovered_history_audio_markers(
                    &opened.local_before,
                    &pre_existing_history_ids,
                    &permit,
                )?;
                store.restore_local_rollback_preferences_only(&opened.local_before, &permit)?;
            }
            store.apply_runtime_effects(&permit).await?;

            // Verify read-back of the restored native state.
            let state = state::ScopeState::decode(
                &scope,
                store.extensions().read_scope(scope.clone()).await?,
            )?;
            let snapshot = store.capture_native(&scope, &permit, &state).await?;
            let actual = export_snapshot(snapshot)?.documents;
            if !same_logical_image(actual.documents(), desired.documents()) {
                log::warn!("[e2ee-recovery] stage=quarantined_candidate_verify mismatch");
                return Err(DocumentError::RecoveryRequired);
            }

            permit.accept_quarantined_reconciliation()?;
            log::info!(
                "[e2ee-recovery] stage=quarantined_candidate_applied choice={:?}",
                choice
            );
            Ok(())
        })
        .await
    }

    /// Validates all local stores and credentials, applies runtime effects, bumps local
    /// generation by +1, and lifts the `Quarantined` sync fence while retaining the
    /// preserved quarantine directory on disk as historical evidence.
    pub async fn reconcile_quarantined_local_state(&self) -> DocumentResult<()> {
        if self.is_identity_unavailable() || self.inner.gate.is_metadata_faulted() {
            return Err(DocumentError::RecoveryRequired);
        }
        let store = self.clone();
        self.spawn_owned(async move {
            let _metadata = store.inner.metadata.lock().await;
            let _runtime = store.begin_runtime_restore()?;
            store.runtime_effects()?;
            if store.is_identity_unavailable() || store.inner.gate.is_metadata_faulted() {
                return Err(DocumentError::RecoveryRequired);
            }
            let permit = store.inner.gate.try_exclusive_recovery()?;
            if permit.pending_restore()? {
                return Err(DocumentError::RecoveryRequired);
            }
            store.reconcile_native(&permit).await?;
            store.apply_runtime_effects(&permit).await?;
            permit.accept_quarantined_reconciliation()?;
            log::info!("[e2ee-recovery] stage=quarantined_local_accepted");
            Ok(())
        })
        .await
    }

    async fn capture_current_for_inspection(
        &self,
        scope: &SyncScope,
    ) -> DocumentResult<ValidatedSyncDocuments> {
        let state = state::ScopeState::decode(
            scope,
            self.extensions().read_scope(scope.clone()).await?,
        )?;
        let snapshot = self
            .capture_native_inner(None, &state, Revision::new(0))
            .await?;
        Ok(export_snapshot(snapshot)?.documents)
    }

    fn merge_candidate_preserving_local_history(
        &self,
        candidate: ValidatedSyncDocuments,
        permit: &ExclusivePermit,
        restore_candidate_missing_history: bool,
        local_before: &SecretJson,
    ) -> DocumentResult<ValidatedSyncDocuments> {
        let current_history = self
            .inner
            .repositories
            .history
            .sync_snapshot(permit)
            .map_err(|_| DocumentError::CaptureFailed)?;
        let mut combined = current_history;
        let mut seen_ids: BTreeSet<String> = combined.iter().map(|row| row.id.clone()).collect();

        if restore_candidate_missing_history {
            let rollback_markers: BTreeMap<String, Option<bool>> = local_before
                .expose()
                .get("historyAudioMarkers")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let mut candidate_rows: Vec<(u64, crate::types::DictationSession)> = candidate
                .documents()
                .documents
                .iter()
                .filter(|doc| doc.kind == DocumentKind::History)
                .filter_map(|doc| {
                    let sort_index = doc
                        .value
                        .get("sortIndex")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(u64::MAX);
                    let row: crate::types::DictationSession =
                        serde_json::from_value(doc.value.clone()).ok()?;
                    Some((sort_index, row))
                })
                .collect();
            candidate_rows.sort_by_key(|(idx, _)| *idx);
            for (_, mut row) in candidate_rows {
                if seen_ids.insert(row.id.clone()) {
                    row.has_audio_recording = rollback_markers
                        .get(&row.id)
                        .copied()
                        .unwrap_or(Some(false));
                    combined.push(row);
                }
            }
        }

        let mut set: DocumentSet = candidate.documents().clone();
        set.documents
            .retain(|doc| doc.kind != DocumentKind::History);
        set.tombstones
            .retain(|mark| mark.kind != DocumentKind::History);

        let serialized_rows = secret_rows(&combined)?;
        for (sort_index, mut entry) in serialized_rows.into_iter().enumerate() {
            let obj = entry
                .expose_mut()
                .as_object_mut()
                .ok_or(DocumentError::InvalidDocument)?;
            obj.insert("sortIndex".into(), serde_json::json!(sort_index));
            obj.insert("hasAudioRecording".into(), serde_json::Value::Bool(false));
            if let Some(references) = obj
                .get_mut("references")
                .and_then(serde_json::Value::as_array_mut)
            {
                for reference in references {
                    if let Some(ref_obj) = reference.as_object_mut() {
                        ref_obj.remove("storedFile");
                    }
                }
            }
            let id = obj
                .get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or(DocumentError::InvalidDocument)?
                .to_string();
            set.documents.push(LogicalDocument {
                id,
                kind: DocumentKind::History,
                schema_version: crate::cloud_sync_e2ee_documents::DOCUMENT_SCHEMA_VERSION,
                value: entry.into_value(),
            });
        }
        validate_sync_documents(set, candidate.observed_revision())
    }

    fn restore_recovered_history_audio_markers(
        &self,
        local_before: &SecretJson,
        pre_existing_history_ids: &BTreeSet<String>,
        permit: &ExclusivePermit,
    ) -> DocumentResult<()> {
        let markers: BTreeMap<String, Option<bool>> = local_before
            .expose()
            .get("historyAudioMarkers")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if markers.is_empty() {
            return Ok(());
        }
        let mut history = self
            .inner
            .repositories
            .history
            .sync_snapshot(permit)
            .map_err(|_| DocumentError::CaptureFailed)?;
        let mut changed = false;
        for row in &mut history {
            if !pre_existing_history_ids.contains(&row.id) {
                if let Some(marker) = markers.get(&row.id) {
                    if row.has_audio_recording != *marker {
                        row.has_audio_recording = *marker;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.inner
                .repositories
                .history
                .sync_replace_all(&history, permit)
                .map_err(|_| DocumentError::RecoveryRequired)?;
        }
        Ok(())
    }
}
