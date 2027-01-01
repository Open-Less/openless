//! Newest-first dictation history with retention and count caps.

mod input;
pub mod record;
mod recording_cleanup;
pub mod report;
pub(crate) mod recovery;
pub const HISTORY_WRITE_WARNING: &str = "无法确认本次输入已保存到历史记录。";
pub const UNSAVED_DICTATION: &str = "unsaved_dictation";
pub(crate) use input::InputHistory;

use std::collections::HashMap;
use crate::fs_ops as fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::config::{Clock, SystemClock};
use crate::dictation_references::{self, Reference, ReferenceKind};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::atomic_write;
use crate::types::{DictationSession, HistoryReference, HistoryReferenceKind};

pub use openless_domain::history::HISTORY_CAP;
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
    if fs::symlink_metadata(history_materials_root(data_dir)).is_ok_and(|m| m.is_dir())
        && fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
    {
        let _ = fs::remove_dir_all(&dir);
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

    /// Bind the same clock used by retention and query time windows.
    pub(crate) fn attach_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.lock().expect("history clock lock") = clock;
    }

    fn now_utc(&self) -> jiff::Timestamp {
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

    /// Read-only UI projection. Sync and backup callers require a complete list.
    pub(crate) fn list_visible(&self) -> Result<Vec<DictationSession>, BackendError> {
        use crate::store::history_rows;
        let _guard = self.lock_store()?;
        self.doc.load_rows(&[], |conn| {
            history_rows::sessions(conn, history_rows::View::Display)
        })
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::local_store::gate::ExclusivePermit,
    ) -> Result<Vec<DictationSession>, BackendError> {
        crate::local_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    /// Whole logical replacement deliberately bypasses both age and entry-count retention.
    pub(crate) fn sync_replace_all(
        &self,
        records: &[DictationSession],
        permit: &crate::local_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::local_store::gate::require_exclusive(self.path(), permit)?;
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
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed = self.write_locked(|tx| {
                    write_with_retention(
                        tx,
                        &session,
                        None,
                        retention_days,
                        max_entries,
                        self.now_utc(),
                    )
                })?;
                self.cleanup_pruned_materials(&removed);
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
        let mut session = session;
        self.upsert_delivery(&mut session, retention_days, max_entries)
    }

    pub(crate) fn upsert_delivery(
        &self,
        replacement: &mut DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed = self.write_locked(|tx| {
                    let existing = crate::store::history_rows::load_by_id(tx, &replacement.id)?;
                    if let Some(previous) = existing.as_ref() {
                        if replacement.has_audio_recording.is_none() {
                            replacement.has_audio_recording = previous.has_audio_recording;
                        }
                        if replacement.references.is_empty() {
                            replacement.references.clone_from(&previous.references);
                        }
                    }
                    write_with_retention(
                        tx,
                        replacement,
                        existing.as_ref(),
                        retention_days,
                        max_entries,
                        self.now_utc(),
                    )
                })?;
                self.cleanup_pruned_materials(&removed);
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
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let (saved, removed) = self.write_locked(|tx| {
                    if let Some(mut row) = crate::store::history_rows::load_by_id(tx, &entry.id)? {
                        if row.error_code.as_deref() != Some("recording") {
                            return Ok((false, Vec::new()));
                        }
                        if row.raw_transcript != entry.raw_transcript
                            || row.duration_ms != entry.duration_ms
                        {
                            row.raw_transcript = entry.raw_transcript;
                            row.duration_ms = entry.duration_ms;
                            crate::store::history_rows::update(tx, &row)?;
                        }
                        return Ok((true, Vec::new()));
                    }
                    let removed =
                        write_with_retention(tx, &entry, None, days, cap, self.now_utc())?;
                    Ok((true, removed))
                })?;
                self.cleanup_pruned_materials(&removed);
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
        self.read_entry_locked(id)
    }

    fn read_entry_locked(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        if self.doc.is_legacy_fallback() {
            return Ok(self
                .read_locked()?
                .into_iter()
                .find(|session| session.id == id));
        }
        self.doc
            .read(|conn| crate::store::history_rows::load_by_id(conn, id))
    }

    pub fn recent_within_minutes(
        &self,
        minutes: u32,
    ) -> Result<Vec<DictationSession>, BackendError> {
        if minutes == 0 {
            return Ok(Vec::new());
        }
        let _guard = self.lock_store()?;
        let cutoff = self
            .now_utc()
            .checked_sub(jiff::SignedDuration::from_mins(i64::from(minutes)))
            .unwrap_or(jiff::Timestamp::MIN);
        let cutoff_ms = crate::timestamps::epoch_millis(cutoff);
        // Bounded indexed read (max 32 recent turns; polish uses at most 5 turns)
        // avoids deserializing all 200 historical rows twice per dictation.
        let sessions = self.doc.load_rows(&[], |conn| {
            use crate::store::history_rows;
            history_rows::sessions(
                conn,
                history_rows::View::Recent {
                    cutoff_ms,
                    limit: 32,
                },
            )
        })?;
        Ok(sessions
            .into_iter()
            .take_while(|session| {
                crate::timestamps::parse_timestamp(&session.created_at)
                    .map(|time| time >= cutoff)
                    .unwrap_or(true)
            })
            .collect())
    }

    pub fn delete(&self, id: &str) -> Result<bool, BackendError> {
        self.delete_with_cleanup(id, false)
    }

    pub(crate) fn delete_with_cleanup(
        &self,
        id: &str,
        remove_audio: bool,
    ) -> Result<bool, BackendError> {
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed = self.write_locked(|tx| {
                    let removed = crate::store::history_rows::delete(tx, id)?;
                    if remove_audio && removed > 0 {
                        recording_cleanup::enqueue(tx, id)?;
                    }
                    Ok(removed)
                })?;
                if removed > 0 {
                    if let Some(data_dir) = self.data_dir() {
                        remove_history_materials(data_dir, id);
                    }
                }
                Ok(removed > 0)
            },
        )
    }

    pub fn delete_reference_image(
        &self,
        id: &str,
        sequence: u32,
    ) -> Result<Option<DictationSession>, BackendError> {
        self.delete_reference_image_checked(id, sequence, None)
    }

    pub(crate) fn delete_reference_image_checked(
        &self,
        id: &str,
        sequence: u32,
        expected: Option<&HistoryReference>,
    ) -> Result<Option<DictationSession>, BackendError> {
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let (updated, removed_file) = self.write_locked(|tx| {
                    let Some(mut slot) = crate::store::history_rows::load_by_id(tx, id)? else {
                        return Ok((None, None));
                    };
                    let Some(reference) = slot
                        .references
                        .iter_mut()
                        .find(|reference| reference.sequence == sequence)
                    else {
                        return Ok((Some(slot), None));
                    };
                    // A confirmation may outlive replacement of the same sequence.
                    if expected.is_some_and(|old| old != reference) {
                        return Err(BackendError::new(
                            BackendErrorCode::Busy,
                            "history attachment changed since it was opened",
                        ));
                    }
                    let removed_file = reference.stored_file.take();
                    if removed_file.is_some() {
                        crate::store::history_rows::update(tx, &slot)?;
                    }
                    Ok((Some(slot), removed_file))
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
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.write_locked(|tx| {
                    if crate::store::history_rows::load_by_id(tx, &updated.id)?.is_none() {
                        return Ok(false);
                    }
                    crate::store::history_rows::update(tx, &updated)?;
                    Ok(true)
                })
            },
        )
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        self.clear_with_removed_ids(false).map(|_| ())
    }

    pub(crate) fn clear_with_removed_ids(
        &self,
        remove_audio: bool,
    ) -> Result<Vec<String>, BackendError> {
        crate::local_store::gate::with_registered_mutation(
            self.path(),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let removed_ids = self.write_locked(|tx| {
                    use crate::store::history_rows;
                    let mut removed = Vec::new();
                    for row in history_rows::load_meta(tx)? {
                        if row
                            .source
                            .is_some_and(|source| source != crate::types::HistorySource::QuickNote)
                            && history_rows::verified_for_removal(tx, &row)?
                        {
                            removed.push(row.id);
                        }
                    }
                    history_rows::delete_many(tx, &removed)?;
                    if remove_audio {
                        for id in &removed {
                            recording_cleanup::enqueue(tx, id)?;
                        }
                    }
                    Ok(removed)
                })?;
                self.cleanup_pruned_materials(&removed_ids);
                Ok(removed_ids)
            },
        )
    }

    fn cleanup_pruned_materials(&self, removed_ids: &[String]) {
        let Some(data_dir) = self.data_dir() else {
            return;
        };
        for id in removed_ids {
            remove_history_materials(data_dir, id);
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
        let entry = self
            .read_entry_locked(id)
            .map_err(|_| BackendError::new(BackendErrorCode::Internal, "learningStoreFailed"))?
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired")
            })?;
        operation(&entry, revision)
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

