mod protected;
mod sync;
use futures_util::future::BoxFuture;
use openless_core::{
    credentials::*, omni::realtime_options::RealtimeOptions, BackendError, BackendErrorCode,
    CredentialsStatus, UserPreferences,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

fn failure(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, e.to_string())
}
fn read_metadata(path: &std::path::Path) -> Result<CredentialMetadata, BackendError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(failure),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(CredentialMetadata::default()),
        Err(e) => Err(failure(e)),
    }
}
type Dirty = Arc<Mutex<HashMap<CredentialKey, Option<SecretValue>>>>;
type Values = Arc<Mutex<HashMap<CredentialKey, SecretValue>>>;
struct DiskMetadata {
    path: PathBuf,
    values: Values,
}
impl CredentialMetadataStore for DiskMetadata {
    fn load_metadata(&self) -> BoxFuture<'static, Result<CredentialMetadata, BackendError>> {
        let path = self.path.clone();
        Box::pin(async move { read_metadata(&path) })
    }
    fn save_metadata(
        &self,
        metadata: CredentialMetadata,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.omni().and_then(|omni| self.save(metadata, &omni));
        Box::pin(async move { result })
    }
    fn channel_has_secrets(
        &self,
        kind: ChannelKind,
        id: String,
    ) -> BoxFuture<'static, Result<bool, BackendError>> {
        let values = self.values.clone();
        Box::pin(async move {
            Ok(values.lock().map_err(failure)?.iter().any(|(key, value)| {
                key.keeps_draft(kind, &id) && !value.expose_secret().is_empty()
            }))
        })
    }
}
pub struct HarmonyCredentials {
    gate: Arc<Mutex<Option<Arc<SyncWriteGate>>>>,
    protected: Arc<protected::Protected>,
    github: Arc<dyn openless_core::siwc::SiwcVault>,
    siwc: Arc<openless_core::siwc::SiwcService>,
    directory: CredentialDirectory,
    metadata: Arc<DiskMetadata>,
    values: Values,
    dirty: Dirty,
    pending_ack: Dirty,
}
impl HarmonyCredentials {
    pub fn new(path: PathBuf) -> Self {
        Self::with_task_spawner(path, Arc::new(openless_core::TokioTaskSpawner))
    }

