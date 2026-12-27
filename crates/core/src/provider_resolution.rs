use std::sync::Arc;

use crate::credentials::{
    CredentialKey, CredentialNamespace, CredentialStore, ProviderBinding, ProviderChannelId,
    ProviderSlot, ProviderType, Selection, ASR_MODEL_ACCOUNT, LLM_MODEL_ACCOUNT,
    OMNI_MODEL_ACCOUNT,
};
use crate::dictation_context::ProviderInvocation;
use crate::errors::{BackendError, BackendErrorCode};
use crate::shared_types::{effective_pipeline_mode, PipelineMode, UserPreferences};

/// All foreground, startup and onboarding status snapshots apply the same account policy.
pub(crate) async fn credentials_status(
    store: &dyn CredentialStore,
    preferences: UserPreferences,
) -> Result<crate::CredentialsStatus, BackendError> {
    if preferences.pipeline_mode == PipelineMode::Deepseek {
        return crate::deepseek_suite::credentials_status(store, preferences).await;
    }
    let mode = effective_pipeline_mode(
        preferences.multimodal_pipeline_enabled,
        preferences.pipeline_mode,
    );
    let fallback = preferences.active_llm_provider.clone();
    let mut status = store.status(preferences).await?;
    status.pipeline_mode = mode;
    status.omni_configured &= mode == PipelineMode::Multimodal;
    if status.active_llm_provider == crate::siwc::PROVIDER_ID || store.siwc().is_some() {
        let selected = store
            .provider_selection(ProviderSlot::Llm, &fallback)
            .await?;
        if selected.provider_type() == crate::siwc::PROVIDER_ID {
            let id = selected.channel_id();
            let model = read_model(store, ProviderSlot::Llm, Some(id.into())).await?;
            status.llm_configured = linked_account_ready(store, id, model.as_deref()).await?;
            status.ark_configured = status.llm_configured;
        }
    }
    Ok(status)
}

async fn linked_account_ready(
    store: &dyn CredentialStore,
    id: &str,
    model: Option<&str>,
) -> Result<bool, BackendError> {
    let Some(service) = store.siwc() else {
        return Ok(false);
    };
    if model.is_none_or(|value| value.trim().is_empty()) {
        return Ok(false);
    }
    let session = service
        .status(id)
        .await
        .map_err(crate::siwc::SiwcError::into_backend)?;
    Ok(matches!(
        session.state.as_str(),
        "connected" | "usage_limited"
    ))
}

/// Evaluate the exact route captured for this submission. Host OAuth status
/// is the same local probe used by the settings and onboarding snapshots.
pub(crate) async fn llm_ready(
    store: &dyn CredentialStore,
    route: &ProviderInvocation,
    preferences: &UserPreferences,
) -> bool {
    use crate::credentials::{LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT};
    use crate::provider_rules::{api_key_required, llm_configured, CredentialConfiguration};
    let id = route.provider_id.trim();
    let protocol = route.provider_type.trim();
    if id.is_empty() || protocol.is_empty() {
        return false;
    }
    if id == crate::deepseek_suite::CHANNEL_ID
        && preferences.pipeline_mode == PipelineMode::Deepseek
    {
        return crate::deepseek_suite::DeepSeekSuiteConfig::load(store)
            .await
            .is_ok_and(|config| config.configured());
    }
    if protocol == crate::siwc::PROVIDER_ID {
        return linked_account_ready(store, id, route.model.as_deref())
            .await
            .unwrap_or(false);
    }
    if protocol == crate::polish::CODEX_OAUTH_PROVIDER_ID {
        return store
            .status(preferences.clone())
            .await
            .is_ok_and(|status| status.active_llm_provider == protocol && status.llm_configured);
    }
    let read = |account: &'static str| async move {
        let key = CredentialKey::new(CredentialNamespace::Llm, Some(id.to_owned()), account)?;
        optional(store.read(key).await)
    };
    let (Ok(key), Ok(endpoint)) =
        tokio::join!(read(LLM_API_KEY_ACCOUNT), read(LLM_ENDPOINT_ACCOUNT))
    else {
        return false;
    };
    let endpoint = endpoint
        .as_ref()
        .map(|v| v.expose_secret().trim())
        .filter(|s| !s.is_empty());
    llm_configured(
        protocol,
        &CredentialConfiguration {
            llm_api_key: key.is_some_and(|value| !value.expose_secret().trim().is_empty()),
            llm_endpoint: endpoint.is_some(),
            llm_api_key_required: api_key_required(crate::ProviderKind::Llm, protocol, endpoint),
            llm_model: route
                .model
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()),
            ..Default::default()
        },
    )
}

