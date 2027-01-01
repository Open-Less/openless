use super::*;

#[tokio::test]
async fn voice_activation_cancelled_handoff_releases_reserved_session() {
    struct Capture(Arc<AtomicU64>, bool);
    impl PendingAudioCapture for Capture {
        fn commit(
            self: Box<Self>,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _consumer: Arc<dyn crate::ports::AudioConsumer>,
            _progress: Arc<dyn crate::ports::RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn crate::ports::ActiveRecording>, BackendError>>
        {
            panic!("stale handoff must not commit");
        }
        fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async move {
                self.0.fetch_add(1, Ordering::SeqCst);
                if self.1 {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "discard failed",
                    ))
                } else {
                    Ok(())
                }
            })
        }
    }
    for discard_fails in [false, true] {
        let (backend, _) = backend();
        backend.start().await.unwrap();
        let generation = backend.voice_activation_generation.load(Ordering::Acquire);
        let discarded = Arc::new(AtomicU64::new(0));
        let gate = backend.voice_activation_configure_gate.lock().await;
        let mut start = Box::pin(backend.start_voice_dictation_with_capture(
            Box::new(Capture(Arc::clone(&discarded), discard_fails)),
            generation,
        ));
        assert!(futures_util::poll!(&mut start).is_pending());
        assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Starting);
        backend
            .voice_activation_generation
            .fetch_add(1, Ordering::AcqRel);
        drop(gate);
        assert_eq!(start.await.unwrap_err().code, BackendErrorCode::Cancelled);
        assert!(backend.snapshot().dictation.session_id.is_none());
        assert_eq!(discarded.load(Ordering::SeqCst), 1);
        let next = backend
            .reserve_dictation_session(
                &DictationStartOptions {
                    insert_text: false,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        backend.reset_dictation_session(next.session_id);
    }
}

#[tokio::test]
async fn voice_activation_silence_uses_earliest_enabled_timeout_and_rejects_old_session() {
    for (voice_timeout, general_timeout, expected) in [
        (Some(15), None, Some(15)),
        (None, None, None),
        (Some(15), Some(3), Some(3)),
        (None, Some(3), Some(3)),
    ] {
        let (backend, _) = backend();
        let mut preferences = backend.get_preferences();
        preferences.silence_auto_stop_enabled = general_timeout.is_some();
        preferences.silence_auto_stop_seconds = general_timeout.unwrap_or(3) as f32;
        preferences.hotkey.mode = crate::shared_types::HotkeyMode::Toggle;
        backend.set_preferences(preferences).unwrap();
        backend.start().await.unwrap();
        let id = start_voice_test_session(
            &backend,
            voice_timeout.map(std::time::Duration::from_secs),
            false,
        )
        .await;
        let context = backend
            .state
            .read()
            .unwrap()
            .dictation_context
            .clone()
            .unwrap();
        assert_eq!(
            context.recording.silence_after_ms,
            expected.map(|seconds| seconds * 1000)
        );
        let commands = context.voice_activation.clone();
        assert!(commands.is_some());
        assert_eq!(
            context.with_translation_requested(true).voice_activation,
            commands
        );
        assert_eq!(
            context
                .with_output_target(DictationOutputTarget::QuickNote)
                .voice_activation,
            commands
        );
        let progress = backend.engine_progress_sink();
        for elapsed_ms in (0..=30_000).step_by(100) {
            progress
                .publish(
                    id,
                    EngineProgress::RecordingLevel {
                        elapsed_ms,
                        level: 0.1,
                    },
                )
                .unwrap();
        }
        let count_stops = || {
            backend.replay_events_after(0).events.iter().filter(|event|
            matches!(&event.kind, BackendEventKind::RecordingControlRequested(request) if request.session_id == id)
        ).count()
        };
        assert_eq!(count_stops(), 0);
        let deadline = 30_000 + expected.unwrap_or(300) * 1000;
        progress
            .publish(
                id,
                EngineProgress::RecordingLevel {
                    elapsed_ms: deadline - 1,
                    level: 0.0,
                },
            )
            .unwrap();
        assert_eq!(count_stops(), 0);
        progress
            .publish(
                id,
                EngineProgress::RecordingLevel {
                    elapsed_ms: deadline,
                    level: 0.0,
                },
            )
            .unwrap();
        assert_eq!(count_stops(), usize::from(expected.is_some()));
        progress
            .publish(
                id,
                EngineProgress::RecordingLevel {
                    elapsed_ms: deadline + 100,
                    level: 0.0,
                },
            )
            .unwrap();
        assert_eq!(count_stops(), usize::from(expected.is_some()));
        let generation = backend.voice_activation_generation.load(Ordering::Acquire);
        backend.cancel_dictation(Some(id)).await.unwrap();
        let next = backend.start_dictation().await.unwrap();
        assert!(progress
            .publish(
                id,
                EngineProgress::RecordingLevel {
                    elapsed_ms: deadline + 200,
                    level: 0.0
                }
            )
            .is_err());
        backend
            .finish_voice_activation(
                generation,
                id,
                crate::voice_activation::VoiceActivationStopReason::Timeout,
            )
            .await;
        assert_eq!(backend.snapshot().dictation.session_id, Some(next));
        backend.cancel_dictation(Some(next)).await.unwrap();
    }
}

