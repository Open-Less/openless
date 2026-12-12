//! Tauri path adapter for shared daily activity aggregates.

use anyhow::Result;
use std::sync::Arc;

use super::{data_dir, ensure_dir};

pub use openless_core::DayStats;

pub struct ActivityStore {
    inner: Arc<openless_core::ActivityStore>,
}

impl ActivityStore {
    pub fn load() -> Result<Self> {
        let dir = data_dir()?;
        ensure_dir(&dir)?;
        Ok(Self {
            inner: Arc::new(
                openless_core::ActivityStore::at_data_dir_with_apps_file(
                    dir,
                    super::persistence_paths().platform_profile().activity_apps_file,
                )
                .map_err(anyhow::Error::new)?,
            ),
        })
    }

    pub fn new_fallback() -> Self {
        Self {
            inner: Arc::new(openless_core::ActivityStore::in_memory(
                &crate::persistence::persistence_paths().platform_profile(),
            )),
        }
    }

    pub fn core(&self) -> Arc<openless_core::ActivityStore> {
        Arc::clone(&self.inner)
    }

    pub fn bump(&self, date: &str, chars: u64, duration_ms: u64) -> Result<()> {
        self.inner
            .bump(date, chars, duration_ms)
            .map_err(anyhow::Error::new)
    }

    pub fn snapshot(&self) -> Vec<(String, DayStats)> {
        self.inner
            .snapshot()
            .expect("activity snapshot should only fail after a poisoned lock")
            .into_iter()
            .map(|day| {
                (
                    day.date,
                    DayStats {
                        count: day.count,
                        chars: day.chars,
                        duration_ms: day.duration_ms,
                    },
                )
            })
            .collect()
    }
}
