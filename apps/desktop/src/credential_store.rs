use super::*;

const LLM_EXTRA_HEADERS_ACCOUNT: &str = openless_core::credentials::LLM_EXTRA_HEADERS_ACCOUNT;
const LLM_TEMPERATURE_ACCOUNT: &str = openless_core::credentials::LLM_TEMPERATURE_ACCOUNT;
const OMNI_EXTRA_HEADERS_ACCOUNT: &str = openless_core::credentials::OMNI_EXTRA_HEADERS_ACCOUNT;
const OMNI_TEMPERATURE_ACCOUNT: &str = openless_core::credentials::OMNI_TEMPERATURE_ACCOUNT;
const OMNI_REALTIME_OPTIONS_ACCOUNT: &str =
    openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT;
const MARKETPLACE_GITHUB_TOKEN_ACCOUNT: &str = "github.oauth_token";
const CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT: &str =
    openless_core::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT;

pub(crate) struct SystemCredentialStore {
    model_store: Option<std::sync::Arc<openless_core::ModelStore>>,
    directory: openless_core::credentials::CredentialDirectory,
    siwc: std::sync::Arc<openless_core::siwc::SiwcService>,
}

impl SystemCredentialStore {
    pub(crate) fn new(model_store: Option<std::sync::Arc<openless_core::ModelStore>>) -> Self {
        let metadata_store: std::sync::Arc<
            dyn openless_core::credentials::CredentialMetadataStore,
        > = std::sync::Arc::new(SystemCredentialMetadataStore);
        Self {
            model_store,
            siwc: crate::persistence::siwc::siwc_service(),
            directory: openless_core::credentials::CredentialDirectory::new(metadata_store),
        }
    }
}

struct SystemCredentialMetadataStore;

impl openless_core::credentials::CredentialMetadataStore for SystemCredentialMetadataStore {
    fn load_metadata(
        &self,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<openless_core::CredentialMetadata, openless_core::BackendError>,
    > {
        map_vault_future(CredentialsVault::load_metadata_async())
    }

    fn save_metadata(
        &self,
        metadata: openless_core::CredentialMetadata,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        map_vault_future(CredentialsVault::save_metadata_async(metadata))
    }

    fn channel_has_secrets(
        &self,
        kind: openless_core::ChannelKind,
        channel_id: String,
    ) -> futures_util::future::BoxFuture<'static, Result<bool, openless_core::BackendError>> {
        map_vault_future(CredentialsVault::channel_has_secrets_async(kind, channel_id))
    }
}

pub(crate) fn sync_active_asr_provider_to_vault(provider: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if crate::build_identity::is_retired_asr_provider(provider) {
        return Err(
            "Legacy macOS local ASR is retired; use Experimental local speech models".into(),
        );
    }
    CredentialsVault::sync_active_asr_provider_sync(provider)
        .map_err(|error| credential_persistence_error(error).message)
}

impl openless_core::CredentialStore for SystemCredentialStore {
    fn siwc(&self) -> Option<std::sync::Arc<openless_core::siwc::SiwcService>> {
        Some(self.siwc.clone())
    }

    fn bind_sync_gate(
        &self,
        gate: std::sync::Arc<openless_core::credentials::SyncWriteGate>,
    ) -> Result<(), openless_core::BackendError> {
        CredentialsVault::bind_sync_gate(gate).map_err(credential_persistence_error)
    }

