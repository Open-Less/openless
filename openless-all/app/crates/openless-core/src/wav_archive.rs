//! Shared incremental 16 kHz mono s16le WAV streaming writers, `RecordingArchive`
//! implementations, and retention pruning shared across Android, Linux, Desktop Tauri,
//! and Core external audio recording.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use futures_util::future::BoxFuture;

use crate::audio::{
    canonical_archive_pcm_len, checked_dictation_wav_header, decode_dictation_wav,
    dictation_wav_header, read_canonical_archive_pcm_range,
};
use crate::{BackendError, BackendErrorCode, RecordingArchive};

fn persistence(message: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, message.to_string())
}

/// Header checkpoint policy for [`StreamingWavWriter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderCheckpointPolicy {
    /// Rewrite the 44-byte RIFF/WAVE header and flush on every append (keeps live readers current).
    EveryAppend,
    /// Rewrite the 44-byte header + `sync_data` whenever `interval_bytes` have accumulated since
    /// the last checkpoint, plus on `finalize()` / `Drop`.
    Periodic { interval_bytes: u64 },
}

/// Incremental streaming writer for canonical 16 kHz mono signed 16-bit PCM WAV archives.
pub struct StreamingWavWriter {
    path: PathBuf,
    file: File,
    data_bytes: u64,
    last_checkpoint_bytes: u64,
    policy: HeaderCheckpointPolicy,
    failed: Option<String>,
    finalized: bool,
    finalize_on_drop: bool,
}

impl StreamingWavWriter {
    /// Create a brand-new read+write private WAV file (`create_new`), writing the initial header
    /// and updating it on every append. Removes the file if the initial header write fails.
    pub fn create_live(path: PathBuf) -> Result<Self, BackendError> {
        let mut file = crate::fs_ops::create_private_rw_file(&path).map_err(persistence)?;
        if let Err(error) = file
            .write_all(&dictation_wav_header(0))
            .and_then(|_| file.flush())
        {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(persistence(error));
        }
        Ok(Self {
            path,
            file,
            data_bytes: 0,
            last_checkpoint_bytes: 0,
            policy: HeaderCheckpointPolicy::EveryAppend,
            failed: None,
            finalized: false,
            finalize_on_drop: false,
        })
    }

