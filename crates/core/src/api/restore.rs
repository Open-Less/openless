//! Local repair and runtime admission during synchronized restores.

use super::*;

impl OpenLessBackend {
    pub(in crate::api) fn local_migration_store(
        &self,
    ) -> Result<&crate::cloud_sync_e2ee_store::CoreSyncStore, BackendError> {
        self.local_migration_store.as_deref().ok_or_else(|| {
            self.startup_error.clone().unwrap_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "local migration is unavailable",
                )
            })
        })
    }

    pub fn bind_restore_runtime_effects(
        &self,
        effects: Arc<dyn crate::config::RestoreRuntimeEffects>,
    ) -> Result<(), BackendError> {
        self.local_migration_store()?
            .bind_runtime_effects(effects)
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "restore runtime effects binding failed",
                )
            })?;
        Ok(())
    }

    /// Called after a complete journal target has reached its Host effects.
    /// This resets ephemeral interpreters only; it never writes repositories.
    pub fn reset_restored_runtime_preferences(&self) {
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reconfigured();
        self.disarm_edit_observation();
    }

    /// Hosts can inspect settings during recovery, but must defer runtime
    /// startup effects until this succeeds. Task admission itself is also
    /// guarded under Core's runtime locks; this check is not a session lease.
    pub fn ensure_runtime_ready(&self) -> Result<(), BackendError> {
        if let Some(error) = &self.startup_error {
            return Err(error.clone());
        }
        if let Some(store) = self.local_migration_store.as_deref() {
            store.ensure_runtime_available().map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Busy,
                    "encrypted sync restore must finish before starting runtime work",
                )
            })?;
        }
        Ok(())
    }

    pub fn local_sync_recovery_report(
        &self,
    ) -> Result<crate::cloud_sync_e2ee_store::LocalRecoveryReport, BackendError> {
        self.local_migration_store()?
            .recovery_report()
            .map_err(crate::cloud_sync_e2ee::document_error)
    }

    /// Retry local crash-recovery/reconciliation offline without touching the network.
    pub async fn retry_local_sync_recovery(
        &self,
    ) -> Result<crate::cloud_sync_e2ee_store::LocalRecoveryReport, BackendError> {
        let store = self.local_migration_store()?;
        let report = self.local_sync_recovery_report()?;
        if !report.can_retry_recovery {
            if !report.sync_fenced {
                return Ok(report);
            }
            return Err(crate::cloud_sync_e2ee::document_error(
                crate::cloud_sync_e2ee_documents::DocumentError::RecoveryRequired,
            ));
        }
        self.complete_offline_recovery(store.recover_registered())
            .await?;
        store
            .recovery_report()
            .map_err(crate::cloud_sync_e2ee::document_error)
    }

    /// Preserve uncertain sync recovery artifacts in quarantine and immediately unblock
    /// local runtime (dictation) and local editing while keeping cloud sync fenced.
    pub async fn quarantine_local_sync_recovery(
        &self,
    ) -> Result<crate::cloud_sync_e2ee_store::LocalRecoveryReport, BackendError> {
        self.local_migration_store()?
            .quarantine_uncertain_recovery()
            .await
            .map_err(crate::cloud_sync_e2ee::document_error)?;
        if let Some(sync) = &self.encrypted_sync {
            sync.suspend_for_quarantine().await;
        }
        self.local_sync_recovery_report()
    }

    /// Validate local stores & credentials and lift a quarantined cloud sync fence while
    /// keeping the preserved quarantine directory on disk as evidence.
    pub async fn accept_quarantined_local_state(
        &self,
        quarantine_id: &str,
    ) -> Result<crate::cloud_sync_e2ee_store::LocalRecoveryReport, BackendError> {
        let store = self.local_migration_store()?;
        let report = self.local_sync_recovery_report()?;
        if !report.can_accept_quarantined_local
            || !report
                .active_quarantine
                .is_some_and(|current| current.quarantine_id == quarantine_id)
        {
            return Err(crate::cloud_sync_e2ee::document_error(
                crate::cloud_sync_e2ee_documents::DocumentError::StalePreview,
            ));
        }
        self.complete_offline_recovery(store.reconcile_quarantined_local_state(quarantine_id))
            .await?;
        store
            .recovery_report()
            .map_err(crate::cloud_sync_e2ee::document_error)
    }

    pub async fn inspect_quarantined_sync_recovery(
        &self,
        quarantine_id: &str,
    ) -> Result<crate::cloud_sync_e2ee_store::QuarantinedCandidateSummary, BackendError> {
        self.local_migration_store()?
            .inspect_quarantined_recovery(quarantine_id)
            .await
            .map_err(crate::cloud_sync_e2ee::document_error)
    }

    async fn complete_offline_recovery(
        &self,
        operation: impl std::future::Future<
            Output = crate::cloud_sync_e2ee_documents::DocumentResult<()>,
        >,
    ) -> Result<(), BackendError> {
        let repair = async {
            operation
                .await
                .map_err(crate::cloud_sync_e2ee::document_error)
        };
        if let Some(sync) = &self.encrypted_sync {
            sync.repair_offline(repair).await?;
        } else {
            repair.await?;
        }
        self.reset_restored_runtime_preferences();
        let preferences = self.get_preferences();
        if let Ok(credentials) = crate::provider_resolution::credentials_status(
            self.deps.credential_store.as_ref(),
            preferences,
        )
        .await
        {
            if let Ok(mut state) = self.state.write() {
                state.credentials = credentials;
            }
        }
        Ok(())
    }
}