/// Keep the target's existing position on update. An insert considers the
/// new row first. No unrelated transcript or reference payload is decoded.
fn write_with_retention(
    tx: &rusqlite::Transaction<'_>,
    session: &DictationSession,
    previous: Option<&DictationSession>,
    days: u32,
    max_entries: Option<u32>,
    now: jiff::Timestamp,
) -> Result<Vec<String>, BackendError> {
    use crate::store::history_rows;
    use openless_domain::history::Retention;

    let mut rows = history_rows::load_meta(tx)?;
    let target = history_rows::Meta::from_session(session);
    if previous.is_some() {
        let slot = rows
            .iter_mut()
            .find(|row| row.id == session.id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::Persistence, "missing history row")
            })?;
        *slot = target;
    } else {
        if rows.iter().any(|row| row.id == session.id) {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "duplicate history entry",
            ));
        }
        rows.insert(0, target);
    }
    let mut policy = Retention::for_write(session.source, max_entries);
    let cutoff = if days == 0 {
        None
    } else {
        now.checked_sub(jiff::SignedDuration::from_hours(i64::from(days) * 24))
            .ok()
    };
    let mut removed = Vec::new();
    let mut keep_target = false;
    for row in rows {
        let expired = cutoff.is_some_and(|limit| {
            crate::timestamps::parse_timestamp(&row.created_at).is_some_and(|time| time < limit)
        });
        let keep = policy.keep_next(row.source, row.error_code.as_deref(), expired);
        if row.id == session.id {
            keep_target = keep;
            if previous.is_none() {
                continue;
            }
        }
        // An existing target has already been read losslessly in this transaction.
        if !keep && (row.id == session.id || history_rows::verified_for_removal(tx, &row)?) {
            removed.push(row.id);
        }
    }

    history_rows::delete_many(tx, &removed)?;
    if keep_target {
        match previous {
            None => history_rows::insert_front(tx, session)?,
            Some(old) if old != session => history_rows::update(tx, session)?,
            Some(_) => {}
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests;
