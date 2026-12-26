use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

const RECORDING_SUBDIRS: [&[&str]; 2] = [&["recordings"], &["quick-notes", "recordings"]];
const HISTORY_MATERIALS_DIR: &str = "history-materials";
const MIN_WAV_BYTES: u64 = 44;
const MAX_WAV_CHUNKS: usize = 4096;

/// `KSDATAFORMAT_SUBTYPE_PCM` (`00000001-0000-0010-8000-00aa00389b71`).
const WAV_SUBFORMAT_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (`00000003-0000-0010-8000-00aa00389b71`).
const WAV_SUBFORMAT_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordingInspection {
    pub duration_ms: u64,
}

#[derive(Debug, Error)]
pub enum RecordingArchiveError {
    #[error("Invalid recording session ID")]
    InvalidSession,
    #[error("Recording not found")]
    NotFound,
    #[error("Unsafe recording archive path")]
    UnsafePath,
    #[error("Empty or invalid recording")]
    InvalidAudio,
    #[error("Invalid export path")]
    InvalidDestination,
    #[error("Choose a location outside the recording archive")]
    DestinationInsideArchive,
    #[error("Export destination cannot be a symbolic link or directory")]
    UnsafeDestination,
    #[error("{0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Error)]
pub enum HistoryDeleteError {
    #[error("Recording is active")]
    ActiveRecording,
    #[error("History entry unavailable")]
    EntryUnavailable,
    #[error("{0}")]
    Storage(#[from] crate::BackendError),
}

/// Validate a canonical lowercase hyphenated UUID session identifier.
pub fn canonical_recording_session_id(session_id: &str) -> Option<&str> {
    let parsed = uuid::Uuid::parse_str(session_id).ok()?;
    (parsed.to_string() == session_id).then_some(session_id)
}

/// Build the default export filename for a validated recording session ID.
pub fn recording_export_file_name(session_id: &str) -> Option<String> {
    canonical_recording_session_id(session_id).map(|id| format!("openless-recording-{id}.wav"))
}

enum RelativeDirState {
    Valid(PathBuf),
    Missing,
    Unsafe,
}

fn is_contained(root: &Path, candidate: &Path) -> bool {
    let Ok(root) = crate::fs_ops::canonicalize(root) else {
        return false;
    };
    crate::fs_ops::canonicalize(candidate).is_ok_and(|path| path.starts_with(root))
}

fn resolve_safe_subdir(root: &Path, segments: &[&str]) -> io::Result<RelativeDirState> {
    if root.as_os_str().is_empty() {
        return Ok(RelativeDirState::Unsafe);
    }
    let mut current = root.to_path_buf();
    for segment in segments {
        current.push(segment);
        match crate::fs_ops::symlink_metadata(&current) {
            Ok(meta) => {
                if !meta.is_dir() {
                    return Ok(RelativeDirState::Unsafe);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(RelativeDirState::Missing);
            }
            Err(error) => return Err(error),
        }
    }
    if !is_contained(root, &current) {
        return Ok(RelativeDirState::Unsafe);
    }
    Ok(RelativeDirState::Valid(current))
}

/// Authoritative recording lookup across `<data_dir>/recordings` and
/// `<data_dir>/quick-notes/recordings`.
///
/// Rejects non-canonical UUIDs, symlinked directories, symlink/non-regular target
/// files, out-of-root escapes, and header-only/empty WAV files (`<= 44` bytes).
pub fn locate_recording(
    data_dir: &Path,
    session_id: &str,
) -> Result<PathBuf, RecordingArchiveError> {
    let id =
        canonical_recording_session_id(session_id).ok_or(RecordingArchiveError::InvalidSession)?;
    locate_validated_id(data_dir, id)
}

/// Old history rows may use a non-UUID identifier. Only an existing history
/// row can opt into this read path. Retention and deletion remain UUID-only.
pub fn locate_history_recording(
    data_dir: &Path,
    entry: &crate::DictationSession,
) -> Result<PathBuf, RecordingArchiveError> {
    if !crate::history::is_safe_history_session_id(&entry.id) {
        return Err(RecordingArchiveError::InvalidSession);
    }
    locate_validated_id(data_dir, &entry.id)
}

fn locate_validated_id(data_dir: &Path, id: &str) -> Result<PathBuf, RecordingArchiveError> {
    let file_name = format!("{id}.wav");
    let mut saw_unsafe = false;

    for segments in RECORDING_SUBDIRS {
        let dir = match resolve_safe_subdir(data_dir, segments)? {
            RelativeDirState::Valid(dir) => dir,
            RelativeDirState::Missing => continue,
            RelativeDirState::Unsafe => {
                saw_unsafe = true;
                continue;
            }
        };
        let path = dir.join(&file_name);
        match crate::fs_ops::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.is_file() || !is_contained(data_dir, &path) {
                    saw_unsafe = true;
                    continue;
                }
                if meta.len() > MIN_WAV_BYTES {
                    return Ok(path);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(RecordingArchiveError::Io(error)),
        }
    }

    if saw_unsafe {
        Err(RecordingArchiveError::UnsafePath)
    } else {
        Err(RecordingArchiveError::NotFound)
    }
}

/// Inspect a session's archived WAV recording via `FileSystemPort` and return its
/// duration in milliseconds.
///
/// Supports both canonical OpenLess 16 kHz mono PCM WAVs and externally edited
/// PCM / IEEE-float WAVs with metadata chunks (`JUNK`, `LIST`, `fact`, etc.).
/// Returns `Ok(None)` when no recording exists for `session_id`.
pub fn inspect_recording(
    data_dir: &Path,
    session_id: &str,
) -> Result<Option<RecordingInspection>, RecordingArchiveError> {
    let path = match locate_recording(data_dir, session_id) {
        Ok(path) => path,
        Err(RecordingArchiveError::NotFound | RecordingArchiveError::InvalidSession) => {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut file = crate::fs_ops::open_file(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(RecordingArchiveError::UnsafePath);
    }
    let duration_ms = inspect_wav_duration_ms(&mut file, meta.len())?;
    Ok(Some(RecordingInspection { duration_ms }))
}

fn inspect_wav_duration_ms<R: Read + Seek>(
    reader: &mut R,
    file_len: u64,
) -> Result<u64, RecordingArchiveError> {
    if file_len <= MIN_WAV_BYTES {
        return Err(RecordingArchiveError::InvalidAudio);
    }
    let mut riff = [0u8; 12];
    reader
        .read_exact(&mut riff)
        .map_err(|_| RecordingArchiveError::InvalidAudio)?;
    if &riff[..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err(RecordingArchiveError::InvalidAudio);
    }
    let riff_size = u64::from(u32::from_le_bytes([riff[4], riff[5], riff[6], riff[7]]));
    let limit = riff_size
        .checked_add(8)
        .ok_or(RecordingArchiveError::InvalidAudio)?;
    if riff_size < 4 || limit > file_len {
        return Err(RecordingArchiveError::InvalidAudio);
    }

    let mut position = 12u64;
    let mut chunks = 0usize;
    let mut fmt_info: Option<(u32, u64)> = None;
    let mut data_len: Option<u64> = None;

    while position < limit {
        if chunks >= MAX_WAV_CHUNKS || limit - position < 8 {
            return Err(RecordingArchiveError::InvalidAudio);
        }
        chunks += 1;
        reader
            .seek(SeekFrom::Start(position))
            .map_err(|_| RecordingArchiveError::InvalidAudio)?;
        let mut header = [0u8; 8];
        reader
            .read_exact(&mut header)
            .map_err(|_| RecordingArchiveError::InvalidAudio)?;
        let len = u64::from(u32::from_le_bytes([
            header[4], header[5], header[6], header[7],
        ]));
        let end = position
            .checked_add(8)
            .and_then(|start| start.checked_add(len))
            .ok_or(RecordingArchiveError::InvalidAudio)?;
        if end > limit {
            return Err(RecordingArchiveError::InvalidAudio);
        }

        match &header[..4] {
            b"fmt " => {
                if len < 16 {
                    return Err(RecordingArchiveError::InvalidAudio);
                }
                let mut fmt = [0u8; 16];
                reader
                    .read_exact(&mut fmt)
                    .map_err(|_| RecordingArchiveError::InvalidAudio)?;
                let audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
                let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
                let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                let block_align = u16::from_le_bytes([fmt[12], fmt[13]]);
                let bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);
                let supported = match audio_format {
                    1 | 3 => true,
                    0xFFFE if len >= 40 => {
                        let mut ext = [0u8; 24];
                        reader
                            .read_exact(&mut ext)
                            .map_err(|_| RecordingArchiveError::InvalidAudio)?;
                        let subformat = &ext[8..24];
                        subformat == WAV_SUBFORMAT_PCM || subformat == WAV_SUBFORMAT_IEEE_FLOAT
                    }
                    _ => false,
                };
                if !supported || channels == 0 || sample_rate == 0 || bits_per_sample == 0 {
                    return Err(RecordingArchiveError::InvalidAudio);
                }
                let bytes_per_sample = u64::from(bits_per_sample).div_ceil(8);
                let expected_frame = u64::from(channels) * bytes_per_sample;
                let frame_bytes = if block_align != 0 {
                    u64::from(block_align)
                } else {
                    expected_frame
                };
                if frame_bytes == 0 || frame_bytes < expected_frame {
                    return Err(RecordingArchiveError::InvalidAudio);
                }
                fmt_info = Some((sample_rate, frame_bytes));
            }
            b"data" => {
                if data_len.is_some() {
                    return Err(RecordingArchiveError::InvalidAudio);
                }
                data_len = Some(len);
            }
            _ => {}
        }

        let padded = end
            .checked_add(len % 2)
            .ok_or(RecordingArchiveError::InvalidAudio)?;
        position = if padded == limit + 1 && end == limit {
            limit
        } else {
            padded
        };
    }

    let (sample_rate, frame_bytes) = fmt_info.ok_or(RecordingArchiveError::InvalidAudio)?;
    let data_bytes = data_len.ok_or(RecordingArchiveError::InvalidAudio)?;
    if data_bytes == 0 || !data_bytes.is_multiple_of(frame_bytes) {
        return Err(RecordingArchiveError::InvalidAudio);
    }
    let frames = data_bytes / frame_bytes;
    if frames == 0 {
        return Err(RecordingArchiveError::InvalidAudio);
    }
    let duration_ms = (u128::from(frames) * 1_000) / u128::from(sample_rate);
    Ok(duration_ms.min(u128::from(u64::MAX)) as u64)
}

fn resolve_logical_path(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        if let Ok(canonical) = crate::fs_ops::canonicalize(ancestor) {
            let mut resolved = canonical;
            if let Ok(remainder) = path.strip_prefix(ancestor) {
                for component in remainder.components() {
                    match component {
                        Component::CurDir => {}
                        Component::Normal(part) => resolved.push(part),
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        Component::RootDir | Component::Prefix(_) => {}
                    }
                }
            }
            return resolved;
        }
    }
    path.to_path_buf()
}

fn protected_archive_roots(data_dir: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(RECORDING_SUBDIRS.len() * 2 + 2);
    let canonical_data_dir = crate::fs_ops::canonicalize(data_dir).ok();
    for segments in RECORDING_SUBDIRS {
        let mut raw = data_dir.to_path_buf();
        for segment in segments {
            raw.push(segment);
        }
        if let Ok(canonical) = crate::fs_ops::canonicalize(&raw) {
            roots.push(canonical);
        }
        if let Some(base) = canonical_data_dir.as_ref() {
            let mut derived = base.clone();
            for segment in segments {
                derived.push(segment);
            }
            if !roots.contains(&derived) {
                roots.push(derived);
            }
        }
        if !roots.contains(&raw) {
            roots.push(raw);
        }
    }
    let materials = data_dir.join(HISTORY_MATERIALS_DIR);
    if let Ok(canonical) = crate::fs_ops::canonicalize(&materials) {
        roots.push(canonical);
    }
    if let Some(base) = canonical_data_dir.as_ref() {
        let derived = base.join(HISTORY_MATERIALS_DIR);
        if !roots.contains(&derived) {
            roots.push(derived);
        }
    }
    if !roots.contains(&materials) {
        roots.push(materials);
    }
    roots
}

fn is_in_protected_archives(candidate: &Path, archive_roots: &[PathBuf]) -> bool {
    archive_roots.iter().any(|root| candidate.starts_with(root))
}

fn ensure_safe_export_destination(destination: &Path) -> Result<(), RecordingArchiveError> {
    match crate::fs_ops::symlink_metadata(destination) {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_dir() => {
            Err(RecordingArchiveError::UnsafeDestination)
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RecordingArchiveError::Io(error)),
    }
}

/// Atomically export a recording WAV to an external destination via `FileSystemPort`.
///
/// Streams the archived bytes losslessly without buffering the entire file in RAM,
/// rejects symbolic link or directory targets, and prevents writing into the
/// recording or history-material archive directories.
pub fn export_recording(
    data_dir: &Path,
    session_id: &str,
    destination: &Path,
) -> Result<(), RecordingArchiveError> {
    let source = locate_recording(data_dir, session_id)?;
    if !destination.is_absolute()
        || destination
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(RecordingArchiveError::InvalidDestination);
    }
    let file_name = match destination.components().next_back() {
        Some(Component::Normal(name)) if !name.is_empty() => name.to_os_string(),
        _ => return Err(RecordingArchiveError::InvalidDestination),
    };
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or(RecordingArchiveError::InvalidDestination)?;

    ensure_safe_export_destination(destination)?;

    let archive_roots = protected_archive_roots(data_dir);
    let canonical_source = crate::fs_ops::canonicalize(&source)?;
    let logical_destination = resolve_logical_path(destination);
    if destination == source
        || logical_destination == canonical_source
        || is_in_protected_archives(destination, &archive_roots)
        || is_in_protected_archives(&logical_destination, &archive_roots)
    {
        return Err(RecordingArchiveError::DestinationInsideArchive);
    }

    crate::fs_ops::create_dir_all(parent)?;

    let canonical_parent = crate::fs_ops::canonicalize(parent)?;
    let canonical_destination = canonical_parent.join(&file_name);
    if canonical_destination == canonical_source
        || is_in_protected_archives(&canonical_destination, &archive_roots)
    {
        return Err(RecordingArchiveError::DestinationInsideArchive);
    }

    ensure_safe_export_destination(destination)?;

    let mut input = crate::fs_ops::open_file(&source)?;
    let input_meta = input.metadata()?;
    if !input_meta.is_file() || input_meta.len() <= MIN_WAV_BYTES {
        return Err(RecordingArchiveError::InvalidAudio);
    }

    let temp_name = format!(".openless-export-{}.tmp", uuid::Uuid::new_v4().simple());
    let temporary = parent.join(temp_name);
    let mut output = crate::fs_ops::create_private_file(&temporary)?;
    let write_result = (|| -> io::Result<()> {
        if io::copy(&mut input, &mut output)? != input_meta.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Recording changed during export",
            ));
        }
        output.sync_all()
    })();
    drop(output);
    drop(input);
    if let Err(error) = write_result {
        let _ = crate::fs_ops::remove_file(&temporary);
        return Err(RecordingArchiveError::Io(error));
    }

    if let Err(error) = ensure_safe_export_destination(destination) {
        let _ = crate::fs_ops::remove_file(&temporary);
        return Err(error);
    }

    if let Err(error) = crate::fs_ops::rename(&temporary, destination) {
        let _ = crate::fs_ops::remove_file(&temporary);
        return Err(RecordingArchiveError::Io(error));
    }
    crate::fs_ops::sync_directory(parent)?;
    Ok(())
}

