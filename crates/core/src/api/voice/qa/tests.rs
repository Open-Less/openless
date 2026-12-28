use super::*;
use crate::api::tests::*;

#[tokio::test]
async fn qa_voice_capture_owns_recorder_and_transcription_lifecycle() {
    let data_dir = TestDataDir::new("qa-voice-capture");
    let recorder = Arc::new(
        crate::testing::FixtureAudioRecorder::new(vec![[1u8, 0, 2, 0].repeat(800)], vec![])
            .with_archived_recording(true),
    );
    let transcription = Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
        "voice question",
        120,
    ));
    let engine = crate::PipelineDictationEngine::new(
        recorder.clone(),
        transcription.clone(),
        Arc::new(crate::testing::FixtureTextPolisher::successful("unused")),
    );
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            voice_activation_runtime: None,
            dictation_engine: Arc::new(engine),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();

    let first_id = SessionId::new();
    backend
        .voice_sessions
        .acquire(first_id, crate::voice_session::VoiceSessionKind::Qa)
        .unwrap();
    let capture = backend
        .start_qa_voice_capture(
            first_id,
            DictationStartOptions::default(),
            Arc::new(VoiceRecordingProgress),
        )
        .await
        .unwrap();
    let result = capture.finish().await.unwrap();
    backend.voice_sessions.release(first_id);

    assert_eq!(result.transcript.as_deref(), Some("voice question"));
    assert!(result.audio_wav.is_none());
    assert_eq!(result.duration_ms, 120);
    assert_eq!(recorder.stop_count(), 1);
    assert_eq!(transcription.pcm(), [1u8, 0, 2, 0].repeat(800));

    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    backend.set_preferences(preferences).unwrap();
    let second_id = SessionId::new();
    backend
        .voice_sessions
        .acquire(second_id, crate::voice_session::VoiceSessionKind::Qa)
        .unwrap();
    let capture = backend
        .start_qa_voice_capture(
            second_id,
            DictationStartOptions::default(),
            Arc::new(VoiceRecordingProgress),
        )
        .await
        .unwrap();
    let result = capture.finish().await.unwrap();
    assert!(result.transcript.is_none());
    assert!(result.audio_wav.is_some_and(|wav| wav.starts_with(b"RIFF")));
    assert_eq!(recorder.stop_count(), 2);
}

#[tokio::test]
async fn qa_and_selection_voice_capture_can_cancel_during_transcription_finish() {
    struct PendingTranscription {
        entered: Arc<tokio::sync::Semaphore>,
        gate: Arc<tokio::sync::Semaphore>,
        cancellations: std::sync::atomic::AtomicUsize,
    }
    impl crate::ports::AudioConsumer for PendingTranscription {
        fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
    }
    impl TranscriptionSession for PendingTranscription {
        fn finish(&self) -> BoxFuture<'static, Result<crate::TranscriptOutput, BackendError>> {
            let entered = self.entered.clone();
            let gate = self.gate.clone();
            Box::pin(async move {
                entered.add_permits(1);
                gate.acquire().await.unwrap().forget();
                // Model a provider which still returns a buffered result
                // after abort. Core must suppress this late success.
                Ok(crate::TranscriptOutput {
                    text: "late question".into(),
                    duration_ms: 10,
                })
            })
        }
        fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.cancellations.fetch_add(1, Ordering::AcqRel);
            self.gate.add_permits(1);
            Box::pin(async { Ok(()) })
        }
    }
    let transcription = Arc::new(PendingTranscription {
        entered: Arc::new(tokio::sync::Semaphore::new(0)),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
        cancellations: std::sync::atomic::AtomicUsize::new(0),
    });
    let capture = QaVoiceCaptureSession {
        context: Arc::new(DictationContext::default()),
        recording: Mutex::new(None),
        transcription: Some(transcription.clone()),
        pcm: None,
        recording_progress: Arc::new(QaRecordingProgress {
            session_id: SessionId::new(),
            qa: Arc::new(FakeQaControl::default()),
            progress: Arc::new(VoiceRecordingProgress),
            task_spawner: Arc::new(TokioTaskSpawner),
            started_at: std::time::Instant::now(),
            silence: Mutex::new(None),
            terminal: Mutex::new(QaRecordingTerminalState::default()),
        }),
        lifecycle: Arc::new(VoiceCaptureLifecycle::default()),
        task_spawner: Arc::new(TokioTaskSpawner),
    };
    let finishing = tokio::spawn(capture.finish());
    transcription.entered.acquire().await.unwrap().forget();
    assert_eq!(
        capture.finish().await.unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    capture.cancel().await.unwrap();
    capture.cancel().await.unwrap();
    assert_eq!(transcription.cancellations.load(Ordering::Acquire), 1);
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), finishing)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);

    let data_dir = TestDataDir::new("selection-voice-finish-cancel");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let mut events = backend.subscribe();
    let transcription = Arc::new(PendingTranscription {
        entered: Arc::new(tokio::sync::Semaphore::new(0)),
        gate: Arc::new(tokio::sync::Semaphore::new(0)),
        cancellations: std::sync::atomic::AtomicUsize::new(0),
    });
    let capture = VoiceTranscriptionSession {
        session_id: SessionId::new(),
        transcription: Some(transcription.clone()),
        pcm: None,
        omni: None,
        recording: Mutex::new(None),
        partials: Arc::new(VoiceTranscriptSink {
            publisher: backend.event_publisher(),
            session_id: SessionId::new(),
            transcript: Mutex::new(crate::types::TranscriptAccumulator::default()),
            feedback: None,
        }),
        lifecycle: Arc::new(VoiceCaptureLifecycle::default()),
        task_spawner: Arc::new(TokioTaskSpawner),
    };
    let finishing = tokio::spawn(capture.finish());
    transcription.entered.acquire().await.unwrap().forget();
    capture.cancel().await.unwrap();
    capture.cancel().await.unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), finishing)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
    assert_eq!(transcription.cancellations.load(Ordering::Acquire), 1);
    assert!(!std::iter::from_fn(|| events.try_recv().ok())
        .any(|event| matches!(event.kind, BackendEventKind::TranscriptDelta(_))));
}

