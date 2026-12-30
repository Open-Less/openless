use openless_core::omni::realtime_options::RealtimeOptions;
mod disk;
mod sync;
#[cfg(test)]
mod tests;
pub use disk::CredentialRoots;
use disk::{Crypto, Disk, JavaCrypto, MigrationAction, ResolvedVault};
use futures_util::future::BoxFuture;
use openless_core::{
    credentials::*, BackendError, BackendErrorCode, CredentialsStatus, UserPreferences,
};
use serde_json::{json, Value};
#[cfg(test)]
use std::path::Path;
use std::sync::{Arc, Mutex};
use zeroize::Zeroize;

fn failure() -> BackendError {
    disk::error()
}
fn unsupported<T>() -> Result<T, BackendError> {
    Err(disk::unsupported())
}
fn invalid() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        "invalid provider credential field or channel",
    )
}
fn gate_error(error: openless_core::local_documents::DocumentError) -> BackendError {
    use openless_core::local_documents::DocumentError;
    if matches!(
        error,
        DocumentError::SourceChanged | DocumentError::RuntimeBusy
    ) {
        BackendError::new(
            BackendErrorCode::Busy,
            "credential transaction is busy with secure synchronization",
        )
    } else {
        BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            "credential transaction requires secure recovery",
        )
    }
}
fn uncertain_commit_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::OutcomeUnknown,
        "v2 credential commit outcome is uncertain; verified recovery retained",
    )
}
struct Root(Value);
impl Drop for Root {
    fn drop(&mut self) {
        fn wipe(v: &mut Value) {
            match v {
                Value::String(s) => s.zeroize(),
                Value::Array(a) => a.iter_mut().for_each(wipe),
                Value::Object(m) => m.values_mut().for_each(wipe),
                _ => {}
            }
        }
        wipe(&mut self.0)
    }
}
fn default_root() -> Result<Root, BackendError> {
    let root = json!({"version":2,"active":{"asr":"volcengine","llm":"ark"},"providers":{"asr":{},"llm":{}},"omni":{"active":"custom","providers":{}}});
    validate_root(&root)?;
    Ok(Root(root))
}
enum CommitState {
    Ready,
    Uncertain,
}

struct Storage {
    disk: Disk,
    operation: Mutex<CommitState>,
    gate: Mutex<Option<Arc<SyncWriteGate>>>,
}
impl Storage {
    fn read_resolved(&self) -> Result<Option<ResolvedVault>, BackendError> {
        self.disk.resolve()
    }
    fn has_local_migration_work(&self) -> Result<bool, BackendError> {
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let _file_lock = self.disk.lock_shared()?;
        self.disk.has_local_migration_work()
    }
    fn inspect<T>(
        &self,
        read: impl FnOnce(&Value) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let _file_lock = self.disk.lock_shared()?;
        let root = match self.read_resolved()? {
            Some(resolved) => resolved.root,
            None => default_root()?,
        };
        read(&root.0)
    }
    /// Pure local credential migration/promotion (legacy base64, `.legacy.tmp`, `.json.tmp`,
    /// trusted app-private legacy roots, and interrupted `.json.pending`).
    ///
    /// Decoupled from `SyncWriteGate::begin_mutation()` so local migration failures never leave
    /// persistent `incomplete_mutations` orphans in `encrypted-sync/generation.json`, while
    /// `gate.try_exclusive()` + `operation` + cross-process `flock(LOCK_EX)` still prevent any
    /// concurrent overlap with business mutations or recovery-fenced states.
    fn migrate_legacy_if_needed(&self) -> Result<(), BackendError> {
        let _exclusive = match self.gate.lock().map_err(|_| failure())?.clone() {
            Some(gate) => match gate.try_exclusive() {
                Ok(permit) => permit,
                Err(
                    openless_core::local_documents::DocumentError::RecoveryRequired
                    | openless_core::local_documents::DocumentError::SourceChanged
                    | openless_core::local_documents::DocumentError::RuntimeBusy,
                ) => return Ok(()),
                Err(error) => return Err(gate_error(error)),
            },
            None => return Ok(()),
        };
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let _file_lock = self.disk.lock_exclusive()?;
        let Some(resolved) = self.read_resolved()? else {
            return Ok(());
        };
        self.complete_migration(&resolved)
    }

    /// Promote or copy the same logical data before accepting user edits.
    /// An interrupted migration can then compare the old and new roots exactly.
    fn complete_migration(&self, resolved: &ResolvedVault) -> Result<(), BackendError> {
        let mut changed = false;
        match resolved.action {
            MigrationAction::None => Ok(()),
            MigrationAction::PromotePending => {
                self.disk.recover_pending(&resolved.cleanup, &mut changed)
            }
            MigrationAction::CleanupOnly => self.disk.finalize_v2_and_cleanup(&resolved.cleanup),
            MigrationAction::RewriteV2 => {
                let plaintext = zeroize::Zeroizing::new(
                    serde_json::to_vec(&resolved.root.0).map_err(|_| failure())?,
                );
                self.disk
                    .persist(&plaintext, &resolved.cleanup, &mut changed)
            }
        }
    }

