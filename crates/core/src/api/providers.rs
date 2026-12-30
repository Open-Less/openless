//! Provider settings, runtime ownership and session routing.
use super::*;
use crate::credentials::{channel_changed, ChannelTestSummary, ProviderBinding, Selection};
use crate::provider_resolution::{channel_invocation, require_binding};

fn test_timestamp() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

impl OpenLessBackend {
    pub fn siwc_service(&self) -> Result<Arc<crate::siwc::SiwcService>, BackendError> {
        self.deps
            .credential_store
            .siwc()
            .ok_or_else(|| crate::siwc::error("unavailable").into_backend())
    }

    pub async fn siwc_for_channel(
        &self,
        channel: &str,
    ) -> Result<Arc<crate::siwc::SiwcService>, BackendError> {
        if !self
            .list_channels(ChannelKind::Llm)
            .await?
            .iter()
            .any(|c| c.id == channel && c.provider_type == crate::siwc::PROVIDER_ID)
        {
            return Err(crate::siwc::error("channel_missing").into_backend());
        }
        self.siwc_service()
    }

    pub async fn begin_siwc_sign_in(
        &self,
        channel: String,
        new_account: bool,
        enable_usage: bool,
    ) -> Result<crate::siwc::SiwcLaunch, BackendError> {
        let service = self.siwc_for_channel(&channel).await?;
        let launch = service
            .begin_sign_in(channel.clone(), new_account, enable_usage)
            .await
            .map_err(crate::siwc::SiwcError::into_backend)?;
        // Storage/browser preparation can race channel deletion or a provider switch.
        let current = self.siwc_for_channel(&channel).await;
        if current.is_ok() && service.authorizing(&channel, &launch.attempt_id) {
            return Ok(launch);
        }
        service
            .cancel_attempt(&channel, &launch.attempt_id)
            .await
            .map_err(crate::siwc::SiwcError::into_backend)?;
        current?;
        Err(crate::siwc::error("cancelled").into_backend())
    }

    pub async fn get_credentials_status(&self) -> Result<CredentialsStatus, BackendError> {
        let status = crate::provider_resolution::credentials_status(
            self.deps.credential_store.as_ref(),
            self.get_preferences(),
        )
        .await?;
        self.state
            .write()
            .expect("backend state lock poisoned")
            .credentials = status.clone();
        Ok(status)
    }

    pub async fn read_credential(
        &self,
        key: CredentialKey,
    ) -> Result<Option<SecretValue>, BackendError> {
        self.deps.credential_store.read(key).await
    }