/// Remove `<id>.raw.wav` and `<id>.wav` for a canonical session ID across both
/// authoritative recording directories without traversing or deleting symlinks.
///
/// Non-UUID identifiers are ignored safely without touching disk.
pub fn remove_session_recordings(
    data_dir: &Path,
    session_id: &str,
) -> Result<usize, RecordingArchiveError> {
    let Some(id) = canonical_recording_session_id(session_id) else {
        return Ok(0);
    };
    let mut removed = 0usize;
    let mut first_error: Option<RecordingArchiveError> = None;
    let file_names = [format!("{id}.raw.wav"), format!("{id}.wav")];

    for segments in RECORDING_SUBDIRS {
        let dir = match resolve_safe_subdir(data_dir, segments) {
            Ok(RelativeDirState::Valid(dir)) => dir,
            Ok(RelativeDirState::Missing) => continue,
            Ok(RelativeDirState::Unsafe) => {
                first_error.get_or_insert(RecordingArchiveError::UnsafePath);
                continue;
            }
            Err(error) => {
                first_error.get_or_insert(RecordingArchiveError::Io(error));
                continue;
            }
        };

        for file_name in &file_names {
            let path = dir.join(file_name);
            if super::recording_session_key(&path).as_deref() != Some(id) {
                first_error.get_or_insert(RecordingArchiveError::UnsafePath);
                continue;
            }
            match crate::fs_ops::symlink_metadata(&path) {
                Ok(meta) => {
                    if !meta.is_file() || !is_contained(data_dir, &path) {
                        first_error.get_or_insert(RecordingArchiveError::UnsafePath);
                        continue;
                    }
                    match crate::fs_ops::remove_file(&path) {
                        Ok(()) => removed += 1,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => {
                            first_error.get_or_insert(RecordingArchiveError::Io(error));
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    first_error.get_or_insert(RecordingArchiveError::Io(error));
                }
            }
        }
    }

    match first_error {
        Some(error) => Err(error),
        None => Ok(removed),
    }
}

fn active_session_ids(core: &crate::OpenLessBackend) -> HashSet<String> {
    let state = core.snapshot();
    state
        .dictation
        .session_id
        .into_iter()
        .chain(
            state
                .processing_dictations
                .iter()
                .filter_map(|job| job.session_id),
        )
        .map(|session| session.to_string())
        .collect()
}

/// Delete one history entry (when `id` is `Some`) or clear all non-QuickNote
/// history entries (when `id` is `None`), removing archived `.wav` and `.raw.wav`
/// files only after history persistence succeeds.
pub fn delete_history_with_recordings(
    core: &crate::OpenLessBackend,
    id: Option<&str>,
) -> Result<(), HistoryDeleteError> {
    let active = active_session_ids(core);
    let blocked = match id {
        Some(target) => active.contains(target),
        None => !active.is_empty(),
    };
    if blocked {
        return Err(HistoryDeleteError::ActiveRecording);
    }

    let removed_ids = if let Some(target) = id {
        if !core.delete_history_if_present(target)? {
            return Err(HistoryDeleteError::EntryUnavailable);
        }
        vec![target.to_string()]
    } else {
        core.clear_history_with_removed_ids()
            .map_err(HistoryDeleteError::Storage)?
    };

    let still_active = active_session_ids(core);
    for entry_id in removed_ids {
        if still_active.contains(&entry_id) {
            continue;
        }
        if let Err(error) = remove_session_recordings(core.data_dir(), &entry_id) {
            log::warn!("Recording cleanup for {entry_id}: {error}");
        }
    }
    Ok(())
}

/// Locate a verified history material attachment under
/// `<data_dir>/history-materials/<session_id>/<file_name>`.
pub fn locate_history_material(
    data_dir: &Path,
    session_id: &str,
    file_name: &str,
) -> Option<PathBuf> {
    let path = crate::history::history_material_file_path(data_dir, session_id, file_name)?;
    let RelativeDirState::Valid(dir) =
        resolve_safe_subdir(data_dir, &[HISTORY_MATERIALS_DIR, session_id]).ok()?
    else {
        return None;
    };
    if dir.join(file_name) != path {
        return None;
    }
    let meta = crate::fs_ops::symlink_metadata(&path).ok()?;
    if !meta.is_file() || !is_contained(data_dir, &path) {
        return None;
    }
    Some(path)
}

/// Resolve all verified local attachment paths for a history session's references.
pub fn resolve_history_materials(
    data_dir: &Path,
    session_id: &str,
    references: &[crate::types::HistoryReference],
) -> Vec<(u32, PathBuf)> {
    references
        .iter()
        .filter_map(|reference| {
            let file_name = reference.stored_file.as_deref()?;
            let path = locate_history_material(data_dir, session_id, file_name)?;
            Some((reference.sequence, path))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::BackendErrorCode;
    use crate::types::{
        DictationSession, HistoryInsertStatus, HistoryReference, HistoryReferenceKind,
        HistorySource, PolishMode,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
            crate::fs_ops::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = crate::fs_ops::remove_dir_all(&self.0);
        }
    }

    fn canonical_wav(duration_ms: u64) -> Vec<u8> {
        let samples = (duration_ms * 16) as usize;
        let pcm = vec![0x20u8; samples * 2];
        crate::audio::encode_dictation_wav(&pcm).unwrap()
    }

    fn edited_stereo_48k_wav_with_junk(duration_ms: u64) -> Vec<u8> {
        let frames = (duration_ms * 48) as u32;
        let channels = 2u16;
        let bits = 16u16;
        let block_align = channels * (bits / 8);
        let sample_rate = 48_000u32;
        let byte_rate = sample_rate * u32::from(block_align);
        let data_bytes = frames * u32::from(block_align);
        let junk = b"JUNK\x03\x00\x00\x00abc\x00";
        let riff_size = 4 + (8 + 16) + junk.len() as u32 + (8 + data_bytes);
        let mut wav = Vec::with_capacity((riff_size + 8) as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        wav.extend_from_slice(junk);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(wav.len() + data_bytes as usize, 0x11);
        wav
    }

    fn history_entry(id: &str, source: HistorySource) -> DictationSession {
        DictationSession {
            id: id.to_string(),
            created_at: crate::timestamps::now_utc_text(),
            source,
            raw_transcript: "raw".into(),
            asr_transcript: None,
            final_text: "final".into(),
            mode: PolishMode::Light,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            provider_failure: None,
            insert_status: HistoryInsertStatus::Inserted,
            error_code: None,
            duration_ms: Some(500),
            dictionary_entry_count: None,
            has_audio_recording: Some(true),
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: Some("traditional".into()),
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        }
    }

    #[test]
    fn locate_and_inspect_support_ordinary_quick_note_and_edited_wav_and_reject_symlinks() {
        let root = TempDir::new("openless-recording-locate");
        let data_dir = root.0.join("data");
        let recordings = data_dir.join("recordings");
        let quick_notes = data_dir.join("quick-notes").join("recordings");
        crate::fs_ops::create_dir_all(&recordings).unwrap();
        crate::fs_ops::create_dir_all(&quick_notes).unwrap();

        let ordinary_id = uuid::Uuid::new_v4().to_string();
        let quick_id = uuid::Uuid::new_v4().to_string();
        let edited_id = uuid::Uuid::new_v4().to_string();
        let corrupt_id = uuid::Uuid::new_v4().to_string();

        crate::fs_ops::write(
            recordings.join(format!("{ordinary_id}.wav")),
            canonical_wav(500),
        )
        .unwrap();
        crate::fs_ops::write(
            quick_notes.join(format!("{quick_id}.wav")),
            canonical_wav(750),
        )
        .unwrap();
        crate::fs_ops::write(
            recordings.join(format!("{edited_id}.wav")),
            edited_stereo_48k_wav_with_junk(250),
        )
        .unwrap();
        let mut truncated = canonical_wav(500);
        truncated.truncate(60);
        crate::fs_ops::write(recordings.join(format!("{corrupt_id}.wav")), truncated).unwrap();

        assert!(matches!(
            locate_recording(&data_dir, "../escape"),
            Err(RecordingArchiveError::InvalidSession)
        ));
        assert!(matches!(
            locate_recording(&data_dir, &ordinary_id.to_uppercase()),
            Err(RecordingArchiveError::InvalidSession)
        ));
        assert_eq!(inspect_recording(&data_dir, "../escape").unwrap(), None);

        assert_eq!(
            locate_recording(&data_dir, &ordinary_id).unwrap(),
            recordings.join(format!("{ordinary_id}.wav"))
        );
        assert_eq!(
            inspect_recording(&data_dir, &ordinary_id).unwrap(),
            Some(RecordingInspection { duration_ms: 500 })
        );
        assert_eq!(
            locate_recording(&data_dir, &quick_id).unwrap(),
            quick_notes.join(format!("{quick_id}.wav"))
        );
        assert_eq!(
            inspect_recording(&data_dir, &quick_id).unwrap(),
            Some(RecordingInspection { duration_ms: 750 })
        );
        assert_eq!(
            inspect_recording(&data_dir, &edited_id).unwrap(),
            Some(RecordingInspection { duration_ms: 250 })
        );
        assert!(matches!(
            inspect_recording(&data_dir, &corrupt_id),
            Err(RecordingArchiveError::InvalidAudio)
        ));

        if crate::fs_ops::test_adapter::supports_symlinks() {
            let outside = root.0.join("outside.wav");
            crate::fs_ops::write(&outside, canonical_wav(400)).unwrap();
            let linked_id = uuid::Uuid::new_v4().to_string();
            crate::fs_ops::test_adapter::symlink(
                &outside,
                recordings.join(format!("{linked_id}.wav")),
            )
            .unwrap();
            assert!(matches!(
                locate_recording(&data_dir, &linked_id),
                Err(RecordingArchiveError::UnsafePath)
            ));
            assert!(matches!(
                inspect_recording(&data_dir, &linked_id),
                Err(RecordingArchiveError::UnsafePath)
            ));

            let linked_dir_data = root.0.join("symlinked-data");
            let outside_dir = root.0.join("outside-recordings");
            crate::fs_ops::create_dir_all(&linked_dir_data).unwrap();
            crate::fs_ops::create_dir_all(&outside_dir).unwrap();
            crate::fs_ops::write(
                outside_dir.join(format!("{ordinary_id}.wav")),
                canonical_wav(300),
            )
            .unwrap();
            crate::fs_ops::test_adapter::symlink(&outside_dir, linked_dir_data.join("recordings"))
                .unwrap();
            assert!(matches!(
                locate_recording(&linked_dir_data, &ordinary_id),
                Err(RecordingArchiveError::UnsafePath)
            ));
        }
    }

    #[test]
    fn export_recording_copies_losslessly_and_blocks_archive_and_symlink_destinations() {
        let root = TempDir::new("openless-recording-export");
        let data_dir = root.0.join("data");
        let recordings = data_dir.join("recordings");
        crate::fs_ops::create_dir_all(&recordings).unwrap();

        let id = uuid::Uuid::new_v4().to_string();
        let bytes = edited_stereo_48k_wav_with_junk(300);
        let source = recordings.join(format!("{id}.wav"));
        crate::fs_ops::write(&source, &bytes).unwrap();

        let export_dir = root.0.join("exports").join("nested");
        let destination = export_dir.join(recording_export_file_name(&id).unwrap());
        export_recording(&data_dir, &id, &destination).unwrap();
        assert_eq!(crate::fs_ops::read(&destination).unwrap(), bytes);

        let leftover_temps = crate::fs_ops::read_dir(&export_dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftover_temps, 0);

        assert!(matches!(
            export_recording(&data_dir, &id, Path::new("relative/out.wav")),
            Err(RecordingArchiveError::InvalidDestination)
        ));
        assert!(matches!(
            export_recording(&data_dir, &id, &export_dir.join("..").join("out.wav")),
            Err(RecordingArchiveError::InvalidDestination)
        ));
        assert!(matches!(
            export_recording(&data_dir, &id, &source),
            Err(RecordingArchiveError::DestinationInsideArchive)
        ));
        assert!(matches!(
            export_recording(&data_dir, &id, &recordings.join("copy.wav")),
            Err(RecordingArchiveError::DestinationInsideArchive)
        ));
        let quick_note_target = data_dir
            .join("quick-notes")
            .join("recordings")
            .join("copy.wav");
        assert!(matches!(
            export_recording(&data_dir, &id, &quick_note_target),
            Err(RecordingArchiveError::DestinationInsideArchive)
        ));
        assert!(!crate::fs_ops::exists(data_dir.join("quick-notes")).unwrap());

        if crate::fs_ops::test_adapter::supports_symlinks() {
            let victim = root.0.join("victim.txt");
            crate::fs_ops::write(&victim, b"untouched").unwrap();
            let link_dest = export_dir.join("link.wav");
            crate::fs_ops::test_adapter::symlink(&victim, &link_dest).unwrap();
            assert!(matches!(
                export_recording(&data_dir, &id, &link_dest),
                Err(RecordingArchiveError::UnsafeDestination)
            ));
            assert_eq!(crate::fs_ops::read(&victim).unwrap(), b"untouched");

            let dir_link = root.0.join("recordings-alias");
            crate::fs_ops::test_adapter::symlink(&recordings, &dir_link).unwrap();
            assert!(matches!(
                export_recording(&data_dir, &id, &dir_link.join("aliased.wav")),
                Err(RecordingArchiveError::DestinationInsideArchive)
            ));
        }
    }

    #[test]
    fn delete_history_with_recordings_guards_persistence_failures_quick_notes_and_symlinks() {
        let root = TempDir::new("openless-recording-delete");
        let data_dir = root.0.join("data");
        let recordings = data_dir.join("recordings");
        let quick_notes = data_dir.join("quick-notes").join("recordings");
        crate::fs_ops::create_dir_all(&recordings).unwrap();
        crate::fs_ops::create_dir_all(&quick_notes).unwrap();

        let backend = crate::OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: data_dir.clone(),
                ..crate::BackendConfig::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();

        let id_a = uuid::Uuid::new_v4().to_string();
        let id_b = uuid::Uuid::new_v4().to_string();
        let id_q = uuid::Uuid::new_v4().to_string();

        backend
            .append_history(history_entry(&id_a, HistorySource::Voice), 30, Some(20))
            .unwrap();
        backend
            .append_history(history_entry(&id_b, HistorySource::Voice), 30, Some(20))
            .unwrap();
        backend
            .append_history(history_entry(&id_q, HistorySource::QuickNote), 30, Some(20))
            .unwrap();

        let wav = canonical_wav(200);
        for (dir, id) in [
            (&recordings, &id_a),
            (&recordings, &id_b),
            (&quick_notes, &id_q),
        ] {
            crate::fs_ops::write(dir.join(format!("{id}.wav")), &wav).unwrap();
            crate::fs_ops::write(dir.join(format!("{id}.raw.wav")), &wav).unwrap();
        }

        // Pre-write persistence failure on single delete must not delete any WAV/raw.wav file.
        let history_doc = data_dir.join("history.json");
        crate::store::fail_next_store_write(&history_doc, false);
        assert!(matches!(
            delete_history_with_recordings(&backend, Some(&id_a)),
            Err(HistoryDeleteError::Storage(error)) if error.code == BackendErrorCode::Persistence
        ));
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_a}.wav"))).unwrap());
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_a}.raw.wav"))).unwrap());

        // Successful single delete removes both `.wav` and `.raw.wav`.
        delete_history_with_recordings(&backend, Some(&id_a)).unwrap();
        assert!(!crate::fs_ops::exists(recordings.join(format!("{id_a}.wav"))).unwrap());
        assert!(!crate::fs_ops::exists(recordings.join(format!("{id_a}.raw.wav"))).unwrap());
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_b}.wav"))).unwrap());

        // Pre-write persistence failure on clear must preserve all audio files.
        crate::store::fail_next_store_write(&history_doc, false);
        assert!(matches!(
            delete_history_with_recordings(&backend, None),
            Err(HistoryDeleteError::Storage(error)) if error.code == BackendErrorCode::Persistence
        ));
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_b}.wav"))).unwrap());
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_b}.raw.wav"))).unwrap());

        // Clear removes ordinary recordings (`.wav` + `.raw.wav`) while preserving QuickNote files.
        delete_history_with_recordings(&backend, None).unwrap();
        assert!(!crate::fs_ops::exists(recordings.join(format!("{id_b}.wav"))).unwrap());
        assert!(!crate::fs_ops::exists(recordings.join(format!("{id_b}.raw.wav"))).unwrap());
        assert!(crate::fs_ops::exists(quick_notes.join(format!("{id_q}.wav"))).unwrap());
        assert!(crate::fs_ops::exists(quick_notes.join(format!("{id_q}.raw.wav"))).unwrap());
        assert_eq!(backend.list_history().unwrap().len(), 1);

        // Post-commit OutcomeUnknown must not delete audio files either.
        let id_c = uuid::Uuid::new_v4().to_string();
        backend
            .append_history(history_entry(&id_c, HistorySource::Voice), 30, Some(20))
            .unwrap();
        crate::fs_ops::write(recordings.join(format!("{id_c}.wav")), &wav).unwrap();
        crate::fs_ops::write(recordings.join(format!("{id_c}.raw.wav")), &wav).unwrap();
        crate::store::fail_next_store_write(&history_doc, true);
        assert!(matches!(
            delete_history_with_recordings(&backend, Some(&id_c)),
            Err(HistoryDeleteError::Storage(error)) if error.code == BackendErrorCode::OutcomeUnknown
        ));
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_c}.wav"))).unwrap());
        assert!(crate::fs_ops::exists(recordings.join(format!("{id_c}.raw.wav"))).unwrap());

        // Symlinked recording target must never be removed or traversed.
        if crate::fs_ops::test_adapter::supports_symlinks() {
            let id_s = uuid::Uuid::new_v4().to_string();
            let outside = root.0.join("do-not-delete.wav");
            crate::fs_ops::write(&outside, &wav).unwrap();
            let symlink_path = recordings.join(format!("{id_s}.wav"));
            crate::fs_ops::test_adapter::symlink(&outside, &symlink_path).unwrap();
            assert!(matches!(
                remove_session_recordings(&data_dir, &id_s),
                Err(RecordingArchiveError::UnsafePath)
            ));
            assert!(crate::fs_ops::exists(&outside).unwrap());
            assert!(crate::fs_ops::symlink_metadata(&symlink_path)
                .unwrap()
                .file_type()
                .is_symlink());
        }
    }

    #[test]
    fn resolve_history_materials_validates_attachments_and_rejects_symlinks() {
        let root = TempDir::new("openless-history-materials-resolve");
        let data_dir = root.0.join("data");
        let session_id = uuid::Uuid::new_v4().to_string();
        let session_dir = data_dir.join("history-materials").join(&session_id);
        crate::fs_ops::create_dir_all(&session_dir).unwrap();

        let valid_file = session_dir.join("image-1.png");
        crate::fs_ops::write(&valid_file, b"png").unwrap();

        let mut references = vec![
            HistoryReference {
                sequence: 1,
                kind: HistoryReferenceKind::Image,
                image_index: Some(1),
                name: None,
                text: None,
                url: None,
                stored_file: Some("image-1.png".into()),
                rendered_token: None,
                size_bytes: Some(3),
            },
            HistoryReference {
                sequence: 2,
                kind: HistoryReferenceKind::Image,
                image_index: Some(2),
                name: None,
                text: None,
                url: None,
                stored_file: Some("../escape.png".into()),
                rendered_token: None,
                size_bytes: None,
            },
        ];

        if crate::fs_ops::test_adapter::supports_symlinks() {
            let outside = root.0.join("outside.png");
            crate::fs_ops::write(&outside, b"secret").unwrap();
            crate::fs_ops::test_adapter::symlink(&outside, session_dir.join("image-3.png"))
                .unwrap();
            references.push(HistoryReference {
                sequence: 3,
                kind: HistoryReferenceKind::Image,
                image_index: Some(3),
                name: None,
                text: None,
                url: None,
                stored_file: Some("image-3.png".into()),
                rendered_token: None,
                size_bytes: None,
            });
        }

        let resolved = resolve_history_materials(&data_dir, &session_id, &references);
        assert_eq!(resolved, vec![(1, valid_file)]);
        assert_eq!(
            locate_history_material(&data_dir, "../escape", "image-1.png"),
            None
        );

        if crate::fs_ops::test_adapter::supports_symlinks() {
            let outside_dir = root.0.join("outside-materials");
            crate::fs_ops::create_dir_all(&outside_dir).unwrap();
            crate::fs_ops::write(outside_dir.join("image-1.png"), b"secret").unwrap();
            let linked_session = uuid::Uuid::new_v4().to_string();
            crate::fs_ops::test_adapter::symlink(
                &outside_dir,
                data_dir.join("history-materials").join(&linked_session),
            )
            .unwrap();
            assert_eq!(
                locate_history_material(&data_dir, &linked_session, "image-1.png"),
                None
            );
        }
    }
}
