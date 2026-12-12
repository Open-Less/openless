//! Local persistence: history JSON, user preferences JSON, vocab JSON, and
//! platform-backed credentials vault.
//!
//! Platform path resolution and OS credential vault primitives are injected by
//! the desktop host crate (`openless-macos` or `openless-windows`) via
//! [`install_persistence_hooks`].

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use uuid::Uuid;

mod activity;
mod correction;
mod credentials;
mod desktop_onboarding;
mod dictionary;
mod history;
pub mod hooks;
mod paths;
mod preferences;
mod style_pack;

pub use activity::*;
pub use correction::*;
pub use credentials::*;
pub use desktop_onboarding::*;
pub use dictionary::*;
pub use history::*;
pub use hooks::*;
pub use openless_core::{
    validate_style_pack_archive_bytes, STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES,
};
pub use paths::*;
pub use preferences::*;
pub use style_pack::*;

const HISTORY_CAP: usize = 200;
const PREFERENCES_FILE: &str = "preferences.json";

pub fn data_dir() -> Result<PathBuf> {
    #[cfg(feature = "qa-harness")]
    if let Some(dir) = openless_core::qa_harness::data_dir_override() {
        return Ok(dir);
    }
    persistence_paths().default_data_dir()
}

/// Fallback store path when `data_dir()` is unavailable.
fn fallback_store_path(file_name: &str) -> PathBuf {
    let namespace = persistence_paths().platform_profile().local_asr_storage_namespace;
    let mut dir = std::env::temp_dir();
    if namespace != "OpenLess" {
        dir.push(namespace);
    }
    dir.join(file_name)
}

fn ensure_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("create dir failed: {}", dir.display()))?;
    Ok(())
}

/// Atomic write: write to a unique `*.tmp-<uuid>` first, then rename onto the
/// target path. The unique suffix lets concurrent writers each own their own
/// tmp file, so a parallel rename never finds its source already taken.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    if path.as_os_str().is_empty() {
        bail!("atomic write refused: empty path (memory-only store)");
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
