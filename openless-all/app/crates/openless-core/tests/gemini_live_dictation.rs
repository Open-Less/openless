//! Production engine coverage for Gemini Live previews, finalization, and cancellation.

use std::future::{pending, Future};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures_util::{future::BoxFuture, SinkExt, StreamExt};
use openless_core::asr::gemini_live::MODEL;
use openless_core::credentials::{
    CredentialNamespace, ASR_API_KEY_ACCOUNT, ASR_ENDPOINT_ACCOUNT, ASR_MODEL_ACCOUNT,
    OMNI_API_KEY_ACCOUNT, OMNI_ENDPOINT_ACCOUNT, OMNI_MODEL_ACCOUNT,
};
use openless_core::shared_types::PipelineMode;
use openless_core::testing::{FixtureAudioRecorder, FixtureTextInserter};
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendConfig, BackendDependencies,
    BackendError, BackendErrorCode, BackendEventKind, CredentialKey, CredentialStore,
    DictationAudioSource, DictationContext, DictationEngine, DictationInsertStatus, DictationPhase,
    EngineProgress, EngineProgressSink, InMemoryCredentialStore, InsertOutcome,
    NoopSettingsRuntime, OpenLessBackend, ProviderInvocation, RecordingProgressSink, SecretValue,
    SessionId, SettingsUpdateOptions, SharedCloudTranscriptionEngine, SharedOmniDictationEngine,
    TextStreamChunk, TextStreamSink, TranscriptDelta, TranscriptionEngine,
};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

const API_KEY: &str = "gemini-engine-test-key";
const ASR_CHANNEL: &str = "gemini-live-test-channel";
const DRAFT_ONE: &str = "Meet on Tuesday";
const DRAFT_TWO: &str = "Meet on Tuesday, sorry, Wednesday";
const VERBATIM: &str = "Meet on Tuesday, sorry, Wednesday.";
const SMART: &str = "Meet on Wednesday.";
type ServerSocket = WebSocketStream<TcpStream>;
type ProgressReceiver = mpsc::UnboundedReceiver<(SessionId, EngineProgress)>;

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("Gemini Live engine test stalled")
}

fn pcm() -> Vec<u8> {
    vec![42; 3_200]
}

async fn credentials(endpoint: &str, smart: bool) -> Arc<InMemoryCredentialStore> {
    provider_credentials(endpoint, smart, ASR_CHANNEL).await
}

async fn provider_credentials(
    endpoint: &str,
    smart: bool,
    asr_channel: &str,
) -> Arc<InMemoryCredentialStore> {
    let store = Arc::new(InMemoryCredentialStore::default());
    let (namespace, provider, accounts) = if smart {
        (
            CredentialNamespace::Omni,
            "gemini",
            [
                OMNI_API_KEY_ACCOUNT,
                OMNI_ENDPOINT_ACCOUNT,
                OMNI_MODEL_ACCOUNT,
            ],
        )
    } else {
        (
            CredentialNamespace::Asr,
            asr_channel,
            [ASR_API_KEY_ACCOUNT, ASR_ENDPOINT_ACCOUNT, ASR_MODEL_ACCOUNT],
        )
    };
    for (account, value) in accounts.into_iter().zip([API_KEY, endpoint, MODEL]) {
        store
            .write(
                CredentialKey::new(namespace, Some(provider.to_owned()), account).unwrap(),
                SecretValue::new(value),
            )
            .await
            .unwrap();
    }
    store
}

fn context(smart: bool) -> Arc<DictationContext> {
    let mut context = DictationContext::default();
    context.audio_source = DictationAudioSource::External;
    context.asr = ProviderInvocation::new(ASR_CHANNEL, "gemini");
    context.asr.language = Some("en".to_owned());
    context.omni = ProviderInvocation::for_provider("gemini");
    context.polish.working_languages = vec!["en".to_owned()];
    context.polish.hotwords = vec!["OpenLess".to_owned()];
    context.polish.style_system_prompt = "A style prompt must not reach transcription".to_owned();
    if smart {
        context.pipeline_mode = PipelineMode::Multimodal;
    }
    Arc::new(context)
}

async fn endpoint() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1beta", listener.local_addr().unwrap());
    (listener, endpoint)
}

struct CheckCredentials;

