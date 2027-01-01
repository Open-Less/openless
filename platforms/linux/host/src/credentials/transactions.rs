//! The wallet and the metadata file cannot participate in one OS transaction.
//! Persist an intent before each native effect and never replay it on startup.
//! While an intent is unresolved, explicit reads consult the wallet and blank
//! channel cleanup cannot discard its identity. Only a confirmed write or
//! removal clears the intent.

use super::*;
use std::io::Write;
use uuid::Uuid;

/// The physical account is fixed by one metadata snapshot. Legacy JSON
/// objects and generation-tagged JSON arrays have disjoint encodings.
#[derive(Clone, Copy)]
pub(super) struct WalletKey<'a> {
    pub(super) key: &'a CredentialKey,
    pub(super) generation: Option<Uuid>,
}

impl WalletKey<'_> {
    fn is_github_token(self) -> bool {
        self.key.namespace == CredentialNamespace::Marketplace
            && self.key.provider_id.is_none()
            && self.key.account == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
    }

    pub(super) fn account(self) -> Result<String, BackendError> {
        match self.generation {
            Some(generation) => serde_json::to_string(&(generation, self.key)),
            None => serde_json::to_string(self.key),
        }
        .map_err(|_| BackendError::new(BackendErrorCode::Internal, "Invalid credential identity"))
    }
}

pub(super) trait Wallet {
    fn read_key(&self, key: WalletKey<'_>) -> Result<Option<SecretValue>, BackendError>;
    fn write_key(
        &self,
        key: WalletKey<'_>,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError>;
}

impl Wallet for crate::secret_backend::SecretBackend {
    fn read_key(&self, key: WalletKey<'_>) -> Result<Option<SecretValue>, BackendError> {
        let account = key.account()?;
        if key.is_github_token() {
            return self.read_protected(ProtectedAccount::GithubToken(&account));
        }
        self.read(KEYRING_SERVICE, &account)
    }

    fn write_key(
        &self,
        key: WalletKey<'_>,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let account = key.account()?;
        if key.is_github_token() {
            return self.write_protected(ProtectedAccount::GithubToken(&account), value);
        }
        self.write(KEYRING_SERVICE, &account, value)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pending {
    pub(super) key: CredentialKey,
    present: bool,
}

impl PersistedCredentialMetadata {
    pub(super) fn wallet_key<'a>(&self, key: &'a CredentialKey) -> WalletKey<'a> {
        WalletKey {
            key,
            generation: self.provider_generation.filter(|_| sync_key(key)),
        }
    }

    fn confirm(&mut self, key: CredentialKey, present: bool) {
        self.uncertain_keys.retain(|entry| entry.key != key);
        if !present {
            self.keys.retain(|entry| entry != &key);
        } else if !self.keys.contains(&key) {
            self.keys.push(key);
        }
    }

    pub(super) fn resolve_omni_key(&self, mut key: CredentialKey) -> CredentialKey {
        if key.namespace == CredentialNamespace::Omni && key.provider_id.is_none() {
            key.provider_id = non_empty(self.metadata.active_provider(ProviderSlot::Omni));
        }
        key
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn occupied(&self, key: &CredentialKey) -> bool {
        let mut entries = self
            .keys
            .iter()
            .chain(self.uncertain_keys.iter().map(|entry| &entry.key));
        let Some(id) = key.provider_id.as_deref() else {
            return entries.any(|candidate| candidate == key);
        };
        let managed = match key.namespace {
            CredentialNamespace::Asr => self
                .metadata
                .list_channels(ChannelKind::Asr)
                .iter()
                .any(|channel| channel.id == id),
            CredentialNamespace::Llm => self
                .metadata
                .list_channels(ChannelKind::Llm)
                .iter()
                .any(|channel| channel.id == id),
            CredentialNamespace::Omni => self.metadata.active_provider(ProviderSlot::Omni) == id,
            _ => false,
        };
        managed
            || entries.any(|candidate| {
                candidate.namespace == key.namespace && candidate.provider_id == key.provider_id
            })
    }

    pub(super) fn channel_keys(
        &self,
        namespace: CredentialNamespace,
        id: &str,
    ) -> Vec<CredentialKey> {
        let mut keys = Vec::new();
        for key in self
            .keys
            .iter()
            .chain(self.uncertain_keys.iter().map(|entry| &entry.key))
        {
            if key.namespace == namespace
                && key.provider_id.as_deref() == Some(id)
                && !keys.contains(key)
            {
                keys.push(key.clone());
            }
        }
        keys
    }

    fn persist(&self, path: &Path) -> Result<(), BackendError> {
        let parent = path.parent().ok_or_else(metadata_error)?;
        std::fs::create_dir_all(parent).map_err(|_| metadata_error())?;
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| metadata_error())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| metadata_error())?;
        staged
            .write_all(&bytes)
            .and_then(|()| staged.as_file().sync_all())
            .map_err(|_| metadata_error())?;
        staged.persist(path).map_err(|_| metadata_error())?;
        // After rename the published value must match the visible file even if
        // the filesystem cannot confirm crash durability.
        std::fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| unknown())
    }
}

