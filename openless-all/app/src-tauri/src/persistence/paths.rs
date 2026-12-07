//! Storage path resolution for models, recording archives, and Foundry caches.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result};

use super::{data_dir, ensure_dir, HISTORY_CAP, PREFERENCES_FILE};

static RECORDING_ARCHIVE_LEASES: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn normalized_archive_lease_key(path: &Path) -> PathBuf {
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

impl RecordingArchiveLease {
    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.key
    }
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

pub fn is_recording_archive_leased(path: &Path) -> bool {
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

/// Appends `OpenLess/models/` under the selected base directory.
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

fn configured_models_base_dir() -> Result<Option<String>> {
    let path = data_dir()?.join(PREFERENCES_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&path).with_context(|| format!("read failed: {}", path.display()))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let value = serde_json::from_slice::<serde_json::Value>(&bytes)
        .with_context(|| format!("decode failed: {}", path.display()))?;
    Ok(value
        .get("localAsrModelsBaseDir")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string))
}

pub fn models_root() -> Result<PathBuf> {
    models_root_for_base_dir(configured_models_base_dir()?.as_deref())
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

/// Prunes `recordings/*.wav` by `retention_days` age and `max_entries` count.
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
    if !dir.exists() {
        return Ok(());
    }

    if retention_days > 0 {
        let cutoff = std::time::SystemTime::now()
            - std::time::Duration::from_secs(u64::from(retention_days) * 24 * 3600);
        for entry in fs::read_dir(dir).context("read recordings dir")?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
                continue;
            }
            if is_recording_archive_leased(&path) {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            if modified < cutoff {
                if let Err(err) = remove_unleased_recording(&path) {
                    log::warn!("[recordings] prune (days) remove failed for {path:?}: {err}");
                }
            }
        }
    }

    let cap = max_entries
        .map(|n| (n as usize).clamp(1, HISTORY_CAP))
        .unwrap_or(HISTORY_CAP);
    let mut entries: Vec<(PathBuf, std::time::SystemTime)> = fs::read_dir(dir)
        .context("read recordings dir")?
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
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    for (path, _) in entries.into_iter().skip(cap) {
        if is_recording_archive_leased(&path) {
            continue;
        }
        if let Err(err) = remove_unleased_recording(&path) {
            log::warn!(
                "[recordings] prune (count) remove failed for {:?}: {err}",
                path
            );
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

#[cfg(target_os = "windows")]
pub fn foundry_local_root() -> Result<PathBuf> {
    let dir = models_root()?.join("foundry-local");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(target_os = "windows")]
pub fn foundry_native_runtime_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?.join("runtime");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(target_os = "windows")]
pub fn foundry_model_cache_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?;
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(target_os = "windows")]
pub fn foundry_app_data_root() -> Result<PathBuf> {
    let dir = foundry_local_root()?.join("app-data");
    ensure_dir(&dir)?;
    Ok(dir)
}

#[cfg(target_os = "windows")]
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

        let leased_path = dir.join("leased.wav");
        let expired_unleased = dir.join("expired.wav");
        let newer_unleased = dir.join("newer.wav");

        let old_time = SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
        let mid_time = SystemTime::now() - Duration::from_secs(60);

        for (path, modified) in [
            (&leased_path, old_time),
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

        drop(lease);
        assert!(!is_recording_archive_leased(&leased_path));
        prune_recordings_in_dir(&dir, 0, Some(1)).unwrap();
        assert!(!leased_path.exists());
        assert!(newer_unleased.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