impl Callback for CheckCredentials {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        assert_eq!(request.headers()["x-goog-api-key"], API_KEY);
        assert!(request.uri().query().is_none());
        Ok(response)
    }
}

async fn accept_setup(listener: &TcpListener, mode: &str) -> ServerSocket {
    accept_setup_with_languages(listener, mode, &["en"]).await
}

async fn accept_setup_with_languages(
    listener: &TcpListener,
    mode: &str,
    languages: &[&str],
) -> ServerSocket {
    let (stream, _) = within(listener.accept()).await.unwrap();
    let mut socket = within(tokio_tungstenite::accept_hdr_async(
        stream,
        CheckCredentials,
    ))
    .await
    .unwrap();
    let setup = receive(&mut socket).await;
    assert_eq!(setup["setup"]["model"], format!("models/{MODEL}"));
    let transcription = &setup["setup"]["inputAudioTranscription"];
    assert_eq!(transcription["mode"], mode);
    assert_eq!(transcription["languageCodes"], json!(languages));
    assert_eq!(transcription["customVocabulary"], json!(["OpenLess"]));
    assert!(setup["setup"].get("systemInstruction").is_none());
    socket
}

async fn activate(socket: &mut ServerSocket) {
    socket
        .send(Message::binary(
            serde_json::to_vec(&json!({"setupComplete": {}})).unwrap(),
        ))
        .await
        .unwrap();
    assert_eq!(
        receive(socket).await,
        json!({"realtimeInput": {"activityStart": {}}})
    );
}

async fn receive(socket: &mut ServerSocket) -> Value {
    let message = within(socket.next()).await.unwrap().unwrap();
    match message {
        Message::Text(text) => serde_json::from_str(&text).unwrap(),
        Message::Binary(bytes) => serde_json::from_slice(&bytes).unwrap(),
        other => panic!("expected Gemini JSON, received {other:?}"),
    }
}

async fn preview(socket: &mut ServerSocket) {
    let audio = receive(socket).await;
    assert_eq!(
        audio["realtimeInput"]["audio"]["mimeType"],
        "audio/pcm;rate=16000"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(audio["realtimeInput"]["audio"]["data"].as_str().unwrap())
            .unwrap(),
        pcm()
    );
    for text in [DRAFT_ONE, DRAFT_TWO] {
        socket
            .send(Message::text(
                json!({"serverContent": {"interimInputTranscription": {"text": text}}}).to_string(),
            ))
            .await
            .unwrap();
    }
}

async fn finalize(socket: &mut ServerSocket, text: &str) {
    assert_eq!(
        receive(socket).await,
        json!({"realtimeInput": {"activityEnd": {}}})
    );
    socket
        .send(Message::binary(
            serde_json::to_vec(&json!({"serverContent": {
                "inputTranscription": {"text": text}, "generationComplete": true
            }}))
            .unwrap(),
        ))
        .await
        .unwrap();
}

async fn assert_closed(socket: &mut ServerSocket, listener: &TcpListener) {
    match within(socket.next()).await {
        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => {}
        other => panic!("engine retained or reused its Live connection: {other:?}"),
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "the engine opened a second connection instead of using the Live final result"
    );
}

struct TextEvents(mpsc::UnboundedSender<TextStreamChunk>);

impl TextStreamSink for TextEvents {
    fn publish(&self, chunk: TextStreamChunk) -> Result<(), BackendError> {
        self.0.send(chunk).unwrap();
        Ok(())
    }
}

struct ProgressEvents(mpsc::UnboundedSender<(SessionId, EngineProgress)>);

impl EngineProgressSink for ProgressEvents {
    fn publish(&self, session: SessionId, event: EngineProgress) -> Result<(), BackendError> {
        self.0.send((session, event)).unwrap();
        Ok(())
    }
}

struct RejectFinalization(ProgressEvents);

impl EngineProgressSink for RejectFinalization {
    fn publish(&self, session: SessionId, event: EngineProgress) -> Result<(), BackendError> {
        if matches!(event, EngineProgress::Stage(_)) {
            return Err(BackendError::new(
                BackendErrorCode::Internal,
                "test progress delivery failed",
            ));
        }
        self.0.publish(session, event)
    }
}

