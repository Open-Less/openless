use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

mod credentials;
mod paths;
pub(crate) mod siwc;

pub(crate) use credentials::*;
pub(crate) use paths::*;

#[derive(Debug, Clone)]
pub(crate) struct HostPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub home_dir: Option<PathBuf>,
    pub recordings_dir: PathBuf,
    pub config_dir: PathBuf,
}

pub(crate) fn resolve_paths() -> Result<HostPaths> {
    #[cfg(target_os = "macos")]
    let data_root = PathBuf::from(std::env::var_os("HOME").context("HOME not set")?)
        .join("Library/Application Support");
    #[cfg(windows)]
    let data_root = PathBuf::from(std::env::var_os("APPDATA").context("APPDATA not set")?);
    let data_dir = data_root.join(crate::build_identity::DIRECTORY);
    let home_dir = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(Into::into);
    Ok(HostPaths {
        cache_dir: data_dir.join("cache"),
        recordings_dir: data_dir.join("recordings"),
        config_dir: data_root.join(crate::build_identity::BUNDLE_ID),
        data_dir,
        home_dir,
    })
}

pub(crate) fn data_dir() -> Result<PathBuf> {
    Ok(resolve_paths()?.data_dir)
}

fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create directory {}", dir.display()))
}
