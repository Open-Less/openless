use std::collections::HashMap;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use futures_util::future::BoxFuture;

use crate::{BackendError, BackendErrorCode, RecordingArchive, RecordingPlan, SessionId};

/// Upper bound (~128 seconds at 16 kHz Int16 mono) for keeping an ephemeral
/// recording archive entirely in RAM before transparently spilling to disk.
const IN_MEMORY_SPILL_BYTES: usize = 4 * 1024 * 1024;

enum ArchiveBackend {
    /// Immediate disk file (legacy/debug mode: live header sizes updated on append).
    LiveDisk(crate::fs_ops::File),
    /// Buffered disk file (header patched once on finish; zero per-chunk seeks).
    BufferedDisk(BufWriter<crate::fs_ops::File>),
    /// Pure in-memory PCM buffer (zero disk syscalls until >4 MiB spill or
    /// `demote_to_ordinary_recording`/`promote_to_quick_note`).
    Memory {
        directory: PathBuf,
        retention_days: u32,
        max_entries: Option<u32>,
        pcm: Vec<u8>,
    },
    /// Finalized on disk (closed file at `path`).
    ClosedDisk,
    /// Finalized in RAM (never touched disk; discarded in O(1) on success).
    FinalizedMemory {
        directory: PathBuf,
        retention_days: u32,
        max_entries: Option<u32>,
        pcm: Vec<u8>,
    },
    /// Failed or discarded.
    Inactive,
}

pub(super) struct ExternalRecordingArchive {
    path: PathBuf,
    writer: Mutex<(ArchiveBackend, u32)>,
    cleanup_paths: Mutex<Vec<PathBuf>>,
    available: AtomicBool,
}

fn prune_recordings_directory(
    directory: &Path,
    current_path: &Path,
    retention_days: u32,
    max_entries: Option<u32>,
) -> std::io::Result<()> {
    crate::fs_ops::create_dir_all(directory)?;
    let current_session = recording_session(current_path);
    let mut groups: HashMap<uuid::Uuid, (SystemTime, Vec<PathBuf>)> = HashMap::new();
    for entry in crate::fs_ops::read_dir(directory)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
            continue;
        }
        let Some(session_id) = recording_session(&path) else {
            continue;
        };
        if Some(session_id) == current_session {
            continue;
        }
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
    let now = SystemTime::now();
    groups.retain(|_, (modified, paths)| {
        let expired = retention_days > 0
            && now
                .duration_since(*modified)
                .is_ok_and(|age| age.as_secs() > u64::from(retention_days) * 86_400);
        if expired {
            for path in paths {
                let _ = crate::fs_ops::remove_file(path);
            }
        }
        !expired
    });
    let cap = max_entries
        .map(|count| (count as usize).clamp(1, crate::history::HISTORY_CAP))
        .unwrap_or(crate::history::HISTORY_CAP);
    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by_key(|(_, (modified, _))| std::cmp::Reverse(*modified));
    for (_, (_, paths)) in ordered.into_iter().skip(cap.saturating_sub(1)) {
        for path in paths {
            let _ = crate::fs_ops::remove_file(path);
        }
    }
    Ok(())
}

fn recording_session(path: &Path) -> Option<uuid::Uuid> {
    let stem = path.file_stem()?.to_str()?;
    uuid::Uuid::parse_str(stem.strip_suffix(".raw").unwrap_or(stem)).ok()
}

fn open_buffered_wav(
    directory: &Path,
    path: &Path,
    retention_days: u32,
    max_entries: Option<u32>,
    pcm: &[u8],
) -> std::io::Result<BufWriter<crate::fs_ops::File>> {
    prune_recordings_directory(directory, path, retention_days, max_entries)?;
    let mut file = crate::fs_ops::create_private_file(path)?;
    file.write_all(&crate::audio::encode_dictation_wav(&[]).expect("empty PCM is valid"))?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    writer.write_all(pcm)?;
    Ok(writer)
}

fn flush_buffered_wav(
    writer: &mut BufWriter<crate::fs_ops::File>,
    pcm_bytes: u32,
) -> std::io::Result<()> {
    writer.flush()?;
    let file = writer.get_mut();
    file.seek(SeekFrom::Start(4))?;
    file.write_all(&(36 + pcm_bytes).to_le_bytes())?;
    file.seek(SeekFrom::Start(40))?;
    file.write_all(&pcm_bytes.to_le_bytes())?;
    file.seek(SeekFrom::End(0))?;
    Ok(())
}