pub(crate) async fn active_llm_ready(
    store: &Arc<dyn CredentialStore>,
    preferences: &UserPreferences,
) -> bool {
    let route = if preferences.pipeline_mode == PipelineMode::Deepseek {
        crate::deepseek_suite::invocation(false)
    } else {
        let Ok(route) =
            resolve_session_provider(store, ProviderSlot::Llm, &preferences.active_llm_provider)
                .await
        else {
            return false;
        };
        route
    };
    llm_ready(store.as_ref(), &route, preferences).await
}

pub(crate) async fn directory_selection<S: CredentialStore + ?Sized>(
    store: &S,
    slot: ProviderSlot,
    preference: &str,
) -> Result<Selection, BackendError> {
    if let Some(kind) = slot.channel_kind() {
        let channels = optional(store.list_channels(kind).await)?;
        if !channels.is_empty() {
            return Ok(Selection::resolve(&channels, "", ""));
        }
    }
    let legacy = optional(store.active_provider(slot).await)?;
    Ok(Selection::resolve(&[], &legacy, preference))
}

// Older hosts may not implement a directory or model override. A locked or
// unreadable vault must never be treated as a missing value.
fn optional<T: Default>(result: Result<T, BackendError>) -> Result<T, BackendError> {
    match result {
        Err(error) if error.code == BackendErrorCode::Unsupported => Ok(T::default()),
        other => other,
    }
}

pub(crate) fn require_binding(selection: Selection) -> Result<ProviderBinding, BackendError> {
    match selection {
        Selection::Active(binding) => Ok(binding),
        Selection::Disabled { .. } => Err(BackendError::new(
            BackendErrorCode::InvalidState,
            "no provider channel is enabled",
        )),
        Selection::Unconfigured => Err(BackendError::new(
            BackendErrorCode::Provider,
            "provider channel is not configured",
        )),
    }
}

pub(crate) async fn resolve_session_provider(
    credential_store: &Arc<dyn CredentialStore>,
    slot: ProviderSlot,
    preference_fallback: &str,
) -> Result<ProviderInvocation, BackendError> {
    let selected = credential_store
        .provider_selection(slot, preference_fallback)
        .await?;
    let binding = require_binding(selected)?;
    channel_invocation(
        credential_store,
        slot,
        binding.channel_id,
        binding.provider_type,
    )
    .await
}

pub(crate) async fn channel_invocation(
    credential_store: &Arc<dyn CredentialStore>,
    slot: ProviderSlot,
    provider_id: String,
    provider_type: String,
) -> Result<ProviderInvocation, BackendError> {
    let mut invocation =
        scoped_invocation(credential_store.as_ref(), slot, provider_id, provider_type).await?;
    // An unscoped Omni key belongs to the active provider only. A historical
    // or explicitly addressed channel must not inherit its model.
    if slot == ProviderSlot::Omni && invocation.model.is_none() {
        invocation.model = read_model(credential_store.as_ref(), slot, None).await?;
    }
    Ok(invocation)
}

pub(crate) async fn scoped_invocation(
    store: &dyn CredentialStore,
    slot: ProviderSlot,
    provider_id: String,
    provider_type: String,
) -> Result<ProviderInvocation, BackendError> {
    let id = ProviderChannelId::new(provider_id)?.into_inner();
    let protocol = ProviderType::new(provider_type)?.into_inner();
    let model = read_model(store, slot, Some(id.clone())).await?;
    let context_limit_minutes = if slot == ProviderSlot::Llm {
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some(id.clone()),
            crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT,
        )?;
        match optional(store.read(key).await)? {
            None => None,
            Some(value) => {
                crate::llm_protocol::parse_context_limit(value.expose_secret()).unwrap_or(Some(0))
            }
        }
    } else {
        None
    };
    Ok(ProviderInvocation {
        model,
        context_limit_minutes,
        ..ProviderInvocation::new(id, protocol)
    })
}

