//! Batch Whisper ASR client for OpenAI-compatible /audio/transcriptions endpoints.

use anyhow::{Context, Result};
use base64::Engine;
use parking_lot::Mutex;

use crate::asr::wav::encode_wav_16k_mono_pcm_bytes;
use crate::asr::RawTranscript;

const PCM_SAMPLE_RATE_HZ: u64 = 16_000;
const PCM_BYTES_PER_SAMPLE: usize = 2;

/// Safe char-count upper bound for Whisper's prompt parameter (244-token BPE limit).
pub const PROMPT_CHAR_BUDGET: usize = 240;

const PROMPT_SEPARATOR: &str = ", ";

/// Conservative cap on `gpt-transcribe` `keywords[]` entries (the API documents no
/// count limit; keywords are hints, so a long dictionary adds little).
const MAX_TRANSCRIBE_KEYWORDS: usize = 100;

/// Default endpoint and model for the ZenMux aggregator (issue #837). Matches
/// the frontend `ASR_PRESETS` `zenmux` entry; `read_whisper_credentials`
/// falls back here when active is zenmux and the user left it empty.
pub const ZENMUX_DEFAULT_ENDPOINT: &str = "https://zenmux.ai/api/v1";
pub const ZENMUX_DEFAULT_MODEL: &str = "qwen/qwen3-asr-flash";

pub use crate::provider_rules::AsrRequestFormat;

pub struct WhisperBatchASR {
    hotword_report: Option<super::hotword_trace::Reporter>,
    api_key: String,
    base_url: String,
    model: String,
    prompt: Option<String>,
    max_chunk_duration_ms: Option<u64>,
    /// Requests verbose_json segment metadata for hallucination filtering.
    verbose_json: bool,
    request_format: AsrRequestFormat,
    /// ZenMux ISO 639-1 language field (ZenMuxJson only; None auto-detects).
    language: Option<String>,
    /// ZenMux enable_itn (number/unit normalization) flag (ZenMuxJson only).
    enable_itn: bool,
    /// First-class hotwords list serialized as a JSON array string when non-empty.
    hotwords: Vec<String>,
    /// OpenAI `gpt-transcribe` `keywords[]` hints (one form field per entry). Empty = omit.
    keywords: Vec<String>,
    /// OpenAI `gpt-transcribe` `languages[]` hints (expected input languages). Empty = omit.
    /// A request rejected because of these hints is retried once without them.
    languages: Vec<String>,
    /// Custom endpoint path (default `/audio/transcriptions`; MiniMax etc. use `/speech_to_text`).
    endpoint_path: Option<String>,
    retry_count: u8,
    cancelled: std::sync::atomic::AtomicBool,
    buffer: Mutex<Vec<u8>>,
}