fn metadata_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "Could not save Linux credential metadata.",
    )
}

pub(super) fn unknown() -> BackendError {
    BackendError::new(
        BackendErrorCode::OutcomeUnknown,
        "A credential change could not be confirmed. Check the saved value before continuing.",
    )
}

impl LinuxCredentialStore {
    pub(super) fn snapshot(&self) -> Result<Arc<PersistedCredentialMetadata>, BackendError> {
        let _reader = self.access.try_read_for(ACCESS_WAIT).ok_or_else(busy)?;
        Ok(self
            .state
            .lock()
            .expect("credential metadata lock poisoned")
            .clone())
    }

    pub(super) fn ensure_current(
        &self,
        expected: &Arc<PersistedCredentialMetadata>,
    ) -> Result<(), BackendError> {
        if Arc::ptr_eq(expected, &self.snapshot()?) {
            Ok(())
        } else {
            Err(busy())
        }
    }

    pub(super) fn update_metadata<T>(
        &self,
        update: impl FnOnce(&mut PersistedCredentialMetadata) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        self.update_metadata_if_changed(|state| update(state).map(|value| (value, true)))
            .map(|(value, _)| value)
    }

    pub(super) fn update_metadata_if_changed<T>(
        &self,
        update: impl FnOnce(&mut PersistedCredentialMetadata) -> Result<(T, bool), BackendError>,
    ) -> Result<(T, bool), BackendError> {
        let _writer = self.access.try_write_for(ACCESS_WAIT).ok_or_else(busy)?;
        let mut next = self
            .state
            .lock()
            .expect("credential metadata lock poisoned")
            .as_ref()
            .clone();
        let (result, changed) = update(&mut next)?;
        if !changed {
            return Ok((result, false));
        }
        let commit = next.persist(&self.metadata_path);
        if commit.is_ok()
            || commit
                .as_ref()
                .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
        {
            *self
                .state
                .lock()
                .expect("credential metadata lock poisoned") = Arc::new(next);
        }
        commit?;
        Ok((result, true))
    }

    pub(super) fn read_with(
        &self,
        key: CredentialKey,
        read: impl FnOnce(WalletKey<'_>) -> Result<Option<SecretValue>, BackendError>,
    ) -> Result<Option<SecretValue>, BackendError> {
        let state = self.snapshot()?;
        let key = state.resolve_omni_key(key);
        let pending = state.uncertain_keys.iter().find(|entry| entry.key == key);
        if pending.is_none() && !state.keys.contains(&key) {
            return Ok(None);
        }
        // Only an interrupted key needs coordination with a writer. Verify
        // the observed direction without resending the original command.
        let _recovery = pending
            .map(|_| self.wallet_writer.try_lock().ok_or_else(busy))
            .transpose()?;
        let value = read(state.wallet_key(&key))?;
        self.ensure_current(&state)?;
        if let Some(intent) = pending {
            if intent.present == value.is_some() {
                let tracked = sync_key(&key);
                let sync_mutation =
                    sync::SyncMutation::begin_recovery_confirmation(&self.sync_gate, tracked)?;
                let commit = self.update_metadata(|next| {
                    sync_mutation.ensure_binding_stable()?;
                    next.confirm(key, intent.present);
                    Ok(())
                });
                let origin = if tracked {
                    openless_core::credentials::ChangeOrigin::User
                } else {
                    openless_core::credentials::ChangeOrigin::LocalOnly
                };
                sync_mutation.finish_result(commit, origin)?;
            }
            Ok(value)
        } else {
            committed_secret(value).map(Some)
        }
    }

    pub(super) fn wallet_transaction(&self) -> Result<WalletTransaction<'_>, BackendError> {
        let writer = self
            .wallet_writer
            .try_lock_for(VAULT_OPERATION_TIMEOUT + ACCESS_WAIT)
            .ok_or_else(busy)?;
        Ok(WalletTransaction {
            store: self,
            _writer: writer,
        })
    }

