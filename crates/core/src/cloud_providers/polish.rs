use std::collections::HashMap;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use parking_lot::Mutex;

use crate::credentials::{
    CredentialNamespace, CredentialStore, LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT,
    LLM_EXTRA_HEADERS_ACCOUNT, LLM_TEMPERATURE_ACCOUNT,
};
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{PolishOutput, TextPolisher, TextStreamChunk, TextStreamSink};
use crate::provider_rules::{default_llm_endpoint, default_llm_model, parse_extra_headers};
use crate::types::SessionId;

use super::{
    invalid_provider_endpoint, map_selection_provider_error, non_blank_owned,
    overrides_reasoning_effort, overrides_thinking_enabled, parse_temperature,
    read_channel_credential, require_configured, PolishRegistration, ProviderCancellation,
};

pub struct SharedCloudTextPolisher {
    credentials: Arc<dyn CredentialStore>,
    active: Arc<Mutex<HashMap<SessionId, Arc<ProviderCancellation>>>>,
    usage_recorder: Option<Arc<crate::usage_ledger::UsageRecorder>>,
}

impl SharedCloudTextPolisher {
    pub fn new(credentials: Arc<dyn CredentialStore>) -> Self {
        Self {
            credentials,
            active: Arc::new(Mutex::new(HashMap::new())),
            usage_recorder: None,
        }
    }

    pub fn with_usage_recorder(
        mut self,
        recorder: Arc<crate::usage_ledger::UsageRecorder>,
    ) -> Self {
        self.usage_recorder = Some(recorder);
        self
    }
}

pub(crate) enum CloudPolisherProvider {
    OpenAi(crate::polish::ActiveLLMProvider),
    Gemini(crate::llm_gemini::GeminiProvider),
}

pub(super) fn usage_purpose(context: &DictationContext) -> crate::usage_ledger::ServicePurpose {
    use crate::dictation_context::DictationOutputTarget;
    use crate::usage_ledger::ServicePurpose;
    if context.polish.selection_input {
        ServicePurpose::Selection
    } else if context.polish.translation_active {
        ServicePurpose::Translation
    } else {
        match context.output_target {
            DictationOutputTarget::Qa => ServicePurpose::Question,
            DictationOutputTarget::QuickNote => ServicePurpose::QuickNote,
            DictationOutputTarget::VoiceEdit => ServicePurpose::VoiceEdit,
            DictationOutputTarget::CloudNote => ServicePurpose::CloudNote,
            _ => ServicePurpose::DictationPostprocess,
        }
    }
}

pub(super) fn attach_polisher_usage_observer(
    provider: &mut CloudPolisherProvider,
    recorder: Arc<crate::usage_ledger::UsageRecorder>,
    context: &DictationContext,
    purpose: crate::usage_ledger::ServicePurpose,
) {
    let generation = recorder.generation();
    let channel = crate::usage_ledger::sanitized_identifier(&context.llm.provider_id);
    let (label_provider, label_model, service, protocol) = match provider {
        CloudPolisherProvider::OpenAi(active) => {
            let label = active.call_label();
            let (service, protocol) = match active {
                crate::polish::ActiveLLMProvider::OpenAI(inner) => inner.usage_metadata(),
                crate::polish::ActiveLLMProvider::Codex(inner) => inner.usage_metadata(),
            };
            (label.provider, label.model, service, protocol)
        }
        CloudPolisherProvider::Gemini(inner) => {
            let (service, protocol) = inner.usage_metadata();
            (
                "gemini".to_string(),
                inner.ask_config().model.clone(),
                service,
                protocol,
            )
        }
    };
    let provider_id = crate::usage_ledger::sanitized_identifier(&label_provider);
    let service_id = crate::usage_ledger::sanitized_identifier(&service);
    let protocol_id = crate::usage_ledger::sanitized_identifier(&protocol);
    let model_id = crate::usage_ledger::sanitized_identifier(&label_model);
    let observer: crate::polish::LlmCallObserver = Arc::new(move |id, usage, outcome| {
        let record = crate::usage_ledger::UsageRecord {
            id,
            occurred_at_ms: jiff::Timestamp::now().as_millisecond(),
            kind: crate::usage_ledger::ServiceKind::Llm,
            purpose,
            outcome,
            provider: provider_id.clone(),
            service: service_id.clone(),
            protocol: protocol_id.clone(),
            input_accounting: usage.input_accounting,
            channel: channel.clone(),
            model: model_id.clone(),
            audio_ms: None,
            input_tokens: usage.input,
            output_tokens: usage.output,
            cached_input_tokens: usage.cached_input,
            cache_write_input_tokens: usage.cache_write_input,
            reasoning_tokens: usage.reasoning,
            synthesized_characters: None,
        };
        let _ = recorder.submit(generation, record);
    });
    match provider {
        CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(inner)) => {
            inner.set_call_observer(observer);
        }
        CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::Codex(inner)) => {
            inner.set_call_observer(observer);
        }
        CloudPolisherProvider::Gemini(inner) => {
            inner.set_call_observer(observer);
        }
    }
}

