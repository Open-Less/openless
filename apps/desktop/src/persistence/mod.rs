use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

mod credentials;
mod paths;
pub(crate) mod siwc;

pub(crate) use credentials::*;
pub(crate) use paths::*;

pub(crate) fn data_dir() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let root = PathBuf::from(std::env::var_os("HOME").context("HOME not set")?)
        .join("Library/Application Support");
    #[cfg(windows)]
    let root = PathBuf::from(std::env::var_os("APPDATA").context("APPDATA not set")?);
    Ok(root.join(crate::build_identity::DIRECTORY))
}

fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create directory {}", dir.display()))
}
