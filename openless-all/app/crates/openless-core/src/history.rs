//! Newest-first dictation history with retention and count caps.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::{Clock, SystemClock};
use crate::dictation_references::{self, Reference, ReferenceKind};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::{atomic_write, persistence_error};
use crate::types::{DictationSession, HistoryReference, HistoryReferenceKind, HistorySource};

pub const HISTORY_CAP: usize = 200;
const HISTORY_MATERIALS_DIR: &str = "history-materials";
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp", "heic"];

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
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > dictation_references::MAX_BYTES
    {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(source)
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    atomic_write(&dest, &bytes).ok()?;
    Some(file_name)
}

/// Snapshot copied references into persistent history records.
/// Images that still exist on disk are archived under `<data_dir>/history-materials/<session_id>/`;
/// images that were already deleted are recorded without `stored_file` so History renders only the
/// numbered placeholder (e.g. "图片一").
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

pub struct HistoryStore {
    path: PathBuf,
    lock: Mutex<()>,
    recording_io: Mutex<HashMap<crate::SessionId, Weak<Mutex<()>>>>,
    #[cfg(test)]
    write_pause: Mutex<Option<(tokio::sync::oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    learning_revision: AtomicU64,
    /// 保留裁剪和「最近 N 分钟」都只认这一个时钟，而不是各自去读
    /// `chrono::Utc::now()`：后者会让注入固定时钟的后端（测试、回放）里
    /// `created_at` 与裁剪依据分成两套时间，条目可能在写入的瞬间就超期。
    /// `BackendRepositories::open` 时还不知道时钟来源，所以由后端随后用
    /// `attach_clock` 补上；没补就是系统时钟。
    clock: Mutex<Arc<dyn Clock>>,
}

impl HistoryStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_path(data_dir.as_ref().join("history.json"))
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
            recording_io: Mutex::default(),
            #[cfg(test)]
            write_pause: Mutex::default(),
            learning_revision: AtomicU64::new(0),
            clock: Mutex::new(Arc::new(SystemClock)),
        }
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

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<DictationSession>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let _guard = self.lock_store()?;
        crate::persistence::read_lossless_rows(&self.path, &[])
    }

    /// Whole logical replacement deliberately bypasses both age and entry-count retention.
    pub(crate) fn sync_replace_all(
        &self,
        records: &[DictationSession],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let _guard = self.lock_store()?;
        let bytes = serde_json::to_vec_pretty(records)
            .map_err(|_| persistence_error("encode restored history"))?;
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        crate::persistence::atomic_write_for_sync(&self.path, &bytes, permit)
    }

    pub fn append_with_retention(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut sessions = self.read_locked()?;
                let before_ids: Vec<String> = sessions.iter().map(|s| s.id.clone()).collect();
                let ask = session.source == HistorySource::Qa;
                sessions.insert(0, session);
                if ask {
                    retain_ask_history(&mut sessions, retention_days, max_entries, self.now_utc());
                } else {
                    retain_with_policy(&mut sessions, retention_days, max_entries, self.now_utc());
                }
                self.write_locked(&sessions)?;
                self.cleanup_pruned_materials(&before_ids, &sessions);
                Ok(())
            },
        )
    }

    /// Replace an in-progress record when its terminal result arrives, or
    /// append it when no provisional record exists (legacy/recovery path).
    pub fn upsert_with_retention(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut sessions = self.read_locked()?;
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
                self.write_locked(&sessions)?;
                self.cleanup_pruned_materials(&before_ids, &sessions);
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
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut rows = self.read_locked()?;
                if let Some(row) = rows.iter_mut().find(|row| row.id == entry.id) {
                    if row.error_code.as_deref() != Some("recording") {
                        return Ok(false);
                    }
                    row.raw_transcript = entry.raw_transcript;
                    row.duration_ms = entry.duration_ms;
                    self.write_locked(&rows)?;
                } else {
                    let before = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
                    rows.insert(0, entry);
                    retain_with_policy(&mut rows, days, cap, self.now_utc());
                    self.write_locked(&rows)?;
                    self.cleanup_pruned_materials(&before, &rows);
                }
                Ok(true)
            },
        )
    }

    pub fn contains(&self, id: &str) -> Result<bool, BackendError> {
        let _guard = self.lock_store()?;
        Ok(self.read_locked()?.iter().any(|session| session.id == id))
    }

    pub fn read_entry(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        let _guard = self.lock_store()?;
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
        let sessions = self.read_locked()?;
        let cutoff = self.now_utc() - chrono::Duration::minutes(i64::from(minutes));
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
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut sessions = self.read_locked()?;
                let before = sessions.len();
                sessions.retain(|session| session.id != id);
                if sessions.len() != before {
                    self.write_locked(&sessions)?;
                }
                if let Some(data_dir) = self.path.parent() {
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
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut sessions = self.read_locked()?;
                let Some(slot) = sessions.iter_mut().find(|session| session.id == id) else {
                    return Ok(None);
                };
                let Some(reference) = slot
                    .references
                    .iter_mut()
                    .find(|reference| reference.sequence == sequence)
                else {
                    return Ok(Some(slot.clone()));
                };
                let removed_file = reference.stored_file.take();
                let updated = slot.clone();
                if removed_file.is_some() {
                    self.write_locked(&sessions)?;
                    if let (Some(data_dir), Some(file_name)) = (self.path.parent(), removed_file) {
                        if let Some(path) = history_material_file_path(data_dir, id, &file_name) {
                            let _ = fs::remove_file(&path);
                            if let Some(parent) = path.parent() {
                                let _ = fs::remove_dir(parent);
                            }
                        }
                    }
                }
                Ok(Some(updated))
            },
        )
    }

    pub fn update_entry(&self, updated: DictationSession) -> Result<bool, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let mut sessions = self.read_locked()?;
                let Some(slot) = sessions.iter_mut().find(|session| session.id == updated.id)
                else {
                    return Ok(false);
                };
                *slot = updated;
                self.write_locked(&sessions)?;
                Ok(true)
            },
        )
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let existing = self.read_locked()?;
                let removed_ids: Vec<String> = existing
                    .iter()
                    .filter(|session| session.source != HistorySource::QuickNote)
                    .map(|session| session.id.clone())
                    .collect();
                let quick_notes = existing
                    .into_iter()
                    .filter(|session| session.source == HistorySource::QuickNote)
                    .collect::<Vec<_>>();
                self.write_locked(&quick_notes)?;
                if let Some(data_dir) = self.path.parent() {
                    for id in removed_ids {
                        remove_history_materials(data_dir, &id);
                    }
                }
                Ok(())
            },
        )
    }

    fn cleanup_pruned_materials(&self, before_ids: &[String], kept: &[DictationSession]) {
        let Some(data_dir) = self.path.parent() else {
            return;
        };
        let kept_set: HashSet<&str> = kept.iter().map(|s| s.id.as_str()).collect();
        for id in before_ids {
            if !kept_set.contains(id.as_str()) {
                remove_history_materials(data_dir, id);
            }
        }
    }

    /// Execute source validation and its sink under the same history write lock.
    /// Every write attempt invalidates old feedback, including restore and A→B→A.
    pub(crate) fn with_learning_source<T>(
        &self, id: &str, expected: Option<u64>,
        operation: impl FnOnce(&DictationSession, u64) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let _guard = self.lock_store().map_err(|_| BackendError::new(
            BackendErrorCode::Internal, "learningStoreFailed"))?;
        let revision = self.learning_revision.load(Ordering::Acquire);
        if expected.is_some_and(|value| value != revision) {
            return Err(BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired"));
        }
        let records = self.read_locked().map_err(|_| BackendError::new(
            BackendErrorCode::Internal, "learningStoreFailed"))?;
        let entry = records.iter().find(|entry| entry.id == id).ok_or_else(||
            BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired"))?;
        operation(entry, revision)
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "history store lock poisoned")
        })
    }

    fn read_locked(&self) -> Result<Vec<DictationSession>, BackendError> {
        crate::persistence::read_lossless_rows(&self.path, &[])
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

    fn write_locked(&self, sessions: &[DictationSession]) -> Result<(), BackendError> {
        #[cfg(test)]
        if let Some((entered, pause)) = self.write_pause.lock().unwrap().take() {
            let _ = entered.send(());
            // A failed assertion / dropped test must not strand the worker.
            let _ = pause.recv_timeout(std::time::Duration::from_secs(8));
        }
        let json = serde_json::to_vec_pretty(sessions)
            .map_err(|_| persistence_error("encode history entries"))?;
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        atomic_write(&self.path, &json)
    }
}

