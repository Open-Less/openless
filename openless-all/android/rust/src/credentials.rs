//! Existing Android v2 vault + Core-owned channel policy. Never a new plaintext
//! store. Legacy migration/SIWC remain fail-closed; Core owns E2EE restore.
mod disk;
mod sync;
#[cfg(test)]
mod tests;
use disk::{Crypto, Disk, JavaCrypto};
use futures_util::future::BoxFuture;
use openless_core::{
    credentials::*, BackendError, BackendErrorCode, CredentialsStatus, UserPreferences,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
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
fn gate_error(error: openless_core::cloud_sync_e2ee_documents::DocumentError) -> BackendError {
    use openless_core::cloud_sync_e2ee_documents::DocumentError;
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
struct Storage {
    disk: Disk,
    operation: Mutex<()>,
    gate: Mutex<Option<Arc<SyncWriteGate>>>,
}
impl Storage {
    fn root(&self) -> Result<Root, BackendError> {
        let root = match self.disk.read()? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| failure())?,
            None => {
                json!({"version":2,"active":{"asr":"volcengine","llm":"ark"},"providers":{"asr":{},"llm":{}},"omni":{"active":"custom","providers":{}}})
            }
        };
        validate_root(&root)?;
        Ok(Root(root))
    }
    fn inspect<T>(
        &self,
        read: impl FnOnce(&Value) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let root = self.root()?;
        read(&root.0)
    }
    fn mutate<T>(
        &self,
        change: impl FnOnce(&mut Value) -> Result<(T, bool), BackendError>,
    ) -> Result<T, BackendError> {
        // Core gate BEFORE vault mutex, exactly the legacy native lock order.
        // Binding is mandatory: an unbound early worker cannot bypass recovery.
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
        let permit = gate.begin_mutation().map_err(gate_error)?;
        let _operation = self.operation.lock().map_err(|_| failure())?;
        let mut durable_changed = false;
        let prepared = (|| {
            let mut root = self.root()?;
            // Validate the main image too before promoting a pending candidate:
            // an unknown newer main image must never be overwritten by recovery.
            self.disk.validate_main_root(validate_root)?;
            self.disk.recover(&mut durable_changed)?;
            let (result, changed) = change(&mut root.0)?;
            if changed {
                validate_root(&root.0)?;
                let plaintext =
                    zeroize::Zeroizing::new(serde_json::to_vec(&root.0).map_err(|_| failure())?);
                self.disk.persist(&plaintext, &mut durable_changed)?;
            }
            Ok((result, changed))
        })();
        match prepared {
            Ok((result, changed)) => {
                if changed || durable_changed {
                    permit.commit(ChangeOrigin::User).map_err(gate_error)?;
                } else {
                    permit.abort_unmodified().map_err(gate_error)?;
                }
                Ok(result)
            }
            Err(error) => {
                if !durable_changed {
                    permit.abort_unmodified().map_err(gate_error)?;
                    return Err(error);
                }
                // Dropping an uncertain intent intentionally leaves Core fenced.
                // No key reset, deletion of verified recovery, or fake rollback.
                drop(permit);
                Err(BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    "v2 credential commit outcome is uncertain; verified recovery retained",
                ))
            }
        }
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
    // Extends Directory's metadata-only serialization across secret writes too.
    // The owned lease moves into the worker so cancelling an async caller never
    // permits delete-if-blank to race a still-running secret persistence step.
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
    pub fn new(data: &Path) -> Self {
        Self::with_crypto(data, Arc::new(JavaCrypto))
    }
    fn with_crypto(data: &Path, crypto: Arc<dyn Crypto>) -> Self {
        let storage = Arc::new(Storage {
            disk: Disk::new(data.join("credentials.enc.json"), crypto),
            operation: Mutex::new(()),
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
}
impl CredentialMetadataStore for Storage {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        // Metadata storage is only constructed inside an Arc; cheap cloned views
        // share the same operation mutex, sync gate and on-disk image.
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
                // Removed channels may contain secrets; clear their temporary
                // values instead of leaving a cloned plaintext payload behind.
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
                    ) && !value.is_null()
                        && value.as_str().is_none_or(|s| !s.is_empty())
                })
            }))
        });
        Box::pin(async move { result })
    }
}
// CredentialDirectory's storage trait has &self without Arc ownership. Wrap the
// whole directory future on our explicit runtime blocking worker below, so its
// synchronous metadata/Vault substeps never block a Tokio/UI thread.
impl CredentialStore for AndroidCredentials {
    fn supports_device_flow_persistence(&self) -> bool { true }
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        self.storage.bind(gate)
    }
    fn export_sync_credentials_readonly(&self) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        sync::export_readonly(self.storage.clone())
    }
    fn export_sync_credentials(&self, permit: &ExclusivePermit) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        sync::export_exclusive(self.storage.clone(), permit.clone())
    }
    fn replace_sync_credentials(&self, snapshot: SyncCredentials, permit: &ExclusivePermit) -> BoxFuture<'static, Result<(), BackendError>> {
        sync::replace_exclusive(self.storage.clone(), snapshot, permit.clone())
    }
    fn read_sync_secret(&self, account: SyncSecretAccount) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        sync::secret(self.storage.clone(), account, None)
    }
    fn write_sync_secret(&self, account: SyncSecretAccount, value: SecretValue) -> BoxFuture<'static, Result<(), BackendError>> {
        let future = sync::secret(self.storage.clone(), account, Some(Some(value)));
        Box::pin(async move { future.await.map(|_| ()) })
    }
    fn remove_sync_secret(&self, account: SyncSecretAccount) -> BoxFuture<'static, Result<(), BackendError>> {
        let future = sync::secret(self.storage.clone(), account, Some(None));
        Box::pin(async move { future.await.map(|_| ()) })
    }
    fn status(
        &self,
        prefs: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let storage = self.storage.clone();
        let models = self
            .models
            .lock()
            .map(|m| m.clone())
            .map_err(|_| disk::error());
        run(move || {
            let models = models?;
            storage.inspect(|root| status_with_models(root, prefs, models.as_ref()))
        })
    }
    fn read(
        &self,
        key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        if is_pending_login_key(&key) { return sync::pending_oauth(self.storage.clone(), None); }
        if is_github_key(&key) { return sync::oauth(self.storage.clone(), None); }
        let storage = self.storage.clone();
        run(move || storage.inspect(|root| read_key(root, &key)))
    }
    fn write(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if is_pending_login_key(&key) {
            let future = sync::pending_oauth(self.storage.clone(), Some(Some(value)));
            return Box::pin(async move { future.await.map(|_| ()) });
        }
        if is_github_key(&key) {
            let future = sync::oauth(self.storage.clone(), Some(Some(value)));
            return Box::pin(async move { future.await.map(|_| ()) });
        }
        let storage = self.storage.clone();
        self.mutation(move || {
            storage.mutate(|root| write_key(root, &key, Some(value.expose_secret())))
        })
    }
    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        if is_pending_login_key(&key) {
            let future = sync::pending_oauth(self.storage.clone(), Some(None));
            return Box::pin(async move { future.await.map(|_| ()) });
        }
        if is_github_key(&key) {
            let future = sync::oauth(self.storage.clone(), Some(None));
            return Box::pin(async move { future.await.map(|_| ()) });
        }
        let storage = self.storage.clone();
        self.mutation(move || storage.mutate(|root| write_key(root, &key, None)))
    }
    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let storage = self.storage.clone();
        run(move || storage.inspect(|root| Ok(metadata(root)?.list_channels(kind))))
    }
    fn active_provider(
        &self,
        slot: ProviderSlot,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let storage = self.storage.clone();
        run(move || storage.inspect(|root| Ok(metadata(root)?.selected_provider(slot))))
    }
    fn mutate_channel(
        &self,
        mutation: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        // Core has already verified the installed model before requesting Sherpa activation.
        if matches!(mutation, ChannelMutation::RegisterExperimentalAsr { .. })
            || matches!(&mutation, ChannelMutation::ActivateLocalAsr { provider_type, .. }
                if !matches!(provider_type.as_str(), "sherpa-onnx-local" | "sherpa-onnx")) || matches!(&mutation,ChannelMutation::Create{provider_type,..}|ChannelMutation::SetProviderType{provider_type,..} if provider_type==openless_core::siwc::PROVIDER_ID)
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
        slot: ProviderSlot,
        id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if slot != ProviderSlot::Omni {
            return Box::pin(async { unsupported() });
        }
        if !supported_omni(&id) { return Box::pin(async { Err(invalid()) }); }
        let storage = self.storage.clone();
        self.mutation(move || storage.mutate(|root| {
            let omni = object(root, "omni")?;
            let changed = omni.get("active").and_then(Value::as_str) != Some(id.as_str());
            if changed { omni.insert("active".into(), json!(id)); }
            Ok(((), changed))
        }))
    }
}
pub(crate) fn supported_omni(id: &str) -> bool {
    openless_core::provider_rules::provider_descriptor(openless_core::ProviderKind::Omni, id).is_some()
}
fn ensure_mutation_supported(root: &Value, mutation: &ChannelMutation) -> Result<(), BackendError> {
    let target = match mutation {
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
    ] {
        if !e[name].is_null() && !e[name].is_string() {
            return Err(failure());
        }
    }
    if !e["temperature"].is_null() && e["temperature"].as_f64().is_none_or(|v| !v.is_finite()) {
        return Err(failure());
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
        (Llm, "ark.temperature") | (Omni, "omni.temperature") => "temperature",
        (Llm, "ark.request_format") => "requestFormat",
        (Llm, "ark.messages_thinking") => "messagesThinking",
        (Llm, "ark.max_tokens") => "maxTokens",
        (Llm, "ark.thinking_budget") => "thinkingBudget",
        (Llm, "ark.service_tier") => "serviceTier",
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
fn is_pending_login_key(key: &CredentialKey) -> bool {
    key.namespace == CredentialNamespace::Application && key.provider_id.is_none() && key.account == "github.device_flow"
}
fn is_github_key(key: &CredentialKey) -> bool {
    key.namespace == CredentialNamespace::Marketplace && key.provider_id.is_none() && key.account == "github.oauth_token"
}
fn is_custom_sync_key(key: &CredentialKey) -> bool {
    key.namespace == CredentialNamespace::Application && key.provider_id.is_none()
        && key.account == openless_core::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT
}
fn read_key(root: &Value, key: &CredentialKey) -> Result<Option<SecretValue>, BackendError> {
    if is_custom_sync_key(key) {
        return match &root["cloud_sync"]["customToken"] {
            Value::Null => Ok(None),
            Value::String(s) => Ok(Some(SecretValue::new(s.clone()))),
            _ => Err(failure()),
        };
    }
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
        Value::String(s) if field != "temperature" && field != "extraHeaders" => {
            Some(SecretValue::new(s.clone()))
        }
        Value::Number(_) if field == "temperature" => Some(SecretValue::new(value.to_string())),
        Value::Object(_) if field == "extraHeaders" => Some(SecretValue::new(value.to_string())),
        _ => return Err(failure()),
    })
}
fn write_key(
    root: &mut Value,
    key: &CredentialKey,
    value: Option<&str>,
) -> Result<((), bool), BackendError> {
    if is_custom_sync_key(key) {
        let next = value.filter(|v| !v.is_empty()).map_or(Value::Null, |v| json!(v));
        let old = &root["cloud_sync"]["customToken"];
        if *old == next { return Ok(((), false)); }
        if !root["cloud_sync"].is_null() && !root["cloud_sync"].is_object() { return Err(failure()); }
        if let Value::String(old) = &mut root["cloud_sync"]["customToken"] { old.zeroize(); }
        root["cloud_sync"]["customToken"] = next;
        return Ok(((), true));
    }
    let field = field(key)?;
    let (slot, id) = target(root, key)?;
    if slot == ProviderSlot::Omni && !supported_omni(&id) { return Err(invalid()); }
    if slot != ProviderSlot::Omni && entry(root, slot, &id).is_null() {
        return Err(invalid());
    }
    if entry(root, slot, &id)["providerType"].as_str() == Some(openless_core::siwc::PROVIDER_ID) {
        return unsupported();
    }
    let next = match value.filter(|s| !s.is_empty()) {
        None => None,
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
fn status(root: &Value, prefs: UserPreferences) -> Result<CredentialsStatus, BackendError> {
    status_with_models(root, prefs, None)
}
fn status_with_models(
    root: &Value,
    prefs: UserPreferences,
    models: Option<&LocalModels>,
) -> Result<CredentialsStatus, BackendError> {
    use openless_core::provider_rules::*;
    let meta = metadata(root)?;
    let asr = meta.selected_provider(ProviderSlot::Asr);
    let llm = meta.selected_provider(ProviderSlot::Llm);
    let omni = meta.active_provider(ProviderSlot::Omni);
    let a = entry(root, ProviderSlot::Asr, &asr);
    let l = entry(root, ProviderSlot::Llm, &llm);
    let o = entry(root, ProviderSlot::Omni, &omni);
    let present = |v: &Value, key: &str| v[key].as_str().is_some_and(|s| !s.trim().is_empty());
    let asr_type = a["providerType"].as_str().unwrap_or(&asr);
    let llm_type = l["providerType"].as_str().unwrap_or(&llm);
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
        omni_endpoint: present(o, "baseURL"),
        omni_model: present(o, "model"),
        ..Default::default()
    };
    // Credentials and inference use one store/runtime, not a separate guessed
    // path or the mere presence of a local channel. Loading is not required to
    // call a model configured, but a real available engine and installed target are.
    let local = if provider_descriptor(openless_core::ProviderKind::Asr, asr_type)
        .is_some_and(|d| d.auth_requirement == AuthRequirement::None)
    {
        Some(if let Some(models) = models {
            if matches!(asr_type, "sherpa-onnx-local" | "sherpa-onnx")
                && models
                    .runtime
                    .engine_available(openless_core::LocalAsrRuntime::SherpaOnnx)
            {
                let target = openless_core::LocalAsrTarget::parse(
                    openless_core::LocalAsrRuntime::SherpaOnnx,
                    prefs.sherpa_onnx_model.clone(),
                )?;
                models.store.is_installed(&target)?
            } else {
                false
            }
        } else {
            false
        })
    } else {
        None
    };
    if llm_type == openless_core::siwc::PROVIDER_ID {
        return unsupported();
    }
    let llm_configured = llm_configured(llm_type, &config);
    let asr_configured = asr_configured(asr_type, &config, local);
    Ok(CredentialsStatus {
        active_asr_provider: asr,
        active_llm_provider: llm,
        pipeline_mode: openless_core::shared_types::effective_pipeline_mode(
            prefs.multimodal_pipeline_enabled,
            prefs.pipeline_mode,
        ),
        asr_configured,
        llm_configured,
        omni_configured: omni_configured(&omni, &config),
        volcengine_configured: volcengine_configured(&config),
        ark_configured: llm_configured,
    })
}