struct BlockingStopRecorder {
    stop_entered: Arc<Notify>,
}

impl AudioRecorder for BlockingStopRecorder {
    fn start(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        _: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let stop_entered = Arc::clone(&self.stop_entered);
        Box::pin(async move {
            consumer.consume_pcm_chunk(&pcm());
            Ok(Box::new(BlockingStopRecording { stop_entered }) as Box<dyn ActiveRecording>)
        })
    }
}

struct BlockingStopRecording {
    stop_entered: Arc<Notify>,
}

impl ActiveRecording for BlockingStopRecording {
    fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            self.stop_entered.notify_one();
            pending().await
        })
    }
}

async fn next_preview(events: &mut ProgressReceiver, session: SessionId) -> TranscriptDelta {
    within(async {
        loop {
            let (actual_session, event) = events.recv().await.unwrap();
            assert_eq!(actual_session, session);
            match event {
                EngineProgress::TranscriptDelta(delta) => return delta,
                EngineProgress::PolishDelta(_) => panic!("polish output arrived before stop"),
                _ => {}
            }
        }
    })
    .await
}

#[tokio::test]
async fn traditional_live_streams_replaceable_previews_then_returns_verbatim_final() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "VERBATIM").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        finalize(&mut socket, VERBATIM).await;
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedCloudTranscriptionEngine::new(credentials(&endpoint, false).await);
    let (sender, mut events) = mpsc::unbounded_channel();
    let session = within(engine.start(
        SessionId::new(),
        context(false),
        Arc::new(TextEvents(sender)),
    ))
    .await
    .unwrap();
    session.consume_pcm_chunk(&pcm());
    for text in [DRAFT_ONE, DRAFT_TWO] {
        assert_eq!(
            within(events.recv()).await.unwrap(),
            TextStreamChunk {
                text: text.to_owned(),
                offset: 0
            }
        );
    }
    let output = within(session.finish()).await.unwrap();
    assert_eq!(output.text, VERBATIM);
    assert_eq!(output.duration_ms, 100);
    let label = session.asr_call_label().unwrap();
    assert_eq!(label.provider, "gemini");
    assert_eq!(label.model.as_deref(), Some(MODEL));
    within(server).await.unwrap();
}

#[tokio::test]
async fn traditional_failure_exposes_only_authoritative_text() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "VERBATIM").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        finalize(&mut socket, VERBATIM).await;
        socket
            .send(Message::text(
                json!({"serverContent": {
                    "interimInputTranscription": {"text": "A trailing draft"}
                }})
                .to_string(),
            ))
            .await
            .unwrap();
        socket
            .send(Message::text(json!({"error": {"code": 429}}).to_string()))
            .await
            .unwrap();
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedCloudTranscriptionEngine::new(credentials(&endpoint, false).await);
    let (sender, _events) = mpsc::unbounded_channel();
    let session = within(engine.start(
        SessionId::new(),
        context(false),
        Arc::new(TextEvents(sender)),
    ))
    .await
    .unwrap();
    session.consume_pcm_chunk(&pcm());
    assert!(within(session.finish()).await.is_err());
    assert_eq!(
        session.confirmed_text_on_failure().as_deref(),
        Some(VERBATIM)
    );
    within(server).await.unwrap();
}

#[tokio::test]
async fn multimodal_live_previews_before_stop_and_uses_smart_final_without_a_second_call() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        finalize(&mut socket, SMART).await;
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(FixtureAudioRecorder::default()),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(ProgressEvents(sender));
    let session = SessionId::new();
    within(engine.start(session, context(true), progress.clone()))
        .await
        .unwrap();
    engine.feed_audio(session, &pcm()).unwrap();
    for text in [DRAFT_ONE, DRAFT_TWO] {
        let delta = next_preview(&mut events, session).await;
        assert_eq!(delta.text, text);
        assert_eq!(delta.offset, 0);
        assert!(!delta.is_final);
    }
    let result = within(engine.finish(session, progress)).await.unwrap();
    assert_eq!(result.polished_text, SMART);
    assert_eq!(result.raw_text, SMART);
    assert_eq!(result.duration_ms, 100);
    assert!(!result.polish_failed);
    let mut final_polishes = Vec::new();
    while let Ok((actual_session, event)) = events.try_recv() {
        assert_eq!(actual_session, session);
        if let EngineProgress::PolishDelta(delta) = event {
            final_polishes.push(delta);
        }
    }
    assert_eq!(final_polishes.len(), 1);
    assert_eq!(final_polishes[0].text, SMART);
    assert_eq!(final_polishes[0].offset, 0);
    assert!(final_polishes[0].is_final);
    within(server).await.unwrap();
}

