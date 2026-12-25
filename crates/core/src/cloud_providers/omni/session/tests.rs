use std::sync::Arc;

use parking_lot::Mutex;

use crate::cloud_providers::tests::{write_channel_secret, IgnoreEngineProgressSink};
use crate::credentials::{
    CredentialNamespace, CredentialStore, OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT,
};
use crate::dictation_context::{DictationAudioSource, DictationContext};
use crate::errors::{BackendError, BackendErrorCode};
use crate::ports::{
    AudioRecorder, DictationEngine, EngineFailureStage, EngineProgress, EngineProgressSink,
    EngineResult,
};
use crate::types::SessionId;
use crate::{InMemoryCredentialStore, ProviderInvocation};

use super::*;

#[tokio::test]
async fn duplicate_omni_start_is_busy_and_keeps_the_original_external_audio_route() {
    let store = Arc::new(InMemoryCredentialStore::default());
    write_channel_secret(
        store.as_ref(),
        CredentialNamespace::Omni,
        "openai",
        OMNI_API_KEY_ACCOUNT,
        "omni-secret",
    )
    .await;
    let credentials: Arc<dyn CredentialStore> = store;
    let recorder: Arc<dyn AudioRecorder> = Arc::new(crate::testing::FixtureAudioRecorder::new(
        Vec::new(),
        Vec::new(),
    ));
    let engine = SharedOmniDictationEngine::new(credentials, recorder);
    let session_id = SessionId::new();
    let mut omni = ProviderInvocation::new("openai", "openai");
    omni.model = Some("gpt-4o-audio-preview".to_string());
    let context = DictationContext {
        audio_source: DictationAudioSource::External,
        pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
        omni,
        ..DictationContext::default()
    };
    let context = Arc::new(context);
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);
    engine
        .start(session_id, Arc::clone(&context), Arc::clone(&progress))
        .await
        .unwrap();
    let error = engine
        .start(session_id, context, progress)
        .await
        .expect_err("duplicate Omni start must be rejected");
    assert_eq!(error.code, BackendErrorCode::Busy);
    engine.feed_audio(session_id, &[0, 0]).unwrap();
    engine.cancel(session_id).await.unwrap();
}

