#![allow(clippy::too_many_arguments)]

//! Native Google Gemini generateContent / streamGenerateContent client.

use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

use crate::polish::{
    clean_polish_output, compose_qa_system_prompt, compose_translate_prompts,
    llm_error_from_reqwest, safe_str_slice, LLMError,
};
use crate::shared_types::{ChineseScriptPreference, OutputLanguagePreference, QaChatMessage};
use crate::types::PolishMode;

const DEFAULT_TEMPERATURE: f32 = 0.3;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 30;
const BODY_PREVIEW_LIMIT: usize = 200;

#[derive(Clone, Debug)]
pub struct GeminiConfig {
    pub api_key: String,
    pub model: String,
    /// e.g. `https://generativelanguage.googleapis.com/v1beta`. A trailing
    /// `/` is allowed; the backend appends `{base_url}/models/{model}:generateContent`.
    pub base_url: String,
    pub temperature: f32,
    pub request_timeout_secs: u64,
    /// Whether native thinking is enabled (false sends `thinkingBudget = 0`).
    pub thinking_enabled: bool,
    /// Optional per-request output token cap selected by the polish strategy.
    pub max_output_tokens: Option<u32>,
    /// Optional channel-configured extra HTTP headers.
    pub extra_headers: Vec<(String, String)>,
}

impl GeminiConfig {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        Self {
            api_key: api_key.into(),
            model: model.into(),
            base_url: base_url.into(),
            temperature: DEFAULT_TEMPERATURE,
            request_timeout_secs: DEFAULT_REQUEST_TIMEOUT_SECS,
            thinking_enabled: false,
            max_output_tokens: None,
            extra_headers: Vec::new(),
        }
    }

    pub fn with_thinking_enabled(mut self, enabled: bool) -> Self {
        self.thinking_enabled = enabled;
        self
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    pub fn with_max_output_tokens(mut self, max_tokens: Option<u32>) -> Self {
        self.max_output_tokens = max_tokens;
        self
    }

    pub fn with_extra_headers(
        mut self,
        extra_headers: impl IntoIterator<Item = (String, String)>,
    ) -> Self {
        self.extra_headers = extra_headers.into_iter().collect();
        self
    }
}

pub struct GeminiProvider {
    config: GeminiConfig,
    client: reqwest::Client,
    call_observer: Option<crate::polish::LlmCallObserver>,
}