async fn live_backend(
    endpoint: &str,
    smart: bool,
    stable: bool,
) -> (
    OpenLessBackend,
    Arc<FixtureTextInserter>,
    std::path::PathBuf,
) {
    let inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    let store = provider_credentials(endpoint, smart, "gemini").await;
    let recorder = Arc::new(FixtureAudioRecorder::new(vec![pcm()], Vec::new()));
    let dictation_engine: Arc<dyn DictationEngine> = if smart {
        Arc::new(SharedOmniDictationEngine::new(store.clone(), recorder))
    } else {
        Arc::new(openless_core::PipelineDictationEngine::new(
            recorder,
            Arc::new(SharedCloudTranscriptionEngine::new(store.clone())),
            Arc::new(openless_core::testing::FixtureTextPolisher::successful(
                "unused",
            )),
        ))
    };
    let data_dir = std::env::temp_dir().join(format!("openless-live-stop-{}", SessionId::new()));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            dictation_engine,
            credential_store: store,
            text_inserter: inserter.clone(),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let mut prefs = backend.get_preferences();
    if smart {
        prefs.multimodal_pipeline_enabled = true;
        prefs.pipeline_mode = PipelineMode::Multimodal;
        prefs.active_omni_provider = "gemini".to_owned();
    } else {
        prefs.pipeline_mode = PipelineMode::Traditional;
        prefs.active_asr_provider = "gemini".to_owned();
    }
    prefs.working_languages = vec!["en".to_owned()];
    prefs.stable_transcription_enabled = stable;
    backend
        .update_settings(prefs, SettingsUpdateOptions::STRICT, &NoopSettingsRuntime)
        .unwrap();
    backend.add_vocabulary("OpenLess".to_owned(), None).unwrap();
    backend.start().await.unwrap();
    (backend, inserter, data_dir)
}

#[tokio::test]
async fn stop_during_socket_rollover_inserts_and_archives_the_whole_recording_once() {
    use openless_core::testing::FixtureInsertionAction;

    let (listener, endpoint) = endpoint().await;
    let (sent, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        socket
            .send(Message::text(
                json!({"goAway": {"timeLeft": "50s"}}).to_string(),
            ))
            .await
            .unwrap();
        finalize(&mut socket, "First.").await;
        sent.send(()).unwrap();
        let mut next = accept_setup(&listener, "SMART").await;
        activate(&mut next).await;
        preview(&mut next).await;
        finalize(&mut next, "Second.").await;
        assert_closed(&mut next, &listener).await;
    });
    let (backend, inserter, data_dir) = live_backend(&endpoint, true, false).await;
    let session = within(backend.start_external_dictation()).await.unwrap();
    backend.feed_external_pcm(session, &pcm()).unwrap();
    within(received).await.unwrap();
    backend.feed_external_pcm(session, &pcm()).unwrap();
    let result = within(backend.stop_dictation_session(session))
        .await
        .unwrap();
    within(server).await.unwrap();
    assert_eq!(result.raw_text, "First. Second.");
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].duration_ms, Some(200));
    assert_eq!(history[0].final_text, "First. Second.");
    let inserted = inserter
        .actions()
        .into_iter()
        .filter_map(|action| match action {
            FixtureInsertionAction::Insert { text, .. } => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(inserted, ["First. Second."]);
    backend.shutdown().await.unwrap();
    drop(backend);
    std::fs::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn failed_live_history_keeps_only_confirmed_text_and_never_inserts_a_draft() {
    use openless_core::testing::FixtureInsertionAction;

    for (smart, stable, confirmed) in [
        (true, false, "Confirmed."),
        (true, true, "Confirmed."),
        (true, false, ""),
        (false, false, "Confirmed."),
        (false, false, ""),
    ] {
        let (listener, endpoint) = endpoint().await;
        let server = tokio::spawn(async move {
            let mut socket = if smart {
                accept_setup(&listener, "SMART").await
            } else {
                accept_setup_with_languages(&listener, "VERBATIM", &[]).await
            };
            activate(&mut socket).await;
            preview(&mut socket).await;
            assert_eq!(
                receive(&mut socket).await,
                json!({"realtimeInput": {"activityEnd": {}}})
            );
            if !confirmed.is_empty() {
                socket
                    .send(Message::text(
                        json!({"serverContent":{
                            "inputTranscription": {"text":confirmed}
                        }})
                        .to_string(),
                    ))
                    .await
                    .unwrap();
            }
            socket
                .send(Message::text(
                    json!({"serverContent":{
                        "interimInputTranscription":{"text":"Only a draft"}
                    }})
                    .to_string(),
                ))
                .await
                .unwrap();
            socket
                .send(Message::text(json!({"error":{"code":429}}).to_string()))
                .await
                .unwrap();
            assert_closed(&mut socket, &listener).await;
        });
        let (backend, inserter, data_dir) = live_backend(&endpoint, smart, stable).await;
        let session = within(backend.start_dictation()).await.unwrap();
        assert!(within(backend.stop_dictation_session(session))
            .await
            .is_err());
        within(server).await.unwrap();
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].error_code.as_deref(), Some("transcribeFailed"));
        assert_eq!(history[0].raw_transcript, confirmed);
        assert_eq!(history[0].duration_ms, Some(100));
        assert!(history[0].final_text.is_empty());
        assert!(inserter.actions().iter().all(|action| matches!(
            action,
            FixtureInsertionAction::Prepare(_) | FixtureInsertionAction::Cancel(_)
        )));
        backend.shutdown().await.unwrap();
        drop(backend);
        std::fs::remove_dir_all(data_dir).unwrap();
    }
}

