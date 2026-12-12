//! Newest-first dictation history with retention and count caps.

use crate::fs_ops as fs;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::config::{Clock, SystemClock};
use crate::dictation_references::{self, Reference, ReferenceKind};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::atomic_write;
use crate::types::{DictationSession, HistoryReference, HistoryReferenceKind, HistorySource};

pub const HISTORY_CAP: usize = 200;
const HISTORY_MATERIALS_DIR: &str = "history-materials";
const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp", "heic",
];

pub fn history_materials_root(data_dir: &Path) -> PathBuf {
    data_dir.join(HISTORY_MATERIALS_DIR)
}

pub fn is_safe_history_session_id(session_id: &str) -> bool {
    !session_id.is_empty()
        && session_id.len() <= 128
        && session_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

pub fn is_safe_history_material_filename(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("image-") else {
        return false;
    };
    let Some((digits, ext)) = rest.split_once('.') else {
        return false;
    };
    !digits.is_empty()
        && digits.len() <= 8
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && IMAGE_EXTENSIONS.contains(&ext)
}

pub fn history_materials_session_dir(data_dir: &Path, session_id: &str) -> Option<PathBuf> {
    is_safe_history_session_id(session_id)
        .then(|| history_materials_root(data_dir).join(session_id))
}

pub fn history_material_file_path(
    data_dir: &Path,
    session_id: &str,
    file_name: &str,
) -> Option<PathBuf> {
    if !is_safe_history_material_filename(file_name) {
        return None;
    }
    Some(history_materials_session_dir(data_dir, session_id)?.join(file_name))
}

pub fn history_material_mime(file_name: &str) -> Option<&'static str> {
    let ext = Path::new(file_name).extension()?.to_str()?;
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "tif" | "tiff" => Some("image/tiff"),
        "bmp" => Some("image/bmp"),
        "heic" => Some("image/heic"),
        _ => None,
    }
}

fn is_image_reference(reference: &Reference) -> bool {
    match reference.kind {
        ReferenceKind::ClipboardImage | ReferenceKind::Screenshot => true,
        ReferenceKind::File => reference
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())),
        ReferenceKind::ClipboardText | ReferenceKind::Link | ReferenceKind::Directory => false,
    }
}

fn normalized_image_extension(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|v| v.to_str()) else {
        return "png";
    };
    match ext.to_ascii_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "gif" => "gif",
        "webp" => "webp",
        "tif" | "tiff" => "tiff",
        "bmp" => "bmp",
        "heic" => "heic",
        _ => "png",
    }
}

fn archive_image_file(
    data_dir: &Path,
    session_id: &str,
    image_index: u32,
    source: &Path,
) -> Option<String> {
    let meta = fs::symlink_metadata(source).ok()?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.len() > dictation_references::MAX_BYTES
    {
        return None;
    }
    let mut bytes = Vec::new();
    fs::open_file(source)
        .ok()?
        .take(dictation_references::MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > dictation_references::MAX_BYTES {
        return None;
    }
    let ext = normalized_image_extension(source);
    let file_name = format!("image-{image_index}.{ext}");
    let dest = history_material_file_path(data_dir, session_id, &file_name)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).ok()?;
        let _ = crate::fs_ops::set_private_directory_permissions(parent);
    }
    atomic_write(&dest, &bytes).ok()?;
    Some(file_name)
}

/// Snapshot copied references into persistent history records and archive live images.
pub fn archive_history_references(
    data_dir: &Path,
    session_id: &str,
    references: &[Reference],
) -> Vec<HistoryReference> {
    let mut ordered: Vec<&Reference> = references.iter().collect();
    ordered.sort_by_key(|r| (r.elapsed_ms, r.sequence));
    let mut out = Vec::with_capacity(ordered.len());
    let mut image_counter = 0u32;

    for (idx, reference) in ordered.into_iter().enumerate() {
        let sequence = idx as u32 + 1;
        if is_image_reference(reference) {
            image_counter += 1;
            let stored_file = if !dictation_references::expired(reference) {
                archive_image_file(data_dir, session_id, image_counter, &reference.path)
            } else {
                None
            };
            out.push(HistoryReference {
                sequence,
                kind: HistoryReferenceKind::Image,
                image_index: Some(image_counter),
                name: (!reference.name.trim().is_empty()).then(|| reference.name.clone()),
                text: None,
                url: reference.original_url.clone(),
                stored_file,
                rendered_token: Some(dictation_references::render(reference)),
                size_bytes: (reference.size > 0).then_some(reference.size),
            });
            continue;
        }

        match reference.kind {
            ReferenceKind::ClipboardText | ReferenceKind::Link => {
                let text = reference
                    .inline
                    .clone()
                    .or_else(|| reference.original_url.clone());
                out.push(HistoryReference {
                    sequence,
                    kind: if reference.kind == ReferenceKind::Link {
                        HistoryReferenceKind::Link
                    } else {
                        HistoryReferenceKind::Text
                    },
                    image_index: None,
                    name: (!reference.name.trim().is_empty()).then(|| reference.name.clone()),
                    text,
                    url: reference.original_url.clone(),
                    stored_file: None,
                    rendered_token: None,
                    size_bytes: (reference.size > 0).then_some(reference.size),
                });
            }
            ReferenceKind::File | ReferenceKind::Directory => {
                out.push(HistoryReference {
                    sequence,
                    kind: if reference.kind == ReferenceKind::Directory {
                        HistoryReferenceKind::Directory
                    } else {
                        HistoryReferenceKind::File
                    },
                    image_index: None,
                    name: (!reference.name.trim().is_empty()).then(|| reference.name.clone()),
                    text: None,
                    url: None,
                    stored_file: None,
                    rendered_token: Some(dictation_references::render(reference)),
                    size_bytes: (reference.size > 0).then_some(reference.size),
                });
            }
            ReferenceKind::ClipboardImage | ReferenceKind::Screenshot => {}
        }
    }

    out
}

