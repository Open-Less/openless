//! Shared cloud provider construction and session lifecycle.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::credentials::{CredentialKey, CredentialNamespace, CredentialStore};
use crate::errors::{BackendError, BackendErrorCode};
use crate::polish::LLMError;
use crate::polish_strategy::{PolishRequestOverrides, ReasoningEffort};
use crate::types::SessionId;

mod auxiliary_qa;
mod omni;
mod polish;
mod transcription;

pub use openless_domain::channel::{
    SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES, SHARED_OMNI_PROVIDER_TYPES,
};
pub use auxiliary_qa::{answer_qa_with_context, SharedAuxiliaryTextPolisher};
pub use omni::{validate_shared_omni_provider, SharedOmniDictationEngine};
pub(crate) use omni::{
    attach_omni_usage_for_context, build_omni_provider_with_task_spawner,
    complete_omni_instruction_from_wav, is_omni_provider_configured, polish_with_omni_text,
    retranscribe_omni_dictation_from_wav,
};
#[cfg(test)]
pub(crate) use omni::omni_prompts_for_context;
pub use polish::SharedCloudTextPolisher;
pub(crate) use polish::{build_cloud_channel_provider, CloudPolisherProvider};
pub use transcription::SharedCloudTranscriptionEngine;
pub(crate) use transcription::asr_channel_configured;

async fn read_channel_credential(
    credentials: &dyn CredentialStore,
    namespace: CredentialNamespace,
    channel_id: &str,
    account: &str,
) -> Result<Option<String>, BackendError> {
    let key = CredentialKey::new(namespace, Some(channel_id.to_string()), account)?;
    credentials
        .read(key)
        .await
        .map(|value| value.map(crate::SecretValue::into_exposed))
}

fn require_configured(value: &str, label: &str) -> Result<(), BackendError> {
    if value.trim().is_empty() {
        Err(credential_missing(label))
    } else {
        Ok(())
    }
}

fn credential_missing(label: &str) -> BackendError {
    BackendError::new(
        BackendErrorCode::Provider,
        format!("{label} is not configured"),
    )
}

fn non_blank_owned(value: String) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn map_asr_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::Provider,
        format!("ASR provider failed: {error}"),
    )
}

#[derive(Default)]
struct ProviderCancellation {
    cancelled: AtomicBool,
    notify: tokio::sync::Notify,
}

impl ProviderCancellation {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

struct PolishRegistration {
    session_id: SessionId,
    cancellation: Arc<ProviderCancellation>,
    active: Arc<Mutex<HashMap<SessionId, Arc<ProviderCancellation>>>>,
}

impl Drop for PolishRegistration {
    fn drop(&mut self) {
        let mut active = self.active.lock();
        if active
            .get(&self.session_id)
            .is_some_and(|current| Arc::ptr_eq(current, &self.cancellation))
        {
            active.remove(&self.session_id);
        }
    }
}

fn overrides_reasoning_effort(
    overrides: Option<&PolishRequestOverrides>,
) -> Option<String> {
    overrides
        .and_then(|overrides| overrides.reasoning_effort)
        .map(|effort| match effort {
            ReasoningEffort::None => "none",
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        })
        .map(str::to_string)
}

fn overrides_thinking_enabled(
    default_thinking: bool,
    overrides: Option<&PolishRequestOverrides>,
) -> bool {
    overrides
        .and_then(|overrides| overrides.reasoning_effort)
        .map(|effort| !matches!(effort, ReasoningEffort::None))
        .unwrap_or(default_thinking)
}

pub fn parse_temperature(value: &str) -> Result<Option<f32>, BackendError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let temperature: f32 = value.parse().map_err(|_| {
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            "LLM temperature must be a number between 0 and 2",
        )
    })?;
    if !temperature.is_finite() || !(0.0..=2.0).contains(&temperature) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "LLM temperature must be a number between 0 and 2",
        ));
    }
    Ok(Some(temperature))
}

fn invalid_provider_endpoint() -> BackendError {
    BackendError::new(BackendErrorCode::Provider, "provider endpoint is invalid")
        .with_provider_reason("endpoint_invalid")
}