async fn backend_finalizes_live_segments(
    segments: &'static [&'static str],
    completion_first: bool,
) {
    for microphone in [false, true] {
        let (listener, endpoint) = endpoint().await;
        let server = tokio::spawn(async move {
            let mut socket = accept_setup(&listener, "SMART").await;
            activate(&mut socket).await;
            preview(&mut socket).await;
            assert_eq!(
                receive(&mut socket).await,
                json!({"realtimeInput": {"activityEnd": {}}})
            );
            if segments.len() > 1 {
                socket
                    .send(Message::text(
                        json!({"serverContent": {
                            "interimInputTranscription": {"text": "Can we meet on Tuesday"}
                        }})
                        .to_string(),
                    ))
                    .await
                    .unwrap();
            }
            if completion_first {
                socket
                    .send(Message::text(
                        json!({"serverContent": {
                            "generationComplete": true, "turnComplete": true
                        }})
                        .to_string(),
                    ))
                    .await
                    .unwrap();
            }
            for (index, text) in segments.iter().enumerate() {
                socket
                    .send(Message::text(
                        json!({"serverContent": {
                            "inputTranscription": {"text": text},
                            "generationComplete": !completion_first && index + 1 == segments.len()
                        }})
                        .to_string(),
                    ))
                    .await
                    .unwrap();
            }
            assert_closed(&mut socket, &listener).await;
        });
        let (backend, _, data_dir) = live_backend(&endpoint, true, false).await;
        let mut events = backend.subscribe();
        let session = within(async {
            if microphone {
                backend.start_dictation().await
            } else {
                backend.start_external_dictation().await
            }
        })
        .await
        .unwrap();
        if !microphone {
            backend.feed_external_pcm(session, &pcm()).unwrap();
        }
        within(async {
            loop {
                if let BackendEventKind::TranscriptDelta(delta) = events.recv().await.unwrap().kind
                {
                    if delta.text == DRAFT_TWO {
                        break;
                    }
                }
            }
        })
        .await;
        let result = within(backend.stop_dictation_session(session))
            .await
            .unwrap();
        let expected = segments.join(" ");
        assert_eq!(result.raw_text, expected);
        assert_eq!(result.polished_text, expected);
        assert_eq!(result.inserted, DictationInsertStatus::Inserted);
        let mut polishing = false;
        let mut last_transcript = String::new();
        let mut finals = 0;
        let mut completed = false;
        while let Ok(event) = events.try_recv() {
            match event.kind {
                BackendEventKind::TranscriptDelta(delta) => {
                    assert!(!polishing, "Live previews must finish before Polishing");
                    last_transcript = delta.text;
                }
                BackendEventKind::DictationStateChanged(state)
                    if state.phase == DictationPhase::Polishing =>
                {
                    polishing = true;
                }
                BackendEventKind::PolishDelta(delta) => {
                    assert!(polishing);
                    assert!(delta.is_final);
                    assert_eq!(delta.text, expected);
                    finals += 1;
                }
                BackendEventKind::DictationCompleted(_) => completed = true,
                _ => {}
            }
        }
        assert_eq!(last_transcript, expected);
        assert_eq!(finals, 1);
        assert!(completed);
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].raw_transcript, expected);
        assert_eq!(history[0].final_text, expected);
        assert!(history[0].error_code.is_none());
        within(server).await.unwrap();
        backend.shutdown().await.unwrap();
        drop(events);
        drop(backend);
        std::fs::remove_dir_all(data_dir).unwrap();
    }
}