impl ExternalRecordingArchive {
    pub(super) fn create(
        directory: &Path,
        session_id: SessionId,
        plan: &RecordingPlan,
        reserved_sessions: usize,
    ) -> std::io::Result<Self> {
        Self::create_named(
            directory,
            format!("{session_id}.wav"),
            plan,
            reserved_sessions,
        )
    }

    pub(super) fn create_raw(
        directory: &Path,
        session_id: SessionId,
        plan: &RecordingPlan,
        reserved_sessions: usize,
    ) -> std::io::Result<Self> {
        Self::create_named(
            directory,
            format!("{session_id}.raw.wav"),
            plan,
            reserved_sessions,
        )
    }

    /// Creates a zero-disk-syscall memory-first archive for ephemeral short
    /// dictations (iOS / high-frequency mobile capture). Spills to disk lazily
    /// only when exceeding `IN_MEMORY_SPILL_BYTES` (~128s) or when explicitly
    /// promoted/retained on failure, and uses buffered single-header-patch I/O
    /// when `plan.archive_successful_recording` is enabled.
    pub(super) fn create_memory_first(
        directory: &Path,
        session_id: SessionId,
        plan: &RecordingPlan,
        raw_suffix: bool,
    ) -> std::io::Result<Self> {
        let file_name = if raw_suffix {
            format!("{session_id}.raw.wav")
        } else {
            format!("{session_id}.wav")
        };
        let path = directory.join(file_name);
        if plan.archive_successful_recording {
            let writer =
                open_buffered_wav(directory, &path, plan.retention_days, plan.max_entries, &[])?;
            Ok(Self {
                path,
                writer: Mutex::new((ArchiveBackend::BufferedDisk(writer), 0)),
                cleanup_paths: Mutex::new(Vec::new()),
                available: AtomicBool::new(false),
            })
        } else {
            Ok(Self {
                path,
                writer: Mutex::new((
                    ArchiveBackend::Memory {
                        directory: directory.to_path_buf(),
                        retention_days: plan.retention_days,
                        max_entries: plan.max_entries,
                        pcm: Vec::with_capacity(64 * 1024),
                    },
                    0,
                )),
                cleanup_paths: Mutex::new(Vec::new()),
                available: AtomicBool::new(false),
            })
        }
    }