#[derive(Default)]
struct ObservedPolishDeltas(Mutex<Vec<crate::PolishDelta>>);
impl EngineProgressSink for ObservedPolishDeltas {
    fn publish(
        &self,
        _session_id: SessionId,
        progress: EngineProgress,
    ) -> Result<(), BackendError> {
        if let EngineProgress::PolishDelta(delta) = progress {
            self.0.lock().push(delta);
        }
        Ok(())
    }
}
fn speech_pcm() -> Vec<u8> {
    (0..8_000)
        .flat_map(|index| {
            let phase = index as f64 * 2.0 * std::f64::consts::PI * 220.0 / 16_000.0;
            ((phase.sin() * 8_000.0) as i16).to_le_bytes()
        })
        .collect()
}
#[tokio::test]
async fn omni_dictation_without_speech_fails_without_a_request() {
    let endpoint = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}/v1", listener.local_addr().unwrap())
    };
    let store = Arc::new(InMemoryCredentialStore::default());
    for (account, value) in [
        (OMNI_API_KEY_ACCOUNT, "omni-secret"),
        (OMNI_ENDPOINT_ACCOUNT, endpoint.as_str()),
    ] {
        write_channel_secret(
            store.as_ref(),
            CredentialNamespace::Omni,
            "openai",
            account,
            value,
        )
        .await;
    }
    let credentials: Arc<dyn CredentialStore> = store;
    let recorder: Arc<dyn AudioRecorder> = Arc::new(crate::testing::FixtureAudioRecorder::new(
        Vec::new(),
        Vec::new(),
    ));
    let engine = SharedOmniDictationEngine::new(credentials, recorder);
    let mut omni = ProviderInvocation::new("openai", "openai");
    omni.model = Some("gpt-audio-1.5".to_string());
    let context = DictationContext {
        audio_source: DictationAudioSource::External,
        pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
        omni,
        ..DictationContext::default()
    };
    let progress: Arc<dyn EngineProgressSink> = Arc::new(IgnoreEngineProgressSink);
    let session_id = SessionId::new();
    engine
        .start(session_id, Arc::new(context), Arc::clone(&progress))
        .await
        .unwrap();
    engine.feed_audio(session_id, &vec![0; 32_000]).unwrap();
    let failure = engine.finish(session_id, progress).await.unwrap_err();
    assert!(failure.error.is_empty_transcript());
    assert_eq!(failure.stage, EngineFailureStage::Transcribing);
}
async fn run_openai_omni_dictation(
    translation: bool,
    deltas: &[&str],
) -> (EngineResult, Vec<crate::PolishDelta>, serde_json::Value) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut events = deltas
        .iter()
        .map(|delta| {
            let event = serde_json::json!({"choices": [{"delta": {"content": delta}}]});
            format!("data: {event}\n\n")
        })
        .collect::<String>();
    events.push_str("data: [DONE]\n\n");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buf = [0_u8; 4096];
        let body = loop {
            let read = socket.read(&mut buf).await.unwrap();
            assert_ne!(read, 0, "request ended before body");
            request.extend_from_slice(&buf[..read]);
            let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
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
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        socket.write_all(events.as_bytes()).await.unwrap();
        body
    });
    let store = Arc::new(InMemoryCredentialStore::default());
    for (account, value) in [
        (OMNI_API_KEY_ACCOUNT, "omni-secret"),
        (OMNI_ENDPOINT_ACCOUNT, endpoint.as_str()),
    ] {
        write_channel_secret(
            store.as_ref(),
            CredentialNamespace::Omni,
            "openai",
            account,
            value,
        )
        .await;
    }
    let credentials: Arc<dyn CredentialStore> = store;
    let recorder: Arc<dyn AudioRecorder> = Arc::new(crate::testing::FixtureAudioRecorder::new(
        Vec::new(),
        Vec::new(),
    ));
    let engine = SharedOmniDictationEngine::new(credentials, recorder);
    let mut omni = ProviderInvocation::new("openai", "openai");
    omni.model = Some("gpt-audio-1.5".to_string());
    let mut context = DictationContext {
        audio_source: DictationAudioSource::External,
        pipeline_mode: crate::shared_types::PipelineMode::Multimodal,
        omni,
        ..DictationContext::default()
    };
    context.polish.translation_active = translation;
    context.polish.translation_target_language = "English".into();
    let observed = Arc::new(ObservedPolishDeltas::default());
    let progress: Arc<dyn EngineProgressSink> = observed.clone();
    let session_id = SessionId::new();
    engine
        .start(session_id, Arc::new(context), Arc::clone(&progress))
        .await
        .unwrap();
    engine.feed_audio(session_id, &speech_pcm()).unwrap();
    let result = engine.finish(session_id, progress).await.unwrap();
    let published = observed.0.lock().clone();
    (result, published, server.await.unwrap())
}
#[tokio::test]
async fn omni_dictation_strips_json_and_xml_wrappers_end_to_end() {
    let (result, published, request) =
        run_openai_omni_dictation(false, &["{\"final", "_text\": \"你好\\n", "世界\"}"]).await;
    assert_eq!(result.polished_text, "你好\n世界");
    assert_eq!(result.raw_text, "你好\n世界");
    assert_eq!(result.polish_source, None);
    assert!(published.iter().all(|delta| delta.is_final));
    let system = request["messages"][0]["content"].as_str().unwrap();
    assert!(!system.contains("raw_transcript"));
    let (xml_result, xml_published, _) = run_openai_omni_dictation(
        false,
        &["<raw_transcript>\n你好，", "世界。\n</raw_transcript>"],
    )
    .await;
    assert_eq!(xml_result.polished_text, "你好，世界。");
    assert!(xml_published.iter().all(|delta| delta.is_final));
}
#[tokio::test]
async fn omni_translation_streams_and_inserts_only_the_target_section() {
    use crate::prompt_compose::{POLISH_TRANSLATE_SRC_MARKER, POLISH_TRANSLATE_TGT_MARKER};
    let reply =
        format!("{POLISH_TRANSLATE_SRC_MARKER}\n你好。\n{POLISH_TRANSLATE_TGT_MARKER}\nHello.");
    let (head, tail) = reply.split_at(reply.len() - 4);
    let (result, published, _) = run_openai_omni_dictation(true, &[head, tail]).await;
    assert_eq!(result.polished_text, "Hello.");
    assert_eq!(result.polish_source.as_deref(), Some("你好。"));
    assert_eq!(result.raw_text, "你好。");
    let streamed = published
        .iter()
        .filter(|delta| !delta.is_final)
        .map(|delta| delta.text.as_str())
        .collect::<String>();
    assert_eq!(streamed, "Hello.");
}