    pub async fn set_credential(
        &self,
        key: CredentialKey,
        value: SecretValue,
    ) -> Result<CredentialsStatus, BackendError> {
        let value = if key.account == crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT {
            if key.namespace != crate::CredentialNamespace::Llm {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "llmContextWindowInvalid",
                ));
            }
            let Some(minutes) = crate::llm_protocol::parse_context_limit(value.expose_secret())?
            else {
                return self.remove_credential(key).await;
            };
            SecretValue::new(minutes.to_string())
        } else {
            value
        };
        if key.namespace == crate::CredentialNamespace::Llm
            && crate::llm_protocol::CONFIG_ACCOUNTS.contains(&key.account.as_str())
        {
            crate::llm_protocol::LlmProtocolConfig::default()
                .apply(&key.account, value.expose_secret())?;
        }
        let invalidate = if key.namespace == crate::CredentialNamespace::Llm {
            let id = match &key.provider_id {
                Some(id) => id.clone(),
                None => self.active_provider(ProviderSlot::Llm).await?,
            };
            self.list_channels(ChannelKind::Llm)
                .await?
                .into_iter()
                .find(|channel| channel.id == id)
                .map(|_| id)
        } else {
            None
        };
        self.deps.credential_store.write(key, value).await?;
        if let Some(id) = invalidate {
            self.deps
                .credential_store
                .mutate_channel(ChannelMutation::InvalidateTest {
                    kind: ChannelKind::Llm,
                    id,
                })
                .await?;
        }
        self.refresh_and_publish_credentials().await
    }

    pub async fn remove_credential(
        &self,
        key: CredentialKey,
    ) -> Result<CredentialsStatus, BackendError> {
        self.deps.credential_store.remove(key).await?;
        self.refresh_and_publish_credentials().await
    }

    pub async fn list_channels(
        &self,
        kind: ChannelKind,
    ) -> Result<Vec<ChannelSummary>, BackendError> {
        self.deps.credential_store.list_channels(kind).await
    }

    pub async fn create_channel(
        &self,
        kind: ChannelKind,
        provider_type: String,
        name: String,
    ) -> Result<String, BackendError> {
        let context_limit = (kind == ChannelKind::Llm)
            .then(|| crate::llm_protocol::default_channel_context_limit(&provider_type))
            .flatten();
        let result = if context_limit.is_some() {
            // An interrupted provisioning step must leave the channel disabled.
            self.deps
                .credential_store
                .mutate_channel(ChannelMutation::CreateDisabled {
                    kind,
                    provider_type,
                    name,
                })
                .await?
        } else {
            self.apply_channel_mutation(ChannelMutation::Create {
                kind,
                provider_type,
                name,
            })
            .await?
        };
        let ChannelMutationResult::Created(id) = result else {
            return Err(BackendError::new(
                BackendErrorCode::Internal,
                "credential store returned an invalid create-channel result",
            ));
        };
        if let Some(minutes) = context_limit {
            let key = CredentialKey::new(
                crate::CredentialNamespace::Llm,
                Some(id.clone()),
                crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT,
            )?;
            if let Err(error) = self
                .deps
                .credential_store
                .write(key, SecretValue::new(minutes.to_string()))
                .await
            {
                let _ = self.refresh_and_publish_credentials().await;
                return Err(error);
            }
            self.set_channel_enabled(kind, id.clone(), true).await?;
        }
        Ok(id)
    }

    /// Change an unfinished LLM draft while preserving explicit user choices.
    /// The caller supplies the last automatic value it owns. A user-edited
    /// draft uses the ordinary provider switch instead.
    pub async fn switch_llm_draft_provider(
        &self,
        id: &str,
        next: &str,
        owned_limit: &mut Option<u32>,
    ) -> Result<(), BackendError> {
        use crate::llm_protocol::{
            default_channel_context_limit, parse_context_limit, CONTEXT_WINDOW_ACCOUNT,
        };
        let key = CredentialKey::new(
            crate::CredentialNamespace::Llm,
            Some(id.into()),
            CONTEXT_WINDOW_ACCOUNT,
        )?;
        let read_limit = || async {
            let value = self.read_credential(key.clone()).await?;
            parse_context_limit(value.as_ref().map_or("", SecretValue::expose_secret))
        };
        let next_limit = default_channel_context_limit(next);
        let changing_default = *owned_limit != next_limit;
        let automatic = changing_default && read_limit().await? == *owned_limit;
        // Write the tighter policy while still on the old route. A failed
        // protocol change must never leave an active route with more history.
        if let Some(limit) = next_limit.filter(|_| automatic) {
            self.set_credential(key.clone(), SecretValue::new(limit.to_string()))
                .await?;
            *owned_limit = next_limit;
        }
        self.set_channel_provider_type(ChannelKind::Llm, id.to_owned(), next.to_owned())
            .await?;
        if automatic && next_limit.is_none() {
            if read_limit().await? == *owned_limit {
                self.remove_credential(key).await?;
            }
            *owned_limit = None;
        }
        Ok(())
    }

    pub async fn set_channel_provider_type(
        &self,
        kind: ChannelKind,
        id: String,
        provider_type: String,
    ) -> Result<(), BackendError> {
        let provider_type = provider_type.trim().to_string();
        if provider_type.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "provider type must not be blank",
            ));
        }
        if kind == ChannelKind::Asr {
            return self
                .apply_channel_mutation(ChannelMutation::SetProviderType {
                    kind,
                    id,
                    provider_type,
                })
                .await
                .map(|_| ());
        }
        let previous = self
            .list_channels(kind)
            .await?
            .into_iter()
            .find(|channel| channel.id == id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "unknown channel")
            })?;
        let key = CredentialKey::new(
            crate::CredentialNamespace::Llm,
            Some(id.clone()),
            crate::llm_protocol::REQUEST_FORMAT_ACCOUNT,
        )?;
        let service_tier_key = CredentialKey::new(
            crate::CredentialNamespace::Llm,
            Some(id.clone()),
            crate::llm_protocol::SERVICE_TIER_ACCOUNT,
        )?;
        let leaving_siwc = previous.provider_type == crate::siwc::PROVIDER_ID
            && previous.provider_type != provider_type;
        if leaving_siwc {
            self.siwc_service()?
                .cancel_sign_in(&id)
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
        }
        let siwc_channel = id.clone();
        let reset = kind == ChannelKind::Llm && previous.provider_type != provider_type;
        let (old_format, old_service_tier) = if reset {
            let old_format = self.deps.credential_store.read(key.clone()).await?;
            let old_service_tier = self
                .deps
                .credential_store
                .read(service_tier_key.clone())
                .await?;
            self.deps.credential_store.remove(key.clone()).await?;
            if let Err(error) = self
                .deps
                .credential_store
                .remove(service_tier_key.clone())
                .await
            {
                if let Some(value) = old_format.clone() {
                    self.deps.credential_store.write(key.clone(), value).await?;
                }
                return Err(error);
            }
            (old_format, old_service_tier)
        } else {
            (None, None)
        };
        let result = self
            .deps
            .credential_store
            .mutate_channel(ChannelMutation::SetProviderType {
                kind,
                id,
                provider_type,
            })
            .await
            .map(|_| ());
        if result.is_err() {
            if let Some(value) = old_format {
                self.deps.credential_store.write(key, value).await?;
            }
            if let Some(value) = old_service_tier {
                self.deps
                    .credential_store
                    .write(service_tier_key, value)
                    .await?;
            }
        }
        result?;
        if leaving_siwc {
            self.siwc_service()?
                .detach(siwc_channel)
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
        }
        self.refresh_and_publish_credentials().await.map(|_| ())
    }

    pub async fn delete_channel_if_blank(
        &self,
        kind: ChannelKind,
        id: String,
    ) -> Result<bool, BackendError> {
        if kind == ChannelKind::Llm
            && self
                .list_channels(kind)
                .await?
                .iter()
                .any(|c| c.id == id && c.provider_type == crate::siwc::PROVIDER_ID)
        {
            if let Some(service) = self.deps.credential_store.siwc() {
                if service
                    .has_binding(&id)
                    .await
                    .map_err(crate::siwc::SiwcError::into_backend)?
                {
                    return Ok(false);
                }
            }
        }
        match self
            .apply_channel_mutation(ChannelMutation::DeleteIfBlank { kind, id })
            .await?
        {
            ChannelMutationResult::DeletedIfBlank(deleted) => Ok(deleted),
            _ => Err(BackendError::new(
                BackendErrorCode::Internal,
                "credential store returned an invalid draft-cleanup result",
            )),
        }
    }

    pub async fn rename_channel(
        &self,
        kind: ChannelKind,
        id: String,
        name: String,
    ) -> Result<(), BackendError> {
        self.apply_channel_mutation(ChannelMutation::Rename { kind, id, name })
            .await
            .map(|_| ())
    }

    pub async fn delete_channel(&self, kind: ChannelKind, id: String) -> Result<(), BackendError> {
        if kind == ChannelKind::Asr {
            return self
                .apply_channel_mutation(ChannelMutation::Delete { kind, id })
                .await
                .map(|_| ());
        }
        let target = self
            .list_channels(kind)
            .await?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "unknown channel")
            })?;
        self.delete_matching_channel(kind, target).await
    }

    pub async fn delete_matching_channel(
        &self,
        kind: ChannelKind,
        target: ChannelSummary,
    ) -> Result<(), BackendError> {
        let service = self.deps.credential_store.siwc().filter(|_| {
            kind == ChannelKind::Llm && target.provider_type == crate::siwc::PROVIDER_ID
        });
        let cleanup = if let Some(service) = service {
            let pending = service
                .review_detach(&target.id)
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
            // Recheck after reading the account vault, before cancelling any attempt.
            if !self
                .list_channels(kind)
                .await?
                .iter()
                .any(|row| openless_domain::channel::channel_matches(row, &target))
            {
                return Err(channel_changed());
            }
            pending
                .cancel()
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
            Some(pending)
        } else {
            None
        };
        self.apply_channel_mutation(ChannelMutation::DeleteMatching { kind, target })
            .await?;
        if let Some(pending) = cleanup {
            pending
                .detach()
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
        }
        Ok(())
    }

    pub async fn set_channel_enabled(
        &self,
        kind: ChannelKind,
        id: String,
        enabled: bool,
    ) -> Result<(), BackendError> {
        self.apply_channel_mutation(ChannelMutation::SetEnabled { kind, id, enabled })
            .await
            .map(|_| ())
    }

    pub async fn reorder_channels(
        &self,
        kind: ChannelKind,
        ids: Vec<String>,
    ) -> Result<(), BackendError> {
        self.apply_channel_mutation(ChannelMutation::Reorder { kind, ids })
            .await
            .map(|_| ())
    }

    pub async fn record_channel_test(
        &self,
        kind: ChannelKind,
        id: String,
        ok: bool,
        latency_ms: Option<u32>,
        error: Option<String>,
    ) -> Result<(), BackendError> {
        let at = test_timestamp();
        self.apply_channel_mutation(ChannelMutation::RecordTest {
            kind,
            id,
            ok,
            latency_ms,
            at,
            error,
        })
        .await
        .map(|_| ())
    }

    pub(crate) async fn record_matching_channel_test(
        &self,
        kind: ChannelKind,
        binding: ProviderBinding,
        ok: bool,
        latency_ms: Option<u32>,
        error: Option<String>,
    ) -> Result<bool, BackendError> {
        let test = ChannelTestSummary {
            ok,
            latency_ms,
            at: test_timestamp(),
            error,
        };
        match self
            .apply_channel_mutation(ChannelMutation::RecordMatchingTest {
                kind,
                binding,
                test,
            })
            .await
        {
            Ok(_) => Ok(true),
            Err(error) if crate::credentials::is_channel_changed(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub async fn invalidate_channel_test(
        &self,
        kind: ChannelKind,
        id: String,
    ) -> Result<(), BackendError> {
        self.apply_channel_mutation(ChannelMutation::InvalidateTest { kind, id })
            .await
            .map(|_| ())
    }

    pub async fn invalidate_channel_tests(&self, kind: ChannelKind) -> Result<(), BackendError> {
        self.apply_channel_mutation(ChannelMutation::InvalidateTests { kind })
            .await
            .map(|_| ())
    }

    pub async fn active_provider(&self, slot: ProviderSlot) -> Result<String, BackendError> {
        let preferences = self.get_preferences();
        let fallback = match slot {
            ProviderSlot::Asr => &preferences.active_asr_provider,
            ProviderSlot::Llm => &preferences.active_llm_provider,
            ProviderSlot::Omni => &preferences.active_omni_provider,
        };
        Ok(self
            .deps
            .credential_store
            .provider_selection(slot, fallback)
            .await?
            .channel_id()
            .into())
    }

    pub async fn set_active_provider(
        &self,
        slot: ProviderSlot,
        provider_id: String,
    ) -> Result<CredentialsStatus, BackendError> {
        if provider_id.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "provider id must not be blank",
            ));
        }
        let owner_guard = if slot == ProviderSlot::Asr {
            Some(self.local_asr_channel_gate.lock().await)
        } else {
            None
        };
        let previous = if slot == ProviderSlot::Asr {
            self.asr_channel_owner().await?
        } else {
            None
        };
        self.deps
            .credential_store
            .set_active_provider(slot, provider_id)
            .await?;
        let retirement = self.release_previous_asr_owner(previous).await;
        // No runtime cleanup may trail an asynchronous credentials refresh: a
        // replacement channel/recording can already own the same runtime then.
        drop(owner_guard);
        let status = self.refresh_and_publish_credentials().await?;
        retirement?;
        Ok(status)
    }

    pub async fn remove_sherpa_library(&self) -> Result<(), BackendError> {
        let _owner = self.local_asr_channel_gate.lock().await;
        self.ensure_runtime_ready()?;
        let api = &self.deps.services.local_asr;
        let library = api.sherpa_library().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Unsupported,
                "Local inference is unavailable",
            )
        })?;
        let runtime = crate::LocalAsrRuntime::SherpaOnnx;
        // An experimental engine can hold the library even on a host that
        // does not offer Sherpa as a standalone provider.
        if !self.voice_sessions.runtime_restore_idle() || api.runtime_status(runtime).await?.loaded
        {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "Finish voice input and release the loaded Sherpa model before removing the library",
            ));
        }
        library.remove().await
    }

    pub async fn activate_local_asr(
        &self,
        request: crate::domains::LocalAsrActivationRequest,
    ) -> Result<crate::domains::LocalAsrActivationResult, BackendError> {
        let owner_guard = self.local_asr_channel_gate.lock().await;
        let result = self.deps.services.local_asr.activate(request).await?;
        drop(owner_guard);
        self.refresh_and_publish_credentials().await?;
        Ok(result)
    }

    async fn apply_channel_mutation(
        &self,
        mutation: ChannelMutation,
    ) -> Result<ChannelMutationResult, BackendError> {
        let kind = mutation.kind();
        let owner_guard = if kind == ChannelKind::Asr {
            Some(self.local_asr_channel_gate.lock().await)
        } else {
            None
        };
        let previous = if kind == ChannelKind::Asr {
            self.asr_channel_owner().await?
        } else {
            None
        };
        let result = self.deps.credential_store.mutate_channel(mutation).await?;
        let retirement = self.release_previous_asr_owner(previous).await;
        drop(owner_guard);
        // The metadata commit still needs publishing when native cleanup fails.
        self.refresh_and_publish_credentials().await?;
        retirement?;
        Ok(result)
    }

    async fn asr_channel_owner(&self) -> Result<Option<(String, String)>, BackendError> {
        let selected = self
            .deps
            .credential_store
            .provider_selection(ProviderSlot::Asr, "")
            .await?;
        Ok(match selected {
            Selection::Active(binding) => Some((binding.channel_id, binding.provider_type)),
            _ => None,
        })
    }

    async fn release_previous_asr_owner(
        &self,
        previous: Option<(String, String)>,
    ) -> Result<(), BackendError> {
        let Some(previous) = previous else {
            return Ok(());
        };
        if let Some(current) = self.asr_channel_owner().await? {
            // Editing an unrelated channel is not runtime retirement. A new
            // channel using the same shared runtime also keeps ownership; its
            // model can be replaced by the next explicit use, not a stale unload.
            if current == previous
                || current.1 == previous.1
                || Self::local_asr_runtime(&previous.1)
                    .is_some_and(|runtime| Self::local_asr_runtime(&current.1) == Some(runtime))
            {
                return Ok(());
            }
        }
        self.release_local_asr_provider(&previous.1).await
    }

    /// The local model dictation switches to when the selected cloud ASR
    /// channel is turned off or unconfigured: only where local ASR runs, with a sherpa-onnx
    /// model selected and its files installed — otherwise the disabled-channel
    /// error stands. Model, language and keep-loaded time are filled in from
    /// the same preferences a manual switch would use (DictationContext::capture).
    fn local_asr_switch_target(
        &self,
        preferences: &crate::UserPreferences,
    ) -> Option<crate::dictation_context::ProviderInvocation> {
        if !self.platform_profile().supports_sherpa_fallback {
            return None;
        }
        let target = crate::LocalAsrTarget::parse(
            crate::LocalAsrRuntime::SherpaOnnx,
            preferences.sherpa_onnx_model.trim(),
        )
        .ok()?;
        let installed = self
            .deps
            .services
            .model_store
            .as_ref()?
            .is_installed(&target)
            .unwrap_or(false);
        installed.then(|| {
            crate::dictation_context::ProviderInvocation::for_provider(
                crate::LocalAsrRuntime::SherpaOnnx.provider_id(),
            )
        })
    }

    pub(super) async fn resolve_dictation_asr_provider(
        &self,
        preferences: &crate::UserPreferences,
    ) -> Result<crate::dictation_context::ProviderInvocation, BackendError> {
        if preferences.pipeline_mode == crate::shared_types::PipelineMode::Deepseek {
            return Ok(crate::deepseek_suite::invocation(true));
        }
        let selected = self
            .deps
            .credential_store
            .provider_selection(ProviderSlot::Asr, &preferences.active_asr_provider)
            .await?;
        if let Selection::Disabled { provider_type } = &selected {
            if openless_domain::channel::SHARED_CLOUD_ASR_PROVIDER_TYPES
                .contains(&provider_type.as_str())
            {
                if let Some(local) = self.local_asr_switch_target(preferences) {
                    return Ok(local);
                }
            }
        }
        let binding = require_binding(selected)?;
        let provider = channel_invocation(
            &self.deps.credential_store,
            ProviderSlot::Asr,
            binding.channel_id,
            binding.provider_type,
        )
        .await?;
        if openless_domain::channel::SHARED_CLOUD_ASR_PROVIDER_TYPES
            .contains(&provider.provider_type.as_str())
        {
            if let Some(local) = self.local_asr_switch_target(preferences) {
                if !crate::cloud_providers::asr_channel_configured(
                    self.deps.credential_store.as_ref(),
                    &provider,
                )
                .await?
                {
                    return Ok(local);
                }
            }
        }
        Ok(provider)
    }

    async fn selected_local_asr_model_is_installed(
        &self,
        runtime: crate::LocalAsrRuntime,
        preferences: &crate::UserPreferences,
    ) -> bool {
        let model = match runtime {
            crate::LocalAsrRuntime::Foundry => &preferences.foundry_local_asr_model,
            crate::LocalAsrRuntime::SherpaOnnx => &preferences.sherpa_onnx_model,
            crate::LocalAsrRuntime::Generic => return false,
        };
        let Ok(target) = crate::LocalAsrTarget::parse(runtime, model.trim()) else {
            return false;
        };
        self.deps
            .services
            .local_asr
            .list_models(runtime)
            .await
            .ok()
            .is_some_and(|models| {
                models
                    .into_iter()
                    .any(|entry| entry.target == target && entry.installed)
            })
    }

    /// Which recognizer the next dictation will use, for hosts that show it
    /// (the Android keyboard's status dot): the selected channel's own kind,
    /// or Local when that channel is disabled or unconfigured and an installed
    /// local model steps in.
    pub async fn asr_route(&self) -> AsrRoute {
        let preferences = self.get_preferences();
        let local = match self.resolve_dictation_asr_provider(&preferences).await {
            Ok(provider) => {
                let Some(runtime) = Self::local_asr_runtime(&provider.provider_type) else {
                    return AsrRoute::Cloud;
                };
                if !self.deps.services.local_asr.engine_available(runtime) {
                    return AsrRoute::Unavailable;
                }
                if runtime == crate::LocalAsrRuntime::Foundry {
                    // Foundry's engine is compiled in even when the selected
                    // native model receipt is missing or a download/storage
                    // operation requires a process restart. Do not advertise a
                    // route that the next prepare call will reject.
                    let status = match self.deps.services.local_asr.runtime_status(runtime).await {
                        Ok(status) => status,
                        Err(_) => return AsrRoute::Unavailable,
                    };
                    if status.restart_required
                        || !self
                            .selected_local_asr_model_is_installed(runtime, &preferences)
                            .await
                    {
                        return AsrRoute::Unavailable;
                    }
                }
                // Sherpa is a real local route only when the selected model is
                // installed on this ABI. The native engine otherwise rejects
                // the dictation after the route has already been displayed.
                if runtime == crate::LocalAsrRuntime::SherpaOnnx
                    && self.local_asr_switch_target(&preferences).is_none()
                {
                    return AsrRoute::Unavailable;
                }
                true
            }
            Err(_) => return AsrRoute::Unavailable,
        };
        if !local {
            return AsrRoute::Cloud;
        }
        // Same test the dictation context applies: a polish channel that is
        // turned off or not configured means raw output.
        if crate::provider_resolution::active_llm_ready(&self.deps.credential_store, &preferences)
            .await
        {
            AsrRoute::Local
        } else {
            AsrRoute::LocalRaw
        }
    }

    /// How many dictations in history the local model and the cloud each
    /// recognized, and which one the latest used. Counted from history, so it
    /// survives restarts and follows the user's retention and deletions.
    pub fn asr_usage(&self) -> Result<AsrUsage, BackendError> {
        let mut usage = AsrUsage::default();
        let mut latest: Option<(String, bool)> = None;
        for entry in self.list_history()? {
            // Recording drafts and terminal ASR failures retain the provider
            // selected at start-up, but they never produced a recognition.
            if matches!(
                entry.error_code.as_deref(),
                Some(
                    "recording"
                        | "cancelled"
                        | "recordingFailed"
                        | "transcribeFailed"
                        | "emptyTranscript"
                )
            ) {
                continue;
            }
            let Some(provider) = entry.asr_provider.as_deref() else {
                continue;
            };
            let local = crate::dictation_context::is_local_asr_provider(provider);
            if local {
                usage.local += 1;
            } else {
                usage.cloud += 1;
            }
            if latest
                .as_ref()
                .is_none_or(|(created_at, _)| entry.created_at > *created_at)
            {
                latest = Some((entry.created_at, local));
            }
        }
        usage.last_local = latest.map(|(_, local)| local);
        Ok(usage)
    }

    fn local_asr_runtime(provider: &str) -> Option<crate::LocalAsrRuntime> {
        match provider {
            "local-qwen3" | "local-qwen3-mlx" | "local-qwen3-c" | "local-whisper"
            | "apple-whisper" => Some(crate::LocalAsrRuntime::Generic),
            "foundry-local" | "foundry-whisper" | "foundry-local-whisper" => {
                Some(crate::LocalAsrRuntime::Foundry)
            }
            "sherpa-onnx" | "sherpa-onnx-local" => Some(crate::LocalAsrRuntime::SherpaOnnx),
            _ => None,
        }
    }

    async fn release_local_asr_provider(&self, provider: &str) -> Result<(), BackendError> {
        if let Some(model) = crate::experimental_asr::ExperimentalAsrModel::from_provider(provider)
        {
            if let Some(service) = &self.deps.services.experimental_asr {
                service.release_runtime(model).await?;
            }
            return Ok(());
        }
        let Some(runtime) = Self::local_asr_runtime(provider) else {
            return Ok(());
        };
        match self.deps.services.local_asr.release(runtime).await {
            Err(error) if error.code == BackendErrorCode::Unsupported => Ok(()),
            result => result,
        }
    }

    pub async fn refresh_and_publish_credentials(&self) -> Result<CredentialsStatus, BackendError> {
        self.provider_credentials_revision
            .fetch_add(1, Ordering::AcqRel);
        self.dictation_provider_warmth.lock().unwrap().take();
        let status = self.get_credentials_status().await?;
        self.events
            .publish(None, BackendEventKind::CredentialsChanged(status.clone()));
        Ok(status)
    }

    pub(super) async fn resolve_dictation_providers(
        &self,
        preferences: &crate::UserPreferences,
        purpose: DictationContextPurpose,
        mode: crate::shared_types::PipelineMode,
    ) -> Result<ResolvedDictationProviders, BackendError> {
        use crate::{dictation_context::ProviderInvocation, shared_types::PipelineMode};
        let traditional = mode != PipelineMode::Multimodal;
        let asr = if traditional && purpose != DictationContextPurpose::QaText {
            self.resolve_dictation_asr_provider(preferences).await?
        } else {
            ProviderInvocation::for_provider(&preferences.active_asr_provider)
        };
        let omni = if traditional {
            ProviderInvocation::for_provider(&preferences.active_omni_provider)
        } else {
            self.resolve_session_provider(ProviderSlot::Omni, &preferences.active_omni_provider)
                .await?
        };
        let qa_uses_text_provider = matches!(
            purpose,
            DictationContextPurpose::QaText | DictationContextPurpose::QaVoice
        )
            && crate::provider_rules::omni_uses_text_provider_for_auxiliary(&omni.provider_type);
        let mut llm_error = None;
        let llm = if mode == PipelineMode::Deepseek {
            crate::deepseek_suite::invocation(false)
        } else if (traditional || qa_uses_text_provider)
            && purpose != DictationContextPurpose::AuxiliaryVoice
        {
            match self
                .resolve_session_provider(ProviderSlot::Llm, &preferences.active_llm_provider)
                .await
            {
                Ok(provider) => provider,
                Err(error) => {
                    llm_error = Some(error);
                    ProviderInvocation::for_provider(&preferences.active_llm_provider)
                }
            }
        } else {
            ProviderInvocation::for_provider(&preferences.active_llm_provider)
        };
        Ok(ResolvedDictationProviders {
            asr,
            llm,
            omni,
            llm_error,
        })
    }

    async fn resolve_session_provider(
        &self,
        slot: ProviderSlot,
        preference_fallback: &str,
    ) -> Result<crate::dictation_context::ProviderInvocation, BackendError> {
        crate::provider_resolution::resolve_session_provider(
            &self.deps.credential_store,
            slot,
            preference_fallback,
        )
        .await
    }
}