pub fn remove_history_materials(data_dir: &Path, session_id: &str) {
    let Some(dir) = history_materials_session_dir(data_dir, session_id) else {
        return;
    };
    if fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    {
        let _ = fs::remove_dir_all(&dir);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub items: Vec<DictationSession>,
    pub total_count: usize,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

impl HistoryPage {
    pub(crate) fn new(mut items: Vec<DictationSession>, total_count: usize, limit: usize) -> Self {
        let has_more = items.len() > limit;
        items.truncate(limit);
        let next_cursor = if has_more {
            items.last().map(|row| row.id.clone())
        } else {
            None
        };
        Self {
            items,
            total_count,
            next_cursor,
            has_more,
        }
    }
}

pub struct HistoryStore {
    doc: crate::store::DocHandle,
    lock: Mutex<()>,
    recording_io: Mutex<HashMap<crate::SessionId, Weak<Mutex<()>>>>,
    #[cfg(test)]
    write_pause: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            std::sync::mpsc::Receiver<()>,
        )>,
    >,
    learning_revision: AtomicU64,
    /// Clock used for retention pruning and recent-window checks.
    clock: Mutex<Arc<dyn Clock>>,
}

impl HistoryStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_scope(crate::store::Scope::data_dir(
            data_dir.as_ref().to_path_buf(),
        ))
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self::at_scope(crate::store::Scope::file(path))
    }

    fn at_scope(scope: crate::store::Scope) -> Self {
        Self {
            doc: crate::store::DocHandle::open(&scope, "history.json"),
            lock: Mutex::new(()),
            recording_io: Mutex::default(),
            #[cfg(test)]
            write_pause: Mutex::default(),
            learning_revision: AtomicU64::new(0),
            clock: Mutex::new(Arc::new(SystemClock)),
        }
    }

    /// Sync-gate identity of the history document.
    fn path(&self) -> &Path {
        self.doc.path()
    }

    /// Data directory backing this store, if it has one.
    fn data_dir(&self) -> Option<&Path> {
        let directory = self.doc.directory();
        (!directory.as_os_str().is_empty()).then_some(directory)
    }

    /// 把后端注入的时钟交给历史仓。同一个仓只会被后端组装一次。
    pub(crate) fn attach_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.lock().expect("history clock lock") = clock;
    }

    fn now_utc(&self) -> chrono::DateTime<chrono::Utc> {
        self.clock.lock().expect("history clock lock").now_utc()
    }

    /// Serializes a session's draft/checkpoint with terminal reconciliation. Never wait
    /// for this mutex while holding the backend state lock. Nothing is retained per
    /// completed recording: expired weak entries are swept on the next acquisition.
    pub(crate) fn recording_io(&self, id: crate::SessionId) -> Arc<Mutex<()>> {
        let mut gates = self
            .recording_io
            .lock()
            .expect("recording IO registry poisoned");
        gates.retain(|_, weak| weak.strong_count() != 0);
        if let Some(gate) = gates.get(&id).and_then(Weak::upgrade) {
            return gate;
        }
        let gate = Arc::new(Mutex::new(()));
        gates.insert(id, Arc::downgrade(&gate));
        gate
    }

    pub fn list(&self) -> Result<Vec<DictationSession>, BackendError> {
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub fn list_page(
        &self,
        before_id: Option<&str>,
        limit: usize,
    ) -> Result<HistoryPage, BackendError> {
        let _guard = self.lock_store()?;
        let cursor = before_id.filter(|id| !id.is_empty());
        let limit = limit.max(1);
        if !self.doc.is_legacy_fallback() {
            return self
                .doc
                .read(|conn| crate::store::history_rows::page(conn, cursor, limit));
        }
        let rows = self.read_locked()?;
        let total = rows.len();
        let start = cursor.map_or(0, |id| {
            rows.iter()
                .position(|row| row.id == id)
                .map_or(total, |i| i + 1)
        });
        Ok(HistoryPage::new(
            rows.into_iter().skip(start).collect(),
            total,
            limit,
        ))
    }

    /// Flush the database WAL without rewriting legacy migration evidence.
    pub fn compact(&self) -> Result<(), BackendError> {
        let _guard = self.lock_store()?;
        self.doc.read(|conn| {
            let busy: i64 = conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
                .map_err(|_| crate::persistence::persistence_error("checkpoint history"))?;
            if busy != 0 {
                return Err(crate::persistence::persistence_error(
                    "history checkpoint busy",
                ));
            }
            Ok(())
        })
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<DictationSession>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    /// Whole logical replacement deliberately bypasses both age and entry-count retention.
    pub(crate) fn sync_replace_all(
        &self,
        records: &[DictationSession],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        crate::persistence::guarded_write_for_sync(self.path(), permit, || {
            self.doc
                .store(|tx| crate::store::history_rows::replace_all(tx, records))
        })
    }

    pub fn append_with_retention(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed = self.write_locked(|tx| {
                    if session.source == HistorySource::QuickNote
                        && retention_days == 0
                        && max_entries.is_none()
                        && !crate::store::history_rows::ordinary_over_cap(tx, HISTORY_CAP)?
                    {
                        crate::store::history_rows::insert_front(tx, &session)?;
                        return Ok(Vec::new());
                    }
                    let mut meta = crate::store::history_rows::load_meta(tx)?;
                    let before_ids: Vec<String> = meta.iter().map(|row| row.id.clone()).collect();
                    let ask = session.source == HistorySource::Qa;
                    meta.insert(0, crate::store::history_rows::Meta::from_session(&session));
                    if ask {
                        retain_ask_history(&mut meta, retention_days, max_entries, self.now_utc());
                    } else {
                        retain_with_policy(&mut meta, retention_days, max_entries, self.now_utc());
                    }
                    let kept: std::collections::HashSet<_> =
                        meta.iter().map(|row| &row.id).collect();
                    let removed: Vec<String> = before_ids
                        .iter()
                        .filter(|id| !kept.contains(*id))
                        .cloned()
                        .collect();
                    let keep_new = kept.contains(&session.id);
                    crate::store::history_rows::delete_many(tx, &removed)?;
                    if keep_new {
                        crate::store::history_rows::insert_front(tx, &session)?;
                    }
                    Ok(removed)
                })?;
                self.cleanup_pruned_materials(&removed, &[]);
                Ok(())
            },
        )
    }

    /// Replace an in-progress record or append when none exists.
    pub fn upsert_with_retention(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let (before_ids, kept) = self.write_locked(|tx| {
                    let mut sessions = crate::store::history_rows::load_all(tx)?;
                    let before_ids: Vec<String> = sessions.iter().map(|s| s.id.clone()).collect();
                    if let Some(existing) = sessions.iter_mut().find(|item| item.id == session.id) {
                        let mut replacement = session;
                        if replacement.has_audio_recording.is_none() {
                            replacement.has_audio_recording = existing.has_audio_recording;
                        }
                        if replacement.references.is_empty() && !existing.references.is_empty() {
                            replacement.references = existing.references.clone();
                        }
                        *existing = replacement;
                    } else {
                        sessions.insert(0, session);
                    }
                    retain_with_policy(&mut sessions, retention_days, max_entries, self.now_utc());
                    crate::store::history_rows::apply_retained(tx, &sessions)?;
                    let kept: Vec<String> = sessions.iter().map(|row| row.id.clone()).collect();
                    Ok((before_ids, kept))
                })?;
                self.cleanup_pruned_materials(&before_ids, &kept);
                Ok(())
            },
        )
    }

    /// A long-ASR final updates only the recoverable fields, never a terminal row.
    pub(crate) fn save_recording_checkpoint(
        &self,
        entry: DictationSession,
        days: u32,
        cap: Option<u32>,
    ) -> Result<bool, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::LocalOnly,
            || {
                let _guard = self.lock_store()?;
                let (saved, removed) = self.write_locked(|tx| {
                    let mut removed = Vec::new();
                    if let Some(mut row) = crate::store::history_rows::by_id(tx, &entry.id)? {
                        if row.error_code.as_deref() != Some("recording") {
                            return Ok((false, removed));
                        }
                        row.raw_transcript = entry.raw_transcript;
                        row.duration_ms = entry.duration_ms;
                        crate::store::history_rows::update(tx, &row)?;
                    } else {
                        let mut rows = crate::store::history_rows::load_all(tx)?;
                        let before = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
                        rows.insert(0, entry);
                        retain_with_policy(&mut rows, days, cap, self.now_utc());
                        crate::store::history_rows::apply_retained(tx, &rows)?;
                        let kept: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
                        removed = before.into_iter().filter(|id| !kept.contains(id)).collect();
                    }
                    Ok((true, removed))
                })?;
                self.cleanup_pruned_materials(&removed, &[]);
                Ok(saved)
            },
        )
    }

    pub fn contains(&self, id: &str) -> Result<bool, BackendError> {
        let _guard = self.lock_store()?;
        if self.doc.is_legacy_fallback() {
            return Ok(self.read_locked()?.iter().any(|session| session.id == id));
        }
        self.doc
            .read(|conn| crate::store::history_rows::contains(conn, id))
    }

    pub fn read_entry(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        let _guard = self.lock_store()?;
        if !self.doc.is_legacy_fallback() {
            return self
                .doc
                .read(|conn| crate::store::history_rows::by_id(conn, id));
        }
        Ok(self
            .read_locked()?
            .into_iter()
            .find(|session| session.id == id))
    }

    pub fn recent_within_minutes(
        &self,
        minutes: u32,
    ) -> Result<Vec<DictationSession>, BackendError> {
        if minutes == 0 {
            return Ok(Vec::new());
        }
        let _guard = self.lock_store()?;
        let cutoff = self.now_utc() - chrono::Duration::minutes(i64::from(minutes));
        let cutoff_ms = cutoff.timestamp_millis();
        // Bounded indexed read (max 32 recent turns; polish uses at most 5 turns)
        // avoids deserializing all 200 historical rows twice per dictation.
        let sessions = self.doc.load_rows(&[], |conn| {
            crate::store::history_rows::load_recent_since(conn, cutoff_ms, 32)
        })?;
        Ok(sessions
            .into_iter()
            .take_while(|session| {
                chrono::DateTime::parse_from_rfc3339(&session.created_at)
                    .map(|time| time.with_timezone(&chrono::Utc) >= cutoff)
                    .unwrap_or(true)
            })
            .collect())
    }

    pub fn delete(&self, id: &str) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed = self.write_locked(|tx| crate::store::history_rows::delete(tx, id))?;
                let _ = removed;
                if let Some(data_dir) = self.data_dir() {
                    remove_history_materials(data_dir, id);
                }
                Ok(())
            },
        )
    }

    pub fn delete_reference_image(
        &self,
        id: &str,
        sequence: u32,
    ) -> Result<Option<DictationSession>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let (updated, removed_file) = self.write_locked(|tx| {
                    let mut sessions = crate::store::history_rows::load_all(tx)?;
                    let Some(slot) = sessions.iter_mut().find(|session| session.id == id) else {
                        return Ok((None, None));
                    };
                    let Some(reference) = slot
                        .references
                        .iter_mut()
                        .find(|reference| reference.sequence == sequence)
                    else {
                        return Ok((Some(slot.clone()), None));
                    };
                    let removed_file = reference.stored_file.take();
                    let updated = slot.clone();
                    if removed_file.is_some() {
                        crate::store::history_rows::update(tx, &updated)?;
                    }
                    Ok((Some(updated), removed_file))
                })?;
                if let (Some(data_dir), Some(file_name)) = (self.data_dir(), removed_file) {
                    if let Some(path) = history_material_file_path(data_dir, id, &file_name) {
                        let _ = fs::remove_file(&path);
                        if let Some(parent) = path.parent() {
                            let _ = fs::remove_dir(parent);
                        }
                    }
                }
                Ok(updated)
            },
        )
    }

    pub fn update_entry(&self, updated: DictationSession) -> Result<bool, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.write_locked(|tx| {
                    if !crate::store::history_rows::load_meta(tx)?
                        .iter()
                        .any(|row| row.id == updated.id)
                    {
                        return Ok(false);
                    }
                    crate::store::history_rows::update(tx, &updated)?;
                    Ok(true)
                })
            },
        )
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        self.clear_with_removed_ids().map(|_| ())
    }

    pub(crate) fn clear_with_removed_ids(&self) -> Result<Vec<String>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                // "quick_note" is the serialized `HistorySource::QuickNote` spelling.
                let removed_ids = self.write_locked(|tx| {
                    crate::store::history_rows::delete_except_source(tx, "quick_note")
                })?;
                if let Some(data_dir) = self.data_dir() {
                    for id in &removed_ids {
                        remove_history_materials(data_dir, id);
                    }
                }
                Ok(removed_ids)
            },
        )
    }

    fn cleanup_pruned_materials(&self, before_ids: &[String], kept: &[String]) {
        let Some(data_dir) = self.data_dir() else {
            return;
        };
        for id in before_ids {
            if !kept.iter().any(|kept_id| kept_id == id) {
                remove_history_materials(data_dir, id);
            }
        }
    }

    /// Execute source validation and its sink under the history write lock.
    pub(crate) fn with_learning_source<T>(
        &self,
        id: &str,
        expected: Option<u64>,
        operation: impl FnOnce(&DictationSession, u64) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let _guard = self
            .lock_store()
            .map_err(|_| BackendError::new(BackendErrorCode::Internal, "learningStoreFailed"))?;
        let revision = self.learning_revision.load(Ordering::Acquire);
        if expected.is_some_and(|value| value != revision) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "learningSourceExpired",
            ));
        }
        let records = self
            .read_locked()
            .map_err(|_| BackendError::new(BackendErrorCode::Internal, "learningStoreFailed"))?;
        let entry = records.iter().find(|entry| entry.id == id).ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired")
        })?;
        operation(entry, revision)
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "history store lock poisoned")
        })
    }

    fn read_locked(&self) -> Result<Vec<DictationSession>, BackendError> {
        self.doc
            .load_rows(&[], crate::store::history_rows::load_all)
    }

    #[cfg(test)]
    pub(crate) fn pause_next_recording_write(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (entered, wait) = tokio::sync::oneshot::channel();
        let (release, pause) = std::sync::mpsc::channel();
        *self.write_pause.lock().unwrap() = Some((entered, pause));
        (wait, release)
    }

    fn write_locked<T>(
        &self,
        write: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        #[cfg(test)]
        if let Some((entered, pause)) = self.write_pause.lock().unwrap().take() {
            let _ = entered.send(());
            // A failed assertion / dropped test must not strand the worker.
            let _ = pause.recv_timeout(std::time::Duration::from_secs(8));
        }
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        self.doc.store(write)
    }
}

