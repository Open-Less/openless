use anyhow::{Context, Result};
use std::path::Path;

mod credentials;
mod directories;
mod paths;
#[cfg(any(windows, test))]
mod roaming;
pub(crate) mod siwc;

pub(crate) use credentials::*;
pub(crate) use paths::*;

pub(crate) use directories::*;

pub(crate) struct StartupStorage {
    pub paths: openless_core::desktop_paths::DesktopPaths,
    #[cfg(all(windows, not(test)))]
    pub relocation: Option<roaming::Relocation>,
}

impl StartupStorage {
    pub fn open() -> Result<Self> {
        let paths = directories()?;
        Ok(Self {
            #[cfg(all(windows, not(test)))]
            relocation: roaming::migrate_roaming(&paths)?,
            paths,
        })
    }
}

fn ensure_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create directory {}", dir.display()))
}