    fn export_sync_credentials_readonly(
        &self,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<openless_core::credentials::SyncCredentials, openless_core::BackendError>,
    > {
        map_vault_future(CredentialsVault::export_sync_credentials_readonly_async())
    }

    fn export_sync_credentials(
        &self,
        permit: &openless_core::credentials::ExclusivePermit,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<openless_core::credentials::SyncCredentials, openless_core::BackendError>,
    > {
        map_vault_future(CredentialsVault::export_sync_credentials_async(
            permit.clone(),
        ))
    }

    fn replace_sync_credentials(
        &self,
        snapshot: openless_core::credentials::SyncCredentials,
        permit: &openless_core::credentials::ExclusivePermit,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        map_vault_future(CredentialsVault::replace_sync_credentials_async(
            snapshot,
            permit.clone(),
        ))
    }

    fn read_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<Option<openless_core::SecretValue>, openless_core::BackendError>,
    > {
        map_vault_future(CredentialsVault::read_sync_secret_async(account))
    }

    fn write_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
        value: openless_core::SecretValue,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        map_vault_future(CredentialsVault::write_sync_secret_async(account, value))
    }

    fn remove_sync_secret(
        &self,
        account: openless_core::credentials::SyncSecretAccount,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        map_vault_future(CredentialsVault::remove_sync_secret_async(account))
    }

    fn status(
        &self,
        preferences: UserPreferences,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<CredentialsStatus, openless_core::BackendError>,
    > {
        let model_store = self.model_store.clone();
        Box::pin(async move {
            let pipeline_mode = openless_core::shared_types::effective_pipeline_mode(
                preferences.multimodal_pipeline_enabled,
                preferences.pipeline_mode,
            );
            let snapshot = CredentialsVault::configuration_snapshot_async(
                pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal,
            )
            .await
            .map_err(credential_persistence_error)?;

            let needs_disk_probe = snapshot.active_llm_provider
                == openless_core::polish::CODEX_OAUTH_PROVIDER_ID
                || local_asr_needs_model_probe(&snapshot.active_asr_provider);
            if needs_disk_probe && tokio::runtime::Handle::try_current().is_ok() {
                tokio::task::spawn_blocking(move || {
                    build_credentials_status(
                        snapshot,
                        pipeline_mode,
                        preferences.sherpa_onnx_model,
                        model_store.as_deref(),
                    )
                })
                .await
                .map_err(|_| {
                    openless_core::BackendError::new(
                        openless_core::BackendErrorCode::Internal,
                        "credential status probe failed",
                    )
                })
            } else {
                Ok(build_credentials_status(
                    snapshot,
                    pipeline_mode,
                    preferences.sherpa_onnx_model,
                    model_store.as_deref(),
                ))
            }
        })
    }

    fn read(
        &self,
        key: openless_core::CredentialKey,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<Option<openless_core::SecretValue>, openless_core::BackendError>,
    > {
        let future = match read_vault_credential_async(&key) {
            Ok(future) => future,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        Box::pin(async move {
            future
                .await
                .map(|value| value.map(openless_core::SecretValue::new))
                .map_err(credential_persistence_error)
        })
    }

    fn write(
        &self,
        key: openless_core::CredentialKey,
        value: openless_core::SecretValue,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        let future = match write_vault_credential_async(&key, value.expose_secret()) {
            Ok(future) => future,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        map_vault_future(future)
    }

    fn remove(
        &self,
        key: openless_core::CredentialKey,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        let future = match write_vault_credential_async(&key, "") {
            Ok(future) => future,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        map_vault_future(future)
    }

    fn list_channels(
        &self,
        kind: openless_core::ChannelKind,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<Vec<openless_core::ChannelSummary>, openless_core::BackendError>,
    > {
        let directory = self.directory.clone();
        Box::pin(async move { directory.list_channels(kind).await })
    }

    fn mutate_channel(
        &self,
        mutation: openless_core::ChannelMutation,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<openless_core::ChannelMutationResult, openless_core::BackendError>,
    > {
        let directory = self.directory.clone();
        Box::pin(async move {
            #[cfg(target_os = "macos")]
            {
                use openless_core::{ChannelKind, ChannelMutation};
                let provider = match &mutation {
                    ChannelMutation::Create {
                        kind: ChannelKind::Asr,
                        provider_type,
                        ..
                    }
                    | ChannelMutation::SetProviderType {
                        kind: ChannelKind::Asr,
                        provider_type,
                        ..
                    }
                    | ChannelMutation::ActivateLocalAsr { provider_type, .. } => {
                        Some(provider_type.clone())
                    }
                    ChannelMutation::SetEnabled {
                        kind: ChannelKind::Asr,
                        id,
                        enabled: true,
                    } => directory
                        .list_channels(ChannelKind::Asr)
                        .await?
                        .into_iter()
                        .find(|c| &c.id == id)
                        .map(|c| c.provider_type),
                    _ => None,
                };
                if provider
                    .as_deref()
                    .is_some_and(crate::build_identity::is_retired_asr_provider)
                {
                    return Err(openless_core::BackendError::new(
                        openless_core::BackendErrorCode::Unsupported,
                        "Legacy macOS local ASR is retired; use Experimental local speech models",
                    ));
                }
            }
            directory.mutate_channel(mutation).await
        })
    }

    fn active_provider(
        &self,
        slot: openless_core::ProviderSlot,
    ) -> futures_util::future::BoxFuture<'static, Result<String, openless_core::BackendError>> {
        let directory = self.directory.clone();
        Box::pin(async move { directory.active_provider(slot).await })
    }

    fn set_active_provider(
        &self,
        slot: openless_core::ProviderSlot,
        provider_id: String,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        let directory = self.directory.clone();
        Box::pin(async move {
            #[cfg(target_os = "macos")]
            if slot == openless_core::ProviderSlot::Asr {
                let provider = directory
                    .list_channels(openless_core::ChannelKind::Asr)
                    .await?
                    .into_iter()
                    .find(|c| c.id == provider_id)
                    .map(|c| c.provider_type)
                    .unwrap_or_else(|| provider_id.clone());
                if crate::build_identity::is_retired_asr_provider(&provider) {
                    return Err(openless_core::BackendError::new(
                        openless_core::BackendErrorCode::Unsupported,
                        "Legacy macOS local ASR is retired; use Experimental local speech models",
                    ));
                }
            }
            directory.set_active_provider(slot, provider_id).await
        })
    }
}

fn map_vault_future<T: Send + 'static>(
    future: futures_util::future::BoxFuture<'static, anyhow::Result<T>>,
) -> futures_util::future::BoxFuture<'static, Result<T, openless_core::BackendError>> {
    Box::pin(async move { future.await.map_err(credential_persistence_error) })
}

fn local_asr_needs_model_probe(provider: &str) -> bool {
    openless_core::experimental_asr::ExperimentalAsrModel::from_provider(provider).is_some()
        || provider == crate::asr::local::sherpa::PROVIDER_ID
}

fn build_credentials_status(
    snapshot: crate::persistence::CredentialConfigurationSnapshot,
    pipeline_mode: openless_core::shared_types::PipelineMode,
    sherpa_model: String,
    model_store: Option<&openless_core::ModelStore>,
) -> CredentialsStatus {
    let snap = snapshot.credentials;
    let active_asr_provider = snapshot.active_asr_provider;
    let active_llm_provider = snapshot.active_llm_provider;
    let configuration = credential_configuration(
        &snap,
        &active_llm_provider,
        active_llm_provider == openless_core::polish::CODEX_OAUTH_PROVIDER_ID
            && CodexOAuthCredentials::load_default().is_ok(),
    );
    let volcengine_configured =
        openless_core::provider_rules::volcengine_configured(&configuration);
    let asr_configured = openless_core::provider_rules::asr_configured(
        &active_asr_provider,
        &configuration,
        local_asr_configured(&active_asr_provider, model_store, Some(&sherpa_model)),
    );
    let llm_configured =
        openless_core::provider_rules::llm_configured(&active_llm_provider, &configuration);
    let omni_configured = pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal
        && omni_configured_for_active_provider(&snap);
    CredentialsStatus {
        active_asr_provider,
        active_llm_provider,
        pipeline_mode,
        asr_configured,
        llm_configured,
        omni_configured,
        volcengine_configured,
        ark_configured: llm_configured,
    }
}

fn read_vault_credential_async(
    key: &openless_core::CredentialKey,
) -> Result<
    futures_util::future::BoxFuture<'static, anyhow::Result<Option<String>>>,
    openless_core::BackendError,
> {
    let future = match (key.namespace, key.account.as_str()) {
        (openless_core::CredentialNamespace::Llm, account)
            if openless_core::llm_protocol::CONFIG_ACCOUNTS.contains(&account) =>
        {
            CredentialsVault::get_llm_protocol_option_async(
                key.provider_id.clone(),
                account.to_string(),
            )
        }
        (openless_core::CredentialNamespace::Llm, LLM_EXTRA_HEADERS_ACCOUNT) => {
            CredentialsVault::get_llm_extra_headers_json_async(key.provider_id.clone())
        }
        (openless_core::CredentialNamespace::Llm, LLM_TEMPERATURE_ACCOUNT) => {
            CredentialsVault::get_llm_temperature_string_async(key.provider_id.clone())
        }
        (openless_core::CredentialNamespace::Omni, OMNI_REALTIME_OPTIONS_ACCOUNT) => {
            CredentialsVault::get_omni_realtime_options_json_async(key.provider_id.clone())
        }
        (openless_core::CredentialNamespace::Omni, OMNI_EXTRA_HEADERS_ACCOUNT) => {
            CredentialsVault::get_omni_extra_headers_json_async(key.provider_id.clone())
        }
        (openless_core::CredentialNamespace::Omni, OMNI_TEMPERATURE_ACCOUNT) => {
            CredentialsVault::get_omni_temperature_string_async(key.provider_id.clone())
        }
        (openless_core::CredentialNamespace::Marketplace, MARKETPLACE_GITHUB_TOKEN_ACCOUNT) => {
            CredentialsVault::get_marketplace_github_token_async()
        }
        (openless_core::CredentialNamespace::Application, CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT) => {
            CredentialsVault::get_cloud_sync_custom_token_async()
        }
        (openless_core::CredentialNamespace::Application, "web_search.config") => {
            CredentialsVault::get_web_search_config_async()
        }
        (openless_core::CredentialNamespace::Application, "deepseek_suite.config") => {
            CredentialsVault::get_deepseek_suite_config_async()
        }
        (openless_core::CredentialNamespace::Application, _) => {
            return Err(invalid_credential_key(key));
        }
        _ => {
            let account = parse_vault_account(key)?;
            if let Some(provider) = key.provider_id.clone() {
                match account_provider_kind(account) {
                    CredentialProviderKind::Asr => {
                        CredentialsVault::get_for_asr_provider_async(provider, account)
                    }
                    CredentialProviderKind::Llm => {
                        CredentialsVault::get_for_llm_provider_async(provider, account)
                    }
                    CredentialProviderKind::Omni => {
                        CredentialsVault::get_for_omni_provider_async(provider, account)
                    }
                }
            } else {
                CredentialsVault::get_async(account)
            }
        }
    };
    Ok(future)
}

fn write_vault_credential_async(
    key: &openless_core::CredentialKey,
    value: &str,
) -> Result<
    futures_util::future::BoxFuture<'static, anyhow::Result<()>>,
    openless_core::BackendError,
> {
    let future = match (key.namespace, key.account.as_str()) {
        (openless_core::CredentialNamespace::Llm, account)
            if openless_core::llm_protocol::CONFIG_ACCOUNTS.contains(&account) =>
        {
            CredentialsVault::set_llm_protocol_option_async(
                key.provider_id.clone(),
                account.to_string(),
                value.to_string(),
            )
        }
        (openless_core::CredentialNamespace::Llm, LLM_EXTRA_HEADERS_ACCOUNT) => {
            CredentialsVault::set_llm_extra_headers_json_async(
                key.provider_id.clone(),
                value.to_string(),
            )
        }
        (openless_core::CredentialNamespace::Llm, LLM_TEMPERATURE_ACCOUNT) => {
            CredentialsVault::set_llm_temperature_async(key.provider_id.clone(), value.to_string())
        }
        (openless_core::CredentialNamespace::Omni, OMNI_REALTIME_OPTIONS_ACCOUNT) => {
            CredentialsVault::set_omni_realtime_options_async(
                key.provider_id.clone(),
                value.to_string(),
            )
        }
        (openless_core::CredentialNamespace::Omni, OMNI_EXTRA_HEADERS_ACCOUNT) => {
            CredentialsVault::set_omni_extra_headers_json_async(
                key.provider_id.clone(),
                value.to_string(),
            )
        }
        (openless_core::CredentialNamespace::Omni, OMNI_TEMPERATURE_ACCOUNT) => {
            CredentialsVault::set_omni_temperature_async(key.provider_id.clone(), value.to_string())
        }
        (openless_core::CredentialNamespace::Marketplace, MARKETPLACE_GITHUB_TOKEN_ACCOUNT) => {
            if value.trim().is_empty() {
                CredentialsVault::remove_marketplace_github_token_async()
            } else {
                CredentialsVault::set_marketplace_github_token_async(value.to_string())
            }
        }
        (openless_core::CredentialNamespace::Application, CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT) => {
            if value.trim().is_empty() {
                CredentialsVault::remove_cloud_sync_custom_token_async()
            } else {
                CredentialsVault::set_cloud_sync_custom_token_async(value.to_string())
            }
        }
        (openless_core::CredentialNamespace::Application, "web_search.config") => {
            CredentialsVault::set_web_search_config_async(value.to_string())
        }
        (openless_core::CredentialNamespace::Application, "deepseek_suite.config") => {
            CredentialsVault::set_deepseek_suite_config_async(value.to_string())
        }
        (openless_core::CredentialNamespace::Application, _) => {
            return Err(invalid_credential_key(key));
        }
        _ => {
            let account = parse_vault_account(key)?;
            if let Some(provider) = key.provider_id.clone() {
                match account_provider_kind(account) {
                    CredentialProviderKind::Asr => CredentialsVault::set_for_asr_provider_async(
                        provider,
                        account,
                        value.to_string(),
                    ),
                    CredentialProviderKind::Llm => CredentialsVault::set_for_llm_provider_async(
                        provider,
                        account,
                        value.to_string(),
                    ),
                    CredentialProviderKind::Omni => CredentialsVault::set_for_omni_provider_async(
                        provider,
                        account,
                        value.to_string(),
                    ),
                }
            } else if value.is_empty() {
                CredentialsVault::remove_async(account)
            } else {
                CredentialsVault::set_async(account, value.to_string())
            }
        }
    };
    Ok(future)
}

fn parse_vault_account(
    key: &openless_core::CredentialKey,
) -> Result<CredentialAccount, openless_core::BackendError> {
    let account = parse_account(&key.account).map_err(|_| invalid_credential_key(key))?;
    let expected_namespace = match account {
        CredentialAccount::ArkApiKey
        | CredentialAccount::ArkModelId
        | CredentialAccount::ArkEndpoint => openless_core::CredentialNamespace::Llm,
        CredentialAccount::OmniApiKey
        | CredentialAccount::OmniEndpoint
        | CredentialAccount::OmniModel => openless_core::CredentialNamespace::Omni,
        _ => openless_core::CredentialNamespace::Asr,
    };
    if key.namespace != expected_namespace {
        return Err(invalid_credential_key(key));
    }
    Ok(account)
}

fn invalid_credential_key(key: &openless_core::CredentialKey) -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::InvalidArgument,
        format!("unsupported credential account: {}", key.account),
    )
}

fn credential_persistence_error(error: anyhow::Error) -> openless_core::BackendError {
    if let Some(error) = error.downcast_ref::<openless_core::BackendError>() {
        return error.clone();
    }
    for cause in error.chain() {
        if let Some(backend) = cause.downcast_ref::<openless_core::BackendError>() {
            return backend.clone();
        }
    }
    let code = if error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<crate::persistence::VaultCommitFailure>(),
            Some(crate::persistence::VaultCommitFailure::Unknown)
        )
    }) {
        openless_core::BackendErrorCode::OutcomeUnknown
    } else {
        openless_core::BackendErrorCode::Persistence
    };
    openless_core::BackendError::new(code, crate::persistence::redacted_vault_error_message(&error))
}

