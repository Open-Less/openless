use super::*;

#[tokio::test]
async fn less_computer_facade_resolves_provider_model_permission_and_workdir() {
    let data_dir = TestDataDir::new("less-computer-facade");
    let runtime = Arc::new(LessComputerCaptureRuntime::default());
    let dependencies = BackendDependencies::unsupported();
    dependencies.services.less_computer.bind_runner(Arc::new(
        crate::coding_agent::CodingAgentRunner::new(runtime.clone()),
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            home_dir: Some(std::env::temp_dir()),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    preferences.coding_agent_provider = "dsh-cli".into();
    preferences.coding_agent_permission_mode = "bypassPermissions".into();
    let workdir = std::env::temp_dir().join("openless-less-computer-workdir");
    preferences.coding_agent_workdir = Some(format!("  {}  ", workdir.display()));
    backend.set_preferences(preferences).unwrap();

    let session_id = SessionId::new();
    let result = backend
        .submit_less_computer_with_session(session_id, "  做一次检查  ".into())
        .await
        .unwrap();
    assert!(matches!(
        result.outcome,
        crate::domains::LessComputerRunOutcome::Completed { .. }
    ));

    let request = runtime.request.lock().unwrap().clone().unwrap();
    assert_eq!(request.executable, "dsh");
    assert_eq!(request.cwd, Some(workdir));
    assert_eq!(
        request.env.get("DSH_PERMISSION_MODE").map(String::as_str),
        Some("read-only")
    );
    assert!(request.temporary_files.iter().any(|file| {
        file.name == "openless.patch.yml"
            && String::from_utf8_lossy(&file.contents).contains("做一次检查")
    }));
}

#[tokio::test]
async fn disabled_less_computer_is_rejected_before_runtime_access() {
    let data_dir = TestDataDir::new("less-computer-disabled");
    let runtime = Arc::new(LessComputerCaptureRuntime::default());
    let dependencies = BackendDependencies::unsupported();
    dependencies.services.less_computer.bind_runner(Arc::new(
        crate::coding_agent::CodingAgentRunner::new(runtime.clone()),
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();

    let error = backend
        .submit_less_computer("不应启动".into())
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    let mut legacy = backend.get_preferences();
    legacy.coding_agent_enabled = true;
    backend.set_preferences(legacy).unwrap();
    assert_eq!(
        backend
            .submit_less_computer("legacy".into())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::PermissionDenied
    );
    assert_eq!(
        backend
            .begin_less_computer_capture(SessionId::new())
            .unwrap_err()
            .code,
        BackendErrorCode::PermissionDenied
    );
    assert!(runtime.request.lock().unwrap().is_none());
}

#[tokio::test]
async fn less_computer_capture_facade_is_session_scoped_and_cancel_releases_it() {
    let (backend, _) = backend();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    backend.set_preferences(preferences).unwrap();

    let session_id = SessionId::new();
    let other_session = SessionId::new();
    backend.begin_less_computer_capture(session_id).unwrap();
    assert_eq!(backend.less_computer_active_session(), Some(session_id));

    let busy = backend
        .begin_less_computer_capture(other_session)
        .unwrap_err();
    assert_eq!(busy.code, BackendErrorCode::Busy);

    backend
        .cancel_less_computer(Some(session_id))
        .await
        .unwrap();
    assert_eq!(backend.less_computer_active_session(), None);
}

#[test]
fn less_computer_hotkey_modes_share_hold_toggle_auto_and_combined_rules() {
    let (backend, _) = backend();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;

    preferences.hotkey.mode = crate::HotkeyMode::Hold;
    backend.set_preferences(preferences.clone()).unwrap();
    let pressed = std::time::Instant::now();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 1,
            at: pressed,
        }),
        LessComputerHotkeyAction::Start
    );
    let hold_session = SessionId::new();
    backend.begin_less_computer_capture(hold_session).unwrap();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Released {
            press_id: 1,
            at: pressed + std::time::Duration::from_millis(20),
        }),
        LessComputerHotkeyAction::Finish
    );
    backend.abort_less_computer_capture(hold_session).unwrap();

    preferences.hotkey.mode = crate::HotkeyMode::Auto;
    backend.set_preferences(preferences.clone()).unwrap();
    let pressed = std::time::Instant::now();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 2,
            at: pressed,
        }),
        LessComputerHotkeyAction::Start
    );
    let auto_session = SessionId::new();
    backend.begin_less_computer_capture(auto_session).unwrap();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Released {
            press_id: 2,
            at: pressed + std::time::Duration::from_millis(349),
        }),
        LessComputerHotkeyAction::Noop
    );
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 3,
            at: pressed + std::time::Duration::from_millis(500),
        }),
        LessComputerHotkeyAction::Finish
    );
    backend.abort_less_computer_capture(auto_session).unwrap();

    preferences.hotkey.mode = crate::HotkeyMode::Toggle;
    backend.set_preferences(preferences).unwrap();
    let pressed = std::time::Instant::now();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Pressed {
            press_id: 4,
            at: pressed,
        }),
        LessComputerHotkeyAction::Start
    );
    let combined_session = SessionId::new();
    backend
        .begin_less_computer_capture(combined_session)
        .unwrap();
    assert_eq!(
        backend.dispatch_less_computer_hotkey_edge(DictationHotkeyEdge::Combined {
            press_id: 4,
            at: std::time::Instant::now(),
        }),
        LessComputerHotkeyAction::Cancel
    );
    backend
        .abort_less_computer_capture(combined_session)
        .unwrap();
}