impl GeminiProvider {
    pub fn new(config: GeminiConfig) -> Self {
        let timeout = config.request_timeout_secs;
        let no_proxy =
            crate::net::should_bypass_proxy(&config.base_url, crate::net::use_system_proxy());
        let client = crate::net::cached_client(
            (crate::net::ClientPolicy::Gemini(timeout), no_proxy),
            || {
                let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(timeout));
                if no_proxy {
                    builder = builder.no_proxy();
                }
                builder.build().unwrap_or_else(|_| reqwest::Client::new())
            },
        );
        Self {
            config,
            client,
            call_observer: None,
        }
    }

    pub(crate) fn set_call_observer(&mut self, observer: crate::polish::LlmCallObserver) {
        self.call_observer = Some(observer);
    }

    pub(crate) fn usage_metadata(&self) -> (String, String) {
        (
            crate::prompt_cache::service_id(&self.config.base_url).into(),
            "gemini_generate_content".into(),
        )
    }

    pub async fn polish(
        &self,
        raw_text: &str,
        _mode: PolishMode,
        hotwords: &[String],
        style_system_prompt: &str,
        working_languages: &[String],
        chinese_script_preference: ChineseScriptPreference,
        output_language_preference: OutputLanguagePreference,
        front_app: Option<&str>,
        cursor_context: Option<&str>,
        prior_turns: &[(String, String)],
        edit_plan_input: bool,
    ) -> Result<String, LLMError> {
        crate::polish::history_guard::direct(
            raw_text,
            hotwords,
            style_system_prompt,
            working_languages,
            chinese_script_preference,
            output_language_preference,
            front_app,
            cursor_context,
            prior_turns,
            edit_plan_input,
            &|_| {},
            || false,
            |prompt, _| self.complete_compiled(prompt.system, prompt.user),
        )
        .await
    }

    pub(crate) async fn complete_compiled(
        &self,
        system_prompt: String,
        user_prompt: String,
    ) -> Result<String, LLMError> {
        let contents = vec![user_content(&user_prompt)];
        let body = self.build_generate_body(&system_prompt, contents);
        let url = generate_content_url(&self.config.base_url, &self.config.model);

        log::info!(
            "[llm] POST {} provider=gemini model={}",
            crate::net::sanitized_url_for_logs(&url),
            self.config.model,
        );

        self.complete_unary(&url, &body).await
    }

    async fn complete_unary(&self, url: &str, body: &Value) -> Result<String, LLMError> {
        let request_id = uuid::Uuid::new_v4();
        let mut reported = crate::usage_ledger::ReportedTokens::default();
        let result: Result<String, LLMError> = async {
            let body_text = self.send_unary(url, body).await?;
            if self.call_observer.is_some() {
                if let Ok(value) = serde_json::from_str::<Value>(&body_text) {
                    if let Some(tokens) = crate::usage_ledger::ReportedTokens::from_response(&value)
                    {
                        reported = tokens;
                    }
                }
            }
            let raw = extract_assistant_content(&body_text)?;
            Ok(clean_polish_output(&raw))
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

    pub async fn translate_to(
        &self,
        raw_text: &str,
        target_language: &str,
        working_languages: &[String],
        chinese_script_preference: ChineseScriptPreference,
        _output_language_preference: OutputLanguagePreference,
        front_app: Option<&str>,
    ) -> Result<String, LLMError> {
        let (system_prompt, user_prompt) = compose_translate_prompts(
            raw_text,
            target_language,
            working_languages,
            chinese_script_preference,
            front_app,
        );

        let contents = vec![user_content(&user_prompt)];
        let body = self.build_generate_body(&system_prompt, contents);
        let url = generate_content_url(&self.config.base_url, &self.config.model);

        log::info!(
            "[llm] POST {} provider=gemini model={} translate=true",
            crate::net::sanitized_url_for_logs(&url),
            self.config.model
        );

        self.complete_unary(&url, &body).await
    }

    pub(crate) async fn selection_streaming<F, C>(
        &self,
        system: String,
        user: String,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let body = self.build_generate_body(&system, vec![user_content(&user)]);
        let url = stream_generate_content_url(&self.config.base_url, &self.config.model);
        self.send_streaming(&url, &body, on_delta, should_cancel)
            .await
    }

    pub async fn polish_streaming<F, C>(
        &self,
        raw_text: &str,
        _mode: PolishMode,
        hotwords: &[String],
        style_system_prompt: &str,
        working_languages: &[String],
        chinese_script_preference: ChineseScriptPreference,
        output_language_preference: OutputLanguagePreference,
        front_app: Option<&str>,
        cursor_context: Option<&str>,
        prior_turns: &[(String, String)],
        edit_plan_input: bool,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        crate::polish::history_guard::direct(
            raw_text,
            hotwords,
            style_system_prompt,
            working_languages,
            chinese_script_preference,
            output_language_preference,
            front_app,
            cursor_context,
            prior_turns,
            edit_plan_input,
            &on_delta,
            &should_cancel,
            |prompt, publish| {
                self.selection_streaming(prompt.system, prompt.user, publish, &should_cancel)
            },
        )
        .await
    }

    pub async fn translate_to_streaming<F, C>(
        &self,
        raw_text: &str,
        target_language: &str,
        working_languages: &[String],
        chinese_script_preference: ChineseScriptPreference,
        _output_language_preference: OutputLanguagePreference,
        front_app: Option<&str>,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let (system_prompt, user_prompt) = compose_translate_prompts(
            raw_text,
            target_language,
            working_languages,
            chinese_script_preference,
            front_app,
        );
        let body = self.build_generate_body(&system_prompt, vec![user_content(&user_prompt)]);
        let url = stream_generate_content_url(&self.config.base_url, &self.config.model);
        self.send_streaming(&url, &body, on_delta, should_cancel)
            .await
    }

    /// Gemini Omni call with optional WAV audio in an `inlineData` part.
    pub(crate) async fn complete_omni(
        &self,
        system_prompt: &str,
        user_text: &str,
        wav_bytes: Option<&[u8]>,
    ) -> Result<String, LLMError> {
        let contents = omni_gemini_contents(user_text, wav_bytes);
        let body = self.build_generate_body(system_prompt, contents);
        let url = generate_content_url(&self.config.base_url, &self.config.model);

        log::info!(
            "[omni] POST {} provider=gemini model={} audio={}",
            crate::net::sanitized_url_for_logs(&url),
            self.config.model,
            wav_bytes.is_some()
        );

        self.complete_unary(&url, &body).await
    }

    /// Stream SSE answers for selection voice QA via `:streamGenerateContent?alt=sse`.
    pub async fn answer_chat_streaming<F, C>(
        &self,
        messages: &[QaChatMessage],
        working_languages: &[String],
        chinese_script_preference: ChineseScriptPreference,
        output_language_preference: OutputLanguagePreference,
        front_app: Option<&str>,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let mut system_prompt = compose_qa_system_prompt(
            working_languages,
            chinese_script_preference,
            output_language_preference,
            front_app,
        );

        for message in messages.iter().filter(|message| message.role == "system") {
            system_prompt.push_str("\n\n");
            system_prompt.push_str(&message.content);
        }
        let history: Vec<_> = messages
            .iter()
            .filter(|message| message.role != "system")
            .cloned()
            .collect();
        let contents = qa_messages_to_contents(&history);
        let body = self.build_generate_body(&system_prompt, contents);
        let url = stream_generate_content_url(&self.config.base_url, &self.config.model);

        log::info!(
            "[llm] POST {} provider=gemini model={} chat_turns={} stream=true",
            crate::net::sanitized_url_for_logs(&url),
            self.config.model,
            messages.len()
        );

        self.send_streaming(&url, &body, on_delta, should_cancel)
            .await
    }

    /// `generationConfig` injection: temperature + channel-level thinkingConfig.
    fn build_generate_body(&self, system_prompt: &str, contents: Vec<Value>) -> Value {
        let mut generation_config = json!({ "temperature": self.config.temperature });
        if let Some(max_tokens) = self.config.max_output_tokens {
            generation_config["maxOutputTokens"] = json!(max_tokens);
        }
        if !self.config.thinking_enabled {
            generation_config["thinkingConfig"] = disabled_thinking_config();
        }
        json!({
            "systemInstruction": system_instruction(system_prompt),
            "contents": contents,
            "generationConfig": generation_config,
        })
    }

    pub(crate) fn ask_config(&self) -> &GeminiConfig {
        &self.config
    }

    pub(crate) fn ask_request(&self, body: &Value) -> reqwest::RequestBuilder {
        let url = stream_generate_content_url(&self.config.base_url, &self.config.model);
        self.build_request(&crate::net::credential_http_for_url(&url), &url, body, true)
    }

    fn build_request(
        &self,
        client: &reqwest::Client,
        url: &str,
        body: &Value,
        sse: bool,
    ) -> reqwest::RequestBuilder {
        let mut request = client.post(url).header("Content-Type", "application/json");
        if sse {
            request = request.header("Accept", "text/event-stream");
        }
        if !self.config.api_key.trim().is_empty() {
            request = request.header("x-goog-api-key", self.config.api_key.as_str());
        }
        for (name, value) in &self.config.extra_headers {
            request = request.header(name.as_str(), value.as_str());
        }
        request.json(body)
    }

    async fn post(
        &self,
        url: &str,
        body: &Value,
        sse: bool,
    ) -> Result<reqwest::Response, LLMError> {
        crate::polish::check_document_dispatch()?;
        self.build_request(&self.client, url, body, sse)
            .send()
            .await
            .map_err(llm_error_from_reqwest)
    }

    /// Probe whether a 400 response was caused by `thinkingConfig`.
    async fn rejects_thinking_off(
        &self,
        url: &str,
        status: reqwest::StatusCode,
        body: &Value,
        sse: bool,
    ) -> bool {
        let Some(probe_body) = body_without_thinking_config(status, body) else {
            return false;
        };
        let rejected = self
            .post(url, &probe_body, sse)
            .await
            .is_ok_and(|probe| probe.status().is_success());
        if rejected {
            log::warn!(
                "[llm] gemini model={} rejects thinking turned off; the channel needs thinking on",
                self.config.model
            );
        }
        rejected
    }

    async fn send_unary(&self, url: &str, body: &Value) -> Result<String, LLMError> {
        let response = self.post(url, body, false).await?;
        let status = response.status();
        let body_text = response.text().await.map_err(llm_error_from_reqwest)?;

        let preview_end = BODY_PREVIEW_LIMIT.min(body_text.len());
        let preview = safe_str_slice(&body_text, preview_end);
        log::info!("[llm] HTTP {} body={}", status.as_u16(), preview);

        if !status.is_success() {
            if self.rejects_thinking_off(url, status, body, false).await {
                return Err(thinking_required_error());
            }
            return Err(LLMError::InvalidResponse {
                status: status.as_u16(),
                body: preview.to_string(),
            });
        }

        Ok(body_text)
    }

    async fn send_streaming<F, C>(
        &self,
        url: &str,
        body: &Value,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let request_id = uuid::Uuid::new_v4();
        let mut reported = crate::usage_ledger::ReportedTokens::default();
        let mut cancelled = false;
        let result: Result<String, LLMError> = async {
            let mut response = self.post(url, body, true).await?;
            let status = response.status();
            if !status.is_success() {
                let body_text = response.text().await.map_err(llm_error_from_reqwest)?;
                let error = http_failure(status, &body_text);
                if should_cancel() {
                    cancelled = true;
                    return Err(LLMError::Network("cancelled".into()));
                }
                let cancellation = async {
                    while !should_cancel() {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                };
                let thinking_required = tokio::select! {
                    biased;
                    _ = cancellation => {
                        cancelled = true;
                        return Err(LLMError::Network("cancelled".into()));
                    }
                    rejected = self.rejects_thinking_off(url, status, body, true) => rejected,
                };
                if thinking_required {
                    return Err(thinking_required_error());
                }
                return Err(error);
            }

            let mut byte_buffer: Vec<u8> = Vec::new();
            let mut full_text = String::new();
            let mut completed = false;
            let mut saw_thought = false;
            loop {
                if should_cancel() {
                    log::info!("[llm] gemini stream cancelled by caller; breaking SSE loop");
                    cancelled = true;
                    break;
                }
                let chunk_opt = response.chunk().await.map_err(llm_error_from_reqwest)?;
                let Some(chunk) = chunk_opt else { break };
                byte_buffer.extend_from_slice(&chunk);

                for event in drain_complete_sse_events(&mut byte_buffer) {
                    for line in event.lines() {
                        let Some(payload) = line
                            .strip_prefix("data: ")
                            .or_else(|| line.strip_prefix("data:"))
                        else {
                            continue;
                        };
                        let payload = payload.trim();
                        if payload.is_empty() {
                            continue;
                        }
                        let v: Value = match serde_json::from_str(payload) {
                            Ok(v) => v,
                            Err(e) => {
                                log::warn!(
                                    "[llm] gemini SSE parse skip: {e}; payload preview: {}",
                                    safe_str_slice(payload, 80)
                                );
                                continue;
                            }
                        };
                        if let Some(tokens) =
                            crate::usage_ledger::ReportedTokens::from_response(&v)
                        {
                            reported.merge_report(tokens);
                        }
                        saw_thought |= gemini_thoughts_tokens(&v);
                        if let Some(parts) = v["candidates"][0]["content"]["parts"].as_array() {
                            for part in parts {
                                if is_thought_part(part) {
                                    saw_thought = true;
                                    continue;
                                }
                                if let Some(delta) = part["text"].as_str() {
                                    if !delta.is_empty() {
                                        full_text.push_str(delta);
                                        on_delta(delta);
                                    }
                                }
                            }
                        }
                        if let Some(reason) = v["candidates"][0]["finishReason"].as_str() {
                            if reason != "STOP" {
                                if reason == "MAX_TOKENS"
                                    && saw_thought
                                    && clean_polish_output(&full_text).trim().is_empty()
                                {
                                    return Err(crate::llm_protocol::reasoning_no_text_error());
                                }
                                return Err(LLMError::ParseError("llmResponseIncomplete".into()));
                            }
                            completed = true;
                        }
                    }
                }
            }

            if !completed {
                return Err(LLMError::ParseError("llmResponseIncomplete".into()));
            }
            log::info!(
                "[llm] HTTP 200 gemini stream done; total chars={}",
                full_text.chars().count()
            );

            crate::llm_protocol::ensure_non_reasoning_empty(&full_text, saw_thought)?;
            if full_text.is_empty() {
                return Err(LLMError::InvalidResponse {
                    status: 200,
                    body: "empty stream".to_string(),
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
}

fn http_failure(status: reqwest::StatusCode, body_text: &str) -> LLMError {
    let preview_end = BODY_PREVIEW_LIMIT.min(body_text.len());
    let preview = safe_str_slice(body_text, preview_end);
    log::error!("[llm] HTTP {} body={}", status.as_u16(), preview);
    LLMError::InvalidResponse {
        status: status.as_u16(),
        body: preview.to_string(),
    }
}

fn user_content(text: &str) -> Value {
    json!({ "role": "user", "parts": [{ "text": text }] })
}

#[cfg(test)]
fn model_content(text: &str) -> Value {
    json!({ "role": "model", "parts": [{ "text": text }] })
}

fn system_instruction(system_prompt: &str) -> Value {
    json!({ "parts": [{ "text": system_prompt }] })
}

/// Drain all complete `\n\n` or `\r\n\r\n` SSE events from `buffer`, keeping any trailing partial bytes.
fn drain_complete_sse_events(buffer: &mut Vec<u8>) -> Vec<String> {
    let mut events = Vec::new();
    loop {
        let crlf = buffer.windows(4).position(|w| w == b"\r\n\r\n");
        let lf = buffer.windows(2).position(|w| w == b"\n\n");
        let (end, delim_len) = match (crlf, lf) {
            (Some(c), Some(l)) => {
                if c <= l {
                    (c, 4)
                } else {
                    (l, 2)
                }
            }
            (Some(c), None) => (c, 4),
            (None, Some(l)) => (l, 2),
            (None, None) => break,
        };
        let event_str = match std::str::from_utf8(&buffer[..end]) {
            Ok(s) => s.to_string(),
            Err(e) => {
                log::warn!("[llm] gemini SSE event has invalid UTF-8 (skipping): {e}");
                buffer.drain(..end + delim_len);
                continue;
            }
        };
        events.push(event_str);
        buffer.drain(..end + delim_len);
    }
    events
}

/// Build chronological `contents` from newest-first `prior_turns` (legacy test helper).
#[cfg(test)]
fn build_polish_history_contents(
    prior_turns: &[(String, String)],
    user_prompt: &str,
) -> Vec<Value> {
    let mut contents: Vec<Value> = Vec::with_capacity(prior_turns.len() * 2 + 1);
    for (raw, polished) in prior_turns.iter().rev() {
        contents.push(user_content(&crate::polish::prompts::user_prompt(raw)));
        contents.push(model_content(polished));
    }
    contents.push(user_content(user_prompt));
    contents
}

/// Build a Gemini multimodal turn with text and optional base64 WAV `inlineData`.
/// Omits the empty text part when pure audio is sent with blank `user_text`.
fn omni_gemini_contents(user_text: &str, wav_bytes: Option<&[u8]>) -> Vec<Value> {
    let mut parts = Vec::new();
    if !user_text.trim().is_empty() || wav_bytes.is_none() {
        parts.push(json!({ "text": user_text }));
    }
    if let Some(wav) = wav_bytes {
        let data = base64::engine::general_purpose::STANDARD.encode(wav);
        parts.push(json!({
            "inlineData": {
                "mimeType": "audio/wav",
                "data": data,
            }
        }));
    }
    vec![json!({ "role": "user", "parts": parts })]
}

/// Convert QA chat messages to Gemini `contents`, mapping `assistant` to `model`.
fn qa_messages_to_contents(messages: &[QaChatMessage]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| {
            let role = if m.role == "assistant" {
                "model"
            } else {
                "user"
            };
            json!({ "role": role, "parts": [{ "text": m.content }] })
        })
        .collect()
}

/// Minimal `thinkingConfig` payload (`thinkingBudget: 0`) for disabled thinking.
fn disabled_thinking_config() -> Value {
    json!({ "thinkingBudget": 0 })
}

/// Return a copy of `body` without `thinkingConfig` to probe a 400 rejection.
fn body_without_thinking_config(
    status: reqwest::StatusCode,
    request_body: &Value,
) -> Option<Value> {
    if status != reqwest::StatusCode::BAD_REQUEST {
        return None;
    }
    request_body["generationConfig"].get("thinkingConfig")?;
    let mut probe_body = request_body.clone();
    probe_body["generationConfig"]
        .as_object_mut()?
        .remove("thinkingConfig");
    Some(probe_body)
}

/// Return the `llmThinkingRequired` parse error.
fn thinking_required_error() -> LLMError {
    LLMError::ParseError("llmThinkingRequired".to_string())
}

/// Return the base path with `/v1beta` defaulted when empty.
fn api_base_path(url: &reqwest::Url) -> String {
    let path = url.path().trim_end_matches('/');
    if path.is_empty() {
        "/v1beta".to_owned()
    } else {
        path.to_owned()
    }
}

fn generate_content_url(base_url: &str, model: &str) -> String {
    let trimmed = base_url.trim();
    let Ok(mut url) = reqwest::Url::parse(trimmed) else {
        let fallback = trimmed.trim_end_matches('/');
        return format!("{fallback}/models/{model}:generateContent");
    };
    let path = api_base_path(&url);
    url.set_path(&format!("{path}/models/{model}:generateContent"));
    url.to_string()
}

fn stream_generate_content_url(base_url: &str, model: &str) -> String {
    let trimmed = base_url.trim();
    let Ok(mut url) = reqwest::Url::parse(trimmed) else {
        let fallback = trimmed.trim_end_matches('/');
        return format!("{fallback}/models/{model}:streamGenerateContent?alt=sse");
    };
    let path = api_base_path(&url);
    url.set_path(&format!("{path}/models/{model}:streamGenerateContent"));
    let existing_query = url
        .query_pairs()
        .filter(|(key, _)| key != "alt")
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    url.set_query(None);
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in existing_query {
            query.append_pair(&key, &value);
        }
        query.append_pair("alt", "sse");
    }
    url.to_string()
}

fn is_thought_part(part: &Value) -> bool {
    part.get("thought").and_then(Value::as_bool) == Some(true)
}

fn gemini_thoughts_tokens(value: &Value) -> bool {
    value["usageMetadata"]["thoughtsTokenCount"]
        .as_u64()
        .is_some_and(|count| count > 0)
}

fn extract_assistant_content(body: &str) -> Result<String, LLMError> {
    let json: Value = serde_json::from_str(body)
        .map_err(|e| LLMError::ParseError(format!("not valid JSON: {}", e)))?;
    let candidates = json
        .get("candidates")
        .and_then(|v| v.as_array())
        .ok_or_else(|| LLMError::ParseError("missing candidates array".into()))?;
    let first = candidates
        .first()
        .ok_or_else(|| LLMError::ParseError("candidates array is empty".into()))?;
    let mut saw_thought = gemini_thoughts_tokens(&json);
    let parts = first
        .get("content")
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array());
    let mut buf = String::new();
    if let Some(parts) = parts {
        for part in parts {
            if is_thought_part(part) {
                saw_thought = true;
                continue;
            }
            if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                buf.push_str(t);
            }
        }
    }
    if let Some(reason) = first["finishReason"].as_str() {
        if reason != "STOP" {
            if reason == "MAX_TOKENS" && saw_thought && clean_polish_output(&buf).trim().is_empty()
            {
                return Err(crate::llm_protocol::reasoning_no_text_error());
            }
            return Err(LLMError::ParseError("llmResponseIncomplete".into()));
        }
    }
    if parts.is_none() {
        if saw_thought {
            return Err(crate::llm_protocol::reasoning_no_text_error());
        }
        return Err(LLMError::ParseError("missing content.parts".into()));
    }
    crate::llm_protocol::ensure_non_reasoning_empty(&buf, saw_thought)?;
    if buf.is_empty() {
        return Err(LLMError::ParseError(
            "candidates[0].content.parts[*].text 为空".into(),
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_thinking_config_uses_channel_level_budget_zero() {
        assert_eq!(disabled_thinking_config(), json!({ "thinkingBudget": 0 }));
    }

    #[test]
    fn generate_content_url_handles_trailing_slash_in_base_url() {
        let a = generate_content_url("https://x/v1beta", "gemini-2.5-flash");
        let b = generate_content_url("https://x/v1beta/", "gemini-2.5-flash");
        assert_eq!(
            a,
            "https://x/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            b,
            "https://x/v1beta/models/gemini-2.5-flash:generateContent"
        );
    }

    #[test]
    fn generate_content_url_preserves_query_and_fragment() {
        assert_eq!(
            generate_content_url(
                "https://example.com/v1beta?token=query-secret#client-fragment",
                "gemini-2.5-flash"
            ),
            "https://example.com/v1beta/models/gemini-2.5-flash:generateContent?token=query-secret#client-fragment"
        );
    }

    #[test]
    fn content_urls_default_bare_host_to_v1beta() {
        for base in [
            "https://generativelanguage.googleapis.com",
            "https://generativelanguage.googleapis.com/",
        ] {
            assert_eq!(
                generate_content_url(base, "gemini-3.5-flash-lite"),
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent"
            );
            assert_eq!(
                stream_generate_content_url(base, "gemini-3.5-flash-lite"),
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:streamGenerateContent?alt=sse"
            );
        }
        assert_eq!(
            generate_content_url("https://proxy.example/v1", "m"),
            "https://proxy.example/v1/models/m:generateContent"
        );
    }

    const GENERIC_INVALID_ARGUMENT: &str = r#"{"error":{"code":400,"message":"Request contains an invalid argument.","status":"INVALID_ARGUMENT"}}"#;

    async fn gemini_server(
        reject: fn(&str) -> bool,
        probe_delay: Duration,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1beta", listener.local_addr().unwrap());
        let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&bodies);
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                let body = loop {
                    let read = stream.read(&mut buffer).await.unwrap();
                    assert_ne!(read, 0, "request ended before body");
                    request.extend_from_slice(&buffer[..read]);
                    let Some(index) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                    else {
                        continue;
                    };
                    let header = String::from_utf8_lossy(&request[..index]).to_ascii_lowercase();
                    let length: usize = header
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    if request.len() >= index + 4 + length {
                        break String::from_utf8_lossy(&request[index + 4..index + 4 + length])
                            .into_owned();
                    }
                };
                let (status, reply) = if reject(&body) {
                    ("400 Bad Request", GENERIC_INVALID_ARGUMENT)
                } else {
                    (
                        "200 OK",
                        r#"{"candidates":[{"content":{"parts":[{"text":"ok"}]}}]}"#,
                    )
                };
                seen.lock().unwrap().push(body);
                if status == "200 OK" {
                    tokio::time::sleep(probe_delay).await;
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        (base_url, bodies)
    }

    fn provider_for(base_url: &str, thinking_enabled: bool) -> GeminiProvider {
        GeminiProvider {
            config: GeminiConfig::new("k", "gemini-3.5-flash-lite", base_url)
                .with_thinking_enabled(thinking_enabled),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            call_observer: None,
        }
    }

    fn is_thinking_required<T>(result: &Result<T, LLMError>) -> bool {
        matches!(result, Err(LLMError::ParseError(code)) if code == "llmThinkingRequired")
    }

    #[tokio::test]
    async fn rejected_thinking_off_asks_to_turn_thinking_on() {
        let (base_url, bodies) =
            gemini_server(|body| body.contains("thinkingConfig"), Duration::ZERO).await;
        let provider = provider_for(&base_url, false);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);

        let unary = provider
            .send_unary(&generate_content_url(&base_url, "m"), &body)
            .await;
        assert!(is_thinking_required(&unary));
        let streaming = provider
            .send_streaming(
                &stream_generate_content_url(&base_url, "m"),
                &body,
                |_| {},
                || false,
            )
            .await;
        assert!(is_thinking_required(&streaming));

        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 4);
        assert!(!bodies[1].contains("thinkingConfig"));
        assert!(!bodies[3].contains("thinkingConfig"));
    }

    #[tokio::test]
    async fn other_invalid_arguments_keep_the_http_error() {
        let (base_url, bodies) = gemini_server(|_| true, Duration::ZERO).await;
        let url = generate_content_url(&base_url, "m");

        let provider = provider_for(&base_url, false);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let result = provider.send_unary(&url, &body).await;
        assert!(matches!(
            result,
            Err(LLMError::InvalidResponse { status: 400, .. })
        ));
        assert_eq!(bodies.lock().unwrap().len(), 2);

        let provider = provider_for(&base_url, true);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let result = provider.send_unary(&url, &body).await;
        assert!(matches!(
            result,
            Err(LLMError::InvalidResponse { status: 400, .. })
        ));
        assert_eq!(bodies.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn cancelled_stream_does_not_probe_thinking_config() {
        let (base_url, bodies) = gemini_server(|_| true, Duration::ZERO).await;
        let provider = provider_for(&base_url, false);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let result = provider
            .send_streaming(
                &stream_generate_content_url(&base_url, "m"),
                &body,
                |_| panic!("cancelled request emitted text"),
                || !bodies.lock().unwrap().is_empty(),
            )
            .await;
        assert!(
            matches!(result, Err(LLMError::Network(ref message)) if message == "cancelled")
        );
        assert_eq!(bodies.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cancelled_stream_interrupts_a_pending_thinking_probe() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (base_url, bodies) = gemini_server(
            |body| body.contains("thinkingConfig"),
            Duration::from_secs(10),
        )
        .await;
        let provider = provider_for(&base_url, false);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let cancel = std::sync::Arc::clone(&cancelled);
        let seen = std::sync::Arc::clone(&bodies);
        tokio::spawn(async move {
            while seen.lock().unwrap().len() < 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cancel.store(true, Ordering::Release);
        });
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            provider.send_streaming(
                &stream_generate_content_url(&base_url, "m"),
                &body,
                |_| panic!("cancelled request emitted text"),
                || cancelled.load(Ordering::Acquire),
            ),
        )
        .await
        .expect("cancellation must not wait for the probe response");
        assert!(
            matches!(result, Err(LLMError::Network(ref message)) if message == "cancelled")
        );
        assert_eq!(bodies.lock().unwrap().len(), 2);
    }

    #[test]
    fn only_a_400_with_thinking_config_is_probed() {
        let cfg = GeminiConfig::new("k", "gemini-3.8-flash", "https://x/v1beta");
        let body = GeminiProvider::new(cfg).build_generate_body("SYS", vec![user_content("hi")]);

        let probe = body_without_thinking_config(reqwest::StatusCode::BAD_REQUEST, &body)
            .expect("a 400 on the thinking-off request should be probed");
        assert!(probe["generationConfig"].get("thinkingConfig").is_none());
        assert_eq!(
            probe["generationConfig"]["temperature"],
            body["generationConfig"]["temperature"]
        );
        assert_eq!(probe["contents"], body["contents"]);
        assert_eq!(probe["systemInstruction"], body["systemInstruction"]);

        assert!(body_without_thinking_config(reqwest::StatusCode::NOT_FOUND, &body).is_none());
        assert!(
            body_without_thinking_config(reqwest::StatusCode::TOO_MANY_REQUESTS, &body).is_none()
        );
    }

    #[test]
    fn stream_generate_content_url_appends_alt_sse() {
        let a = stream_generate_content_url("https://x/v1beta", "gemini-2.5-flash");
        assert_eq!(
            a,
            "https://x/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn stream_generate_content_url_preserves_existing_query() {
        let url = stream_generate_content_url(
            "https://example.com/v1beta?token=query-secret#client-fragment",
            "gemini-2.5-flash",
        );
        assert_eq!(
            url,
            "https://example.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?token=query-secret&alt=sse#client-fragment"
        );
    }

    #[test]
    fn extract_assistant_content_concatenates_multiple_parts() {
        let body = r#"{"candidates":[{"content":{"parts":[{"text":"hello "},{"text":"world"}]}}]}"#;
        assert_eq!(extract_assistant_content(body).unwrap(), "hello world");
    }

    #[test]
    fn extract_assistant_content_empty_array_errors() {
        let body = r#"{"candidates":[]}"#;
        assert!(extract_assistant_content(body).is_err());
    }

    #[test]
    fn extract_assistant_content_excludes_thoughts_and_reports_reasoning_exhaustion() {
        let mixed = r#"{"candidates":[{"finishReason":"STOP","content":{"parts":[{"thought":true,"text":"secret plan"},{"text":"final text"}]}}]}"#;
        assert_eq!(extract_assistant_content(mixed).unwrap(), "final text");

        let thought_only = r#"{"candidates":[{"finishReason":"STOP","content":{"parts":[{"thought":true,"text":"secret plan"}]}}]}"#;
        assert_eq!(
            extract_assistant_content(thought_only)
                .unwrap_err()
                .to_string(),
            format!(
                "parse error: {}",
                crate::llm_protocol::LLM_REASONING_NO_TEXT_ERROR
            )
        );

        let max_tokens_no_parts = r#"{"candidates":[{"finishReason":"MAX_TOKENS","content":{}}],"usageMetadata":{"thoughtsTokenCount":128}}"#;
        assert_eq!(
            extract_assistant_content(max_tokens_no_parts)
                .unwrap_err()
                .to_string(),
            format!(
                "parse error: {}",
                crate::llm_protocol::LLM_REASONING_NO_TEXT_ERROR
            )
        );
    }

    #[tokio::test]
    async fn send_streaming_filters_thought_parts_and_rejects_thought_only_stream() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1beta", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let responses = [
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"secret\"}]}}]}\n\ndata: {\"candidates\":[{\"finishReason\":\"STOP\",\"content\":{\"parts\":[{\"text\":\"visible\"}]}}]}\n\n",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"secret\"}]}}]}\n\ndata: {\"candidates\":[{\"finishReason\":\"MAX_TOKENS\"}],\"usageMetadata\":{\"thoughtsTokenCount\":64}}\n\n",
            ];
            for body in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await.unwrap();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        let provider = provider_for(&base_url, true);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let seen = std::sync::Mutex::new(String::new());
        let text = provider
            .send_streaming(
                &stream_generate_content_url(&base_url, "m"),
                &body,
                |delta| seen.lock().unwrap().push_str(delta),
                || false,
            )
            .await
            .unwrap();
        assert_eq!(text, "visible");
        assert_eq!(*seen.lock().unwrap(), "visible");

        let seen_err = std::sync::Mutex::new(String::new());
        let err = provider
            .send_streaming(
                &stream_generate_content_url(&base_url, "m"),
                &body,
                |delta| seen_err.lock().unwrap().push_str(delta),
                || false,
            )
            .await
            .unwrap_err();
        assert!(seen_err.lock().unwrap().is_empty());
        assert_eq!(
            err.to_string(),
            format!(
                "parse error: {}",
                crate::llm_protocol::LLM_REASONING_NO_TEXT_ERROR
            )
        );
    }

    #[test]
    fn build_polish_history_contents_orders_oldest_to_newest_and_uses_model_role() {
        let prior = vec![
            ("raw-newest".into(), "polished-newest".into()),
            ("raw-mid".into(), "polished-mid".into()),
            ("raw-oldest".into(), "polished-oldest".into()),
        ];
        let contents = build_polish_history_contents(&prior, "USER_NOW");
        assert_eq!(contents.len(), 7);
        assert_eq!(contents[0]["role"], "user");
        assert!(contents[0]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("raw-oldest"));
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[1]["parts"][0]["text"], "polished-oldest");
        assert_eq!(contents[5]["role"], "model");
        assert_eq!(contents[5]["parts"][0]["text"], "polished-newest");
        assert_eq!(contents[6]["role"], "user");
        assert_eq!(contents[6]["parts"][0]["text"], "USER_NOW");
    }

    #[test]
    fn qa_messages_assistant_role_is_remapped_to_model() {
        let messages = vec![
            QaChatMessage {
                role: "user".into(),
                content: "选区是什么意思".into(),
                selection_text: None,
            },
            QaChatMessage {
                role: "assistant".into(),
                content: "这是一段示例文本".into(),
                selection_text: None,
            },
            QaChatMessage {
                role: "user".into(),
                content: "继续问".into(),
                selection_text: None,
            },
        ];
        let contents = qa_messages_to_contents(&messages);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(contents[2]["role"], "user");
    }

    #[test]
    fn build_generate_body_disabled_includes_channel_level_thinking_budget_zero() {
        let cfg = GeminiConfig::new("k", "any-gemini-model", "https://x/v1beta");
        let provider = GeminiProvider::new(cfg);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"],
            json!({ "thinkingBudget": 0 })
        );
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "SYS");
        assert_eq!(body["contents"][0]["role"], "user");
    }

    #[test]
    fn strategy_request_overrides_gemini_generation_config() {
        let cfg = GeminiConfig::new("k", "gemini-2.5-flash", "https://x/v1beta")
            .with_temperature(0.7)
            .with_max_output_tokens(Some(321));
        let provider = GeminiProvider::new(cfg);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        let temperature = body["generationConfig"]["temperature"]
            .as_f64()
            .expect("Gemini temperature should be numeric");
        assert!((temperature - 0.7).abs() < 1e-6);
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 321);
    }

    #[test]
    fn build_generate_body_thinking_enabled_omits_thinking_config() {
        let cfg = GeminiConfig::new("k", "gemini-2.5-flash", "https://x/v1beta")
            .with_thinking_enabled(true);
        let provider = GeminiProvider::new(cfg);
        let body = provider.build_generate_body("SYS", vec![user_content("hi")]);
        assert!(
            body["generationConfig"].get("thinkingConfig").is_none(),
            "开启思考模式时不下发关闭思考的 thinkingConfig"
        );
    }

    #[test]
    fn drain_complete_sse_events_splits_full_event_at_delimiter() {
        let mut buf = b"data: {\"a\":1}\n\ndata: {\"b\":2}\n\ndata: incompl".to_vec();
        let events = drain_complete_sse_events(&mut buf);
        assert_eq!(events, vec!["data: {\"a\":1}", "data: {\"b\":2}"]);
        assert_eq!(buf, b"data: incompl");
    }

    #[test]
    fn drain_complete_sse_events_handles_multibyte_split_across_chunks() {
        let event_bytes = b"data: {\"text\":\"\xe4\xbd\xa0\xe5\xa5\xbd\"}\n\n";
        let cut = 17;
        assert!(cut < event_bytes.len() && event_bytes[cut] == 0xa0);

        let mut buf = Vec::new();
        buf.extend_from_slice(&event_bytes[..cut]);
        let events_round_1 = drain_complete_sse_events(&mut buf);
        assert!(
            events_round_1.is_empty(),
            "尚未收到 \\n\\n，不能产生 event；同时 buffer 不应因半截多字节字符报错"
        );

        buf.extend_from_slice(&event_bytes[cut..]);
        let events_round_2 = drain_complete_sse_events(&mut buf);
        assert_eq!(events_round_2.len(), 1, "拼齐后应产生 1 个完整 event");
        assert!(
            events_round_2[0].contains("你好"),
            "中文必须在拼齐后完好解出；旧实现这里会丢字"
        );
        assert!(buf.is_empty(), "处理完后 buffer 应清空");
    }

    #[test]
    fn drain_complete_sse_events_handles_crlf_delimiter() {
        let mut buf = b"data: {\"a\":1}\r\n\r\ndata: {\"b\":2}\r\n\r\n".to_vec();
        let events = drain_complete_sse_events(&mut buf);
        assert_eq!(events, vec!["data: {\"a\":1}", "data: {\"b\":2}"]);
        assert!(buf.is_empty());
    }

    #[test]
    fn drain_complete_sse_events_picks_earliest_delimiter_when_mixed() {
        let mut buf = b"data: lf-event\n\ndata: crlf-event\r\n\r\nrest".to_vec();
        let events = drain_complete_sse_events(&mut buf);
        assert_eq!(events, vec!["data: lf-event", "data: crlf-event"]);
        assert_eq!(buf, b"rest");
    }

    #[test]
    fn drain_complete_sse_events_skips_invalid_utf8_event_without_failing_stream() {
        let mut buf: Vec<u8> = b"data: ok\n\n".to_vec();
        buf.extend_from_slice(&[0xff, 0xfe, b'\n', b'\n']);
        buf.extend_from_slice(b"data: ok2\n\n");
        let events = drain_complete_sse_events(&mut buf);
        assert_eq!(events, vec!["data: ok", "data: ok2"]);
        assert!(buf.is_empty());
    }

    #[test]
    fn omni_gemini_contents_omits_empty_text_part_for_pure_audio() {
        let audio_only = omni_gemini_contents("", Some(b"RIFF"));
        let parts = audio_only[0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert!(parts[0].get("inlineData").is_some());
        assert!(parts[0].get("text").is_none());

        let with_text = omni_gemini_contents("处理本条音频", Some(b"RIFF"));
        let parts = with_text[0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["text"], "处理本条音频");
        assert!(parts[1].get("inlineData").is_some());
    }

    #[tokio::test]
    async fn gemini_unary_and_streaming_report_usage_metadata_and_failures() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use crate::usage_ledger::{CacheInputAccounting, ReportedTokens, ServiceOutcome};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let responses: Vec<(&'static str, &'static str, &'static str)> = vec![
            (
                "200 OK",
                "application/json",
                "{\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"unary ok\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":180,\"candidatesTokenCount\":12,\"cachedContentTokenCount\":120,\"thoughtsTokenCount\":4}}",
            ),
            (
                "200 OK",
                "text/event-stream",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"stream ok\"}]}}]}\n\ndata: {\"candidates\":[{\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":220,\"candidatesTokenCount\":15,\"cachedContentTokenCount\":0,\"thoughtsTokenCount\":9}}\n\n",
            ),
            ("500 Internal Server Error", "application/json", "{\"error\":\"boom\"}"),
        ];
        let server = tokio::spawn(async move {
            for (status, content_type, body) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await.unwrap();
                let wire = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(wire.as_bytes()).await.unwrap();
            }
        });

        let observed = Arc::new(Mutex::new(Vec::<(ReportedTokens, ServiceOutcome)>::new()));
        let sink = Arc::clone(&observed);
        let mut provider = provider_for(&format!("http://{address}/v1beta"), true);
        provider.set_call_observer(Arc::new(move |_, tokens, outcome| {
            sink.lock().unwrap().push((tokens, outcome));
        }));

        assert_eq!(
            provider
                .complete_compiled("sys".into(), "user".into())
                .await
                .unwrap(),
            "unary ok"
        );
        assert_eq!(
            provider
                .selection_streaming("sys".into(), "user".into(), |_| {}, || false)
                .await
                .unwrap(),
            "stream ok"
        );
        assert!(provider
            .complete_compiled("sys".into(), "user".into())
            .await
            .is_err());

        server.await.unwrap();
        let records = observed.lock().unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(
            records[0],
            (
                ReportedTokens {
                    input_accounting: Some(CacheInputAccounting::Inclusive),
                    input: Some(180),
                    output: Some(12),
                    cached_input: Some(120),
                    cache_write_input: None,
                    reasoning: Some(4),
                },
                ServiceOutcome::Succeeded
            )
        );
        assert_eq!(
            records[1],
            (
                ReportedTokens {
                    input_accounting: Some(CacheInputAccounting::Inclusive),
                    input: Some(220),
                    output: Some(15),
                    cached_input: Some(0),
                    cache_write_input: None,
                    reasoning: Some(9),
                },
                ServiceOutcome::Succeeded
            )
        );
        assert_eq!(records[2], (ReportedTokens::default(), ServiceOutcome::Failed));
    }
}
