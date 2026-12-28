use std::sync::Arc;

use crate::config::{TaskSpawner, TokioTaskSpawner};
use crate::credentials::{
    CredentialNamespace, CredentialStore, OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT,
    OMNI_EXTRA_HEADERS_ACCOUNT, OMNI_MODEL_ACCOUNT, OMNI_REALTIME_OPTIONS_ACCOUNT,
    OMNI_TEMPERATURE_ACCOUNT,
};
use crate::dictation_context::DictationContext;
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::PolishOutput;
use crate::provider_rules::{default_omni_endpoint, default_omni_model, parse_extra_headers};

use super::{
    invalid_provider_endpoint, map_selection_provider_error, non_blank_owned,
    overrides_reasoning_effort, overrides_thinking_enabled, parse_temperature,
    read_channel_credential, require_configured,
};

mod output;
mod session;

#[cfg(test)]
pub(crate) use output::omni_prompts_for_context;
pub use session::SharedOmniDictationEngine;

use output::{build_omni_prompts, finalize_omni_output, PromptEcho};

fn strategy_temperature(context: &DictationContext) -> Option<f32> {
    context
        .polish
        .polish_request_overrides
        .as_ref()
        .and_then(|overrides| overrides.temperature())
}

fn omni_temperature(
    context: &DictationContext,
    provider_type: &str,
    configured_temperature: Option<f32>,
) -> Option<f32> {
    strategy_temperature(context).or_else(|| {
        crate::polish::openai_compatible_temperature_for_provider(
            provider_type,
            configured_temperature,
        )
    })
}

fn strategy_reasoning_effort(context: &DictationContext) -> Option<String> {
    overrides_reasoning_effort(context.polish.polish_request_overrides.as_ref())
}

fn strategy_thinking_enabled(context: &DictationContext) -> bool {
    overrides_thinking_enabled(
        context.polish.llm_thinking_enabled,
        context.polish.polish_request_overrides.as_ref(),
    )
}

fn strategy_max_tokens(context: &DictationContext) -> Option<u32> {
    context
        .polish
        .polish_request_overrides
        .as_ref()
        .and_then(|overrides| overrides.max_tokens)
}

pub(super) async fn build_omni_provider(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
) -> Result<crate::omni::OmniProvider, BackendError> {
    build_omni_provider_with_task_spawner(credentials, context, Arc::new(TokioTaskSpawner)).await
}