#[tokio::test]
async fn less_computer_cancelled_start_cannot_open_or_install_a_late_capture() {
    use std::sync::atomic::AtomicBool;
    struct PendingContext {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        block: bool,
    }
    impl HostContextAdapter for PendingContext {
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            let block = self.block;
            boxed(async move {
                if block {
                    entered.notify_one();
                    release.notified().await;
                }
                Ok(HostContextCapture::default())
            })
        }
    }
    struct Recording(Arc<AtomicBool>);
    impl crate::ports::ActiveRecording for Recording {
        fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
            self.0.store(true, Ordering::Release);
            boxed(async { Ok(()) })
        }
    }
    struct PendingEngine {
        gate: PendingContext,
        started: Arc<AtomicBool>,
        stopped: Arc<AtomicBool>,
        transcription: Arc<VoiceTranscription>,
    }
    impl DictationEngine for PendingEngine {
        fn start(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { unreachable!() })
        }
        fn finish(
            &self,
            _: SessionId,
            _: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            boxed(async { unreachable!() })
        }
        fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
        fn start_voice_capture(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn TextStreamSink>,
            _: Arc<dyn crate::ports::RecordingProgressSink>,
            _: crate::CancellationToken,
        ) -> BoxFuture<'static, Result<crate::ports::VoiceCapture, BackendError>> {
            self.started.store(true, Ordering::Release);
            let gate = self.gate.capture(false);
            let stopped = self.stopped.clone();
            let transcription = self.transcription.clone();
            boxed(async move {
                gate.await?;
                Ok(crate::ports::VoiceCapture {
                    recording: Box::new(Recording(stopped)),
                    transcription,
                })
            })
        }
    }
    for block_context in [true, false] {
        let data_dir = TestDataDir::new("less-computer-cancel-start");
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let started = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let transcription = Arc::new(VoiceTranscription::default());
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.host_actions = Arc::new(FakeHost::default());
        dependencies.services.host_context = Arc::new(PendingContext {
            entered: entered.clone(),
            release: release.clone(),
            block: block_context,
        });
        dependencies.dictation_engine = Arc::new(PendingEngine {
            gate: PendingContext {
                entered: entered.clone(),
                release: release.clone(),
                block: !block_context,
            },
            started: started.clone(),
            stopped: stopped.clone(),
            transcription: transcription.clone(),
        });
        let backend = Arc::new(
            OpenLessBackend::new(
                BackendConfig {
                    data_dir: data_dir.path().to_path_buf(),
                    ..BackendConfig::default()
                },
                dependencies,
            )
            .unwrap(),
        );
        let mut preferences = backend.get_preferences();
        preferences.testing_features_enabled = true;
        preferences.coding_agent_enabled = true;
        backend.set_preferences(preferences).unwrap();
        let session_id = SessionId::new();
        let starting = tokio::spawn({
            let backend = backend.clone();
            async move {
                backend
                    .start_less_computer_voice(
                        session_id,
                        Arc::new(FakeRecordingControl::default()),
                    )
                    .await
            }
        });
        entered.notified().await;
        backend
            .cancel_less_computer(Some(session_id))
            .await
            .unwrap();
        let successor = SessionId::new();
        assert_eq!(
            backend
                .begin_less_computer_capture(successor)
                .unwrap_err()
                .code,
            BackendErrorCode::Busy
        );
        release.notify_one();
        match starting.await.unwrap() {
            Err(error) => assert_eq!(error.code, BackendErrorCode::Cancelled),
            Ok(_) => panic!("cancelled startup must not return a live capture"),
        }
        backend.begin_less_computer_capture(successor).unwrap();
        assert_eq!(started.load(Ordering::Acquire), !block_context);
        assert_eq!(stopped.load(Ordering::Acquire), !block_context);
        assert_eq!(
            transcription.cancelled.load(Ordering::Acquire),
            !block_context
        );
        assert_eq!(backend.less_computer_active_session(), Some(successor));
        assert!(!backend.less_computer_capture_cancelled(successor));
        backend.abort_less_computer_capture(successor).unwrap();
    }
}