/// Ordering keys the retention policy needs, shared by rows and sessions.
pub(crate) trait RetentionRow {
    fn created_at(&self) -> &str;
    fn source(&self) -> HistorySource;
    fn error_code(&self) -> Option<&str>;
}

impl RetentionRow for crate::store::history_rows::Meta {
    fn created_at(&self) -> &str {
        &self.created_at
    }
    fn source(&self) -> HistorySource {
        self.source
    }
    fn error_code(&self) -> Option<&str> {
        self.error_code.as_deref()
    }
}

impl RetentionRow for DictationSession {
    fn created_at(&self) -> &str {
        &self.created_at
    }
    fn source(&self) -> HistorySource {
        self.source
    }
    fn error_code(&self) -> Option<&str> {
        self.error_code.as_deref()
    }
}

fn retain_with_policy<T: RetentionRow>(
    sessions: &mut Vec<T>,
    retention_days: u32,
    max_entries: Option<u32>,
    now: chrono::DateTime<chrono::Utc>,
) {
    if retention_days > 0 {
        let cutoff = now - chrono::Duration::days(i64::from(retention_days));
        sessions.retain(|session| {
            matches!(
                session.source(),
                HistorySource::QuickNote | HistorySource::Qa
            ) || matches!(
                session.error_code(),
                Some("recording" | "selectionProcessing")
            ) || chrono::DateTime::parse_from_rfc3339(session.created_at())
                .map(|time| time.with_timezone(&chrono::Utc) >= cutoff)
                .unwrap_or(true)
        });
    }
    let cap = max_entries
        .map(|count| (count as usize).clamp(5, HISTORY_CAP))
        .unwrap_or(HISTORY_CAP);
    let mut ordinary_seen = 0usize;
    sessions.retain(|session| {
        if matches!(
            session.source(),
            HistorySource::QuickNote | HistorySource::Qa
        ) || matches!(
            session.error_code(),
            Some("recording" | "selectionProcessing")
        ) {
            true
        } else {
            ordinary_seen += 1;
            ordinary_seen <= cap
        }
    });
}