    pub(super) fn store_key(
        &self,
        key: CredentialKey,
        value: Option<SecretValue>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let store = self.clone();
        blocking(move || {
            store.store_key_with(key, value, |actual, value| {
                store.secrets.write_key(actual, value)
            })
        })
    }

    pub(super) fn store_key_with(
        &self,
        key: CredentialKey,
        value: Option<SecretValue>,
        change: impl FnOnce(WalletKey<'_>, Option<&SecretValue>) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        let transaction = self.wallet_transaction()?;
        let sync_mutation = sync::SyncMutation::begin_if(&self.sync_gate, sync::may_affect_sync(&key))?;
        let mut resolved_sync = false;
        let outcome = transaction.apply_checked(
            key,
            value.is_some(),
            &sync_mutation,
            false,
            |resolved| resolved_sync = sync_key(resolved),
            |actual| change(actual, value.as_ref()),
        );
        let origin = if resolved_sync {
            openless_core::credentials::ChangeOrigin::User
        } else {
            openless_core::credentials::ChangeOrigin::LocalOnly
        };
        sync_mutation.finish_result(outcome, origin)
    }
}

/// Serializes changing a wallet value with publishing its metadata. Neither
/// list operations nor a slow read-only export holds this guard.
pub(super) struct WalletTransaction<'a> {
    store: &'a LinuxCredentialStore,
    _writer: parking_lot::MutexGuard<'a, ()>,
}

impl WalletTransaction<'_> {
    #[cfg(test)]
    pub(super) fn apply(
        &self,
        key: CredentialKey,
        present: bool,
        change: impl FnOnce(WalletKey<'_>) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        let sync_mutation = sync::SyncMutation::untracked(&self.store.sync_gate);
        self.apply_checked(key, present, &sync_mutation, false, |_| (), change)
    }

    pub(super) fn apply_checked(
        &self,
        key: CredentialKey,
        present: bool,
        sync_mutation: &sync::SyncMutation<'_>,
        prior_committed: bool,
        on_resolved: impl FnOnce(&CredentialKey),
        change: impl FnOnce(WalletKey<'_>) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        let (key, generation, previous) = self.store.update_metadata(|state| {
            sync_mutation.binding_lost_error(prior_committed)?;
            let key = state.resolve_omni_key(key);
            let previous = state
                .uncertain_keys
                .iter()
                .position(|entry| entry.key == key)
                .map(|index| state.uncertain_keys.remove(index));
            state.uncertain_keys.push(Pending {
                key: key.clone(),
                present,
            });
            let generation = state.wallet_key(&key).generation;
            Ok((key, generation, previous))
        })?;
        on_resolved(&key);

        let result = change(WalletKey {
            key: &key,
            generation,
        });
        if result
            .as_ref()
            .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
        {
            return result;
        }
        self.store
            .update_metadata(|state| {
                sync_mutation.ensure_binding_stable()?;
                if result.is_ok() {
                    state.confirm(key, present);
                } else {
                    state.uncertain_keys.retain(|entry| entry.key != key);
                    state.uncertain_keys.extend(previous);
                }
                Ok(())
            })
            .map_err(|_| unknown())?;
        result
    }
}