    /// Sync metadata failures alone do not invalidate local credentials. An
    /// ambiguous disk commit must be reconciled before the next write.
    fn ensure_mutation_allowed(
        state: &CommitState,
        gate: &SyncWriteGate,
    ) -> Result<(), BackendError> {
        use openless_core::local_documents::DocumentError;
        use openless_core::local_store::GateRecoveryState;
        if matches!(state, CommitState::Uncertain) {
            return Err(uncertain_commit_error());
        }
        match gate.recovery_state().map_err(gate_error)? {
            GateRecoveryState::PendingRestore(_) => {
                Err(gate_error(DocumentError::RecoveryRequired))
            }
            GateRecoveryState::SyncMetadataDirty {
                incomplete_mutations,
                ..
            } if incomplete_mutations > 0 => Err(gate_error(DocumentError::RecoveryRequired)),
            GateRecoveryState::Clean
            | GateRecoveryState::SyncMetadataDirty { .. }
            | GateRecoveryState::Quarantined(_) => Ok(()),
        }
    }

    fn mutate<T>(
        &self,
        change: impl FnOnce(&mut Value) -> Result<(T, bool), BackendError>,
    ) -> Result<T, BackendError> {
        let gate = self
            .gate
            .lock()
            .map_err(|_| failure())?
            .clone()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "credential sync gate is not bound",
                )
            })?;
        // Acquire both locks before writing any mutation journal. Failing to
        // open the lock file cannot leave an orphaned Core mutation.
        let mut state = self.operation.lock().map_err(|_| failure())?;
        let _file_lock = self.disk.lock_exclusive()?;
        Self::ensure_mutation_allowed(&state, &gate)?;
        let mut root = match self.read_resolved()? {
            Some(resolved) => {
                if resolved.action != MigrationAction::None {
                    let _exclusive = gate.try_exclusive().map_err(gate_error)?;
                    self.complete_migration(&resolved)?;
                }
                resolved.root
            }
            None => default_root()?,
        };
        let (result, changed) = change(&mut root.0)?;
        if !changed {
            return Ok(result);
        }
        validate_root(&root.0)?;
        let plaintext =
            zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
        let permit = gate.begin_mutation().map_err(gate_error)?;
        let mut durable_changed = false;
        match self.disk.persist(&plaintext, &[], &mut durable_changed) {
            Ok(()) => {
                permit.commit(ChangeOrigin::User).map_err(gate_error)?;
                Ok(result)
            }
            Err(error) if !durable_changed => {
                permit.abort_unmodified().map_err(gate_error)?;
                Err(error)
            }
            Err(_) => {
                *state = CommitState::Uncertain;
                Err(uncertain_commit_error())
            }
        }
    }
    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> Result<SyncCredentials, BackendError> {
        let gate = self
            .gate
            .lock()
            .map_err(|_| failure())?
            .clone()
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "credential sync gate is not bound",
                )
            })?;
        if !permit.belongs_to(&gate) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "credential sync permit belongs to a different gate",
            ));
        }
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let _file_lock = self.disk.lock_shared()?;
        let root = match self.read_resolved()? {
            Some(resolved) => resolved.root,
            None => default_root()?,
        };
        export_sync_credentials_root(&root.0)
    }
    fn bind(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        let mut current = self.gate.lock().map_err(|_| failure())?;
        if let Some(current) = current.as_ref() {
            if !Arc::ptr_eq(current, &gate) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "credential vault has a different sync gate",
                ));
            }
        } else {
            *current = Some(gate)
        }
        Ok(())
    }
}
fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async move {
        tokio::task::spawn_blocking(work).await.map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "credential worker failed")
        })?
    })
}
#[derive(Clone)]
struct LocalModels {
    store: Arc<openless_core::ModelStore>,
    runtime: Arc<dyn openless_core::ModelRuntimeAdapter>,
}
#[derive(Clone)]
pub struct AndroidCredentials {
    storage: Arc<Storage>,
    directory: CredentialDirectory,
    mutations: Arc<tokio::sync::Mutex<()>>,
    models: Arc<Mutex<Option<LocalModels>>>,
}
impl AndroidCredentials {
    pub fn bind_local_models(
        &self,
        store: Arc<openless_core::ModelStore>,
        runtime: Arc<dyn openless_core::ModelRuntimeAdapter>,
    ) -> Result<(), BackendError> {
        let mut binding = self.models.lock().map_err(|_| disk::error())?;
        if binding.is_some() {
            return Err(disk::error());
        }
        *binding = Some(LocalModels { store, runtime });
        Ok(())
    }
    pub fn with_roots(roots: CredentialRoots) -> Self {
        Self::with_roots_and_crypto(roots, Arc::new(JavaCrypto))
    }
    #[cfg(test)]
    fn with_crypto(data: &Path, crypto: Arc<dyn Crypto>) -> Self {
        Self::with_roots_and_crypto(CredentialRoots::primary_only(data.to_path_buf()), crypto)
    }
    fn with_roots_and_crypto(roots: CredentialRoots, crypto: Arc<dyn Crypto>) -> Self {
        let storage = Arc::new(Storage {
            disk: Disk::new(roots, crypto),
            operation: Mutex::new(CommitState::Ready),
            gate: Mutex::new(None),
        });
        Self {
            directory: CredentialDirectory::new(storage.clone()),
            storage,
            mutations: Arc::new(tokio::sync::Mutex::new(())),
            models: Arc::new(Mutex::new(None)),
        }
    }
}
impl AndroidCredentials {
    fn mutation<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let mutations = self.mutations.clone();
        Box::pin(async move {
            let lease = mutations.lock_owned().await;
            run(move || {
                let _lease = lease;
                work()
            })
            .await
        })
    }
    fn read_after_legacy_migration<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Value) -> Result<T, BackendError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let storage = self.storage.clone();
        let mutations = self.mutations.clone();
        Box::pin(async move {
            let needs_migration = run({
                let storage = storage.clone();
                move || storage.has_local_migration_work()
            })
            .await?;
            if needs_migration {
                let lease = mutations.lock_owned().await;
                run(move || {
                    let _lease = lease;
                    storage.migrate_legacy_if_needed()?;
                    storage.inspect(read)
                })
                .await
            } else {
                run(move || storage.inspect(read)).await
            }
        })
    }
}
impl CredentialMetadataStore for Storage {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        let result = self.inspect(metadata);
        Box::pin(async move { result })
    }
    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.mutate(move |root| {
            if metadata.revision()
                != root["metadata_revision"]
                    .as_u64()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(failure)?
            {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "credential metadata revision changed",
                ));
            }
            for (kind, name) in [(ChannelKind::Asr, "asr"), (ChannelKind::Llm, "llm")] {
                let mut previous = match object(root, "providers")?.remove(name) {
                    Some(Value::Object(entries)) => entries,
                    None | Some(Value::Null) => serde_json::Map::new(),
                    _ => return Err(failure()),
                };
                let mut updated = serde_json::Map::new();
                for channel in metadata.list_channels(kind) {
                    let mut entry = match previous.remove(&channel.id) {
                        Some(Value::Object(entry)) => entry,
                        None => serde_json::Map::new(),
                        _ => return Err(failure()),
                    };
                    entry.insert("providerType".into(), json!(channel.provider_type));
                    entry.insert("displayName".into(), json!(channel.name));
                    entry.insert("order".into(), json!(channel.order));
                    entry.insert("enabled".into(), json!(channel.enabled));
                    match channel.last_test {
                        Some(test) => {
                            entry.insert("lastTest".into(), json!(test));
                        }
                        None => {
                            entry.remove("lastTest");
                        }
                    }
                    updated.insert(channel.id, Value::Object(entry));
                }
                drop(Root(Value::Object(previous)));
                object(root, "providers")?.insert(name.into(), Value::Object(updated));
            }
            object(root, "active")?.insert(
                "asr".into(),
                json!(metadata.selected_provider(ProviderSlot::Asr)),
            );
            object(root, "active")?.insert(
                "llm".into(),
                json!(metadata.selected_provider(ProviderSlot::Llm)),
            );
            object(root, "omni")?.insert(
                "active".into(),
                json!(metadata.active_provider(ProviderSlot::Omni)),
            );
            root["metadata_revision"] = json!(metadata.revision());
            Ok(((), true))
        });
        Box::pin(async move { result })
    }
    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let result = self.inspect(|root| {
            let entry = &root["providers"][group(kind)][&id];
            Ok(entry.as_object().is_some_and(|entry| {
                entry.iter().any(|(key, value)| {
                    !matches!(
                        key.as_str(),
                        "providerType" | "order" | "enabled" | "lastTest"
                    ) && !(kind == ChannelKind::Llm && key == "polishContextWindowMinutes")
                        && !value.is_null()
                        && value.as_str().is_none_or(|s| !s.is_empty())
                })
            }))
        });
        Box::pin(async move { result })
    }
}
impl CredentialStore for AndroidCredentials {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        self.storage.bind(gate)
    }
    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let storage = self.storage.clone();
        run(move || storage.inspect(export_sync_credentials_root))
    }
    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let storage = self.storage.clone();
        let permit = permit.clone();
        run(move || storage.export_sync_credentials(&permit))
    }
    fn replace_sync_credentials(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let storage = self.storage.clone();
        let permit = permit.clone();
        run(move || storage.replace(snapshot, &permit))
    }
    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let storage = self.storage.clone();
        run(move || storage.disk.protected_read(account.as_str()))
    }
    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let storage = self.storage.clone();
        run(move || {
            storage
                .disk
                .protected_update(account.as_str(), Some(value.expose_secret()))
        })
    }
    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let storage = self.storage.clone();
        run(move || storage.disk.protected_update(account.as_str(), None))
    }
    fn status(
        &self,
        prefs: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let models = match self.models.lock() {
            Ok(models) => models.clone(),
            Err(_) => return Box::pin(async { Err(disk::error()) }),
        };
        self.read_after_legacy_migration(move |root| {
            status_with_models(root, prefs, models.as_ref())
        })
    }
    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        if sync::github(&key) {
            let storage = self.storage.clone();
            return run(move || storage.disk.protected_read(&key.account));
        }
        self.read_after_legacy_migration(move |root| read_key(root, &key))
    }
    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let storage = self.storage.clone();
        if sync::github(&key) {
            return run(move || {
                storage
                    .disk
                    .protected_update(&key.account, Some(value.expose_secret()))
            });
        }
        self.mutation(move || {
            storage.mutate(|root| write_key(root, &key, Some(value.expose_secret())))
        })
    }
    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        let storage = self.storage.clone();
        if sync::github(&key) {
            return run(move || storage.disk.protected_update(&key.account, None));
        }
        self.mutation(move || storage.mutate(|root| write_key(root, &key, None)))
    }
    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        self.read_after_legacy_migration(move |root| Ok(metadata(root)?.list_channels(kind)))
    }
    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        self.read_after_legacy_migration(move |root| Ok(metadata(root)?.selected_provider(slot)))
    }
    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        if matches!(
            mutation,
            ChannelMutation::ActivateLocalAsr { .. }
                | ChannelMutation::RegisterExperimentalAsr { .. }
        ) || matches!(&mutation,ChannelMutation::Create{provider_type,..}|ChannelMutation::SetProviderType{provider_type,..} if provider_type==openless_core::siwc::PROVIDER_ID)
        {
            return Box::pin(async { unsupported() });
        }
        let directory = self.directory.clone();
        let storage = self.storage.clone();
        let handle = tokio::runtime::Handle::current();
        self.mutation(move || {
            storage.inspect(|root| ensure_mutation_supported(root, &mutation))?;
            handle.block_on(directory.mutate_channel(mutation))
        })
    }
    fn set_active_provider(
        &self,
        _slot: ProviderSlot,
        _id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "standalone provider activation/runtime ownership is not ported",
            ))
        })
    }
}
fn ensure_mutation_supported(root: &Value, mutation: &ChannelMutation) -> Result<(), BackendError> {
    let target = match mutation {
        ChannelMutation::DeleteMatching { kind, target } => Some((*kind, Some(target.id.as_str()))),
        ChannelMutation::RecordMatchingTest { kind, binding, .. } => {
            Some((*kind, Some(binding.channel_id.as_str())))
        }
        ChannelMutation::Rename { kind, id, .. }
        | ChannelMutation::Delete { kind, id }
        | ChannelMutation::DeleteIfBlank { kind, id }
        | ChannelMutation::SetEnabled { kind, id, .. }
        | ChannelMutation::SetProviderType { kind, id, .. }
        | ChannelMutation::RecordTest { kind, id, .. }
        | ChannelMutation::InvalidateTest { kind, id } => Some((*kind, Some(id.as_str()))),
        ChannelMutation::Reorder { kind, .. } | ChannelMutation::InvalidateTests { kind } => {
            Some((*kind, None))
        }
        _ => None,
    };
    if let Some((kind, id)) = target {
        let channels = &root["providers"][group(kind)];
        let unsupported_siwc = if let Some(id) = id {
            channels[id]["providerType"].as_str() == Some(openless_core::siwc::PROVIDER_ID)
        } else {
            channels.as_object().is_some_and(|entries| {
                entries.values().any(|entry| {
                    entry["providerType"].as_str() == Some(openless_core::siwc::PROVIDER_ID)
                })
            })
        };
        if unsupported_siwc {
            return unsupported();
        }
    }
    Ok(())
}
fn group(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Asr => "asr",
        ChannelKind::Llm => "llm",
    }
}
fn object<'a>(
    root: &'a mut Value,
    key: &str,
) -> Result<&'a mut serde_json::Map<String, Value>, BackendError> {
    let map = root.as_object_mut().ok_or_else(failure)?;
    if !map.contains_key(key) || map[key].is_null() {
        map.insert(key.into(), json!({}));
    }
    map.get_mut(key)
        .and_then(Value::as_object_mut)
        .ok_or_else(failure)
}
fn raw_active(root: &Value, slot: ProviderSlot) -> String {
    match slot {
        ProviderSlot::Asr => root["active"]["asr"].as_str().unwrap_or("volcengine"),
        ProviderSlot::Llm => root["active"]["llm"].as_str().unwrap_or("ark"),
        ProviderSlot::Omni => root["omni"]["active"].as_str().unwrap_or("custom"),
    }
    .into()
}
fn channels(root: &Value, kind: ChannelKind) -> Result<Vec<ChannelSummary>, BackendError> {
    let Some(map) = root["providers"][group(kind)].as_object() else {
        return Ok(vec![]);
    };
    map.iter()
        .map(|(id, e)| {
            Ok(ChannelSummary {
                id: id.clone(),
                name: e["displayName"].as_str().unwrap_or("").into(),
                provider_type: e["providerType"].as_str().unwrap_or(id).into(),
                enabled: e["enabled"].as_bool().unwrap_or(true),
                order: e["order"].as_u64().unwrap_or(u32::MAX as u64) as u32,
                last_test: if e["lastTest"].is_null() {
                    None
                } else {
                    Some(serde_json::from_value(e["lastTest"].clone()).map_err(|_| failure())?)
                },
            })
        })
        .collect()
}
fn metadata(root: &Value) -> Result<CredentialMetadata, BackendError> {
    Ok(CredentialMetadata::from_parts(
        channels(root, ChannelKind::Asr)?,
        channels(root, ChannelKind::Llm)?,
        raw_active(root, ProviderSlot::Asr),
        raw_active(root, ProviderSlot::Llm),
        raw_active(root, ProviderSlot::Omni),
        root["metadata_revision"].as_u64().unwrap_or(0),
    ))
}
// Historical Omni configurations could use an empty key for the custom
// channel. Normalize only that identity. Unknown fields participate in
// equality, so two distinct configurations are never silently merged.
fn recover_custom_omni(root: &mut Value) -> Result<(), BackendError> {
    let Some(providers) = root
        .pointer_mut("/omni/providers")
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };
    if !providers.contains_key("") {
        return Ok(());
    }
    for key in ["", "custom"] {
        if let Some(entry) = providers.get_mut(key) {
            let fields = entry.as_object_mut().ok_or_else(failure)?;
            match fields.get("providerType") {
                None | Some(Value::Null) => {}
                Some(Value::String(kind)) if kind.is_empty() || kind == "custom" => {}
                _ => return Err(disk::conflict()),
            }
            fields.insert("providerType".into(), json!("custom"));
        }
    }
    if providers
        .get("custom")
        .is_some_and(|current| current != &providers[""])
    {
        return Err(disk::conflict());
    }
    let recovered = providers.remove("").ok_or_else(failure)?;
    if providers.contains_key("custom") {
        drop(Root(recovered));
    } else {
        providers.insert("custom".into(), recovered);
    }
    if root["omni"]["active"].as_str() == Some("") {
        root["omni"]["active"] = json!("custom");
    }
    Ok(())
}