impl TextPolisher for SharedCloudTextPolisher {
    fn polish(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        raw_text: String,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
        let cancellation = Arc::new(ProviderCancellation::default());
        {
            let mut active = self.active.lock();
            match active.entry(session_id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Arc::clone(&cancellation));
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    return Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Busy,
                            "polish request already exists for this session",
                        ))
                    });
                }
            }
        }
        let registration = PolishRegistration {
            session_id,
            cancellation: Arc::clone(&cancellation),
            active: Arc::clone(&self.active),
        };
        let credentials = Arc::clone(&self.credentials);
        let usage_recorder = self
            .usage_recorder
            .clone()
            .or_else(|| context.usage_recorder());
        Box::pin(async move {
            let _registration = registration;
            if raw_text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "polish input must not be empty",
                ));
            }
            let mut provider =
                build_cloud_polisher_provider(credentials.as_ref(), context.as_ref()).await?;
            // The engine already checked the primary. Here the invocation names the
            // destination, which may be LM Studio even though a local primary cannot fail over.
            if let Some(backup) = context
                .failover
                .llm
                .iter()
                .find(|p| p.provider_id == context.llm.provider_id)
            {
                if backup.provider_type != context.llm.provider_type
                    || !context.failover.valid()
                    || !crate::channel_failover::eligible(&context)
                {
                    return Err(cancelled_provider_error());
                }
            }
            if let CloudPolisherProvider::OpenAi(crate::polish::ActiveLLMProvider::OpenAI(
                provider,
            )) = &mut provider
            {
                provider.set_dictation_session(session_id);
            }
            if let Some(recorder) = usage_recorder {
                attach_polisher_usage_observer(
                    &mut provider,
                    recorder,
                    &context,
                    usage_purpose(&context),
                );
            }
            tokio::select! {
                _ = cancellation.cancelled() => Err(cancelled_provider_error()),
                result = run_cloud_polish(
                    provider,
                    Arc::clone(&context),
                    raw_text,
                    partials,
                    Arc::clone(&cancellation),
                ) => result,
            }
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let cancellation = self.active.lock().get(&session_id).cloned();
        Box::pin(async move {
            if let Some(cancellation) = cancellation {
                cancellation.cancel();
            }
            Ok(())
        })
    }
}

struct PolishStreamPublisher {
    sink: Arc<dyn TextStreamSink>,
    cancellation: Arc<ProviderCancellation>,
    state: Mutex<PolishStreamState>,
}

#[derive(Default)]
struct PolishStreamState {
    translation: Option<crate::prompt_compose::PolishTranslationStream>,
    offset: u64,
    error: Option<BackendError>,
}

impl PolishStreamPublisher {
    fn new(
        sink: Arc<dyn TextStreamSink>,
        cancellation: Arc<ProviderCancellation>,
        translation: Option<crate::prompt_compose::PolishTranslationStream>,
    ) -> Self {
        Self {
            sink,
            cancellation,
            state: Mutex::new(PolishStreamState {
                translation,
                ..PolishStreamState::default()
            }),
        }
    }

    fn publish(&self, delta: &str) {
        let mut state = self.state.lock();
        if self.cancellation.is_cancelled() || state.error.is_some() {
            return;
        }
        let text = match state.translation.as_mut() {
            Some(translation) => translation.push(delta),
            None => delta.to_owned(),
        };
        if text.is_empty() {
            return;
        }
        let offset = state.offset;
        state.offset += text.chars().count() as u64;
        if let Err(error) = self.sink.publish(TextStreamChunk { text, offset }) {
            state.error = Some(error);
        }
    }