fn retain_with_policy(
    sessions: &mut Vec<DictationSession>,
    retention_days: u32,
    max_entries: Option<u32>,
    now: chrono::DateTime<chrono::Utc>,
) {
    // Quick notes are intentionally outside the ordinary history retention
    // policy. A recording-start draft is also protected until it reaches a
    // terminal state, because its audio may be the only recoverable artifact
    // after a process crash.
    if retention_days > 0 {
        let cutoff = now - chrono::Duration::days(i64::from(retention_days));
        sessions.retain(|session| {
            matches!(session.source, HistorySource::QuickNote | HistorySource::Qa)
                || matches!(
                    session.error_code.as_deref(),
                    Some("recording" | "selectionProcessing")
                )
                || chrono::DateTime::parse_from_rfc3339(&session.created_at)
                    .map(|time| time.with_timezone(&chrono::Utc) >= cutoff)
                    .unwrap_or(true)
        });
    }
    let cap = max_entries
        .map(|count| (count as usize).clamp(5, HISTORY_CAP))
        .unwrap_or(HISTORY_CAP);
    let mut ordinary_seen = 0usize;
    sessions.retain(|session| {
        if matches!(session.source, HistorySource::QuickNote | HistorySource::Qa)
            || matches!(
                session.error_code.as_deref(),
                Some("recording" | "selectionProcessing")
            )
        {
            true
        } else {
            ordinary_seen += 1;
            ordinary_seen <= cap
        }
    });
}

