//! Local sync recovery reporting, preserved quarantine isolation, and read-only inspection.
//!
//! When an interrupted local restore or sync metadata/identity anomaly cannot be resolved
//! automatically, this module isolates the uncertain sync artifacts into
//! `<data_dir>/encrypted-sync/quarantine/<quarantine-id>/` without deleting user data or
//! silently clearing the cloud sync fence. Local runtime (dictation) and local editing
//! immediately resume while cloud sync stays fenced until explicit reconciliation.

pub mod actions;

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::local_documents::Revision;
use serde::{Deserialize, Serialize};

use crate::local_documents::{
    export_snapshot, open_sealed_journal, same_logical_image, validate_sync_documents,
    DocumentError, DocumentResult, SyncScope, ValidatedSyncDocuments,
};

use super::gate::{GateRecoveryState, QuarantinedRecoveryMarker};
use super::{journal, state, CoreSyncStore};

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
    pub can_inspect_journal: bool,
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
    pub active_quarantine: Option<QuarantineRecord>,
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
    // A preserved file alone is not enough to authorize an inspection. Missing routing
    // metadata or a replaced device key leaves only opaque evidence.
    fn inspection_scope(&self, dir: &Path) -> DocumentResult<SyncScope> {
        if self.reason == "device_identity_fault" || self.previous_operation_id.is_none() {
            return Err(DocumentError::RecoveryRequired);
        }
        let scope = load_quarantined_scope(dir)?;
        let scope_id = state::scope_id(&scope)?;
        let name = format!("restore-{scope_id}.bin");
        if self.previous_scope_id.as_deref() != Some(&scope_id)
            || self.journal_file.as_deref() != Some(&name)
            || !crate::fs_ops::symlink_metadata(dir.join(name)).is_ok_and(|meta| meta.is_file())
        {
            return Err(DocumentError::RecoveryRequired);
        }
        Ok(scope)
    }

    fn to_record(&self, dir: &Path) -> QuarantineRecord {
        QuarantineRecord {
            quarantine_id: self.quarantine_id.clone(),
            created_at: self.created_at.clone(),
            reason: self.reason.clone(),
            previous_operation_id: self.previous_operation_id.clone(),
            previous_scope_id: self.previous_scope_id.clone(),
            preserved_journal: self.journal_file.is_some(),
            can_inspect_journal: self.inspection_scope(dir).is_ok(),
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

fn copy_regular_file_bounded(
    src: &Path,
    dst: &Path,
    max_bytes: u64,
) -> DocumentResult<Option<u64>> {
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

// Both paths are inside the same sync root. Move entries as units so a failed move
// cannot leave a partially copied tree or remove children that were never preserved.
fn move_into_quarantine(src: &Path, dst: &Path) -> DocumentResult<bool> {
    match crate::fs_ops::symlink_metadata(src) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DocumentError::JournalUnavailable),
    }
    crate::fs_ops::rename(src, dst).map_err(|_| DocumentError::JournalUnavailable)?;
    for parent in [dst.parent(), src.parent()].into_iter().flatten() {
        crate::fs_ops::sync_directory(parent).map_err(|_| DocumentError::JournalUnavailable)?;
    }
    Ok(true)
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
    if !crate::fs_ops::symlink_metadata(dir).ok()?.is_dir() {
        return None;
    }
    let manifest_path = dir.join(MANIFEST_FILE_NAME);
    let meta = crate::fs_ops::symlink_metadata(&manifest_path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES as u64 {
        return None;
    }
    let bytes = crate::fs_ops::read(&manifest_path).ok()?;
    let manifest: QuarantineManifest = serde_json::from_slice(&bytes).ok()?;
    if manifest.schema_version != 1 || dir.file_name()?.to_str()? != manifest.quarantine_id {
        return None;
    }
    validate_quarantine_id(&manifest.quarantine_id).ok()?;
    Some(manifest)
}

fn active_record(
    data_dir: &Path,
    marker: &QuarantinedRecoveryMarker,
) -> DocumentResult<QuarantineRecord> {
    validate_quarantine_id(&marker.quarantine_id)?;
    let dir = quarantine_root(data_dir).join(&marker.quarantine_id);
    if let Some(manifest) = load_manifest(&dir) {
        if manifest.previous_operation_id == marker.previous_operation_id
            && manifest.previous_scope_id == marker.previous_scope_id
            && manifest.reason == marker.reason
        {
            return Ok(manifest.to_record(&dir));
        }
    }
    Ok(QuarantineRecord {
        quarantine_id: marker.quarantine_id.clone(),
        created_at: marker.created_at.clone(),
        reason: marker.reason.clone(),
        previous_operation_id: marker.previous_operation_id.clone(),
        previous_scope_id: marker.previous_scope_id.clone(),
        preserved_journal: marker.preserved_journal,
        can_inspect_journal: false,
        preserved_local_snapshot: false,
        preserved_protected_cache: false,
    })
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
    crate::local_documents::validate_scope(&scope)?;
    Ok(scope)
}

impl CoreSyncStore {
    pub fn recovery_report(&self) -> DocumentResult<LocalRecoveryReport> {
        let active_restore_in_progress = self
            .inner
            .restoring
            .load(std::sync::atomic::Ordering::Acquire);
        let gate_state = self.inner.gate.recovery_state()?;
        let sync_fenced = self.inner.gate.recovery_required()?;
        let local_runtime_available = self.ensure_runtime_available().is_ok();
        let local_editing_available =
            !active_restore_in_progress && !self.inner.gate.restore_fence_active();
        let identity_unavailable =
            self.is_identity_unavailable() || self.inner.gate.is_identity_faulted();
        let mut report = LocalRecoveryReport {
            kind: LocalRecoveryKind::Healthy,
            sync_fenced,
            active_restore_in_progress,
            local_runtime_available,
            local_editing_available,
            pending_operation_id: None,
            pending_scope_id: None,
            pending_journal_ready: false,
            can_retry_recovery: false,
            can_quarantine: false,
            can_accept_quarantined_local: false,
            active_quarantine: None,
        };
        match gate_state {
            GateRecoveryState::PendingRestore(info) => {
                report.kind = LocalRecoveryKind::PendingRestore;
                report.pending_operation_id = Some(info.operation_id);
                report.pending_scope_id = Some(info.scope_id);
                report.pending_journal_ready = info.journal_ready;
                report.can_retry_recovery = !identity_unavailable;
                report.can_quarantine = true;
            }
            GateRecoveryState::Quarantined(marker) => {
                report.kind = LocalRecoveryKind::Quarantined;
                report.active_quarantine = Some(active_record(&self.inner.data_dir, &marker)?);
                report.can_accept_quarantined_local = !identity_unavailable;
            }
            GateRecoveryState::SyncMetadataDirty { metadata_fault, .. } => {
                report.kind = LocalRecoveryKind::SyncMetadataDirty;
                report.can_retry_recovery = !metadata_fault && !identity_unavailable;
                report.can_quarantine = true;
            }
            GateRecoveryState::Clean => {}
        }
        if identity_unavailable {
            report.kind = LocalRecoveryKind::IdentityUnavailable;
            report.can_quarantine = true;
            if let Some(record) = &mut report.active_quarantine {
                record.can_inspect_journal = false;
            }
        }
        Ok(report)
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
                    return active_record(&store.inner.data_dir, existing);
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
            let created_at = crate::timestamps::now_utc_text();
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
                    let root = quarantine_root(&data_dir);
                    crate::fs_ops::create_dir_all(&root).map_err(|_| DocumentError::JournalUnavailable)?;
                    if !crate::fs_ops::symlink_metadata(&root).is_ok_and(|meta| meta.is_dir()) {
                        return Err(DocumentError::JournalUnavailable);
                    }
                    crate::fs_ops::create_private_directory(&q_dir)
                        .and_then(|()| crate::fs_ops::sync_directory(&root))
                        .map_err(|_| DocumentError::JournalUnavailable)?;

                    // 1. Copy generation.json verbatim (if present and regular file).
                    let _ = copy_regular_file_bounded(
                        &sync_dir.join("generation.json"),
                        &q_dir.join("generation.json"),
                        1024 * 1024,
                    )?;

                    // 2. Move every live restore-*.bin journal out of encrypted-sync/ into quarantine.
                    let mut journal_file: Option<String> = None;
                    {
                        let entries = crate::fs_ops::read_dir(&sync_dir).map_err(|_| DocumentError::JournalUnavailable)?;
                        for entry in entries {
                            let entry = entry.map_err(|_| DocumentError::JournalUnavailable)?;
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if name.starts_with("restore-") && name.ends_with(".bin") {
                                let moved = move_into_quarantine(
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
                    //    enabling authenticated candidate inspection after quarantine.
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
                        for dir_name in ["protected", "local-migration-protected"] {
                            if move_into_quarantine(
                                &sync_dir.join(dir_name),
                                &q_dir.join(dir_name),
                            )? {
                                preserved_protected_cache = true;
                            }
                        }
                        let _ = move_into_quarantine(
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
                    Ok((manifest.to_record(&q_dir), created_device_id))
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
        let _metadata = self.inner.metadata.lock().await;
        let GateRecoveryState::Quarantined(marker) = self.inner.gate.recovery_state()? else {
            return Err(DocumentError::StalePreview);
        };
        if marker.quarantine_id != quarantine_id {
            return Err(DocumentError::StalePreview);
        }
        let q_dir = quarantine_root(&self.inner.data_dir).join(quarantine_id);
        let manifest = load_manifest(&q_dir).ok_or(DocumentError::RecoveryRequired)?;
        let Some(journal_name) = manifest.journal_file.as_deref() else {
            return Err(DocumentError::RecoveryRequired);
        };
        let scope = manifest.inspection_scope(&q_dir)?;
        self.validate_local_scope(&scope)?;
        if marker.previous_scope_id != manifest.previous_scope_id
            || marker.previous_operation_id != manifest.previous_operation_id
        {
            return Err(DocumentError::StalePreview);
        }
        let journal_path = q_dir.join(journal_name);
        let sealed =
            tokio::task::spawn_blocking(move || journal::load_sealed_journal_file(&journal_path))
                .await
                .map_err(|_| DocumentError::JournalUnavailable)??
                .ok_or(DocumentError::RecoveryRequired)?;

        let protector = self.extensions().journal_protector().await?;
        let opened = open_sealed_journal(&scope, &sealed, protector.as_ref())?;
        if marker.previous_operation_id.as_deref() != Some(&opened.operation_id) {
            return Err(DocumentError::StalePreview);
        }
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

    /// Validates all local stores and credentials, applies runtime effects, bumps local
    /// generation by +1, and lifts the `Quarantined` sync fence while retaining the
    /// preserved quarantine directory on disk as historical evidence.
    pub async fn reconcile_quarantined_local_state(
        &self,
        quarantine_id: &str,
    ) -> DocumentResult<()> {
        validate_quarantine_id(quarantine_id)?;
        let quarantine_id = quarantine_id.to_owned();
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
            if !matches!(store.inner.gate.recovery_state()?, GateRecoveryState::Quarantined(marker) if marker.quarantine_id == quarantine_id) {
                return Err(DocumentError::StalePreview);
            }
            store.reconcile_native(&permit).await?;
            store.apply_runtime_effects(&permit).await?;
            permit.accept_quarantined_reconciliation(&quarantine_id)?;
            log::info!("[e2ee-recovery] stage=quarantined_local_accepted");
            Ok(())
        })
        .await
    }

    async fn capture_current_for_inspection(
        &self,
        scope: &SyncScope,
    ) -> DocumentResult<ValidatedSyncDocuments> {
        let state =
            state::ScopeState::decode(scope, self.extensions().read_scope(scope.clone()).await?)?;
        let snapshot = self
            .capture_native_inner(None, &state, Revision::new(0), self.selection(scope))
            .await?;
        Ok(export_snapshot(snapshot)?.documents)
    }
}
