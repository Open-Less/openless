//! Multimodal (Omni) recognition model clients (OpenAI-compatible, Gemini, Gemini Transcribe).

mod gemini_transcribe;
pub(crate) mod openai_realtime;
pub mod realtime_options;

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use serde_json::{json, Value};

use crate::llm_protocol::{LlmRequestFormat, StreamEvent, TextEventStream};
use crate::polish::{
    apply_openai_compatible_thinking_control_with_effort, chat_completions_url,
    extract_assistant_content, openai_model_omits_custom_temperature,
    openai_model_uses_max_completion_tokens, safe_str_slice, LLMError, ModelRecovery,
};

pub const OMNI_GEMINI_PROVIDER_ID: &str = "gemini";
pub(crate) const OMNI_DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 90;
/// How long the gateway may stay silent after 200 + SSE headers before the first frame.
const OMNI_FIRST_TOKEN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const BODY_PREVIEW_LIMIT: usize = 200;

#[derive(Clone, Debug)]
pub struct OmniConfig {
    pub provider_id: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub extra_headers: HashMap<String, String>,
    pub temperature: Option<f32>,
    pub thinking_enabled: bool,
    pub max_tokens_override: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub realtime_options: realtime_options::RealtimeOptions,
}

impl OmniConfig {
    pub fn is_gemini(&self) -> bool {
        self.provider_id.trim() == OMNI_GEMINI_PROVIDER_ID
            || self.base_url.contains("generativelanguage.googleapis.com")
    }

    /// Returns true for DashScope hosts that require data:;base64 URLs.
    fn audio_requires_data_url(&self) -> bool {
        reqwest::Url::parse(self.base_url.trim())
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .is_some_and(|host| host.contains("dashscope") || host.contains("aliyuncs"))
    }
}

/// Build-time snapshot of one Omni call (provider id + model) for history attribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmniCallLabel {
    pub provider: String,
    pub model: String,
}

pub struct OpenAICompatibleOmni {
    channel_id: String,
    recovery: ModelRecovery,
    config: OmniConfig,
    client: reqwest::Client,
    call_observer: Option<crate::polish::LlmCallObserver>,
}

impl OpenAICompatibleOmni {
    pub fn new(config: OmniConfig) -> Self {
        let client = crate::net::provider_http(&config.base_url, OMNI_DEFAULT_REQUEST_TIMEOUT_SECS);
        Self {
            config,
            client,
            channel_id: String::new(),
            recovery: ModelRecovery::default(),
            call_observer: None,
        }
    }

    pub(crate) fn set_call_observer(&mut self, observer: crate::polish::LlmCallObserver) {
        self.call_observer = Some(observer);
    }

    pub(crate) fn usage_metadata(&self) -> (String, String) {
        (
            crate::prompt_cache::service_id(&self.config.base_url).into(),
            "chat_completions".into(),
        )
    }

