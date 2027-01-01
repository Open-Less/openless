//! Core-owned provider management operations.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;

use crate::cloud_providers::{SharedCloudTextPolisher, SharedCloudTranscriptionEngine};
use crate::credentials::{
    CredentialKey, CredentialNamespace, CredentialStore, ProviderSlot, ASR_API_KEY_ACCOUNT,
    ASR_ENDPOINT_ACCOUNT, LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT, LLM_EXTRA_HEADERS_ACCOUNT,
    OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT, OMNI_EXTRA_HEADERS_ACCOUNT,
    OMNI_REALTIME_OPTIONS_ACCOUNT,
};
use crate::dictation_context::{DictationContext, ProviderInvocation};
use crate::domains::{
    ProviderApi, ProviderCheckResult, ProviderKind, ProviderModelsResult, ProviderRequest,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::llm_protocol::{LlmProtocolConfig, LlmRequestFormat};
use crate::ports::{TextPolisher, TextStreamChunk, TextStreamSink, TranscriptionEngine};
use crate::provider_rules::{
    api_key_required, default_asr_endpoint, default_asr_model, default_llm_endpoint,
    default_omni_endpoint, parse_extra_headers, provider_descriptor, validation_probe_for,
    AuthRequirement, ValidationProbe,
};
use crate::provider_transport::{
    ProviderCancellation, ProviderTransport, ProviderTransportError, ProviderTransportRequest,
    ReqwestProviderTransport,
};
use crate::shared_types::PipelineMode;
use crate::types::SessionId;
use crate::{encode_dictation_wav, TaskSpawner};

const MODEL_LIST_MAX_BYTES: usize = 2 * 1024 * 1024;
const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(15);

/// Shared implementation of [`ProviderApi`] for every non-UI host.
#[derive(Clone)]
pub struct ProviderService {
    credentials: Arc<dyn CredentialStore>,
    task_spawner: Arc<dyn TaskSpawner>,
    transport: Arc<dyn ProviderTransport>,
    native_transcription: Option<Arc<dyn TranscriptionEngine>>,
}

impl ProviderService {
    pub fn new(credentials: Arc<dyn CredentialStore>, task_spawner: Arc<dyn TaskSpawner>) -> Self {
        Self::new_with_transport(
            credentials,
            task_spawner,
            Arc::new(ReqwestProviderTransport::new()),
        )
    }

    pub fn new_with_transport(
        credentials: Arc<dyn CredentialStore>,
        task_spawner: Arc<dyn TaskSpawner>,
        transport: Arc<dyn ProviderTransport>,
    ) -> Self {
        Self {
            credentials,
            task_spawner,
            transport,
            native_transcription: None,
        }
    }

    pub fn with_native_transcription(
        mut self,
        native_transcription: Arc<dyn TranscriptionEngine>,
    ) -> Self {
        self.native_transcription = Some(native_transcription);
        self
    }

    async fn resolve(&self, request: ProviderRequest) -> Result<ResolvedProvider, BackendError> {
        use crate::provider_resolution::{require_binding, scoped_invocation};
        let (namespace, slot, key_account, endpoint_account, extra_headers_account) =
            match request.kind {
                ProviderKind::Asr => (
                    CredentialNamespace::Asr,
                    ProviderSlot::Asr,
                    ASR_API_KEY_ACCOUNT,
                    ASR_ENDPOINT_ACCOUNT,
                    None,
                ),
                ProviderKind::Llm => (
                    CredentialNamespace::Llm,
                    ProviderSlot::Llm,
                    LLM_API_KEY_ACCOUNT,
                    LLM_ENDPOINT_ACCOUNT,
                    Some(LLM_EXTRA_HEADERS_ACCOUNT),
                ),
                ProviderKind::Omni => (
                    CredentialNamespace::Omni,
                    ProviderSlot::Omni,
                    OMNI_API_KEY_ACCOUNT,
                    OMNI_ENDPOINT_ACCOUNT,
                    Some(OMNI_EXTRA_HEADERS_ACCOUNT),
                ),
            };
        // Settings may test an inactive channel explicitly. An implicit probe
        // must inspect exactly the same binding as the next dictation.
        let explicit = request.channel_id.is_some();
        let binding = match request.channel_id {
            Some(id) if id.trim().is_empty() => {
                return Err(invalid_request("provider channel id must not be blank"))
            }
            Some(id) => match slot.channel_kind() {
                Some(kind) => self
                    .credentials
                    .list_channels(kind)
                    .await?
                    .iter()
                    .find(|channel| channel.id == id)
                    .map(crate::credentials::ProviderBinding::from)
                    .ok_or_else(|| {
                        provider_error("provider channel is not configured")
                            .with_provider_reason("channel_not_configured")
                    })?,
                None => crate::credentials::ProviderBinding {
                    channel_id: id.clone(),
                    provider_type: id,
                },
            },
            None => require_binding(self.credentials.provider_selection(slot, "").await?)?,
        };
        if slot == ProviderSlot::Omni
            && provider_descriptor(ProviderKind::Omni, &binding.provider_type).is_none()
        {
            return Err(invalid_request("unknown Omni provider scope"));
        }
        let ProviderInvocation {
            provider_id,
            provider_type,
            model,
            ..
        } = if explicit {
            scoped_invocation(
                self.credentials.as_ref(),
                slot,
                binding.channel_id,
                binding.provider_type,
            )
            .await?
        } else {
            crate::provider_resolution::channel_invocation(
                &self.credentials,
                slot,
                binding.channel_id,
                binding.provider_type,
            )
            .await?
        };
        let api_key = self.read(namespace, &provider_id, key_account).await?;
        let endpoint = self.read(namespace, &provider_id, endpoint_account).await?;
        let extra_headers = match extra_headers_account {
            Some(account) => self.read(namespace, &provider_id, account).await?,
            None => None,
        };
        let realtime_options = if request.kind == ProviderKind::Omni
            && crate::provider_rules::is_realtime_omni_provider(&provider_type)
        {
            let raw = self
                .read(namespace, &provider_id, OMNI_REALTIME_OPTIONS_ACCOUNT)
                .await?
                .unwrap_or_default();
            crate::omni::realtime_options::RealtimeOptions::parse(&raw)
                .map_err(|_| invalid_request("invalid Realtime options"))?
        } else {
            Default::default()
        };

        let bailian_protocol = if request.kind == ProviderKind::Asr {
            let raw = self
                .read(
                    namespace,
                    &provider_id,
                    crate::credentials::ASR_ADVANCED_CONFIG_ACCOUNT,
                )
                .await?;
            crate::provider_rules::BailianProtocol::from_config(&provider_type, raw.as_deref())
                .map_err(invalid_request)?
        } else {
            crate::provider_rules::BailianProtocol::Auto
        };
        Ok(ResolvedProvider {
            bailian_protocol,
            thinking_enabled: request.thinking_enabled,
            protocol: if request.kind == ProviderKind::Llm {
                LlmProtocolConfig::load(self.credentials.as_ref(), &provider_id, &provider_type)
                    .await?
            } else {
                LlmProtocolConfig::default()
            },
            kind: request.kind,
            provider_id,
            provider_type,
            model,
            api_key,
            endpoint,
            extra_headers,
            realtime_options,
        })
    }

    async fn read(
        &self,
        namespace: CredentialNamespace,
        provider_id: &str,
        account: &str,
    ) -> Result<Option<String>, BackendError> {
        let key = CredentialKey::new(namespace, Some(provider_id.to_string()), account)?;
        self.credentials
            .read(key)
            .await
            .map(|value| value.map(crate::SecretValue::into_exposed))
    }

    async fn validate_inner(
        &self,
        request: ProviderRequest,
        cancellation: ProviderCancellation,
    ) -> Result<ProviderCheckResult, BackendError> {
        if cancellation.is_cancelled() {
            return Err(cancelled_request());
        }
        let resolved = self.resolve(request).await?;
        self.validate_resolved(resolved, cancellation).await?;
        Ok(ProviderCheckResult { ok: true })
    }

    async fn validate_resolved(
        &self,
        resolved: ResolvedProvider,
        cancellation: ProviderCancellation,
    ) -> Result<(), BackendError> {
        if cancellation.is_cancelled() {
            return Err(cancelled_request());
        }
        ensure_supported_kind(&resolved)?;
        validate_configuration(&resolved, true)?;
        let probe = resolved.validation_probe()?;
        if probe == ValidationProbe::AsrNonSilent {
            return tokio::select! {
                _ = wait_for_cancellation(cancellation) => Err(cancelled_request()),
                result = validate_dashscope_probe(&resolved) => result,
            };
        }
        let context = Arc::new(resolved.context());
        let session_id = SessionId::new();
        match resolved.kind {
            ProviderKind::Asr => {
                let engine: Arc<dyn TranscriptionEngine> = match probe {
                    ValidationProbe::AsrNativeSilence => {
                        self.native_transcription.clone().ok_or_else(|| {
                            BackendError::new(
                                BackendErrorCode::Unsupported,
                                "host native transcription engine is not configured",
                            )
                        })?
                    }
                    _ => Arc::new(SharedCloudTranscriptionEngine::with_task_spawner(
                        Arc::clone(&self.credentials),
                        Arc::clone(&self.task_spawner),
                    )),
                };
                let session = tokio::select! {
                    _ = wait_for_cancellation(cancellation.clone()) => return Err(cancelled_request()),
                    result = engine.start(session_id, context, Arc::new(DiscardTextStream)) => {
                        result.map_err(sanitize_validation_error)?
                    }
                };
                let pcm = vec![0_u8; 16_000];
                let wav = encode_dictation_wav(&pcm)?;
                session.consume_pcm_chunk(&wav[44..]);
                let finish = tokio::select! {
                    _ = wait_for_cancellation(cancellation) => {
                        let _ = session.cancel().await;
                        return Err(cancelled_request());
                    }
                    result = session.finish() => result.map(|_| ()),
                };
                if let Err(error) = finish {
                    let accepted = (probe == ValidationProbe::StepfunNoSpeech
                        && stepfun_no_speech_is_valid(&error))
                        || (probe == ValidationProbe::AsrSilenceAllowsNoFinal
                            && provider_no_final_is_valid(&error));
                    if !accepted {
                        return Err(sanitize_validation_error(error));
                    }
                }
            }
            ProviderKind::Llm => {
                let polisher = SharedCloudTextPolisher::new(Arc::clone(&self.credentials));
                let polish = polisher.polish(
                    session_id,
                    context,
                    "验证连接".to_string(),
                    Arc::new(DiscardTextStream),
                );
                tokio::select! {
                    _ = wait_for_cancellation(cancellation) => {
                        let _ = polisher.cancel(session_id).await;
                        return Err(cancelled_request());
                    }
                    result = polish => result.map_err(sanitize_validation_error)?,
                };
            }
            ProviderKind::Omni => {
                let validation = crate::cloud_providers::validate_shared_omni_provider(
                    Arc::clone(&self.credentials),
                    context,
                    Arc::clone(&self.task_spawner),
                );
                tokio::select! {
                    _ = wait_for_cancellation(cancellation) => return Err(cancelled_request()),
                    result = validation => result.map_err(sanitize_validation_error)?,
                };
            }
        }
        Ok(())
    }

    async fn list_models_inner(
        &self,
        request: ProviderRequest,
        cancellation: ProviderCancellation,
    ) -> Result<ProviderModelsResult, BackendError> {
        let resolved = self.resolve(request).await?;
        ensure_supported_kind(&resolved)?;
        if resolved.provider_type == crate::siwc::PROVIDER_ID {
            let service = self
                .credentials
                .siwc()
                .ok_or_else(|| crate::siwc::error("unavailable").into_backend())?;
            return tokio::select! {
                _ = wait_for_cancellation(cancellation) => Err(cancelled_request()),
                result = service.list_models(&resolved.provider_id) => result.map(|models| ProviderModelsResult { models: models.into_iter().map(|m| m.slug).collect() }).map_err(crate::siwc::SiwcError::into_backend),
            };
        }
        if let Some(models) = static_models(&resolved) {
            if cancellation.is_cancelled() {
                return Err(cancelled_request());
            }
            self.validate_resolved(resolved, cancellation).await?;
            return Ok(ProviderModelsResult { models });
        }
        validate_configuration(&resolved, false)?;
        let models = fetch_models(&resolved, Arc::clone(&self.transport), cancellation).await?;
        Ok(ProviderModelsResult { models })
    }

    pub fn list_models_with_cancellation(
        &self,
        request: ProviderRequest,
        cancellation: ProviderCancellation,
    ) -> BoxFuture<'static, Result<ProviderModelsResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.list_models_inner(request, cancellation).await })
    }

    pub fn validate_with_cancellation(
        &self,
        request: ProviderRequest,
        cancellation: ProviderCancellation,
    ) -> BoxFuture<'static, Result<ProviderCheckResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.validate_inner(request, cancellation).await })
    }
}