fn local_asr_configured(
    provider: &str,
    model_store: Option<&openless_core::ModelStore>,
    sherpa_model: Option<&str>,
) -> Option<bool> {
    if provider == "apple-speech" {
        return Some(cfg!(target_os = "macos"));
    }
    if crate::build_identity::is_retired_asr_provider(provider) {
        return Some(false);
    }
    if let Some(model) =
        openless_core::experimental_asr::ExperimentalAsrModel::from_provider(provider)
    {
        #[cfg(target_os = "macos")]
        return Some(
            crate::asr::local::experimental::ExperimentalNativeRuntime::unavailable(model)
                .is_none()
                && model_store
                    .is_some_and(|store| store.is_installed(&model.target()).unwrap_or(false)),
        );
        #[cfg(windows)]
        {
            let _ = model;
            return Some(false);
        }
    }
    if provider == FOUNDRY_LOCAL_PROVIDER_ID {
        return Some(cfg!(windows));
    }
    if provider == crate::asr::local::sherpa::PROVIDER_ID {
        return Some(
            cfg!(windows)
                && sherpa_model.is_none_or(|model| {
                    openless_core::LocalAsrTarget::parse(
                        openless_core::LocalAsrRuntime::SherpaOnnx,
                        model,
                    )
                    .ok()
                    .is_some_and(|target| {
                        model_store
                            .is_some_and(|store| store.is_installed(&target).unwrap_or(false))
                    })
                }),
        );
    }
    None
}