fn map_selection_provider_error(error: LLMError) -> BackendError {
    let input_too_large = match &error {
        LLMError::InvalidResponse { status, body }
            if matches!(status, 400 | 413 | 422) =>
        {
            let body = body.to_ascii_lowercase();
            *status == 413 || [
                "context_length_exceeded",
                "maximum context length",
                "context window",
                "input too long",
                "input_too_long",
                "input token count exceeds",
                "request_too_large",
            ].iter().any(|marker| body.contains(marker))
        }
        _ => false,
    };
    if input_too_large {
        let mut error = BackendError::new(BackendErrorCode::Provider, "selectionInputTooLarge");
        error.details = Some(serde_json::json!({"original_saved": true}));
        return error;
    }
    LLMError::into_backend(error)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::future::BoxFuture;
    use parking_lot::Mutex;

    use crate::credentials::{
        CredentialKey, CredentialNamespace, CredentialStore, OMNI_API_KEY_ACCOUNT,
    };
    use crate::dictation_context::{
        DictationAudioSource, DictationContext, ProviderInvocation,
    };
    use crate::errors::{BackendError, BackendErrorCode};
    use crate::ports::{
        ActiveRecording, AudioConsumer, AudioRecorder, DictationEngine, EngineProgress,
        EngineProgressSink, PendingAudioCapture, RecordingProgressSink, TextStreamChunk,
        TextStreamSink,
    };
    use crate::provider_rules::parse_extra_headers;
    use crate::types::SessionId;
    use crate::{InMemoryCredentialStore, SecretValue};

    use super::{parse_temperature, SharedOmniDictationEngine};

    pub(super) struct IgnoreTextStreamSink;

    impl TextStreamSink for IgnoreTextStreamSink {
        fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
            Ok(())
        }
    }

    pub(super) struct IgnoreEngineProgressSink;

    impl EngineProgressSink for IgnoreEngineProgressSink {
        fn publish(
            &self,
            _session_id: SessionId,
            _progress: EngineProgress,
        ) -> Result<(), BackendError> {
            Ok(())
        }
    }

    pub(super) async fn write_channel_secret(
        store: &InMemoryCredentialStore,
        namespace: CredentialNamespace,
        channel_id: &str,
        account: &str,
        value: &str,
    ) {
        store
            .write(
                CredentialKey::new(namespace, Some(channel_id.to_string()), account).unwrap(),
                SecretValue::new(value),
            )
            .await
            .unwrap();
    }

    /// Answers consecutive requests (one connection each) with `responses`; returns
    /// the endpoint and the JSON bodies received so far.
    pub(super) async fn serve_omni_responses(
        responses: Vec<(&'static str, &'static str)>,
    ) -> (
        String,
        Arc<Mutex<Vec<serde_json::Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&bodies);
        let server = tokio::spawn(async move {
            for (status, body) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0_u8; 8192];
                let json = loop {
                    let read = socket.read(&mut buf).await.unwrap();
                    assert_ne!(read, 0, "request ended before body");
                    request.extend_from_slice(&buf[..read]);
                    let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                    else {
                        continue;
                    };
                    let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length: usize = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|length| length.trim().parse().ok())
                        .unwrap();
                    if request.len() >= end + 4 + length {
                        break serde_json::from_slice::<serde_json::Value>(
                            &request[end + 4..end + 4 + length],
                        )
                        .unwrap();
                    }
                };
                received.lock().push(json);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (endpoint, bodies, server)
    }

    #[test]
    fn shared_provider_config_rejects_unsafe_headers_and_temperature() {
        assert_eq!(parse_temperature(" 0.3 ").unwrap(), Some(0.3));
        assert!(parse_temperature("NaN").is_err());
        assert!(parse_temperature("2.1").is_err());
        assert!(parse_extra_headers(r#"{"x-trace":"ok"}"#).is_ok());
        assert!(parse_extra_headers(r#"{"Authorization":"secret"}"#).is_err());
    }

    mod loopback_dictation;
    mod omni_startup;
}
