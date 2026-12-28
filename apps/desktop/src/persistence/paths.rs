use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result};

use super::{data_dir, ensure_dir};
use openless_core::recording_retention::{recording_session_key, recordings_to_prune, session_cap};

static RECORDING_ARCHIVE_LEASES: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn normalized_archive_lease_key(path: &Path) -> PathBuf {
    // The raw and processed writers share a single session lease.
    let processed = recording_session_key(path).map(|id| path.with_file_name(format!("{id}.wav")));
    let path = processed.as_deref().unwrap_or(path);
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canonical_parent) = fs::canonicalize(parent) {
            return canonical_parent.join(name);
        }
    }
    path.to_path_buf()
}

pub struct RecordingArchiveLease {
    key: PathBuf,
}

impl Drop for RecordingArchiveLease {
    fn drop(&mut self) {
        let mut leases = RECORDING_ARCHIVE_LEASES
            .lock()
            .expect("recording archive lease lock poisoned");
        if let Some(count) = leases.get_mut(&self.key) {
            if *count <= 1 {
                leases.remove(&self.key);
            } else {
                *count -= 1;
            }
        }
    }
}

pub fn acquire_recording_archive_lease(path: &Path) -> RecordingArchiveLease {
    let key = normalized_archive_lease_key(path);
    let mut leases = RECORDING_ARCHIVE_LEASES
        .lock()
        .expect("recording archive lease lock poisoned");
    *leases.entry(key.clone()).or_insert(0) += 1;
    RecordingArchiveLease { key }
}

#[cfg(test)]
fn is_recording_archive_leased(path: &Path) -> bool {
    let key = normalized_archive_lease_key(path);
    let leases = RECORDING_ARCHIVE_LEASES
        .lock()
        .expect("recording archive lease lock poisoned");
    leases.contains_key(&key)
}

fn remove_unleased_recording(path: &Path) -> std::io::Result<()> {
    let key = normalized_archive_lease_key(path);
    let leases = RECORDING_ARCHIVE_LEASES
        .lock()
        .expect("recording archive lease lock poisoned");
    if leases.contains_key(&key) {
        return Ok(());
    }
    fs::remove_file(path)
}

pub fn default_models_root() -> Result<PathBuf> {
    let dir = data_dir()?.join("models");
    ensure_dir(&dir)?;
    Ok(dir)
}

pub fn models_root_for_base_dir(base_dir: Option<&str>) -> Result<PathBuf> {
    let trimmed = base_dir.map(str::trim).filter(|value| !value.is_empty());
    let dir = match trimmed {
        Some(base) => PathBuf::from(base)
            .join(crate::build_identity::DIRECTORY)
            .join("models"),
        None => return default_models_root(),
    };
    ensure_dir(&dir)?;
    Ok(dir)
}

pub fn recordings_root() -> Result<PathBuf> {
    let dir = data_dir()?.join("recordings");
    ensure_dir(&dir)?;
    Ok(dir)
}

pub fn quick_note_recordings_root() -> Result<PathBuf> {
    let dir = data_dir()?.join("quick-notes").join("recordings");
    ensure_dir(&dir)?;
    Ok(dir)
}

pub fn prune_recordings(retention_days: u32, max_entries: Option<u32>) -> Result<()> {
    let dir = match data_dir() {
        Ok(d) => d.join("recordings"),
        Err(_) => return Ok(()),
    };
    prune_recordings_in_dir(&dir, retention_days, max_entries)
}

fn prune_recordings_in_dir(
    dir: &Path,
    retention_days: u32,
    max_entries: Option<u32>,
) -> Result<()> {
    for path in recordings_to_prune(dir, retention_days, session_cap(max_entries))
        .context("read recordings dir")?
    {
        if let Err(error) = remove_unleased_recording(&path) {
            log::warn!("[recordings] prune failed for {path:?}: {error}");
        }
    }
    Ok(())
}

pub fn recording_path_for_session(session_id: &str) -> Result<PathBuf> {
    Ok(recordings_root()?.join(format!("{session_id}.wav")))
}

pub fn quick_note_recording_path_for_session(session_id: &str) -> Result<PathBuf> {
    Ok(quick_note_recordings_root()?.join(format!("{session_id}.wav")))
}

#[cfg(windows)]
pub fn foundry_local_root() -> Result<PathBuf> {
    let root = data_dir()?;
    let preferences = openless_core::store::document_json(&root, "preferences.json")
        .context("Unable to read model storage preferences")?;
    let configured = preferences
        .get("localAsrModelsBaseDir")
        .and_then(|v| v.as_str());
    let dir = models_root_for_base_dir(configured)?.join("foundry-local");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
pub fn foundry_native_runtime_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?.join("runtime");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
pub fn foundry_model_cache_root() -> Result<PathBuf> {
    foundry_local_root()
}

#[cfg(windows)]
pub fn foundry_app_data_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?.join("app-data");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
pub fn foundry_logs_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?.join("logs");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::{
        acquire_recording_archive_lease, is_recording_archive_leased, models_root_for_base_dir,
        prune_recordings_in_dir,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    #[test]
    fn custom_models_root_uses_openless_models_suffix() {
        let tmp: PathBuf =
            std::env::temp_dir().join(format!("openless-model-root-{}", uuid::Uuid::new_v4()));
        let root = models_root_for_base_dir(Some(tmp.to_string_lossy().as_ref()))
            .expect("build custom models root");

        assert_eq!(
            root,
            tmp.join(crate::build_identity::DIRECTORY).join("models")
        );
        assert!(root.is_dir());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prune_recordings_preserves_leased_files_for_age_and_count_then_prunes_on_drop() {
        let dir =
            std::env::temp_dir().join(format!("openless-prune-lease-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        crate::filesystem::install();
        let wav = || dir.join(format!("{}.wav", uuid::Uuid::new_v4()));
        let leased_path = wav();
        let leased_raw = leased_path.with_extension("raw.wav");
        let expired_unleased = wav();
        let newer_unleased = wav();
        let newer_raw = newer_unleased.with_extension("raw.wav");
        let foreign = dir.join("voice-memo.wav");

        let old_time = SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
        let mid_time = SystemTime::now() - Duration::from_secs(60);

        for (path, modified) in [
            (&leased_path, old_time),
            (&leased_raw, old_time),
            (&newer_raw, mid_time),
            (&foreign, old_time),
            (&expired_unleased, old_time),
            (&newer_unleased, mid_time),
        ] {
            let file = fs::File::create(path).unwrap();
            file.set_modified(modified).unwrap();
        }

        let lease = acquire_recording_archive_lease(&leased_path);
        assert!(is_recording_archive_leased(&leased_path));

        prune_recordings_in_dir(&dir, 1, None).unwrap();
        assert!(leased_path.exists());
        assert!(!expired_unleased.exists());
        assert!(newer_unleased.exists());

        prune_recordings_in_dir(&dir, 0, Some(1)).unwrap();
        assert!(leased_path.exists());
        assert!(newer_unleased.exists());

        assert!(leased_raw.exists() && newer_raw.exists() && foreign.exists());
        drop(lease);
        assert!(!is_recording_archive_leased(&leased_path));
        prune_recordings_in_dir(&dir, 0, Some(1)).unwrap();
        assert!(!leased_path.exists() && !leased_raw.exists());
        assert!(newer_raw.exists() && foreign.exists());
        assert!(newer_unleased.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