async fn read_model(
    store: &dyn CredentialStore,
    slot: ProviderSlot,
    scope: Option<String>,
) -> Result<Option<String>, BackendError> {
    let (namespace, account) = match slot {
        ProviderSlot::Asr => (CredentialNamespace::Asr, ASR_MODEL_ACCOUNT),
        ProviderSlot::Llm => (CredentialNamespace::Llm, LLM_MODEL_ACCOUNT),
        ProviderSlot::Omni => (CredentialNamespace::Omni, OMNI_MODEL_ACCOUNT),
    };
    let key = CredentialKey::new(namespace, scope, account)?;
    Ok(optional(store.read(key).await)?
        .map(crate::credentials::SecretValue::into_exposed)
        .filter(|value| !value.trim().is_empty()))
}

pub(crate) async fn resolve_selection_text_provider(
    credential_store: &Arc<dyn CredentialStore>,
    preferences: &UserPreferences,
) -> Result<ProviderInvocation, BackendError> {
    let mode = effective_pipeline_mode(
        preferences.multimodal_pipeline_enabled,
        preferences.pipeline_mode,
    );
    match mode {
        PipelineMode::Deepseek => Ok(crate::deepseek_suite::invocation(false)),
        PipelineMode::Multimodal => {
            resolve_active_omni_provider_invocation(
                credential_store,
                &preferences.active_omni_provider,
            )
            .await
        }
        PipelineMode::Traditional => {
            resolve_session_provider(
                credential_store,
                ProviderSlot::Llm,
                &preferences.active_llm_provider,
            )
            .await
        }
    }
}

pub(crate) async fn resolve_active_omni_provider_invocation(
    credential_store: &Arc<dyn CredentialStore>,
    preference_fallback: &str,
) -> Result<ProviderInvocation, BackendError> {
    resolve_session_provider(credential_store, ProviderSlot::Omni, preference_fallback).await
}