    fn omni_body(&self, stream: bool, messages: Vec<Value>) -> Value {
        let mut body = json!({
            "model": self.config.model,
            "stream": stream,
            "messages": messages,
        });
        if stream
            && self.call_observer.is_some()
            && crate::prompt_cache::supports_omni_usage(&self.config)
        {
            body["stream_options"] = json!({"include_usage": true});
        }
        if let Some(temperature) = self.config.temperature {
            if !(self.config.provider_id.trim() == "openai"
                && openai_model_omits_custom_temperature(&self.config.model))
            {
                body["temperature"] = json!(temperature);
            }
        }
        if let Some(max_tokens) = self.config.max_tokens_override {
            let field = if self.config.provider_id.trim() == "openai"
                && openai_model_uses_max_completion_tokens(&self.config.model)
            {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            body[field] = json!(max_tokens);
        }
        if self.config.audio_requires_data_url() {
            body["modalities"] = json!(["text"]);
        }
        apply_openai_compatible_thinking_control_with_effort(
            &mut body,
            &self.config.provider_id,
            &self.config.base_url,
            &self.config.model,
            self.config.thinking_enabled,
            self.config.reasoning_effort.as_deref(),
        );
        crate::prompt_cache::apply_omni(&self.config, &self.channel_id, &mut body);
        body
    }

    fn apply_headers(
        &self,
        mut request: reqwest::RequestBuilder,
        body: &Value,
    ) -> reqwest::RequestBuilder {
        if !self.config.api_key.trim().is_empty() {
            request = request.header("Authorization", format!("Bearer {}", self.config.api_key));
        }
        for (key, value) in &self.config.extra_headers {
            request = request.header(key.as_str(), value.as_str());
        }
        if let Some((name, value)) = crate::prompt_cache::routing_header_omni(&self.config, &self.channel_id, body)
        {
            if !self
                .config
                .extra_headers
                .keys()
                .any(|configured| configured.eq_ignore_ascii_case(name))
            {
                request = request.header(name, value);
            }
        }
        request
    }

    fn build_messages(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
    ) -> Vec<Value> {
        let user_content = match wav_bytes {
            Some(wav) => {
                let encoded = base64::engine::general_purpose::STANDARD.encode(wav);
                let data = if self.config.audio_requires_data_url() {
                    format!("data:;base64,{encoded}")
                } else {
                    encoded
                };
                let mut parts = vec![json!({
                    "type": "input_audio",
                    "input_audio": { "data": data, "format": "wav" },
                })];
                if !user_text.trim().is_empty() {
                    parts.push(json!({ "type": "text", "text": user_text }));
                }
                Value::Array(parts)
            }
            None => json!(user_text),
        };
        vec![
            json!({ "role": "system", "content": system_prompt }),
            json!({ "role": "user", "content": user_content }),
        ]
    }

    async fn send_unary(&self, url: &str, body: &Value) -> Result<String, LLMError> {
        let request_id = uuid::Uuid::new_v4();
        let request = self
            .apply_headers(
                self.client
                    .post(url)
                    .header("Content-Type", "application/json"),
                body,
            )
            .json(body);
        let mut reported = crate::usage_ledger::ReportedTokens::default();
        let result: Result<String, LLMError> = async {
            let response = self.recovery.send(request, &self.call_observer).await?;
            let status = response.status();
            let body_text = response
                .text()
                .await
                .map_err(crate::polish::llm_error_from_reqwest)?;
            let preview_end = BODY_PREVIEW_LIMIT.min(body_text.len());
            let preview = safe_str_slice(&body_text, preview_end);
            log::info!("[omni] HTTP {} body={}", status.as_u16(), preview);
            if !status.is_success() {
                return Err(LLMError::InvalidResponse {
                    status: status.as_u16(),
                    body: preview.to_string(),
                });
            }
            if self.call_observer.is_some() {
                if let Ok(value) = serde_json::from_str::<Value>(&body_text) {
                    if let Some(tokens) = crate::usage_ledger::ReportedTokens::from_response(&value)
                    {
                        reported = tokens;
                    }
                }
            }
            extract_assistant_content(&body_text)
        }
        .await;
        let outcome = if result.is_ok() {
            crate::usage_ledger::ServiceOutcome::Succeeded
        } else {
            crate::usage_ledger::ServiceOutcome::Failed
        };
        crate::polish::invoke_call_observer(&self.call_observer, request_id, reported, outcome);
        result
    }

    /// `first_token_window` bounds how long the gateway may stay silent after returning
    /// 200 + SSE headers before any frame arrives.
    ///
    /// Compatible gateways sometimes accept the request and then stall without emitting a
    /// byte (observed as `200 | 1m30s` in CPA logs). The socket stays healthy, so the
    /// client's request timeout is the only thing that would end it — at 90 s, and with the
    /// generic "timeout" message. Failing at the window with a distinct "stalled" message
    /// lets the UI distinguish a stalled stream from a connection failure.
    async fn send_streaming_with_first_token_window<F, C>(
        &self,
        url: &str,
        body: &Value,
        on_delta: &F,
        should_cancel: &C,
        first_token_window: std::time::Duration,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let request_id = uuid::Uuid::new_v4();
        let request = self
            .apply_headers(
                self.client
                    .post(url)
                    .header("Content-Type", "application/json")
                    .header("Accept", "text/event-stream"),
                body,
            )
            .json(body);
        let mut reported = crate::usage_ledger::ReportedTokens::default();
        let mut cancelled = false;
        let result: Result<String, LLMError> = async {
            let response = self.recovery.send(request, &self.call_observer).await?;
            let status = response.status();
            if !status.is_success() {
                let body_text = response
                    .text()
                    .await
                    .map_err(crate::polish::llm_error_from_reqwest)?;
                let preview_end = BODY_PREVIEW_LIMIT.min(body_text.len());
                let preview = safe_str_slice(&body_text, preview_end);
                log::error!("[omni] streaming HTTP {} body={}", status.as_u16(), preview);
                return Err(LLMError::InvalidResponse {
                    status: status.as_u16(),
                    body: preview.to_string(),
                });
            }

            let mut response = response;
            let mut events = TextEventStream::new(LlmRequestFormat::ChatCompletions).require_complete(true);
            let mut full_text = String::new();
            // Only the wait for the *first* frame is bounded: once the model has started
            // emitting, a long recording legitimately takes longer, and the request timeout is
            // the backstop.
            let mut awaiting_first_frame = true;
            let first_frame_deadline = tokio::time::Instant::now() + first_token_window;
            let mut refusal_chars = 0usize;
            let mut event_count = 0usize;
            'stream: while !events.done {
                if should_cancel() {
                    log::info!("[omni] stream cancelled by caller; breaking SSE loop");
                    cancelled = true;
                    break;
                }
                let read = response.chunk();
                tokio::pin!(read);
                let chunk_opt = loop {
                    tokio::select! {
                        result = &mut read => break result.map_err(crate::polish::llm_error_from_reqwest)?,
                        _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {
                            if should_cancel() {
                                cancelled = true;
                                break 'stream;
                            }
                            if awaiting_first_frame && tokio::time::Instant::now() >= first_frame_deadline {
                                log::warn!(
                                    "[omni] upstream accepted the request but sent no frame within {}s",
                                    first_token_window.as_secs()
                                );
                                return Err(LLMError::Network(format!(
                                    "upstream stream stalled: no data within {}s of accepting the request",
                                    first_token_window.as_secs()
                                )));
                            }
                        }
                    }
                };
                let reached_eof = match chunk_opt {
                    Some(chunk) => {
                        // Any bytes prove the upstream is alive; from here on only the request timeout
                        // applies, so a long recording is not cut short.
                        awaiting_first_frame = false;
                        events.push(&chunk)?;
                        false
                    }
                    None => {
                        events.finish_input()?;
                        true
                    }
                };
                while !events.done {
                    if should_cancel() {
                        cancelled = true;
                        break 'stream;
                    }
                    let next_event = events.next_with_observer(|value, _| {
                        event_count += 1;
                        if let Some(text) = value["choices"][0]["delta"]["refusal"].as_str() {
                            refusal_chars += text.chars().count();
                        }
                        Ok(false)
                    });
                    reported = events.reported_tokens();
                    let Some(event) = next_event? else {
                        break;
                    };
                    match event {
                        StreamEvent::Text(delta) => {
                            full_text.push_str(&delta);
                            if !events.has_abnormal_finish() {
                                on_delta(&delta);
                            }
                        }
                        StreamEvent::Done => break 'stream,
                        StreamEvent::Thinking | StreamEvent::Ignore => {}
                    }
                }
                if reached_eof {
                    break;
                }
            }
            reported = events.reported_tokens();
            if !cancelled {
                events.finish_with_text(&full_text)?;
            }
            log::info!(
                "[omni] stream done; total chars={}",
                full_text.chars().count()
            );
            if full_text.is_empty() {
                log::warn!(
                    "[omni] empty stream: events={} finish_reason={:?} refusal_chars={} saw_reasoning={}",
                    event_count,
                    events.chat_finish_reason_label(),
                    refusal_chars,
                    events.saw_reasoning()
                );
                return Err(LLMError::InvalidResponse {
                    status: 200,
                    body: "empty omni stream".to_string(),
                });
            }
            Ok(full_text)
        }
        .await;
        let outcome = if cancelled {
            crate::usage_ledger::ServiceOutcome::Cancelled
        } else if result.is_ok() {
            crate::usage_ledger::ServiceOutcome::Succeeded
        } else {
            crate::usage_ledger::ServiceOutcome::Failed
        };
        crate::polish::invoke_call_observer(&self.call_observer, request_id, reported, outcome);
        result
    }

