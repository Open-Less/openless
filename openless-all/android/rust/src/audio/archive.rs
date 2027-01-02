use futures_util::future::BoxFuture;
use openless_core::{BackendError, BackendErrorCode, RecordingArchive};
use std::{
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};

fn persistence(message: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, message.to_string())
}
/// Debug recordings only: quick-note archives are permanent user documents.
/// Ignore symlinks and unowned names; never follow a recordings-directory symlink.
pub(super) fn prune_debug(root: &std::path::Path, days: u32, max: Option<u32>) -> Result<(), BackendError> {
    let directory = root.join("recordings");
    prune_debug_at(&directory, days, max, std::time::SystemTime::now())
}
fn prune_debug_at(directory: &std::path::Path, days: u32, max: Option<u32>, now: std::time::SystemTime) -> Result<(), BackendError> {
    match std::fs::symlink_metadata(directory) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {},
        _ => return Err(persistence("unsafe debug recording directory")),
    }
    let mut sessions = std::collections::BTreeMap::<String, (std::time::SystemTime, Vec<PathBuf>)>::new();
    for entry in std::fs::read_dir(directory).map_err(persistence)? {
        let entry = entry.map_err(persistence)?;
        let meta = std::fs::symlink_metadata(entry.path()).map_err(persistence)?;
        if !meta.is_file() || meta.file_type().is_symlink() { continue; }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue; };
        let Some(stem) = name.strip_suffix(".raw.wav").or_else(|| name.strip_suffix(".wav")) else { continue; };
        if serde_json::from_value::<openless_core::SessionId>(serde_json::Value::String(stem.into())).is_err() { continue; }
        let modified = meta.modified().map_err(persistence)?;
        let group = sessions.entry(stem.into()).or_insert((modified, vec![]));
        group.0 = group.0.max(modified); group.1.push(entry.path());
    }
    let mut sessions: Vec<_> = sessions.into_values().collect();
    sessions.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    let cap = max.unwrap_or(200).clamp(1, 200) as usize;
    for (index, (modified, paths)) in sessions.into_iter().enumerate() {
        let expired = days > 0 && now.duration_since(modified).is_ok_and(|age| age.as_secs() > u64::from(days) * 86_400);
        if index >= cap || expired {
            for path in paths { std::fs::remove_file(path).map_err(persistence)?; }
        }
    }
    Ok(())
}
fn header(bytes: u32) -> [u8; 44] {
    let mut out = [0; 44];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    out[8..20].copy_from_slice(b"WAVEfmt \x10\0\0\0");
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&1u16.to_le_bytes());
    out[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    out[28..32].copy_from_slice(&32_000u32.to_le_bytes());
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&bytes.to_le_bytes());
    out
}
struct Wav {
    path: PathBuf,
    file: File,
    bytes: u32,
}
impl Wav {
    fn create(path: PathBuf) -> Result<Self, BackendError> {
        let mut file = OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&path)
            .map_err(persistence)?;
        if let Err(error) = file.write_all(&header(0)).and_then(|_| file.flush()) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(persistence(error));
        }
        Ok(Self {
            path,
            file,
            bytes: 0,
        })
    }
    fn append(&mut self, pcm: &[u8]) -> Result<(), BackendError> {
        if !pcm.len().is_multiple_of(2) {
            return Err(persistence("unaligned canonical PCM"));
        }
        let len = u32::try_from(pcm.len()).map_err(persistence)?;
        let next = self
            .bytes
            .checked_add(len)
            .filter(|n| *n <= u32::MAX - 36)
            .ok_or_else(|| persistence("WAV archive size limit reached"))?;
        self.file
            .seek(SeekFrom::End(0))
            .and_then(|_| self.file.write_all(pcm))
            .map_err(persistence)?;
        self.file
            .seek(SeekFrom::Start(0))
            .and_then(|_| self.file.write_all(&header(next)))
            .and_then(|_| self.file.flush())
            .map_err(persistence)?;
        self.bytes = next;
        Ok(())
    }
}
struct State {
    main: Option<Wav>,
    raw: Option<Wav>,
    failed: Option<String>,
    discarded: bool,
    finalized: bool,
}
#[derive(Clone)]
pub(super) struct SessionArchive {
    root: PathBuf,
    state: Arc<Mutex<State>>,
}
impl SessionArchive {
    pub(super) fn create(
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
            Some(Wav::create(directory.join(format!("{session}.wav")))?)
        } else {
            None
        };
        let raw_writer = if raw {
            match Wav::create(directory.join(format!("{session}.raw.wav"))) {
                Ok(writer) => Some(writer),
                Err(error) => {
                    if let Some(main) = main {
                        let path = main.path.clone();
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
            state: Arc::new(Mutex::new(State {
                main,
                raw: raw_writer,
                failed: None,
                discarded: false,
                finalized: false,
            })),
        })
    }
    pub(super) fn append(
        &self,
        processed: Option<&[u8]>,
        raw: Option<&[u8]>,
    ) -> Result<(), BackendError> {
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
                writer.append(pcm)?;
            }
            if let (Some(writer), Some(pcm)) = (&mut state.raw, raw) {
                writer.append(pcm)?;
            }
            Ok(())
        })();
        if let Err(error) = &result {
            state.failed = Some(error.to_string());
        }
        result
    }
    pub(super) fn finalize(&self) -> Result<(), BackendError> {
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
                wav.file.sync_data().map_err(persistence)?;
            }
            Ok(())
        })();
        if let Err(error) = &result {
            state.failed = Some(error.to_string());
        }
        state.finalized = true;
        result
    }
    pub(super) fn fail(&self, error: &BackendError) {
        if let Ok(mut state) = self.state.lock() {
            state.failed.get_or_insert_with(|| error.to_string());
        }
    }
    fn with_main<R>(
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
        f(&mut writer.file)
    }
    fn relocate(&self, permanent: bool) -> Result<(), BackendError> {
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
        let State { main, raw, .. } = &mut *state;
        for wav in [main, raw].into_iter().flatten() {
            let name = wav
                .path
                .file_name()
                .ok_or_else(|| persistence("archive filename missing"))?;
            let target = directory.join(name);
            if target != wav.path {
                std::fs::hard_link(&wav.path, &target).map_err(persistence)?;
                if let Err(error) = std::fs::remove_file(&wav.path) {
                    let _ = std::fs::remove_file(&target);
                    return Err(persistence(error));
                }
                wav.path = target;
            }
        }
        Ok(())
    }
    pub(super) fn discard_now(&self) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence("archive lock poisoned"))?;
        state.discarded = true;
        let mut first = None;
        for wav in [&state.main, &state.raw].into_iter().flatten() {
            if let Err(error) = std::fs::remove_file(&wav.path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    first.get_or_insert(error);
                }
            }
        }
        first.map_or(Ok(()), |error| Err(persistence(error)))
    }
}
impl RecordingArchive for SessionArchive {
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
            tokio::task::spawn_blocking(move || {
                this.with_main(openless_core::audio::canonical_archive_pcm_len)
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
        let this = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                this.with_main(|file| {
                    openless_core::audio::read_canonical_archive_pcm_range(file, offset, len)
                })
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
                    let len = openless_core::audio::canonical_archive_pcm_len(file)?;
                    let len = usize::try_from(len).map_err(persistence)?;
                    openless_core::audio::read_canonical_archive_pcm_range(file, 0, len)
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

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-audio-archive-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn debug_age_prunes_owned_pairs_but_not_quick_notes_or_unknown_files() {
        let root = root(); let debug = root.join("recordings");
        let id = openless_core::SessionId::new().to_string();
        std::fs::create_dir_all(&debug).unwrap();
        std::fs::create_dir_all(root.join("quick-notes/recordings")).unwrap();
        for suffix in [".wav", ".raw.wav"] { std::fs::write(debug.join(format!("{id}{suffix}")), b"audio").unwrap(); }
        let quick = root.join("quick-notes/recordings").join(format!("{id}.wav"));
        std::fs::write(&quick, b"permanent").unwrap();
        std::fs::write(debug.join("notes.wav"), b"not ours").unwrap();
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(3 * 86_400);
        prune_debug_at(&debug, 0, None, future).unwrap();
        assert!(debug.join(format!("{id}.wav")).exists());
        prune_debug_at(&debug, 2, None, future).unwrap();
        assert!(!debug.join(format!("{id}.wav")).exists());
        assert!(!debug.join(format!("{id}.raw.wav")).exists());
        assert!(quick.exists()); assert!(debug.join("notes.wav").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn debug_count_caps_sessions_not_raw_pairs_and_rejects_symlink_directory() {
        let root = root(); let debug = root.join("recordings"); std::fs::create_dir_all(&debug).unwrap();
        for _ in 0..3 {
            let id = openless_core::SessionId::new();
            for suffix in [".wav", ".raw.wav"] { std::fs::write(debug.join(format!("{id}{suffix}")), b"audio").unwrap(); }
        }
        prune_debug(&root, 0, Some(1)).unwrap();
        assert_eq!(std::fs::read_dir(&debug).unwrap().count(), 2);
        #[cfg(unix)] {
            std::fs::rename(&debug, root.join("saved")).unwrap();
            std::os::unix::fs::symlink(root.join("saved"), &debug).unwrap();
            assert!(prune_debug(&root, 1, Some(1)).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn canonical_live_header_range_and_discard() {
        let root = root();
        let a = SessionArchive::create(root.clone(), "abcdef-123", false, true, true).unwrap();
        a.append(Some(&[1, 0, 2, 0]), Some(&[3, 0])).unwrap();
        assert_eq!(
            a.with_main(openless_core::audio::canonical_archive_pcm_len)
                .unwrap(),
            4
        );
        assert_eq!(
            a.with_main(|f| openless_core::audio::read_canonical_archive_pcm_range(f, 2, 2))
                .unwrap(),
            [2, 0]
        );
        assert!(a
            .with_main(|f| openless_core::audio::read_canonical_archive_pcm_range(f, 1, 2))
            .is_err());
        assert!(a
            .with_main(|f| openless_core::audio::read_canonical_archive_pcm_range(f, 4, 2))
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
        let root = root();
        let a = SessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        a.append(Some(&[4, 0]), None).unwrap();
        assert!(SessionArchive::create(root.clone(), "aa", false, true, false).is_err());
        assert!(SessionArchive::create(root.clone(), "../other", false, true, false).is_err());
        assert_eq!(
            a.with_main(openless_core::audio::canonical_archive_pcm_len)
                .unwrap(),
            2
        );
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn promote_demote_keeps_writer_and_raw_pair() {
        let root = root();
        let a = SessionArchive::create(root.clone(), "aa", false, true, true).unwrap();
        a.append(Some(&[1, 0]), Some(&[2, 0])).unwrap();
        a.relocate(true).unwrap();
        a.append(Some(&[3, 0]), Some(&[4, 0])).unwrap();
        assert!(root.join("quick-notes/recordings/aa.raw.wav").exists());
        a.relocate(false).unwrap();
        a.finalize().unwrap();
        assert_eq!(
            a.with_main(openless_core::audio::canonical_archive_pcm_len)
                .unwrap(),
            4
        );
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failure_is_latched_and_cannot_be_misreported_as_available() {
        let root = root();
        let a = SessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        assert!(a.append(Some(&[1]), None).is_err());
        assert!(!a.is_available());
        assert!(a.finalize().is_err());
        assert!(a
            .with_main(openless_core::audio::canonical_archive_pcm_len)
            .is_err());
        a.discard_now().unwrap();
        drop(a);
        std::fs::remove_dir_all(root).unwrap();
    }
}