pub(crate) async fn build_omni_provider_with_task_spawner(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
    task_spawner: Arc<dyn TaskSpawner>,
) -> Result<crate::omni::OmniProvider, BackendError> {
    let provider_id = context.omni.provider_id.trim();
    let provider_type = context.omni.provider_type.trim();
    if provider_id.is_empty() || provider_type.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "Omni provider id and type must not be empty",
        ));
    }
    let api_key = read_channel_credential(
        credentials,
        CredentialNamespace::Omni,
        provider_id,
        OMNI_API_KEY_ACCOUNT,
    )
    .await?
    .unwrap_or_default();
    let realtime = crate::provider_rules::is_realtime_omni_provider(provider_type);
    if !realtime {
        require_configured(&api_key, "Omni API key")?;
    }
    let realtime_options = if realtime {
        let raw = read_channel_credential(
            credentials,
            CredentialNamespace::Omni,
            provider_id,
            OMNI_REALTIME_OPTIONS_ACCOUNT,
        )
        .await?
        .unwrap_or_default();
        crate::omni::realtime_options::RealtimeOptions::parse(&raw)
            .map_err(crate::polish::LLMError::into_backend)?
    } else {
        Default::default()
    };
    let model = context
        .omni
        .model
        .clone()
        .and_then(non_blank_owned)
        .or(read_channel_credential(
            credentials,
            CredentialNamespace::Omni,
            provider_id,
            OMNI_MODEL_ACCOUNT,
        )
        .await?
        .and_then(non_blank_owned))
        .or_else(|| default_omni_model(provider_type).map(str::to_string))
        .ok_or_else(|| {
            BackendError::new(BackendErrorCode::Provider, "Omni model is not configured")
        })?;
    let base_url = read_channel_credential(
        credentials,
        CredentialNamespace::Omni,
        provider_id,
        OMNI_ENDPOINT_ACCOUNT,
    )
    .await?
    .and_then(non_blank_owned)
    .or_else(|| default_omni_endpoint(provider_type).map(str::to_string))
    .ok_or_else(|| {
        BackendError::new(
            BackendErrorCode::Provider,
            "Omni endpoint is not configured",
        )
    })?;
    if !realtime && provider_type == "gemini" && crate::asr::gemini_live::is_live_model(&model) {
        crate::asr::gemini_live::transport::endpoint(&base_url)
            .map_err(|_| invalid_provider_endpoint())?;
    } else if !realtime {
        crate::endpoint_security::validate_http_endpoint(&base_url)
            .map_err(|_| invalid_provider_endpoint())?;
    }
    let extra_headers = read_channel_credential(
        credentials,
        CredentialNamespace::Omni,
        provider_id,
        OMNI_EXTRA_HEADERS_ACCOUNT,
    )
    .await?
    .as_deref()
    .map(|value| {
        if realtime {
            crate::omni::realtime_options::parse_headers(value)
                .map_err(crate::polish::LLMError::into_backend)
        } else {
            parse_extra_headers(value)
        }
    })
    .transpose()?
    .unwrap_or_default();
    let configured_temperature = read_channel_credential(
        credentials,
        CredentialNamespace::Omni,
        provider_id,
        OMNI_TEMPERATURE_ACCOUNT,
    )
    .await?
    .as_deref()
    .map(parse_temperature)
    .transpose()?
    .flatten();
    let temperature = omni_temperature(context, provider_type, configured_temperature);
    let config = crate::omni::OmniConfig {
        provider_id: provider_type.to_string(),
        base_url,
        api_key,
        model,
        extra_headers,
        temperature,
        thinking_enabled: strategy_thinking_enabled(context),
        max_tokens_override: strategy_max_tokens(context),
        reasoning_effort: strategy_reasoning_effort(context),
        realtime_options,
    };
    if realtime {
        config
            .realtime_options
            .authenticated_headers(&config.api_key, &config.extra_headers)
            .map_err(crate::polish::LLMError::into_backend)?;
        crate::omni::openai_realtime::transport::configured_endpoint(&config)
            .map_err(crate::polish::LLMError::into_backend)?;
    }
    let provider = crate::omni::OmniProvider::with_task_spawner(config, task_spawner)
        .with_cache_channel(provider_id)
        .with_transcription_hints(&context.polish.working_languages, &context.polish.hotwords);
    validate_omni_context(&provider, context)?;
    Ok(provider)
}

pub(super) fn omni_usage_purpose(
    context: &DictationContext,
) -> crate::usage_ledger::ServicePurpose {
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
            _ => ServicePurpose::Dictation,
        }
    }
}

pub(super) fn attach_omni_usage_observer(
    provider: &mut crate::omni::OmniProvider,
    recorder: Arc<crate::usage_ledger::UsageRecorder>,
    channel_id: &str,
    purpose: Arc<dyn Fn() -> crate::usage_ledger::ServicePurpose + Send + Sync>,
) {
    let generation = recorder.generation();
    let label = provider.call_label();
    let (service, protocol) = provider.usage_metadata();
    let provider_id = crate::usage_ledger::sanitized_identifier(&label.provider);
    let service_id = crate::usage_ledger::sanitized_identifier(&service);
    let protocol_id = crate::usage_ledger::sanitized_identifier(&protocol);
    let channel = crate::usage_ledger::sanitized_identifier(channel_id);
    let model = crate::usage_ledger::sanitized_identifier(&label.model);
    provider.set_call_observer(Arc::new(move |id, usage, outcome| {
        let record = crate::usage_ledger::UsageRecord {
            id,
            occurred_at_ms: jiff::Timestamp::now().as_millisecond(),
            kind: crate::usage_ledger::ServiceKind::Multimodal,
            purpose: purpose(),
            outcome,
            provider: provider_id.clone(),
            service: service_id.clone(),
            protocol: protocol_id.clone(),
            input_accounting: usage.input_accounting,
            channel: channel.clone(),
            model: model.clone(),
            audio_ms: None,
            input_tokens: usage.input,
            output_tokens: usage.output,
            cached_input_tokens: usage.cached_input,
            cache_write_input_tokens: usage.cache_write_input,
            reasoning_tokens: usage.reasoning,
            synthesized_characters: None,
        };
        let _ = recorder.submit(generation, record);
    }));
}