    pub(crate) async fn complete(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
    ) -> Result<String, LLMError> {
        let messages = self.build_messages(system_prompt, user_text, wav_bytes);
        let body = self.omni_body(false, messages);
        let url = chat_completions_url(&self.config.base_url);
        log::info!(
            "[omni] POST {} provider={} model={} audio={}",
            crate::net::sanitized_url_for_logs(&url),
            self.config.provider_id,
            self.config.model,
            wav_bytes.is_some()
        );
        self.send_unary(&url, &body).await
    }

    pub(crate) async fn complete_streaming<F, C>(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        self.complete_streaming_with_window(
            system_prompt,
            user_text,
            wav_bytes,
            on_delta,
            should_cancel,
            OMNI_FIRST_TOKEN_TIMEOUT,
        )
        .await
    }

    async fn complete_streaming_with_window<F, C>(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
        on_delta: F,
        should_cancel: C,
        first_token_window: std::time::Duration,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let messages = self.build_messages(system_prompt, user_text, wav_bytes);
        let body = self.omni_body(true, messages);
        let url = chat_completions_url(&self.config.base_url);
        log::info!(
            "[omni] POST {} provider={} model={} audio={} stream=true",
            crate::net::sanitized_url_for_logs(&url),
            self.config.provider_id,
            self.config.model,
            wav_bytes.is_some()
        );
        // HTTP 200 already acknowledges the POST. Silence does not establish
        // that the upstream discarded it or did not charge for it.
        self.send_streaming_with_first_token_window(
            &url,
            &body,
            &on_delta,
            &should_cancel,
            first_token_window,
        )
        .await
    }
}

/// Multimodal provider router for native Realtime, Gemini, and OpenAI-compatible Chat Completions.
pub enum OmniProvider {
    GeminiTranscribe {
        provider: gemini_transcribe::GeminiTranscribeOmni,
        label: OmniCallLabel,
    },
    Gemini {
        provider: crate::llm_gemini::GeminiProvider,
        label: OmniCallLabel,
    },
    OpenAI(OpenAICompatibleOmni),
    OpenAIRealtime(openai_realtime::OpenAIRealtime),
}

/// The narrow lifecycle shared by streaming audio protocols. Gemini yields input
/// transcription; OpenAI Realtime yields the fully composed text after manual stop.
pub(crate) enum LiveOmniSession {
    Gemini(Arc<crate::asr::gemini_live::GeminiLiveASR>),
    OpenAI(Arc<openai_realtime::OpenAIRealtimeSession>),
}

pub(crate) enum LiveOmniError {
    Transcription(anyhow::Error),
    Composition(LLMError),
}

impl crate::ports::AudioConsumer for LiveOmniSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        match self {
            Self::Gemini(provider) => provider.consume_pcm_chunk(pcm),
            Self::OpenAI(provider) => provider.consume_pcm_chunk(pcm),
        }
    }
}

impl LiveOmniSession {
    pub(crate) async fn finish(
        &self,
        instructions: &str,
    ) -> Result<crate::asr::RawTranscript, LiveOmniError> {
        match self {
            Self::Gemini(provider) => provider
                .finish()
                .await
                .map_err(LiveOmniError::Transcription),
            Self::OpenAI(provider) => provider
                .finish(instructions)
                .await
                .map_err(LiveOmniError::Composition),
        }
    }

    pub(crate) fn cancel(&self) {
        match self {
            Self::Gemini(provider) => provider.cancel(),
            Self::OpenAI(provider) => provider.cancel(),
        }
    }
}

impl OmniProvider {
    pub fn new(config: OmniConfig) -> Self {
        Self::with_task_spawner(config, Arc::new(crate::config::TokioTaskSpawner))
    }

    pub fn with_task_spawner(
        config: OmniConfig,
        task_spawner: Arc<dyn crate::config::TaskSpawner>,
    ) -> Self {
        if crate::provider_rules::is_realtime_omni_provider(&config.provider_id) {
            Self::OpenAIRealtime(openai_realtime::OpenAIRealtime::new(config, task_spawner))
        } else if config.is_gemini() {
            let label = OmniCallLabel {
                provider: config.provider_id.clone(),
                model: config.model.clone(),
            };
            if crate::provider_rules::is_gemini_transcribe_model(&config.model) {
                return Self::GeminiTranscribe {
                    provider: gemini_transcribe::GeminiTranscribeOmni::with_task_spawner(
                        config,
                        task_spawner,
                    ),
                    label,
                };
            }
            let thinking_enabled = config
                .reasoning_effort
                .as_deref()
                .map(|effort| effort != "none")
                .unwrap_or(config.thinking_enabled);
            let mut gemini_config = crate::llm_gemini::GeminiConfig::new(
                config.api_key.clone(),
                config.model.clone(),
                config.base_url.clone(),
            )
            .with_thinking_enabled(thinking_enabled)
            .with_max_output_tokens(config.max_tokens_override);
            if let Some(temperature) = config.temperature {
                gemini_config.temperature = temperature;
            }
            Self::Gemini {
                provider: crate::llm_gemini::GeminiProvider::new(gemini_config),
                label,
            }
        } else {
            Self::OpenAI(OpenAICompatibleOmni::new(config))
        }
    }

