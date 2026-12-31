use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

mod credentials;
pub(crate) mod layout;
pub(crate) mod migration;
mod paths;
pub(crate) mod siwc;

pub(crate) use credentials::*;
pub(crate) use paths::*;

pub(crate) fn data_dir() -> Result<PathBuf> {
    Ok(layout::app_paths().data_dir.clone())
}

/// Single entry point for the resolved OS-standard storage layout.
pub(crate) fn app_paths() -> &'static layout::AppPaths {
    layout::app_paths()
}

fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create directory {}", dir.display()))
}