pub(crate) fn attach_omni_usage_for_context(
    provider: &mut crate::omni::OmniProvider,
    recorder: Arc<crate::usage_ledger::UsageRecorder>,
    context: &DictationContext,
    purpose: crate::usage_ledger::ServicePurpose,
) {
    attach_omni_usage_observer(
        provider,
        recorder,
        &context.omni.provider_id,
        Arc::new(move || purpose),
    );
}

pub(super) fn validate_omni_context(
    provider: &crate::omni::OmniProvider,
    context: &DictationContext,
) -> Result<(), BackendError> {
    if provider.is_transcription_only() && context.polish.translation_active {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "Gemini Transcribe does not support translation in Multimodal mode; use Traditional mode with a language model",
        ));
    }
    Ok(())
}

pub(super) async fn guarded_omni_text(
    provider: &crate::omni::OmniProvider,
    context: &DictationContext,
    raw: &str,
) -> Result<PolishOutput, BackendError> {
    let permit = context.document_request_permit();
    let reply = crate::polish::history_guard::for_context(
        context,
        raw,
        &|_| {},
        || false,
        |prompt, _| {
            let permit = permit.clone();
            async move {
                crate::host_document::permission::dispatch(
                    permit,
                    provider.complete(&prompt.system, &prompt.user, None),
                )
                .await?
                .map_err(|error| {
                    if context.polish.selection_input {
                        map_selection_provider_error(error)
                    } else {
                        error.into_backend()
                    }
                })
            }
        },
    )
    .await?;
    parse_omni_text(&reply, context.polish.translation_active)
}

fn parse_omni_text(reply: &str, translation: bool) -> Result<PolishOutput, BackendError> {
    let cleaned = crate::output_cleaning::clean_polish_output(reply);
    let invalid = || BackendError::new(BackendErrorCode::Provider, "llmResponseIncomplete");
    let contains_wrapper = |text: &str| {
        text.contains("[OPENLESS_")
            || text.contains("[/OPENLESS_")
            || text.contains("OPENLESS_TEXT]]")
            || text.contains("OPENLESS_TRANSLATION]]")
            || text.contains("OPENLESS_POLISHED_SOURCE]]")
    };
    let text = if translation && crate::prompt_compose::contains_translation_marker(&cleaned) {
        let (source, target) = crate::split_polish_translate_output(&cleaned).ok_or_else(invalid)?;
        if source.as_deref().is_some_and(contains_wrapper) {
            return Err(invalid());
        }
        target
    } else if let Some(body) = cleaned.strip_prefix(crate::prompts::OMNI_TEXT_MARKER) {
        body.strip_suffix("[[/OPENLESS_TEXT]]").ok_or_else(invalid)?.trim().to_owned()
    } else {
        cleaned
    };
    if text.is_empty() || contains_wrapper(&text) {
        return Err(invalid());
    }
    Ok(PolishOutput::text(text))
}

/// Plain-text completion on the Omni channel.
pub(crate) async fn polish_with_omni_text(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
    raw_text: &str,
) -> Result<PolishOutput, BackendError> {
    if raw_text.trim().is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "polish input must not be empty",
        ));
    }
    let mut provider = build_omni_provider(credentials, context).await?;
    if let Some(recorder) = context.usage_recorder() {
        attach_omni_usage_for_context(
            &mut provider,
            recorder,
            context,
            omni_usage_purpose(context),
        );
    }
    guarded_omni_text(&provider, context, raw_text).await
}