    fn create_named(
        directory: &Path,
        file_name: String,
        plan: &RecordingPlan,
        reserved_sessions: usize,
    ) -> std::io::Result<Self> {
        crate::fs_ops::create_dir_all(directory)?;
        let entries = crate::fs_ops::read_dir(directory)?
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                let modified = metadata.modified().ok()?;
                Some((entry.path(), modified))
            })
            .collect::<Vec<_>>();
        let keep = crate::recording_retention::session_cap(plan.max_entries)
            .saturating_sub(reserved_sessions);
        for path in crate::recording_retention::expired_recordings(
            entries,
            plan.retention_days,
            keep,
            SystemTime::now(),
        ) {
            let _ = crate::fs_ops::remove_file(path);
        }

        let path = directory.join(file_name);
        let mut file = crate::fs_ops::create_private_file(&path)?;
        file.write_all(&crate::audio::dictation_wav_header(0))?;
        Ok(Self {
            path,
            writer: Mutex::new((ArchiveBackend::LiveDisk(file), 0)),
            cleanup_paths: Mutex::new(Vec::new()),
            available: AtomicBool::new(false),
        })
    }

    pub(super) fn path(&self) -> PathBuf {
        self.path.clone()
    }

    pub(super) fn add_cleanup_path(&self, path: PathBuf) {
        self.cleanup_paths
            .lock()
            .expect("external archive cleanup lock poisoned")
            .push(path);
    }

    pub(super) fn append(&self, pcm: &[u8]) {
        if pcm.is_empty() {
            return;
        }
        let mut writer = self.writer.lock().expect("external archive lock poisoned");
        let Some(next_size) = u32::try_from(pcm.len())
            .ok()
            .and_then(|size| writer.1.checked_add(size))
            .filter(|size| *size <= u32::MAX - 36)
        else {
            log::warn!("[remote-input] 写入录音归档失败：exceeds WAV size limit");
            writer.0 = ArchiveBackend::Inactive;
            self.available.store(false, Ordering::Release);
            return;
        };

        let result: std::io::Result<()> = match &mut writer.0 {
            ArchiveBackend::Inactive
            | ArchiveBackend::ClosedDisk
            | ArchiveBackend::FinalizedMemory { .. } => {
                return;
            }
            ArchiveBackend::Memory {
                directory,
                retention_days,
                max_entries,
                pcm: mem,
            } => {
                if mem.len().saturating_add(pcm.len()) <= IN_MEMORY_SPILL_BYTES {
                    mem.extend_from_slice(pcm);
                    Ok(())
                } else {
                    // Long recording (>128s): transparently spill to a buffered disk WAV.
                    open_buffered_wav(directory, &self.path, *retention_days, *max_entries, mem)
                        .and_then(|mut disk| {
                            disk.write_all(pcm)?;
                            Ok(disk)
                        })
                        .map(|disk| writer.0 = ArchiveBackend::BufferedDisk(disk))
                }
            }
            ArchiveBackend::BufferedDisk(bw) => bw.write_all(pcm),
            ArchiveBackend::LiveDisk(file) => (|| -> std::io::Result<()> {
                file.write_all(pcm)?;
                file.seek(SeekFrom::Start(4))?;
                file.write_all(&(36 + next_size).to_le_bytes())?;
                file.seek(SeekFrom::Start(40))?;
                file.write_all(&next_size.to_le_bytes())?;
                file.seek(SeekFrom::End(0))?;
                Ok(())
            })(),
        };

        if let Err(error) = result {
            log::warn!("[remote-input] 写入录音归档失败：{error}");
            writer.0 = ArchiveBackend::Inactive;
            self.available.store(false, Ordering::Release);
        } else {
            writer.1 = next_size;
            self.available.store(true, Ordering::Release);
        }
    }

    pub(super) fn finish(&self) {
        let mut writer = self.writer.lock().expect("external archive lock poisoned");
        let total = writer.1;
        let current = std::mem::replace(&mut writer.0, ArchiveBackend::Inactive);
        match current {
            ArchiveBackend::Memory {
                directory,
                retention_days,
                max_entries,
                pcm,
            } => {
                if total == 0 || pcm.is_empty() {
                    self.available.store(false, Ordering::Release);
                } else {
                    writer.0 = ArchiveBackend::FinalizedMemory {
                        directory,
                        retention_days,
                        max_entries,
                        pcm,
                    };
                    self.available.store(true, Ordering::Release);
                }
            }
            ArchiveBackend::BufferedDisk(mut bw) => {
                if total == 0 {
                    drop(bw);
                    let _ = crate::fs_ops::remove_file(&self.path);
                    self.available.store(false, Ordering::Release);
                    return;
                }
                if let Err(error) = flush_buffered_wav(&mut bw, total) {
                    log::warn!("[remote-input] 写入缓冲录音归档失败：{error}");
                    self.available.store(false, Ordering::Release);
                } else {
                    writer.0 = ArchiveBackend::ClosedDisk;
                }
            }
            ArchiveBackend::LiveDisk(file) => {
                if total == 0 {
                    drop(file);
                    let _ = crate::fs_ops::remove_file(&self.path);
                    self.available.store(false, Ordering::Release);
                    return;
                }
                if let Err(error) = file.sync_data() {
                    log::warn!("[remote-input] 同步录音归档失败：{error}");
                    self.available.store(false, Ordering::Release);
                } else {
                    writer.0 = ArchiveBackend::ClosedDisk;
                }
            }
            other => {
                writer.0 = other;
            }
        }
    }

    fn flush_memory_to_disk_locked(&self, writer: &mut (ArchiveBackend, u32)) -> Result<(), BackendError> {
        let current = std::mem::replace(&mut writer.0, ArchiveBackend::Inactive);
        let result = match current {
            ArchiveBackend::FinalizedMemory {
                directory,
                retention_days,
                max_entries,
                pcm,
            } => open_buffered_wav(&directory, &self.path, retention_days, max_entries, &pcm)
                .and_then(|mut disk| flush_buffered_wav(&mut disk, writer.1))
                .map(|()| ArchiveBackend::ClosedDisk),
            ArchiveBackend::Memory {
                directory,
                retention_days,
                max_entries,
                pcm,
            } => open_buffered_wav(&directory, &self.path, retention_days, max_entries, &pcm)
                .map(ArchiveBackend::BufferedDisk),
            other => Ok(other),
        };
        match result {
            Ok(backend) => {
                writer.0 = backend;
                Ok(())
            }
            Err(error) => {
                self.available.store(false, Ordering::Release);
                Err(archive_persistence_error(error))
            }
        }
    }
}