    pub(crate) fn with_request_policy(mut self, channel_id: &str, recovery: ModelRecovery) -> Self {
        match &mut self {
            Self::OpenAI(provider) => {
                provider.channel_id = channel_id.to_owned();
                provider.recovery = recovery;
            }
            Self::Gemini { provider, .. } => provider.set_recovery(recovery),
            _ => {}
        }
        self
    }

    pub(crate) fn model_recovery(&self) -> ModelRecovery {
        match self {
            Self::OpenAI(provider) => provider.recovery.clone(),
            Self::Gemini { provider, .. } => provider.recovery.clone().unwrap_or_default(),
            _ => ModelRecovery::default(),
        }
    }

    pub fn with_transcription_hints(mut self, languages: &[String], hotwords: &[String]) -> Self {
        if let Self::GeminiTranscribe { provider, .. } = &mut self {
            provider.set_hints(languages, hotwords);
        }
        self
    }

    pub fn is_transcription_only(&self) -> bool {
        matches!(self, Self::GeminiTranscribe { .. })
    }

    pub(crate) fn is_realtime(&self) -> bool {
        matches!(self, Self::OpenAIRealtime(_))
    }

    pub(crate) async fn validate_connection(&self) -> Result<(), LLMError> {
        match self {
            Self::OpenAIRealtime(provider) => provider.validate_connection().await,
            _ => Err(LLMError::ParseError(
                "Session validation is only available for OpenAI Realtime".into(),
            )),
        }
    }

    /// Open a live audio session. Composition models receive the existing frozen
    /// prompt; dedicated transcription keeps its structured-hint-only contract.
    pub(crate) async fn start_live_transcription(
        &self,
        system_prompt: &str,
        partials: std::sync::Arc<dyn crate::ports::TextStreamSink>,
    ) -> Result<Option<std::sync::Arc<LiveOmniSession>>, LLMError> {
        match self {
            Self::GeminiTranscribe { provider, .. } => provider
                .start_live(partials)
                .await
                .map(|session| session.map(|session| Arc::new(LiveOmniSession::Gemini(session)))),
            Self::OpenAIRealtime(provider) => provider
                .connect(system_prompt, partials)
                .await
                .map(|session| Some(Arc::new(LiveOmniSession::OpenAI(session)))),
            _ => Ok(None),
        }
    }

    pub fn call_label(&self) -> OmniCallLabel {
        match self {
            Self::Gemini { label, .. } | Self::GeminiTranscribe { label, .. } => label.clone(),
            Self::OpenAI(provider) => OmniCallLabel {
                provider: provider.config.provider_id.clone(),
                model: provider.config.model.clone(),
            },
            Self::OpenAIRealtime(provider) => provider.label(),
        }
    }

    pub(crate) fn set_call_observer(&mut self, observer: crate::polish::LlmCallObserver) {
        match self {
            Self::OpenAI(provider) => provider.set_call_observer(observer),
            Self::Gemini { provider, .. } => provider.set_call_observer(observer),
            Self::OpenAIRealtime(provider) => provider.set_call_observer(observer),
            Self::GeminiTranscribe { .. } => {}
        }
    }

    pub(crate) fn usage_metadata(&self) -> (String, String) {
        match self {
            Self::OpenAI(provider) => provider.usage_metadata(),
            Self::Gemini { provider, .. } => provider.usage_metadata(),
            Self::OpenAIRealtime(provider) => provider.usage_metadata(),
            Self::GeminiTranscribe { .. } => ("gemini".into(), "gemini_live".into()),
        }
    }

    /// Runs one-shot multimodal completion from system prompt, user text, and optional audio.
    pub async fn complete(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
    ) -> Result<String, LLMError> {
        match self {
            Self::GeminiTranscribe { provider, .. } => {
                provider.complete(user_text, wav_bytes).await
            }
            Self::Gemini { provider, .. } => {
                provider
                    .complete_omni(system_prompt, user_text, wav_bytes)
                    .await
            }
            Self::OpenAI(provider) => provider.complete(system_prompt, user_text, wav_bytes).await,
            Self::OpenAIRealtime(provider) => {
                provider
                    .complete_streaming(system_prompt, user_text, wav_bytes, |_| {}, || false)
                    .await
            }
        }
    }