impl ProviderApi for ProviderService {
    fn validate(
        &self,
        request: ProviderRequest,
    ) -> BoxFuture<'static, Result<ProviderCheckResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .validate_inner(request, ProviderCancellation::new())
                .await
        })
    }

    fn list_models(
        &self,
        request: ProviderRequest,
    ) -> BoxFuture<'static, Result<ProviderModelsResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .list_models_inner(request, ProviderCancellation::new())
                .await
        })
    }
}

#[derive(Debug, Clone)]
struct ResolvedProvider {
    realtime_options: crate::omni::realtime_options::RealtimeOptions,
    thinking_enabled: bool,
    bailian_protocol: crate::provider_rules::BailianProtocol,
    protocol: LlmProtocolConfig,
    kind: ProviderKind,
    provider_id: String,
    provider_type: String,
    model: Option<String>,
    api_key: Option<String>,
    endpoint: Option<String>,
    extra_headers: Option<String>,
}

impl ResolvedProvider {
    fn validation_probe(&self) -> Result<ValidationProbe, BackendError> {
        let effective_provider = if self.kind == ProviderKind::Asr {
            self.bailian_protocol
                .resolve_provider(
                    &self.provider_type,
                    self.model.as_deref().unwrap_or_default(),
                )
                .map_err(invalid_request)?
        } else {
            self.provider_type.clone()
        };
        Ok(
            if self.bailian_protocol != crate::provider_rules::BailianProtocol::Auto {
                if self.bailian_protocol.batch_protocol("").is_some() {
                    ValidationProbe::AsrNonSilent
                } else {
                    validation_probe_for(self.kind, &effective_provider, None)
                }
            } else {
                validation_probe_for(self.kind, &effective_provider, self.model.as_deref())
            },
        )
    }

    fn context(&self) -> DictationContext {
        let mut context = DictationContext::default();
        context.polish.llm_thinking_enabled = self.thinking_enabled;
        let invocation = ProviderInvocation {
            provider_id: self.provider_id.clone(),
            provider_type: self.provider_type.clone(),
            context_limit_minutes: Some(0),
            model: self.model.clone().filter(|value| !value.trim().is_empty()),
            language: None,
            prompt: None,
            runtime: None,
            keep_loaded_secs: None,
        };
        match self.kind {
            ProviderKind::Asr => context.asr = invocation,
            ProviderKind::Llm => context.llm = invocation,
            ProviderKind::Omni => {
                context.pipeline_mode = PipelineMode::Multimodal;
                context.omni = invocation;
            }
        }
        context
    }
}

fn ensure_supported_kind(resolved: &ResolvedProvider) -> Result<(), BackendError> {
    let supported = provider_descriptor(resolved.kind, &resolved.provider_type)
        .is_some_and(|descriptor| descriptor.validation_probe != ValidationProbe::Unsupported);
    if supported {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "provider validation is not available for this native or unknown provider",
        )
        .with_provider_reason("unsupported"))
    }
}

fn validate_configuration(
    resolved: &ResolvedProvider,
    require_model: bool,
) -> Result<(), BackendError> {
    let descriptor = provider_descriptor(resolved.kind, &resolved.provider_type)
        .ok_or_else(|| provider_error("provider descriptor is not configured"))?;
    let api_key = resolved.api_key.as_deref().unwrap_or_default();
    if api_key_required(
        resolved.kind,
        &resolved.provider_type,
        resolved.endpoint.as_deref(),
    ) && api_key.trim().is_empty()
        && !matches!(
            descriptor.auth_requirement,
            AuthRequirement::Volcengine | AuthRequirement::Xfyun | AuthRequirement::TencentCloud
        )
    {
        let label = match resolved.kind {
            ProviderKind::Asr => "ASR",
            ProviderKind::Llm => "LLM",
            ProviderKind::Omni => "Omni",
        };
        return Err(provider_error(format!("{label} API key is not configured"))
            .with_provider_reason("api_key_missing"));
    }
    let model = resolved
        .model
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .or(descriptor.default_model.as_deref());
    if require_model
        && model.is_none()
        && !matches!(
            descriptor.auth_requirement,
            AuthRequirement::None
                | AuthRequirement::Volcengine
                | AuthRequirement::Xfyun
                | AuthRequirement::TencentCloud
        )
    {
        return Err(invalid_request("provider model is not configured")
            .with_provider_reason("model_missing"));
    }
    if !matches!(
        descriptor.auth_requirement,
        AuthRequirement::OAuth | AuthRequirement::Siwc
    ) {
        let endpoint = resolved
            .endpoint
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .or(descriptor.default_endpoint.as_deref());
        if endpoint.is_none()
            && !matches!(
                descriptor.auth_requirement,
                AuthRequirement::None
                    | AuthRequirement::Volcengine
                    | AuthRequirement::Xfyun
                    | AuthRequirement::TencentCloud
            )
        {
            return Err(provider_error("provider endpoint is not configured")
                .with_provider_reason("endpoint_missing"));
        }
        if let Some(endpoint) = endpoint {
            validate_provider_endpoint(
                endpoint,
                resolved.kind == ProviderKind::Asr || uses_realtime_websocket(resolved),
            )?;
            if resolved.kind == ProviderKind::Omni
                && resolved.provider_type == crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID
            {
                crate::omni::openai_realtime::transport::api_root(endpoint).map_err(|_| {
                    invalid_request("provider endpoint is invalid")
                        .with_provider_reason("endpoint_invalid")
                })?;
            }
        }
        if uses_realtime_websocket(resolved) {
            let headers = crate::omni::realtime_options::parse_headers(
                resolved.extra_headers.as_deref().unwrap_or_default(),
            )
            .map_err(|_| invalid_request("invalid Realtime headers"))?;
            resolved
                .realtime_options
                .authenticated_headers(api_key, &headers)
                .map_err(|error| match error {
                    crate::polish::LLMError::MissingCredentials => {
                        provider_error("Omni API key is not configured")
                            .with_provider_reason("api_key_missing")
                    }
                    _ => invalid_request("invalid Realtime authentication"),
                })?;
        } else if let Some(headers) = resolved.extra_headers.as_deref() {
            resolved
                .protocol
                .validate_headers(&parse_extra_headers(headers)?)?;
        }
    }
    Ok(())
}

fn uses_realtime_websocket(resolved: &ResolvedProvider) -> bool {
    provider_descriptor(resolved.kind, &resolved.provider_type).is_some_and(|descriptor| {
        descriptor.kind == ProviderKind::Omni
            && crate::provider_rules::is_realtime_omni_provider(descriptor.provider_type.as_str())
    })
}

fn static_models(resolved: &ResolvedProvider) -> Option<Vec<String>> {
    provider_descriptor(resolved.kind, &resolved.provider_type)
        .map(|descriptor| descriptor.static_models)
        .filter(|models| !models.is_empty())
}

fn validate_provider_endpoint(endpoint: &str, allow_websocket: bool) -> Result<(), BackendError> {
    let url = url::Url::parse(endpoint).map_err(|_| {
        invalid_request("provider endpoint is invalid").with_provider_reason("endpoint_invalid")
    })?;
    if url.host_str().is_none()
        || !(matches!(url.scheme(), "http" | "https")
            || allow_websocket && matches!(url.scheme(), "ws" | "wss"))
    {
        return Err(invalid_request("provider endpoint is invalid")
            .with_provider_reason("endpoint_invalid"));
    }
    Ok(())
}

const DASHSCOPE_ASR_VALIDATE_SAMPLE_URL: &str =
    "https://dashscope.oss-cn-beijing.aliyuncs.com/samples/audio/paraformer/hello_world_female2.wav";