    /// Create (or truncate) a WAV file with periodic header checkpointing and finalize-on-Drop.
    pub fn create_truncate(path: &Path, checkpoint_interval_bytes: u64) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.write_all(&dictation_wav_header(0))?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            data_bytes: 0,
            last_checkpoint_bytes: 0,
            policy: HeaderCheckpointPolicy::Periodic {
                interval_bytes: checkpoint_interval_bytes,
            },
            failed: None,
            finalized: false,
            finalize_on_drop: true,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.path = path;
    }

    pub fn data_bytes(&self) -> u64 {
        self.data_bytes
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    pub fn failed_error(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Append little-endian 16-bit PCM bytes, rolling back partial writes on I/O failure and
    /// latching the first error.
    pub fn append(&mut self, pcm_bytes: &[u8]) -> Result<(), String> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        if !pcm_bytes.len().is_multiple_of(2) {
            let message = "unaligned canonical PCM".to_string();
            self.failed = Some(message.clone());
            return Err(message);
        }
        let next = match self.policy {
            HeaderCheckpointPolicy::EveryAppend => {
                let Some(next) = self.data_bytes.checked_add(pcm_bytes.len() as u64) else {
                    let message = "WAV archive size limit reached".to_string();
                    self.failed = Some(message.clone());
                    return Err(message);
                };
                if checked_dictation_wav_header(next).is_none() {
                    let message = "WAV archive size limit reached".to_string();
                    self.failed = Some(message.clone());
                    return Err(message);
                }
                next
            }
            HeaderCheckpointPolicy::Periodic { .. } => {
                self.data_bytes.saturating_add(pcm_bytes.len() as u64)
            }
        };

        let write_result = match self.policy {
            HeaderCheckpointPolicy::EveryAppend => self
                .file
                .seek(SeekFrom::End(0))
                .and_then(|_| self.file.write_all(pcm_bytes)),
            HeaderCheckpointPolicy::Periodic { .. } => self.file.write_all(pcm_bytes),
        };
        if let Err(error) = write_result {
            let _ = self.file.set_len(44 + self.data_bytes);
            let _ = self.file.sync_data();
            let message = format!("wav archive write failed: {error}");
            self.failed = Some(message.clone());
            return Err(message);
        }
        self.data_bytes = next;

        match self.policy {
            HeaderCheckpointPolicy::EveryAppend => {
                let header = checked_dictation_wav_header(self.data_bytes).expect("checked above");
                if let Err(error) = self
                    .file
                    .seek(SeekFrom::Start(0))
                    .and_then(|_| self.file.write_all(&header))
                    .and_then(|_| self.file.flush())
                {
                    let message = format!("wav archive header update failed: {error}");
                    self.failed = Some(message.clone());
                    return Err(message);
                }
                self.last_checkpoint_bytes = self.data_bytes;
            }
            HeaderCheckpointPolicy::Periodic { interval_bytes } => {
                if self.data_bytes.saturating_sub(self.last_checkpoint_bytes) >= interval_bytes {
                    self.checkpoint_header()?;
                }
            }
        }
        Ok(())
    }

    pub fn checkpoint_header(&mut self) -> Result<(), String> {
        let Some(header) = checked_dictation_wav_header(self.data_bytes) else {
            let message = "wav archive exceeds 4 GiB RIFF limit".to_string();
            return Err(self.failed.get_or_insert(message).clone());
        };
        let result = (|| -> std::io::Result<()> {
            self.file.seek(SeekFrom::Start(0))?;
            self.file.write_all(&header)?;
            self.file.seek(SeekFrom::Start(44 + self.data_bytes))?;
            self.file.sync_data()?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.last_checkpoint_bytes = self.data_bytes;
                Ok(())
            }
            Err(error) => {
                let message = format!("wav archive header update failed: {error}");
                Err(self.failed.get_or_insert(message).clone())
            }
        }
    }

    pub fn finalize(&mut self) -> Result<(), String> {
        if self.finalized {
            return self.failed.clone().map_or(Ok(()), Err);
        }
        self.finalized = true;
        if self.failed.is_some()
            && self.file.metadata().map(|metadata| metadata.len()).ok()
                != Some(44 + self.data_bytes)
        {
            if let Err(error) = self.file.set_len(44 + self.data_bytes) {
                log::warn!("[recordings] failed to truncate retained PCM: {error}");
                return self.failed.clone().map_or(Ok(()), Err);
            }
        }
        let _ = self.checkpoint_header();
        if let Err(error) = self.file.sync_all() {
            self.failed
                .get_or_insert_with(|| format!("wav archive sync failed: {error}"));
        }
        self.failed.clone().map_or(Ok(()), Err)
    }
}

impl Drop for StreamingWavWriter {
    fn drop(&mut self) {
        if self.finalize_on_drop && !self.finalized {
            let _ = self.finalize();
        }
    }
}

struct SessionArchiveState {
    main: Option<StreamingWavWriter>,
    raw: Option<StreamingWavWriter>,
    failed: Option<String>,
    discarded: bool,
    finalized: bool,
}

/// Session-scoped WAV archive holding an optional processed `.wav` and optional `.raw.wav` pair,
/// with hard-link relocation between `recordings/` and `quick-notes/recordings/`.
#[derive(Clone)]
pub struct FileSessionArchive {
    root: PathBuf,
    state: Arc<Mutex<SessionArchiveState>>,
}

impl FileSessionArchive {
    pub fn create(
        root: PathBuf,
        session: &str,
        permanent: bool,
        processed: bool,
        raw: bool,
    ) -> Result<Self, BackendError> {
        if session.is_empty() || !session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(persistence("invalid archive session identity"));
        }
        let directory = if permanent {
            root.join("quick-notes/recordings")
        } else {
            root.join("recordings")
        };
        std::fs::create_dir_all(&directory).map_err(persistence)?;
        let main = if processed {
            Some(StreamingWavWriter::create_live(
                directory.join(format!("{session}.wav")),
            )?)
        } else {
            None
        };
        let raw_writer = if raw {
            match StreamingWavWriter::create_live(directory.join(format!("{session}.raw.wav"))) {
                Ok(writer) => Some(writer),
                Err(error) => {
                    if let Some(main) = main {
                        let path = main.path().to_path_buf();
                        drop(main);
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(error);
                }
            }
        } else {
            None
        };
        Ok(Self {
            root,
            state: Arc::new(Mutex::new(SessionArchiveState {
                main,
                raw: raw_writer,
                failed: None,
                discarded: false,
                finalized: false,
            })),
        })
    }