    pub fn with_task_spawner(
        path: PathBuf,
        task_spawner: Arc<dyn openless_core::TaskSpawner>,
    ) -> Self {
        let values = Arc::new(Mutex::new(HashMap::new()));
        let metadata = Arc::new(DiskMetadata {
            path,
            values: values.clone(),
        });
        Self {
            gate: Default::default(),
            protected: Arc::new(protected::Protected::new(crate::siwc::sync_vault())),
            github: crate::siwc::github_vault(),
            siwc: crate::siwc::service(task_spawner),
            directory: CredentialDirectory::new(metadata.clone()),
            metadata,
            values,
            dirty: Arc::new(Mutex::new(HashMap::new())),
            pending_ack: Default::default(),
        }
    }
}
impl HarmonyCredentials {
    pub fn hydrate(&self, mut key: CredentialKey, value: SecretValue) -> Result<(), BackendError> {
        if key.namespace == CredentialNamespace::Marketplace {
            return Err(failure("protected_account"));
        }
        let legacy_omni = key.namespace == CredentialNamespace::Omni && key.provider_id.is_none();
        if legacy_omni {
            key.provider_id =
                Some(read_metadata(&self.metadata.path)?.active_provider(ProviderSlot::Omni));
        }
        let mut values = self.values.lock().map_err(failure)?;
        if legacy_omni {
            values.entry(key).or_insert(value);
        } else {
            values.insert(key, value);
        }
        Ok(())
    }
    pub fn dirty_records(&self) -> Result<serde_json::Value, BackendError> {
        let writes = self.dirty.lock().map_err(failure)?;
        self.pending_ack
            .lock()
            .map_err(failure)?
            .clone_from(&writes);
        Ok(serde_json::Value::Array(writes.iter().map(|(key,value)|serde_json::json!({
            "account":key.account,"provider":key.provider_id,"value":value.as_ref().map(|v|v.expose_secret())
        })).collect()))
    }
    pub fn acknowledge_dirty(&self) -> Result<(), BackendError> {
        let mut writes = self.dirty.lock().map_err(failure)?;
        let mut pending = self.pending_ack.lock().map_err(failure)?;
        writes.retain(|key, value| pending.get(key) != Some(value));
        pending.clear();
        Ok(())
    }
}
impl HarmonyCredentials {
    fn edit<T: Send + 'static>(
        &self,
        operation: impl std::future::Future<Output = Result<T, BackendError>> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let gate = self.gate.clone();
        Box::pin(async move {
            let gate = gate.lock().map_err(failure)?.clone();
            let permit = gate
                .map(|g| g.begin_mutation())
                .transpose()
                .map_err(failure)?;
            let result = operation.await;
            if let Some(permit) = permit {
                if result.is_ok() {
                    permit.commit(ChangeOrigin::User).map_err(failure)?;
                } else {
                    permit.abort_unmodified().map_err(failure)?;
                }
            }
            result
        })
    }
}
impl CredentialStore for HarmonyCredentials {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        let mut slot = self.gate.lock().map_err(failure)?;
        if slot.as_ref().is_some_and(|g| !Arc::ptr_eq(g, &gate)) {
            return Err(failure("gate already bound"));
        }
        *slot = Some(gate);
        Ok(())
    }
    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let result = self.snapshot();
        Box::pin(async move { result })
    }
    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let result = self.check(permit).and_then(|()| self.snapshot());
        Box::pin(async move { result })
    }
    fn replace_sync_credentials(
        &self,
        snapshot: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.replace(snapshot, permit);
        Box::pin(async move { result })
    }
    fn read_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let store = self.protected.clone();
        Box::pin(async move { store.read(&account) })
    }
    fn write_sync_secret(
        &self,
        account: SyncSecretAccount,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let store = self.protected.clone();
        Box::pin(async move { store.update(&account, Some(&value)) })
    }
    fn remove_sync_secret(
        &self,
        account: SyncSecretAccount,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let store = self.protected.clone();
        Box::pin(async move { store.update(&account, None) })
    }

    fn siwc(&self) -> Option<Arc<openless_core::siwc::SiwcService>> {
        Some(self.siwc.clone())
    }

    fn status(
        &self,
        prefs: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        let metadata = self.metadata.clone();
        let values = self.values.clone();
        Box::pin(async move {
            let meta = metadata.load_metadata().await?;
            let asr = meta.selection(ProviderSlot::Asr, &prefs.active_asr_provider);
            let llm = meta.selection(ProviderSlot::Llm, &prefs.active_llm_provider);
            let omni = meta.selection(ProviderSlot::Omni, &prefs.active_omni_provider);
            let values = values.lock().map_err(failure)?;
            let get = |namespace: CredentialNamespace, selection: &Selection, account: &str| {
                match selection {
                    Selection::Active(binding) => values
                        .iter()
                        .find(|(key, _)| {
                            key.namespace == namespace
                                && key.provider_id.as_deref() == Some(binding.channel_id.as_str())
                                && key.account == account
                        })
                        .map(|(_, v)| v.expose_secret()),
                    Selection::Disabled { .. } | Selection::Unconfigured => None,
                }
            };
            let has = |namespace: CredentialNamespace, selection: &Selection, account: &str| {
                get(namespace, selection, account).is_some_and(|v| !v.trim().is_empty())
            };
            let asr_ns = CredentialNamespace::Asr;
            let llm_ns = CredentialNamespace::Llm;
            let omni_ns = CredentialNamespace::Omni;
            let llm_endpoint = get(llm_ns, &llm, "ark.endpoint");
            let config = openless_core::provider_rules::CredentialConfiguration {
                asr_api_key: has(asr_ns, &asr, "asr.api_key"),
                asr_endpoint: has(asr_ns, &asr, "asr.endpoint"),
                asr_model: has(asr_ns, &asr, "asr.model"),
                volcengine_service: get(asr_ns, &asr, "volcengine.service").map(str::to_owned),
                volcengine_auth_mode: get(asr_ns, &asr, "volcengine.auth_mode").map(str::to_owned),
                volcengine_app_key: has(asr_ns, &asr, "volcengine.app_key"),
                volcengine_access_key: has(asr_ns, &asr, "volcengine.access_key"),
                volcengine_api_key: has(asr_ns, &asr, "volcengine.api_key"),
                volcengine_resource_id: has(asr_ns, &asr, "volcengine.resource_id"),
                xfyun_app_id: has(asr_ns, &asr, "xfyun.app_id"),
                xfyun_api_key: has(asr_ns, &asr, "xfyun.api_key"),
                tencent_cloud_app_id: has(asr_ns, &asr, "tencent_cloud.app_id"),
                tencent_cloud_secret_id: has(asr_ns, &asr, "tencent_cloud.secret_id"),
                tencent_cloud_secret_key: has(asr_ns, &asr, "tencent_cloud.secret_key"),
                llm_api_key: has(llm_ns, &llm, "ark.api_key"),
                llm_endpoint: llm_endpoint.is_some_and(|v| !v.trim().is_empty()),
                llm_model: has(llm_ns, &llm, "ark.model_id"),
                llm_api_key_required: openless_core::provider_rules::api_key_required(
                    openless_core::ProviderKind::Llm,
                    llm.provider_type(),
                    llm_endpoint,
                ),
                omni_api_key: has(omni_ns, &omni, OMNI_API_KEY_ACCOUNT),
                omni_realtime_auth_mode: get(omni_ns, &omni, OMNI_REALTIME_OPTIONS_ACCOUNT)
                    .map(RealtimeOptions::stored_auth_mode)
                    .unwrap_or_default(),
                omni_endpoint: has(omni_ns, &omni, "omni.endpoint"),
                omni_model: has(omni_ns, &omni, "omni.model"),
                ..Default::default()
            };
            let pipeline_mode = openless_core::shared_types::effective_pipeline_mode(
                prefs.multimodal_pipeline_enabled,
                prefs.pipeline_mode,
            );
            Ok(openless_core::provider_rules::credentials_status(
                pipeline_mode,
                (asr.provider_type(), &config),
                (llm.provider_type(), &config),
                (omni.provider_type(), &config),
                Some(false),
            ))
        })
    }
    fn read(
        &self,
        mut key: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        if key.namespace == CredentialNamespace::Marketplace {
            let github = self.github.clone();
            return Box::pin(async move {
                if key.provider_id.is_some()
                    || key.account != openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
                {
                    return Err(failure("protected_account"));
                }
                github
                    .read(&key.account)
                    .map_err(|_| failure("secure_storage_denied"))
            });
        }
        let values = self.values.clone();
        let original_key = key.clone();
        let directory = self.directory.clone();
        Box::pin(async move {
            if key.provider_id.is_none()
                && matches!(
                    key.namespace,
                    CredentialNamespace::Asr | CredentialNamespace::Llm | CredentialNamespace::Omni
                )
            {
                key.provider_id = Some(
                    directory
                        .active_provider(match key.namespace {
                            CredentialNamespace::Llm => ProviderSlot::Llm,
                            CredentialNamespace::Omni => ProviderSlot::Omni,
                            _ => ProviderSlot::Asr,
                        })
                        .await?,
                );
            }
            let values = values.lock().map_err(failure)?;
            Ok(values
                .get(&key)
                .or_else(|| values.get(&original_key))
                .cloned())
        })
    }
    fn write(
        &self,
        mut key: CredentialKey,
        value: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if key.namespace == CredentialNamespace::Marketplace {
            let github = self.github.clone();
            return Box::pin(async move {
                if key.provider_id.is_some()
                    || key.account != openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
                {
                    return Err(failure("protected_account"));
                }
                github
                    .write(&key.account, value.expose_secret())
                    .map_err(|_| failure("secure_storage_denied"))
            });
        }
        let values = self.values.clone();
        let dirty = self.dirty.clone();
        let directory = self.directory.clone();
        self.edit(async move {
            let next = if key.namespace == CredentialNamespace::Llm
                && key.account == openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT
            {
                openless_core::llm_protocol::parse_context_limit(value.expose_secret())?
                    .map(|limit| SecretValue::new(limit.to_string()))
            } else {
                Some(value)
            };
            let legacy = key.clone();
            if key.namespace == CredentialNamespace::Omni && key.provider_id.is_none() {
                key.provider_id = Some(directory.active_provider(ProviderSlot::Omni).await?);
            }
            let mut writes = dirty.lock().map_err(failure)?;
            if key != legacy {
                writes.insert(legacy, None);
            }
            writes.insert(key.clone(), next.clone());
            drop(writes);
            let mut values = values.lock().map_err(failure)?;
            match next {
                Some(value) => {
                    values.insert(key, value);
                }
                None => {
                    values.remove(&key);
                }
            }
            Ok(())
        })
    }
    fn remove(&self, mut key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        if key.namespace == CredentialNamespace::Marketplace {
            let github = self.github.clone();
            return Box::pin(async move {
                if key.provider_id.is_some()
                    || key.account != openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT
                {
                    return Err(failure("protected_account"));
                }
                github
                    .remove(&key.account)
                    .map_err(|_| failure("secure_storage_denied"))
            });
        }
        let values = self.values.clone();
        let dirty = self.dirty.clone();
        let directory = self.directory.clone();
        self.edit(async move {
            let legacy = key.clone();
            if key.namespace == CredentialNamespace::Omni && key.provider_id.is_none() {
                key.provider_id = Some(directory.active_provider(ProviderSlot::Omni).await?);
            }
            let mut writes = dirty.lock().map_err(failure)?;
            if key != legacy {
                writes.insert(legacy, None);
            }
            writes.insert(key.clone(), None);
            drop(writes);
            values.lock().map_err(failure)?.remove(&key);
            Ok(())
        })
    }
    fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> BoxFuture<'static, Result<Vec<ChannelSummary>, BackendError>> {
        let d = self.directory.clone();
        Box::pin(async move { d.list_channels(kind).await })
    }
    fn mutate_channel(
        &self,
        m: ChannelMutation,
    ) -> BoxFuture<'static, Result<ChannelMutationResult, BackendError>> {
        let d = self.directory.clone();
        let values = self.values.clone();
        let dirty = self.dirty.clone();
        let removed = match &m {
            ChannelMutation::Delete { kind, id } | ChannelMutation::DeleteIfBlank { kind, id } => {
                Some((*kind, id.clone()))
            }
            _ => None,
        };
        self.edit(async move {
            let result = d.mutate_channel(m).await?;
            if let Some((kind, id)) =
                removed.filter(|_| !matches!(result, ChannelMutationResult::DeletedIfBlank(false)))
            {
                let mut values = values.lock().map_err(failure)?;
                let keys: Vec<_> = values
                    .keys()
                    .filter(|key| key.belongs_to_channel(kind, &id))
                    .cloned()
                    .collect();
                let mut dirty = dirty.lock().map_err(failure)?;
                for key in keys {
                    values.remove(&key);
                    dirty.insert(key, None);
                }
            }
            Ok(result)
        })
    }
    fn active_provider(&self, s: ProviderSlot) -> BoxFuture<'static, Result<String, BackendError>> {
        let d = self.directory.clone();
        Box::pin(async move { d.active_provider(s).await })
    }
    fn set_active_provider(
        &self,
        s: ProviderSlot,
        id: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let d = self.directory.clone();
        self.edit(async move { d.set_active_provider(s, id).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_asset_ack_cannot_erase_a_newer_update() {
        let store = HarmonyCredentials::new(PathBuf::from("unused"));
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("channel".into()),
            "ark.api_key",
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            store
                .write(key.clone(), SecretValue::new("first"))
                .await
                .unwrap();
            let first = store.dirty_records().unwrap();
            assert_eq!(first[0]["value"], "first");
            store.write(key, SecretValue::new("second")).await.unwrap();
            store.acknowledge_dirty().unwrap();
            assert_eq!(store.dirty_records().unwrap()[0]["value"], "second");
            store.acknowledge_dirty().unwrap();
            assert_eq!(store.dirty_records().unwrap(), serde_json::json!([]));
        });
    }

    async fn omni_ready(store: &HarmonyCredentials) -> bool {
        store
            .status(UserPreferences {
                pipeline_mode: openless_core::shared_types::PipelineMode::Multimodal,
                multimodal_pipeline_enabled: true,
                ..UserPreferences::default()
            })
            .await
            .unwrap()
            .omni_configured
    }

    #[test]
    fn realtime_headers_auth_is_ready_without_a_main_key() {
        let root = std::env::temp_dir().join(format!(
            "openless-harmony-realtime-status-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let store = HarmonyCredentials::new(root.join("channels.json"));
            for provider in ["openai-realtime", "openai"] {
                store
                    .set_active_provider(ProviderSlot::Omni, provider.into())
                    .await
                    .unwrap();
                let key = |account| {
                    CredentialKey::new(CredentialNamespace::Omni, Some(provider.into()), account)
                        .unwrap()
                };
                for (account, value) in [
                    (OMNI_ENDPOINT_ACCOUNT, "wss://gateway.example/realtime"),
                    (OMNI_MODEL_ACCOUNT, "fixture-model"),
                    (
                        OMNI_EXTRA_HEADERS_ACCOUNT,
                        r#"{"Authorization":"Bearer fixture"}"#,
                    ),
                ] {
                    store
                        .hydrate(key(account), SecretValue::new(value))
                        .unwrap();
                }
                assert!(!omni_ready(&store).await);
                store
                    .write(
                        key(OMNI_REALTIME_OPTIONS_ACCOUNT),
                        SecretValue::new(r#"{"authMode":"headers"}"#),
                    )
                    .await
                    .unwrap();
                assert_eq!(omni_ready(&store).await, provider == "openai-realtime");
                assert!(
                    !store
                        .status(UserPreferences::default())
                        .await
                        .unwrap()
                        .omni_configured
                );
                store
                    .write(
                        key(OMNI_REALTIME_OPTIONS_ACCOUNT),
                        SecretValue::new(r#"{"authMode":"bearer"}"#),
                    )
                    .await
                    .unwrap();
                assert!(!omni_ready(&store).await);
                store
                    .hydrate(key(OMNI_API_KEY_ACCOUNT), SecretValue::new("fixture"))
                    .unwrap();
                assert!(omni_ready(&store).await);

                // Restoring unknown options must not make a broken Realtime route look usable.
                let malformed = r#"{"authMode":"future"}"#;
                store
                    .hydrate(
                        key(OMNI_REALTIME_OPTIONS_ACCOUNT),
                        SecretValue::new(malformed),
                    )
                    .unwrap();
                assert!(RealtimeOptions::parse(malformed).is_err());
                assert_eq!(omni_ready(&store).await, provider == "openai");
                assert_eq!(
                    store
                        .read(key(OMNI_REALTIME_OPTIONS_ACCOUNT))
                        .await
                        .unwrap()
                        .unwrap()
                        .expose_secret(),
                    malformed
                );
                store
                    .remove(key(OMNI_REALTIME_OPTIONS_ACCOUNT))
                    .await
                    .unwrap();
                assert!(omni_ready(&store).await);
                assert!(
                    !store
                        .status(UserPreferences::default())
                        .await
                        .unwrap()
                        .omni_configured
                );
            }
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn omni_recording_accepts_restored_settings_credentials_without_a_network_request() {
        let root = std::env::temp_dir().join(format!(
            "openless-harmony-omni-recording-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let host = crate::build_host(root.clone(), root.join("cache"), runtime).unwrap();
        crate::dispatch(
            &host,
            "set_active_omni_provider",
            serde_json::json!({"provider":"dashscope-omni"}),
        )
        .unwrap();
        crate::dispatch(
            &host,
            "__hydrate_credential",
            serde_json::json!({"account":"omni.api_key","value":"fixture-only-not-a-real-key"}),
        )
        .unwrap();
        let mut prefs = host.backend.get_preferences();
        prefs.multimodal_pipeline_enabled = true;
        prefs.pipeline_mode = openless_core::shared_types::PipelineMode::Multimodal;
        {
            let _entered = host.runtime.enter();
            host.backend
                .update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
                    &openless_core::settings::NoopSettingsRuntime,
                )
                .unwrap();
        }
        let session = crate::dispatch(&host, "start_dictation", serde_json::json!({})).unwrap();
        let id = serde_json::from_value(session.clone()).unwrap();
        host.backend.feed_external_pcm(id, &[1, 0, 2, 0]).unwrap();
        crate::dispatch(
            &host,
            "cancel_dictation",
            serde_json::json!({"session":session}),
        )
        .unwrap();
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        drop(host);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn omni_unscoped_settings_bind_to_active_provider_and_restore_legacy_assets() {
        let root = std::env::temp_dir().join(format!(
            "openless-harmony-omni-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let store = HarmonyCredentials::new(root.join("channels.json"));
            store
                .set_active_provider(ProviderSlot::Omni, "dashscope-omni".into())
                .await
                .unwrap();
            let unscoped =
                CredentialKey::new(CredentialNamespace::Omni, None, "omni.api_key").unwrap();
            let scoped = CredentialKey::new(
                CredentialNamespace::Omni,
                Some("dashscope-omni".into()),
                "omni.api_key",
            )
            .unwrap();
            assert!(!omni_ready(&store).await);
            store
                .write(unscoped.clone(), SecretValue::new("fixture-current"))
                .await
                .unwrap();
            assert!(
                !store
                    .status(UserPreferences::default())
                    .await
                    .unwrap()
                    .omni_configured
            );
            assert!(omni_ready(&store).await);
            assert_eq!(
                store
                    .read(scoped.clone())
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "fixture-current"
            );
            let dirty = store.dirty_records().unwrap();
            assert!(dirty
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["provider"] == "dashscope-omni" && row["value"].is_string()));
            assert!(dirty
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["provider"].is_null() && row["value"].is_null()));
            for legacy_first in [true, false] {
                let restored = HarmonyCredentials::new(root.join("channels.json"));
                if legacy_first {
                    restored
                        .hydrate(unscoped.clone(), SecretValue::new("fixture-legacy"))
                        .unwrap();
                }
                restored
                    .hydrate(scoped.clone(), SecretValue::new("fixture-current"))
                    .unwrap();
                if !legacy_first {
                    restored
                        .hydrate(unscoped.clone(), SecretValue::new("fixture-legacy"))
                        .unwrap();
                }
                assert!(
                    !restored
                        .status(UserPreferences::default())
                        .await
                        .unwrap()
                        .omni_configured
                );
                assert!(omni_ready(&restored).await);
                assert_eq!(
                    restored
                        .read(scoped.clone())
                        .await
                        .unwrap()
                        .unwrap()
                        .expose_secret(),
                    "fixture-current"
                );
            }
            let legacy = HarmonyCredentials::new(root.join("channels.json"));
            legacy
                .hydrate(unscoped.clone(), SecretValue::new("fixture-legacy"))
                .unwrap();
            assert!(
                !legacy
                    .status(UserPreferences::default())
                    .await
                    .unwrap()
                    .omni_configured
            );
            assert!(omni_ready(&legacy).await);
            assert!(legacy.read(scoped.clone()).await.unwrap().is_some());
            store.remove(unscoped.clone()).await.unwrap();
            assert!(store.read(scoped).await.unwrap().is_none());
            assert!(!omni_ready(&store).await);
            store
                .set_active_provider(ProviderSlot::Omni, "gemini".into())
                .await
                .unwrap();
            assert!(store.read(unscoped).await.unwrap().is_none());
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn context_window_account_validates_clears_and_allows_blank_draft_cleanup() {
        let account = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
        let root = std::env::temp_dir().join(format!(
            "openless-harmony-context-window-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let store = HarmonyCredentials::new(root.join("channels.json"));
            let ChannelMutationResult::Created(draft) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "openai".into(),
                    name: String::new(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created llm draft")
            };
            let key =
                CredentialKey::new(CredentialNamespace::Llm, Some(draft.clone()), account).unwrap();

            // Unset legacy/new channels do not synthesize a value.
            assert!(store.read(key.clone()).await.unwrap().is_none());

            // Valid bounds persist and queue dirty writes; invalid values fail without mutation.
            store
                .write(key.clone(), SecretValue::new("0"))
                .await
                .unwrap();
            assert_eq!(
                store
                    .read(key.clone())
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "0"
            );
            assert!(store
                .write(key.clone(), SecretValue::new("61"))
                .await
                .is_err());
            assert_eq!(
                store
                    .read(key.clone())
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "0"
            );

            // Empty/whitespace writes clear values and emit a dirty deletion record.
            store
                .write(key.clone(), SecretValue::new("   "))
                .await
                .unwrap();
            assert!(store.read(key.clone()).await.unwrap().is_none());
            assert!(store
                .dirty_records()
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["account"] == account
                    && row["provider"] == draft
                    && row["value"].is_null()));
            store.acknowledge_dirty().unwrap();

            // Blank draft carrying only the default key is deleted and queued for removal.
            store
                .write(key.clone(), SecretValue::new("60"))
                .await
                .unwrap();
            assert_eq!(
                store
                    .mutate_channel(ChannelMutation::DeleteIfBlank {
                        kind: ChannelKind::Llm,
                        id: draft.clone(),
                    })
                    .await
                    .unwrap(),
                ChannelMutationResult::DeletedIfBlank(true)
            );
            assert!(store.read(key).await.unwrap().is_none());
            assert!(store
                .dirty_records()
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["account"] == account
                    && row["provider"] == draft
                    && row["value"].is_null()));

            // Companion secret keeps the blank draft alive.
            let ChannelMutationResult::Created(kept) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "custom_messages".into(),
                    name: String::new(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created llm draft")
            };
            let kept_limit =
                CredentialKey::new(CredentialNamespace::Llm, Some(kept.clone()), account).unwrap();
            let kept_secret =
                CredentialKey::new(CredentialNamespace::Llm, Some(kept.clone()), "ark.api_key")
                    .unwrap();
            store
                .write(kept_limit.clone(), SecretValue::new("10"))
                .await
                .unwrap();
            store
                .write(kept_secret, SecretValue::new("fixture-secret"))
                .await
                .unwrap();
            assert_eq!(
                store
                    .mutate_channel(ChannelMutation::DeleteIfBlank {
                        kind: ChannelKind::Llm,
                        id: kept,
                    })
                    .await
                    .unwrap(),
                ChannelMutationResult::DeletedIfBlank(false)
            );
            assert_eq!(
                store
                    .read(kept_limit)
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "10"
            );

            // A blank ASR draft sharing the same id is deleted cleanly without discarding
            // an LLM channel's context limit or emitting a dirty record for LLM.
            let ChannelMutationResult::Created(shared_asr) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Asr,
                    provider_type: "openai-compatible".into(),
                    name: String::new(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created asr draft")
            };
            let ChannelMutationResult::Created(shared_llm) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "openai-compatible".into(),
                    name: "Named".into(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created llm channel")
            };
            assert_eq!(shared_asr, shared_llm);
            let shared_limit =
                CredentialKey::new(CredentialNamespace::Llm, Some(shared_llm), account).unwrap();
            store
                .write(shared_limit.clone(), SecretValue::new("15"))
                .await
                .unwrap();
            store.dirty_records().unwrap();
            store.acknowledge_dirty().unwrap();
            assert_eq!(
                store
                    .mutate_channel(ChannelMutation::DeleteIfBlank {
                        kind: ChannelKind::Asr,
                        id: shared_asr,
                    })
                    .await
                    .unwrap(),
                ChannelMutationResult::DeletedIfBlank(true)
            );
            assert_eq!(
                store
                    .read(shared_limit)
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                "15"
            );
            assert!(store
                .dirty_records()
                .unwrap()
                .as_array()
                .unwrap()
                .is_empty());
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn status_uses_selection_shared_api_key_rules_and_isolates_same_id_deletes() {
        let root = std::env::temp_dir().join(format!(
            "openless-harmony-selection-isolation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let store = HarmonyCredentials::new(root.join("channels.json"));
            let ChannelMutationResult::Created(asr_id) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Asr,
                    provider_type: "openai-compatible".into(),
                    name: "ASR".into(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created asr channel")
            };
            let ChannelMutationResult::Created(llm_id) = store
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Llm,
                    provider_type: "openai-compatible".into(),
                    name: "LLM".into(),
                })
                .await
                .unwrap()
            else {
                panic!("expected created llm channel")
            };
            assert_eq!(asr_id, llm_id);
            let asr_key = CredentialKey::new(
                CredentialNamespace::Asr,
                Some(asr_id.clone()),
                "asr.api_key",
            )
            .unwrap();
            let llm_endpoint = CredentialKey::new(
                CredentialNamespace::Llm,
                Some(llm_id.clone()),
                "ark.endpoint",
            )
            .unwrap();
            let llm_model = CredentialKey::new(
                CredentialNamespace::Llm,
                Some(llm_id.clone()),
                "ark.model_id",
            )
            .unwrap();
            let llm_key = CredentialKey::new(
                CredentialNamespace::Llm,
                Some(llm_id.clone()),
                "ark.api_key",
            )
            .unwrap();
            let omni_key = CredentialKey::new(
                CredentialNamespace::Omni,
                Some(asr_id.clone()),
                OMNI_API_KEY_ACCOUNT,
            )
            .unwrap();
            store
                .write(asr_key.clone(), SecretValue::new("fixture-asr-key"))
                .await
                .unwrap();
            for (account, value) in [
                ("asr.endpoint", "https://fixture.invalid/v1"),
                ("asr.model", "fixture"),
            ] {
                store
                    .hydrate(
                        CredentialKey::new(CredentialNamespace::Asr, Some(asr_id.clone()), account)
                            .unwrap(),
                        SecretValue::new(value),
                    )
                    .unwrap();
            }
            store
                .write(llm_endpoint, SecretValue::new("http://127.0.0.1:8080/v1"))
                .await
                .unwrap();
            store
                .write(llm_model, SecretValue::new("local-model"))
                .await
                .unwrap();
            store
                .write(omni_key.clone(), SecretValue::new("fixture-omni-key"))
                .await
                .unwrap();

            // Shared api_key_required allows local custom endpoint without an API key,
            // and enabled channels win over stale preference fallbacks.
            let stale_prefs = UserPreferences {
                active_asr_provider: "stale-asr".into(),
                active_llm_provider: "ark".into(),
                ..UserPreferences::default()
            };
            let enabled = store.status(stale_prefs).await.unwrap();
            assert_eq!(enabled.active_asr_provider, "openai-compatible");
            assert!(enabled.asr_configured);
            assert_eq!(enabled.active_llm_provider, "openai-compatible");
            assert!(enabled.llm_configured);
            assert!(enabled.ark_configured);

            // Disabling all channels blocks fallback to stale preferences even when
            // legacy secrets exist under the preference ID.
            store
                .hydrate(
                    CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                        .unwrap(),
                    SecretValue::new("legacy-ark-key"),
                )
                .unwrap();
            store
                .mutate_channel(ChannelMutation::SetEnabled {
                    kind: ChannelKind::Llm,
                    id: llm_id.clone(),
                    enabled: false,
                })
                .await
                .unwrap();
            let disabled = store
                .status(UserPreferences {
                    active_llm_provider: "ark".into(),
                    ..UserPreferences::default()
                })
                .await
                .unwrap();
            assert!(!disabled.llm_configured);
            assert!(!disabled.ark_configured);

            // Deleting the ASR channel removes only ASR keys, keeping LLM and Omni keys intact.
            store
                .write(llm_key.clone(), SecretValue::new("fixture-llm-key"))
                .await
                .unwrap();
            store.dirty_records().unwrap();
            store.acknowledge_dirty().unwrap();
            store
                .mutate_channel(ChannelMutation::Delete {
                    kind: ChannelKind::Asr,
                    id: asr_id,
                })
                .await
                .unwrap();
            assert!(store.read(asr_key).await.unwrap().is_none());
            assert_eq!(
                store.read(llm_key).await.unwrap().unwrap().expose_secret(),
                "fixture-llm-key"
            );
            assert_eq!(
                store.read(omni_key).await.unwrap().unwrap().expose_secret(),
                "fixture-omni-key"
            );
            let dirty = store.dirty_records().unwrap();
            let rows = dirty.as_array().unwrap();
            assert_eq!(rows.len(), 3);
            assert!(rows
                .iter()
                .all(|row| row["account"].as_str().unwrap().starts_with("asr.")
                    && row["value"].is_null()));
        });
        std::fs::remove_dir_all(root).unwrap();
    }
}
