//! Local persistence for history, preferences, vocabulary, and OS-backed credentials.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use uuid::Uuid;

mod activity;
mod android_credentials;
mod android_storage;
mod correction;
mod credentials;
mod desktop_onboarding;
mod dictionary;
mod history;
mod paths;
mod preferences;
pub(crate) mod siwc;
mod style_pack;

pub use activity::*;
pub use correction::*;
pub use credentials::*;
pub use desktop_onboarding::*;
pub use dictionary::*;
pub use history::*;
pub(crate) use openless_core::{
    validate_style_pack_archive_bytes, STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES,
};
pub use paths::*;
pub use preferences::*;
pub use style_pack::*;

pub use android_storage::init_android_storage_roots;
use android_storage::is_memory_only_path;
pub(crate) use android_storage::{android_log_dir, android_openless_log_candidates};

const HISTORY_CAP: usize = 200;
const PREFERENCES_FILE: &str = "preferences.json";

pub(crate) fn data_dir() -> Result<PathBuf> {

    {
        android_storage::android_data_dir()
    }
}

fn fallback_store_path(file_name: &str) -> PathBuf {
    {
        let _ = file_name;
        PathBuf::new()
    }
}

fn ensure_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("create dir failed: {}", dir.display()))?;
    Ok(())
}

/// Atomically writes `contents` to `path` via a unique temp file and rename.
pub(crate) fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    if is_memory_only_path(path) {
        bail!("atomic write refused: empty path (memory-only store; Android data_dir unavailable)");
    }
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp_path = path.with_file_name(format!("{file_name}.tmp-{}", Uuid::new_v4().simple()));
    fs::write(&tmp_path, contents)
        .with_context(|| format!("write tmp failed: {}", tmp_path.display()))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err).with_context(|| format!("rename failed: {}", path.display()));
    }
    Ok(())
}

fn read_or_default<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T> {
    if !path.exists() {
        return Ok(T::default());
    }
    let bytes = fs::read(path).with_context(|| format!("read failed: {}", path.display()))?;
    if bytes.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice::<T>(&bytes)
        .with_context(|| format!("decode failed: {}", path.display()))
}