    /// Streams multimodal completion via on_delta (one-shot fallback on Gemini).
    pub async fn complete_streaming<F, C>(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        match self {
            Self::GeminiTranscribe { provider, .. } => {
                provider
                    .complete_streaming(user_text, wav_bytes, on_delta, should_cancel)
                    .await
            }
            Self::Gemini { provider, .. } => {
                let text = provider
                    .complete_omni(system_prompt, user_text, wav_bytes)
                    .await?;
                on_delta(&text);
                Ok(text)
            }
            Self::OpenAI(provider) => {
                provider
                    .complete_streaming(
                        system_prompt,
                        user_text,
                        wav_bytes,
                        on_delta,
                        should_cancel,
                    )
                    .await
            }
            Self::OpenAIRealtime(provider) => {
                provider
                    .complete_streaming(
                        system_prompt,
                        user_text,
                        wav_bytes,
                        on_delta,
                        should_cancel,
                    )
                    .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> OmniConfig {
        OmniConfig {
            provider_id: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-test".into(),
            model: "gpt-4o-audio-preview".into(),
            extra_headers: HashMap::new(),
            temperature: Some(0.3),
            thinking_enabled: false,
            max_tokens_override: None,
            reasoning_effort: None,
            realtime_options: Default::default(),
        }
    }

    async fn open_sse(
        payload: &str,
    ) -> (
        OpenAICompatibleOmni,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let payload = payload.to_string();
        let (release, released) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = stream.read(&mut buffer).await.unwrap();
                assert_ne!(read, 0, "request ended before body");
                request.extend_from_slice(&buffer[..read]);
                if let Some(index) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&request[..index]).to_ascii_lowercase();
                    let length: usize = header
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    if request.len() >= index + 4 + length {
                        break;
                    }
                }
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").await.unwrap();
            let chunk = format!("{:x}\r\n{}\r\n", payload.len(), payload);
            stream.write_all(chunk.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            let _ = released.await;
        });
        let mut cfg = config();
        cfg.base_url = format!("http://{address}/v1");
        let provider = OpenAICompatibleOmni {
            config: cfg,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            channel_id: String::new(),
            recovery: ModelRecovery::default(),
            call_observer: None,
        };
        (provider, release, server)
    }