async fn validate_dashscope_probe(resolved: &ResolvedProvider) -> Result<(), BackendError> {
    let api_key = resolved
        .api_key
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            provider_error("ASR API key is not configured").with_provider_reason("api_key_missing")
        })?;
    let model = resolved
        .model
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| default_asr_model(&resolved.provider_type))
        .ok_or_else(|| {
            invalid_request("ASR model is not configured").with_provider_reason("model_missing")
        })?;
    if resolved.bailian_protocol == crate::provider_rules::BailianProtocol::Auto {
        crate::provider_rules::validate_dashscope_multimodal_model(model)
            .map_err(|message| invalid_request(message).with_provider_reason("model_invalid"))?;
    }
    let protocol = resolved
        .bailian_protocol
        .batch_protocol(model)
        .unwrap_or(crate::provider_rules::DashScopeBatchProtocol::Multimodal);
    let stored_endpoint = resolved
        .endpoint
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| default_asr_endpoint(&resolved.provider_type))
        .ok_or_else(|| {
            provider_error("ASR endpoint is not configured")
                .with_provider_reason("endpoint_missing")
        })?;
    let endpoint = if resolved.provider_type == "bailian" {
        let endpoint_protocol = match protocol {
            crate::provider_rules::DashScopeBatchProtocol::Multimodal => {
                crate::provider_rules::BailianEndpointProtocol::Multimodal
            }
            crate::provider_rules::DashScopeBatchProtocol::AsyncTranscription => {
                crate::provider_rules::BailianEndpointProtocol::AsyncTranscription
            }
        };
        crate::provider_rules::derive_bailian_endpoint(stored_endpoint, endpoint_protocol)
            .map_err(|message| invalid_request(message).with_provider_reason("endpoint_invalid"))?
    } else {
        stored_endpoint.to_string()
    };
    validate_provider_endpoint(&endpoint, false)?;
    let provider = crate::asr::DashScopeMultimodalASR::new(
        api_key.to_string(),
        endpoint.clone(),
        model.to_string(),
    );
    if protocol == crate::provider_rules::DashScopeBatchProtocol::AsyncTranscription {
        return tokio::time::timeout(
            Duration::from_secs(120),
            provider.transcribe_async_url_with_timeout(
                DASHSCOPE_ASR_VALIDATE_SAMPLE_URL,
                Duration::from_secs(60),
            ),
        )
        .await
        .map_err(|_| {
            BackendError::new(BackendErrorCode::Provider, "ASR provider timed out")
                .with_provider_reason("timeout")
                .retryable(true)
        })?
        .map(|_| ())
        .map_err(|error| {
            sanitize_validation_error(provider_error(format!("ASR provider failed: {error}")))
        });
    }

    let url = crate::asr::dashscope_multimodal::generation_url(&endpoint).map_err(|_| {
        invalid_request("ASR endpoint is invalid").with_provider_reason("endpoint_invalid")
    })?;
    let body = crate::asr::dashscope_multimodal::dashscope_multimodal_body_with_protocol(
        model,
        DASHSCOPE_ASR_VALIDATE_SAMPLE_URL,
        resolved.bailian_protocol,
    );
    let response = crate::net::credential_http_for_url(&url)
        .post(url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Content-Type", "application/json")
        .header("X-DashScope-SSE", "disable")
        .json(&body)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                BackendError::new(BackendErrorCode::Provider, "ASR provider timed out")
                    .with_provider_reason("timeout")
                    .retryable(true)
            } else {
                provider_error("ASR provider network request failed")
                    .with_provider_reason("network")
            }
        })?;
    if response.status().is_success() {
        Ok(())
    } else {
        let status = response.status().as_u16();
        let error_body = read_bounded_error_body(response).await;
        Err(BackendError::provider_http(status, Some(&error_body)))
    }
}

fn stepfun_no_speech_is_valid(error: &BackendError) -> bool {
    let message = error.message.to_ascii_lowercase();
    error.code == BackendErrorCode::Provider
        && message.contains("400")
        && message.contains("no speech")
}

fn provider_no_final_is_valid(error: &BackendError) -> bool {
    error.code == BackendErrorCode::Provider
        && (error.provider_reason() == Some("no_final_result")
            || error
                .message
                .to_ascii_lowercase()
                .contains("no final result"))
}

async fn read_bounded_error_body(response: reqwest::Response) -> Vec<u8> {
    const LIMIT: usize = 8 * 1024;
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(Ok(chunk)) = futures_util::StreamExt::next(&mut stream).await {
        let remaining = LIMIT.saturating_sub(body.len());
        if remaining == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if body.len() >= LIMIT {
            break;
        }
    }
    body
}

fn sanitize_validation_error(error: BackendError) -> BackendError {
    if error.code != BackendErrorCode::Provider
        || error
            .details
            .as_ref()
            .is_some_and(|d| d.get("siwc").is_some())
    {
        return error;
    }
    if let Some(reason) = error.provider_reason() {
        let mut safe = if let Some(status) = error.http_status() {
            BackendError::provider_http(status, None)
        } else if BackendError::provider_reason_for_llm_code(&error.message).is_some() {
            provider_error(error.message)
        } else {
            provider_error("provider validation failed")
        };
        safe = safe.with_provider_reason(reason);
        return safe.retryable(error.retryable);
    }
    let message = error.message.as_str();
    // Older host adapters wrapped these codes in their parser's diagnostic prefix.
    if let Some((_, code)) = message.rsplit_once("parse error: ") {
        if let Some(reason) = BackendError::provider_reason_for_llm_code(code) {
            return provider_error(code)
                .with_provider_reason(reason)
                .retryable(error.retryable);
        }
    }
    if message.ends_with("is not configured") {
        let mut preserved = error.clone();
        if preserved.provider_reason().is_none() {
            let lower = message.to_ascii_lowercase();
            let reason = if lower.contains("api key") {
                "api_key_missing"
            } else if lower.contains("model") {
                "model_missing"
            } else if lower.contains("endpoint") {
                "endpoint_missing"
            } else if lower.contains("channel") {
                "channel_not_configured"
            } else {
                "validation_failed"
            };
            preserved = preserved.with_provider_reason(reason);
        }
        return preserved;
    }
    let status = ["status ", "API error ", "HTTP "]
        .iter()
        .find_map(|marker| {
            let tail = message.split_once(marker)?.1;
            let digits = tail
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            digits
                .parse::<u16>()
                .ok()
                .filter(|status| (100..600).contains(status))
        });
    if let Some(status) = status {
        // Only inspect structured JSON/provider bodies emitted by `LLMError::InvalidResponse`.
        // Arbitrary diagnostic suffixes must never influence classification or leak back out.
        let body = message
            .split_once(", body: ")
            .map(|(_, tail)| tail.as_bytes());
        return BackendError::provider_http(status, body).retryable(error.retryable);
    }
    let lower = message.to_ascii_lowercase();
    let reason = if lower.contains("timed out") || lower.contains("timeout") {
        "timeout"
    } else if lower.contains("network") || lower.contains("connect") || lower.contains("dns") {
        "network"
    } else if lower.contains("missing credentials") {
        "api_key_missing"
    } else if lower.contains("unsupported") {
        "unsupported"
    } else {
        "validation_failed"
    };
    BackendError::new(BackendErrorCode::Provider, "provider validation failed")
        .with_provider_reason(reason)
        .retryable(error.retryable)
}

async fn fetch_models(
    resolved: &ResolvedProvider,
    transport: Arc<dyn ProviderTransport>,
    cancellation: ProviderCancellation,
) -> Result<Vec<String>, BackendError> {
    let endpoint = resolved
        .endpoint
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| match resolved.kind {
            ProviderKind::Asr => default_asr_endpoint(&resolved.provider_type),
            ProviderKind::Llm => default_llm_endpoint(&resolved.provider_type),
            ProviderKind::Omni => default_omni_endpoint(&resolved.provider_type),
        })
        .ok_or_else(|| provider_error("provider endpoint is not configured"))?;
    let is_gemini = resolved.kind != ProviderKind::Asr && resolved.provider_type == "gemini";
    let url = if resolved.kind == ProviderKind::Omni
        && resolved.provider_type == crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID
    {
        let root = crate::omni::openai_realtime::transport::api_root(endpoint)
            .map_err(|_| invalid_request("provider endpoint is invalid"))?;
        models_url(root.as_str())?
    } else if is_gemini {
        let base = crate::asr::gemini::endpoint_url(endpoint, "")
            .map_err(|_| invalid_request("provider endpoint is invalid"))?;
        models_url(&base)?
    } else {
        models_url(endpoint)?
    };
    let tokenhub_chat_only = resolved.provider_type == "tencentTokenHub";
    let orcarouter_filter = (resolved.provider_type == "orcarouter").then(|| {
        let endpoint_type = match (resolved.kind, resolved.protocol.format) {
            (ProviderKind::Llm, LlmRequestFormat::Responses) => "openai-response",
            (ProviderKind::Llm, LlmRequestFormat::Messages) => "anthropic",
            _ => "openai",
        };
        OrcaRouterCatalogFilter {
            endpoint_type,
            kind: resolved.kind,
        }
    });
    let mut request_headers = Vec::new();
    if uses_realtime_websocket(resolved) {
        let extra = crate::omni::realtime_options::parse_headers(
            resolved.extra_headers.as_deref().unwrap_or_default(),
        )
        .map_err(|_| invalid_request("invalid Realtime headers"))?;
        request_headers.extend(
            resolved
                .realtime_options
                .authenticated_headers(resolved.api_key.as_deref().unwrap_or_default(), &extra)
                .map_err(|_| invalid_request("invalid Realtime authentication"))?,
        );
    } else {
        if let Some(api_key) = resolved
            .api_key
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            if is_gemini {
                request_headers.push(("x-goog-api-key".to_string(), api_key.to_string()));
            } else if orcarouter_filter.is_some() {
                request_headers.push(("Authorization".to_string(), format!("Bearer {api_key}")));
            } else {
                request_headers.extend(resolved.protocol.format.headers(api_key));
            }
        }
        if orcarouter_filter.is_none()
            && resolved.protocol.format == LlmRequestFormat::Messages
            && !request_headers
                .iter()
                .any(|(name, _)| name == "anthropic-version")
        {
            request_headers.extend(resolved.protocol.format.headers(""));
        }
        if let Some(extra_headers) = resolved.extra_headers.as_deref() {
            for (name, value) in parse_extra_headers(extra_headers)? {
                request_headers.push((name, value));
            }
        }
    }
    let response = transport
        .execute(
            ProviderTransportRequest {
                url,
                headers: request_headers,
                timeout: MODEL_LIST_TIMEOUT,
                max_response_bytes: MODEL_LIST_MAX_BYTES,
            },
            cancellation,
        )
        .await
        .map_err(map_transport_error)?;
    if !(200..300).contains(&response.status) {
        return Err(BackendError::provider_http(
            response.status,
            Some(&response.body),
        ));
    }
    if response.body.len() > MODEL_LIST_MAX_BYTES {
        return Err(provider_error("provider model response is too large")
            .with_provider_reason("response_too_large"));
    }
    parse_model_list(
        &response.body,
        is_gemini,
        orcarouter_filter,
        tokenhub_chat_only,
    )
}

#[derive(Clone, Copy)]
struct OrcaRouterCatalogFilter {
    endpoint_type: &'static str,
    kind: ProviderKind,
}

