//! Integration check for Windows Sherpa-ONNX runtime & provider bindings.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use openless_core::AudioConsumer;
use openless_windows_lib::asr::local::{SherpaOnnxAsr, SherpaOnnxRuntime};

#[tokio::test]
async fn windows_sherpa_provider_reports_available_and_handles_empty_buffer() {
    let runtime = Arc::new(SherpaOnnxRuntime::new());
    let status = runtime.status_snapshot("sense-voice-small-zh").await;
    assert!(status.available);
    assert!(!status.runtime_ready);

    let provider = SherpaOnnxAsr::new(
        Arc::clone(&runtime),
        "sense-voice-small-zh".into(),
        PathBuf::from("unused"),
        Some("  ZH  ".into()),
    );
    assert_eq!(provider.language_hint(), Some("zh"));
    provider.consume_pcm_chunk(&[]);
    let result = provider.transcribe(Duration::from_secs(5)).await.unwrap();
    assert!(result.text.is_empty());
    assert_eq!(result.duration_ms, 0);
}