#[tokio::test]
async fn multimodal_backend_accepts_revised_final_after_stop() {
    backend_finalizes_live_segments(&[SMART], false).await;
}

#[tokio::test]
async fn multimodal_backend_preserves_multiple_final_segments_after_stop() {
    backend_finalizes_live_segments(
        &["Can we meet on Tuesday?", "Wednesday works better."],
        false,
    )
    .await;
}

#[tokio::test]
async fn multimodal_stable_mode_connects_after_stop_and_replays_pcm_for_smart_transcription() {
    let (listener, endpoint) = endpoint().await;
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(FixtureAudioRecorder::default()),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(ProgressEvents(sender));
    let session = SessionId::new();
    let mut stable_context = context(true);
    Arc::make_mut(&mut stable_context)
        .recording
        .transcribe_after_stop = true;
    within(engine.start(session, stable_context, progress.clone()))
        .await
        .unwrap();
    engine.feed_audio(session, &pcm()).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "stable transcription must keep audio local until recording stops"
    );
    while let Ok((actual_session, event)) = events.try_recv() {
        assert_eq!(actual_session, session);
        assert!(matches!(event, EngineProgress::RecordingLevel { .. }));
    }
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        finalize(&mut socket, SMART).await;
        assert_closed(&mut socket, &listener).await;
    });
    let result = within(engine.finish(session, progress)).await.unwrap();
    assert_eq!(result.polished_text, SMART);
    assert_eq!(result.duration_ms, 100);
    while let Ok((_, event)) = events.try_recv() {
        assert!(!matches!(event, EngineProgress::TranscriptDelta(_)));
    }
    within(server).await.unwrap();
}

#[tokio::test]
async fn stable_cancel_interrupts_setup_and_replay_without_publishing_drafts() {
    for during_setup in [true, false] {
        let (listener, endpoint) = endpoint().await;
        let (reached, ready) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut socket = accept_setup(&listener, "SMART").await;
            if !during_setup {
                activate(&mut socket).await;
                preview(&mut socket).await;
                assert_eq!(
                    receive(&mut socket).await,
                    json!({"realtimeInput":{"activityEnd":{}}})
                );
            }
            reached.send(()).unwrap();
            assert_closed(&mut socket, &listener).await;
        });
        let engine = SharedOmniDictationEngine::new(
            credentials(&endpoint, true).await,
            Arc::new(FixtureAudioRecorder::default()),
        );
        let (sender, mut events) = mpsc::unbounded_channel();
        let progress = Arc::new(ProgressEvents(sender));
        let session = SessionId::new();
        let mut stable = context(true);
        Arc::make_mut(&mut stable).recording.transcribe_after_stop = true;
        within(engine.start(session, stable, progress.clone()))
            .await
            .unwrap();
        engine.feed_audio(session, &pcm()).unwrap();
        let finishing = tokio::spawn(engine.finish(session, progress));
        within(ready).await.unwrap();
        within(engine.cancel(session)).await.unwrap();
        let failure = within(finishing).await.unwrap().unwrap_err();
        assert_eq!(failure.error.code, BackendErrorCode::Cancelled);
        assert!(failure.raw_text.is_none());
        while let Ok((_, event)) = events.try_recv() {
            assert!(!matches!(event, EngineProgress::TranscriptDelta(_)));
        }
        within(server).await.unwrap();
    }
}

