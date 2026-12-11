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
    FinalizedMemory(Vec<u8>),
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
    retention_days: u32,
    max_entries: Option<u32>,
) -> std::io::Result<()> {
    crate::fs_ops::create_dir_all(directory)?;
    let mut groups: HashMap<uuid::Uuid, (SystemTime, Vec<PathBuf>)> = HashMap::new();
    for entry in crate::fs_ops::read_dir(directory)?.flatten() {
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

fn write_complete_wav_file(
    directory: &Path,
    path: &Path,
    retention_days: u32,
    max_entries: Option<u32>,
    pcm: &[u8],
) -> std::io::Result<()> {
    prune_recordings_directory(directory, retention_days, max_entries)?;
    let wav = crate::audio::encode_dictation_wav(pcm)
        .map_err(|err| std::io::Error::other(err.message))?;
    let mut file = crate::fs_ops::create_private_file(path)?;
    file.write_all(&wav)?;
    Ok(())
}

impl ExternalRecordingArchive {
    pub(super) fn create(
        directory: &Path,
        session_id: SessionId,
        plan: &RecordingPlan,
    ) -> std::io::Result<Self> {
        Self::create_named(directory, format!("{session_id}.wav"), plan)
    }

    pub(super) fn create_raw(
        directory: &Path,
        session_id: SessionId,
        plan: &RecordingPlan,
    ) -> std::io::Result<Self> {
        Self::create_named(directory, format!("{session_id}.raw.wav"), plan)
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
            prune_recordings_directory(directory, plan.retention_days, plan.max_entries)?;
            let mut file = crate::fs_ops::create_private_file(&path)?;
            file.write_all(&crate::audio::encode_dictation_wav(&[]).expect("empty PCM is valid"))?;
            Ok(Self {
                path,
                writer: Mutex::new((ArchiveBackend::BufferedDisk(BufWriter::with_capacity(64 * 1024, file)), 0)),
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
    ) -> std::io::Result<Self> {
        prune_recordings_directory(directory, plan.retention_days, plan.max_entries)?;
        let path = directory.join(file_name);
        let mut file = crate::fs_ops::create_private_file(&path)?;
        file.write_all(&crate::audio::encode_dictation_wav(&[]).expect("empty PCM is valid"))?;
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
            ArchiveBackend::Inactive | ArchiveBackend::ClosedDisk | ArchiveBackend::FinalizedMemory(_) => {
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
                    let dir = directory.clone();
                    let ret = *retention_days;
                    let max_e = *max_entries;
                    let existing = std::mem::take(mem);
                    (|| -> std::io::Result<()> {
                        prune_recordings_directory(&dir, ret, max_e)?;
                        let file = crate::fs_ops::create_private_file(&self.path)?;
                        let mut bw = BufWriter::with_capacity(64 * 1024, file);
                        bw.write_all(&crate::audio::encode_dictation_wav(&[]).expect("empty PCM is valid"))?;
                        bw.write_all(&existing)?;
                        bw.write_all(pcm)?;
                        writer.0 = ArchiveBackend::BufferedDisk(bw);
                        Ok(())
                    })()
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
            ArchiveBackend::Memory { pcm, .. } => {
                if total == 0 || pcm.is_empty() {
                    self.available.store(false, Ordering::Release);
                } else {
                    writer.0 = ArchiveBackend::FinalizedMemory(pcm);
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
                let finalize_res = (|| -> std::io::Result<()> {
                    bw.flush()?;
                    let mut file = bw.into_inner().map_err(|e| e.into_error())?;
                    file.seek(SeekFrom::Start(4))?;
                    file.write_all(&(36 + total).to_le_bytes())?;
                    file.seek(SeekFrom::Start(40))?;
                    file.write_all(&total.to_le_bytes())?;
                    Ok(())
                })();
                if let Err(error) = finalize_res {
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
        match current {
            ArchiveBackend::FinalizedMemory(pcm) => {
                let dir = self
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."));
                write_complete_wav_file(&dir, &self.path, 30, None, &pcm).map_err(|err| {
                    self.available.store(false, Ordering::Release);
                    BackendError::new(BackendErrorCode::Persistence, err.to_string())
                })?;
                writer.0 = ArchiveBackend::ClosedDisk;
                self.available.store(true, Ordering::Release);
                Ok(())
            }
            ArchiveBackend::Memory {
                directory,
                retention_days,
                max_entries,
                pcm,
            } => {
                if pcm.is_empty() {
                    self.available.store(false, Ordering::Release);
                    return Ok(());
                }
                write_complete_wav_file(&directory, &self.path, retention_days, max_entries, &pcm)
                    .map_err(|err| {
                        self.available.store(false, Ordering::Release);
                        BackendError::new(BackendErrorCode::Persistence, err.to_string())
                    })?;
                writer.0 = ArchiveBackend::ClosedDisk;
                self.available.store(true, Ordering::Release);
                Ok(())
            }
            other => {
                writer.0 = other;
                Ok(())
            }
        }
    }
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
            let writer = self.writer.lock().expect("external archive lock poisoned");
            match &writer.0 {
                ArchiveBackend::Memory { pcm, .. } | ArchiveBackend::FinalizedMemory(pcm) => {
                    let len = pcm.len() as u64;
                    return Box::pin(async move { Ok(len) });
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
            let writer = self.writer.lock().expect("external archive lock poisoned");
            match &writer.0 {
                ArchiveBackend::Memory { pcm, .. } | ArchiveBackend::FinalizedMemory(pcm) => {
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
            let writer = self.writer.lock().expect("external archive lock poisoned");
            match &writer.0 {
                ArchiveBackend::Memory { pcm, .. } | ArchiveBackend::FinalizedMemory(pcm) => {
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
                _ => {}
            }
        }
        let path = self.path.clone();
        Box::pin(async move {
            let wav = crate::fs_ops::read(path).map_err(|error| {
                BackendError::new(BackendErrorCode::Persistence, error.to_string())
            })?;
            if wav.len() <= 44
                || &wav[..4] != b"RIFF"
                || &wav[8..12] != b"WAVE"
                || !(wav.len() - 44).is_multiple_of(2)
            {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "remote recording WAV is empty or invalid",
                ));
            }
            Ok(wav[44..].to_vec())
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let was_memory_only = {
            let mut writer = self.writer.lock().expect("external archive lock poisoned");
            let prev = std::mem::replace(&mut writer.0, ArchiveBackend::Inactive);
            matches!(
                prev,
                ArchiveBackend::Memory { .. } | ArchiveBackend::FinalizedMemory(_)
            )
        };
        if was_memory_only {
            self.available.store(false, Ordering::Release);
            self.cleanup_paths
                .lock()
                .expect("external archive cleanup lock poisoned")
                .clear();
            return Box::pin(async { Ok(()) });
        }
        let result = match crate::fs_ops::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(BackendError::new(
                BackendErrorCode::Persistence,
                error.to_string(),
            )),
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
    async fn external_archive_reads_ranges_and_refuses_truncated_payloads() {
        let directory =
            std::env::temp_dir().join(format!("openless-external-range-{}", uuid::Uuid::new_v4()));
        let archive = ExternalRecordingArchive::create(
            &directory,
            SessionId::new(),
            &crate::DictationContext::default().recording,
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