fn validate_legacy_root(root: &mut Value) -> Result<(), BackendError> {
    if let Some(root_map) = root.as_object_mut() {
        let strip_legacy_marketplace = match root_map.get("marketplace") {
            Some(Value::Null) => true,
            Some(Value::Object(marketplace)) => marketplace.iter().all(|(key, value)| {
                key == "githubAccessToken" && (value.is_string() || value.is_null())
            }),
            _ => false,
        };
        if strip_legacy_marketplace {
            if let Some(Value::Object(mut marketplace)) = root_map.remove("marketplace") {
                if let Some(Value::String(mut token)) = marketplace.remove("githubAccessToken") {
                    token.zeroize();
                }
            }
        }
    }
    validate_root(root)
}
fn export_channel_accounts(
    namespace: SyncNamespace,
    e: &Value,
) -> Result<std::collections::BTreeMap<String, String>, BackendError> {
    let mut accounts = std::collections::BTreeMap::new();
    let pairs: &[(&str, &str)] = match namespace {
        SyncNamespace::Asr => &[
            ("asr.api_key", "apiKey"),
            ("asr.endpoint", "baseURL"),
            ("asr.model", "model"),
            ("asr.vocabulary_id", "vocabularyId"),
            ("asr.advanced_config", "advancedConfig"),
            ("volcengine.app_key", "appKey"),
            ("volcengine.access_key", "accessKey"),
            ("volcengine.resource_id", "resourceId"),
            ("volcengine.service", "volcengineService"),
            ("volcengine.auth_mode", "authMode"),
            ("volcengine.api_key", "volcengineApiKey"),
            ("xfyun.app_id", "xfyunAppId"),
            ("xfyun.api_key", "xfyunApiKey"),
            ("tencent_cloud.app_id", "tencentCloudAppId"),
            ("tencent_cloud.secret_id", "tencentCloudSecretId"),
            ("tencent_cloud.secret_key", "tencentCloudSecretKey"),
        ],
        SyncNamespace::Llm => &[
            ("ark.api_key", "apiKey"),
            ("ark.endpoint", "baseURL"),
            ("ark.model_id", "model"),
            ("ark.request_format", "requestFormat"),
            ("ark.messages_thinking", "messagesThinking"),
            ("ark.max_tokens", "maxTokens"),
            ("ark.thinking_budget", "thinkingBudget"),
            ("ark.service_tier", "serviceTier"),
            (
                openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT,
                "polishContextWindowMinutes",
            ),
        ],
        SyncNamespace::Omni => &[
            ("omni.api_key", "apiKey"),
            ("omni.endpoint", "baseURL"),
            ("omni.model", "model"),
        ],
    };
    for &(account, key) in pairs {
        if let Some(value) = e[key].as_str() {
            if account == openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT
                && value.trim().is_empty()
            {
                continue;
            }
            accounts.insert(account.into(), value.into());
        }
    }
    if matches!(namespace, SyncNamespace::Llm | SyncNamespace::Omni) {
        let temp_account = if namespace == SyncNamespace::Llm {
            "ark.temperature"
        } else {
            "omni.temperature"
        };
        let headers_account = if namespace == SyncNamespace::Llm {
            "ark.extra_headers"
        } else {
            "omni.extra_headers"
        };
        if let Some(temp) = e["temperature"].as_f64() {
            accounts.insert(temp_account.into(), temp.to_string());
        }
        if !e["extraHeaders"].is_null() {
            let ordered: std::collections::BTreeMap<String, String> =
                serde_json::from_value(e["extraHeaders"].clone()).map_err(|_| failure())?;
            accounts.insert(
                headers_account.into(),
                serde_json::to_string(&ordered).map_err(|_| failure())?,
            );
        }
    }
    if namespace == SyncNamespace::Omni && !e["realtimeOptions"].is_null() {
        let options =
            RealtimeOptions::parse(&e["realtimeOptions"].to_string()).map_err(|_| failure())?;
        accounts.insert(
            OMNI_REALTIME_OPTIONS_ACCOUNT.into(),
            serde_json::to_string(&options).map_err(|_| failure())?,
        );
    }
    Ok(accounts)
}
fn export_sync_credentials_root(root: &Value) -> Result<SyncCredentials, BackendError> {
    let meta = metadata(root)?;
    let mut snapshot = SyncCredentials {
        channels: Vec::new(),
        credentials: Vec::new(),
    };
    for (kind, slot, namespace) in [
        (ChannelKind::Asr, ProviderSlot::Asr, SyncNamespace::Asr),
        (ChannelKind::Llm, ProviderSlot::Llm, SyncNamespace::Llm),
    ] {
        let active = meta.selected_provider(slot);
        let Some(entries) = root["providers"][group(kind)].as_object() else {
            continue;
        };
        for (id, e) in entries {
            let enabled = e["enabled"].as_bool().unwrap_or(true);
            snapshot.channels.push(SyncChannel {
                id: id.clone(),
                namespace,
                provider_type: e["providerType"].as_str().unwrap_or(id).into(),
                name: e["displayName"].as_str().unwrap_or("").into(),
                enabled,
                order: e["order"].as_u64().unwrap_or(u32::MAX as u64) as u32,
                active: enabled && id == &active,
                configuration: std::collections::BTreeMap::new(),
            });
            snapshot.credentials.push(SyncCredentialRecord {
                channel_id: id.clone(),
                namespace,
                accounts: export_channel_accounts(namespace, e)?,
            });
        }
    }
    let omni_active = raw_active(root, ProviderSlot::Omni);
    let mut omni_ids: Vec<String> = root["omni"]["providers"]
        .as_object()
        .map(|entries| entries.keys().cloned().collect())
        .unwrap_or_default();
    if !omni_active.is_empty() && !omni_ids.contains(&omni_active) {
        omni_ids.push(omni_active.clone());
    }
    omni_ids.sort();
    for (index, id) in omni_ids.iter().enumerate() {
        let e = &root["omni"]["providers"][id];
        let enabled = e["enabled"].as_bool().unwrap_or(true);
        let order = e["order"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(index as u32);
        snapshot.channels.push(SyncChannel {
            id: id.clone(),
            namespace: SyncNamespace::Omni,
            provider_type: id.clone(),
            name: e["displayName"].as_str().unwrap_or("").into(),
            enabled,
            order,
            active: enabled && id == &omni_active,
            configuration: std::collections::BTreeMap::new(),
        });
        snapshot.credentials.push(SyncCredentialRecord {
            channel_id: id.clone(),
            namespace: SyncNamespace::Omni,
            accounts: export_channel_accounts(SyncNamespace::Omni, e)?,
        });
    }
    snapshot
        .channels
        .sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
    snapshot
        .credentials
        .sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));
    snapshot.validate()?;
    Ok(snapshot)
}
fn validate_root(root: &Value) -> Result<(), BackendError> {
    if !root.is_object() || !matches!(root.get("version").and_then(Value::as_u64), Some(1 | 2)) {
        return Err(failure());
    }
    if root
        .get("marketplace")
        .is_some_and(|v| !v.is_null() && v.as_object().is_none_or(|v| !v.is_empty()))
    {
        return unsupported();
    }
    for name in ["active", "providers", "omni"] {
        if !root[name].is_null() && !root[name].is_object() {
            return Err(failure());
        }
    }
    for name in ["asr", "llm"] {
        if !root["active"][name].is_null() && !root["active"][name].is_string() {
            return Err(failure());
        }
        let entries = &root["providers"][name];
        if !entries.is_null() && !entries.is_object() {
            return Err(failure());
        }
        if let Some(entries) = entries.as_object() {
            for (id, e) in entries {
                if id.trim().is_empty() || !e.is_object() {
                    return Err(failure());
                }
                validate_metadata(e)?;
            }
        }
    }
    if !root["omni"]["active"].is_null() && !root["omni"]["active"].is_string() {
        return Err(failure());
    }
    if !root["omni"]["providers"].is_null() && !root["omni"]["providers"].is_object() {
        return Err(failure());
    }
    if let Some(entries) = root["omni"]["providers"].as_object() {
        for (id, e) in entries {
            if id.trim().is_empty() || !e.is_object() {
                return Err(failure());
            }
            validate_metadata(e)?;
        }
    }
    if !root["metadata_revision"].is_null() && root["metadata_revision"].as_u64().is_none() {
        return Err(failure());
    }
    Ok(())
}
fn validate_metadata(e: &Value) -> Result<(), BackendError> {
    for name in [
        "apiKey",
        "baseURL",
        "model",
        "appKey",
        "accessKey",
        "resourceId",
        "authMode",
        "volcengineService",
        "volcengineApiKey",
        "vocabularyId",
        "advancedConfig",
        "xfyunAppId",
        "xfyunApiKey",
        "tencentCloudAppId",
        "tencentCloudSecretId",
        "tencentCloudSecretKey",
        "requestFormat",
        "messagesThinking",
        "maxTokens",
        "thinkingBudget",
        "serviceTier",
        "polishContextWindowMinutes",
    ] {
        if !e[name].is_null() && !e[name].is_string() {
            return Err(failure());
        }
    }
    if !e["temperature"].is_null() && e["temperature"].as_f64().is_none_or(|v| !v.is_finite()) {
        return Err(failure());
    }
    if !e["realtimeOptions"].is_null() {
        RealtimeOptions::parse(&e["realtimeOptions"].to_string()).map_err(|_| failure())?;
    }
    if !e["extraHeaders"].is_null() {
        let _: std::collections::BTreeMap<String, String> =
            serde_json::from_value(e["extraHeaders"].clone()).map_err(|_| failure())?;
    }
    for name in ["providerType", "displayName"] {
        if !e[name].is_null() && !e[name].is_string() {
            return Err(failure());
        }
    }
    if e["providerType"]
        .as_str()
        .is_some_and(|s| s.trim().is_empty())
    {
        return Err(failure());
    }
    if !e["enabled"].is_null() && !e["enabled"].is_boolean() {
        return Err(failure());
    }
    if !e["order"].is_null() && e["order"].as_u64().is_none_or(|n| n > u32::MAX as u64) {
        return Err(failure());
    }
    if !e["lastTest"].is_null() {
        let _: ChannelTestSummary =
            serde_json::from_value(e["lastTest"].clone()).map_err(|_| failure())?;
    }
    Ok(())
}
fn field(key: &CredentialKey) -> Result<&'static str, BackendError> {
    use CredentialNamespace::*;
    Ok(match (key.namespace, key.account.as_str()) {
        (Asr, "asr.api_key") | (Llm, "ark.api_key") | (Omni, "omni.api_key") => "apiKey",
        (Asr, "asr.endpoint") | (Llm, "ark.endpoint") | (Omni, "omni.endpoint") => "baseURL",
        (Asr, "asr.model") | (Llm, "ark.model_id") | (Omni, "omni.model") => "model",
        (Asr, "volcengine.app_key") => "appKey",
        (Asr, "volcengine.access_key") => "accessKey",
        (Asr, "volcengine.resource_id") => "resourceId",
        (Asr, "volcengine.service") => "volcengineService",
        (Asr, "volcengine.auth_mode") => "authMode",
        (Asr, "volcengine.api_key") => "volcengineApiKey",
        (Asr, "asr.vocabulary_id") => "vocabularyId",
        (Asr, "asr.advanced_config") => "advancedConfig",
        (Asr, "xfyun.app_id") => "xfyunAppId",
        (Asr, "xfyun.api_key") => "xfyunApiKey",
        (Asr, "tencent_cloud.app_id") => "tencentCloudAppId",
        (Asr, "tencent_cloud.secret_id") => "tencentCloudSecretId",
        (Asr, "tencent_cloud.secret_key") => "tencentCloudSecretKey",
        (Llm, "ark.extra_headers") | (Omni, "omni.extra_headers") => "extraHeaders",
        (Omni, openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT) => "realtimeOptions",
        (Llm, "ark.temperature") | (Omni, "omni.temperature") => "temperature",
        (Llm, "ark.request_format") => "requestFormat",
        (Llm, "ark.messages_thinking") => "messagesThinking",
        (Llm, "ark.max_tokens") => "maxTokens",
        (Llm, "ark.thinking_budget") => "thinkingBudget",
        (Llm, "ark.service_tier") => "serviceTier",
        (Llm, openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT) => "polishContextWindowMinutes",
        _ => return unsupported(),
    })
}
fn target(root: &Value, key: &CredentialKey) -> Result<(ProviderSlot, String), BackendError> {
    let slot = match key.namespace {
        CredentialNamespace::Asr => ProviderSlot::Asr,
        CredentialNamespace::Llm => ProviderSlot::Llm,
        CredentialNamespace::Omni => ProviderSlot::Omni,
        _ => return unsupported(),
    };
    let id = key
        .provider_id
        .clone()
        .unwrap_or(metadata(root)?.selected_provider(slot));
    if id.trim().is_empty() {
        return Err(invalid());
    }
    Ok((slot, id))
}
fn entry<'a>(root: &'a Value, slot: ProviderSlot, id: &str) -> &'a Value {
    match slot {
        ProviderSlot::Asr => &root["providers"]["asr"][id],
        ProviderSlot::Llm => &root["providers"]["llm"][id],
        ProviderSlot::Omni => &root["omni"]["providers"][id],
    }
}
fn read_key(root: &Value, key: &CredentialKey) -> Result<Option<SecretValue>, BackendError> {
    if key.namespace == CredentialNamespace::Application {
        let name = match key.account.as_str() {
            "deepseek_suite.config" => "deepseek_suite",
            "web_search.config" => "web_search",
            _ => return unsupported(),
        };
        return match &root[name] {
            Value::Null => Ok(None),
            Value::String(s) => Ok(Some(SecretValue::new(s.clone()))),
            _ => Err(failure()),
        };
    }
    let field = field(key)?;
    let (slot, id) = target(root, key)?;
    let value = &entry(root, slot, &id)[field];
    Ok(match value {
        Value::Null => None,
        Value::String(s)
            if !matches!(field, "temperature" | "extraHeaders" | "realtimeOptions") =>
        {
            Some(SecretValue::new(s.clone()))
        }
        Value::Number(_) if field == "temperature" => Some(SecretValue::new(value.to_string())),
        Value::Object(_) if matches!(field, "extraHeaders" | "realtimeOptions") => {
            Some(SecretValue::new(value.to_string()))
        }
        _ => return Err(failure()),
    })
}
fn write_key(
    root: &mut Value,
    key: &CredentialKey,
    value: Option<&str>,
) -> Result<((), bool), BackendError> {
    let field = field(key)?;
    let (slot, id) = target(root, key)?;
    if slot != ProviderSlot::Omni && entry(root, slot, &id).is_null() {
        return Err(invalid());
    }
    if entry(root, slot, &id)["providerType"].as_str() == Some(openless_core::siwc::PROVIDER_ID) {
        return unsupported();
    }
    let next = match value.filter(|s| !s.is_empty()) {
        None => None,
        Some(value) if field == "realtimeOptions" => {
            Some(json!(RealtimeOptions::parse(value).map_err(|_| invalid())?))
        }
        Some(value)
            if field == "extraHeaders"
                && slot == ProviderSlot::Omni
                && openless_core::provider_rules::is_realtime_omni_provider(&id) =>
        {
            Some(json!(openless_core::omni::realtime_options::parse_headers(
                value
            )
            .map_err(|_| invalid())?))
        }
        Some(value) if field == "extraHeaders" => {
            let headers: std::collections::BTreeMap<String, String> =
                serde_json::from_str(value).map_err(|_| invalid())?;
            if headers.iter().any(|(k, v)| {
                k.trim().is_empty()
                    || k.contains(['\r', '\n'])
                    || v.contains(['\r', '\n'])
                    || matches!(
                        k.trim().to_ascii_lowercase().as_str(),
                        "authorization" | "content-type" | "accept" | "host" | "content-length"
                    )
            }) {
                return Err(invalid());
            }
            Some(json!(headers))
        }
        Some(value) if field == "temperature" => {
            let t: f64 = value.parse().map_err(|_| invalid())?;
            if !t.is_finite() || !(0.0..=2.0).contains(&t) {
                return Err(invalid());
            }
            Some(json!(t))
        }
        Some(value) if key.account == openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT => {
            openless_core::llm_protocol::parse_context_limit(value)?
                .map(|limit| json!(limit.to_string()))
        }
        Some(value) => {
            if openless_core::llm_protocol::CONFIG_ACCOUNTS.contains(&key.account.as_str()) {
                openless_core::llm_protocol::LlmProtocolConfig::default()
                    .apply(&key.account, value)?;
            }
            Some(json!(value))
        }
    };
    let map = match slot {
        ProviderSlot::Asr | ProviderSlot::Llm => {
            let group = if slot == ProviderSlot::Asr {
                "asr"
            } else {
                "llm"
            };
            let providers = object(root, "providers")?;
            let group = providers
                .get_mut(group)
                .and_then(Value::as_object_mut)
                .ok_or_else(failure)?;
            group
                .get_mut(&id)
                .and_then(Value::as_object_mut)
                .ok_or_else(failure)?
        }
        ProviderSlot::Omni => {
            let omni = object(root, "omni")?;
            if !omni.contains_key("providers") {
                omni.insert("providers".into(), json!({}));
            }
            let providers = omni
                .get_mut("providers")
                .and_then(Value::as_object_mut)
                .ok_or_else(failure)?;
            providers
                .entry(id)
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(failure)?
        }
    };
    let changed = map.get(field) != next.as_ref();
    let previous = match next {
        Some(next) => map.insert(field.into(), next),
        None => map.remove(field),
    };
    if let Some(previous) = previous {
        drop(Root(previous));
    }
    Ok(((), changed))
}
fn selected_entry<'a>(root: &'a Value, slot: ProviderSlot, selection: &Selection) -> &'a Value {
    match selection {
        Selection::Active(binding) => entry(root, slot, &binding.channel_id),
        Selection::Disabled { .. } | Selection::Unconfigured => &Value::Null,
    }
}
fn status_with_models(
    root: &Value,
    prefs: UserPreferences,
    models: Option<&LocalModels>,
) -> Result<CredentialsStatus, BackendError> {
    use openless_core::provider_rules::*;
    let meta = metadata(root)?;
    let asr = meta.selection(ProviderSlot::Asr, &prefs.active_asr_provider);
    let llm = meta.selection(ProviderSlot::Llm, &prefs.active_llm_provider);
    let omni = meta.selection(ProviderSlot::Omni, &prefs.active_omni_provider);
    let a = selected_entry(root, ProviderSlot::Asr, &asr);
    let l = selected_entry(root, ProviderSlot::Llm, &llm);
    let o = selected_entry(root, ProviderSlot::Omni, &omni);
    let asr_type = asr.provider_type();
    let llm_type = llm.provider_type();
    let omni_type = omni.provider_type();
    if llm_type == openless_core::siwc::PROVIDER_ID {
        return unsupported();
    }
    let present = |v: &Value, key: &str| v[key].as_str().is_some_and(|s| !s.trim().is_empty());
    let config = CredentialConfiguration {
        asr_api_key: present(a, "apiKey"),
        asr_endpoint: present(a, "baseURL"),
        asr_model: present(a, "model"),
        volcengine_service: a["volcengineService"].as_str().map(str::to_owned),
        volcengine_auth_mode: a["authMode"].as_str().map(str::to_owned),
        volcengine_app_key: present(a, "appKey"),
        volcengine_access_key: present(a, "accessKey"),
        volcengine_api_key: present(a, "volcengineApiKey"),
        volcengine_resource_id: present(a, "resourceId"),
        xfyun_app_id: present(a, "xfyunAppId"),
        xfyun_api_key: present(a, "xfyunApiKey"),
        tencent_cloud_app_id: present(a, "tencentCloudAppId"),
        tencent_cloud_secret_id: present(a, "tencentCloudSecretId"),
        tencent_cloud_secret_key: present(a, "tencentCloudSecretKey"),
        llm_api_key: present(l, "apiKey"),
        llm_endpoint: present(l, "baseURL"),
        llm_api_key_required: api_key_required(
            openless_core::ProviderKind::Llm,
            llm_type,
            l["baseURL"].as_str(),
        ),
        llm_model: present(l, "model"),
        omni_api_key: present(o, "apiKey"),
        omni_realtime_auth_mode: if o["realtimeOptions"].is_null() {
            Default::default()
        } else {
            RealtimeOptions::stored_auth_mode(&o["realtimeOptions"].to_string())
        },
        omni_endpoint: present(o, "baseURL"),
        omni_model: present(o, "model"),
        ..Default::default()
    };
    let local_ready = match (asr_type, models) {
        ("sherpa-onnx-local" | "sherpa-onnx", Some(models))
            if models
                .runtime
                .engine_available(openless_core::LocalAsrRuntime::SherpaOnnx) =>
        {
            let target = openless_core::LocalAsrTarget::parse(
                openless_core::LocalAsrRuntime::SherpaOnnx,
                prefs.sherpa_onnx_model,
            )?;
            models.store.is_installed(&target)?
        }
        _ => false,
    };
    let pipeline_mode = openless_core::shared_types::effective_pipeline_mode(
        prefs.multimodal_pipeline_enabled,
        prefs.pipeline_mode,
    );
    Ok(credentials_status(
        pipeline_mode,
        (asr_type, &config),
        (llm_type, &config),
        (omni_type, &config),
        Some(local_ready),
    ))
}
