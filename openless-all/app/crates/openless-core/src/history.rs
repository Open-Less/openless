//! Newest-first dictation history with retention and count caps.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::config::{Clock, SystemClock};
use crate::dictation_references::{self, Reference, ReferenceKind};
use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::{
    atomic_write, crc32, file_stamp, persistence_error, read_lossless_rows_with_crc, FileStamp,
};
use crate::types::{DictationSession, HistoryReference, HistoryReferenceKind, HistorySource};

pub const HISTORY_CAP: usize = 200;
const LOCAL_HISTORY_MAX_BYTES: usize = 256 * 1024 * 1024;
const SMALL_EAGER_SNAPSHOT_ROWS: usize = 32;
const WAL_HEADER_MAGIC: &[u8; 4] = b"OLW1";
const WAL_VERSION: u32 = 1;
const WAL_HEADER_LEN: usize = 20;
const WAL_FRAME_MAGIC: &[u8; 2] = b"OP";
const WAL_FRAME_HEADER_LEN: usize = 10;
const WAL_MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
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

#[derive(Default)]
struct HistoryCache {
    loaded: bool,
    /// Stored oldest-first so appending is O(1) without shifting existing indices.
    rows: Vec<DictationSession>,
    id_index: HashMap<String, usize>,
    ordinary_count: usize,
    qa_count: usize,
    snapshot_stamp: FileStamp,
    snapshot_len: u64,
    snapshot_crc32: u32,
    wal_stamp: FileStamp,
    wal_ops: usize,
    wal_bytes: u64,
    wal_dirty_tail: bool,
}

impl HistoryCache {
    fn is_protected_from_ordinary_retention(session: &DictationSession) -> bool {
        matches!(session.source, HistorySource::QuickNote | HistorySource::Qa)
            || matches!(
                session.error_code.as_deref(),
                Some("recording" | "selectionProcessing")
            )
    }

    fn set_newest_first(&mut self, mut newest_first: Vec<DictationSession>) {
        newest_first.reverse();
        self.rows = newest_first;
        self.rebuild_indexes();
    }

    fn to_newest_first(&self) -> Vec<DictationSession> {
        self.rows.iter().rev().cloned().collect()
    }

    fn rebuild_indexes(&mut self) {
        self.id_index.clear();
        self.id_index.reserve(self.rows.len());
        self.ordinary_count = 0;
        self.qa_count = 0;
        for (idx, row) in self.rows.iter().enumerate() {
            // Later (newer) indices overwrite older ones, matching newest-first lookup.
            self.id_index.insert(row.id.clone(), idx);
            if row.source == HistorySource::Qa {
                self.qa_count += 1;
            }
            if !Self::is_protected_from_ordinary_retention(row) {
                self.ordinary_count += 1;
            }
        }
    }

    fn push_newest(&mut self, session: DictationSession) {
        if session.source == HistorySource::Qa {
            self.qa_count += 1;
        }
        if !Self::is_protected_from_ordinary_retention(&session) {
            self.ordinary_count += 1;
        }
        let idx = self.rows.len();
        self.id_index.insert(session.id.clone(), idx);
        self.rows.push(session);
    }

