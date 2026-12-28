use super::OpenLessBackend;
use crate::{sync::*, BackendError};

impl OpenLessBackend {
    pub fn bind_android_migration_state(
        &self,
        state: std::sync::Arc<dyn crate::local_migration_bundle::AndroidMigrationState>,
    ) -> Result<(), BackendError> {
        self.local_migration_store()?
            .bind_android_migration_state(state)
            .map_err(|error| {
                BackendError::new(crate::BackendErrorCode::InvalidState, error.to_string())
            })
    }

    pub async fn export_local_migration_bundle(
        &self,
        options: crate::local_migration_bundle::BundleExportOptions,
    ) -> Result<crate::local_migration_bundle::BundleArtifact, BackendError> {
        self.local_migration_store()?
            .export_local_bundle(options)
            .await
            .map_err(|error| {
                BackendError::new(crate::BackendErrorCode::InvalidState, error.to_string())
            })
    }

    pub fn inspect_local_migration_bundle(
        &self,
        bytes: &[u8],
    ) -> Result<crate::local_migration_bundle::BundleInspection, BackendError> {
        crate::local_store::CoreSyncStore::inspect_local_bundle(bytes).map_err(|error| {
            BackendError::new(crate::BackendErrorCode::InvalidArgument, error.to_string())
        })
    }

    pub async fn preview_local_migration_bundle(
        &self,
        bytes: &[u8],
        password: Option<crate::local_migration_bundle::BundlePassword>,
        mode: crate::local_migration_bundle::RestoreMode,
    ) -> Result<crate::local_migration_bundle::BundleMergePreview, BackendError> {
        self.local_migration_store()?
            .preview_local_bundle(bytes, password, mode)
            .await
            .map_err(|error| {
                BackendError::new(crate::BackendErrorCode::InvalidState, error.to_string())
            })
    }

    pub async fn import_local_migration_bundle(
        &self,
        bytes: &[u8],
        password: Option<crate::local_migration_bundle::BundlePassword>,
        mode: crate::local_migration_bundle::RestoreMode,
        choices: &[crate::local_documents::ConflictChoice],
        expected_generation: Option<crate::local_documents::Revision>,
        expected_android_revision: Option<String>,
    ) -> Result<crate::local_migration_bundle::BundleInspection, BackendError> {
        self.local_migration_store()?
            .import_local_bundle(
                bytes,
                password,
                mode,
                choices,
                expected_generation,
                expected_android_revision,
            )
            .await
            .map_err(|error| {
                BackendError::new(crate::BackendErrorCode::InvalidState, error.to_string())
            })
    }

    pub async fn github_auth_status(
        &self,
    ) -> Result<crate::domains::MarketplaceAuthStatus, BackendError> {
        self.github_identity.auth_status().await
    }
    pub async fn github_start_device_flow(
        &self,
    ) -> Result<crate::domains::OAuthDeviceFlow, BackendError> {
        self.github_identity.start_device_flow().await
    }
    pub async fn github_poll_device_flow(
        &self,
        flow_id: String,
    ) -> Result<crate::domains::OAuthPollResult, BackendError> {
        self.github_identity.poll_device_flow(flow_id).await
    }
    pub async fn github_cancel_device_flow(
        &self,
        flow_id: Option<String>,
    ) -> Result<(), BackendError> {
        self.github_identity.cancel_device_flow(flow_id).await
    }
    pub async fn sign_out_account(&self) -> Result<(), BackendError> {
        self.github_identity.logout().await
    }