fn configured(field: &Option<String>) -> bool {
    field
        .as_ref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

pub(crate) fn omni_configured_for_active_provider(snap: &CredentialsSnapshot) -> bool {
    let realtime =
        openless_core::provider_rules::is_realtime_omni_provider(&snap.active_omni_provider);
    let explicit_headers = realtime
        && snap.omni_realtime_auth_mode.unwrap_or_default()
            == openless_core::omni::realtime_options::RealtimeAuthMode::Headers;
    let mut configuration = credential_configuration(snap, "", false);
    if explicit_headers {
        configuration.omni_api_key = true;
    }
    let descriptor_configured =
        openless_core::provider_rules::omni_configured(&snap.active_omni_provider, &configuration);
    if !descriptor_configured || !realtime {
        return descriptor_configured;
    }
    explicit_headers || configured(&snap.omni_api_key)
}

fn credential_configuration(
    snap: &CredentialsSnapshot,
    llm_provider: &str,
    codex_oauth: bool,
) -> openless_core::provider_rules::CredentialConfiguration {
    let llm_endpoint = snap
        .ark_endpoint
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    openless_core::provider_rules::CredentialConfiguration {
        asr_api_key: configured(&snap.asr_api_key),
        asr_endpoint: configured(&snap.asr_endpoint),
        asr_model: configured(&snap.asr_model),
        volcengine_service: snap.volcengine_service.clone(),
        volcengine_auth_mode: snap.volcengine_auth_mode.clone(),
        volcengine_app_key: configured(&snap.volcengine_app_key),
        volcengine_access_key: configured(&snap.volcengine_access_key),
        volcengine_api_key: configured(&snap.volcengine_api_key),
        volcengine_resource_id: configured(&snap.volcengine_resource_id),
        xfyun_app_id: configured(&snap.xfyun_app_id),
        xfyun_api_key: configured(&snap.xfyun_api_key),
        tencent_cloud_app_id: configured(&snap.tencent_cloud_app_id),
        tencent_cloud_secret_id: configured(&snap.tencent_cloud_secret_id),
        tencent_cloud_secret_key: configured(&snap.tencent_cloud_secret_key),
        llm_api_key: configured(&snap.ark_api_key),
        llm_endpoint: llm_endpoint.is_some(),
        llm_api_key_required: openless_core::provider_rules::api_key_required(
            openless_core::ProviderKind::Llm,
            llm_provider,
            llm_endpoint,
        ),
        llm_model: configured(&snap.ark_model_id),
        codex_oauth,
        omni_api_key: configured(&snap.omni_api_key),
        omni_endpoint: configured(&snap.omni_endpoint),
        omni_model: configured(&snap.omni_model),
    }
}

fn parse_account(s: &str) -> Result<CredentialAccount, String> {
    match s {
        "volcengine.app_key" => Ok(CredentialAccount::VolcengineAppKey),
        "volcengine.access_key" => Ok(CredentialAccount::VolcengineAccessKey),
        "volcengine.resource_id" => Ok(CredentialAccount::VolcengineResourceId),
        "volcengine.service" => Ok(CredentialAccount::VolcengineService),
        "volcengine.auth_mode" => Ok(CredentialAccount::VolcengineAuthMode),
        "volcengine.api_key" => Ok(CredentialAccount::VolcengineApiKey),
        "ark.api_key" => Ok(CredentialAccount::ArkApiKey),
        "ark.model_id" => Ok(CredentialAccount::ArkModelId),
        "ark.endpoint" => Ok(CredentialAccount::ArkEndpoint),
        "asr.api_key" => Ok(CredentialAccount::AsrApiKey),
        "asr.endpoint" => Ok(CredentialAccount::AsrEndpoint),
        "asr.model" => Ok(CredentialAccount::AsrModel),
        "asr.vocabulary_id" => Ok(CredentialAccount::AsrVocabularyId),
        "asr.advanced_config" => Ok(CredentialAccount::AsrAdvancedConfig),
        "xfyun.app_id" => Ok(CredentialAccount::XfyunAppId),
        "xfyun.api_key" => Ok(CredentialAccount::XfyunApiKey),
        "tencent_cloud.app_id" => Ok(CredentialAccount::TencentCloudAppId),
        "tencent_cloud.secret_id" => Ok(CredentialAccount::TencentCloudSecretId),
        "tencent_cloud.secret_key" => Ok(CredentialAccount::TencentCloudSecretKey),
        "omni.api_key" => Ok(CredentialAccount::OmniApiKey),
        "omni.endpoint" => Ok(CredentialAccount::OmniEndpoint),
        "omni.model" => Ok(CredentialAccount::OmniModel),
        _ => Err(format!("unknown account: {s}")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CredentialProviderKind {
    Asr,
    Llm,
    Omni,
}

fn account_provider_kind(account: CredentialAccount) -> CredentialProviderKind {
    match account {
        CredentialAccount::ArkApiKey
        | CredentialAccount::ArkModelId
        | CredentialAccount::ArkEndpoint => CredentialProviderKind::Llm,
        CredentialAccount::VolcengineAppKey
        | CredentialAccount::VolcengineAccessKey
        | CredentialAccount::VolcengineResourceId
        | CredentialAccount::VolcengineService
        | CredentialAccount::VolcengineAuthMode
        | CredentialAccount::VolcengineApiKey
        | CredentialAccount::AsrApiKey
        | CredentialAccount::AsrEndpoint
        | CredentialAccount::AsrModel
        | CredentialAccount::AsrVocabularyId
        | CredentialAccount::AsrAdvancedConfig
        | CredentialAccount::XfyunAppId
        | CredentialAccount::XfyunApiKey
        | CredentialAccount::TencentCloudAppId
        | CredentialAccount::TencentCloudSecretId
        | CredentialAccount::TencentCloudSecretKey => CredentialProviderKind::Asr,
        CredentialAccount::OmniApiKey
        | CredentialAccount::OmniEndpoint
        | CredentialAccount::OmniModel => CredentialProviderKind::Omni,
    }
}