#[tokio::test]
async fn multimodal_cancel_interrupts_delayed_setup_and_removes_the_session() {
    let (listener, endpoint) = endpoint().await;
    let (setup_seen, setup_received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        setup_seen.send(()).unwrap();
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(FixtureAudioRecorder::default()),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(ProgressEvents(sender));
    let session = SessionId::new();
    let starting = tokio::spawn(engine.start(session, context(true), progress.clone()));
    within(setup_received).await.unwrap();
    within(engine.cancel(session)).await.unwrap();
    let error = within(starting).await.unwrap().unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    assert_eq!(
        engine.feed_audio(session, &pcm()).unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        within(engine.finish(session, progress))
            .await
            .unwrap_err()
            .error
            .code,
        BackendErrorCode::InvalidState
    );
    assert!(events.try_recv().is_err());
    within(server).await.unwrap();
}

#[tokio::test]
async fn multimodal_cancel_closes_an_active_stream_without_promoting_the_draft() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(FixtureAudioRecorder::default()),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(ProgressEvents(sender));
    let session = SessionId::new();
    within(engine.start(session, context(true), progress.clone()))
        .await
        .unwrap();
    engine.feed_audio(session, &pcm()).unwrap();
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_ONE);
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_TWO);
    within(engine.cancel(session)).await.unwrap();
    assert_eq!(
        engine.feed_audio(session, &pcm()).unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        within(engine.finish(session, progress))
            .await
            .unwrap_err()
            .error
            .code,
        BackendErrorCode::InvalidState
    );
    within(server).await.unwrap();
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn multimodal_progress_failure_closes_live_connection_and_removes_the_session() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        assert_closed(&mut socket, &listener).await;
    });
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(FixtureAudioRecorder::default()),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(RejectFinalization(ProgressEvents(sender)));
    let session = SessionId::new();
    within(engine.start(session, context(true), progress.clone()))
        .await
        .unwrap();
    engine.feed_audio(session, &pcm()).unwrap();
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_ONE);
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_TWO);
    let failure = within(engine.finish(session, progress)).await.unwrap_err();
    assert_eq!(failure.error.code, BackendErrorCode::Internal);
    assert_eq!(failure.error.message, "test progress delivery failed");
    assert_eq!(
        engine.feed_audio(session, &pcm()).unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    within(server).await.unwrap();
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn dropping_multimodal_finish_during_microphone_stop_closes_live_and_removes_the_session() {
    let (listener, endpoint) = endpoint().await;
    let server = tokio::spawn(async move {
        let mut socket = accept_setup(&listener, "SMART").await;
        activate(&mut socket).await;
        preview(&mut socket).await;
        assert_closed(&mut socket, &listener).await;
    });
    let stop_entered = Arc::new(Notify::new());
    let engine = SharedOmniDictationEngine::new(
        credentials(&endpoint, true).await,
        Arc::new(BlockingStopRecorder {
            stop_entered: Arc::clone(&stop_entered),
        }),
    );
    let (sender, mut events) = mpsc::unbounded_channel();
    let progress = Arc::new(ProgressEvents(sender));
    let session = SessionId::new();
    let mut microphone_context = context(true);
    Arc::make_mut(&mut microphone_context).audio_source = DictationAudioSource::Microphone;
    within(engine.start(session, microphone_context, progress.clone()))
        .await
        .unwrap();
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_ONE);
    assert_eq!(next_preview(&mut events, session).await.text, DRAFT_TWO);

    let mut finishing = engine.finish(session, progress.clone());
    within(async {
        tokio::select! {
            _ = stop_entered.notified() => {}
            result = &mut finishing => panic!("finish bypassed the blocked microphone stop: {result:?}"),
        }
    })
    .await;
    drop(finishing);

    let failure = within(engine.finish(session, progress)).await.unwrap_err();
    assert_eq!(failure.error.code, BackendErrorCode::InvalidState);
    within(server).await.unwrap();
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn multimodal_backend_preserves_segments_when_completion_arrives_first() {
    backend_finalizes_live_segments(&["First.", "Second."], true).await;
}