    pub fn sync_status(&self) -> Result<SyncStatus, BackendError> {
        if let Some(e) = self.startup_error.as_ref() {
            return Err(e.clone());
        }
        let service = &self.sync_service;
        let mut status = service.visible_status();
        if status.state != SyncState::Syncing && service.can_resume()? {
            self.local_migration_store()?;
            if service.queue_resume() {
                let weak = std::sync::Arc::downgrade(&self.0);
                self.deps.task_spawner.spawn(Box::pin(async move {
                    if let Some(inner) = weak.upgrade() {
                        if let Some(store) = inner.local_migration_store.as_deref() {
                            let _ = inner.sync_service.resume_local(store).await;
                        }
                    }
                }));
            }
            if status.state != SyncState::Error && status.state != SyncState::NeedsRecovery {
                status.state = SyncState::Syncing;
            }
        }
        Ok(status)
    }
    pub fn sync_cancel(&self) -> Result<SyncStatus, BackendError> {
        Ok(self.sync_service.cancel())
    }
    pub async fn sync_configure_official(
        &self,
        scopes: Scopes,
    ) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(async {
                if service.can_resume()? {
                    service
                        .resume_projection(self.local_migration_store()?)
                        .await?;
                }
                service.configure(None, scopes).await
            })
            .await
    }
    pub async fn sync_configure_custom_webdav(
        &self,
        url: String,
        username: String,
        password: String,
        scopes: Scopes,
    ) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.configure(Some((url, username, password)), scopes))
            .await
    }
    pub async fn sync_probe_webdav(
        &self,
        url: String,
        username: String,
        password: String,
    ) -> Result<ProbeState, BackendError> {
        self.sync_service.probe(url, username, password).await
    }
    pub async fn sync_create_vault(
        &self,
        passphrase: Option<String>,
    ) -> Result<CreatedVault, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.create(self.local_migration_store()?, passphrase))
            .await
    }
    pub async fn sync_pairing_request(
        &self,
        vault_address: String,
        remote_pin: String,
    ) -> Result<PairingRequest, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.pairing(vault_address, remote_pin))
            .await
    }
    pub async fn sync_approve_device(
        &self,
        request_json: String,
        verified_fingerprint: String,
    ) -> Result<String, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.approve(
                self.local_migration_store()?,
                request_json,
                verified_fingerprint,
            ))
            .await
    }
    pub async fn sync_device_receipt(
        &self,
        device_fingerprint: String,
    ) -> Result<String, BackendError> {
        let service = &self.sync_service;
        service.run(service.receipt(device_fingerprint)).await
    }
    pub async fn sync_enroll_device(
        &self,
        receipt_json: String,
        passphrase: Option<String>,
    ) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.enroll(self.local_migration_store()?, receipt_json, passphrase))
            .await
    }
    pub async fn sync_recover_with_phrase(
        &self,
        recovery_phrase: String,
        receipt_json: Option<String>,
        passphrase: Option<String>,
    ) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.recover(
                self.local_migration_store()?,
                recovery_phrase,
                receipt_json,
                passphrase,
            ))
            .await
    }
    pub async fn sync_unlock(&self, passphrase: String) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(async {
                service.unlock(Some(passphrase), None).await?;
                service
                    .resume_projection(self.local_migration_store()?)
                    .await
            })
            .await
    }
    pub async fn sync_lock(&self) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service.run(async { service.lock() }).await
    }
    pub async fn sync_change_local_passphrase(
        &self,
        old: Option<String>,
        new: Option<String>,
    ) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(async {
                service.unlock(old, Some(new)).await?;
                service
                    .resume_projection(self.local_migration_store()?)
                    .await
            })
            .await
    }
    pub async fn sync_list_devices(&self) -> Result<Vec<String>, BackendError> {
        let service = &self.sync_service;
        service.run(service.devices()).await
    }
    pub async fn sync_revoke_device(
        &self,
        device_fingerprint: String,
    ) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Revoke(device_fingerprint)).await
    }
    pub async fn sync_rotate_keys(&self) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Rotate).await
    }
    pub async fn sync_set_scopes(&self, scopes: Scopes) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(async {
                service
                    .resume_projection(self.local_migration_store()?)
                    .await?;
                service.set_scopes(scopes).await
            })
            .await
    }
    pub async fn sync_now(&self) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Sync).await
    }
    pub async fn sync_checkpoint(&self) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Checkpoint).await
    }
    pub async fn sync_collect_garbage(&self) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Garbage).await
    }
    pub async fn sync_list_conflicts(&self) -> Result<Vec<SyncConflict>, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.conflicts(self.local_migration_store()?))
            .await
    }
    pub async fn sync_resolve_conflict(
        &self,
        conflict_id: String,
        reviewed_versions: Versions,
        choice: Option<String>,
    ) -> Result<SyncStatus, BackendError> {
        self.perform_sync(Action::Resolve {
            conflict_id,
            reviewed: reviewed_versions,
            choice,
        })
        .await
    }
    pub async fn sync_disconnect(
        &self,
        clear_local_sync_state_only: bool,
    ) -> Result<SyncStatus, BackendError> {
        self.sync_service
            .stop_and_disconnect(clear_local_sync_state_only)
            .await
    }
    async fn perform_sync(&self, action: Action) -> Result<SyncStatus, BackendError> {
        let service = &self.sync_service;
        service
            .run(service.perform(self.local_migration_store()?, action))
            .await
    }
}

impl OpenLessBackend {
    /// Read the protected local UI mirror independently of network availability.
    pub async fn sync_ui_preferences_snapshot(
        &self,
    ) -> Result<SyncUiPreferencesSnapshot, BackendError> {
        let extensions = self.local_migration_store()?.extensions();
        let revision = extensions
            .read_ui_revision()
            .await
            .map_err(document_error)?;
        let value = extensions
            .read_device(crate::local_store::DeviceExtensionKey::UiPreferences)
            .await
            .map_err(document_error)?;
        if extensions
            .read_ui_revision()
            .await
            .map_err(document_error)?
            != revision
        {
            return Err(error("busy"));
        }
        let preferences = value
            .map(|v| serde_json::from_value(v.into_value()).map_err(|_| error("recovery_required")))
            .transpose()?;
        Ok(SyncUiPreferencesSnapshot {
            preferences,
            revision,
        })
    }

    pub async fn sync_set_ui_preferences_checked(
        &self,
        locale: String,
        font_scale: String,
        expected_revision: Option<String>,
    ) -> Result<(), BackendError> {
        self.local_migration_store()?
            .set_ui_preferences_checked(
                crate::local_documents::ui_preferences(&locale, &font_scale),
                expected_revision,
            )
            .await
            .map_err(document_error)
    }
}