fn archive_persistence_error(error: std::io::Error) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, error.to_string())
}

impl RecordingArchive for ExternalRecordingArchive {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            self.flush_memory_to_disk_locked(&mut writer)
        };
        Box::pin(async move { result })
    }

    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            self.flush_memory_to_disk_locked(&mut writer)
        };
        Box::pin(async move { result })
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            let (backend, pcm_bytes) = &mut *writer;
            match backend {
                ArchiveBackend::Memory { pcm, .. }
                | ArchiveBackend::FinalizedMemory { pcm, .. } => {
                    let len = pcm.len() as u64;
                    return Box::pin(async move { Ok(len) });
                }
                ArchiveBackend::BufferedDisk(disk) => {
                    if let Err(error) = flush_buffered_wav(disk, *pcm_bytes) {
                        return Box::pin(async move { Err(archive_persistence_error(error)) });
                    }
                }
                _ => {}
            }
        }
        let path = self.path.clone();
        Box::pin(async move {
            let mut file = crate::fs_ops::open_file(path).map_err(|error| {
                BackendError::new(BackendErrorCode::Persistence, error.to_string())
            })?;
            crate::audio::canonical_archive_pcm_len(&mut file)
        })
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            let (backend, pcm_bytes) = &mut *writer;
            match backend {
                ArchiveBackend::Memory { pcm, .. }
                | ArchiveBackend::FinalizedMemory { pcm, .. } => {
                    let start = usize::try_from(offset).unwrap_or(usize::MAX);
                    let end = start.checked_add(len);
                    let slice = match end {
                        Some(end) if end <= pcm.len() => Ok(pcm[start..end].to_vec()),
                        _ => Err(BackendError::new(
                            BackendErrorCode::Persistence,
                            "remote recording range exceeds archived PCM length",
                        )),
                    };
                    return Box::pin(async move { slice });
                }
                ArchiveBackend::BufferedDisk(disk) => {
                    if let Err(error) = flush_buffered_wav(disk, *pcm_bytes) {
                        return Box::pin(async move { Err(archive_persistence_error(error)) });
                    }
                }
                _ => {}
            }
        }
        let path = self.path.clone();
        Box::pin(async move {
            let mut file = crate::fs_ops::open_file(path).map_err(|error| {
                BackendError::new(BackendErrorCode::Persistence, error.to_string())
            })?;
            crate::audio::read_canonical_archive_pcm_range(&mut file, offset, len)
        })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            let (backend, pcm_bytes) = &mut *writer;
            match backend {
                ArchiveBackend::Memory { pcm, .. }
                | ArchiveBackend::FinalizedMemory { pcm, .. } => {
                    let out = if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
                        Err(BackendError::new(
                            BackendErrorCode::Persistence,
                            "remote recording WAV is empty or invalid",
                        ))
                    } else {
                        Ok(pcm.clone())
                    };
                    return Box::pin(async move { out });
                }
                ArchiveBackend::BufferedDisk(disk) => {
                    if let Err(error) = flush_buffered_wav(disk, *pcm_bytes) {
                        return Box::pin(async move { Err(archive_persistence_error(error)) });
                    }
                }
                _ => {}
            }
        }
        let path = self.path.clone();
        Box::pin(async move {
            let wav = crate::fs_ops::read(path).map_err(|error| {
                BackendError::new(BackendErrorCode::Persistence, error.to_string())
            })?;
            let pcm = crate::audio::decode_dictation_wav(&wav).map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    "remote recording WAV is empty or invalid",
                )
            })?;
            if pcm.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "remote recording WAV is empty or invalid",
                ));
            }
            Ok(pcm.to_vec())
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let was_memory_only = {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            let prev = std::mem::replace(&mut writer.0, ArchiveBackend::Inactive);
            matches!(
                prev,
                ArchiveBackend::Memory { .. } | ArchiveBackend::FinalizedMemory { .. }
            )
        };
        let result = if was_memory_only {
            Ok(())
        } else {
            match crate::fs_ops::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(archive_persistence_error(error)),
            }
        };
        if result.is_ok() {
            self.available.store(false, Ordering::Release);
            for path in self
                .cleanup_paths
                .lock()
                .expect("external archive cleanup lock poisoned")
                .drain(..)
            {
                let _ = crate::fs_ops::remove_file(path);
            }
        }
        Box::pin(async move { result })
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;

    #[tokio::test]
    async fn finalized_memory_materialization_keeps_retention_and_entry_limit() {
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        crate::fs_ops::create_dir_all(&directory).unwrap();
        let mut plan = crate::DictationContext::default().recording;
        plan.archive_successful_recording = false;
        plan.retention_days = 0;
        plan.max_entries = Some(2);
        let old = directory.join(format!("{}.wav", uuid::Uuid::new_v4()));
        let older = directory.join(format!("{}.wav", uuid::Uuid::new_v4()));
        for (path, days) in [(&old, 45), (&older, 60)] {
            let modified = (SystemTime::now() - std::time::Duration::from_secs(days * 86_400))
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            crate::fs_ops::write_archive_file(path, &mut std::io::empty(), 0o600, Some(modified))
                .unwrap();
        }
        let archive = ExternalRecordingArchive::create_memory_first(
            &directory,
            SessionId::new(),
            &plan,
            false,
        )
        .unwrap();
        archive.append(&[1, 2]);
        archive.finish();
        assert!(!archive.path().exists());
        archive.demote_to_ordinary_recording().await.unwrap();
        assert!(
            old.exists(),
            "retention disabled: keep recordings older than 30 days"
        );
        assert!(
            !older.exists(),
            "entry limit still prunes the oldest recording"
        );
        assert_eq!(archive.read_pcm().await.unwrap(), [1, 2]);
        crate::fs_ops::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn promotion_mid_capture_keeps_appending_and_discard_cleans_raw_sidecar() {
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut plan = crate::DictationContext::default().recording;
        plan.archive_successful_recording = false;
        plan.retention_days = 0;
        let create = || {
            ExternalRecordingArchive::create_memory_first(
                &directory,
                SessionId::new(),
                &plan,
                false,
            )
            .unwrap()
        };
        let archive = create();
        archive.append(&[1, 2]);
        archive.promote_to_quick_note().await.unwrap();
        archive.append(&[3, 4]);
        assert_eq!(archive.pcm_byte_len().await.unwrap(), 4);
        archive.append(&[5, 6]);
        assert_eq!(archive.read_pcm_range(2, 4).await.unwrap(), [3, 4, 5, 6]);
        archive.append(&[7, 8]);
        assert_eq!(archive.read_pcm().await.unwrap(), [1, 2, 3, 4, 5, 6, 7, 8]);
        archive.finish();
        archive.discard().await.unwrap();

        let memory = create();
        let raw = memory.path().with_extension("raw.wav");
        crate::fs_ops::write(&raw, [0, 0]).unwrap();
        memory.add_cleanup_path(raw.clone());
        memory.append(&[1, 2]);
        memory.finish();
        memory.discard().await.unwrap();
        assert!(!crate::fs_ops::exists(raw).unwrap());
        crate::fs_ops::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn external_archive_reads_ranges_and_refuses_truncated_payloads() {
        let directory =
            std::env::temp_dir().join(format!("openless-external-range-{}", uuid::Uuid::new_v4()));
        let archive = ExternalRecordingArchive::create(
            &directory,
            SessionId::new(),
            &crate::DictationContext::default().recording,
            1,
        )
        .unwrap();
        archive.append(&[1, 2, 3, 4, 5, 6]);
        archive.finish();
        assert_eq!(archive.pcm_byte_len().await.unwrap(), 6);
        assert_eq!(archive.read_pcm_range(2, 4).await.unwrap(), [3, 4, 5, 6]);
        assert!(archive.read_pcm_range(4, 4).await.is_err());
        crate::fs_ops::OpenOptions::new()
            .write(true)
            .open(&archive.path)
            .unwrap()
            .set_len(46)
            .unwrap();
        assert!(archive.pcm_byte_len().await.is_err());
        archive.discard().await.unwrap();
        crate::fs_ops::remove_dir_all(directory).unwrap();
    }
}