    fn apply_retention_ordinary(
        &mut self,
        retention_days: u32,
        max_entries: Option<u32>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<String> {
        let cap = max_entries
            .map(|count| (count as usize).clamp(5, HISTORY_CAP))
            .unwrap_or(HISTORY_CAP);
        if self.ordinary_count == 0 || (retention_days == 0 && self.ordinary_count <= cap) {
            return Vec::new();
        }
        let cutoff =
            (retention_days > 0).then(|| now - chrono::Duration::days(i64::from(retention_days)));
        let mut keep = vec![true; self.rows.len()];
        let mut ordinary_seen = 0usize;
        let mut removed = Vec::new();
        // Walk newest-first so cap keeps the newest `cap` ordinary entries.
        for idx in (0..self.rows.len()).rev() {
            let session = &self.rows[idx];
            if Self::is_protected_from_ordinary_retention(session) {
                continue;
            }
            let expired = cutoff.is_some_and(|cutoff| {
                chrono::DateTime::parse_from_rfc3339(&session.created_at)
                    .is_ok_and(|time| time.with_timezone(&chrono::Utc) < cutoff)
            });
            if expired || ordinary_seen >= cap {
                keep[idx] = false;
                removed.push(session.id.clone());
            } else {
                ordinary_seen += 1;
            }
        }
        if !removed.is_empty() {
            let mut cursor = 0usize;
            self.rows.retain(|_| {
                let retain = keep[cursor];
                cursor += 1;
                retain
            });
            self.rebuild_indexes();
        }
        removed
    }

    fn apply_retention_ask(
        &mut self,
        retention_days: u32,
        max_entries: Option<u32>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<String> {
        let cap = max_entries
            .map(|count| (count as usize).clamp(5, HISTORY_CAP))
            .unwrap_or(HISTORY_CAP);
        if self.qa_count == 0 || (retention_days == 0 && self.qa_count <= cap) {
            return Vec::new();
        }
        let cutoff =
            (retention_days > 0).then(|| now - chrono::Duration::days(i64::from(retention_days)));
        let mut keep = vec![true; self.rows.len()];
        let mut seen = 0usize;
        let mut removed = Vec::new();
        for idx in (0..self.rows.len()).rev() {
            let session = &self.rows[idx];
            if session.source != HistorySource::Qa {
                continue;
            }
            let expired = cutoff.is_some_and(|cutoff| {
                chrono::DateTime::parse_from_rfc3339(&session.created_at)
                    .is_ok_and(|time| time.with_timezone(&chrono::Utc) < cutoff)
            });
            if expired || seen >= cap {
                keep[idx] = false;
                removed.push(session.id.clone());
            } else {
                seen += 1;
            }
        }
        if !removed.is_empty() {
            let mut cursor = 0usize;
            self.rows.retain(|_| {
                let retain = keep[cursor];
                cursor += 1;
                retain
            });
            self.rebuild_indexes();
        }
        removed
    }

    fn apply_append(
        &mut self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<String> {
        let ask = session.source == HistorySource::Qa;
        self.push_newest(session);
        if ask {
            self.apply_retention_ask(retention_days, max_entries, now)
        } else {
            self.apply_retention_ordinary(retention_days, max_entries, now)
        }
    }

    fn apply_upsert(
        &mut self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<String> {
        if let Some(&idx) = self.id_index.get(&session.id) {
            let existing = &mut self.rows[idx];
            let old_qa = existing.source == HistorySource::Qa;
            let old_protected = Self::is_protected_from_ordinary_retention(existing);
            let mut replacement = session;
            if replacement.has_audio_recording.is_none() {
                replacement.has_audio_recording = existing.has_audio_recording;
            }
            if replacement.references.is_empty() && !existing.references.is_empty() {
                replacement.references = existing.references.clone();
            }
            let new_qa = replacement.source == HistorySource::Qa;
            let new_protected = Self::is_protected_from_ordinary_retention(&replacement);
            if old_qa != new_qa {
                if new_qa {
                    self.qa_count += 1;
                } else {
                    self.qa_count = self.qa_count.saturating_sub(1);
                }
            }
            if old_protected != new_protected {
                if new_protected {
                    self.ordinary_count = self.ordinary_count.saturating_sub(1);
                } else {
                    self.ordinary_count += 1;
                }
            }
            *existing = replacement;
        } else {
            self.push_newest(session);
        }
        self.apply_retention_ordinary(retention_days, max_entries, now)
    }

    fn apply_checkpoint(
        &mut self,
        entry: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> (bool, Vec<String>) {
        if let Some(&idx) = self.id_index.get(&entry.id) {
            let row = &mut self.rows[idx];
            if row.error_code.as_deref() != Some("recording") {
                return (false, Vec::new());
            }
            row.raw_transcript = entry.raw_transcript;
            row.duration_ms = entry.duration_ms;
            return (true, Vec::new());
        }
        self.push_newest(entry);
        let removed = self.apply_retention_ordinary(retention_days, max_entries, now);
        (true, removed)
    }

    fn apply_update(&mut self, updated: DictationSession) -> bool {
        let Some(&idx) = self.id_index.get(&updated.id) else {
            return false;
        };
        let existing = &mut self.rows[idx];
        let old_qa = existing.source == HistorySource::Qa;
        let old_protected = Self::is_protected_from_ordinary_retention(existing);
        let new_qa = updated.source == HistorySource::Qa;
        let new_protected = Self::is_protected_from_ordinary_retention(&updated);
        if old_qa != new_qa {
            if new_qa {
                self.qa_count += 1;
            } else {
                self.qa_count = self.qa_count.saturating_sub(1);
            }
        }
        if old_protected != new_protected {
            if new_protected {
                self.ordinary_count = self.ordinary_count.saturating_sub(1);
            } else {
                self.ordinary_count += 1;
            }
        }
        *existing = updated;
        true
    }

    fn apply_delete(&mut self, id: &str) -> bool {
        if !self.id_index.contains_key(id) {
            return false;
        }
        let before = self.rows.len();
        self.rows.retain(|session| session.id != id);
        if self.rows.len() != before {
            self.rebuild_indexes();
            true
        } else {
            false
        }
    }

    fn apply_clear_ordinary(&mut self) -> Vec<String> {
        let mut removed = Vec::new();
        self.rows.retain(|session| {
            if session.source == HistorySource::QuickNote {
                true
            } else {
                removed.push(session.id.clone());
                false
            }
        });
        if !removed.is_empty() {
            self.rebuild_indexes();
        }
        removed
    }

    fn replay_wal_op(&mut self, op: HistoryWalOp) {
        let parse_now = |raw: &str| {
            chrono::DateTime::parse_from_rfc3339(raw)
                .map(|dt| dt.with_timezone(&chrono::Utc))
                .unwrap_or_else(|_| chrono::Utc::now())
        };
        match op {
            HistoryWalOp::Append {
                session,
                retention_days,
                max_entries,
                now,
            } => {
                self.apply_append(*session, retention_days, max_entries, parse_now(&now));
            }
            HistoryWalOp::Upsert {
                session,
                retention_days,
                max_entries,
                now,
            } => {
                self.apply_upsert(*session, retention_days, max_entries, parse_now(&now));
            }
            HistoryWalOp::Checkpoint {
                entry,
                retention_days,
                max_entries,
                now,
            } => {
                self.apply_checkpoint(*entry, retention_days, max_entries, parse_now(&now));
            }
            HistoryWalOp::Update { session } => {
                self.apply_update(*session);
            }
            HistoryWalOp::Delete { id } => {
                self.apply_delete(&id);
            }
            HistoryWalOp::ClearOrdinary => {
                self.apply_clear_ordinary();
            }
        }
    }
}

fn wal_path_for(snapshot_path: &Path) -> PathBuf {
    if snapshot_path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    let mut os = snapshot_path.as_os_str().to_os_string();
    os.push(".wal");
    PathBuf::from(os)
}

fn encode_wal_header(snapshot_len: u64, snapshot_crc32: u32) -> [u8; WAL_HEADER_LEN] {
    let mut header = [0u8; WAL_HEADER_LEN];
    header[0..4].copy_from_slice(WAL_HEADER_MAGIC);
    header[4..8].copy_from_slice(&WAL_VERSION.to_le_bytes());
    header[8..16].copy_from_slice(&snapshot_len.to_le_bytes());
    header[16..20].copy_from_slice(&snapshot_crc32.to_le_bytes());
    header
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

fn encode_wal_frame(op: &HistoryWalOp) -> Result<Vec<u8>, BackendError> {
    let payload =
        serde_json::to_vec(op).map_err(|_| persistence_error("encode history wal frame"))?;
    if payload.len() > WAL_MAX_FRAME_BYTES {
        return Err(persistence_error("history wal frame too large"));
    }
    let checksum = crc32(&payload);
    let mut frame = Vec::with_capacity(WAL_FRAME_HEADER_LEN + payload.len());
    frame.extend_from_slice(WAL_FRAME_MAGIC);
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&checksum.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

fn replay_wal_file(
    wal_path: &Path,
    expected_snapshot_len: u64,
    expected_snapshot_crc32: u32,
    cache: &mut HistoryCache,
) {
    cache.wal_ops = 0;
    cache.wal_bytes = 0;
    cache.wal_dirty_tail = false;
    if wal_path.as_os_str().is_empty() {
        return;
    }
    let Ok(bytes) = fs::read(wal_path) else {
        return;
    };
    let Some((base_len, base_crc)) = decode_wal_header(&bytes) else {
        return;
    };
    if base_len != expected_snapshot_len || base_crc != expected_snapshot_crc32 {
        // Snapshot was compacted or externally replaced; stale WAL frames do not apply.
        return;
    }
    let mut offset = WAL_HEADER_LEN;
    while offset + WAL_FRAME_HEADER_LEN <= bytes.len() {
        if &bytes[offset..offset + 2] != WAL_FRAME_MAGIC {
            break;
        }
        let len = u32::from_le_bytes(
            bytes[offset + 2..offset + 6]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let expected_crc = u32::from_le_bytes(
            bytes[offset + 6..offset + 10]
                .try_into()
                .unwrap_or([0; 4]),
        );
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
        let Ok(op) = serde_json::from_slice::<HistoryWalOp>(payload) else {
            break;
        };
        cache.replay_wal_op(op);
        cache.wal_ops += 1;
        offset = payload_end;
    }
    cache.wal_bytes = offset as u64;
    cache.wal_dirty_tail = offset < bytes.len();
}

pub struct HistoryStore {
    path: PathBuf,
    wal_path: PathBuf,
    lock: Mutex<HistoryCache>,
    recording_io: Mutex<HashMap<crate::SessionId, Weak<Mutex<()>>>>,
    #[cfg(test)]
    write_pause: Mutex<Option<(tokio::sync::oneshot::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    learning_revision: AtomicU64,
    /// Clock used for retention pruning and recent-window checks.
    clock: Mutex<Arc<dyn Clock>>,
}

impl HistoryStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_path(data_dir.as_ref().join("history.json"))
    }

    pub fn at_path(path: PathBuf) -> Self {
        let wal_path = wal_path_for(&path);
        Self {
            path,
            wal_path,
            lock: Mutex::new(HistoryCache::default()),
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
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        Ok(cache.to_newest_first())
    }

    /// O(limit) cursor-paginated slice in newest-first order, backed directly by the
    /// in-memory index without re-reading or re-parsing disk storage.
    pub fn list_page(
        &self,
        before_id: Option<&str>,
        limit: usize,
    ) -> Result<HistoryPage, BackendError> {
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        let total_count = cache.rows.len();
        let page_limit = limit.max(1);
        let end_exclusive = match before_id {
            Some(cursor) if !cursor.is_empty() => match cache.id_index.get(cursor) {
                Some(&idx) => idx,
                None => {
                    return Ok(HistoryPage {
                        items: Vec::new(),
                        total_count,
                        next_cursor: None,
                        has_more: false,
                    });
                }
            },
            _ => total_count,
        };
        let start = end_exclusive.saturating_sub(page_limit);
        let items: Vec<DictationSession> = cache.rows[start..end_exclusive]
            .iter()
            .rev()
            .cloned()
            .collect();
        let has_more = start > 0;
        let next_cursor = if has_more {
            items.last().map(|item| item.id.clone())
        } else {
            None
        };
        Ok(HistoryPage {
            items,
            total_count,
            next_cursor,
            has_more,
        })
    }

    /// Explicitly compact any pending WAL frames into the canonical `history.json` snapshot.
    pub fn compact(&self) -> Result<(), BackendError> {
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        if cache.wal_ops == 0 {
            return Ok(());
        }
        self.compact_snapshot_locked(&mut cache, None)
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<DictationSession>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        if cache.wal_ops > 0 {
            self.compact_snapshot_locked(&mut cache, Some(permit))?;
        }
        Ok(cache.to_newest_first())
    }

    /// Whole logical replacement deliberately bypasses both age and entry-count retention.
    pub(crate) fn sync_replace_all(
        &self,
        records: &[DictationSession],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(&self.path, permit)?;
        let mut cache = self.lock_store()?;
        let bytes = serde_json::to_vec(records)
            .map_err(|_| persistence_error("encode restored history"))?;
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        crate::persistence::atomic_write_for_sync(&self.path, &bytes, permit)?;
        let _ = fs::remove_file(&self.wal_path);
        cache.set_newest_first(records.to_vec());
        cache.loaded = true;
        cache.snapshot_len = bytes.len() as u64;
        cache.snapshot_crc32 = if bytes.is_empty() { 0 } else { crc32(&bytes) };
        cache.snapshot_stamp = file_stamp(&self.path);
        cache.wal_stamp = file_stamp(&self.wal_path);
        cache.wal_ops = 0;
        cache.wal_bytes = 0;
        cache.wal_dirty_tail = false;
        Ok(())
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
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let now = self.now_utc();
                let wal_op = HistoryWalOp::Append {
                    session: Box::new(session.clone()),
                    retention_days,
                    max_entries,
                    now: now.to_rfc3339(),
                };
                let removed = cache.apply_append(session, retention_days, max_entries, now);
                self.persist_mutation_locked(&mut cache, &wal_op, false, false)?;
                self.cleanup_removed_materials(&removed);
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
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let now = self.now_utc();
                let wal_op = HistoryWalOp::Upsert {
                    session: Box::new(session.clone()),
                    retention_days,
                    max_entries,
                    now: now.to_rfc3339(),
                };
                let removed = cache.apply_upsert(session, retention_days, max_entries, now);
                self.persist_mutation_locked(&mut cache, &wal_op, false, false)?;
                self.cleanup_removed_materials(&removed);
                Ok(())
            },
        )
    }

    /// A long-ASR final updates only the recoverable fields, never a terminal row.
    /// Uses `ChangeOrigin::LocalOnly` so mid-recording draft checkpoints never wake
    /// E2EE auto-sync before the recording finishes.
    pub(crate) fn save_recording_checkpoint(
        &self,
        entry: DictationSession,
        days: u32,
        cap: Option<u32>,
    ) -> Result<bool, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::LocalOnly,
            || {
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let now = self.now_utc();
                let wal_op = HistoryWalOp::Checkpoint {
                    entry: Box::new(entry.clone()),
                    retention_days: days,
                    max_entries: cap,
                    now: now.to_rfc3339(),
                };
                let (changed, removed) = cache.apply_checkpoint(entry, days, cap, now);
                if !changed {
                    return Ok(false);
                }
                self.persist_mutation_locked(&mut cache, &wal_op, true, false)?;
                self.cleanup_removed_materials(&removed);
                Ok(true)
            },
        )
    }

    pub fn contains(&self, id: &str) -> Result<bool, BackendError> {
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        Ok(cache.id_index.contains_key(id))
    }

    pub fn read_entry(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        Ok(cache.id_index.get(id).map(|&idx| cache.rows[idx].clone()))
    }

    pub fn recent_within_minutes(
        &self,
        minutes: u32,
    ) -> Result<Vec<DictationSession>, BackendError> {
        if minutes == 0 {
            return Ok(Vec::new());
        }
        let mut cache = self.lock_store()?;
        self.ensure_loaded_locked(&mut cache)?;
        let cutoff = self.now_utc() - chrono::Duration::minutes(i64::from(minutes));
        Ok(cache
            .rows
            .iter()
            .rev()
            .take_while(|session| {
                chrono::DateTime::parse_from_rfc3339(&session.created_at)
                    .map(|time| time.with_timezone(&chrono::Utc) >= cutoff)
                    .unwrap_or(true)
            })
            .cloned()
            .collect())
    }

    pub fn delete(&self, id: &str) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                if cache.apply_delete(id) {
                    let wal_op = HistoryWalOp::Delete { id: id.to_string() };
                    self.persist_mutation_locked(&mut cache, &wal_op, false, false)?;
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
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let Some(&idx) = cache.id_index.get(id) else {
                    return Ok(None);
                };
                let slot = &mut cache.rows[idx];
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
                    let wal_op = HistoryWalOp::Update {
                        session: Box::new(updated.clone()),
                    };
                    self.persist_mutation_locked(&mut cache, &wal_op, false, false)?;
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
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let wal_op = HistoryWalOp::Update {
                    session: Box::new(updated.clone()),
                };
                if !cache.apply_update(updated) {
                    return Ok(false);
                }
                self.persist_mutation_locked(&mut cache, &wal_op, false, false)?;
                Ok(true)
            },
        )
    }

    pub fn clear(&self) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            &self.path,
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let mut cache = self.lock_store()?;
                self.ensure_loaded_locked(&mut cache)?;
                let removed_ids = cache.apply_clear_ordinary();
                self.persist_mutation_locked(
                    &mut cache,
                    &HistoryWalOp::ClearOrdinary,
                    false,
                    true,
                )?;
                self.cleanup_removed_materials(&removed_ids);
                Ok(())
            },
        )
    }

    fn cleanup_removed_materials(&self, removed_ids: &[String]) {
        if removed_ids.is_empty() {
            return;
        }
        let Some(data_dir) = self.path.parent() else {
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
        let mut cache = self.lock_store().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "learningStoreFailed")
        })?;
        let revision = self.learning_revision.load(Ordering::Acquire);
        if expected.is_some_and(|value| value != revision) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "learningSourceExpired",
            ));
        }
        self.ensure_loaded_locked(&mut cache).map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "learningStoreFailed")
        })?;
        let &idx = cache.id_index.get(id).ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired")
        })?;
        operation(&cache.rows[idx], revision)
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, HistoryCache>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "history store lock poisoned")
        })
    }

    fn ensure_loaded_locked(&self, cache: &mut HistoryCache) -> Result<(), BackendError> {
        let snap_stamp = file_stamp(&self.path);
        let wal_stamp = file_stamp(&self.wal_path);
        if cache.loaded && cache.snapshot_stamp == snap_stamp && cache.wal_stamp == wal_stamp {
            return Ok(());
        }
        let (rows, snapshot_len, snapshot_crc32) = read_lossless_rows_with_crc::<DictationSession>(
            &self.path,
            &[],
            LOCAL_HISTORY_MAX_BYTES,
            false,
        )?;
        cache.set_newest_first(rows);
        cache.snapshot_len = snapshot_len;
        cache.snapshot_crc32 = snapshot_crc32;
        replay_wal_file(&self.wal_path, snapshot_len, snapshot_crc32, cache);
        cache.snapshot_stamp = snap_stamp;
        cache.wal_stamp = wal_stamp;
        cache.loaded = true;
        Ok(())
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

    fn maybe_pause_for_test(&self) {
        #[cfg(test)]
        if let Some((entered, pause)) = self.write_pause.lock().unwrap().take() {
            let _ = entered.send(());
            // A failed assertion / dropped test must not strand the worker.
            let _ = pause.recv_timeout(std::time::Duration::from_secs(8));
        }
    }

    fn persist_mutation_locked(
        &self,
        cache: &mut HistoryCache,
        wal_op: &HistoryWalOp,
        is_checkpoint: bool,
        force_compact: bool,
    ) -> Result<(), BackendError> {
        if self.path.as_os_str().is_empty() {
            cache.loaded = false;
            return Err(persistence_error("empty JSON store path"));
        }
        self.maybe_pause_for_test();
        let eager_small_snapshot =
            !is_checkpoint && cache.rows.len() <= SMALL_EAGER_SNAPSHOT_ROWS;
        if force_compact || eager_small_snapshot {
            let res = self.compact_snapshot_locked(cache, None);
            if res.is_err() {
                cache.loaded = false;
            }
            return res;
        }
        if let Err(err) = self.append_wal_locked(cache, wal_op) {
            cache.loaded = false;
            return Err(err);
        }
        let ops_limit = (cache.rows.len() / 8).clamp(128, 4_096);
        let bytes_limit: u64 = if cache.rows.len() > 4_096 {
            4 * 1024 * 1024
        } else {
            512 * 1024
        };
        if cache.wal_ops >= ops_limit || cache.wal_bytes >= bytes_limit {
            if let Err(err) = self.compact_snapshot_locked(cache, None) {
                // WAL frame is already durable on disk; log and defer compaction.
                log::warn!("history WAL compaction deferred: {err}");
            }
        }
        Ok(())
    }

    fn append_wal_locked(
        &self,
        cache: &mut HistoryCache,
        op: &HistoryWalOp,
    ) -> Result<(), BackendError> {
        if let Some(parent) = self.wal_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| persistence_error("create history wal directory"))?;
        }
        let frame = encode_wal_frame(op)?;
        let need_header = cache.wal_ops == 0 || !self.wal_path.exists();
        let repair_tail = !need_header && cache.wal_dirty_tail;
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true);
        if need_header {
            options.truncate(true);
        } else if !repair_tail {
            options.append(true);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&self.wal_path)
            .map_err(|_| persistence_error("open history wal"))?;
        if need_header {
            let header = encode_wal_header(cache.snapshot_len, cache.snapshot_crc32);
            file.write_all(&header)
                .map_err(|_| persistence_error("write history wal header"))?;
            cache.wal_bytes = WAL_HEADER_LEN as u64;
            cache.wal_dirty_tail = false;
        } else if repair_tail {
            file.set_len(cache.wal_bytes)
                .map_err(|_| persistence_error("truncate torn history wal tail"))?;
            file.seek(SeekFrom::Start(cache.wal_bytes))
                .map_err(|_| persistence_error("seek repaired history wal"))?;
            cache.wal_dirty_tail = false;
        }
        file.write_all(&frame)
            .map_err(|_| persistence_error("write history wal frame"))?;
        file.sync_data()
            .map_err(|_| persistence_error("sync history wal frame"))?;
        cache.wal_ops += 1;
        cache.wal_bytes = cache.wal_bytes.saturating_add(frame.len() as u64);
        cache.wal_stamp = file_stamp(&self.wal_path);
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        crate::cloud_sync_e2ee_store::gate::note_successful_write(&self.path);
        Ok(())
    }

    fn compact_snapshot_locked(
        &self,
        cache: &mut HistoryCache,
        sync_permit: Option<&crate::cloud_sync_e2ee_store::gate::ExclusivePermit>,
    ) -> Result<(), BackendError> {
        let newest_first: Vec<&DictationSession> = cache.rows.iter().rev().collect();
        let json = serde_json::to_vec(&newest_first)
            .map_err(|_| persistence_error("encode history entries"))?;
        self.learning_revision.fetch_add(1, Ordering::AcqRel);
        if let Some(permit) = sync_permit {
            crate::persistence::atomic_write_for_sync(&self.path, &json, permit)?;
        } else {
            atomic_write(&self.path, &json)?;
        }
        if !self.wal_path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.wal_path);
        }
        cache.snapshot_len = json.len() as u64;
        cache.snapshot_crc32 = if json.is_empty() { 0 } else { crc32(&json) };
        cache.snapshot_stamp = file_stamp(&self.path);
        cache.wal_stamp = file_stamp(&self.wal_path);
        cache.wal_ops = 0;
        cache.wal_bytes = 0;
        cache.wal_dirty_tail = false;
        Ok(())
    }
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

        std::fs::remove_file(&live_image).unwrap();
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

        let _ = std::fs::remove_dir_all(&root);
    }
}
