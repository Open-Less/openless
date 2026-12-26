//! User consent, enrollment, key lifetime and password rotation.

use super::*;

impl EncryptedSyncService {
    pub(super) async fn download(
        &self,
        runtime: &mut Runtime,
    ) -> SyncResult<crypto::SnapshotChain> {
        self.current_account(runtime).await?;
        let connection = runtime
            .connection
            .as_ref()
            .ok_or_else(|| error("sign_in_required"))?;
        let snapshot = connection
            .transport
            .download(&connection.session, self.metadata(runtime)?)
            .await
            .map_err(protocol_error)?;
        self.current_account(runtime).await?;
        Ok(snapshot)
    }

    pub(super) async fn decrypt(
        &self,
        runtime: &Runtime,
        snapshot: crypto::SnapshotChain,
        key: Arc<DerivedKey>,
    ) -> SyncResult<ValidatedSyncDocuments> {
        let metadata = self.metadata(runtime)?.value().clone();
        let owner = GithubId::parse(self.owner(runtime)?).map_err(protocol_error)?;
        tokio::task::spawn_blocking(move || {
            let set = snapshot
                .decrypt(&metadata, &owner, &key)
                .map_err(protocol_error)?;
            documents::validate_sync_documents(set, metadata.revision).map_err(document_error)
        })
        .await
        .map_err(|_| error("crypto_worker_failed"))?
    }

    async fn remember(
        &self,
        runtime: &mut Runtime,
        snapshot: &SnapshotUpload,
        key: Arc<DerivedKey>,
        remember: bool,
    ) -> SyncResult<()> {
        self.0
            .local
            .remember(
                &self.storage_owner(runtime)?,
                snapshot.vault_id.as_str(),
                snapshot.key_id.as_str(),
                &key,
                remember,
            )
            .await?;
        runtime.key = Some(key);
        runtime.settings.remember_key = remember;
        runtime.settings.key_preference_epoch = runtime
            .settings
            .key_preference_epoch
            .checked_add(1)
            .ok_or_else(|| error("recovery_required"))?;
        runtime.settings.vault_id = Some(snapshot.vault_id.as_str().into());
        runtime.settings.key_id = Some(snapshot.key_id.as_str().into());
        self.save_settings(runtime).await?;
        self.0.local.set_lockout(false).await
    }

    pub(super) async fn try_remembered(
        &self,
        runtime: &mut Runtime,
    ) -> SyncResult<Option<(SnapshotUpload, ValidatedSyncDocuments)>> {
        if runtime.key.is_some()
            || !runtime.settings.remember_key
            || self.0.local.locked_out().await?
        {
            return Ok(None);
        }
        let metadata = self.metadata(runtime)?.value();
        if metadata.state != VaultState::Active {
            return Ok(None);
        }
        let vault = metadata
            .vault_id
            .as_ref()
            .ok_or_else(|| error("invalid_response"))?
            .as_str();
        let key_id = metadata
            .key_id
            .as_ref()
            .ok_or_else(|| error("invalid_response"))?
            .as_str();
        if runtime.settings.vault_id.as_deref() != Some(vault)
            || runtime.settings.key_id.as_deref() != Some(key_id)
        {
            return Ok(None);
        }
        if let Some(key) = self
            .0
            .local
            .remembered(&self.storage_owner(runtime)?, vault, key_id)
            .await?
        {
            let snapshot = self.download(runtime).await?;
            let key = Arc::new(key);
            // Merely retrieving/deriving a key cannot set keyState=unlocked.
            let decrypted = self.decrypt(runtime, snapshot.clone(), key.clone()).await?;
            let snapshot = snapshot.into_tip();
            self.current_account(runtime).await?;
            runtime.snapshot = Some(snapshot.clone());
            runtime.key = Some(key);
            return Ok(Some((snapshot, decrypted)));
        }
        Ok(None)
    }

