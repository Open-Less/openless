//! One read per requested data source. Failure in an optional source leaves other results usable.

use super::OpenLessBackend;
use crate::{
    history::report::HistorySnapshot, BackendError, BackendErrorCode, StylePack, SyncUiPreferences,
};
use openless_application::desktop_files::{InterfaceBoot, Typography};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    All,
    History,
    Styles,
}

impl Refresh {
    pub fn merge(self, pending: Option<Self>) -> Self {
        if pending.is_some_and(|scope| scope != self) {
            Self::All
        } else {
            self
        }
    }
}

pub struct WorkspaceSnapshot {
    pub history: Option<HistorySnapshot>,
    pub styles: Option<Vec<StylePack>>,
    pub interface: Option<InterfaceSnapshot>,
}

/// Only a successful read may replace the boot values and their revision.
#[derive(Debug, PartialEq, Eq)]
pub struct InterfaceSnapshot {
    pub boot: InterfaceBoot,
    pub revision: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum InterfaceSaveError {
    #[error("Interface preferences changed during save")]
    Conflict,
    #[error(transparent)]
    Backend(#[from] BackendError),
}

impl SyncUiPreferences {
    fn interface(&self) -> InterfaceBoot {
        let raw = serde_json::json!(self);
        InterfaceBoot {
            locale: raw["locale"].as_str().unwrap_or("system").to_owned(),
        }
    }

    fn matches(&self, requested: &InterfaceBoot) -> bool {
        self.locale.is_some() && self.font_scale == Some(crate::SyncFontScale::Medium) && self.interface() == *requested
    }
}

impl OpenLessBackend {
    pub fn initial_appearance(&self) -> (Typography, InterfaceBoot) {
        let root = self.data_dir();
        (
            Typography::load(root),
            InterfaceBoot::load(root).unwrap_or_default(),
        )
    }

    pub fn commit_typography(&self, value: &Typography) -> std::io::Result<()> {
        value.write(self.data_dir())
    }

    pub fn export_start_directory(&self) -> &std::path::Path {
        self.config()
            .home_dir
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("."))
    }

    pub async fn workspace_snapshot(
        self: Arc<Self>,
        scope: Refresh,
    ) -> Result<WorkspaceSnapshot, BackendError> {
        let interface = if scope == Refresh::All {
            match self.sync_ui_preferences_snapshot().await {
                Ok(snapshot) => {
                    let boot = snapshot.preferences.unwrap_or_default().interface();
                    let revision = snapshot.revision;
                    if let Ok(store) = self.local_migration_store() {
                        let store = store.clone();
                        let cached = boot.clone();
                        let expected = revision.clone();
                        self.deps.task_spawner.spawn(Box::pin(async move {
                            store.cache_interface_if_current(cached, expected).await;
                        }));
                    }
                    Some(InterfaceSnapshot { boot, revision })
                }
                Err(error) => {
                    log::warn!("interface preferences unavailable ({:?})", error.code);
                    None
                }
            }
        } else {
            None
        };
        tokio::task::spawn_blocking(move || {
            let history = if scope == Refresh::Styles {
                None
            } else {
                self.history_snapshot()
                    .inspect_err(|e| log::warn!("history view read failed ({:?})", e.code))
                    .ok()
            };
            let styles = if scope == Refresh::History {
                None
            } else {
                self.list_style_packs(&self.get_preferences().active_style_pack_id)
                    .ok()
            };
            WorkspaceSnapshot {
                history,
                styles,
                interface,
            }
        })
        .await
        .map_err(|e| BackendError::new(BackendErrorCode::Internal, e.to_string()))
    }

    pub async fn commit_interface(
        &self,
        requested: InterfaceBoot,
        expected_revision: Option<String>,
    ) -> Result<Option<String>, InterfaceSaveError> {
        self.sync_set_ui_preferences_checked(
            requested.locale.clone(),
            "medium".into(),
            expected_revision,
        )
        .await?;
        let latest = self.sync_ui_preferences_snapshot().await?;
        if !latest
            .preferences
            .is_some_and(|saved| saved.matches(&requested))
        {
            return Err(InterfaceSaveError::Conflict);
        }
        self.local_migration_store()?
            .cache_interface_if_current(requested, latest.revision.clone())
            .await;
        Ok(latest.revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SyncFontScale, SyncLocale};

    #[test]
    fn partial_values_use_boot_defaults_but_do_not_confirm_a_full_write() {
        let partial = SyncUiPreferences {
            locale: Some(SyncLocale::ZhCn),
            font_scale: None,
        };
        let requested = InterfaceBoot {
            locale: "zh-CN".into(),
        };
        assert_eq!(partial.interface(), requested);
        assert!(!partial.matches(&requested));
        let full = SyncUiPreferences {
            font_scale: Some(SyncFontScale::Medium),
            ..partial
        };
        assert!(full.matches(&requested));
        let old = SyncUiPreferences {
            font_scale: Some(SyncFontScale::Large),
            ..full
        };
        assert_eq!(old.interface(), requested);
        assert!(!old.matches(&requested));
        assert_eq!(
            SyncUiPreferences::default().interface(),
            InterfaceBoot::default()
        );
    }

    #[test]
    fn switching_appearance_does_not_expose_the_profile_as_the_export_directory() {
        let dir = crate::testing::TestDataDir::new("appearance");
        let home = dir.path().join("home");
        let core = OpenLessBackend::new(
            crate::BackendConfig {
                home_dir: Some(home.clone()),
                data_dir: dir.path().join("profile"),
                ..Default::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();
        let mut typography = core.initial_appearance().0;
        typography.sidebar_groups = [true, false];
        core.commit_typography(&typography).unwrap();
        assert_eq!(core.initial_appearance().0, typography);
        let mut invalid = typography.clone();
        invalid.width = "invalid".into();
        assert!(core.commit_typography(&invalid).is_err());
        assert_eq!(core.initial_appearance().0, typography);
        assert_eq!(core.export_start_directory(), home);
    }

    #[tokio::test]
    async fn unavailable_store_does_not_reset_the_startup_appearance() {
        let core = Arc::new(OpenLessBackend::blocked_startup(
            crate::BackendConfig::default(),
            BackendError::new(BackendErrorCode::Persistence, "fixture"),
        ));
        assert!(core.sync_ui_preferences_snapshot().await.is_err());
        let result = core.workspace_snapshot(Refresh::All).await.unwrap();
        assert!(result.interface.is_none());
    }

    #[tokio::test]
    async fn workspace_reads_only_requested_sources() {
        let dir = crate::testing::TestDataDir::new("workspace");
        let core = Arc::new(
            OpenLessBackend::new(
                crate::BackendConfig {
                    data_dir: dir.path().to_owned(),
                    ..Default::default()
                },
                crate::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let initial = core.clone().workspace_snapshot(Refresh::All).await.unwrap();
        assert!(initial.history.is_some() && initial.styles.is_some());
        assert_eq!(initial.interface.unwrap().boot, InterfaceBoot::default());
        let recent = core
            .clone()
            .workspace_snapshot(Refresh::History)
            .await
            .unwrap();
        assert!(recent.history.is_some() && recent.styles.is_none() && recent.interface.is_none());
        let styles = core.workspace_snapshot(Refresh::Styles).await.unwrap();
        assert!(styles.history.is_none() && styles.styles.is_some() && styles.interface.is_none());
    }
}
