//! Platform-neutral Sherpa-ONNX local ASR runtime, session state, and provider facade.
//!
//! Host platforms supply only the native recognizer construction and C-API bindings via
//! [`SherpaNativeBackend`], keeping lifecycle locking, diagnostics, chunk splitting,
//! serialized blocking decode, streaming delta emission, and worker orchestration in one place.

pub mod blocking_decode;
pub mod provider;
pub mod runtime;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;
use serde::Serialize;

pub use blocking_decode::run_serialized_decode;
pub use provider::{SherpaOnnxAsr, SherpaTokenHandler};
pub use runtime::{SherpaOnlineSession, SherpaOnnxRuntime, SherpaTokenEmission};

pub const PROVIDER_ID: &str = "sherpa-onnx-local";
pub const DEFAULT_MODEL_ALIAS: &str = "sense-voice-small-zh";
pub const DEFAULT_ONLINE_MODEL_ALIAS: &str = "zipformer-bilingual-zh-en-streaming";

pub type PrepareEngineFuture = Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>>;

pub trait SherpaOfflineRecognizer: Send + Sync + 'static {
    fn decode_samples(&self, samples: &[f32], language_hint: Option<&str>) -> Result<String>;
}

pub trait SherpaOnlineStream: Send + 'static {
    fn accept_waveform(&self, sample_rate: i32, samples: &[f32]);
    fn input_finished(&self);
    fn has_option(&self, key: &str) -> bool {
        let _ = key;
        false
    }
    fn set_option(&self, key: &str, value: &str) {
        let _ = (key, value);
    }
}

pub trait SherpaOnlineRecognizer: Send + Sync + 'static {
    type Stream: SherpaOnlineStream;

    fn create_stream(self: &Arc<Self>) -> Result<Self::Stream>;
    fn is_ready(&self, stream: &Self::Stream) -> bool;
    fn decode(&self, stream: &Self::Stream);
    fn get_result_text(&self, stream: &Self::Stream) -> Option<String>;
    fn is_endpoint(&self, stream: &Self::Stream) -> bool;
    fn reset(&self, stream: &Self::Stream);
}

pub trait SherpaNativeBackend: Send + Sync + 'static {
    type Offline: SherpaOfflineRecognizer;
    type Online: SherpaOnlineRecognizer;

    fn is_available(&self) -> bool;

    fn prepare_engine(&self) -> PrepareEngineFuture {
        Box::pin(async { Ok(()) })
    }

    fn create_offline(
        &self,
        alias: &str,
        family: crate::SherpaModelFamily,
        dir: &Path,
    ) -> Result<Self::Offline>;

    fn create_online(
        &self,
        alias: &str,
        family: crate::SherpaModelFamily,
        dir: &Path,
    ) -> Result<Self::Online>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SherpaPreparePhase {
    Runtime,
    Model,
    Load,
    Finished,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SherpaPrepareProgressPayload {
    pub phase: SherpaPreparePhase,
    pub model_alias: String,
    pub label: String,
    pub percent: Option<f64>,
    pub error: Option<String>,
}

impl SherpaPrepareProgressPayload {
    pub fn new(
        phase: SherpaPreparePhase,
        model_alias: impl Into<String>,
        label: impl Into<String>,
        percent: Option<f64>,
        error: Option<String>,
    ) -> Self {
        Self {
            phase,
            model_alias: model_alias.into(),
            label: label.into(),
            percent: percent.map(|value| value.clamp(0.0, 100.0)),
            error,
        }
    }

    pub fn failed(
        model_alias: impl Into<String>,
        label: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        Self::new(
            SherpaPreparePhase::Failed,
            model_alias,
            label,
            None,
            Some(error.into()),
        )
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SherpaRuntimeStatus {
    pub provider_id: String,
    pub available: bool,
    pub runtime_ready: bool,
    pub active_model: String,
    pub loaded_model_id: Option<String>,
    pub error: Option<String>,
    pub last_prepare_ms: Option<u64>,
    pub last_transcribe_ms: Option<u64>,
    pub last_audio_ms: Option<u64>,
    pub last_error: Option<String>,
}

impl SherpaRuntimeStatus {
    pub fn unavailable(active_model: String, error: impl Into<String>) -> Self {
        let error = error.into();
        Self {
            provider_id: PROVIDER_ID.into(),
            available: false,
            runtime_ready: false,
            active_model,
            loaded_model_id: None,
            error: Some(error.clone()),
            last_prepare_ms: None,
            last_transcribe_ms: None,
            last_audio_ms: None,
            last_error: Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_status_uses_provider_id() {
        let status = SherpaRuntimeStatus::unavailable("paraformer-zh".into(), "not ready");
        assert_eq!(status.provider_id, PROVIDER_ID);
        assert!(!status.available);
        assert!(!status.runtime_ready);
        assert_eq!(status.active_model, "paraformer-zh");
        assert_eq!(status.error.as_deref(), Some("not ready"));
        assert_eq!(status.last_error.as_deref(), Some("not ready"));
    }

    #[test]
    fn prepare_progress_payload_uses_expected_event_shape() {
        let payload = SherpaPrepareProgressPayload::new(
            SherpaPreparePhase::Model,
            "sense-voice-small-zh",
            "download model",
            Some(42.4),
            None,
        );
        let value = serde_json::to_value(payload).unwrap();
        assert_eq!(value["phase"], "model");
        assert_eq!(value["modelAlias"], "sense-voice-small-zh");
        assert_eq!(value["label"], "download model");
        assert_eq!(value["percent"], 42.4);
        assert_eq!(value["error"], serde_json::Value::Null);
    }
}