    fn should_cancel(&self) -> bool {
        self.cancellation.is_cancelled() || self.state.lock().error.is_some()
    }

    fn take_error(&self) -> Option<BackendError> {
        self.state.lock().error.take()
    }
}

async fn run_cloud_polish(
    provider: CloudPolisherProvider,
    context: Arc<DictationContext>,
    raw_text: String,
    partials: Arc<dyn TextStreamSink>,
    cancellation: Arc<ProviderCancellation>,
) -> Result<PolishOutput, BackendError> {
    if cancellation.is_cancelled() {
        return Err(cancelled_provider_error());
    }
    let document_permit = context.document_request_permit();
    let call_label = match &provider {
        CloudPolisherProvider::OpenAi(provider) => provider.call_label(),
        CloudPolisherProvider::Gemini(_) => crate::polish::LlmCallLabel {
            provider: context.llm.provider_id.clone(),
            model: context
                .llm
                .model
                .clone()
                .or_else(|| default_llm_model(&context.llm.provider_type).map(str::to_string))
                .unwrap_or_default(),
        },
    };
    let input_chars = raw_text.chars().count();
    let stream = PolishStreamPublisher::new(
        Arc::clone(&partials),
        Arc::clone(&cancellation),
        context
            .polish
            .translation_active
            .then(crate::prompt_compose::PolishTranslationStream::default),
    );
    let on_delta = |delta: &str| stream.publish(delta);
    let should_cancel = || stream.should_cancel();
    let result = crate::polish::history_guard::for_context(
        &context,
        &raw_text,
        &on_delta,
        &should_cancel,
        |prompt, send| {
            let dispatch = crate::host_document::permission::dispatch(
                document_permit.clone(),
                run_compiled_polish(
                    &provider,
                    &context,
                    prompt.system,
                    prompt.user,
                    input_chars,
                    send,
                    &should_cancel,
                ),
            );
            let selection = context.polish.selection_input;
            async move {
                dispatch.await?.map_err(|error| {
                    if selection {
                        map_selection_provider_error(error)
                    } else {
                        error.into_backend()
                    }
                })
            }
        },
    )
    .await;
    if let Some(error) = stream.take_error() {
        return Err(error);
    }
    let polished = result?;
    if cancellation.is_cancelled() {
        return Err(cancelled_provider_error());
    }
    let mut output = if context.polish.translation_active {
        match crate::split_polish_translate_output(&polished) {
            Some((source_text, text)) => PolishOutput {
                text,
                source_text,
                llm_call_label: None,
            },
            None => {
                if context.polish.selection_input || crate::prompt_compose::contains_translation_marker(&polished) {
                    return Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "llmResponseIncomplete",
                    ));
                }
                log::warn!(
                    "[cloud-provider] polish+translate response missing markers; using plain translation"
                );
                let stream = PolishStreamPublisher::new(
                    Arc::clone(&partials),
                    Arc::clone(&cancellation),
                    Some(crate::prompt_compose::PolishTranslationStream::plain()),
                );
                let on_delta = |delta: &str| stream.publish(delta);
                let should_cancel = || stream.should_cancel();
                let result = match &provider {
                    CloudPolisherProvider::OpenAi(provider) => {
                        provider
                            .translate_to_streaming(
                                &raw_text,
                                &context.polish.translation_target_language,
                                &context.polish.working_languages,
                                context.polish.chinese_script_preference,
                                context.polish.output_language_preference,
                                context.polish.front_app.as_deref(),
                                on_delta,
                                should_cancel,
                            )
                            .await
                    }
                    CloudPolisherProvider::Gemini(provider) => {
                        provider
                            .translate_to_streaming(
                                &raw_text,
                                &context.polish.translation_target_language,
                                &context.polish.working_languages,
                                context.polish.chinese_script_preference,
                                context.polish.output_language_preference,
                                context.polish.front_app.as_deref(),
                                on_delta,
                                should_cancel,
                            )
                            .await
                    }
                };
                if let Some(error) = stream.take_error() {
                    return Err(error);
                }
                let text = result.map_err(crate::polish::LLMError::into_backend)?;
                if crate::prompt_compose::contains_translation_marker(&text) {
                    return Err(BackendError::new(BackendErrorCode::Provider, "llmResponseIncomplete"));
                }
                PolishOutput::text(text.trim().to_owned())
            }
        }
    } else {
        PolishOutput::text(polished)
    };
    if cancellation.is_cancelled() {
        return Err(cancelled_provider_error());
    }
    if output.text.trim().is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::Provider,
            "LLM provider returned empty polish output",
        ));
    }
    output.llm_call_label = Some(call_label);
    Ok(output)
}