impl WhisperBatchASR {
    pub fn new(
        api_key: String,
        base_url: String,
        model: String,
        prompt: Option<String>,
        max_chunk_duration_ms: Option<u64>,
        verbose_json: bool,
    ) -> Self {
        Self {
            hotword_report: None,
            api_key,
            base_url,
            model,
            prompt,
            max_chunk_duration_ms,
            verbose_json,
            request_format: AsrRequestFormat::Multipart,
            language: None,
            enable_itn: true,
            hotwords: Vec::new(),
            keywords: Vec::new(),
            languages: Vec::new(),
            endpoint_path: None,
            retry_count: 3,
            cancelled: Default::default(),
            buffer: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn trace_dictionary(&mut self, provider: &str, phrases: &[String]) {
        if self.request_format == AsrRequestFormat::Multipart {
            self.hotword_report = super::hotword_trace::Reporter::new(provider, phrases.len());
            if let (Some(report), Some(prompt)) = (&self.hotword_report, &self.prompt) {
                report.dictionary_prompt(phrases, prompt.trim());
            }
        }
    }

    pub fn with_endpoint_path(mut self, path: impl Into<String>) -> Self {
        self.endpoint_path = Some(path.into());
        self
    }

    pub fn with_request_format(mut self, request_format: AsrRequestFormat) -> Self {
        self.request_format = request_format;
        self
    }

    pub fn with_hotwords(mut self, hotwords: Vec<String>) -> Self {
        self.hotwords = hotwords;
        self
    }

    /// Sets OpenAI `gpt-transcribe` keyword hints. Entries the API rejects (`<`, `>`,
    /// CR, LF — any of them fails the whole request) are dropped, as are blanks and
    /// duplicates; the list is capped to keep the request small.
    pub fn with_keywords(mut self, keywords: Vec<String>) -> Self {
        let mut cleaned: Vec<String> = Vec::new();
        for keyword in keywords {
            let keyword = keyword.trim();
            if keyword.is_empty()
                || keyword.contains(['<', '>', '\r', '\n'])
                || cleaned.iter().any(|existing| existing == keyword)
            {
                continue;
            }
            cleaned.push(keyword.to_string());
            if cleaned.len() == MAX_TRANSCRIBE_KEYWORDS {
                break;
            }
        }
        self.keywords = cleaned;
        self
    }

    /// Sets OpenAI `gpt-transcribe` expected input languages (ISO 639-1 codes, already
    /// validated by the caller). Empty = omit and let the model detect the language.
    pub fn with_languages(mut self, languages: Vec<String>) -> Self {
        self.languages = languages;
        self
    }

    /// Sets the ZenMux `language` field (ISO 639-1 code). None = omit
    /// (auto-detect). Only applies to `ZenMuxJson` encoding.
    pub fn with_language(mut self, language: Option<String>) -> Self {
        self.language = language;
        self
    }

    pub fn with_enable_itn(mut self, enable_itn: bool) -> Self {
        self.enable_itn = enable_itn;
        self
    }

    pub fn with_retry_count(mut self, retry_count: u8) -> Self {
        self.retry_count = retry_count.min(5);
        self
    }

    pub fn buffer_duration_ms(&self) -> u64 {
        pcm_duration_ms(&self.buffer.lock())
    }

    pub async fn transcribe(&self) -> Result<RawTranscript> {
        let pcm = std::mem::take(&mut *self.buffer.lock());
        if pcm.is_empty() {
            return Ok(RawTranscript {
                text: String::new(),
                duration_ms: 0,
            });
        }

        let result = self.transcribe_inner(&pcm).await;
        if result.is_err() {
            let mut guard = self.buffer.lock();
            if self.cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return result;
            }
            if guard.is_empty() {
                *guard = pcm;
            } else {
                let trailing = std::mem::take(&mut *guard);
                let mut combined = pcm;
                combined.extend_from_slice(&trailing);
                *guard = combined;
            }
        }
        result
    }

    async fn transcribe_inner(&self, pcm: &[u8]) -> Result<RawTranscript> {
        let duration_ms = pcm_duration_ms(pcm);
        let chunks = split_pcm_by_duration(pcm, self.max_chunk_duration_ms);
        let mut texts = Vec::with_capacity(chunks.len());

        let mut budget = super::batch_retry::Budget::with_retry_count(
            &self.cancelled,
            crate::provider_rules::whisper_transcribe_timeout(duration_ms as f64 / 1000.0),
            self.retry_count,
        );
        for chunk in chunks {
            texts.push(self.transcribe_chunk(chunk, &mut budget).await?);
        }

        Ok(RawTranscript {
            text: join_transcript_chunks(&texts),
            duration_ms,
        })
    }

    async fn transcribe_chunk(
        &self,
        pcm: &[u8],
        budget: &mut super::batch_retry::Budget<'_>,
    ) -> Result<String> {
        let url = transcription_url(&self.base_url, self.endpoint_path.as_deref())?;
        let client = crate::net::credential_http_for_url(&url);

        let mut include_languages = !self.languages.is_empty();
        let resp = loop {
            // Rebuild the owned WAV only for a failed connection or rejected hint.
            let wav = encode_wav_16k_mono_pcm_bytes(pcm);
            let request = match self.request_format {
                AsrRequestFormat::DeepSeek => {
                    anyhow::ensure!(
                        pcm_duration_ms(pcm) <= 120_000 && wav.len() <= 8 * 1024 * 1024,
                        "DeepSeek ASR accepts at most 120 seconds and 8 MiB per upload"
                    );
                    let file = reqwest::multipart::Part::bytes(wav)
                        .file_name("audio.wav")
                        .mime_str("audio/wav")?;
                    client
                        .post(&url)
                        .bearer_auth(&self.api_key)
                        .multipart(reqwest::multipart::Form::new().part("file", file))
                }
                AsrRequestFormat::Multipart => {
                    let wav_part = reqwest::multipart::Part::bytes(wav)
                        .file_name("audio.wav")
                        .mime_str("audio/wav")
                        .context("set MIME type")?;
                    let mut form = reqwest::multipart::Form::new()
                        .part("file", wav_part)
                        .text("model", self.model.clone());

                    // Only verbose_json-capable providers (OpenAI / Groq) get a
                    // request for segment metadata, with temperature pinned to 0.
                    // Don't send it to providers without support (SiliconFlow
                    // SenseVoice / TeleSpeech etc.) to avoid 4xx on unknown params.
                    if self.verbose_json {
                        form = form
                            .text("response_format", "verbose_json")
                            .text("temperature", "0");
                    }

                    // Never send an empty `prompt`: some OpenAI-compatible
                    // implementations error on it (Groq tolerates it, skip
                    // defensively). `trim()` also excludes whitespace-only values.
                    if let Some(prompt) = self.prompt.as_ref() {
                        let trimmed = prompt.trim();
                        if !trimmed.is_empty() {
                            form = form.text("prompt", trimmed.to_string());
                        }
                    }

                    // First-class hotwords (StepFun shape: a parseable JSON array
                    // string like `["hotword1","hotword2"]`). Filter out blank
                    // entries before encoding; if all are blank, omit the field.
                    let hotwords: Vec<&str> = self
                        .hotwords
                        .iter()
                        .map(|w| w.trim())
                        .filter(|w| !w.is_empty())
                        .collect();
                    if !hotwords.is_empty() {
                        if let Ok(encoded) = serde_json::to_string(&hotwords) {
                            form = form.text("hotwords", encoded);
                            if let Some(report) = &self.hotword_report {
                                report.field("hotwords", hotwords.iter().copied());
                            }
                        }
                    }

                    if let Some(report) = &self.hotword_report {
                        report.field("keywords[]", self.keywords.iter().map(String::as_str));
                    }
                    for keyword in &self.keywords {
                        form = form.text("keywords[]", keyword.clone());
                    }

                    if include_languages {
                        for language in &self.languages {
                            form = form.text("languages[]", language.clone());
                        }
                    }

                    // `openai-compatible` allows an empty API key (LAN endpoints
                    // without auth): omit the Authorization header so an empty
                    // Bearer doesn't get rejected with 401.
                    let mut request = client.post(&url);
                    if !self.api_key.trim().is_empty() {
                        request =
                            request.header("Authorization", format!("Bearer {}", self.api_key));
                    }
                    request.multipart(form)
                }
                AsrRequestFormat::OpenRouterJson => {
                    // OpenRouter /audio/transcriptions: application/json with
                    // standard base64 (padded) audio. Omit the multipart-only
                    // prompt/response_format fields to avoid 4xx on unknown
                    // fields; verbose_json stays off for this protocol.
                    let body = serde_json::json!({
                        "model": self.model,
                        "input_audio": {
                            "data": base64::engine::general_purpose::STANDARD.encode(&wav),
                            "format": "wav",
                        },
                    });
                    let mut request = client.post(&url);
                    if !self.api_key.trim().is_empty() {
                        request =
                            request.header("Authorization", format!("Bearer {}", self.api_key));
                    }
                    request.json(&body)
                }
                AsrRequestFormat::ZenMuxJson => {
                    // ZenMux /audio/transcriptions (issue #837): application/json
                    // with standard base64 audio. Language follows the OpenLess
                    // working-language mapping; enable_itn comes from the settings
                    // toggle and is always sent explicitly. No multipart-only fields.
                    let mut body = serde_json::json!({
                        "model": self.model,
                        "input_audio": {
                            "data": base64::engine::general_purpose::STANDARD.encode(&wav),
                            "format": "wav",
                        },
                        "enable_itn": self.enable_itn,
                    });
                    if let Some(language) = self.language.as_ref() {
                        if !language.trim().is_empty() {
                            body["language"] =
                                serde_json::Value::String(language.trim().to_string());
                        }
                    }
                    let mut request = client.post(&url);
                    if !self.api_key.trim().is_empty() {
                        request =
                            request.header("Authorization", format!("Bearer {}", self.api_key));
                    }
                    request.json(&body)
                }
            };

            let Some(resp) = budget
                .send(request)
                .await
                .context("Whisper HTTP request failed")?
            else {
                continue;
            };
            if let Some(report) = &self.hotword_report {
                report.sent();
            }

            // The API rejects the whole request for an unsupported language code and
            // publishes no complete list, so a rejected hint must not cost the dictation.
            if include_languages && resp.status() == reqwest::StatusCode::BAD_REQUEST {
                let body = budget.read_body(resp.text()).await?.unwrap_or_default();
                if body.to_ascii_lowercase().contains("language") {
                    log::warn!("[asr] transcription languages hint rejected; retrying without it");
                    include_languages = false;
                    continue;
                }
                anyhow::bail!(
                    "Whisper API error {}: {}",
                    reqwest::StatusCode::BAD_REQUEST,
                    body
                );
            }
            break resp;
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let body = budget.read_body(resp.text()).await?.unwrap_or_default();
            anyhow::bail!("Whisper API error {}: {}", status, body);
        }

        let json: serde_json::Value = budget.read_body(resp.json()).await?.context("parse Whisper response")?;
        if let Some(base_resp) = json.get("base_resp") {
            let status_code = base_resp
                .get("status_code")
                .and_then(|c| c.as_i64())
                .unwrap_or(0);
            if status_code != 0 {
                let msg = base_resp
                    .get("status_msg")
                    .and_then(|m| m.as_str())
                    .unwrap_or("unknown error");
                anyhow::bail!("MiniMax API error {}: {}", status_code, msg);
            }
        }
        if self.verbose_json {
            Ok(extract_confident_text(&json))
        } else {
            let text = json["text"].as_str().unwrap_or("").trim();
            if is_placeholder_heading(text) {
                Ok(String::new())
            } else {
                Ok(text.to_string())
            }
        }
    }

    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        self.buffer.lock().clear();
    }
}