#[tokio::test]
async fn voice_activation_persists_clean_body_and_never_inserts_command_only_audio() {
    use crate::testing::{
        FixtureAudioRecorder, FixtureInsertionAction, FixtureTextInserter, FixtureTextPolisher,
        FixtureTranscriptionEngine,
    };
    for body in ["正文", "开始语音录入正文", ""] {
        let dir = TestDataDir::new("voice-command-history");
        let polisher = Arc::new(FixtureTextPolisher::successful("完整正文"));
        let inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                vec![],
            )),
            Arc::new(FixtureTranscriptionEngine::successful(
                format!("开始语音录入 {body} 完成语音录入"),
                1000,
            )),
            polisher.clone(),
        );
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.path().to_path_buf(),
                ..Default::default()
            },
            BackendDependencies {
                host_actions: Arc::new(FakeHost::default()),
                text_inserter: inserter.clone(),
                dictation_engine: Arc::new(engine),
                credential_store: llm_configured_credentials(),
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap();
        let mut prefs = backend.get_preferences();
        prefs.streaming_insert = false;
        backend.set_preferences(prefs).unwrap();
        backend.start().await.unwrap();
        let id = start_voice_test_session(&backend, None, true).await;
        let result = backend.stop_dictation_session(id).await;
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].raw_transcript, body);
        let final_transcript =
            backend
                .replay_events_after(0)
                .events
                .into_iter()
                .find_map(|event| match event.kind {
                    BackendEventKind::TranscriptDelta(delta) if delta.is_final => Some(delta.text),
                    _ => None,
                });
        assert_eq!(final_transcript.as_deref(), Some(body));
        if body.is_empty() {
            assert!(result.is_err());
            assert!(history[0].final_text.is_empty());
            assert!(polisher.inputs().is_empty());
            assert!(!inserter.actions().iter().any(|action| matches!(
                action,
                FixtureInsertionAction::Insert { .. } | FixtureInsertionAction::Write { .. }
            )));
        } else {
            assert_eq!(result.unwrap().polished_text, "完整正文");
            assert_eq!(history[0].final_text, "完整正文");
            assert_eq!(polisher.inputs(), vec![body]);
            assert!(inserter.actions().iter().any(|action| matches!(action,
                FixtureInsertionAction::Insert { text, .. } if text == "完整正文")));
        }
        assert!(backend.snapshot().dictation.session_id.is_none());
    }
}

#[tokio::test]
async fn voice_activation_transcript_revisions_keep_raw_offsets() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let id = start_voice_test_session(&backend, None, false).await;
    let progress = backend.engine_progress_sink();
    for (text, offset, expected) in [
        ("开始语音录入你好", 0, "你好"),
        ("世界完成语音录入", 8, "你好世界"),
        ("你好，世界完成语音录入", 6, "你好，世界"),
    ] {
        progress
            .publish(
                id,
                EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                    text: text.into(),
                    offset,
                    is_final: false,
                }),
            )
            .unwrap();
        assert_eq!(
            backend.state.read().unwrap().transcripts[&id].text(),
            expected
        );
        if offset == 0 {
            backend
                .stop_voice_activation(crate::voice_activation::VoiceActivationStopReason::Disabled)
                .await
                .unwrap();
        }
    }
    backend.cancel_dictation(Some(id)).await.unwrap();
}