async fn run_compiled_polish<F, C>(
    provider: &CloudPolisherProvider,
    context: &DictationContext,
    system: String,
    user: String,
    input_chars: usize,
    on_delta: F,
    should_cancel: C,
) -> Result<String, crate::polish::LLMError>
where
    F: Fn(&str) + Send + Sync,
    C: Fn() -> bool + Send + Sync,
{
    if context.polish.selection_input {
        match provider {
            CloudPolisherProvider::OpenAi(provider) => {
                provider
                    .selection_streaming(system, user, on_delta, should_cancel)
                    .await
            }
            CloudPolisherProvider::Gemini(provider) => {
                provider
                    .selection_streaming(system, user, on_delta, should_cancel)
                    .await
            }
        }
    } else {
        match provider {
            CloudPolisherProvider::OpenAi(
                provider @ crate::polish::ActiveLLMProvider::Codex(_),
            ) if !context.polish.translation_active => {
                provider.complete_compiled(system, user, input_chars).await
            }
            CloudPolisherProvider::OpenAi(provider) => {
                provider
                    .complete_compiled_streaming(
                        system,
                        user,
                        input_chars,
                        false,
                        on_delta,
                        should_cancel,
                    )
                    .await
            }
            CloudPolisherProvider::Gemini(provider) if !context.polish.translation_active => {
                provider.complete_compiled(system, user).await
            }
            CloudPolisherProvider::Gemini(provider) => {
                provider
                    .selection_streaming(system, user, on_delta, should_cancel)
                    .await
            }
        }
    }
}

pub(super) async fn build_cloud_polisher_provider(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
) -> Result<CloudPolisherProvider, BackendError> {
    build_cloud_channel_provider(
        credentials,
        &context.llm,
        context.pipeline_mode == crate::shared_types::PipelineMode::Deepseek,
        context.polish.llm_thinking_enabled,
        context.polish.polish_request_overrides.as_ref(),
    )
    .await
}