/// Validate an Omni provider using the dictation request path.
pub async fn validate_shared_omni_provider(
    credentials: Arc<dyn CredentialStore>,
    context: Arc<DictationContext>,
    task_spawner: Arc<dyn TaskSpawner>,
) -> Result<(), BackendError> {
    let provider =
        build_omni_provider_with_task_spawner(credentials.as_ref(), context.as_ref(), task_spawner)
            .await?;
    if provider.is_realtime() {
        // Check the actual GA socket and session configuration, without microphone
        // capture, synthetic transcription, or a response-generation request.
        return provider
            .validate_connection()
            .await
            .map_err(crate::polish::LLMError::into_backend);
    }
    let silence = || crate::asr::wav::encode_wav_16k_mono(&vec![0; 8_000]);
    if provider.is_transcription_only() {
        provider
            .complete("", "", Some(&silence()))
            .await
            .map_err(crate::polish::LLMError::into_backend)?;
        return Ok(());
    }
    let label = provider.call_label();
    // OpenAI audio chat models (`gpt-audio-*`, `gpt-4o-audio-preview`) reject
    // text-only input, so they get the silence probe right away.
    let audio_model =
        label.provider == "openai" && label.model.to_ascii_lowercase().contains("audio");
    if !audio_model {
        match provider.complete("验证连接", "ping", None).await {
            // Other models that need audio are recognized by how they refuse text.
            Err(crate::polish::LLMError::InvalidResponse { status, body })
                if rejects_text_only_input(status, &body) => {}
            result => {
                if result
                    .map_err(crate::polish::LLMError::into_backend)?
                    .trim()
                    .is_empty()
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "Omni provider returned empty validation output",
                    ));
                }
                return Ok(());
            }
        }
    }
    provider
        .complete("验证连接", "ping", Some(&silence()))
        .await
        .map_err(crate::polish::LLMError::into_backend)?;
    // As above, a reply to silence may legitimately be empty.
    Ok(())
}

/// A text-only request refused because the model needs audio input, e.g. OpenAI's
/// "This model requires that either input content or output modality contain audio."
fn rejects_text_only_input(status: u16, body: &str) -> bool {
    if !matches!(status, 400 | 422) {
        return false;
    }
    let error = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = error
        .as_ref()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .or_else(|| value.get("message"))
        })
        .and_then(serde_json::Value::as_str)
        .unwrap_or(body)
        .to_ascii_lowercase();
    [
        "requires that either input content or output modality contain audio",
        "requires audio input",
        "audio input is required",
        "must include audio input",
        "需要音频输入",
        "必须包含音频输入",
    ]
    .iter()
    .any(|reason| message.contains(reason))
}

/// Transcribe audio to instruction text via Omni for Selection Voice and Less Computer.
pub(crate) async fn complete_omni_instruction_from_wav(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
    wav_bytes: &[u8],
    system_prompt: &str,
    task_spawner: Arc<dyn TaskSpawner>,
) -> Result<String, BackendError> {
    let mut provider =
        build_omni_provider_with_task_spawner(credentials, context, task_spawner).await?;
    if let Some(recorder) = context.usage_recorder() {
        attach_omni_usage_for_context(
            &mut provider,
            recorder,
            context,
            omni_usage_purpose(context),
        );
    }
    let result = provider
        .complete(system_prompt, "", Some(wav_bytes))
        .await
        .map_err(crate::polish::LLMError::into_backend)?;
    Ok(result.trim().to_string())
}

/// Replay a multimodal dictation recording through the Omni channel using the
/// same prompt contract and output sanitizer (`finalize_omni_output`) as live runs.
pub(crate) async fn retranscribe_omni_dictation_from_wav(
    provider: &crate::omni::OmniProvider,
    context: &DictationContext,
    wav_bytes: &[u8],
) -> Result<(String, Option<String>), BackendError> {
    let transcription_only = provider.is_transcription_only();
    let (system_prompt, user_prompt) = if transcription_only {
        Default::default()
    } else {
        build_omni_prompts(context)
    };
    let raw = provider
        .complete_streaming(
            &system_prompt,
            &user_prompt,
            Some(wav_bytes),
            |_| {},
            || false,
        )
        .await
        .map_err(crate::polish::LLMError::into_backend)?;
    let (text, source_text) = if transcription_only {
        (raw.trim().to_string(), None)
    } else {
        let echo = PromptEcho::new(&[&system_prompt, &user_prompt]);
        finalize_omni_output(&raw, context.polish.translation_active, None, &echo)
    };
    Ok((text, source_text))
}

pub(crate) async fn is_omni_provider_configured(
    credentials: &dyn CredentialStore,
    context: &DictationContext,
    task_spawner: Arc<dyn TaskSpawner>,
) -> bool {
    let mut probe = context.clone();
    probe.polish.translation_active = false;
    build_omni_provider_with_task_spawner(credentials, &probe, task_spawner)
        .await
        .is_ok()
}

pub(super) fn cancelled_omni_error() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "Omni request cancelled")
}

#[cfg(test)]
mod tests;