#[tokio::test]
async fn qa_recording_progress_routes_silence_and_faults_inside_core() {
    let qa = Arc::new(FakeQaControl::default());
    let started_at = std::time::Instant::now();
    let progress = QaRecordingProgress {
        session_id: SessionId::new(),
        qa: Arc::clone(&qa) as Arc<dyn crate::domains::QaApi>,
        progress: Arc::new(VoiceRecordingProgress),
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at,
        silence: Mutex::new(Some(crate::silence_auto_stop::SilenceAutoStop::new(
            std::time::Duration::from_secs(1),
            started_at,
        ))),
        terminal: Mutex::new(QaRecordingTerminalState::default()),
    };
    progress.arm();
    use crate::ports::RecordingProgressSink;
    progress.publish_level(10, 0.1).unwrap();
    progress.publish_level(20, 0.1).unwrap();
    progress.publish_level(30, 0.1).unwrap();
    progress.publish_level(1_100, 0.0).unwrap();
    progress.publish_level(2_000, 0.0).unwrap();
    tokio::task::yield_now().await;

    assert_eq!(qa.stops.load(Ordering::Acquire), 1);
    assert_eq!(qa.cancels.load(Ordering::Acquire), 0);
    assert_eq!(qa.faults.load(Ordering::Acquire), 0);

    let limit_progress = QaRecordingProgress {
        session_id: SessionId::new(),
        qa: Arc::clone(&qa) as Arc<dyn crate::domains::QaApi>,
        progress: Arc::new(VoiceRecordingProgress),
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at: std::time::Instant::now(),
        silence: Mutex::new(None),
        terminal: Mutex::new(QaRecordingTerminalState::default()),
    };
    limit_progress.arm();
    limit_progress
        .publish(crate::ports::RecordingEvent::LimitReached)
        .unwrap();
    tokio::task::yield_now().await;
    assert_eq!(qa.stops.load(Ordering::Acquire), 2);

    let started_at = std::time::Instant::now();
    let no_speech = QaRecordingProgress {
        session_id: SessionId::new(),
        qa: Arc::clone(&qa) as Arc<dyn crate::domains::QaApi>,
        progress: Arc::new(VoiceRecordingProgress),
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at,
        silence: Mutex::new(Some(crate::silence_auto_stop::SilenceAutoStop::new(
            std::time::Duration::from_secs(1),
            started_at,
        ))),
        terminal: Mutex::new(QaRecordingTerminalState::default()),
    };
    no_speech.arm();
    no_speech.publish_level(10_000, 0.0).unwrap();
    tokio::task::yield_now().await;
    assert_eq!(qa.cancels.load(Ordering::Acquire), 1);

    let queued_fault = QaRecordingProgress {
        session_id: SessionId::new(),
        qa: Arc::clone(&qa) as Arc<dyn crate::domains::QaApi>,
        progress: Arc::new(VoiceRecordingProgress),
        task_spawner: Arc::new(TokioTaskSpawner),
        started_at: std::time::Instant::now(),
        silence: Mutex::new(None),
        terminal: Mutex::new(QaRecordingTerminalState::default()),
    };
    queued_fault
        .publish(crate::ports::RecordingEvent::Fatal(BackendError::new(
            BackendErrorCode::Platform,
            "microphone disconnected",
        )))
        .unwrap();
    tokio::task::yield_now().await;
    assert_eq!(qa.faults.load(Ordering::Acquire), 0);
    queued_fault.arm();
    tokio::task::yield_now().await;
    assert_eq!(qa.faults.load(Ordering::Acquire), 1);
}