fn parse_model_list(
    body: &[u8],
    is_gemini: bool,
    orcarouter_filter: Option<OrcaRouterCatalogFilter>,
    tokenhub_chat_only: bool,
) -> Result<Vec<String>, BackendError> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| {
        provider_error("provider model response is invalid JSON")
            .with_provider_reason("invalid_response")
    })?;
    let models = if is_gemini {
        value
            .get("models")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| {
                provider_error("provider model response is missing models")
                    .with_provider_reason("invalid_response")
            })?
            .iter()
            .filter(|item| {
                item.get("supportedGenerationMethods")
                    .and_then(serde_json::Value::as_array)
                    .map(|methods| {
                        methods
                            .iter()
                            .any(|method| method.as_str() == Some("generateContent"))
                    })
                    .unwrap_or(true)
            })
            .filter_map(|item| item.get("name").and_then(serde_json::Value::as_str))
            .map(|name| {
                name.strip_prefix("models/")
                    .unwrap_or(name)
                    .trim()
                    .to_string()
            })
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>()
    } else {
        value
            .get("data")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| {
                provider_error("provider model response is missing data")
                    .with_provider_reason("invalid_response")
            })?
            .iter()
            .filter(|item| {
                !tokenhub_chat_only
                    || item.get("status").and_then(serde_json::Value::as_str) == Some("online")
            })
            .filter(|item| {
                orcarouter_filter.is_none_or(|filter| {
                    let supports_endpoint = item
                        .get("supported_endpoint_types")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|types| {
                            types
                                .iter()
                                .any(|value| value.as_str() == Some(filter.endpoint_type))
                        });
                    let supports_audio = filter.kind != ProviderKind::Asr
                        || item
                            .pointer("/architecture/input_modalities")
                            .and_then(serde_json::Value::as_array)
                            .is_some_and(|modalities| {
                                modalities
                                    .iter()
                                    .any(|value| value.as_str() == Some("audio"))
                            });
                    supports_endpoint && supports_audio
                })
            })
            .filter_map(|item| item.get("id").and_then(serde_json::Value::as_str))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .filter(|name| {
                !tokenhub_chat_only
                    || crate::provider_rules::tokenhub_chat_model_policy(name).is_some()
            })
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let mut models = models;
    models.sort();
    models.dedup();
    Ok(models)
}

fn models_url(endpoint: &str) -> Result<String, BackendError> {
    crate::llm_protocol::endpoint_url(endpoint, "/models").map_err(|_| {
        invalid_request("provider endpoint is invalid").with_provider_reason("endpoint_invalid")
    })
}

fn map_transport_error(error: ProviderTransportError) -> BackendError {
    match error {
        ProviderTransportError::Timeout => {
            BackendError::new(BackendErrorCode::Provider, "provider request timed out")
                .with_provider_reason("timeout")
                .retryable(true)
        }
        ProviderTransportError::Connection => BackendError::new(
            BackendErrorCode::Provider,
            "provider network connection failed",
        )
        .with_provider_reason("network")
        .retryable(true),
        ProviderTransportError::Cancelled => {
            BackendError::new(BackendErrorCode::Cancelled, "provider request cancelled")
        }
        ProviderTransportError::ResponseTooLarge => {
            provider_error("provider model response is too large")
                .with_provider_reason("response_too_large")
        }
        ProviderTransportError::Request => {
            BackendError::new(BackendErrorCode::Provider, "provider request failed")
                .with_provider_reason("network")
        }
    }
}

fn invalid_request(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message)
}

fn provider_error(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, message)
}

fn cancelled_request() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "provider request cancelled")
}