impl super::AudioConsumer for WhisperBatchASR {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.buffer.lock().extend_from_slice(pcm);
    }
}

/// Assembles verbose_json segments while filtering silence/repetition hallucinations.
fn extract_confident_text(json: &serde_json::Value) -> String {
    let Some(segments) = json.get("segments").and_then(|s| s.as_array()) else {
        let text = json["text"].as_str().unwrap_or("").trim();
        if is_placeholder_heading(text) {
            return String::new();
        }
        return text.to_string();
    };

    let mut kept = String::new();
    for seg in segments {
        let text = seg.get("text").and_then(|t| t.as_str()).unwrap_or("");
        if text.trim().is_empty() {
            continue;
        }
        let no_speech = seg
            .get("no_speech_prob")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let avg_logprob = seg
            .get("avg_logprob")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let compression = seg
            .get("compression_ratio")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);

        let is_hallucination =
            (no_speech > 0.6 && avg_logprob < -0.5) || compression > 2.4 || avg_logprob < -1.0;
        if is_hallucination {
            log::warn!(
                "[whisper] 丢弃疑似幻听段落: no_speech={:.2} avg_logprob={:.2} compression={:.2} text={:?}",
                no_speech,
                avg_logprob,
                compression,
                text.trim()
            );
            continue;
        }
        kept.push_str(text);
    }

    let kept = kept.trim().to_string();
    if kept.is_empty() {
        return String::new();
    }
    kept
}

/// Returns true when the trimmed transcript consists solely of '#' characters.
fn is_placeholder_heading(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && trimmed.chars().all(|c| c == '#')
}

fn pcm_duration_ms(pcm: &[u8]) -> u64 {
    super::pcm::pcm_duration_ms(pcm)
}

pub fn split_pcm_by_duration(pcm: &[u8], max_chunk_duration_ms: Option<u64>) -> Vec<&[u8]> {
    let Some(max_chunk_duration_ms) = max_chunk_duration_ms else {
        return vec![pcm];
    };
    if max_chunk_duration_ms == 0 {
        return vec![pcm];
    }

    let samples_per_chunk = PCM_SAMPLE_RATE_HZ * max_chunk_duration_ms / 1000;
    let bytes_per_chunk = samples_per_chunk as usize * PCM_BYTES_PER_SAMPLE;
    if bytes_per_chunk == 0 || pcm.len() <= bytes_per_chunk {
        return vec![pcm];
    }

    let mut chunks = Vec::new();
    let mut rest = pcm;
    while rest.len() > bytes_per_chunk {
        let (chunk, tail) = rest.split_at(quiet_cut_offset(rest, max_chunk_duration_ms));
        chunks.push(chunk);
        rest = tail;
    }
    if !rest.is_empty() {
        chunks.push(rest);
    }
    chunks
}

