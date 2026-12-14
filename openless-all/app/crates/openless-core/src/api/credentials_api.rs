use super::*;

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

    pub(super) async fn with_siwc_status(
        &self,
        mut status: CredentialsStatus,
    ) -> Result<CredentialsStatus, BackendError> {
        if status.pipeline_mode == crate::shared_types::PipelineMode::Deepseek {
            return Ok(status);
        }
        if let Some(service) = self.deps.credential_store.siwc() {
            let channel_id = self
                .deps
                .credential_store
                .active_provider(crate::ProviderSlot::Llm)
                .await?;
            let channel = &channel_id;
            if self
                .list_channels(ChannelKind::Llm)
                .await?
                .iter()
                .any(|c| &c.id == channel && c.provider_type == crate::siwc::PROVIDER_ID)
            {
                let session = service
                    .status(channel)
                    .await
                    .map_err(crate::siwc::SiwcError::into_backend)?;
                let model = self
                    .deps
                    .credential_store
                    .read(CredentialKey::new(
                        crate::CredentialNamespace::Llm,
                        Some(channel.clone()),
                        crate::credentials::LLM_MODEL_ACCOUNT,
                    )?)
                    .await?;
                status.llm_configured =
                    matches!(session.state.as_str(), "connected" | "usage_limited")
                        && model.is_some_and(|m| !m.expose_secret().trim().is_empty());
                status.ark_configured = status.llm_configured;
            }
        }
        Ok(status)
    }

    pub async fn get_credentials_status(&self) -> Result<CredentialsStatus, BackendError> {
        let status = crate::deepseek_suite::credentials_status(
            self.deps.credential_store.as_ref(),
            self.get_preferences(),
        )
        .await?;
        let status = self.with_siwc_status(status).await?;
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
        if key.namespace == crate::CredentialNamespace::Llm
            && crate::llm_protocol::CONFIG_ACCOUNTS.contains(&key.account.as_str())
        {
            crate::llm_protocol::LlmProtocolConfig::default()
                .apply(&key.account, value.expose_secret())?;
        }
        let invalidate = if key.namespace == crate::CredentialNamespace::Llm {
            let id = match &key.provider_id {
                Some(id) => id.clone(),
                None => {
                    self.deps
                        .credential_store
                        .active_provider(crate::ProviderSlot::Llm)
                        .await?
                }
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
        match self
            .apply_channel_mutation(ChannelMutation::Create {
                kind,
                provider_type,
                name,
            })
            .await?
        {
            ChannelMutationResult::Created(id) => Ok(id),
            _ => Err(BackendError::new(
                BackendErrorCode::Internal,
                "credential store returned an invalid create-channel result",
            )),
        }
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
        let is_siwc = kind == ChannelKind::Llm
            && self
                .list_channels(kind)
                .await?
                .iter()
                .any(|c| c.id == id && c.provider_type == crate::siwc::PROVIDER_ID);
        let service = self.deps.credential_store.siwc().filter(|_| is_siwc);
        if let Some(service) = &service {
            service
                .cancel_sign_in(&id)
                .await
                .map_err(crate::siwc::SiwcError::into_backend)?;
        }
        self.apply_channel_mutation(ChannelMutation::Delete {
            kind,
            id: id.clone(),
        })
        .await?;
        if let Some(service) = service {
            service
                .detach(id)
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
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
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
        self.deps.credential_store.active_provider(slot).await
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

    pub(super) async fn apply_channel_mutation(
        &self,
        mutation: ChannelMutation,
    ) -> Result<ChannelMutationResult, BackendError> {
        let kind = match &mutation {
            ChannelMutation::ActivateLocalAsr { .. }
            | ChannelMutation::RegisterExperimentalAsr { .. } => ChannelKind::Asr,
            ChannelMutation::Create { kind, .. }
            | ChannelMutation::SetProviderType { kind, .. }
            | ChannelMutation::InvalidateTest { kind, .. }
            | ChannelMutation::InvalidateTests { kind }
            | ChannelMutation::DeleteIfBlank { kind, .. }
            | ChannelMutation::Rename { kind, .. }
            | ChannelMutation::Delete { kind, .. }
            | ChannelMutation::SetEnabled { kind, .. }
            | ChannelMutation::Reorder { kind, .. }
            | ChannelMutation::RecordTest { kind, .. } => *kind,
        };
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

    pub(super) async fn asr_channel_owner(&self) -> Result<Option<(String, String)>, BackendError> {
        let id = match self
            .deps
            .credential_store
            .active_provider(ProviderSlot::Asr)
            .await
        {
            Ok(id) => id,
            Err(error) if error.code == BackendErrorCode::Unsupported => return Ok(None),
            Err(error) => return Err(error),
        };
        if id.is_empty() {
            return Ok(None);
        }
        let channels = match self
            .deps
            .credential_store
            .list_channels(ChannelKind::Asr)
            .await
        {
            Ok(channels) => channels,
            Err(error) if error.code == BackendErrorCode::Unsupported => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(
            match channels.into_iter().find(|channel| channel.id == id) {
                Some(channel) if channel.enabled => Some((id, channel.provider_type)),
                Some(_) => None,
                None => Some((id.clone(), id)), // Legacy provider-only selection.
            },
        )
    }

    pub(super) async fn release_previous_asr_owner(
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

    /// Whether the selected channel is one of the shared cloud ASR providers.
    /// Disabled channel errors also occur for local channels, which must not
    /// silently switch to another local model.
    pub(super) async fn selected_asr_channel_is_shared_cloud(&self, preference_fallback: &str) -> bool {
        let selected_id = match self
            .deps
            .credential_store
            .active_provider(ProviderSlot::Asr)
            .await
        {
            Ok(provider) if !provider.trim().is_empty() => provider,
            _ => preference_fallback.to_string(),
        };
        let provider_type = match self
            .deps
            .credential_store
            .list_channels(ChannelKind::Asr)
            .await
        {
            Ok(channels) => {
                let provider = channels
                    .iter()
                    .find(|channel| channel.id == selected_id)
                    .or_else(|| channels.first())
                    .map(|channel| channel.provider_type.clone());
                provider.unwrap_or(selected_id)
            }
            Err(_) => selected_id,
        };
        crate::cloud_providers::SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&provider_type.as_str())
    }

    /// The local model dictation switches to when the selected cloud ASR
    /// channel is turned off or unconfigured: only where local ASR runs, with a sherpa-onnx
    /// model selected and its files installed — otherwise the disabled-channel
    /// error stands. Model, language and keep-loaded time are filled in from
    /// the same preferences a manual switch would use (DictationContext::capture).
    pub(super) fn local_asr_switch_target(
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
        let provider = match self
            .resolve_session_provider(ProviderSlot::Asr, &preferences.active_asr_provider)
            .await
        {
            Ok(provider) => provider,
            Err(error)
                if error.code == BackendErrorCode::InvalidState
                    && self
                        .selected_asr_channel_is_shared_cloud(&preferences.active_asr_provider)
                        .await =>
            {
                return self.local_asr_switch_target(preferences).ok_or(error);
            }
            Err(error) => return Err(error),
        };
        if crate::cloud_providers::SHARED_CLOUD_ASR_PROVIDER_TYPES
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

    pub(super) async fn selected_local_asr_model_is_installed(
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
        let polish_usable = match self
            .resolve_session_provider(ProviderSlot::Llm, &preferences.active_llm_provider)
            .await
        {
            Ok(llm) => {
                crate::cloud_providers::llm_channel_configured(
                    self.deps.credential_store.as_ref(),
                    &llm.provider_id,
                    &llm.provider_type,
                    llm.model.as_deref(),
                )
                .await
            }
            Err(_) => false,
        };
        if polish_usable {
            AsrRoute::Local
        } else {
            AsrRoute::LocalRaw
        }
    }

    /// How many dictations in history the local model and the cloud each
    /// recognized, and which one the latest used. Counted from history, so it
    /// survives restarts and follows the user's retention and deletions.
    #[cfg(test)]
    pub(crate) fn asr_usage(&self) -> Result<AsrUsage, BackendError> {
        let mut usage = AsrUsage::default();
        let mut latest: Option<(String, bool)> = None;
        for entry in self.history.list()? {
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

    pub(super) fn local_asr_runtime(provider: &str) -> Option<crate::LocalAsrRuntime> {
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

    pub(super) async fn release_local_asr_provider(&self, provider: &str) -> Result<(), BackendError> {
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

    pub async fn load_deepseek_suite_config(
        &self,
    ) -> Result<crate::deepseek_suite::DeepSeekSuiteConfig, BackendError> {
        let (config, migrated) =
            crate::deepseek_suite::DeepSeekSuiteConfig::load_or_migrate(
                self.deps.credential_store.as_ref(),
            )
            .await?;
        if migrated {
            let _ = self.refresh_and_publish_credentials().await;
        }
        Ok(config)
    }

    pub async fn save_deepseek_suite_config(
        &self,
        mut config: crate::deepseek_suite::DeepSeekSuiteConfig,
    ) -> Result<CredentialsStatus, BackendError> {
        config.api_key = config.api_key.trim().to_owned();
        config.save(self.deps.credential_store.as_ref()).await?;
        self.refresh_and_publish_credentials().await
    }

    pub async fn load_web_search_config(
        &self,
    ) -> Result<crate::web_search::WebSearchStoredConfig, BackendError> {
        crate::web_search::WebSearchStoredConfig::load(self.deps.credential_store.as_ref()).await
    }

    pub async fn save_web_search_config(
        &self,
        config: &crate::web_search::WebSearchStoredConfig,
    ) -> Result<CredentialsStatus, BackendError> {
        config.save(self.deps.credential_store.as_ref()).await?;
        self.refresh_and_publish_credentials().await
    }

    pub async fn refresh_and_publish_credentials(&self) -> Result<CredentialsStatus, BackendError> {
        self.provider_credentials_revision
            .fetch_add(1, Ordering::AcqRel);
        self.dictation_provider_warmth.lock().unwrap().take();
        let status = crate::deepseek_suite::credentials_status(
            self.deps.credential_store.as_ref(),
            self.get_preferences(),
        )
        .await?;
        let status = self.with_siwc_status(status).await?;
        self.state
            .write()
            .expect("backend state lock poisoned")
            .credentials = status.clone();
        self.events
            .publish(None, BackendEventKind::CredentialsChanged(status.clone()));
        Ok(status)
    }

}