    pub fn append(&self, processed: Option<&[u8]>, raw: Option<&[u8]>) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        if state.discarded {
            return Ok(());
        }
        if state.finalized {
            return Err(persistence("archive is already finalized"));
        }
        if let Some(error) = &state.failed {
            return Err(persistence(error));
        }
        let result: Result<(), BackendError> = (|| {
            if let (Some(writer), Some(pcm)) = (&mut state.main, processed) {
                writer.append(pcm).map_err(persistence)?;
            }
            if let (Some(writer), Some(pcm)) = (&mut state.raw, raw) {
                writer.append(pcm).map_err(persistence)?;
            }
            Ok(())
        })();
        if let Err(error) = &result {
            state.failed = Some(error.to_string());
        }
        result
    }

    pub fn finalize(&self) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        if state.discarded {
            return Ok(());
        }
        if let Some(error) = &state.failed {
            return Err(persistence(error));
        }
        let result: Result<(), BackendError> = (|| {
            for wav in [&state.main, &state.raw].into_iter().flatten() {
                wav.file().sync_data().map_err(persistence)?;
            }
            Ok(())
        })();
        if let Err(error) = &result {
            state.failed = Some(error.to_string());
        }
        state.finalized = true;
        result
    }

    pub fn fail(&self, error: &BackendError) {
        if let Ok(mut state) = self.state.lock() {
            state.failed.get_or_insert_with(|| error.to_string());
        }
    }

    pub fn with_main<R>(
        &self,
        f: impl FnOnce(&mut File) -> Result<R, BackendError>,
    ) -> Result<R, BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        if let Some(error) = &state.failed {
            return Err(persistence(error));
        }
        if state.discarded {
            return Err(persistence("recording archive was discarded"));
        }
        let writer = state
            .main
            .as_mut()
            .ok_or_else(|| persistence("processed recording archive unavailable"))?;
        f(writer.file_mut())
    }

    pub fn relocate(&self, permanent: bool) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        if state.discarded {
            return Err(persistence("recording archive was discarded"));
        }
        let directory = if permanent {
            self.root.join("quick-notes/recordings")
        } else {
            self.root.join("recordings")
        };
        std::fs::create_dir_all(&directory).map_err(persistence)?;
        let SessionArchiveState { main, raw, .. } = &mut *state;
        for wav in [main, raw].into_iter().flatten() {
            let name = wav
                .path()
                .file_name()
                .ok_or_else(|| persistence("archive filename missing"))?;
            let target = directory.join(name);
            if target != wav.path() {
                std::fs::hard_link(wav.path(), &target).map_err(persistence)?;
                if let Err(error) = std::fs::remove_file(wav.path()) {
                    let _ = std::fs::remove_file(&target);
                    return Err(persistence(error));
                }
                wav.set_path(target);
            }
        }
        Ok(())
    }

    pub fn discard_now(&self) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        state.discarded = true;
        let mut first = None;
        for wav in [&state.main, &state.raw].into_iter().flatten() {
            if let Err(error) = std::fs::remove_file(wav.path()) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    first.get_or_insert(error);
                }
            }
        }
        first.map_or(Ok(()), |error| Err(persistence(error)))
    }
}

impl RecordingArchive for FileSessionArchive {
    fn is_available(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| s.main.is_some() && s.failed.is_none() && !s.discarded)
    }

    fn write_error(&self) -> Option<String> {
        self.state.lock().ok().and_then(|s| s.failed.clone())
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.with_main(canonical_archive_pcm_len))
                .await
                .map_err(persistence)?
        })
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                this.with_main(|file| read_canonical_archive_pcm_range(file, offset, len))
            })
            .await
            .map_err(persistence)?
        })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                this.with_main(|file| {
                    let len = canonical_archive_pcm_len(file)?;
                    let len = usize::try_from(len).map_err(persistence)?;
                    read_canonical_archive_pcm_range(file, 0, len)
                })
            })
            .await
            .map_err(persistence)?
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.discard_now())
                .await
                .map_err(persistence)?
        })
    }

    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.relocate(true))
                .await
                .map_err(persistence)?
        })
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || this.relocate(false))
                .await
                .map_err(persistence)?
        })
    }
}