    #[cfg(test)]
    pub(crate) async fn prepare_enable(
        &self,
        consent_version: String,
    ) -> SyncResult<EnablePreparation> {
        self.prepare_enable_scoped(consent_version, None).await
    }

    pub(crate) async fn prepare_enable_scoped(
        &self,
        consent_version: String,
        expected_scope: Option<ConsentScope>,
    ) -> SyncResult<EnablePreparation> {
        if consent_version != CONSENT_VERSION {
            return Err(error("consent_required"));
        }
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result: SyncResult<EnableStep> = async {
            self.initialize(&mut runtime).await?;
            let reusing_consent =
                runtime.settings.consent_version.as_deref() == Some(CONSENT_VERSION);
            let expected_owner = expected_scope
                .as_ref()
                .and_then(|scope| scope.account_id.clone())
                .or_else(|| {
                    if reusing_consent {
                        runtime.settings.owner_id.clone()
                    } else {
                        None
                    }
                });
            if let Some(scope) = &expected_scope {
                let status = self.status();
                if scope.service_origin != self.remote_origin()
                    || scope.account_id != status.account.map(|account| account.github_id)
                    || scope.vault_id != status.vault_id
                {
                    return Err(error("account_changed"));
                }
            }
            self.connect(&mut runtime).await?;
            if reusing_consent && runtime.settings.consent_version.is_none() {
                return Err(error("consent_required"));
            }
            if expected_scope.is_some()
                && expected_owner
                    .as_deref()
                    .is_some_and(|owner| runtime.settings.owner_id.as_deref() != Some(owner))
            {
                return Err(error("account_changed"));
            }
            self.refresh_metadata(&mut runtime).await?;
            if let Some(expected_vault) = expected_scope
                .as_ref()
                .and_then(|scope| scope.vault_id.as_deref())
            {
                if self.status().vault_id.as_deref() != Some(expected_vault) {
                    return Err(error("account_changed"));
                }
            }
            self.try_remembered(&mut runtime).await?;
            let step = if self.metadata(&runtime)?.value().state != VaultState::Active {
                EnableStep::Create
            } else if runtime.key.is_none() {
                EnableStep::Unlock
            } else if runtime.baseline.as_ref().is_some_and(|b| {
                Some(&b.vault_id)
                    == self
                        .metadata(&runtime)
                        .ok()
                        .and_then(|m| m.value().vault_id.as_ref())
            }) {
                EnableStep::Ready
            } else {
                EnableStep::RestoreReview
            };
            self.current_account(&runtime).await?;
            let resume = runtime.settings.enabled
                && runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION)
                && step == EnableStep::Ready;
            let mut settings = runtime.settings.clone();
            settings.consent_version = Some(consent_version);
            settings.prompted = true;
            self.0
                .local
                .write("device", "client", settings.clone())
                .await?;
            runtime.settings = settings;
            if resume {
                self.0.wake.notify_one();
            }
            Ok(step)
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|next_step| EnablePreparation {
            next_step,
            status: self.status(),
        })
    }

    pub(crate) async fn unlock(
        &self,
        password: String,
        remember_key: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        let password = SecretInput::new(password);
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.0.auto_suspended.store(false, Ordering::Release);
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.require_consent(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let encoded = self.download(&mut runtime).await?;
            let snapshot = encoded.tip().clone();
            let metadata = self.metadata(&runtime)?.value().clone();
            let owner = GithubId::parse(self.owner(&runtime)?).map_err(protocol_error)?;
            let (key, documents) = tokio::task::spawn_blocking(move || {
                let (key, set) = encoded
                    .unlock(&metadata, &owner, password)
                    .map_err(protocol_error)?;
                let documents = documents::validate_sync_documents(set, metadata.revision)
                    .map_err(document_error)?;
                Ok::<_, BackendError>((Arc::new(key), documents))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            if let (Some(vault), Some(key_id)) =
                (&runtime.settings.vault_id, &runtime.settings.key_id)
            {
                if vault != snapshot.vault_id.as_str() || key_id != snapshot.key_id.as_str() {
                    self.0
                        .local
                        .forget(&self.storage_owner(&runtime)?, vault, key_id)
                        .await?;
                }
            }
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            runtime.snapshot = Some(snapshot);
            if !runtime.baseline.as_ref().is_some_and(|b| {
                Some(&b.vault_id)
                    == self
                        .metadata(&runtime)
                        .ok()
                        .and_then(|m| m.value().vault_id.as_ref())
            }) {
                self.make_preview(&mut runtime, documents).await?;
            } else if runtime.settings.enabled {
                self.0.wake.notify_one();
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn create(
        &self,
        password: String,
        confirmation: String,
        remember_key: bool,
        consent_version: String,
        observed_revision: String,
    ) -> SyncResult<EncryptedSyncStatus> {
        let password = SecretInput::new(password);
        let confirmation = SecretInput::new(confirmation);
        if consent_version != CONSENT_VERSION {
            return Err(error("consent_required"));
        }
        let observed = Revision::parse(&observed_revision).map_err(protocol_error)?;
        let password =
            NormalizedPassword::confirmed_new(password, confirmation).map_err(protocol_error)?;
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.0.auto_suspended.store(false, Ordering::Release);
        self.begin();
        let result = async {
            self.require_consent(&mut runtime).await?;
            self.connect(&mut runtime).await?;
            self.reconcile_for_review(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let metadata = self.metadata(&runtime)?.value();
            if metadata.state == VaultState::Active || metadata.revision != observed {
                return Err(error("revision_conflict"));
            }
            self.retire_reviewed_pending(&mut runtime, None).await?;
            let context = EncryptContext {
                owner_github_id: GithubId::parse(self.owner(&runtime)?).map_err(protocol_error)?,
                vault_id: UuidV4::random().map_err(protocol_error)?,
                key_id: UuidV4::random().map_err(protocol_error)?,
                base_revision: observed,
                operation_id: UuidV4::random().map_err(protocol_error)?,
                kind: UploadKind::Create,
                kdf: Kdf::fixed(Salt::random().map_err(protocol_error)?),
            };
            let mut captured = self
                .export_local(self.scope(
                    &runtime,
                    context.vault_id.as_str(),
                    context.key_id.as_str(),
                )?)
                .await?;
            captured.documents = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            let documents = captured.documents.documents().clone();
            let (snapshot, key) = tokio::task::spawn_blocking(move || {
                let key =
                    Arc::new(crypto::derive_key(&password, &context.kdf).map_err(protocol_error)?);
                let snapshot =
                    crypto::encrypt_snapshot(&documents, &context, &key).map_err(protocol_error)?;
                Ok::<_, BackendError>((snapshot, key))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            self.upload(&mut runtime, snapshot, captured, None).await?;
            self.check_cancelled()?;
            let mut settings = runtime.settings.clone();
            settings.enabled = true;
            self.0
                .local
                .write("device", "client", settings.clone())
                .await?;
            runtime.settings = settings;
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn change_password(
        &self,
        current_password: String,
        new_password: String,
        confirmation: String,
        remember_key: bool,
    ) -> SyncResult<EncryptedSyncStatus> {
        let current_password = SecretInput::new(current_password);
        let new_password = SecretInput::new(new_password);
        let confirmation = SecretInput::new(confirmation);
        let mut runtime = self.0.runtime.try_lock().map_err(|_| error("busy"))?;
        self.begin();
        let result = async {
            self.run_once(&mut runtime).await?;
            self.refresh_metadata(&mut runtime).await?;
            let prior = self.download(&mut runtime).await?;
            let previous = prior.tip().clone();
            let metadata = self.metadata(&runtime)?.value().clone();
            if !runtime.baseline.as_ref().is_some_and(|baseline| {
                baseline.revision == metadata.revision && baseline.vault_id == previous.vault_id
            }) {
                // Another device advanced the head after run_once merged it.
                // Never encrypt the older local image against the newer CAS token.
                return Err(error("revision_conflict"));
            }
            let scope = self.active_scope(&runtime)?;
            let mut captured = self.export_local(scope).await?;
            let scoped = self.sync_documents_at(
                captured.documents.documents().clone(),
                captured.documents.observed_revision(),
            )?;
            captured.documents = if self.0.config.mobile_product_whitelist {
                let remote_full = &runtime
                    .baseline
                    .as_ref()
                    .ok_or_else(|| error("revision_conflict"))?
                    .documents;
                self.prepare_upload(&scoped, remote_full)?
            } else {
                scoped
            };
            let content = captured.documents.documents().clone();
            let (snapshot, key) = tokio::task::spawn_blocking(move || {
                prior
                    .unlock(&metadata, &metadata.owner_github_id, current_password)
                    .map_err(protocol_error)?;
                let password = NormalizedPassword::confirmed_new(new_password, confirmation)
                    .map_err(protocol_error)?;
                let context = EncryptContext {
                    owner_github_id: prior.tip().owner_github_id.clone(),
                    vault_id: prior.tip().vault_id.clone(),
                    key_id: UuidV4::random().map_err(protocol_error)?,
                    base_revision: metadata.revision,
                    operation_id: UuidV4::random().map_err(protocol_error)?,
                    kind: UploadKind::PasswordChange,
                    kdf: Kdf::fixed(Salt::random().map_err(protocol_error)?),
                };
                let key =
                    Arc::new(crypto::derive_key(&password, &context.kdf).map_err(protocol_error)?);
                let snapshot =
                    crypto::encrypt_snapshot(&content, &context, &key).map_err(protocol_error)?;
                Ok::<_, BackendError>((snapshot, key))
            })
            .await
            .map_err(|_| error("crypto_worker_failed"))??;
            self.current_account(&runtime).await?;
            let old_key = runtime.key.clone();
            let old_settings = runtime.settings.clone();
            // Both scoped key entries survive an unknown result; delete the old
            // remembered key only after the password-change receipt is verified.
            self.remember(&mut runtime, &snapshot, key, remember_key)
                .await?;
            runtime.snapshot = Some(previous.clone());
            let result = self
                .upload(
                    &mut runtime,
                    snapshot,
                    captured,
                    Some(previous.key_id.as_str().into()),
                )
                .await;
            if result.is_err() {
                let epoch = runtime.settings.key_preference_epoch;
                runtime.key = old_key;
                runtime.settings = old_settings;
                // The pending operation owns the proposed key preference until
                // a verified receipt commits it. A rejection keeps the old one.
                runtime.settings.key_preference_epoch = epoch;
                self.save_settings(&runtime).await?;
            }
            result
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn lock(&self) -> SyncResult<EncryptedSyncStatus> {
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        runtime.settings.remember_key = false;
        let result = async {
            self.0.local.set_lockout(true).await?;
            self.initialize(&mut runtime).await?;
            runtime.settings.remember_key = false;
            runtime.settings.key_preference_epoch = runtime
                .settings
                .key_preference_epoch
                .checked_add(1)
                .ok_or_else(|| error("recovery_required"))?;
            // Persist the refusal to auto-unlock before asking the OS to delete
            // a key; a denied deletion must not unlock again on restart.
            self.save_settings(&runtime).await?;
            self.forget_unlock_material(&runtime).await
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn set_enabled(&self, enabled: bool) -> SyncResult<EncryptedSyncStatus> {
        if !enabled {
            self.0.auto_suspended.store(true, Ordering::Release);
            self.0.cancelled.store(true, Ordering::Release);
        } else {
            self.0.auto_suspended.store(false, Ordering::Release);
        }
        let mut runtime = self.0.runtime.lock().await;
        self.initialize(&mut runtime).await?;
        let result = async {
            if enabled {
                if runtime.settings.consent_version.as_deref() != Some(CONSENT_VERSION) {
                    return Err(error("consent_required"));
                }
                if runtime.preview.is_some() || runtime.baseline.is_none() {
                    return Err(error("restore_review_required"));
                }
                self.unlocked(&runtime)?;
                self.0.cancelled.store(false, Ordering::Release);
                self.current_account(&runtime).await?;
            }
            runtime.settings.enabled = enabled;
            self.save_settings(&runtime).await?;
            if enabled {
                self.0.wake.notify_one();
            }
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    pub(crate) async fn reset_local_state(&self) -> SyncResult<EncryptedSyncStatus> {
        self.0.auto_suspended.store(true, Ordering::Release);
        self.0.cancelled.store(true, Ordering::Release);
        let mut runtime = self.0.runtime.lock().await;
        runtime.key = None;
        runtime.preview = None;
        let result = async {
            self.0.local.set_lockout(true).await?;
            // A local restore journal or an incomplete server preference change
            // must be resolved first. A damaged remote cache cannot gate its own reset.
            self.0.data.recover().await?;
            self.recover_configuration().await?;
            let mut damaged = false;
            match self
                .0
                .local
                .read::<ClientSettings>("device", "client")
                .await
            {
                Ok(Some(settings)) if settings.version == PROTOCOL_VERSION => {
                    runtime.settings = settings;
                }
                Ok(_) => damaged = true,
                Err(failure) if failure.message == "recovery_required" => damaged = true,
                Err(failure) => return Err(failure),
            }
            runtime.settings.enabled = false;
            runtime.settings.remember_key = false;
            if let Err(failure) = self.forget_unlock_material(&runtime).await {
                if failure.message != "recovery_required" {
                    return Err(failure);
                }
                damaged = true;
            }
            // The client and pending upload can both be readable while the
            // rollback marker or merge base is damaged. Validate those records
            // before removing the cache, including after a cold restart.
            if !damaged && runtime.settings.owner_id.is_some() {
                if let Err(failure) = self.validate_reset_cache(&runtime).await {
                    if failure.message != "recovery_required" {
                        return Err(failure);
                    }
                    damaged = true;
                }
            }
            self.0.local.reset(damaged).await?;
            *runtime = Runtime {
                initialized: true,
                ..Runtime::default()
            };
            self.update(|s| *s = EncryptedSyncStatus::initial(self.remote_origin()));
            Ok(())
        }
        .await;
        self.finish(&mut runtime, &result);
        result.map(|()| self.status())
    }

    async fn validate_reset_cache(&self, runtime: &Runtime) -> SyncResult<()> {
        let local = &self.0.local;
        local
            .read::<Revision>(&self.storage_owner(runtime)?, "last-seen-revision")
            .await?;
        local
            .read::<Baseline>(&self.image_owner(runtime)?, "baseline")
            .await?;
        Ok(())
    }

    pub(super) async fn forget_unlock_material(&self, runtime: &Runtime) -> SyncResult<()> {
        if runtime.settings.owner_id.is_none() {
            return Ok(());
        }
        let owner = self.storage_owner(runtime)?;
        if let (Some(vault), Some(key)) = (&runtime.settings.vault_id, &runtime.settings.key_id) {
            self.0.local.forget(&owner, vault, key).await?;
        }
        // An interrupted password rotation can have two remembered keys. Lock
        // and sign-out clear both while retaining the encrypted replay record.
        if let Some(pending) = self
            .0
            .local
            .read::<Pending>(&self.image_owner(runtime)?, "pending")
            .await?
        {
            for key in [pending.key_id.as_ref(), pending.old_key_id.as_ref()]
                .into_iter()
                .flatten()
            {
                self.0.local.forget(&owner, &pending.vault_id, key).await?;
            }
        }
        Ok(())
    }
}