    async fn close_sse(payload: &str) -> (OpenAICompatibleOmni, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let payload = payload.to_string();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = stream.read(&mut buffer).await.unwrap();
                assert_ne!(read, 0, "request ended before body");
                request.extend_from_slice(&buffer[..read]);
                if let Some(index) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&request[..index]).to_ascii_lowercase();
                    let length: usize = header
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    if request.len() >= index + 4 + length {
                        break;
                    }
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                      Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            if !payload.is_empty() {
                let chunk = format!("{:x}\r\n{}\r\n", payload.len(), payload);
                stream.write_all(chunk.as_bytes()).await.unwrap();
            }
            stream.write_all(b"0\r\n\r\n").await.unwrap();
            stream.flush().await.unwrap();
        });
        let mut cfg = config();
        cfg.base_url = format!("http://{address}/v1");
        let provider = OpenAICompatibleOmni {
            config: cfg,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            channel_id: String::new(),
            recovery: ModelRecovery::default(),
            call_observer: None,
        };
        (provider, server)
    }

    #[tokio::test]
    async fn stream_done_finishes_without_waiting_for_http_eof() {
        let (provider, release, server) = open_sse(
            "data: {\"choices\":[{\"delta\":{\"content\":\"完整结果\"},\"finish_reason\":\"stop\"}]}\r\n\r\ndata: [DONE]\r\n\r\n"
        ).await;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            provider.complete_streaming("system", "", Some(&[0u8; 8]), |_| {}, || false),
        )
        .await;
        let _ = release.send(());
        server.await.unwrap();
        assert_eq!(
            result.expect("[DONE] must finish before EOF").unwrap(),
            "完整结果"
        );
    }

    #[tokio::test]
    async fn empty_done_fails_promptly_instead_of_waiting_for_eof() {
        let (provider, release, server) = open_sse(
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        )
        .await;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            provider.complete_streaming("system", "", None, |_| {}, || false),
        )
        .await;
        let _ = release.send(());
        server.await.unwrap();
        assert!(matches!(
            result.expect("empty completion must terminate"),
            Err(LLMError::InvalidResponse { status: 200, .. })
        ));
    }

    #[tokio::test]
    async fn streaming_reasoning_only_and_finish_reason_map_to_actionable_errors() {
        let reasoning_error = format!(
            "parse error: {}",
            crate::llm_protocol::LLM_REASONING_NO_TEXT_ERROR
        );
        for (payload, expected_error) in [
            (
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n",
                reasoning_error.as_str(),
            ),
            (
                "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"secret\"}]}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                reasoning_error.as_str(),
            ),
            (
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens_details\":{\"reasoning_tokens\":20}}}\n\ndata: [DONE]\n\n",
                reasoning_error.as_str(),
            ),
            (
                "data: {\"choices\":[{\"delta\":{\"content\":\"<think>secret</think>\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                reasoning_error.as_str(),
            ),
            (
                "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n",
                "parse error: llmResponseIncomplete",
            ),
            (
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"content_filter\"}]}\n\ndata: [DONE]\n\n",
                "parse error: llmContentFiltered",
            ),
        ] {
            let (provider, release, server) = open_sse(payload).await;
            let seen = std::sync::Mutex::new(String::new());
            let error = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                provider.complete_streaming(
                    "system",
                    "",
                    None,
                    |delta| seen.lock().unwrap().push_str(delta),
                    || false,
                ),
            )
            .await
            .expect("stream must terminate")
            .unwrap_err();
            let _ = release.send(());
            server.await.unwrap();
            assert_eq!(error.to_string(), expected_error, "{payload}");
            if expected_error == reasoning_error {
                assert!(
                    !seen.lock().unwrap().contains("secret") || payload.contains("<think>"),
                    "reasoning fields must never be emitted to on_delta"
                );
            }
        }
    }

    #[tokio::test]
    async fn streaming_handles_same_frame_length_eof_completion_and_truncation() {
        let reasoning_error = format!(
            "parse error: {}",
            crate::llm_protocol::LLM_REASONING_NO_TEXT_ERROR
        );
        let cases: [(&str, Result<&str, &str>, &str); 7] = [
            (
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"length\"}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"completion_tokens_details\":{\"reasoning_tokens\":20}}}\n\n",
                    "data: [DONE]\n\n"
                ),
                Err("parse error: llmResponseIncomplete"),
                "",
            ),
            (
                concat!(
                    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"completion_tokens_details\":{\"reasoning_tokens\":20}}}"
                ),
                Err(reasoning_error.as_str()),
                "",
            ),
            (
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"完整\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"结果\"},\"finish_reason\":\"stop\"}]}"
                ),
                Ok("完整结果"),
                "完整结果",
            ),
            (
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"无尾空行\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]"
                ),
                Ok("无尾空行"),
                "无尾空行",
            ),
            (
                "data: {\"choices\":[{\"delta\":{\"content\":\"中途断开\"}}]}\n\n",
                Err("parse error: llmResponseIncomplete"),
                "中途断开",
            ),
            (
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"完整\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1"
                ),
                Err("parse error: llmResponseIncomplete"),
                "完整",
            ),
            (
                "data: {\"choices\":[{\"delta\":{\"content\":\"截断尾帧\"},\"finish_reason\":\"length\"}]}",
                Err("parse error: llmResponseIncomplete"),
                "",
            ),
        ];

        for (payload, expected, expected_deltas) in cases {
            let (provider, server) = close_sse(payload).await;
            let seen = std::sync::Mutex::new(String::new());
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                provider.complete_streaming(
                    "system",
                    "",
                    None,
                    |delta| seen.lock().unwrap().push_str(delta),
                    || false,
                ),
            )
            .await
            .expect("stream must terminate");
            server.await.unwrap();

            match expected {
                Ok(expected_text) => assert_eq!(result.unwrap(), expected_text, "{payload}"),
                Err(expected_err) => {
                    assert_eq!(result.unwrap_err().to_string(), expected_err, "{payload}")
                }
            }
            assert_eq!(*seen.lock().unwrap(), expected_deltas, "{payload}");
        }
    }

    /// A gateway can accept the request, return 200 + SSE headers, then stall without ever
    /// emitting a frame — CPA shows exactly that (`200 | 1m30s`). The connection stays
    /// healthy, so the client's 90 s request timeout fires and the user sees
    /// "Omni provider failed: timeout". Wait only a short window for the first token and
    /// fail with a distinct message, so the UI can tell a stalled upstream apart from a slow
    /// long recording.
    #[tokio::test]
    async fn silent_stream_fails_after_the_first_token_window() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let mut request = Vec::new();
            loop {
                let read = stream.read(&mut buffer).await.unwrap();
                assert_ne!(read, 0, "request ended before body");
                request.extend_from_slice(&buffer[..read]);
                if let Some(index) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&request[..index]).to_ascii_lowercase();
                    let length: usize = header
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    if request.len() >= index + 4 + length {
                        break;
                    }
                }
            }
            // Headers say "streaming"; no frame ever follows.
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                      Transfer-Encoding: chunked\r\n\r\n",
                )
                .await
                .unwrap();
            stream.flush().await.unwrap();
            // Hold the socket open so this is a stall, not a disconnect.
            std::future::pending::<()>().await;
        });
        let mut cfg = config();
        cfg.base_url = format!("http://{address}/v1");
        let url = chat_completions_url(&cfg.base_url);
        let provider = OpenAICompatibleOmni {
            config: cfg,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            channel_id: String::new(),
            recovery: ModelRecovery::default(),
            call_observer: None,
        };

        let messages = provider.build_messages("system", "", Some(&[0u8; 8]));
        let body = provider.omni_body(true, messages);
        let started = std::time::Instant::now();
        let error = provider
            .send_streaming_with_first_token_window(
                &url,
                &body,
                &|_| {},
                &|| false,
                std::time::Duration::from_millis(300),
            )
            .await
            .expect_err("a stream that never starts must not hang");
        assert!(
            matches!(error, LLMError::Network(ref message) if message.contains("stalled")),
            "expected a stalled-upstream error, got {error:?}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "must give up shortly after the window, not wait for the 90 s request timeout"
        );
        server.abort();
    }

    #[tokio::test]
    async fn a_stalled_stream_is_not_replayed_until_explicitly_requested() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let attempts = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&attempts);
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                counter.fetch_add(1, Ordering::AcqRel);
                let mut buffer = [0u8; 4096];
                let mut request = Vec::new();
                loop {
                    let read = stream.read(&mut buffer).await.unwrap();
                    assert_ne!(read, 0, "request ended before body");
                    request.extend_from_slice(&buffer[..read]);
                    if let Some(index) =
                        request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                    {
                        let header = String::from_utf8_lossy(&request[..index]).to_ascii_lowercase();
                        let length: usize = header
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .unwrap()
                            .trim()
                            .parse()
                            .unwrap();
                        if request.len() >= index + 4 + length {
                            break;
                        }
                    }
                }
                let second = counter.load(Ordering::Acquire) == 2;
                if second {
                    let payload =
                        "data: {\"choices\":[{\"delta\":{\"content\":\"重试成功\"},\"finish_reason\":\"stop\"}]}\r\n\r\ndata: [DONE]\r\n\r\n";
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                              Transfer-Encoding: chunked\r\n\r\n",
                        )
                        .await
                        .unwrap();
                    let chunk = format!("{:x}\r\n{}\r\n", payload.len(), payload);
                    stream.write_all(chunk.as_bytes()).await.unwrap();
                    stream.flush().await.unwrap();
                    return;
                }
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\n\r\n",
                    )
                    .await
                    .unwrap();
                stream.flush().await.unwrap();
                // Wedge this connection; drop it when the client gives up.
                let _ = stream.read(&mut [0u8; 1]).await;
            }
        });
        let mut cfg = config();
        cfg.base_url = format!("http://{address}/v1");
        let provider = OpenAICompatibleOmni {
            config: cfg,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            channel_id: String::new(),
            recovery: ModelRecovery::default(),
            call_observer: None,
        };

        let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let first = provider
                .complete_streaming_with_window(
                    "system",
                    "",
                    Some(&[0u8; 8]),
                    |_| panic!("unexpected text"),
                    || false,
                    std::time::Duration::from_millis(200),
                )
                .await;
            assert!(
                matches!(first, Err(LLMError::Network(ref message)) if message.contains("stalled")),
                "first attempt must be reported as stalled"
            );
            assert_eq!(attempts.load(Ordering::Acquire), 1);
            provider
                .complete_streaming("system", "", Some(&[0u8; 8]), |_| {}, || false)
                .await
        })
        .await
        .expect("retry must complete");
        assert_eq!(result.expect("second attempt succeeds"), "重试成功");
        assert_eq!(
            attempts.load(Ordering::Acquire),
            2,
            "one request per explicit action"
        );
        server.abort();
    }

    #[tokio::test]
    async fn cancel_interrupts_a_silent_stream_body_read() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        let (provider, release, server) =
            open_sse("data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n").await;
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let (seen, mut received) = tokio::sync::mpsc::unbounded_channel();
        let cancel = async move {
            received.recv().await.expect("first delta");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            flag.store(true, Ordering::Release);
        };
        let request = provider.complete_streaming(
            "system",
            "",
            None,
            |_| {
                let _ = seen.send(());
            },
            || cancelled.load(Ordering::Acquire),
        );
        let (result, ()) = tokio::join!(
            tokio::time::timeout(std::time::Duration::from_secs(2), request),
            cancel
        );
        let _ = release.send(());
        server.await.unwrap();
        assert_eq!(
            result
                .expect("cancellation must wake a stalled read")
                .unwrap(),
            "partial"
        );
    }

    #[test]
    fn dedicated_transcription_does_not_change_general_gemini_or_openai_routing() {
        let mut gemini = config();
        gemini.provider_id = "gemini".into();
        gemini.model = "gemini-2.5-flash".into();
        assert!(matches!(
            OmniProvider::new(gemini.clone()),
            OmniProvider::Gemini { .. }
        ));
        gemini.model = format!(" {} ", crate::asr::gemini::DEFAULT_MODEL);
        assert!(OmniProvider::new(gemini).is_transcription_only());
        let mut compatible = config();
        compatible.model = crate::asr::gemini::DEFAULT_MODEL.into();
        assert!(matches!(
            OmniProvider::new(compatible),
            OmniProvider::OpenAI(_)
        ));
    }

    #[test]
    fn build_messages_embeds_wav_as_input_audio_part() {
        let provider = OpenAICompatibleOmni::new(config());
        let messages = provider.build_messages("system-prompt", "", Some(&[1u8, 2, 3, 4]));
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["content"], "system-prompt");
        assert_eq!(messages[1]["role"], "user");
        let parts = messages[1]["content"].as_array().expect("audio parts");
        assert_eq!(parts[0]["type"], "input_audio");
        assert_eq!(parts[0]["input_audio"]["format"], "wav");
        let data = parts[0]["input_audio"]["data"]
            .as_str()
            .expect("base64 data");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("valid base64");
        assert_eq!(decoded, vec![1u8, 2, 3, 4]);
        assert_eq!(parts.len(), 1);
    }

    #[test]
    fn build_messages_text_only_when_no_audio() {
        let provider = OpenAICompatibleOmni::new(config());
        let messages = provider.build_messages("system", "你好", None);
        assert_eq!(messages[1]["content"], "你好");
    }

    #[test]
    fn build_messages_appends_text_part_alongside_audio() {
        let provider = OpenAICompatibleOmni::new(config());
        let messages = provider.build_messages("system", "翻译成中文", Some(&[0u8; 8]));
        let parts = messages[1]["content"].as_array().expect("audio parts");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1]["type"], "text");
        assert_eq!(parts[1]["text"], "翻译成中文");
    }

    #[test]
    fn build_messages_wraps_audio_as_data_url_for_dashscope() {
        let mut dashscope = config();
        dashscope.base_url = "https://dashscope.aliyuncs.com/compatible-mode/v1".into();
        let provider = OpenAICompatibleOmni::new(dashscope);
        let messages = provider.build_messages("system-prompt", "", Some(&[1u8, 2, 3, 4]));
        let parts = messages[1]["content"].as_array().expect("audio parts");
        let data = parts[0]["input_audio"]["data"]
            .as_str()
            .expect("audio data");
        let payload = data
            .strip_prefix("data:;base64,")
            .expect("official DashScope Omni data-url prefix");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .expect("valid base64");
        assert_eq!(decoded, vec![1u8, 2, 3, 4]);
    }

    #[test]
    fn build_messages_wraps_audio_as_data_url_for_bailian_dedicated_endpoint() {
        let mut maas = config();
        maas.base_url =
            "https://llm-example.cn-beijing.maas.aliyuncs.com/compatible-mode/v1".into();
        let provider = OpenAICompatibleOmni::new(maas);
        let messages = provider.build_messages("system-prompt", "", Some(&[1u8, 2, 3, 4]));
        let parts = messages[1]["content"].as_array().expect("audio parts");
        assert!(parts[0]["input_audio"]["data"]
            .as_str()
            .expect("audio data")
            .starts_with("data:;base64,"));
    }

    #[test]
    fn omni_audio_data_url_matches_dashscope_hosts_only() {
        assert!(!config().audio_requires_data_url());
        let mut dashscope = config();
        dashscope.base_url = "https://dashscope.aliyuncs.com/compatible-mode/v1".into();
        assert!(dashscope.audio_requires_data_url());
        let mut maas = config();
        maas.base_url = "https://LLM-EXAMPLE.cn-beijing.maas.aliyuncs.com/v1".into();
        assert!(maas.audio_requires_data_url());
        let mut path_only = config();
        path_only.base_url = "https://example.com/proxy/dashscope/v1".into();
        assert!(!path_only.audio_requires_data_url());
        let mut empty = config();
        empty.base_url = String::new();
        assert!(!empty.audio_requires_data_url());
    }

    #[test]
    fn omni_audio_data_url_ignores_non_host_url_components() {
        for base_url in [
            "https://dashscope@api.example.com/v1",
            "https://user:aliyuncs@api.example.com/v1",
            "https://api.example.com?provider=dashscope",
            "https://api.example.com#aliyuncs",
        ] {
            let mut other = config();
            other.base_url = base_url.into();
            assert!(!other.audio_requires_data_url(), "{base_url}");
            let provider = OpenAICompatibleOmni::new(other);
            let messages = provider.build_messages("system", "", Some(&[1u8, 2, 3, 4]));
            assert_eq!(messages[1]["content"][0]["input_audio"]["data"], "AQIDBA==");
        }
    }

    #[test]
    fn omni_body_has_stream_model_and_temperature() {
        let provider = OpenAICompatibleOmni::new(config());
        let body = provider.omni_body(true, vec![json!({"role": "user", "content": "x"})]);
        assert_eq!(body["stream"], true);
        assert_eq!(body["model"], "gpt-4o-audio-preview");
        assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
        assert!(body.get("modalities").is_none());
    }

    #[test]
    fn omni_body_applies_strategy_request_overrides() {
        let mut omni = config();
        omni.model = "gpt-5-mini".into();
        omni.max_tokens_override = Some(321);
        omni.reasoning_effort = Some("high".into());
        let provider = OpenAICompatibleOmni::new(omni);
        let body = provider.omni_body(false, vec![json!({"role": "user", "content": "x"})]);

        assert_eq!(body["max_completion_tokens"], 321);
        assert_eq!(body["reasoning_effort"], "high");
        assert!(body.get("max_tokens").is_none());
    }

    #[test]
    fn omni_body_sets_text_modalities_for_dashscope() {
        let mut dashscope = config();
        dashscope.base_url = "https://dashscope.aliyuncs.com/compatible-mode/v1".into();
        let provider = OpenAICompatibleOmni::new(dashscope);
        let body = provider.omni_body(true, vec![json!({"role": "user", "content": "x"})]);
        assert_eq!(body["modalities"], json!(["text"]));
    }

    #[test]
    fn omni_body_omits_temperature_for_openai_gpt6_api_ids() {
        for model in ["gpt-6-astra", "gpt-6-sol", "gpt-6-luna"] {
            let mut omni = config();
            omni.model = model.into();
            let provider = OpenAICompatibleOmni::new(omni);
            let body = provider.omni_body(false, vec![json!({"role": "user", "content": "x"})]);

            assert!(
                body.get("temperature").is_none(),
                "{model} must not receive temperature (issue #1101)"
            );
        }
    }

    #[test]
    fn omni_body_maps_reasoning_effort_for_openai_model_effort_tiers() {
        for (model, disabled_expected) in [
            ("gpt-5.6-sol", "none"),
            ("gpt-6-luna", "none"),
            ("gpt-6-astra", "low"),
            ("gpt-6.1-sol", "low"),
        ] {
            for (thinking_enabled, expected) in [(false, disabled_expected), (true, "medium")] {
                let mut omni = config();
                omni.model = model.into();
                omni.thinking_enabled = thinking_enabled;
                let provider = OpenAICompatibleOmni::new(omni);
                let body = provider.omni_body(false, vec![json!({"role": "user", "content": "x"})]);

                assert_eq!(body["reasoning_effort"], expected, "{model}");
            }
        }
    }

    #[test]
    fn omni_gemini_routing_uses_provider_id_or_base_url() {
        assert!(!config().is_gemini());
        let mut gemini = config();
        gemini.provider_id = "gemini".into();
        assert!(gemini.is_gemini());
        let mut via_url = config();
        via_url.base_url = "https://generativelanguage.googleapis.com/v1beta".into();
        assert!(via_url.is_gemini());
    }

    #[tokio::test]
    async fn omni_streaming_reports_cached_usage_and_sets_cache_options() {
        use parking_lot::Mutex;
        use crate::usage_ledger::{CacheInputAccounting, ReportedTokens, ServiceOutcome};

        let mut body_provider = OpenAICompatibleOmni::new(config());
        let messages = body_provider.build_messages("static omni rules", "user", None);
        let without_observer = body_provider.omni_body(true, messages.clone());
        assert!(without_observer.get("stream_options").is_none());
        assert!(without_observer.get("prompt_cache_key").is_some());

        body_provider.set_call_observer(Arc::new(|_, _, _| {}));
        let with_observer = body_provider.omni_body(true, messages);
        assert_eq!(with_observer["stream_options"]["include_usage"], true);

        let payload = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":18,\"prompt_tokens_details\":{\"cached_tokens\":80}}}\r\n\r\n",
            "data: [DONE]\r\n\r\n"
        );
        let (mut provider, server) = close_sse(payload).await;
        let observed: Arc<Mutex<Vec<(ReportedTokens, ServiceOutcome)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&observed);
        provider.set_call_observer(Arc::new(move |_, tokens, outcome| {
            sink.lock().push((tokens, outcome));
        }));
        let text = provider
            .complete_streaming("system", "hello", None, |_| {}, || false)
            .await
            .unwrap();
        assert_eq!(text, "你好");
        server.await.unwrap();
        let records = observed.lock();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].1, ServiceOutcome::Succeeded);
        assert_eq!(
            records[0].0,
            ReportedTokens {
                input_accounting: Some(CacheInputAccounting::Inclusive),
                input: Some(120),
                output: Some(18),
                cached_input: Some(80),
                cache_write_input: None,
                reasoning: None,
            }
        );
    }
}