/// Path-backed `RecordingArchive` for hosts that stream to a WAV file on a capture thread and
/// expose reads via the file path once available.
pub struct PathRecordingArchive {
    pub path: PathBuf,
    pub available: Arc<AtomicBool>,
}

impl PathRecordingArchive {
    pub fn new(path: PathBuf, available: Arc<AtomicBool>) -> Self {
        Self { path, available }
    }
}

impl RecordingArchive for PathRecordingArchive {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let path = self.path.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut file = File::open(path).map_err(persistence)?;
                canonical_archive_pcm_len(&mut file)
            })
            .await
            .map_err(persistence)?
        })
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let path = self.path.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut file = File::open(path).map_err(persistence)?;
                read_canonical_archive_pcm_range(&mut file, offset, len)
            })
            .await
            .map_err(persistence)?
        })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let path = self.path.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let wav = std::fs::read(path).map_err(persistence)?;
                decode_dictation_wav(&wav).map(ToOwned::to_owned)
            })
            .await
            .map_err(persistence)?
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.path.clone();
        let available = Arc::clone(&self.available);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || match std::fs::remove_file(path) {
                Ok(()) => {
                    available.store(false, Ordering::Release);
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    available.store(false, Ordering::Release);
                    Ok(())
                }
                Err(error) => Err(persistence(error)),
            })
            .await
            .map_err(persistence)?
        })
    }
}