#[tokio::test]
async fn less_computer_voice_validates_pcm_and_submits_one_final_transcript() {
    let data_dir = TestDataDir::new("less-computer-voice");
    let transcription = Arc::new(VoiceTranscription::default());
    let runtime = Arc::new(LessComputerCaptureRuntime::default());
    let host = Arc::new(crate::testing::RecordingHostActions::default());
    let dependencies = BackendDependencies {
        voice_activation_runtime: None,
        host_actions: host.clone(),
        dictation_engine: Arc::new(VoiceOnlyEngine(Arc::clone(&transcription))),
        ..BackendDependencies::unsupported()
    };
    dependencies.services.less_computer.bind_runner(Arc::new(
        crate::coding_agent::CodingAgentRunner::new(runtime.clone()),
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        dependencies,
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    preferences.stable_transcription_enabled = true;
    backend.set_preferences(preferences).unwrap();
    let mut events = backend.subscribe();

    let session_id = SessionId::new();
    let session = backend
        .start_less_computer_voice(session_id, Arc::new(FakeRecordingControl::default()))
        .await
        .unwrap();
    assert_eq!(transcription.starts.load(Ordering::Acquire), 0);
    assert_eq!(host.actions(), vec![HostAction::ShowLessComputer]);
    assert_eq!(
        session.feed_pcm(&[]).unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(
        session.feed_pcm(&[1]).unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
    session.feed_pcm(&[1u8, 0, 2, 0].repeat(800)).unwrap();
    let LessComputerVoiceFinish::Submitted(result) = session.finish().await.unwrap() else {
        panic!("hotkey-mode capture must submit an Agent turn");
    };

    assert_eq!(result.session_id, session_id);
    assert_eq!(
        *transcription.pcm.lock().unwrap(),
        [1u8, 0, 2, 0].repeat(800)
    );
    assert_eq!(transcription.starts.load(Ordering::Acquire), 1);
    assert!(runtime.request.lock().unwrap().is_some());
    let transcript_events = std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| matches!(event.kind, BackendEventKind::TranscriptDelta(_)))
        .collect::<Vec<_>>();
    assert_eq!(transcript_events.len(), 1);
    assert!(matches!(
        transcript_events[0].kind,
        BackendEventKind::TranscriptDelta(crate::TranscriptDelta { is_final: true, .. })
    ));

    let cancelled = backend
        .start_less_computer_voice(SessionId::new(), Arc::new(FakeRecordingControl::default()))
        .await
        .unwrap();
    cancelled.cancel().await.unwrap();
    assert_eq!(transcription.starts.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn less_computer_dictation_streams_partials_and_commits_without_submitting() {
    use crate::events::{
        LessComputerEventKind, LessComputerVoiceMode, LessComputerVoiceOutcome,
        LessComputerVoicePhase,
    };
    let (_data_dir, backend, transcription, runtime) =
        dictation_backend("less-computer-dictation", "  打开设置  ");
    let mut events = backend.subscribe();
    let session_id = SessionId::new();
    let session = backend
        .start_less_computer_voice_with(
            session_id,
            Arc::new(FakeRecordingControl::default()),
            DICTATE,
        )
        .await
        .unwrap();
    assert_eq!(session.mode(), LessComputerVoiceMode::Dictate);
    let partials = transcription.partials.lock().unwrap().clone().unwrap();
    partials
        .publish(crate::ports::TextStreamChunk {
            text: "打开".into(),
            offset: 0,
        })
        .unwrap();
    session.feed_pcm(&[1u8, 0, 2, 0].repeat(800)).unwrap();

    assert_eq!(
        session.finish().await.unwrap(),
        LessComputerVoiceFinish::Dictated {
            transcript: "打开设置".into()
        }
    );
    assert!(runtime.request.lock().unwrap().is_none());
    assert_eq!(backend.less_computer_active_session(), None);

    let kinds = less_computer_event_kinds(&mut events);
    assert!(kinds.iter().any(|kind| matches!(
        kind,
        LessComputerEventKind::VoiceState {
            phase: LessComputerVoicePhase::Starting,
            mode: LessComputerVoiceMode::Dictate,
            transcript,
            outcome: None,
            ..
        } if transcript == "打开"
    )));
    assert!(!kinds.iter().any(|kind| matches!(
        kind,
        LessComputerEventKind::User { .. }
            | LessComputerEventKind::Started
            | LessComputerEventKind::Error { .. }
    )));
    let committed = LessComputerEventKind::VoiceState {
        session_id,
        phase: LessComputerVoicePhase::Idle,
        level: 0.0,
        elapsed_ms: 0,
        mode: LessComputerVoiceMode::Dictate,
        transcript: "打开设置".into(),
        outcome: Some(LessComputerVoiceOutcome::Committed),
    };
    assert_eq!(last_voice_state(&kinds), &committed);
    assert_eq!(
        backend
            .event_publisher()
            .latest_less_computer_voice_state()
            .unwrap()
            .kind,
        committed
    );

    // The composer can send the edited text immediately after dictation.
    backend
        .submit_less_computer("打开设置并截图".into())
        .await
        .unwrap();
    assert!(runtime.request.lock().unwrap().is_some());
}

#[tokio::test]
async fn less_computer_dictation_reports_silence_and_cancel_without_chat_errors() {
    use crate::events::{LessComputerEventKind, LessComputerVoiceOutcome};
    let (_data_dir, backend, transcription, runtime) =
        dictation_backend("less-computer-dictation-empty", "   ");
    let mut events = backend.subscribe();
    let silent = backend
        .start_less_computer_voice_with(
            SessionId::new(),
            Arc::new(FakeRecordingControl::default()),
            DICTATE,
        )
        .await
        .unwrap();
    // Valid quiet PCM reaches ASR; an empty transcript is distinct from a missing microphone input.
    silent.feed_pcm(&[1u8, 0, 2, 0].repeat(800)).unwrap();
    assert_eq!(
        silent.finish().await.unwrap(),
        LessComputerVoiceFinish::Dictated {
            transcript: String::new()
        }
    );
    let kinds = less_computer_event_kinds(&mut events);
    assert!(!kinds
        .iter()
        .any(|kind| matches!(kind, LessComputerEventKind::Error { .. })));
    assert!(matches!(
        last_voice_state(&kinds),
        LessComputerEventKind::VoiceState {
            outcome: Some(LessComputerVoiceOutcome::Empty),
            ..
        }
    ));
    assert_eq!(backend.less_computer_active_session(), None);

    let abandoned = backend
        .start_less_computer_voice_with(
            SessionId::new(),
            Arc::new(FakeRecordingControl::default()),
            DICTATE,
        )
        .await
        .unwrap();
    transcription
        .partials
        .lock()
        .unwrap()
        .clone()
        .unwrap()
        .publish(crate::ports::TextStreamChunk {
            text: "draft".into(),
            offset: 0,
        })
        .unwrap();
    abandoned.cancel().await.unwrap();
    let kinds = less_computer_event_kinds(&mut events);
    assert!(matches!(
        last_voice_state(&kinds),
        LessComputerEventKind::VoiceState {
            outcome: Some(LessComputerVoiceOutcome::Cancelled),
            transcript,
            ..
        } if transcript.is_empty()
    ));
    assert!(runtime.request.lock().unwrap().is_none());
    assert_eq!(backend.less_computer_active_session(), None);
}

#[tokio::test]
async fn less_computer_missing_audio_fails_without_chat_errors_and_releases_capture() {
    use crate::events::{LessComputerEventKind, LessComputerVoiceOutcome};
    let (_data_dir, backend, _transcription, _runtime) =
        dictation_backend("less-computer-dictation-missing-audio", "must not commit");
    let mut events = backend.subscribe();
    for pcm in [Vec::new(), vec![0; 640]] {
        let capture = backend
            .start_less_computer_voice_with(
                SessionId::new(),
                Arc::new(FakeRecordingControl::default()),
                DICTATE,
            )
            .await
            .unwrap();
        if !pcm.is_empty() {
            capture.feed_pcm(&pcm).unwrap();
        }
        let error = capture.finish().await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::InvalidArgument);
        assert!(!error.retryable);
        let kinds = less_computer_event_kinds(&mut events);
        assert!(!kinds
            .iter()
            .any(|kind| matches!(kind, LessComputerEventKind::Error { .. })));
        assert!(
            matches!(last_voice_state(&kinds), LessComputerEventKind::VoiceState {
            outcome: Some(LessComputerVoiceOutcome::Failed), transcript, ..
        } if transcript.is_empty())
        );
        assert_eq!(backend.less_computer_active_session(), None);
    }
}

#[tokio::test]
async fn less_computer_panel_start_errors_are_returned_not_published() {
    let (_data_dir, backend, transcription, _runtime) =
        dictation_backend("less-computer-dictation-start-error", "unused");
    transcription.fail_start.store(true, Ordering::Release);
    let has_chat_error = |kinds: Vec<crate::events::LessComputerEventKind>| {
        kinds
            .iter()
            .any(|kind| matches!(kind, crate::events::LessComputerEventKind::Error { .. }))
    };

    let mut events = backend.subscribe();
    let error = match backend
        .start_less_computer_voice_with(
            SessionId::new(),
            Arc::new(FakeRecordingControl::default()),
            DICTATE,
        )
        .await
    {
        Err(error) => error,
        Ok(_) => panic!("the engine refused to start"),
    };
    assert_eq!(error.code, BackendErrorCode::PermissionDenied);
    assert!(!has_chat_error(less_computer_event_kinds(&mut events)));
    assert_eq!(backend.less_computer_active_session(), None);

    assert!(backend
        .start_less_computer_voice(SessionId::new(), Arc::new(FakeRecordingControl::default()))
        .await
        .is_err());
    assert!(
        has_chat_error(less_computer_event_kinds(&mut events)),
        "hotkey captures keep reporting start failures in the conversation"
    );
}

#[tokio::test]
async fn selection_voice_capture_respects_pipeline_mode() {
    let data_dir = TestDataDir::new("selection-voice-pipeline-mode");
    let recorder = Arc::new(crate::testing::FixtureAudioRecorder::new(
        vec![[1u8, 0, 2, 0].repeat(800)],
        vec![],
    ));
    let transcription = Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
        "edit this",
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
            selection_polisher: Some(Arc::new(crate::testing::FixtureTextPolisher::successful(
                "unused",
            ))),
            selection_runtime: Some(Arc::new(
                crate::testing::FixtureSelectionRuntime::successful(
                    crate::SelectionCapture {
                        text: "fixture".into(),
                        source_app: None,
                    },
                    InsertOutcome::Inserted,
                ),
            )),
            voice_activation_runtime: None,
            dictation_engine: Arc::new(engine),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.selection_voice_enabled = true;
    backend.set_preferences(preferences).unwrap();

    let traditional_id = backend
        .services()
        .selection_voice
        .begin(crate::domains::SelectionCapture {
            text: "draft".into(),
            source_app: None,
        })
        .await
        .unwrap();
    let traditional = backend
        .start_selection_voice_capture(traditional_id, Arc::new(FakeRecordingControl::default()))
        .await
        .unwrap();
    assert_eq!(traditional.finish().await.unwrap(), "edit this");
    assert_eq!(transcription.pcm(), [1u8, 0, 2, 0].repeat(800));
    backend
        .services()
        .selection_voice
        .cancel(Some(traditional_id))
        .await
        .unwrap();

    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    backend.set_preferences(preferences).unwrap();
    let asr_pcm_before = transcription.pcm().len();
    let multimodal_id = backend
        .services()
        .selection_voice
        .begin(crate::domains::SelectionCapture {
            text: "draft".into(),
            source_app: None,
        })
        .await
        .unwrap();
    let multimodal = backend
        .start_selection_voice_capture(multimodal_id, Arc::new(FakeRecordingControl::default()))
        .await
        .unwrap();
    // Multimodal finish needs Omni credentials; capture must not feed ASR.
    assert!(multimodal.finish().await.is_err());
    assert_eq!(transcription.pcm().len(), asr_pcm_before);
    assert_eq!(recorder.stop_count(), 2);
    backend
        .services()
        .selection_voice
        .cancel(Some(multimodal_id))
        .await
        .unwrap();
}

#[tokio::test]
async fn selection_voice_capture_uses_core_silence_policy_before_host_control() {
    let data_dir = TestDataDir::new("selection-voice-silence");
    // Three voiced blocks establish speech; the later quiet block crosses
    // the configured one-second threshold and must request exactly one
    // host Stop. The fixture timestamps make this deterministic without a
    // wall-clock sleep.
    let recorder = Arc::new(crate::testing::FixtureAudioRecorder::new(
        vec![[1u8, 0, 2, 0].repeat(800)],
        vec![(10, 0.1), (20, 0.1), (30, 0.1), (1_100, 0.0), (2_000, 0.0)],
    ));
    let engine = crate::PipelineDictationEngine::new(
        recorder,
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "edit this",
            120,
        )),
        Arc::new(crate::testing::FixtureTextPolisher::successful("unused")),
    );
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            selection_polisher: Some(Arc::new(crate::testing::FixtureTextPolisher::successful(
                "unused",
            ))),
            selection_runtime: Some(Arc::new(
                crate::testing::FixtureSelectionRuntime::successful(
                    crate::SelectionCapture {
                        text: "fixture".into(),
                        source_app: None,
                    },
                    InsertOutcome::Inserted,
                ),
            )),
            voice_activation_runtime: None,
            dictation_engine: Arc::new(engine),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.selection_voice_enabled = true;
    preferences.silence_auto_stop_enabled = true;
    preferences.silence_auto_stop_seconds = 1.0;
    preferences.hotkey.mode = crate::shared_types::HotkeyMode::Toggle;
    backend.set_preferences(preferences).unwrap();

    let session_id = backend
        .services()
        .selection_voice
        .begin(crate::domains::SelectionCapture {
            text: "draft".into(),
            source_app: Some("Editor".into()),
        })
        .await
        .unwrap();
    let mut events = backend.subscribe();
    let control = Arc::new(FakeRecordingControl::default());
    let capture = backend
        .start_selection_voice_capture(
            session_id,
            Arc::clone(&control) as Arc<dyn crate::ports::RecordingControlSink>,
        )
        .await
        .unwrap();
    tokio::task::yield_now().await;

    let levels: Vec<f32> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|event| match event.kind {
            BackendEventKind::SelectionVoiceLevel(level) => Some(level.level),
            _ => None,
        })
        .collect();
    assert!(
        levels
            .iter()
            .any(|level| (*level - 0.1).abs() < f32::EPSILON),
        "selection voice must publish voiced levels for the shared capsule meter: {levels:?}"
    );
    assert!(
        levels.contains(&0.0),
        "selection voice must publish quiet levels for the shared capsule meter: {levels:?}"
    );

    assert_eq!(
        *control.requests.lock().unwrap(),
        vec![(session_id, crate::events::RecordingControlAction::Stop)]
    );
    capture.cancel().await.unwrap();
    backend
        .services()
        .selection_voice
        .cancel(Some(session_id))
        .await
        .unwrap();
}

#[tokio::test]
async fn qa_realtime_capture_requires_llm_only_for_qwen_qa() {
    for profile in [
        "openai-realtime",
        "dashscope-realtime",
        "dashscope-realtime-legacy",
    ] {
        let (backend, _) = backend();
        let llm = backend
            .create_channel(
                ChannelKind::Llm,
                "openai-compatible".into(),
                "Disabled text channel".into(),
            )
            .await
            .unwrap();
        backend
            .set_channel_enabled(ChannelKind::Llm, llm, false)
            .await
            .unwrap();
        backend
            .set_active_provider(ProviderSlot::Omni, profile.into())
            .await
            .unwrap();
        let mut preferences = backend.get_preferences();
        preferences.multimodal_pipeline_enabled = true;
        preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
        backend.set_preferences(preferences).unwrap();
        for purpose in [
            DictationContextPurpose::Dictation,
            DictationContextPurpose::AuxiliaryVoice,
            DictationContextPurpose::QaText,
            DictationContextPurpose::QaVoice,
        ] {
            let result = backend
                .capture_dictation_context(&DictationStartOptions::default(), purpose)
                .await;
            let qwen_qa = profile != "openai-realtime"
                && matches!(
                    purpose,
                    DictationContextPurpose::QaText | DictationContextPurpose::QaVoice,
                );
            if qwen_qa {
                assert_eq!(result.unwrap_err().code, BackendErrorCode::InvalidState);
            } else {
                assert_eq!(
                    result.unwrap().pipeline_mode,
                    crate::shared_types::PipelineMode::Multimodal
                );
            }
        }
    }
}