pub(crate) async fn build_cloud_channel_provider(
    credentials: &dyn CredentialStore,
    route: &crate::dictation_context::ProviderInvocation,
    deepseek_suite: bool,
    thinking: bool,
    overrides: Option<&crate::polish_strategy::PolishRequestOverrides>,
) -> Result<CloudPolisherProvider, BackendError> {
    if deepseek_suite {
        let suite = crate::deepseek_suite::DeepSeekSuiteConfig::load(credentials).await?;
        require_configured(&suite.api_key, "DeepSeek suite API key")?;
        let config = crate::polish::OpenAICompatibleConfig::new(
            "deepseek",
            "DeepSeek suite",
            crate::deepseek_suite::ENDPOINT,
            suite.api_key,
            crate::deepseek_suite::MODEL,
        )
        .with_thinking_enabled(thinking);
        return Ok(CloudPolisherProvider::OpenAi(
            crate::polish::ActiveLLMProvider::OpenAI(
                crate::polish::OpenAICompatibleLLMProvider::new(config),
            ),
        ));
    }
    let channel_id = route.provider_id.trim();
    let provider_type = route.provider_type.trim();
    if channel_id.is_empty() || provider_type.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "LLM channel id and provider type must not be empty",
        ));
    }
    let model = route
        .model
        .clone()
        .and_then(non_blank_owned)
        .or_else(|| default_llm_model(provider_type).map(str::to_string))
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::Provider, "LLM model is not configured")
        })?;
    if provider_type == crate::siwc::PROVIDER_ID {
        let service = credentials
            .siwc()
            .ok_or_else(|| crate::siwc::error("unavailable").into_backend())?;
        let access = service
            .access(channel_id)
            .await
            .map_err(crate::siwc::SiwcError::into_backend)?;
        let config = crate::polish::OpenAICompatibleConfig::new(
            crate::siwc::PROVIDER_ID,
            "ChatGPT Plan",
            crate::siwc::API_BASE,
            "",
            model,
        )
        .for_channel(channel_id)
        .with_temperature(None);
        let provider =
            crate::polish::OpenAICompatibleLLMProvider::new(config).with_siwc_access(access);
        return Ok(CloudPolisherProvider::OpenAi(
            crate::polish::ActiveLLMProvider::OpenAI(provider),
        ));
    }
    if provider_type == crate::polish::CODEX_OAUTH_PROVIDER_ID {
        let mut config =
            crate::polish::CodexOAuthConfig::new(model).with_thinking_enabled(thinking);
        if let Some(effort) = overrides_reasoning_effort(overrides) {
            let effort = (effort != "none").then_some(effort);
            config = config.with_reasoning_effort(effort);
        }
        config = config.with_max_output_tokens(overrides.and_then(|value| value.max_tokens));
        let provider = crate::polish::CodexOAuthLLMProvider::new(config);
        return Ok(CloudPolisherProvider::OpenAi(
            crate::polish::ActiveLLMProvider::Codex(provider),
        ));
    }

    let api_key = read_channel_credential(
        credentials,
        CredentialNamespace::Llm,
        channel_id,
        LLM_API_KEY_ACCOUNT,
    )
    .await?
    .unwrap_or_default();
    let configured_endpoint = read_channel_credential(
        credentials,
        CredentialNamespace::Llm,
        channel_id,
        LLM_ENDPOINT_ACCOUNT,
    )
    .await?;
    if crate::provider_rules::api_key_required(
        crate::ProviderKind::Llm,
        provider_type,
        configured_endpoint.as_deref(),
    ) {
        require_configured(&api_key, "LLM API key")?;
    }
    let endpoint = configured_endpoint
        .and_then(non_blank_owned)
        .or_else(|| default_llm_endpoint(provider_type).map(str::to_string))
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::Provider, "LLM endpoint is not configured")
        })?;
    crate::endpoint_security::validate_http_endpoint(&endpoint)
        .map_err(|_| invalid_provider_endpoint())?;
    let configured_temperature = read_channel_credential(
        credentials,
        CredentialNamespace::Llm,
        channel_id,
        LLM_TEMPERATURE_ACCOUNT,
    )
    .await?
    .as_deref()
    .map(parse_temperature)
    .transpose()?
    .flatten();
    let strategy_temperature = overrides.and_then(|overrides| overrides.temperature());
    let extra_headers = read_channel_credential(
        credentials,
        CredentialNamespace::Llm,
        channel_id,
        LLM_EXTRA_HEADERS_ACCOUNT,
    )
    .await?
    .as_deref()
    .map(parse_extra_headers)
    .transpose()?
    .unwrap_or_default();
    if provider_type == "gemini" {
        let thinking_enabled = overrides_thinking_enabled(thinking, overrides);
        let mut config =
            crate::llm_gemini::GeminiConfig::new(api_key, model, endpoint.trim_end_matches('/'))
                .with_thinking_enabled(thinking_enabled)
                .with_max_output_tokens(overrides.and_then(|value| value.max_tokens))
                .with_extra_headers(extra_headers);
        if let Some(temperature) = strategy_temperature.or(configured_temperature) {
            config = config.with_temperature(temperature);
        }
        let provider = crate::llm_gemini::GeminiProvider::new(config);
        return Ok(CloudPolisherProvider::Gemini(provider));
    }

    let protocol =
        crate::llm_protocol::LlmProtocolConfig::load(credentials, channel_id, provider_type)
            .await?;
    let temperature = strategy_temperature.or_else(|| {
        crate::polish::openai_compatible_temperature_for_provider(
            provider_type,
            configured_temperature,
        )
    });
    let config = crate::polish::OpenAICompatibleConfig::new(
        provider_type,
        "OpenLess LLM",
        endpoint,
        api_key,
        model,
    )
    .for_channel(channel_id)
    .with_protocol(protocol)
    .with_thinking_enabled(thinking)
    .with_reasoning_effort(overrides_reasoning_effort(overrides))
    .with_max_tokens_override(overrides.and_then(|value| value.max_tokens))
    .with_temperature(temperature)
    .with_extra_headers(extra_headers);
    Ok(CloudPolisherProvider::OpenAi(
        crate::polish::ActiveLLMProvider::OpenAI(crate::polish::OpenAICompatibleLLMProvider::new(
            config,
        )),
    ))
}

fn cancelled_provider_error() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "LLM polish request cancelled")
}

#[cfg(test)]
mod tests;