/// Retention pruning for a recordings directory containing `.wav` files.
///
/// - When `group_by_session_stem` is `true`, only UUID-named `.wav` / `.raw.wav` pairs are grouped
///   by session UUID and pruned together (preserving `reserve_slots` for an imminent new session).
/// - When `false`, every `.wav` file is pruned individually by age (`retention_days`) then count
///   (`max_entries`, clamped to `1..=HISTORY_CAP`).
pub fn prune_wav_recordings(
    dir: &Path,
    retention_days: u32,
    max_entries: Option<u32>,
    group_by_session_stem: bool,
    reserve_slots: usize,
    is_leased: impl Fn(&Path) -> bool,
    remove_file: impl Fn(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let cap = max_entries
        .map(|count| (count as usize).clamp(1, crate::history::HISTORY_CAP))
        .unwrap_or(crate::history::HISTORY_CAP);
    let now = SystemTime::now();

    if group_by_session_stem {
        let mut groups: HashMap<uuid::Uuid, (SystemTime, Vec<PathBuf>)> = HashMap::new();
        for entry in std::fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let session_stem = stem.strip_suffix(".raw").unwrap_or(stem);
            let Ok(session_id) = uuid::Uuid::parse_str(session_stem) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            groups
                .entry(session_id)
                .and_modify(|group| {
                    group.0 = group.0.max(modified);
                    group.1.push(path.clone());
                })
                .or_insert_with(|| (modified, vec![path]));
        }
        groups.retain(|_, (modified, paths)| {
            let expired = retention_days > 0
                && now
                    .duration_since(*modified)
                    .is_ok_and(|age| age.as_secs() > u64::from(retention_days) * 86_400);
            if expired && !paths.iter().any(|path| is_leased(path)) {
                for path in paths {
                    let _ = remove_file(path);
                }
                return false;
            }
            true
        });
        let mut ordered: Vec<_> = groups.into_iter().collect();
        ordered.sort_by_key(|(_, (modified, _))| std::cmp::Reverse(*modified));
        for (_, (_, paths)) in ordered.into_iter().skip(cap.saturating_sub(reserve_slots)) {
            if paths.iter().any(|path| is_leased(path)) {
                continue;
            }
            for path in paths {
                let _ = remove_file(&path);
            }
        }
        return Ok(());
    }

    if retention_days > 0 {
        let cutoff = now - Duration::from_secs(u64::from(retention_days) * 86_400);
        for entry in std::fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
                continue;
            }
            if is_leased(&path) {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if modified < cutoff {
                if let Err(err) = remove_file(&path) {
                    log::warn!("[recordings] prune (days) remove failed for {path:?}: {err}");
                }
            }
        }
    }

    let mut entries: Vec<(PathBuf, SystemTime)> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect();
    if entries.len() <= cap {
        return Ok(());
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    for (path, _) in entries.into_iter().skip(cap.saturating_sub(reserve_slots)) {
        if is_leased(&path) {
            continue;
        }
        if let Err(err) = remove_file(&path) {
            log::warn!("[recordings] prune (count) remove failed for {path:?}: {err}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "openless-{prefix}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn canonical_live_header_range_and_discard() {
        let root = temp_root("wav-archive");
        let a = FileSessionArchive::create(root.clone(), "abcdef-123", false, true, true).unwrap();
        a.append(Some(&[1, 0, 2, 0]), Some(&[3, 0])).unwrap();
        assert_eq!(a.with_main(canonical_archive_pcm_len).unwrap(), 4);
        assert_eq!(
            a.with_main(|f| read_canonical_archive_pcm_range(f, 2, 2))
                .unwrap(),
            [2, 0]
        );
        assert!(a
            .with_main(|f| read_canonical_archive_pcm_range(f, 1, 2))
            .is_err());
        assert!(a
            .with_main(|f| read_canonical_archive_pcm_range(f, 4, 2))
            .is_err());
        a.finalize().unwrap();
        a.discard_now().unwrap();
        a.discard_now().unwrap();
        assert!(!a.is_available());
        assert!(!root.join("recordings/abcdef-123.wav").exists());
        assert!(!root.join("recordings/abcdef-123.raw.wav").exists());
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn collision_never_overwrites_existing_and_traversal_rejected() {
        let root = temp_root("wav-collision");
        let a = FileSessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        a.append(Some(&[4, 0]), None).unwrap();
        assert!(FileSessionArchive::create(root.clone(), "aa", false, true, false).is_err());
        assert!(FileSessionArchive::create(root.clone(), "../other", false, true, false).is_err());
        assert_eq!(a.with_main(canonical_archive_pcm_len).unwrap(), 2);
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn promote_demote_keeps_writer_and_raw_pair() {
        let root = temp_root("wav-relocate");
        let a = FileSessionArchive::create(root.clone(), "aa", false, true, true).unwrap();
        a.append(Some(&[1, 0]), Some(&[2, 0])).unwrap();
        a.relocate(true).unwrap();
        a.append(Some(&[3, 0]), Some(&[4, 0])).unwrap();
        assert!(root.join("quick-notes/recordings/aa.raw.wav").exists());
        a.relocate(false).unwrap();
        a.finalize().unwrap();
        assert_eq!(a.with_main(canonical_archive_pcm_len).unwrap(), 4);
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failure_is_latched_and_cannot_be_misreported_as_available() {
        let root = temp_root("wav-latched");
        let a = FileSessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        assert!(a.append(Some(&[1]), None).is_err());
        assert!(!a.is_available());
        assert!(a.finalize().is_err());
        assert!(a.with_main(canonical_archive_pcm_len).is_err());
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn path_archive_range_reads_preserve_bounds_and_validate_final_lengths() {
        let path = std::env::temp_dir().join(format!(
            "openless-path-archive-range-{}.wav",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(
            &path,
            crate::audio::encode_dictation_wav(&[1, 2, 3, 4, 5, 6]).unwrap(),
        )
        .unwrap();
        let archive = PathRecordingArchive::new(path.clone(), Arc::new(AtomicBool::new(true)));
        assert_eq!(archive.pcm_byte_len().await.unwrap(), 6);
        assert_eq!(archive.read_pcm_range(2, 4).await.unwrap(), [3, 4, 5, 6]);
        assert!(archive.read_pcm_range(4, 4).await.is_err());
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(46)
            .unwrap();
        assert!(archive.pcm_byte_len().await.is_err());
        archive.discard().await.unwrap();
    }
}