fn retain_ask_history<T: RetentionRow>(
    sessions: &mut Vec<T>,
    retention_days: u32,
    max_entries: Option<u32>,
    now: chrono::DateTime<chrono::Utc>,
) {
    let cutoff =
        (retention_days > 0).then(|| now - chrono::Duration::days(i64::from(retention_days)));
    let cap = max_entries
        .map(|count| (count as usize).clamp(5, HISTORY_CAP))
        .unwrap_or(HISTORY_CAP);
    let mut seen = 0;
    sessions.retain(|session| {
        if session.source() != HistorySource::Qa {
            return true;
        }
        if cutoff.is_some_and(|cutoff| {
            chrono::DateTime::parse_from_rfc3339(session.created_at())
                .is_ok_and(|time| time.with_timezone(&chrono::Utc) < cutoff)
        }) {
            return false;
        }
        seen += 1;
        seen <= cap
    });
}

// Read-only compatibility for snapshots written by the pre-SQLite history store.
const WAL_HEADER_MAGIC: &[u8; 4] = b"OLW1";
const WAL_VERSION: u32 = 1;
const WAL_HEADER_LEN: usize = 20;
const WAL_FRAME_MAGIC: &[u8; 2] = b"OP";
const WAL_FRAME_HEADER_LEN: usize = 10;
const WAL_MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum HistoryWalOp {
    Append {
        session: Box<DictationSession>,
        retention_days: u32,
        max_entries: Option<u32>,
        now: String,
    },
    Upsert {
        session: Box<DictationSession>,
        retention_days: u32,
        max_entries: Option<u32>,
        now: String,
    },
    Checkpoint {
        entry: Box<DictationSession>,
        retention_days: u32,
        max_entries: Option<u32>,
        now: String,
    },
    Update {
        session: Box<DictationSession>,
    },
    Delete {
        id: String,
    },
    ClearOrdinary,
}