async fn wait_for_cancellation(cancellation: ProviderCancellation) {
    while !cancellation.is_cancelled() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{
        ChannelKind, ChannelMutation, ChannelMutationResult, InMemoryCredentialStore, SecretValue,
        ASR_MODEL_ACCOUNT, LLM_MODEL_ACCOUNT,
    };
    use crate::provider_transport::{ProviderCancellation, ProviderTransportError};
    use crate::testing::FakeProviderTransport;
    use std::io::{Read, Write};

    fn spawn_http_response(
        status: &'static str,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (request_tx, request_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let Some(header_end) = request.windows(4).position(|part| part == b"\r\n\r\n")
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
            request_tx.send(request).unwrap();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        (format!("http://{address}/v1"), request_rx)
    }

    async fn create_channel_with_values(
        credentials: &Arc<InMemoryCredentialStore>,
        kind: ChannelKind,
        provider_type: &str,
        values: &[(&str, &str)],
    ) -> String {
        let result = credentials
            .mutate_channel(ChannelMutation::Create {
                kind,
                provider_type: provider_type.to_string(),
                name: "fixture".to_string(),
            })
            .await
            .unwrap();
        let id = match result {
            ChannelMutationResult::Created(id) => id,
            other => panic!("unexpected mutation result: {other:?}"),
        };
        let namespace = match kind {
            ChannelKind::Asr => CredentialNamespace::Asr,
            ChannelKind::Llm => CredentialNamespace::Llm,
        };
        for (account, value) in values {
            credentials
                .write(
                    CredentialKey::new(namespace, Some(id.clone()), *account).unwrap(),
                    SecretValue::new(*value),
                )
                .await
                .unwrap();
        }
        id
    }

    #[tokio::test]
    async fn ark_endpoint_key_validation_runs_before_network_probes() {
        for endpoint in [
            "https://ark.cn-beijing.volces.com/api/v3",
            "https://ark.cn-beijing.volces.com/api/plan/v3",
            "https://ark.cn-beijing.volces.com/api/coding/v3",
            "http://127.0.0.1:8080/v1",
        ] {
            for key in [None, Some(""), Some(" \t\n"), Some("fixture-key")] {
                let credentials = Arc::new(InMemoryCredentialStore::default());
                let mut values = vec![
                    (LLM_ENDPOINT_ACCOUNT, endpoint),
                    (LLM_MODEL_ACCOUNT, "fixture-model"),
                ];
                if let Some(key) = key {
                    values.push((LLM_API_KEY_ACCOUNT, key));
                }
                let channel =
                    create_channel_with_values(&credentials, ChannelKind::Llm, "ark", &values)
                        .await;
                let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
                let resolved = service
                    .resolve(ProviderRequest {
                        kind: ProviderKind::Llm,
                        channel_id: Some(channel),
                        thinking_enabled: false,
                    })
                    .await
                    .unwrap();
                let result = validate_configuration(&resolved, true);
                if !endpoint.starts_with("http://127.0.0.1")
                    && key.is_none_or(|value| value.trim().is_empty())
                {
                    let error = result.unwrap_err();
                    assert_eq!(error.code, BackendErrorCode::Provider);
                    assert_eq!(error.message, "LLM API key is not configured");
                } else {
                    result.unwrap();
                }
            }
        }
    }

    #[tokio::test]
    async fn lmstudio_model_listing_allows_an_empty_model_and_optional_key() {
        for api_key in ["", "fixture-key"] {
            let (endpoint, request) =
                spawn_http_response("200 OK", "application/json", r#"{"data":[{"id":"model"}]}"#);
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel = create_channel_with_values(
                &credentials,
                ChannelKind::Llm,
                "lmstudio",
                &[
                    (LLM_ENDPOINT_ACCOUNT, &endpoint),
                    (LLM_API_KEY_ACCOUNT, api_key),
                ],
            )
            .await;
            let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
            let parameters = ProviderRequest {
                kind: ProviderKind::Llm,
                channel_id: Some(channel),
                thinking_enabled: false,
            };
            assert_eq!(
                service
                    .list_models(parameters.clone())
                    .await
                    .unwrap()
                    .models,
                vec!["model"]
            );
            let request = String::from_utf8(request.recv_timeout(Duration::from_secs(2)).unwrap())
                .unwrap()
                .to_ascii_lowercase();
            assert!(request.starts_with("get /v1/models "));
            assert_eq!(
                request.contains("authorization: bearer fixture-key"),
                !api_key.is_empty()
            );
            if api_key.is_empty() {
                assert!(!request.contains("authorization:"));
            }
            assert_eq!(
                service.validate(parameters).await.unwrap_err().message,
                "provider model is not configured"
            );
        }

        for (preset, endpoint, expected) in [
            ("lmstudio", "file:///models", "provider endpoint is invalid"),
            (
                "openai",
                "https://api.openai.com/v1",
                "LLM API key is not configured",
            ),
        ] {
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel = create_channel_with_values(
                &credentials,
                ChannelKind::Llm,
                preset,
                &[(LLM_ENDPOINT_ACCOUNT, endpoint)],
            )
            .await;
            let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
            let error = service
                .list_models(ProviderRequest {
                    kind: ProviderKind::Llm,
                    channel_id: Some(channel),
                    thinking_enabled: false,
                })
                .await
                .unwrap_err();
            assert_eq!(error.message, expected);
        }
    }

    #[tokio::test]
    async fn lmstudio_validation_preserves_channel_values_and_uses_its_thinking_control() {
        for enabled in [false, true] {
            for api_key in ["", "fixture-key"] {
                let (endpoint, request) = spawn_http_response(
                    "200 OK",
                    "text/event-stream",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                );
                let credentials = Arc::new(InMemoryCredentialStore::default());
                let values = [
                    (LLM_ENDPOINT_ACCOUNT, endpoint.as_str()),
                    (LLM_MODEL_ACCOUNT, "test-model"),
                    (LLM_API_KEY_ACCOUNT, api_key),
                ];
                let channel = create_channel_with_values(
                    &credentials,
                    ChannelKind::Llm,
                    "custom_responses",
                    &values,
                )
                .await;
                credentials
                    .mutate_channel(ChannelMutation::SetProviderType {
                        kind: ChannelKind::Llm,
                        id: channel.clone(),
                        provider_type: "lmstudio".into(),
                    })
                    .await
                    .unwrap();
                credentials
                    .write(
                        CredentialKey::new(
                            CredentialNamespace::Llm,
                            Some(channel.clone()),
                            crate::llm_protocol::REQUEST_FORMAT_ACCOUNT,
                        )
                        .unwrap(),
                        SecretValue::new("messages"),
                    )
                    .await
                    .unwrap();
                let service =
                    ProviderService::new(credentials.clone(), Arc::new(crate::TokioTaskSpawner));
                for (account, value) in values {
                    assert_eq!(
                        service
                            .read(CredentialNamespace::Llm, &channel, account)
                            .await
                            .unwrap()
                            .as_deref(),
                        Some(value)
                    );
                }
                assert_eq!(
                    credentials.list_channels(ChannelKind::Llm).await.unwrap()[0].provider_type,
                    "lmstudio"
                );
                service
                    .validate(ProviderRequest {
                        kind: ProviderKind::Llm,
                        channel_id: Some(channel),
                        thinking_enabled: enabled,
                    })
                    .await
                    .unwrap();
                let request =
                    String::from_utf8(request.recv_timeout(Duration::from_secs(2)).unwrap())
                        .unwrap();
                assert!(request.starts_with("POST /v1/chat/completions "));
                let (headers, body) = request.split_once("\r\n\r\n").unwrap();
                assert_eq!(
                    headers.to_ascii_lowercase().contains("authorization:"),
                    !api_key.is_empty()
                );
                let body: serde_json::Value = serde_json::from_str(body).unwrap();
                assert_eq!(body["model"], "test-model");
                assert_eq!(body["chat_template_kwargs"]["enable_thinking"], enabled);
                if enabled {
                    assert!(body.get("reasoning_effort").is_none());
                    assert!(body.get("reasoning").is_none());
                } else {
                    assert_eq!(body["reasoning_effort"], "none");
                    assert_eq!(body["reasoning"]["type"], "disabled");
                }
            }
        }
    }

    #[tokio::test]
    async fn validation_and_model_lists_use_channel_protocol_and_thinking() {
        use crate::llm_protocol::*;
        for (format, preset, sse, path) in [
            ("chat_completions", "opencode", "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n", "/v1/chat/completions"),
            ("responses", "opencode", "data: {\"type\":\"response.output_text.delta\",\"delta\":\"ok\"}\n\ndata: {\"type\":\"response.completed\"}\n\n", "/v1/responses"),
            ("messages", "opencode", "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n", "/v1/messages"),
            ("responses", "custom_responses", "data: {\"type\":\"response.output_text.delta\",\"delta\":\"ok\"}\n\ndata: {\"type\":\"response.completed\"}\n\n", "/v1/responses"),
            ("messages", "custom_messages", "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n", "/v1/messages"),
        ] {
            for enabled in [false, true] {
                let (endpoint, request) = spawn_http_response("200 OK", "text/event-stream", sse);
                let credentials = Arc::new(InMemoryCredentialStore::default());
                let channel = create_channel_with_values(&credentials, ChannelKind::Llm, preset, &[
                    (LLM_ENDPOINT_ACCOUNT, &endpoint), (LLM_MODEL_ACCOUNT, "test"), (LLM_API_KEY_ACCOUNT, "fixture-key"),
                    (REQUEST_FORMAT_ACCOUNT, format),
                ]).await;
                let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
                service.validate(ProviderRequest { kind: ProviderKind::Llm, channel_id: Some(channel), thinking_enabled: enabled }).await.unwrap();
                let request = request.recv_timeout(Duration::from_secs(2)).unwrap();
                let request = String::from_utf8(request).unwrap();
                assert!(request.starts_with(&format!("POST {path} ")));
                let body: serde_json::Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
                if format == "responses" { assert_eq!(body["reasoning"]["effort"], if enabled { "medium" } else { "low" }); }
                else if format == "messages" && enabled { assert_eq!(body["thinking"]["type"], "adaptive"); }
                else { assert!(body.get("thinking").is_none()); }
            }
            let (endpoint, request) = spawn_http_response("200 OK", "application/json", r#"{"data":[{"id":"model"}]}"#);
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel = create_channel_with_values(&credentials, ChannelKind::Llm, preset, &[
                (LLM_ENDPOINT_ACCOUNT, &format!("{endpoint}/{}", if format == "chat_completions" { "chat/completions" } else { format })), (LLM_MODEL_ACCOUNT, "test"),
                (LLM_API_KEY_ACCOUNT, "fixture-key"), (REQUEST_FORMAT_ACCOUNT, format),
            ]).await;
            let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
            assert_eq!(service.list_models(ProviderRequest { kind: ProviderKind::Llm, channel_id: Some(channel), thinking_enabled: false }).await.unwrap().models, vec!["model"]);
            let request = String::from_utf8(request.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap().to_ascii_lowercase();
            assert!(request.starts_with("get /v1/models "));
            if format == "messages" { assert!(request.contains("x-api-key: fixture-key")); }
            else { assert!(request.contains("authorization: bearer fixture-key")); }
        }
    }

    #[tokio::test]
    async fn openai_compatible_asr_without_key_reaches_the_configured_endpoint() {
        let (endpoint, request) =
            spawn_http_response("200 OK", "application/json", r#"{"text":"ok"}"#);
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "openai-compatible",
            &[
                (ASR_ENDPOINT_ACCOUNT, endpoint.as_str()),
                (ASR_MODEL_ACCOUNT, "local-asr"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));

        service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
            })
            .await
            .unwrap();

        let request = String::from_utf8_lossy(&request.recv().unwrap()).to_ascii_lowercase();
        assert!(request.starts_with("post /v1/audio/transcriptions "));
        assert!(!request.contains("authorization:"));
    }

    struct ForbiddenNativeEngine;
    impl TranscriptionEngine for ForbiddenNativeEngine {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::TranscriptionSession>, BackendError>>
        {
            panic!("credentials validation must never initialize a local inference engine");
        }
    }

    #[tokio::test]
    async fn retired_and_experimental_channels_reject_generic_probes_before_native_calls() {
        for provider in [
            "local-whisper",
            "local-qwen3",
            "local-qwen3-mlx",
            "local-qwen3-c",
            "experimental-textstream",
            "experimental-sensevoice",
            "experimental-embedding-gemma",
            "foundry-local-whisper",
            "sherpa-onnx-local",
        ] {
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel =
                create_channel_with_values(&credentials, ChannelKind::Asr, provider, &[]).await;
            let request = ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
            };
            let without =
                ProviderService::new(credentials.clone(), Arc::new(crate::TokioTaskSpawner));
            assert_eq!(
                without.validate(request.clone()).await.unwrap_err().code,
                BackendErrorCode::Unsupported
            );
            let with = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner))
                .with_native_transcription(Arc::new(ForbiddenNativeEngine));
            assert_eq!(
                with.validate(request).await.unwrap_err().code,
                BackendErrorCode::Unsupported
            );
        }
    }

    #[tokio::test]
    async fn apple_system_recognition_uses_the_host_probe_without_cloud_credentials() {
        struct AppleProbe(std::sync::atomic::AtomicBool);
        impl TranscriptionEngine for AppleProbe {
            fn start(
                &self,
                _: SessionId,
                context: Arc<DictationContext>,
                _: Arc<dyn TextStreamSink>,
            ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::TranscriptionSession>, BackendError>>
            {
                assert_eq!(context.asr.provider_type, "apple-speech");
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "fixture native probe",
                    ))
                })
            }
        }
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel =
            create_channel_with_values(&credentials, ChannelKind::Asr, "apple-speech", &[]).await;
        let native = Arc::new(AppleProbe(std::sync::atomic::AtomicBool::new(false)));
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner))
            .with_native_transcription(native.clone());
        let error = service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(native.0.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn custom_llm_without_key_reaches_its_explicit_endpoint() {
        let (endpoint, request) = spawn_http_response(
            "200 OK",
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        );
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Llm,
            "custom",
            &[
                (LLM_ENDPOINT_ACCOUNT, endpoint.as_str()),
                (LLM_MODEL_ACCOUNT, "local-llm"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));

        service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(channel),
            })
            .await
            .unwrap();

        let request = String::from_utf8_lossy(&request.recv().unwrap()).to_ascii_lowercase();
        assert!(request.starts_with("post /v1/chat/completions "));
        assert!(!request.contains("authorization:"));
    }

    #[tokio::test]
    async fn provider_validation_never_returns_an_untrusted_error_body() {
        let (endpoint, _request) = spawn_http_response(
            "401 Unauthorized",
            "application/json",
            r#"{"error":"response-secret"}"#,
        );
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Llm,
            "custom",
            &[
                (LLM_ENDPOINT_ACCOUNT, endpoint.as_str()),
                (LLM_MODEL_ACCOUNT, "local-llm"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));

        let error = service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(channel),
            })
            .await
            .unwrap_err();

        assert_eq!(error.message, "providerHttpStatus:401");
        assert!(!format!("{error:?}").contains("response-secret"));
    }

    #[test]
    fn volcengine_validation_preserves_handshake_status_without_response_body() {
        use crate::asr::volcengine::VolcengineASRError;

        for (failure, status) in [
            (VolcengineASRError::AuthRejected(401), 401),
            (VolcengineASRError::AuthRejected(403), 403),
            (VolcengineASRError::RateLimited(429), 429),
        ] {
            let error = sanitize_validation_error(provider_error(format!(
                "ASR provider failed: {failure}; response-secret"
            )));
            assert_eq!(error.message, format!("providerHttpStatus:{status}"));
            assert!(!format!("{error:?}").contains("response-secret"));
        }
    }

    #[tokio::test]
    async fn manual_bailian_protocol_is_loaded_per_channel_for_validation() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        for (selected, model, expected) in [
            ("dashscope-realtime", "fun-asr", ValidationProbe::AsrSilence),
            (
                "qwen-realtime",
                "unknown-model",
                ValidationProbe::AsrSilence,
            ),
            (
                "multimodal",
                "qwen3-asr-flash-realtime",
                ValidationProbe::AsrNonSilent,
            ),
            (
                "qwen-multimodal",
                "unknown-model",
                ValidationProbe::AsrNonSilent,
            ),
            (
                "async-transcription",
                "unknown-model",
                ValidationProbe::AsrNonSilent,
            ),
        ] {
            let raw = format!(r#"{{"bailianProtocol":"{selected}"}}"#);
            let channel = create_channel_with_values(
                &credentials,
                ChannelKind::Asr,
                "bailian",
                &[
                    (ASR_API_KEY_ACCOUNT, "fixture-key"),
                    (ASR_MODEL_ACCOUNT, model),
                    (crate::credentials::ASR_ADVANCED_CONFIG_ACCOUNT, &raw),
                ],
            )
            .await;
            let service =
                ProviderService::new(credentials.clone(), Arc::new(crate::TokioTaskSpawner));
            let resolved = service
                .resolve(ProviderRequest {
                    thinking_enabled: false,
                    kind: ProviderKind::Asr,
                    channel_id: Some(channel),
                })
                .await
                .unwrap();
            assert_eq!(resolved.validation_probe().unwrap(), expected, "{selected}");
        }
    }

    #[tokio::test]
    async fn static_model_list_runs_the_real_provider_probe_first() {
        let (endpoint, request) =
            spawn_http_response("200 OK", "application/json", r#"{"output":{}}"#);
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "bailian-fun-asr-flash",
            &[
                (ASR_API_KEY_ACCOUNT, "fixture-key"),
                (ASR_ENDPOINT_ACCOUNT, endpoint.as_str()),
                (ASR_MODEL_ACCOUNT, "fun-asr-flash-2026-06-15"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));

        let result = service
            .list_models(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
            })
            .await
            .unwrap();

        assert_eq!(
            result.models,
            vec!["qwen-audio-3.0-asr-flash", "fun-asr-flash-2026-06-15"]
        );
        let request = request
            .recv_timeout(Duration::from_secs(2))
            .expect("static list must perform a protocol probe");
        let request = String::from_utf8_lossy(&request);
        assert!(request.contains(DASHSCOPE_ASR_VALIDATE_SAMPLE_URL));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-key"));
    }

    #[tokio::test]
    async fn stepfun_no_speech_400_proves_credentials_and_protocol_are_valid() {
        let (endpoint, _request) = spawn_http_response(
            "400 Bad Request",
            "application/json",
            r#"{"error":{"message":"no speech found","type":"request_params_invalid"}}"#,
        );
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "stepfun",
            &[
                (ASR_API_KEY_ACCOUNT, "fixture-key"),
                (ASR_ENDPOINT_ACCOUNT, endpoint.as_str()),
                (ASR_MODEL_ACCOUNT, "stepaudio-2.5-asr"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));

        service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
            })
            .await
            .unwrap();
    }

    #[test]
    fn no_speech_probe_does_not_hide_other_bad_requests() {
        let accepted = BackendError::new(
            BackendErrorCode::Provider,
            "ASR provider failed: Whisper API error 400: no speech found",
        );
        let rejected = BackendError::new(
            BackendErrorCode::Provider,
            "ASR provider failed: Whisper API error 400: response_format is invalid",
        );
        assert!(stepfun_no_speech_is_valid(&accepted));
        assert!(!stepfun_no_speech_is_valid(&rejected));

        let no_final = BackendError::new(
            BackendErrorCode::Provider,
            "ASR provider failed: no final result",
        );
        assert!(provider_no_final_is_valid(&no_final));
        assert!(!provider_no_final_is_valid(&rejected));
    }

    async fn service_with_channel() -> (ProviderService, Arc<InMemoryCredentialStore>) {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let created = credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".to_string(),
                name: "test".to_string(),
            })
            .await
            .unwrap();
        let id = match created {
            ChannelMutationResult::Created(id) => id,
            other => panic!("unexpected mutation result: {other:?}"),
        };
        credentials
            .set_active_provider(ProviderSlot::Llm, id.clone())
            .await
            .unwrap();
        credentials
            .write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some(id.clone()),
                    LLM_API_KEY_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("test-key"),
            )
            .await
            .unwrap();
        let credential_store: Arc<dyn CredentialStore> = credentials.clone();
        let service = ProviderService::new(credential_store, Arc::new(crate::TokioTaskSpawner));
        (service, credentials)
    }

    #[tokio::test]
    async fn provider_resolution_uses_the_same_restored_channel_for_checks_and_dictation() {
        use crate::credentials::{ChannelSummary, CredentialMetadata, CredentialMetadataStore};

        let (service, store) = service_with_channel().await;
        let request = ProviderRequest {
            thinking_enabled: false,
            kind: ProviderKind::Asr,
            channel_id: None,
        };
        let channel = ChannelSummary {
            id: "foundry-local-whisper".into(),
            provider_type: "volcengine".into(),
            name: "Cloud".into(),
            enabled: true,
            order: 0,
            last_test: None,
        };
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Asr,
                    Some(channel.id.clone()),
                    ASR_MODEL_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("selected-model"),
            )
            .await
            .unwrap();
        for enabled in [true, false] {
            store
                .save_metadata(CredentialMetadata::from_parts(
                    vec![ChannelSummary {
                        enabled,
                        ..channel.clone()
                    }],
                    vec![],
                    "apple-speech",
                    "",
                    "",
                    0,
                ))
                .await
                .unwrap();
            let check = service.resolve(request.clone()).await;
            let runtime = crate::provider_resolution::resolve_session_provider(
                &service.credentials,
                ProviderSlot::Asr,
                "apple-speech",
            )
            .await;
            if enabled {
                let check = check.unwrap();
                let runtime = runtime.unwrap();
                assert_eq!(check.provider_id, runtime.provider_id);
                assert_eq!(check.provider_type, runtime.provider_type);
                assert_eq!(check.model, runtime.model);
                assert_eq!(check.model.as_deref(), Some("selected-model"));
            } else {
                assert!(check.is_err());
                assert!(runtime.is_err());
                let explicit = service
                    .resolve(ProviderRequest {
                        channel_id: Some(channel.id.clone()),
                        ..request.clone()
                    })
                    .await
                    .unwrap();
                assert_eq!(explicit.provider_type, "volcengine");
            }
        }
    }

    #[tokio::test]
    async fn channel_resolution_does_not_cross_channels() {
        let (service, credentials) = service_with_channel().await;
        let error = service
            .list_models(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some("missing".to_string()),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(!format!("{error:?}").contains("test-key"));
        let _ = credentials;
    }

    #[tokio::test]
    async fn unknown_omni_scope_is_rejected_before_credential_access() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
        let error = service
            .validate(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Omni,
                channel_id: Some("channel".to_string()),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidArgument);
    }

    #[tokio::test]
    async fn channel_credentials_are_scoped_and_active_resolution_is_explicit() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let first = credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".to_string(),
                name: "first".to_string(),
            })
            .await
            .unwrap();
        let second = credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "gemini".to_string(),
                name: "second".to_string(),
            })
            .await
            .unwrap();
        let first_id = match first {
            ChannelMutationResult::Created(id) => id,
            _ => panic!("first channel was not created"),
        };
        let second_id = match second {
            ChannelMutationResult::Created(id) => id,
            _ => panic!("second channel was not created"),
        };
        for (id, key) in [(&first_id, "first-secret"), (&second_id, "second-secret")] {
            credentials
                .write(
                    CredentialKey::new(
                        CredentialNamespace::Llm,
                        Some(id.clone()),
                        LLM_API_KEY_ACCOUNT,
                    )
                    .unwrap(),
                    SecretValue::new(key),
                )
                .await
                .unwrap();
        }
        credentials
            .set_active_provider(ProviderSlot::Llm, first_id.clone())
            .await
            .unwrap();
        let credential_store: Arc<dyn CredentialStore> = credentials.clone();
        let service = ProviderService::new(credential_store, Arc::new(crate::TokioTaskSpawner));

        let first_resolved = service
            .resolve(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(first_id.clone()),
            })
            .await
            .unwrap();
        let second_resolved = service
            .resolve(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(second_id.clone()),
            })
            .await
            .unwrap();
        let active_resolved = service
            .resolve(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: None,
            })
            .await
            .unwrap();

        assert_eq!(first_resolved.provider_type, "openai");
        assert_eq!(second_resolved.provider_type, "gemini");
        assert_eq!(first_resolved.api_key.as_deref(), Some("first-secret"));
        assert_eq!(second_resolved.api_key.as_deref(), Some("second-secret"));
        assert_eq!(active_resolved.provider_id, first_id);
    }

    #[test]
    fn model_url_preserves_query_and_changes_only_path() {
        let url = models_url("https://example.com/v1/chat/completions?token=query-secret#fragment")
            .unwrap();
        assert_eq!(
            url,
            "https://example.com/v1/models?token=query-secret#fragment"
        );
    }

    fn resolved_endpoint(
        kind: ProviderKind,
        provider_type: &str,
        endpoint: &str,
    ) -> ResolvedProvider {
        ResolvedProvider {
            realtime_options: Default::default(),
            thinking_enabled: false,
            bailian_protocol: crate::provider_rules::BailianProtocol::Auto,
            protocol: LlmProtocolConfig::default(),
            kind,
            provider_id: provider_type.into(),
            provider_type: provider_type.into(),
            model: Some("fixture-model".into()),
            api_key: Some("fixture-key".into()),
            endpoint: Some(endpoint.into()),
            extra_headers: None,
        }
    }

    #[test]
    fn websocket_omni_endpoints_are_allowed_only_for_the_realtime_provider() {
        let realtime = crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID;
        for endpoint in [
            "ws://localhost:1234/v1/realtime",
            "wss://example.com/gateway/v1",
        ] {
            for provider in [
                realtime,
                crate::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID,
            ] {
                validate_configuration(
                    &resolved_endpoint(ProviderKind::Omni, provider, endpoint),
                    true,
                )
                .unwrap();
            }
            validate_configuration(
                &resolved_endpoint(ProviderKind::Asr, "bailian-qwen3-realtime", endpoint),
                true,
            )
            .unwrap();
            for (kind, provider) in [
                (ProviderKind::Omni, "openai"),
                (ProviderKind::Omni, "gemini"),
                (ProviderKind::Omni, "dashscope-omni"),
                (ProviderKind::Llm, "openai"),
                (ProviderKind::Llm, "custom"),
            ] {
                let error =
                    validate_configuration(&resolved_endpoint(kind, provider, endpoint), true)
                        .unwrap_err();
                assert_eq!(
                    error.code,
                    BackendErrorCode::InvalidArgument,
                    "{kind:?}/{provider}"
                );
                assert_eq!(error.message, "provider endpoint is invalid");
            }
        }
        for endpoint in [
            "file:///tmp/realtime",
            "wss://user:secret@example.com/v1/realtime",
        ] {
            let error = validate_configuration(
                &resolved_endpoint(ProviderKind::Omni, realtime, endpoint),
                true,
            )
            .unwrap_err();
            assert_eq!(error.code, BackendErrorCode::InvalidArgument);
            assert!(!format!("{error:?}").contains("secret"));
        }
    }

    #[tokio::test]
    async fn realtime_remote_model_listing_normalizes_ws_roots_and_removes_query_credentials() {
        for (endpoint, expected) in [
            (
                "wss://example.com/gateway/v1/realtime?model=old&routing=one&key=secret#fragment",
                "https://example.com/gateway/v1/models?routing=one",
            ),
            (
                "ws://localhost:1234/custom/api/realtime/?tenant=a%2Fb&api_key=secret",
                "http://localhost:1234/custom/api/models?tenant=a%2Fb",
            ),
            ("https://example.com/realtime", "https://example.com/models"),
        ] {
            let resolved = resolved_endpoint(
                ProviderKind::Omni,
                crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID,
                endpoint,
            );
            let transport = Arc::new(FakeProviderTransport::default());
            transport.push_response(200, br#"{"data":[{"id":"gpt-realtime"}]}"#);
            validate_configuration(&resolved, false).unwrap();
            let models = fetch_models(&resolved, transport.clone(), ProviderCancellation::new())
                .await
                .unwrap();
            assert_eq!(models, vec!["gpt-realtime"]);
            let requests = transport.requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].url, expected);
            assert!(requests[0]
                .headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("authorization")
                    && value == "Bearer fixture-key"));
        }
    }

    #[tokio::test]
    async fn realtime_ws_management_validation_and_static_models_reach_the_real_handshake() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        for provider in [
            crate::provider_rules::OPENAI_REALTIME_OMNI_PROVIDER_ID,
            crate::provider_rules::DASHSCOPE_REALTIME_OMNI_PROVIDER_ID,
            crate::provider_rules::DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!(
                "ws://{}/gateway/v1/realtime",
                listener.local_addr().unwrap()
            );
            let server = tokio::spawn(async move {
                tokio::time::timeout(Duration::from_secs(5), async move {
                    for _ in 0..2 {
                        let (stream, _) = listener.accept().await.unwrap();
                        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                        socket
                            .send(Message::text(r#"{"type":"session.created"}"#))
                            .await
                            .unwrap();
                        let update = socket.next().await.unwrap().unwrap();
                        let update: serde_json::Value =
                            serde_json::from_str(update.to_text().unwrap()).unwrap();
                        assert_eq!(update["type"], "session.update");
                        socket
                            .send(Message::text(r#"{"type":"session.updated"}"#))
                            .await
                            .unwrap();
                        assert!(
                            matches!(
                                socket.next().await,
                                None | Some(Ok(Message::Close(_))) | Some(Err(_))
                            ),
                            "management probes must not upload audio or create a response"
                        );
                    }
                })
                .await
                .expect("fake management Realtime server stalled");
            });
            let credentials = Arc::new(InMemoryCredentialStore::default());
            credentials
                .set_active_provider(ProviderSlot::Omni, "openai".into())
                .await
                .unwrap();
            for (account, value) in [
                (OMNI_API_KEY_ACCOUNT, "fixture-key"),
                (OMNI_ENDPOINT_ACCOUNT, endpoint.as_str()),
            ] {
                credentials
                    .write(
                        CredentialKey::new(
                            CredentialNamespace::Omni,
                            Some(provider.into()),
                            account,
                        )
                        .unwrap(),
                        SecretValue::new(value),
                    )
                    .await
                    .unwrap();
            }
            let service =
                ProviderService::new(credentials.clone(), Arc::new(crate::TokioTaskSpawner));
            let request = ProviderRequest {
                kind: ProviderKind::Omni,
                channel_id: Some(provider.into()),
                thinking_enabled: false,
            };
            service.validate(request.clone()).await.unwrap();
            assert_eq!(
                service.list_models(request).await.unwrap().models,
                provider_descriptor(ProviderKind::Omni, provider)
                    .unwrap()
                    .static_models
            );
            // Management of an inactive provider must neither read the active
            // provider's credentials nor switch the dictation pipeline.
            assert_eq!(
                credentials
                    .active_provider(ProviderSlot::Omni)
                    .await
                    .unwrap(),
                "openai"
            );
            let active = service
                .resolve(ProviderRequest {
                    kind: ProviderKind::Omni,
                    channel_id: None,
                    thinking_enabled: false,
                })
                .await
                .unwrap();
            assert_eq!(active.provider_id, "openai");
            assert!(active.api_key.is_none());
            tokio::time::timeout(Duration::from_secs(5), server)
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[test]
    fn openai_model_response_is_sorted_deduplicated_and_redacted() {
        let models = parse_model_list(
            br#"{"data":[{"id":"gpt-z"},{"id":""},{"id":"gpt-a"},{"id":"gpt-z"}]}"#,
            false,
            None,
            false,
        )
        .unwrap();
        assert_eq!(models, vec!["gpt-a", "gpt-z"]);
    }

    #[test]
    fn gemini_model_response_filters_unsupported_methods() {
        let models = parse_model_list(
            br#"{"models":[{"name":"models/gemini-z","supportedGenerationMethods":["generateContent"]},{"name":"models/embedding","supportedGenerationMethods":["embedContent"]},{"name":"gemini-a"}]}"#,
            true,
            None,
            false,
        )
        .unwrap();
        assert_eq!(models, vec!["gemini-a", "gemini-z"]);
    }

    #[test]
    fn invalid_model_response_is_a_provider_error_without_body() {
        let error = parse_model_list(br#"{"error":"secret-key"}"#, false, None, false).unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(!format!("{error:?}").contains("secret-key"));
    }

    #[tokio::test]
    async fn tokenhub_catalog_lists_only_online_language_models() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Llm,
            "tencentTokenHub",
            &[(LLM_API_KEY_ACCOUNT, "fixture-key")],
        )
        .await;
        let transport = Arc::new(FakeProviderTransport::default());
        transport.push_response(
            200,
            br#"{"object":"list","data":[
                {"id":"hy3","status":"online"},
                {"id":"hy4-preview","status":"online"},
                {"id":"hy-mt2-pro","status":"online"},
                {"id":"hy-role","status":"online"},
                {"id":"hunyuan-role-latest","status":"online"},
                {"id":"deepseek/deepseek-v4-flash","status":"online"},
                {"id":"glm-5.3","status":"online"},
                {"id":"kimi-k3","status":"online"},
                {"id":"minimax-m3","status":"online"},
                {"id":"qwen3.5-flash","status":"online"},
                {"id":"mimo-v2.5-pro","status":"online"},
                {"id":"deepseek-v4-pro","status":"pre-offline"},
                {"id":"glm-future"},
                {"id":"hy-image-v3","status":"online"},
                {"id":"hy-video-v1.5","status":"online"},
                {"id":"HY-3D-3.1","status":"online"},
                {"id":"hy-asr-3.0-preview","status":"online"},
                {"id":"minimax-speech-2.8-hd","status":"online"},
                {"id":"kinfra-text-embedding-4b","status":"online"}
            ]}"#
            .to_vec(),
        );
        let service = ProviderService::new_with_transport(
            credentials,
            Arc::new(crate::TokioTaskSpawner),
            transport.clone(),
        );

        let result = service
            .list_models(ProviderRequest {
                kind: ProviderKind::Llm,
                channel_id: Some(channel),
                thinking_enabled: false,
            })
            .await
            .unwrap();

        assert_eq!(
            result.models,
            vec![
                "deepseek/deepseek-v4-flash",
                "glm-5.3",
                "hunyuan-role-latest",
                "hy-mt2-pro",
                "hy-role",
                "hy3",
                "hy4-preview",
                "kimi-k3",
                "mimo-v2.5-pro",
                "minimax-m3",
                "qwen3.5-flash",
            ]
        );
        assert_eq!(
            transport.requests()[0].headers,
            vec![(
                "Authorization".to_string(),
                "Bearer fixture-key".to_string()
            )]
        );
    }

    #[tokio::test]
    async fn orcarouter_catalog_uses_core_channel_defaults_and_filters_capabilities() {
        let catalog = r#"{"data":[
            {"id":"orcarouter/fusion-flash","supported_endpoint_types":["openai","anthropic"]},
            {"id":"google/gemini-2.5-flash","supported_endpoint_types":["openai"],"architecture":{"input_modalities":["text","audio"]}},
            {"id":"google/gemini-2.5-flash","supported_endpoint_types":["openai"],"architecture":{"input_modalities":["text","audio"]}},
            {"id":"google/gemini-image","supported_endpoint_types":["openai-image"]},
            {"id":"google/gemini-tts","supported_endpoint_types":["openai"],"architecture":{"input_modalities":["text"]}},
            {"id":"google/gemini-unknown","supported_endpoint_types":["openai"]},
            {"id":"openai/embedding","supported_endpoint_types":["embeddings"]},
            {"id":"legacy/chat"}
        ]}"#;
        for (kind, channel_kind, key_account, expected) in [
            (
                ProviderKind::Llm,
                ChannelKind::Llm,
                LLM_API_KEY_ACCOUNT,
                vec![
                    "google/gemini-2.5-flash",
                    "google/gemini-tts",
                    "google/gemini-unknown",
                    "orcarouter/fusion-flash",
                ],
            ),
            (
                ProviderKind::Asr,
                ChannelKind::Asr,
                ASR_API_KEY_ACCOUNT,
                vec!["google/gemini-2.5-flash"],
            ),
        ] {
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel =
                create_channel_with_values(&credentials, channel_kind, "orcarouter", &[]).await;
            let transport = Arc::new(FakeProviderTransport::default());
            transport.push_response(200, catalog.as_bytes().to_vec());
            let service = ProviderService::new_with_transport(
                credentials.clone(),
                Arc::new(crate::TokioTaskSpawner),
                transport.clone(),
            );
            let request = ProviderRequest {
                kind,
                channel_id: Some(channel.clone()),
                thinking_enabled: false,
            };
            assert!(service.list_models(request.clone()).await.is_err());
            let namespace = if kind == ProviderKind::Llm {
                CredentialNamespace::Llm
            } else {
                CredentialNamespace::Asr
            };
            credentials
                .write(
                    CredentialKey::new(namespace, Some(channel), key_account).unwrap(),
                    SecretValue::new("fixture-key"),
                )
                .await
                .unwrap();
            let result = service.list_models(request).await.unwrap();
            assert_eq!(result.models, expected);
            let requests = transport.requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].url, "https://api.orcarouter.ai/v1/models");
        }
    }

    #[tokio::test]
    async fn orcarouter_catalog_matches_the_selected_llm_protocol() {
        let catalog = br#"{"data":[
            {"id":"model/chat","supported_endpoint_types":["openai"]},
            {"id":"model/responses","supported_endpoint_types":["openai-response"]},
            {"id":"model/messages","supported_endpoint_types":["anthropic"]},
            {"id":"model/all","supported_endpoint_types":["openai","openai-response","anthropic"]},
            {"id":"model/unknown"}
        ]}"#;
        for (format, expected) in [
            ("chat_completions", vec!["model/all", "model/chat"]),
            ("responses", vec!["model/all", "model/responses"]),
            ("messages", vec!["model/all", "model/messages"]),
        ] {
            let credentials = Arc::new(InMemoryCredentialStore::default());
            let channel = create_channel_with_values(
                &credentials,
                ChannelKind::Llm,
                "orcarouter",
                &[
                    (LLM_API_KEY_ACCOUNT, "fixture-key"),
                    (crate::llm_protocol::REQUEST_FORMAT_ACCOUNT, format),
                ],
            )
            .await;
            let transport = Arc::new(FakeProviderTransport::default());
            transport.push_response(200, catalog.to_vec());
            let service = ProviderService::new_with_transport(
                credentials,
                Arc::new(crate::TokioTaskSpawner),
                transport.clone(),
            );

            let result = service
                .list_models(ProviderRequest {
                    kind: ProviderKind::Llm,
                    channel_id: Some(channel),
                    thinking_enabled: false,
                })
                .await
                .unwrap();

            assert_eq!(result.models, expected, "request format: {format}");
            assert_eq!(
                transport.requests()[0].headers,
                vec![(
                    "Authorization".to_string(),
                    "Bearer fixture-key".to_string()
                )],
                "OrcaRouter /models always uses bearer authentication"
            );
        }
    }

    #[tokio::test]
    async fn custom_asr_endpoint_does_not_enable_orcarouter_catalog_rules() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "openai-compatible",
            &[
                (ASR_ENDPOINT_ACCOUNT, "https://api.orcarouter.ai/v1"),
                (ASR_MODEL_ACCOUNT, "whisper-1"),
            ],
        )
        .await;
        let transport = Arc::new(FakeProviderTransport::default());
        transport.push_response(
            200,
            br#"{"data":[{"id":"google/gemini-audio"},{"id":"openai/whisper-1"}]}"#.to_vec(),
        );
        let service = ProviderService::new_with_transport(
            credentials,
            Arc::new(crate::TokioTaskSpawner),
            transport,
        );

        let result = service
            .list_models(ProviderRequest {
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
                thinking_enabled: false,
            })
            .await
            .unwrap();

        assert_eq!(
            result.models,
            vec!["google/gemini-audio", "openai/whisper-1"]
        );
    }

    #[tokio::test]
    async fn orcarouter_validation_uses_shared_audio_chat_transcription() {
        let (endpoint, request) = spawn_http_response(
            "200 OK",
            "application/json",
            r#"{"choices":[{"message":{"content":"transcript"}}]}"#,
        );
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "orcarouter",
            &[
                (ASR_ENDPOINT_ACCOUNT, &endpoint),
                (ASR_API_KEY_ACCOUNT, "fixture-key"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
        service
            .validate(ProviderRequest {
                kind: ProviderKind::Asr,
                channel_id: Some(channel),
                thinking_enabled: false,
            })
            .await
            .unwrap();
        let request =
            String::from_utf8(request.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap();
        assert!(request.starts_with("POST /v1/chat/completions "));
        let body: serde_json::Value =
            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["model"], crate::asr::mimo::ORCAROUTER_DEFAULT_MODEL);
        let content = &body["messages"][0]["content"];
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["input_audio"]["format"], "wav");
        assert!(!content[1]["input_audio"]["data"]
            .as_str()
            .unwrap()
            .starts_with("data:"));
    }

    async fn service_with_fake_transport() -> (ProviderService, Arc<FakeProviderTransport>, String)
    {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let created = credentials
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".to_string(),
                name: "transport fixture".to_string(),
            })
            .await
            .unwrap();
        let id = match created {
            ChannelMutationResult::Created(id) => id,
            other => panic!("unexpected mutation result: {other:?}"),
        };
        credentials
            .set_active_provider(ProviderSlot::Llm, id.clone())
            .await
            .unwrap();
        for (account, value) in [
            (LLM_API_KEY_ACCOUNT, "provider-secret"),
            (
                LLM_ENDPOINT_ACCOUNT,
                "https://example.test/v1?token=url-secret",
            ),
            (LLM_EXTRA_HEADERS_ACCOUNT, r#"{"x-tenant":"header-secret"}"#),
        ] {
            credentials
                .write(
                    CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), account)
                        .unwrap(),
                    SecretValue::new(value),
                )
                .await
                .unwrap();
        }
        let transport = Arc::new(FakeProviderTransport::default());
        let credential_store: Arc<dyn CredentialStore> = credentials;
        let service = ProviderService::new_with_transport(
            credential_store,
            Arc::new(crate::TokioTaskSpawner),
            transport.clone(),
        );
        (service, transport, id)
    }

    #[tokio::test]
    async fn fake_transport_parses_models_and_redacts_request_debug() {
        let (service, transport, channel) = service_with_fake_transport().await;
        transport.push_response(
            200,
            br#"{"data":[{"id":"gpt-z"},{"id":"gpt-a"},{"id":"gpt-z"}]}"#,
        );

        let result = service
            .list_models(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(channel),
            })
            .await
            .unwrap();
        assert_eq!(result.models, vec!["gpt-a", "gpt-z"]);

        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert!(request
            .headers
            .iter()
            .any(|(name, value)| name == "Authorization" && value == "Bearer provider-secret"));
        assert!(request
            .headers
            .iter()
            .any(|(name, value)| name == "x-tenant" && value == "header-secret"));
        let debug = format!("{request:?}");
        for secret in ["provider-secret", "header-secret", "url-secret"] {
            assert!(!debug.contains(secret), "transport debug leaked {secret}");
        }
        assert_eq!(
            request.url,
            "https://example.test/v1/models?token=url-secret"
        );
    }

    #[tokio::test]
    async fn fake_transport_maps_status_timeout_cancel_size_and_invalid_json() {
        let (service, transport, channel) = service_with_fake_transport().await;
        for (status, expected) in [
            (401, "providerHttpStatus:401"),
            (403, "providerHttpStatus:403"),
            (429, "providerHttpStatus:429"),
            (500, "providerHttpStatus:500"),
            (302, "providerHttpStatus:302"),
        ] {
            transport.push_response(status, br#"{"data":[]}"#);
            let error = service
                .list_models(ProviderRequest {
                    thinking_enabled: false,
                    kind: ProviderKind::Llm,
                    channel_id: Some(channel.clone()),
                })
                .await
                .unwrap_err();
            assert_eq!(error.code, BackendErrorCode::Provider);
            assert_eq!(error.message, expected);
            assert!(!error.retryable);
        }

        transport.push_response(200, br#"not-json secret-body"#);
        let error = service
            .list_models(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(channel.clone()),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(!format!("{error:?}").contains("secret-body"));

        transport.push_response(200, vec![b'x'; MODEL_LIST_MAX_BYTES + 1]);
        let error = service
            .list_models(ProviderRequest {
                thinking_enabled: false,
                kind: ProviderKind::Llm,
                channel_id: Some(channel.clone()),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Provider);
        assert!(error.message.contains("too large"));

        for (transport_error, code, retryable) in [
            (
                ProviderTransportError::Timeout,
                BackendErrorCode::Provider,
                true,
            ),
            (
                ProviderTransportError::Connection,
                BackendErrorCode::Provider,
                true,
            ),
            (
                ProviderTransportError::Request,
                BackendErrorCode::Provider,
                false,
            ),
            (
                ProviderTransportError::ResponseTooLarge,
                BackendErrorCode::Provider,
                false,
            ),
            (
                ProviderTransportError::Cancelled,
                BackendErrorCode::Cancelled,
                false,
            ),
        ] {
            transport.push_error(transport_error);
            let error = service
                .list_models(ProviderRequest {
                    thinking_enabled: false,
                    kind: ProviderKind::Llm,
                    channel_id: Some(channel.clone()),
                })
                .await
                .unwrap_err();
            assert_eq!(error.code, code);
            assert_eq!(error.retryable, retryable);
        }
        assert_eq!(transport.requests().len(), 12);
    }

    #[tokio::test]
    async fn cancellation_token_stops_fake_transport_before_dispatch() {
        let (service, transport, channel) = service_with_fake_transport().await;
        transport.push_response(200, br#"{"data":[{"id":"never-used"}]}"#);
        let cancellation = ProviderCancellation::new();
        cancellation.cancel();
        let error = service
            .list_models_with_cancellation(
                ProviderRequest {
                    thinking_enabled: false,
                    kind: ProviderKind::Llm,
                    channel_id: Some(channel),
                },
                cancellation,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert_eq!(transport.requests().len(), 1);
    }

    #[tokio::test]
    async fn cancellation_stops_static_validation_before_network_dispatch() {
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let channel = create_channel_with_values(
            &credentials,
            ChannelKind::Asr,
            "bailian-fun-asr-flash",
            &[
                (ASR_API_KEY_ACCOUNT, "fixture-key"),
                (ASR_ENDPOINT_ACCOUNT, "http://127.0.0.1:9/v1"),
                (ASR_MODEL_ACCOUNT, "fun-asr-flash-2026-06-15"),
            ],
        )
        .await;
        let service = ProviderService::new(credentials, Arc::new(crate::TokioTaskSpawner));
        let cancellation = ProviderCancellation::new();
        cancellation.cancel();

        let error = service
            .list_models_with_cancellation(
                ProviderRequest {
                    thinking_enabled: false,
                    kind: ProviderKind::Asr,
                    channel_id: Some(channel),
                },
                cancellation,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
    }

    #[test]
    fn static_model_lists_match_legacy_provider_order_without_duplicates() {
        let expected = [
            (
                "bailian",
                vec![
                    "fun-asr-realtime",
                    "fun-asr-flash-8k-realtime",
                    "qwen3-asr-flash-realtime",
                    "qwen3-asr-flash-realtime-2026-02-10",
                    "qwen3-asr-flash-realtime-2025-10-27",
                    "qwen-audio-3.0-asr-flash",
                    "fun-asr-flash-2026-06-15",
                    "qwen3-asr-flash",
                    "fun-asr",
                    "fun-asr-2025-11-07",
                    "fun-asr-2025-08-25",
                    "fun-asr-mtl",
                    "fun-asr-mtl-2025-08-25",
                    "paraformer-v2",
                ],
            ),
            (
                "bailian-qwen3-realtime",
                vec![
                    "qwen3-asr-flash-realtime",
                    "qwen3-asr-flash-realtime-2026-02-10",
                    "qwen3-asr-flash-realtime-2025-10-27",
                ],
            ),
            ("xiaomi-mimo-asr", vec!["mimo-v2.5-asr"]),
            (
                "bailian-fun-asr-flash",
                vec!["qwen-audio-3.0-asr-flash", "fun-asr-flash-2026-06-15"],
            ),
            ("elevenlabs", vec!["scribe_v2"]),
        ];
        for (provider_type, expected_models) in expected {
            let resolved = ResolvedProvider {
                realtime_options: Default::default(),
                thinking_enabled: false,
                bailian_protocol: crate::provider_rules::BailianProtocol::Auto,
                protocol: LlmProtocolConfig::default(),
                kind: ProviderKind::Asr,
                provider_id: provider_type.to_string(),
                provider_type: provider_type.to_string(),
                model: None,
                api_key: None,
                endpoint: None,
                extra_headers: None,
            };
            let actual = static_models(&resolved).expect("provider should have static models");
            assert_eq!(actual, expected_models);
            let unique = actual.iter().collect::<std::collections::HashSet<_>>();
            assert_eq!(unique.len(), actual.len());
        }
    }

    #[test]
    fn validation_keeps_llm_codes_from_polish_failures() {
        for (message, expected_code, expected_reason) in [
            (
                "llmThinkingRequired",
                "llmThinkingRequired",
                "thinking_required",
            ),
            (
                "LLM provider failed: parse error: llmThinkingRequired",
                "llmThinkingRequired",
                "thinking_required",
            ),
            (
                "LLM provider failed: parse error: llmReasoningNoText",
                "llmReasoningNoText",
                "reasoning_no_text",
            ),
        ] {
            let error = sanitize_validation_error(provider_error(message));
            assert_eq!(error.message, expected_code);
            assert_eq!(error.provider_reason(), Some(expected_reason));
        }
        let error = sanitize_validation_error(provider_error(
            "LLM provider failed: invalid response: status 400, body: secret",
        ));
        assert_eq!(error.message, "providerHttpStatus:400");
        assert_eq!(error.provider_reason(), Some("bad_request"));
        assert!(!format!("{error:?}").contains("secret"));

        let model_error = sanitize_validation_error(provider_error(
            r#"LLM provider failed: invalid response: status 400, body: {"error":{"message":"The supported API model names are deepseek-flash, but you passed Deepseek-chat."}}"#,
        ));
        assert_eq!(model_error.message, "providerHttpStatus:400");
        assert_eq!(model_error.provider_reason(), Some("model_invalid"));
        assert_eq!(model_error.http_status(), Some(400));
        assert!(!format!("{model_error:?}").contains("Deepseek-chat"));
    }
}