/// Picks the quietest PCM offset shortly before the chunk duration limit.
fn quiet_cut_offset(pcm: &[u8], max_chunk_duration_ms: u64) -> usize {
    const BYTES_PER_MS: usize = 32;
    const STEP_BYTES: usize = 20 * BYTES_PER_MS;
    const HALF_WINDOW_BYTES: usize = 100 * BYTES_PER_MS;
    const MAX_SEARCH_MS: u64 = 15_000;

    let max_bytes = max_chunk_duration_ms as usize * BYTES_PER_MS;
    let search_bytes = (max_chunk_duration_ms / 10).min(MAX_SEARCH_MS) as usize * BYTES_PER_MS;
    let lowest = max_bytes
        .saturating_sub(search_bytes)
        .max(HALF_WINDOW_BYTES);

    let mut best = max_bytes;
    let mut best_energy = u64::MAX;
    let mut cut = max_bytes;
    while cut >= lowest {
        if let Some(window) = pcm.get(cut - HALF_WINDOW_BYTES..cut + HALF_WINDOW_BYTES) {
            let energy = window
                .as_chunks::<PCM_BYTES_PER_SAMPLE>()
                .0
                .iter()
                .map(|s| u64::from(i16::from_le_bytes([s[0], s[1]]).unsigned_abs()))
                .sum();
            if energy < best_energy {
                best_energy = energy;
                best = cut;
            }
        }
        cut -= STEP_BYTES;
    }
    best
}

fn transcription_url(base_url: &str, endpoint_path: Option<&str>) -> Result<String> {
    let parsed = reqwest::Url::parse(base_url.trim()).context("parse Whisper base URL")?;
    let mut url = parsed.clone();
    let path = parsed.path().trim_end_matches('/');
    let next_path = if let Some(target) = endpoint_path {
        let target = target.trim();
        if path.ends_with(target) {
            path.to_string()
        } else {
            let prefix = path
                .strip_suffix("/audio/transcriptions")
                .or_else(|| path.strip_suffix("/chat/completions"))
                .unwrap_or(path);
            format!(
                "{prefix}{}",
                if target.starts_with('/') {
                    target.to_string()
                } else {
                    format!("/{target}")
                }
            )
        }
    } else if path.ends_with("/audio/transcriptions") || path.ends_with("/speech_to_text") {
        path.to_string()
    } else if path.ends_with("/audio") {
        format!("{path}/transcriptions")
    } else if let Some(prefix) = path.strip_suffix("/chat/completions") {
        format!("{prefix}/audio/transcriptions")
    } else if parsed.host_str().is_some_and(|host| {
        ["minimaxi.com", "minimax.chat"]
            .iter()
            .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    }) {
        format!("{path}/speech_to_text")
    } else {
        format!("{path}/audio/transcriptions")
    };
    url.set_path(&next_path);
    Ok(url.to_string())
}

pub fn join_transcript_chunks(chunks: &[String]) -> String {
    let mut joined = String::new();
    for chunk in chunks.iter().map(|chunk| chunk.trim()) {
        if chunk.is_empty() {
            continue;
        }
        if needs_chunk_separator(&joined, chunk) {
            joined.push(' ');
        }
        joined.push_str(chunk);
    }
    joined
}

fn needs_chunk_separator(current: &str, next: &str) -> bool {
    let Some(prev) = current.chars().last() else {
        return false;
    };
    let Some(first) = next.chars().next() else {
        return false;
    };

    if is_closing_punctuation(first) || is_opening_punctuation(prev) {
        return false;
    }
    if is_cjk(prev) && (is_cjk(first) || is_opening_punctuation(first)) {
        return false;
    }
    if is_cjk(first) && is_closing_punctuation(prev) {
        return false;
    }
    if is_cjk_punctuation(prev) && is_cjk(first) {
        return false;
    }
    true
}

fn is_opening_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '"' | '\'' | '（' | '「' | '『' | '《' | '“' | '‘'
    )
}

fn is_closing_punctuation(ch: char) -> bool {
    matches!(
        ch,
        ',' | '.'
            | '!'
            | '?'
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
            | '"'
            | '\''
            | '，'
            | '。'
            | '、'
            | '！'
            | '？'
            | '：'
            | '；'
            | '）'
            | '」'
            | '』'
            | '》'
            | '”'
            | '’'
            | '…'
    )
}

fn is_cjk_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '，' | '。'
            | '、'
            | '！'
            | '？'
            | '：'
            | '；'
            | '（'
            | '）'
            | '「'
            | '」'
            | '『'
            | '』'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '…'
            | '—'
    )
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
    )
}

fn log_dropped_phrases_when_changed(included: &[&str], dropped: &[&str]) {
    static LAST_DROPPED: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

    let fingerprint = (!dropped.is_empty()).then_some((included.len(), dropped.len()));
    let Ok(mut last) = LAST_DROPPED.lock() else {
        return;
    };
    if *last == fingerprint {
        return;
    }
    *last = fingerprint;
    if dropped.is_empty() {
        return;
    }
    log::info!(
        "[asr-vocab] prompt budget {} chars: kept {} phrase(s), dropped {}",
        PROMPT_CHAR_BUDGET,
        included.len(),
        dropped.len()
    );
}