pub(crate) async fn resolve_omni_provider_invocation(
    credential_store: &Arc<dyn CredentialStore>,
    provider_id: &str,
) -> Result<ProviderInvocation, BackendError> {
    scoped_invocation(
        credential_store.as_ref(),
        ProviderSlot::Omni,
        provider_id.into(),
        provider_id.into(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{
        ChannelKind, ChannelMutation, ChannelMutationResult, ChannelSummary, CredentialDirectory,
        CredentialMetadata, CredentialMetadataStore, InMemoryCredentialStore, SecretValue,
    };

    #[tokio::test]
    async fn readiness_starts_both_independent_store_reads_before_waiting() {
        use crate::credentials::{LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT};
        use futures_util::future::BoxFuture;

        struct PairedReads(Arc<tokio::sync::Barrier>);
        impl CredentialStore for PairedReads {
            fn read(
                &self,
                key: CredentialKey,
            ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
                let pair = self.0.clone();
                Box::pin(async move {
                    pair.wait().await;
                    match key.account.as_str() {
                        LLM_API_KEY_ACCOUNT => Ok(Some(SecretValue::new("fixture"))),
                        LLM_ENDPOINT_ACCOUNT => Ok(None),
                        _ => panic!("unexpected account"),
                    }
                })
            }
            fn status(
                &self,
                _: UserPreferences,
            ) -> BoxFuture<'static, Result<crate::CredentialsStatus, BackendError>> {
                panic!("readiness does not require a complete status snapshot")
            }
            fn write(
                &self,
                _: CredentialKey,
                _: SecretValue,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                panic!("read-only")
            }
            fn remove(&self, _: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
                panic!("read-only")
            }
        }
        let store = PairedReads(Arc::new(tokio::sync::Barrier::new(2)));
        let route = ProviderInvocation::new("cloud", "ark");
        let prefs = UserPreferences::default();
        assert!(tokio::time::timeout(
            std::time::Duration::from_secs(1),
            llm_ready(&store, &route, &prefs),
        )
        .await
        .expect("both reads must make progress"));
    }

    #[tokio::test]
    async fn llm_readiness_requires_the_actual_account_model_or_api_key() {
        let store = InMemoryCredentialStore::default();
        let prefs = UserPreferences::default();
        let ark = ProviderInvocation::new("cloud", "ark");
        assert!(!llm_ready(&store, &ark, &prefs).await);
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("cloud".into()),
            crate::credentials::LLM_API_KEY_ACCOUNT,
        )
        .unwrap();
        store
            .write(key, SecretValue::new("fixture-key"))
            .await
            .unwrap();
        assert!(llm_ready(&store, &ark, &prefs).await);
        assert!(!llm_ready(&store, &ProviderInvocation::new("", "ark"), &prefs).await);
        let mut local = ProviderInvocation::new("local", "lmstudio");
        assert!(!llm_ready(&store, &local, &prefs).await);
        local.model = Some("loaded".into());
        assert!(llm_ready(&store, &local, &prefs).await);
        let codex = ProviderInvocation::new("linked", crate::polish::CODEX_OAUTH_PROVIDER_ID);
        assert!(!llm_ready(&store, &codex, &prefs).await);
        let mut status = store.status(prefs.clone()).await.unwrap();
        status.active_llm_provider = codex.provider_type.clone();
        status.llm_configured = true;
        store.set_status(status);
        assert!(llm_ready(&store, &codex, &prefs).await);
        let mut unlinked = ProviderInvocation::new("linked", crate::siwc::PROVIDER_ID);
        unlinked.model = Some("available-model".into());
        assert!(!llm_ready(&store, &unlinked, &prefs).await);
    }

    async fn restored_store(enabled: bool, stale: &str) -> Arc<InMemoryCredentialStore> {
        let store = Arc::new(InMemoryCredentialStore::default());
        store
            .save_metadata(CredentialMetadata::from_parts(
                vec![
                    ChannelSummary {
                        id: "old-local".into(),
                        name: String::new(),
                        provider_type: "local-qwen3-mlx".into(),
                        enabled: false,
                        order: 2,
                        last_test: None,
                    },
                    ChannelSummary {
                        id: "cloud-account".into(),
                        name: String::new(),
                        provider_type: "tencent-cloud".into(),
                        enabled,
                        order: 0,
                        last_test: None,
                    },
                ],
                vec![],
                stale,
                "",
                "",
                0,
            ))
            .await
            .unwrap();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Asr,
                    Some("cloud-account".into()),
                    "asr.model",
                )
                .unwrap(),
                SecretValue::new("Hy-ASR-3.0-preview"),
            )
            .await
            .unwrap();
        store
    }

    #[tokio::test]
    async fn restored_channel_selection_resolves_actual_cloud_id_protocol_and_model() {
        for stale in ["local-qwen3-mlx", "old-local", "missing", ""] {
            let credential_store: Arc<dyn CredentialStore> = restored_store(true, stale).await;
            let resolved =
                resolve_session_provider(&credential_store, ProviderSlot::Asr, "local-qwen3-mlx")
                    .await
                    .unwrap();
            assert_eq!(resolved.provider_id, "cloud-account");
            assert_eq!(resolved.provider_type, "tencent-cloud");
            assert_eq!(resolved.model.as_deref(), Some("Hy-ASR-3.0-preview"));
        }
    }

    #[tokio::test]
    async fn all_disabled_channels_block_legacy_preference_fallback() {
        let credential_store: Arc<dyn CredentialStore> =
            restored_store(false, "local-qwen3-mlx").await;
        let error =
            resolve_session_provider(&credential_store, ProviderSlot::Asr, "local-qwen3-mlx")
                .await
                .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidState);
    }

    #[tokio::test]
    async fn reordered_asr_channel_wins_over_stale_preference() {
        let store = Arc::new(InMemoryCredentialStore::default());
        let directory = CredentialDirectory::new(store.clone());
        for provider_type in ["foundry-local-whisper", "volcengine", "volcengine"] {
            directory
                .mutate_channel(ChannelMutation::Create {
                    kind: ChannelKind::Asr,
                    provider_type: provider_type.into(),
                    name: provider_type.into(),
                })
                .await
                .unwrap();
        }
        directory
            .mutate_channel(ChannelMutation::Reorder {
                kind: ChannelKind::Asr,
                ids: vec![
                    "volcengine-2".into(),
                    "volcengine".into(),
                    "foundry-local-whisper".into(),
                ],
            })
            .await
            .unwrap();
        assert_eq!(
            directory.active_provider(ProviderSlot::Asr).await.unwrap(),
            "volcengine-2"
        );

        let credential_store: Arc<dyn CredentialStore> = store;
        for stale_preference in ["foundry-local-whisper", "volcengine"] {
            let resolved =
                resolve_session_provider(&credential_store, ProviderSlot::Asr, stale_preference)
                    .await
                    .unwrap();
            assert_eq!(resolved.provider_id, "volcengine-2");
            assert_eq!(resolved.provider_type, "volcengine");
        }
    }

    #[tokio::test]
    async fn empty_asr_selection_uses_legacy_preference_fallback() {
        let credential_store: Arc<dyn CredentialStore> =
            Arc::new(InMemoryCredentialStore::default());
        let resolved = resolve_session_provider(&credential_store, ProviderSlot::Asr, "volcengine")
            .await
            .unwrap();
        assert_eq!(resolved.provider_id, "volcengine");
        assert_eq!(resolved.provider_type, "volcengine");
    }

    #[tokio::test]
    async fn selection_text_provider_follows_the_active_pipeline() {
        use crate::shared_types::UserPreferences;

        let store = Arc::new(InMemoryCredentialStore::default());
        let directory = CredentialDirectory::new(store.clone());
        let created = directory
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai-compatible".into(),
                name: "Selection LLM".into(),
            })
            .await
            .unwrap();
        let ChannelMutationResult::Created(llm_id) = created else {
            panic!("LLM channel should be created");
        };
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some(llm_id.clone()),
                    crate::credentials::LLM_MODEL_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("llm-model"),
            )
            .await
            .unwrap();
        directory
            .set_active_provider(ProviderSlot::Omni, "dashscope-omni".into())
            .await
            .unwrap();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Omni,
                    Some("dashscope-omni".into()),
                    crate::credentials::OMNI_API_KEY_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("omni-key"),
            )
            .await
            .unwrap();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Omni,
                    Some("dashscope-omni".into()),
                    crate::credentials::OMNI_MODEL_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("omni-model"),
            )
            .await
            .unwrap();

        let credential_store: Arc<dyn CredentialStore> = store.clone();
        let mut preferences = UserPreferences {
            multimodal_pipeline_enabled: true,
            pipeline_mode: crate::shared_types::PipelineMode::Traditional,
            active_llm_provider: "stale-llm".into(),
            active_omni_provider: "stale-omni".into(),
            ..Default::default()
        };

        let traditional = resolve_selection_text_provider(&credential_store, &preferences)
            .await
            .unwrap();
        assert_eq!(traditional.provider_id, llm_id);
        assert_eq!(traditional.provider_type, "openai-compatible");
        assert_eq!(traditional.model.as_deref(), Some("llm-model"));

        preferences.multimodal_pipeline_enabled = false;
        preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
        let gated = resolve_selection_text_provider(&credential_store, &preferences)
            .await
            .unwrap();
        assert_eq!(gated.provider_id, llm_id);
        assert_eq!(gated.provider_type, "openai-compatible");

        preferences.multimodal_pipeline_enabled = true;
        preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
        let multimodal = resolve_selection_text_provider(&credential_store, &preferences)
            .await
            .unwrap();
        assert_eq!(multimodal.provider_id, "dashscope-omni");
        assert_eq!(multimodal.provider_type, "dashscope-omni");
        assert_eq!(multimodal.model.as_deref(), Some("omni-model"));

        directory
            .mutate_channel(ChannelMutation::SetEnabled {
                kind: ChannelKind::Llm,
                id: llm_id,
                enabled: false,
            })
            .await
            .unwrap();
        let llm_error = resolve_session_provider(&credential_store, ProviderSlot::Llm, "ark")
            .await
            .unwrap_err();
        assert_eq!(llm_error.code, BackendErrorCode::InvalidState);
        let multimodal = resolve_selection_text_provider(&credential_store, &preferences)
            .await
            .unwrap();
        assert_eq!(multimodal.provider_id, "dashscope-omni");
        assert_eq!(multimodal.provider_type, "dashscope-omni");
        assert_eq!(multimodal.model.as_deref(), Some("omni-model"));
    }
}