fn retain_ask_history(
    sessions: &mut Vec<DictationSession>,
    retention_days: u32, max_entries: Option<u32>, now: chrono::DateTime<chrono::Utc>,
) {
    let cutoff = (retention_days > 0).then(|| now - chrono::Duration::days(i64::from(retention_days)));
    let cap = max_entries.map(|count| (count as usize).clamp(5, HISTORY_CAP)).unwrap_or(HISTORY_CAP);
    let mut seen = 0;
    sessions.retain(|session| {
        if session.source != HistorySource::Qa { return true; }
        if cutoff.is_some_and(|cutoff| chrono::DateTime::parse_from_rfc3339(&session.created_at)
            .is_ok_and(|time| time.with_timezone(&chrono::Utc) < cutoff)) {
            return false;
        }
        seen += 1;
        seen <= cap
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{HistoryInsertStatus, HistorySource, PolishMode};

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
    fn legacy_selection_history_keeps_the_full_original_separate_from_the_result() {
        let path = std::env::temp_dir().join(format!(
            "openless-legacy-selection-{}.json", uuid::Uuid::new_v4()
        ));
        let original = format!(" \t{} LEGACY_MIDDLE {}\n ", "字".repeat(9000), "尾".repeat(9000));
        let mut row = session("legacy-selection", chrono::Utc::now().to_rfc3339());
        row.source = HistorySource::SelectionPolish;
        row.raw_transcript = original.clone();
        row.final_text = "existing result".into();
        let mut legacy = serde_json::to_value(&row).unwrap();
        for field in ["asrTranscript", "polishSource", "pipelineMode", "hasAudioRecording"] {
            legacy.as_object_mut().unwrap().remove(field);
        }
        let bytes = serde_json::to_vec(&vec![legacy]).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let store = HistoryStore::at_path(path.clone());
        let mut read = store.list().unwrap().remove(0);
        assert_eq!(read.raw_transcript, original);
        assert_eq!(read.final_text, "existing result");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        read.final_text = "new result".into();
        store.update_entry(read).unwrap();
        let read = store.list().unwrap();
        assert_eq!(read[0].raw_transcript, original);
        assert_eq!(read[0].final_text, "new result");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_quick_note_history_survives_read_and_append() {
        let path = std::env::temp_dir().join(format!(
            "openless-legacy-history-{}.json",
            uuid::Uuid::new_v4()
        ));
        let mut legacy =
            serde_json::to_value(session("legacy", chrono::Utc::now().to_rfc3339())).unwrap();
        legacy["source"] = "quick_note".into();
        let bytes = serde_json::to_vec(&vec![legacy]).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let store = HistoryStore::at_path(path.clone());
        assert_eq!(store.list().unwrap()[0].source, HistorySource::QuickNote);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "reading must not rewrite history"
        );
        store
            .append_with_retention(session("new", chrono::Utc::now().to_rfc3339()), 0, None)
            .unwrap();
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].source, HistorySource::QuickNote);
        assert_eq!(entries[1].raw_transcript, "raw");
        let persisted: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(persisted[1]["source"], "quick_note");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn append_orders_caps_and_filters_retention() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-history-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn retention_follows_the_injected_clock_instead_of_the_wall_clock() {
        // CI 2026-09-27 之后这个场景一直是红的：裁剪偷读 `chrono::Utc::now()`，
        // 于是一个 injected 固定时钟（2026-08-28）+ retention 30 天的后端，会把
        // 刚写入的条目当成过期档删掉。
        let path = std::env::temp_dir().join(format!(
            "openless-history-clock-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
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

        // 功能本身不能被放宽：同一个固定时钟下超期的条目照旧被裁掉。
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn update_delete_clear_and_recent_queries_are_stable() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-history-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn quick_notes_survive_ordinary_history_cap() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-quick-note-retention-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn clearing_ordinary_history_preserves_quick_notes() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-quick-note-clear-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn upsert_preserves_an_existing_archived_audio_flag_when_update_omits_it() {
        let path = std::env::temp_dir().join(format!(
            "openless-core-quick-note-audio-flag-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let store = HistoryStore::at_path(path.clone());
        let mut original = session("audio", chrono::Utc::now().to_rfc3339());
        original.has_audio_recording = Some(true);
        store.append_with_retention(original, 0, None).unwrap();
        let mut replacement = session("audio", chrono::Utc::now().to_rfc3339());
        replacement.has_audio_recording = None;
        store.upsert_with_retention(replacement, 0, None).unwrap();
        assert_eq!(store.list().unwrap()[0].has_audio_recording, Some(true));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn archive_history_references_stores_live_images_keeps_deleted_placeholders_and_cleans_up() {
        let root = std::env::temp_dir().join(format!(
            "openless-history-materials-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let staging = root.join("staging");
        std::fs::create_dir_all(&staging).unwrap();
        let live_image = staging.join("copy1.png");
        std::fs::write(&live_image, b"\x89PNG\r\n\x1a\nfake-image").unwrap();
        let deleted_image = staging.join("copy2.png");
        let text_file = staging.join("copy3.txt");
        std::fs::write(&text_file, b"copied snippet").unwrap();

        let refs = vec![
            Reference {
                kind: ReferenceKind::ClipboardImage,
                elapsed_ms: 100,
                sequence: 1,
                path: live_image.clone(),
                source: "clipboard".into(),
                size: 18,
                name: "Copied image 1".into(),
                original_url: None,
                inline: None,
                transcript_chars: Some(4),
                original_only: false,
            },
            Reference {
                kind: ReferenceKind::ClipboardText,
                elapsed_ms: 200,
                sequence: 2,
                path: text_file,
                source: "clipboard".into(),
                size: 14,
                name: "Copied text 2".into(),
                original_url: None,
                inline: Some("copied snippet".into()),
                transcript_chars: Some(8),
                original_only: false,
            },
            Reference {
                kind: ReferenceKind::ClipboardImage,
                elapsed_ms: 300,
                sequence: 3,
                path: deleted_image,
                source: "clipboard".into(),
                size: 12,
                name: "Copied image 3".into(),
                original_url: None,
                inline: None,
                transcript_chars: Some(12),
                original_only: false,
            },
        ];

        let data_dir = root.join("data");
        let session_id = uuid::Uuid::new_v4().to_string();
        let archived = archive_history_references(&data_dir, &session_id, &refs);
        assert_eq!(archived.len(), 3);
        assert_eq!(archived[0].kind, HistoryReferenceKind::Image);
        assert_eq!(archived[0].image_index, Some(1));
        assert_eq!(archived[0].stored_file.as_deref(), Some("image-1.png"));
        let stored_path = history_material_file_path(&data_dir, &session_id, "image-1.png").unwrap();
        assert!(stored_path.is_file());
        assert_eq!(archived[1].kind, HistoryReferenceKind::Text);
        assert_eq!(archived[1].text.as_deref(), Some("copied snippet"));
        assert_eq!(archived[2].kind, HistoryReferenceKind::Image);
        assert_eq!(archived[2].image_index, Some(2));
        assert_eq!(archived[2].stored_file, None);

        // Removing the staging copy must not affect OpenLess's archived copy.
        std::fs::remove_file(&live_image).unwrap();
        assert!(stored_path.is_file());

        let store = HistoryStore::at_data_dir(&data_dir);
        let mut entry = session(&session_id, chrono::Utc::now().to_rfc3339());
        entry.references = archived;
        store.append_with_retention(entry, 0, None).unwrap();

        // Deleting an archived image clears stored_file & deletes the file while keeping the numbered slot.
        let updated = store
            .delete_reference_image(&session_id, 1)
            .unwrap()
            .expect("entry exists");
        assert_eq!(updated.references[0].image_index, Some(1));
        assert_eq!(updated.references[0].stored_file, None);
        assert!(!stored_path.exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