pub fn build_prompt_from_phrases(phrases: &[String]) -> Option<String> {
    let mut included: Vec<&str> = Vec::new();
    let mut dropped: Vec<&str> = Vec::new();
    let mut total_chars: usize = 0;

    for phrase in phrases {
        let trimmed = phrase.trim();
        if trimmed.is_empty() {
            continue;
        }
        let phrase_chars = trimmed.chars().count();
        let added = if included.is_empty() {
            phrase_chars
        } else {
            PROMPT_SEPARATOR.chars().count() + phrase_chars
        };
        if total_chars + added + 1 > PROMPT_CHAR_BUDGET {
            dropped.push(trimmed);
            continue;
        }
        included.push(trimmed);
        total_chars += added;
    }

    log_dropped_phrases_when_changed(&included, &dropped);

    if included.is_empty() {
        return None;
    }
    let mut s = included.join(PROMPT_SEPARATOR);
    s.push('.');
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asr::AudioConsumer;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn build_prompt_returns_none_for_empty_input() {
        assert_eq!(build_prompt_from_phrases(&[]), None);
    }

    #[test]
    fn build_prompt_returns_none_when_all_phrases_blank() {
        let phrases = vec!["".to_string(), "   ".to_string(), "\t\n".to_string()];
        assert_eq!(build_prompt_from_phrases(&phrases), None);
    }

    #[test]
    fn build_prompt_single_phrase() {
        let phrases = vec!["梁山泊".to_string()];
        assert_eq!(
            build_prompt_from_phrases(&phrases),
            Some("梁山泊.".to_string())
        );
    }

    #[test]
    fn build_prompt_joins_with_comma_and_appends_period() {
        let phrases = vec![
            "梁山泊".to_string(),
            "片沼ほとり".to_string(),
            "TRC".to_string(),
        ];
        assert_eq!(
            build_prompt_from_phrases(&phrases),
            Some("梁山泊, 片沼ほとり, TRC.".to_string())
        );
    }

    #[test]
    fn build_prompt_trims_each_phrase() {
        let phrases = vec!["  梁山泊  ".to_string(), "\tTRC\n".to_string()];
        assert_eq!(
            build_prompt_from_phrases(&phrases),
            Some("梁山泊, TRC.".to_string())
        );
    }

    #[test]
    fn build_prompt_skips_blank_entries_in_middle() {
        let phrases = vec![
            "alpha".to_string(),
            "".to_string(),
            "   ".to_string(),
            "beta".to_string(),
        ];
        assert_eq!(
            build_prompt_from_phrases(&phrases),
            Some("alpha, beta.".to_string())
        );
    }

    #[test]
    fn build_prompt_truncates_overflow_but_keeps_short_entries_after_long_one() {
        let long = "あ".repeat(250);
        let phrases = vec![long.clone(), "梁山泊".to_string(), "TRC".to_string()];
        let prompt = build_prompt_from_phrases(&phrases).expect("non-empty");
        assert!(!prompt.contains(&long), "long phrase must be dropped");
        assert!(prompt.contains("梁山泊"));
        assert!(prompt.contains("TRC"));
        assert!(prompt.ends_with('.'));
    }

    #[test]
    fn build_prompt_respects_char_budget() {
        let phrases: Vec<String> = (0..50).map(|i| format!("word{:02}", i)).collect();
        let prompt = build_prompt_from_phrases(&phrases).expect("non-empty");
        assert!(
            prompt.chars().count() <= PROMPT_CHAR_BUDGET,
            "prompt length {} exceeds budget {}",
            prompt.chars().count(),
            PROMPT_CHAR_BUDGET
        );
        assert!(prompt.ends_with('.'));
    }

    #[test]
    fn build_prompt_includes_first_entries_when_truncating_in_order() {
        let phrases: Vec<String> = (0..100).map(|i| format!("entry{:03}", i)).collect();
        let prompt = build_prompt_from_phrases(&phrases).expect("non-empty");
        assert!(prompt.contains("entry000"));
        assert!(prompt.contains("entry001"));
        assert!(!prompt.contains("entry099"));
    }

    #[test]
    fn split_pcm_by_duration_keeps_default_as_single_chunk() {
        let pcm = vec![0u8; 96_000];
        assert_eq!(split_pcm_by_duration(&pcm, None), vec![pcm.as_slice()]);
    }

    #[test]
    fn split_pcm_by_duration_uses_sample_boundaries() {
        let pcm = vec![0u8; 32_000 * 65];
        let chunks = split_pcm_by_duration(&pcm, Some(30_000));

        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 32_000 * 30);
        assert_eq!(chunks[1].len(), 32_000 * 30);
        assert_eq!(chunks[2].len(), 32_000 * 5);
    }

    #[test]
    fn split_pcm_by_duration_cuts_in_a_pause_and_loses_nothing() {
        let mut pcm: Vec<u8> = std::iter::repeat_n([0x40u8, 0x1f], 16_000 * 65)
            .flatten()
            .collect();
        let pause = 32_000 * 28..32_000 * 29;
        pcm[pause.clone()].fill(0);

        let chunks = split_pcm_by_duration(&pcm, Some(30_000));

        assert!(pause.contains(&chunks[0].len()), "{}", chunks[0].len());
        assert!(chunks.iter().all(|chunk| chunk.len() <= 32_000 * 30));
        assert_eq!(chunks.concat(), pcm);
    }

    #[test]
    fn long_groq_recording_chunks_fit_the_25_mb_upload_limit() {
        let pcm = vec![0u8; 32_000 * 1023];
        let limit = crate::provider_rules::batch_asr_chunk_limit_ms(
            "groq",
            crate::provider_rules::AdvancedAsrConfig::default(),
        );

        let chunks = split_pcm_by_duration(&pcm, limit);

        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|chunk| chunk.len() + 44 < 25_000_000));
    }

    #[test]
    fn split_pcm_by_duration_zero_limit_falls_back_to_single_chunk() {
        let pcm = vec![0u8; 96_000];
        assert_eq!(split_pcm_by_duration(&pcm, Some(0)), vec![pcm.as_slice()]);
    }

    #[test]
    fn transcription_url_accepts_base_audio_or_full_endpoint() {
        assert_eq!(
            transcription_url("https://open.bigmodel.cn/api/paas/v4", None).unwrap(),
            "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions"
        );
        assert_eq!(
            transcription_url("https://open.bigmodel.cn/api/paas/v4/audio", None).unwrap(),
            "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions"
        );
        assert_eq!(
            transcription_url(
                "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions",
                None
            )
            .unwrap(),
            "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions"
        );
        assert_eq!(
            transcription_url(
                "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions?api-version=2026-01-01",
                None
            )
            .unwrap(),
            "https://open.bigmodel.cn/api/paas/v4/audio/transcriptions?api-version=2026-01-01"
        );
        assert_eq!(
            transcription_url("https://api.minimaxi.com/v1", None).unwrap(),
            "https://api.minimaxi.com/v1/speech_to_text"
        );
        assert_eq!(
            transcription_url("https://api.minimax.chat/v1", None).unwrap(),
            "https://api.minimax.chat/v1/speech_to_text"
        );
        assert_eq!(
            transcription_url("https://custom-proxy.com/v1/speech_to_text", None).unwrap(),
            "https://custom-proxy.com/v1/speech_to_text"
        );
        assert_eq!(
            transcription_url("https://custom-proxy.com/v1", Some("/speech_to_text")).unwrap(),
            "https://custom-proxy.com/v1/speech_to_text"
        );
        assert_eq!(
            transcription_url(
                "https://custom-proxy.com/v1/speech_to_text",
                Some("/speech_to_text")
            )
            .unwrap(),
            "https://custom-proxy.com/v1/speech_to_text"
        );
    }

    #[test]
    fn minimax_routing_does_not_capture_unrelated_custom_endpoints() {
        for endpoint in [
            "https://notminimaxi.com/v1",
            "https://minimax.proxy.example/v1",
            "https://proxy.example/minimax/v1",
        ] {
            assert_eq!(
                transcription_url(endpoint, None).unwrap(),
                format!("{endpoint}/audio/transcriptions")
            );
        }
        assert_eq!(
            transcription_url(
                "https://proxy.example/v1/audio/transcriptions",
                Some("/speech_to_text")
            )
            .unwrap(),
            "https://proxy.example/v1/speech_to_text"
        );
    }

    #[test]
    fn join_transcript_chunks_skips_empty_chunks() {
        let chunks = vec![" hello ".to_string(), "".to_string(), "world".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "hello world");
    }

    #[test]
    fn join_transcript_chunks_keeps_cjk_together() {
        let chunks = vec!["你好".to_string(), "世界".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "你好世界");
    }

    #[test]
    fn join_transcript_chunks_separates_mixed_script_boundaries() {
        let chunks = vec!["中文".to_string(), "English".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "中文 English");

        let chunks = vec!["OpenLess".to_string(), "中文".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "OpenLess 中文");
    }

    #[test]
    fn join_transcript_chunks_handles_punctuation_boundaries() {
        let chunks = vec!["hello,".to_string(), "world".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "hello, world");

        let chunks = vec!["hello".to_string(), ",".to_string(), "world".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "hello, world");

        let chunks = vec!["foo.".to_string(), "bar".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "foo. bar");

        let chunks = vec!["(".to_string(), "hello".to_string(), ")".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "(hello)");
    }

    #[test]
    fn join_transcript_chunks_handles_cjk_punctuation_boundaries() {
        let chunks = vec!["你好".to_string(), "，世界".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "你好，世界");

        let chunks = vec!["中文".to_string(), "。".to_string(), "下一句".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "中文。下一句");

        let chunks = vec!["他说".to_string(), "：".to_string(), "你好".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "他说：你好");

        let chunks = vec!["中文。".to_string(), "OpenAI".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "中文。 OpenAI");

        let chunks = vec!["「".to_string(), "中文".to_string(), "」".to_string()];
        assert_eq!(join_transcript_chunks(&chunks), "「中文」");
    }

    #[test]
    fn extract_confident_text_drops_hallucinated_segment() {
        let json = serde_json::json!({
            "text": "本当の発話 幻聴",
            "segments": [
                {"text": "本当の発話", "no_speech_prob": 0.01, "avg_logprob": -0.2, "compression_ratio": 1.2},
                {"text": "幻聴", "no_speech_prob": 0.9, "avg_logprob": -0.8, "compression_ratio": 1.1},
            ]
        });
        assert_eq!(extract_confident_text(&json), "本当の発話");
    }

    #[test]
    fn extract_confident_text_keeps_all_confident_segments() {
        let json = serde_json::json!({
            "text": "ignored",
            "segments": [
                {"text": "前半", "no_speech_prob": 0.0, "avg_logprob": -0.1, "compression_ratio": 1.0},
                {"text": "後半", "no_speech_prob": 0.0, "avg_logprob": -0.2, "compression_ratio": 1.0},
            ]
        });
        assert_eq!(extract_confident_text(&json), "前半後半");
    }

    #[test]
    fn extract_confident_text_falls_back_to_text_without_segments() {
        let json = serde_json::json!({ "text": "  素の文字起こし  " });
        assert_eq!(extract_confident_text(&json), "素の文字起こし");
    }

    #[test]
    fn extract_confident_text_missing_metrics_keeps_segment() {
        let json = serde_json::json!({
            "text": "x",
            "segments": [ {"text": "保留される"} ]
        });
        assert_eq!(extract_confident_text(&json), "保留される");
    }

    #[test]
    fn placeholder_heading_detects_pure_hash_runs_only() {
        assert!(is_placeholder_heading("#"));
        assert!(is_placeholder_heading("##"));
        assert!(is_placeholder_heading("###"));
        assert!(is_placeholder_heading("  ##  "));
        assert!(!is_placeholder_heading("C#"));
        assert!(!is_placeholder_heading("# 你好"));
        assert!(!is_placeholder_heading("#hash"));
        assert!(!is_placeholder_heading(""));
        assert!(!is_placeholder_heading("   "));
    }

    #[tokio::test]
    async fn single_placeholder_chunk_transcribes_to_empty() {
        for text in ["#", "##", "###"] {
            let (base_url, server) = start_whisper_test_server(vec![text]);
            let asr = WhisperBatchASR::new(
                "key".to_string(),
                base_url,
                "model".to_string(),
                None,
                None,
                false,
            );
            let pcm = vec![0u8; 32_000 * 2];
            asr.consume_pcm_chunk(&pcm);

            let transcript = asr.transcribe().await.unwrap();
            assert_eq!(transcript.text, "");
            server.join().unwrap();
        }
    }

    #[tokio::test]
    async fn placeholder_chunk_is_dropped_when_joining() {
        let (base_url, server) = start_whisper_test_server(vec!["你好", "#", "世界"]);
        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "model".to_string(),
            None,
            Some(30_000),
            false,
        );
        let pcm = vec![0u8; 32_000 * 65];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "你好世界");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn all_placeholder_chunks_transcribe_to_empty() {
        let (base_url, server) = start_whisper_test_server(vec!["#", "##", "###"]);
        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "model".to_string(),
            None,
            Some(30_000),
            false,
        );
        let pcm = vec![0u8; 32_000 * 65];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn transcribe_posts_single_request_without_chunk_limit() {
        let (base_url, server) = start_whisper_test_server(vec!["one"]);
        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "model".to_string(),
            None,
            None,
            false,
        );
        let pcm = vec![0u8; 32_000 * 65];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();

        assert_eq!(transcript.text, "one");
        assert_eq!(transcript.duration_ms, 65_000);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn transcribe_splits_requests_when_chunk_limit_is_set() {
        let (base_url, server) = start_whisper_test_server(vec!["你好", "world", "尾"]);
        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "model".to_string(),
            None,
            Some(30_000),
            false,
        );
        let pcm = vec![0u8; 32_000 * 65];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();

        assert_eq!(transcript.text, "你好 world 尾");
        assert_eq!(transcript.duration_ms, 65_000);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn openrouter_format_posts_json_with_base64_audio() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            let lower = request_text.to_ascii_lowercase();
            assert!(request_text.starts_with("POST /audio/transcriptions HTTP/1.1"));
            assert!(lower.contains("content-type: application/json"));
            assert!(lower.contains("authorization: bearer key"));
            assert!(request_text.contains("input_audio"));
            assert!(request_text.contains(r#""format":"wav""#));
            assert!(!lower.contains("multipart/form-data"));
            write_json_response(&mut stream, r#"{"text":"openrouter ok"}"#);
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "openai/whisper-large-v3-turbo".to_string(),
            None,
            None,
            false,
        )
        .with_request_format(AsrRequestFormat::OpenRouterJson);
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "openrouter ok");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn deepseek_sends_only_wav_file_to_tools_asr() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_http_request(&mut stream);
            let text = String::from_utf8_lossy(&request);
            assert!(text.starts_with("POST /v1/tools/asr HTTP/1.1"));
            assert!(text
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key"));
            assert!(text.contains("name=\"file\""));
            for field in ["model", "prompt", "language", "response_format"] {
                assert!(!text.contains(&format!("name=\"{field}\"")));
            }
            assert!(text.contains("RIFF"));
            write_json_response(
                &mut stream,
                r#"{"text":"Shanghai weather","duration_ms":1000}"#,
            );
        });
        let asr = WhisperBatchASR::new(
            "test-key".into(),
            format!("http://{addr}/v1"),
            "deepseek-asr".into(),
            Some("private hotwords".into()),
            Some(120_000),
            true,
        )
        .with_request_format(AsrRequestFormat::DeepSeek)
        .with_endpoint_path("/tools/asr");
        asr.consume_pcm_chunk(&vec![0; 32_000]);
        assert_eq!(asr.transcribe().await.unwrap().text, "Shanghai weather");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn zenmux_format_posts_json_with_language_and_itn() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            let lower = request_text.to_ascii_lowercase();
            assert!(request_text.starts_with("POST /audio/transcriptions HTTP/1.1"));
            assert!(lower.contains("content-type: application/json"));
            assert!(lower.contains("authorization: bearer key"));
            assert!(request_text.contains("input_audio"));
            assert!(request_text.contains(r#""format":"wav""#));
            assert!(request_text.contains(r#""language":"zh""#));
            assert!(request_text.contains(r#""enable_itn":true"#));
            assert!(!lower.contains("multipart/form-data"));
            write_json_response(&mut stream, r#"{"text":"zenmux ok"}"#);
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "qwen/qwen3-asr-flash".to_string(),
            None,
            Some(30_000),
            false,
        )
        .with_request_format(AsrRequestFormat::ZenMuxJson)
        .with_language(Some("zh".to_string()))
        .with_enable_itn(true);
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "zenmux ok");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn zenmux_format_omits_language_when_unset_and_sends_false_itn() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            assert!(request_text.contains(r#""enable_itn":false"#));
            assert!(!request_text.contains(r#""language""#));
            write_json_response(&mut stream, r#"{"text":"zenmux no-lang ok"}"#);
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "qwen/qwen3-asr-flash".to_string(),
            None,
            None,
            false,
        )
        .with_request_format(AsrRequestFormat::ZenMuxJson)
        .with_language(None)
        .with_enable_itn(false);
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "zenmux no-lang ok");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn empty_api_key_omits_authorization_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            assert!(request_text.starts_with("POST /audio/transcriptions HTTP/1.1"));
            assert!(!request_text.to_ascii_lowercase().contains("authorization:"));
            write_json_response(&mut stream, r#"{"text":"no-auth ok"}"#);
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            String::new(),
            base_url,
            "qwen3-asr".to_string(),
            None,
            None,
            false,
        );
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "no-auth ok");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn hotwords_sent_as_json_array_field_without_prompt() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            assert!(request_text.starts_with("POST /audio/transcriptions HTTP/1.1"));
            assert!(request_text.contains(r#"name="hotwords""#));
            assert!(request_text.contains(r#"["阶跃星辰","OpenLess"]"#));
            assert!(!request_text.contains(r#"name="prompt""#));
            write_json_response(&mut stream, r#"{"text":"hotwords ok"}"#);
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "stepaudio-2.5-asr".to_string(),
            None,
            None,
            false,
        )
        .with_hotwords(vec![
            "阶跃星辰".to_string(),
            "   ".to_string(),
            "OpenLess".to_string(),
        ]);
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "hotwords ok");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn gpt_transcribe_sends_keywords_as_repeated_fields_without_verbose_json() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "timed out waiting for ASR test request"
                        );
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) => panic!("accept ASR test request failed: {err}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let request = read_http_request(&mut stream);
            let request_text = String::from_utf8_lossy(&request);
            assert_eq!(request_text.matches(r#"name="keywords[]""#).count(), 2);
            assert!(request_text.contains("OpenLess"));
            assert!(request_text.contains("Access Token"));
            assert!(!request_text.contains("<bad>"));
            assert!(!request_text.contains("verbose_json"));
            assert!(!request_text.contains(r#"name="hotwords""#));
            assert!(!request_text.contains(r#"name="prompt""#));
            write_json_response(
                &mut stream,
                r#"{"text":"先获取 Access Token","languages":[{"code":"zh"}]}"#,
            );
        });
        let base_url = format!("http://{}", addr);

        let mut asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "gpt-transcribe".to_string(),
            None,
            None,
            false,
        )
        .with_keywords(vec![
            "OpenLess".to_string(),
            " ".to_string(),
            "<bad>".to_string(),
            "OpenLess".to_string(),
            "Access Token".to_string(),
        ]);
        let (report, read) = crate::asr::hotword_trace::fixture("whisper", 5);
        asr.hotword_report = Some(report);
        assert!(read().is_empty());
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "先获取 Access Token");
        let rows = read();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].fields[0].name, "keywords[]");
        assert_eq!(rows[0].fields[0].words, ["OpenLess", "Access Token"]);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn gpt_transcribe_retries_without_rejected_languages_hint() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            for attempt in 0..2 {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                Instant::now() < deadline,
                                "timed out waiting for ASR test request"
                            );
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(err) => panic!("accept ASR test request failed: {err}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let request = read_http_request(&mut stream);
                let request_text = String::from_utf8_lossy(&request);
                let language_fields = request_text.matches(r#"name="languages[]""#).count();
                if attempt == 0 {
                    assert_eq!(language_fields, 2);
                    let body =
                        r#"{"error":{"message":"Unsupported language code","param":"languages"}}"#;
                    write!(
                        stream,
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                } else {
                    assert_eq!(language_fields, 0);
                    write_json_response(&mut stream, r#"{"text":"retry ok"}"#);
                }
            }
        });
        let base_url = format!("http://{}", addr);

        let asr = WhisperBatchASR::new(
            "key".to_string(),
            base_url,
            "gpt-transcribe".to_string(),
            None,
            None,
            false,
        )
        .with_languages(vec!["zh".to_string(), "en".to_string()]);
        let pcm = vec![0u8; 32_000 * 2];
        asr.consume_pcm_chunk(&pcm);

        let transcript = asr.transcribe().await.unwrap();
        assert_eq!(transcript.text, "retry ok");
        server.join().unwrap();
    }

    fn start_whisper_test_server(texts: Vec<&'static str>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            for text in texts {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                Instant::now() < deadline,
                                "timed out waiting for ASR test request"
                            );
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(err) => panic!("accept ASR test request failed: {err}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let request = read_http_request(&mut stream);
                let request_text = String::from_utf8_lossy(&request);
                let request_text_lower = request_text.to_ascii_lowercase();
                assert!(request_text.starts_with("POST /audio/transcriptions HTTP/1.1"));
                assert!(request_text_lower.contains("authorization: bearer key"));
                assert!(request_text.contains("model"));
                write_json_response(&mut stream, &format!(r#"{{"text":"{}"}}"#, text));
            }
        });
        (format!("http://{}", addr), server)
    }

    fn read_http_request(stream: &mut TcpStream) -> Vec<u8> {
        let mut buf = [0u8; 8192];
        let mut request = Vec::new();
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
            let Some(header_end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let header_text = String::from_utf8_lossy(&request[..header_end + 4]);
            let content_length = header_text
                .lines()
                .find_map(|line| {
                    line.strip_prefix("content-length:")
                        .or_else(|| line.strip_prefix("Content-Length:"))
                })
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if request.len() >= header_end + 4 + content_length {
                break;
            }
        }
        request
    }

    fn write_json_response(stream: &mut TcpStream, body: &str) {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    }
}