fn decode_wal_header(bytes: &[u8]) -> Option<(u64, u32)> {
    if bytes.len() < WAL_HEADER_LEN || &bytes[0..4] != WAL_HEADER_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if version != WAL_VERSION {
        return None;
    }
    let snapshot_len = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let snapshot_crc32 = u32::from_le_bytes(bytes[16..20].try_into().ok()?);
    Some((snapshot_len, snapshot_crc32))
}

pub(crate) fn replay_legacy_wal(
    rows: &mut Vec<DictationSession>,
    snapshot: &[u8],
    bytes: &[u8],
) -> Result<(), BackendError> {
    use crate::persistence::{crc32, persistence_error};
    if bytes.len() < WAL_HEADER_LEN {
        return Ok(());
    }
    let base =
        decode_wal_header(bytes).ok_or_else(|| persistence_error("invalid history WAL header"))?;
    if base != (snapshot.len() as u64, crc32(snapshot)) {
        return Ok(());
    }
    let parse_now = |stamp: &str| {
        chrono::DateTime::parse_from_rfc3339(stamp)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .map_err(|_| persistence_error("invalid history WAL timestamp"))
    };
    let mut offset = WAL_HEADER_LEN;
    while offset + WAL_FRAME_HEADER_LEN <= bytes.len() {
        if &bytes[offset..offset + 2] != WAL_FRAME_MAGIC {
            break;
        }
        let len =
            u32::from_le_bytes(bytes[offset + 2..offset + 6].try_into().unwrap_or([0; 4])) as usize;
        let expected_crc =
            u32::from_le_bytes(bytes[offset + 6..offset + 10].try_into().unwrap_or([0; 4]));
        let payload_start = offset + WAL_FRAME_HEADER_LEN;
        let Some(payload_end) = payload_start.checked_add(len) else {
            break;
        };
        if len > WAL_MAX_FRAME_BYTES || payload_end > bytes.len() {
            // Torn write at crash boundary: stop cleanly at last valid frame.
            break;
        }
        let payload = &bytes[payload_start..payload_end];
        if crc32(payload) != expected_crc {
            break;
        }
        let op: HistoryWalOp = serde_json::from_slice(payload)
            .map_err(|_| persistence_error("decode history WAL operation"))?;
        match op {
            HistoryWalOp::Append {
                session,
                retention_days,
                max_entries,
                now,
            } => {
                let ask = session.source == HistorySource::Qa;
                rows.insert(0, *session);
                if ask {
                    retain_ask_history(rows, retention_days, max_entries, parse_now(&now)?);
                } else {
                    retain_with_policy(rows, retention_days, max_entries, parse_now(&now)?);
                }
            }
            HistoryWalOp::Upsert {
                mut session,
                retention_days,
                max_entries,
                now,
            } => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == session.id) {
                    if session.has_audio_recording.is_none() {
                        session.has_audio_recording = row.has_audio_recording;
                    }
                    if session.references.is_empty() {
                        session.references = std::mem::take(&mut row.references);
                    }
                    *row = *session;
                } else {
                    rows.insert(0, *session);
                }
                retain_with_policy(rows, retention_days, max_entries, parse_now(&now)?);
            }
            HistoryWalOp::Checkpoint {
                entry,
                retention_days,
                max_entries,
                now,
            } => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == entry.id) {
                    if row.error_code.as_deref() == Some("recording") {
                        row.raw_transcript = entry.raw_transcript;
                        row.duration_ms = entry.duration_ms;
                    }
                } else {
                    rows.insert(0, *entry);
                    retain_with_policy(rows, retention_days, max_entries, parse_now(&now)?);
                }
            }
            HistoryWalOp::Update { session } => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == session.id) {
                    *row = *session;
                }
            }
            HistoryWalOp::Delete { id } => rows.retain(|row| row.id != id),
            HistoryWalOp::ClearOrdinary => {
                rows.retain(|row| row.source == HistorySource::QuickNote)
            }
        }
        offset = payload_end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{HistoryInsertStatus, HistorySource, PolishMode};

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "openless-history-{label}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            crate::fs_ops::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn store(&self) -> HistoryStore {
            HistoryStore::at_data_dir(&self.0)
        }

        fn write(&self, name: &str, contents: &[u8]) {
            crate::fs_ops::write(self.0.join(name), contents).unwrap();
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = crate::fs_ops::remove_dir_all(&self.0);
        }
    }

    fn session(id: &str, created_at: String) -> DictationSession {
        DictationSession {
            id: id.into(),
            created_at,
            source: HistorySource::Voice,
            raw_transcript: "raw".into(),
            asr_transcript: None,
            final_text: "final".into(),
            mode: PolishMode::Light,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            insert_status: HistoryInsertStatus::Inserted,
            error_code: None,
            duration_ms: Some(1000),
            dictionary_entry_count: None,
            has_audio_recording: None,
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: None,
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        }
    }

    #[test]
    fn legacy_wal_import_recovers_complete_frames_once_and_keeps_snapshot_evidence() {
        use crate::persistence::crc32;
        let temp = Temp::new("wal-import");
        let now = chrono::Utc::now().to_rfc3339();
        let snapshot = serde_json::to_vec(&[session("old", now.clone())]).unwrap();
        temp.write("history.json", &snapshot);
        let payload = serde_json::to_vec(&HistoryWalOp::Append {
            session: Box::new(session("new", now.clone())),
            retention_days: 0,
            max_entries: None,
            now,
        })
        .unwrap();
        let mut wal = b"OLW1".to_vec();
        wal.extend_from_slice(&1u32.to_le_bytes());
        wal.extend_from_slice(&(snapshot.len() as u64).to_le_bytes());
        wal.extend_from_slice(&crc32(&snapshot).to_le_bytes());
        wal.extend_from_slice(b"OP");
        wal.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        wal.extend_from_slice(&crc32(&payload).to_le_bytes());
        wal.extend_from_slice(&payload);
        wal.extend_from_slice(b"OPpartial");
        temp.write("history.json.wal", &wal);
        let store = temp.store();
        let first = store.list_page(None, 1).unwrap();
        assert_eq!(first.total_count, 2);
        assert_eq!(first.next_cursor.as_deref(), Some("new"));
        let last = store.list_page(first.next_cursor.as_deref(), 1).unwrap();
        assert_eq!(last.items[0].id, "old");
        assert!(!last.has_more);
        store.delete("new").unwrap();
        store.compact().unwrap();
        drop(store);
        assert!(!temp.store().contains("new").unwrap());
        assert_eq!(
            fs::read(temp.0.join("history.json.migrated.bak")).unwrap(),
            snapshot
        );
        assert_eq!(fs::read(temp.0.join("history.json.wal")).unwrap(), wal);
    }

    #[test]
    fn legacy_selection_history_keeps_the_full_original_separate_from_the_result() {
        let temp = Temp::new("legacy-selection");
        let original = format!(
            " \t{} LEGACY_MIDDLE {}\n ",
            "字".repeat(9000),
            "尾".repeat(9000)
        );
        let mut row = session("legacy-selection", chrono::Utc::now().to_rfc3339());
        row.source = HistorySource::SelectionPolish;
        row.raw_transcript = original.clone();
        row.final_text = "existing result".into();
        let mut legacy = serde_json::to_value(&row).unwrap();
        for field in [
            "asrTranscript",
            "polishSource",
            "pipelineMode",
            "hasAudioRecording",
        ] {
            legacy.as_object_mut().unwrap().remove(field);
        }
        temp.write("history.json", &serde_json::to_vec(&vec![legacy]).unwrap());
        let store = temp.store();
        let mut read = store.list().unwrap().remove(0);
        assert_eq!(read.raw_transcript, original);
        assert_eq!(read.final_text, "existing result");
        read.final_text = "new result".into();
        store.update_entry(read).unwrap();
        let read = store.list().unwrap();
        assert_eq!(read[0].raw_transcript, original);
        assert_eq!(read[0].final_text, "new result");
    }

    #[test]
    fn legacy_quick_note_history_survives_read_and_append() {
        let temp = Temp::new("legacy-history");
        let mut legacy =
            serde_json::to_value(session("legacy", chrono::Utc::now().to_rfc3339())).unwrap();
        legacy["source"] = "quick_note".into();
        temp.write("history.json", &serde_json::to_vec(&vec![legacy]).unwrap());
        let store = temp.store();
        assert_eq!(store.list().unwrap()[0].source, HistorySource::QuickNote);
        assert!(
            temp.0.join("history.json.migrated.bak").is_file(),
            "reading must not delete the legacy evidence"
        );
        store
            .append_with_retention(session("new", chrono::Utc::now().to_rfc3339()), 0, None)
            .unwrap();
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].source, HistorySource::QuickNote);
        assert_eq!(entries[1].raw_transcript, "raw");
        let persisted = crate::store::document_json(&temp.0, "history.json").unwrap();
        assert_eq!(persisted[1]["source"], "quick_note");
    }

    #[test]
    fn append_orders_caps_and_filters_retention() {
        let temp = Temp::new("cap");
        let store = temp.store();
        let old = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
        store
            .append_with_retention(session("old", old), 0, None)
            .unwrap();
        for index in 0..7 {
            store
                .append_with_retention(
                    session(&format!("new-{index}"), chrono::Utc::now().to_rfc3339()),
                    7,
                    Some(5),
                )
                .unwrap();
        }
        let sessions = store.list().unwrap();
        assert_eq!(sessions.len(), 5);
        assert_eq!(sessions[0].id, "new-6");
        assert!(sessions.iter().all(|session| session.id != "old"));
    }

    #[test]
    fn retention_follows_the_injected_clock_instead_of_the_wall_clock() {
        let temp = Temp::new("clock");
        let store = temp.store();
        let fixed = chrono::DateTime::parse_from_rfc3339("2026-08-28T12:34:56+00:00")
            .unwrap()
            .with_timezone(&chrono::Utc);
        store.attach_clock(Arc::new(crate::testing::FixedClock::new(
            fixed,
            fixed.date_naive(),
        )));

        store
            .append_with_retention(session("kept", fixed.to_rfc3339()), 30, Some(20))
            .unwrap();
        assert_eq!(
            store.list().unwrap().len(),
            1,
            "a fresh entry is never stale"
        );
        assert_eq!(
            store.recent_within_minutes(5).unwrap().len(),
            1,
            "the polish context window reads the same clock"
        );

        let stale = (fixed - chrono::Duration::days(31)).to_rfc3339();
        store
            .append_with_retention(session("stale", stale), 30, None)
            .unwrap();
        let ids: Vec<String> = store
            .list()
            .unwrap()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, vec!["kept".to_string()]);
    }

    #[test]
    fn update_delete_clear_and_recent_queries_are_stable() {
        let temp = Temp::new("update");
        let store = temp.store();
        let mut entry = session("one", chrono::Utc::now().to_rfc3339());
        store.append_with_retention(entry.clone(), 0, None).unwrap();
        assert_eq!(store.recent_within_minutes(5).unwrap(), vec![entry.clone()]);
        entry.final_text = "updated".into();
        assert!(store.update_entry(entry.clone()).unwrap());
        assert_eq!(store.list().unwrap(), vec![entry]);
        store.delete("one").unwrap();
        store.delete("missing").unwrap();
        assert!(store.list().unwrap().is_empty());
        store.clear().unwrap();
        assert!(store.recent_within_minutes(0).unwrap().is_empty());
    }

    #[test]
    fn quick_notes_survive_ordinary_history_cap() {
        let temp = Temp::new("quick-note-cap");
        let store = temp.store();
        let mut note = session("quick", chrono::Utc::now().to_rfc3339());
        note.source = HistorySource::QuickNote;
        store.append_with_retention(note, 1, Some(5)).unwrap();
        for index in 0..8 {
            store
                .append_with_retention(
                    session(
                        &format!("ordinary-{index}"),
                        chrono::Utc::now().to_rfc3339(),
                    ),
                    1,
                    Some(5),
                )
                .unwrap();
        }
        let sessions = store.list().unwrap();
        assert!(sessions.iter().any(|entry| entry.id == "quick"));
        assert_eq!(
            sessions
                .iter()
                .filter(|entry| entry.source == HistorySource::Voice)
                .count(),
            5
        );
    }

    #[test]
    fn clearing_ordinary_history_preserves_quick_notes() {
        let temp = Temp::new("quick-note-clear");
        let store = temp.store();
        store
            .append_with_retention(
                session("ordinary", chrono::Utc::now().to_rfc3339()),
                0,
                None,
            )
            .unwrap();
        let mut note = session("quick", chrono::Utc::now().to_rfc3339());
        note.source = HistorySource::QuickNote;
        store.append_with_retention(note, 0, None).unwrap();
        store.clear().unwrap();
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "quick");
    }

    #[test]
    fn upsert_preserves_an_existing_archived_audio_flag_when_update_omits_it() {
        let temp = Temp::new("audio-flag");
        let store = temp.store();
        let mut original = session("audio", chrono::Utc::now().to_rfc3339());
        original.has_audio_recording = Some(true);
        store.append_with_retention(original, 0, None).unwrap();
        let mut replacement = session("audio", chrono::Utc::now().to_rfc3339());
        replacement.has_audio_recording = None;
        store.upsert_with_retention(replacement, 0, None).unwrap();
        assert_eq!(store.list().unwrap()[0].has_audio_recording, Some(true));
    }

    #[test]
    fn archive_history_references_stores_live_images_keeps_deleted_placeholders_and_cleans_up() {
        let root = std::env::temp_dir().join(format!(
            "openless-history-materials-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let staging = root.join("staging");
        crate::fs_ops::create_dir_all(&staging).unwrap();
        let live_image = staging.join("copy1.png");
        crate::fs_ops::write(&live_image, b"\x89PNG\r\n\x1a\nfake-image").unwrap();
        let deleted_image = staging.join("copy2.png");
        let text_file = staging.join("copy3.txt");
        crate::fs_ops::write(&text_file, b"copied snippet").unwrap();

        let reference =
            |kind: ReferenceKind, sequence: u32, path: std::path::PathBuf, name: &str| Reference {
                kind,
                elapsed_ms: sequence as u64 * 100,
                sequence,
                path,
                source: "clipboard".into(),
                size: 18,
                name: name.into(),
                original_url: None,
                inline: None,
                transcript_chars: Some(4),
                original_only: false,
            };
        let mut refs = vec![
            reference(
                ReferenceKind::ClipboardImage,
                1,
                live_image.clone(),
                "Copied image 1",
            ),
            reference(ReferenceKind::ClipboardText, 2, text_file, "Copied text 2"),
            reference(
                ReferenceKind::ClipboardImage,
                3,
                deleted_image,
                "Copied image 3",
            ),
        ];
        refs[1].inline = Some("copied snippet".into());

        let data_dir = root.join("data");
        let session_id = uuid::Uuid::new_v4().to_string();
        let archived = archive_history_references(&data_dir, &session_id, &refs);
        assert_eq!(archived.len(), 3);
        assert_eq!(archived[0].kind, HistoryReferenceKind::Image);
        assert_eq!(archived[0].image_index, Some(1));
        assert_eq!(archived[0].stored_file.as_deref(), Some("image-1.png"));
        let stored_path =
            history_material_file_path(&data_dir, &session_id, "image-1.png").unwrap();
        assert!(stored_path.is_file());
        assert_eq!(archived[1].kind, HistoryReferenceKind::Text);
        assert_eq!(archived[1].text.as_deref(), Some("copied snippet"));
        assert_eq!(archived[2].kind, HistoryReferenceKind::Image);
        assert_eq!(archived[2].image_index, Some(2));
        assert_eq!(archived[2].stored_file, None);

        crate::fs_ops::remove_file(&live_image).unwrap();
        assert!(stored_path.is_file());

        let store = HistoryStore::at_data_dir(&data_dir);
        let mut entry = session(&session_id, chrono::Utc::now().to_rfc3339());
        entry.references = archived;
        store.append_with_retention(entry, 0, None).unwrap();

        let updated = store
            .delete_reference_image(&session_id, 1)
            .unwrap()
            .expect("entry exists");
        assert_eq!(updated.references[0].image_index, Some(1));
        assert_eq!(updated.references[0].stored_file, None);
        assert!(!stored_path.exists());

        let _ = crate::fs_ops::remove_dir_all(&root);
    }
}
