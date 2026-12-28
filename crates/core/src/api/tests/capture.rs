use super::*;

#[tokio::test]
async fn disabling_testing_features_cancels_capture_and_preserves_configuration() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    preferences.coding_agent_enabled = true;
    preferences.coding_agent_model = Some("saved-model".into());
    backend
        .update_settings(
            preferences,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let owner = SessionId::new();
    backend.begin_less_computer_capture(owner).unwrap();
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = false;
    let outcome = backend
        .update_settings(
            preferences,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let hotkeys = outcome.effects.hotkeys.unwrap();
    assert!(hotkeys.previous.coding_agent_enabled);
    assert!(!hotkeys.next.coding_agent_enabled);
    assert!(outcome.preferences.coding_agent_enabled);
    assert_eq!(
        outcome.preferences.coding_agent_model.as_deref(),
        Some("saved-model")
    );
    assert!(backend.less_computer_capture_cancelled(owner));
    assert!(backend.ensure_testing_features_enabled().is_err());
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while backend.less_computer_active_session().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        backend
            .begin_less_computer_capture(SessionId::new())
            .unwrap_err()
            .code,
        BackendErrorCode::PermissionDenied
    );
    let mut preferences = backend.get_preferences();
    preferences.testing_features_enabled = true;
    backend
        .update_settings(
            preferences,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    backend.begin_less_computer_capture(owner).unwrap();
    backend.cancel_less_computer(Some(owner)).await.unwrap();
}

#[tokio::test]
async fn front_app_is_captured_without_reading_documents_when_cursor_context_is_disabled() {
    for (profile, bundle_id, name) in [
        (
            crate::PlatformProfile::macos(false),
            Some("com.apple.Terminal"),
            "Terminal",
        ),
        (
            crate::PlatformProfile::windows(),
            None,
            "Terminal (com.apple.Terminal)",
        ),
        (
            crate::PlatformProfile::linux(),
            None,
            "Terminal (com.apple.Terminal)",
        ),
    ] {
        let data_dir = TestDataDir::new("host-context-privacy");
        let host_context = Arc::new(FakeHostContext::default());
        let mut services = crate::domains::BackendServices::unsupported();
        services.host_context = host_context.clone();
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::for_profile(profile)
            },
            BackendDependencies {
                voice_activation_runtime: None,
                services,
                host_actions: Arc::new(FakeHost::default()),
                text_inserter: Arc::new(FakeInserter),
                dictation_engine: Arc::new(FakeEngine),
                credential_store: Arc::new(crate::InMemoryCredentialStore::default()),
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap();

        let mut preferences = backend.get_preferences();
        preferences.cursor_context_enabled = false;
        backend.set_preferences(preferences).unwrap();
        let context = backend
            .capture_host_dictation_context(DictationStartOptions::default())
            .await
            .unwrap();
        assert_eq!(host_context.0.load(Ordering::Acquire), 1);
        assert_eq!(host_context.1.load(Ordering::Acquire), 0);
        assert!(context.polish.cursor_context.is_none());
        assert_eq!(
            context.polish.front_app.as_deref(),
            Some("Terminal (com.apple.Terminal)")
        );
        assert_eq!(
            context.insertion.macos_newline_mode,
            crate::shared_types::MacosNewlineMode::LineFeed
        );

        let mut preferences = backend.get_preferences();
        preferences.cursor_context_enabled = true;
        backend.set_preferences(preferences).unwrap();
        let context = backend
            .capture_host_dictation_context(DictationStartOptions::default())
            .await
            .unwrap();
        assert_eq!(host_context.0.load(Ordering::Acquire), 2);
        assert_eq!(host_context.1.load(Ordering::Acquire), 1);
        assert_eq!(
            context.polish.front_app.as_deref(),
            Some("Terminal (com.apple.Terminal)")
        );
        assert!(context.polish.cursor_context.is_some());

        let mut preferences = backend.get_preferences();
        preferences.cursor_context_enabled = false;
        backend.set_preferences(preferences).unwrap();
        let context = backend
            .capture_host_dictation_context(DictationStartOptions {
                cursor_context: Some("must not survive a disabled privacy switch".into()),
                ..DictationStartOptions::default()
            })
            .await
            .unwrap();
        assert!(context.polish.cursor_context.is_none());
        backend.start().await.unwrap();
        backend.start_dictation().await.unwrap();
        backend.stop_dictation().await.unwrap();
        let history = backend.history.list().unwrap();
        assert_eq!(history[0].app_bundle_id.as_deref(), bundle_id);
        assert_eq!(history[0].app_name.as_deref(), Some(name));
        assert_eq!(
            host_context.1.load(Ordering::Acquire),
            1,
            "only the explicitly enabled capture may read a document"
        );
    }
}

#[tokio::test]
async fn cancelled_structured_context_capture_cannot_start_or_leak_to_the_next_session() {
    struct PendingDocument {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl HostContextAdapter for PendingDocument {
        fn capture_document_context(
            &self,
        ) -> BoxFuture<'static, Option<crate::host_document::CursorContext>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            boxed(async move {
                entered.notify_one();
                release.notified().await;
                Some(crate::host_document::CursorContext {
                    before: "cancelled original".into(),
                    after: String::new(),
                    selection: String::new(),
                })
            })
        }
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            boxed(async { Ok(HostContextCapture::default()) })
        }
    }
    let data = TestDataDir::new("cancel-document-context");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.host_actions = Arc::new(FakeHost::default());
    dependencies.text_inserter = Arc::new(FakeInserter);
    dependencies.dictation_engine = Arc::new(engine.clone());
    dependencies.services.host_context = Arc::new(PendingDocument {
        entered: entered.clone(),
        release: release.clone(),
    });
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data.path().into(),
                ..Default::default()
            },
            dependencies,
        )
        .unwrap(),
    );
    let mut prefs = backend.get_preferences();
    prefs.cursor_context_enabled = true;
    backend.set_preferences(prefs.clone()).unwrap();
    backend.start().await.unwrap();
    let starting = tokio::spawn({
        let backend = backend.clone();
        async move { backend.start_dictation().await }
    });
    entered.notified().await;
    backend.cancel_dictation(None).await.unwrap();
    release.notify_one();
    assert_eq!(
        starting.await.unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    assert!(engine.contexts().is_empty());
    prefs.cursor_context_enabled = false;
    backend.set_preferences(prefs).unwrap();
    let next = backend.start_dictation().await.unwrap();
    assert!(engine
        .contexts()
        .iter()
        .all(|context| context.polish.document_context.is_none()));
    backend.cancel_dictation(Some(next)).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn realtime_recording_fault_finishes_once_and_rejects_stale_reports() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    backend
        .engine_progress_sink()
        .publish(
            session_id,
            EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                text: "recognized draft".into(),
                offset: 0,
                is_final: false,
            }),
        )
        .unwrap();
    let error = BackendError::new(BackendErrorCode::Platform, "device disconnected");
    backend
        .engine_progress_sink()
        .publish(session_id, EngineProgress::RecordingFault(error.clone()))
        .unwrap();
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Failed);

    backend
        .report_recording_fault(session_id, error.clone())
        .await
        .unwrap();
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].error_code.as_deref(), Some("recordingFailed"));
    assert_eq!(history[0].raw_transcript, "recognized draft");
    assert_eq!(
        history[0].asr_transcript.as_deref(),
        Some("recognized draft")
    );
    assert!(history[0].final_text.is_empty());
    let next_session = backend.start_dictation().await.unwrap();
    assert_eq!(
        backend
            .report_recording_fault(session_id, error)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(backend.list_history().unwrap().len(), 1);
    assert_eq!(backend.snapshot().dictation.session_id, Some(next_session));
    backend.cancel_dictation(Some(next_session)).await.unwrap();
}

#[tokio::test]
async fn recording_fault_preserves_draft_and_audio_but_explicit_cancel_discards_audio() {
    let data_dir = TestDataDir::new("recording-fault-retention");
    let engine = crate::PipelineDictationEngine::new(
        Arc::new(crate::ExternalAudioRecorder::with_recordings_directory(
            data_dir.path().join("recordings"),
        )),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "complete", 1000,
        )),
        Arc::new(crate::testing::FixtureTextPolisher::successful("complete")),
    );
    let backend = backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine));
    backend.start().await.unwrap();
    let pcm = vec![1, 0, 2, 0];
    let id = backend.start_external_dictation().await.unwrap();
    backend.feed_external_pcm(id, &pcm).unwrap();
    backend
        .engine_progress_sink()
        .publish(
            id,
            EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                text: "unfinished draft".into(),
                offset: 0,
                is_final: false,
            }),
        )
        .unwrap();
    backend
        .report_recording_fault(
            id,
            BackendError::new(BackendErrorCode::Platform, "fixture backlog"),
        )
        .await
        .unwrap();
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].raw_transcript, "unfinished draft");
    assert!(history[0].final_text.is_empty());
    assert_eq!(history[0].has_audio_recording, Some(true));
    let wav =
        crate::fs_ops::read(data_dir.path().join("recordings").join(format!("{id}.wav"))).unwrap();
    assert_eq!(crate::audio::decode_dictation_wav(&wav).unwrap(), pcm);

    let next = backend.start_external_dictation().await.unwrap();
    backend.feed_external_pcm(next, &pcm).unwrap();
    backend.cancel_dictation(Some(next)).await.unwrap();
    assert!(!data_dir
        .path()
        .join("recordings")
        .join(format!("{next}.wav"))
        .exists());
    assert_eq!(backend.list_history().unwrap().len(), 1);
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn recording_readiness_waits_for_the_first_pcm_even_when_its_meter_is_zero() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    assert_eq!(
        backend.snapshot().dictation.phase,
        DictationPhase::Recording
    );
    assert_eq!(
        serde_json::to_value(backend.snapshot().dictation).unwrap()["recordingReady"],
        false
    );
    let before = backend.replay_events_after(0).latest_sequence;
    backend
        .engine_progress_sink()
        .publish(
            session_id,
            EngineProgress::RecordingLevel {
                elapsed_ms: 0,
                level: 0.0,
            },
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(backend.snapshot().dictation).unwrap()["recordingReady"],
        true
    );
    assert!(
        backend.replay_events_after(0).latest_sequence > before,
        "zero first meter must still publish readiness"
    );
    backend.cancel_dictation(None).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn recording_limit_requests_the_normal_dictation_stop_path() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    let mut events = backend.subscribe();

    backend
        .engine_progress_sink()
        .publish(session_id, EngineProgress::RecordingLimitReached)
        .unwrap();

    let request = std::iter::from_fn(|| events.try_recv().ok()).find_map(|event| match event {
        crate::events::BackendEvent {
            session_id: Some(id),
            kind: BackendEventKind::RecordingControlRequested(request),
            ..
        } if id == session_id => Some(request),
        _ => None,
    });
    assert_eq!(
        request.map(|request| request.action),
        Some(crate::events::RecordingControlAction::Stop)
    );

    backend.cancel_dictation(Some(session_id)).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn unconfigured_cloud_capture_switches_only_with_an_installed_local_model() {
    let data_dir = TestDataDir::new("unconfigured-cloud-local-switch");
    let mut backend = backend_with_config_and_engine(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::for_profile(crate::PlatformProfile::windows())
        },
        Arc::new(FakeEngine),
    );
    backend.deps.services.model_store = Some(Arc::new(
        crate::ModelStore::new(
            crate::ModelStoreConfig::new(data_dir.path().join("models")).unwrap(),
        )
        .unwrap(),
    ));
    let channel = backend
        .create_channel(ChannelKind::Asr, "whisper".into(), "Cloud ASR".into())
        .await
        .unwrap();
    backend
        .set_active_provider(ProviderSlot::Asr, channel.clone())
        .await
        .unwrap();
    let options = DictationStartOptions::default();
    let capture =
        || backend.capture_dictation_context(&options, DictationContextPurpose::Dictation);
    assert_eq!(capture().await.unwrap().asr.provider_type, "whisper");
    let target =
        crate::LocalAsrTarget::parse(crate::LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh")
            .unwrap();
    let dir = backend
        .deps
        .services
        .model_store
        .as_ref()
        .unwrap()
        .model_dir(&target)
        .unwrap();
    crate::fs_ops::create_dir_all(&dir).unwrap();
    for (file, bytes) in [
        (crate::MODEL_READY_SENTINEL, "ready"),
        ("model.int8.onnx", "model"),
        ("tokens.txt", "tokens"),
    ] {
        crate::fs_ops::write(dir.join(file), bytes).unwrap();
    }
    let local = capture().await.unwrap();
    assert_eq!(local.asr.provider_type, "sherpa-onnx-local");
    assert_eq!(local.asr.model.as_deref(), Some("sense-voice-small-zh"));
    backend
        .deps
        .credential_store
        .write(
            crate::CredentialKey::new(
                crate::CredentialNamespace::Asr,
                Some(channel),
                "asr.api_key",
            )
            .unwrap(),
            crate::SecretValue::new("fixture-key"),
        )
        .await
        .unwrap();
    assert_eq!(capture().await.unwrap().asr.provider_type, "whisper");
}

#[tokio::test]
async fn final_insertion_uses_polished_text_not_raw_transcript() {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};

    let data_dir = TestDataDir::new("polished-final-insertion");
    let inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let engine = FixtureDictationEngine::successful("raw transcript", "polished final");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(inserter.clone()),
            dictation_engine: Arc::new(engine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();

    let result = backend.stop_dictation().await.unwrap();
    assert_eq!(result.raw_text, "raw transcript");
    assert_eq!(result.polished_text, "polished final");
    assert_eq!(
        inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(session_id),
            FixtureInsertionAction::Insert {
                session_id,
                text: "polished final".into(),
            },
        ]
    );
}

#[tokio::test]
async fn context_capture_is_already_a_cancellable_dictation_session() {
    struct SlowContext {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl HostContextAdapter for SlowContext {
        fn capture(
            &self,
            include_cursor: bool,
        ) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            boxed(async move {
                if include_cursor {
                    entered.notify_one();
                    release.notified().await;
                }
                Ok(HostContextCapture::default())
            })
        }
    }
    let data_dir = TestDataDir::new("cancel-context-capture");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let mut services = crate::domains::BackendServices::unsupported();
    services.host_context = Arc::new(SlowContext {
        entered: entered.clone(),
        release: release.clone(),
    });
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                voice_activation_runtime: None,
                host_actions: Arc::new(FakeHost::default()),
                text_inserter: Arc::new(FakeInserter),
                dictation_engine: Arc::new(FakeEngine),
                services,
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap(),
    );
    let mut preferences = backend.get_preferences();
    preferences.cursor_context_enabled = true;
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let start = tokio::spawn({
        let backend = backend.clone();
        async move { backend.start_dictation().await }
    });
    entered.notified().await;
    let cancelled = backend.cancel_active_voice_session(None).await;
    release.notify_one();
    let result = start.await.unwrap();
    assert!(
        cancelled.is_ok(),
        "Esc must own the session even while AX/credentials are being captured"
    );
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    let mut preferences = backend.get_preferences();
    preferences.cursor_context_enabled = false;
    backend.set_preferences(preferences).unwrap();
    backend.start_dictation().await.unwrap();
    backend.cancel_dictation(None).await.unwrap();
}

#[tokio::test]
async fn long_recording_final_asr_is_saved_before_polishing_begins() {
    for elapsed_ms in [300_000, 300_001] {
        let (backend, _) = backend();
        backend.start().await.unwrap();
        let session = backend.start_dictation().await.unwrap();
        let progress = backend.engine_progress_sink();
        progress
            .publish(
                session,
                EngineProgress::RecordingLevel {
                    elapsed_ms,
                    level: 0.5,
                },
            )
            .unwrap();
        progress
            .publish(session, EngineProgress::Stage(EngineStage::Transcribing))
            .unwrap();
        let raw = format!("{}final detail", "complete transcript. ".repeat(1_500));
        progress
            .publish(
                session,
                EngineProgress::TranscriptDelta(crate::types::TranscriptDelta {
                    text: raw.clone(),
                    offset: 0,
                    is_final: true,
                }),
            )
            .unwrap();
        let entry = backend
            .list_history()
            .unwrap()
            .into_iter()
            .find(|entry| entry.id == session.to_string());
        if elapsed_ms > crate::long_recording::THRESHOLD_MS {
            let entry = entry.unwrap();
            assert_eq!(entry.raw_transcript, raw);
            assert_eq!(entry.duration_ms, Some(elapsed_ms));
            assert!(entry.final_text.is_empty());
            assert_eq!(entry.insert_status, HistoryInsertStatus::NotRequested);
        } else {
            assert!(
                entry.is_none(),
                "normal foreground dictation must not gain an early history row"
            );
        }
        assert_eq!(
            backend.snapshot().dictation.phase,
            DictationPhase::Transcribing
        );
        backend.cancel_dictation(Some(session)).await.unwrap();
    }
}

#[tokio::test]
async fn cancellation_while_engine_starts_never_reenters_recording() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let data_dir = TestDataDir::new("cancel-during-start");
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                voice_activation_runtime: None,
                host_actions: Arc::new(FakeHost::default()),
                text_inserter: Arc::new(FakeInserter),
                dictation_engine: Arc::new(BlockingStartEngine {
                    entered: Arc::clone(&entered),
                    release: Arc::clone(&release),
                }),
                task_spawner: Arc::new(TokioTaskSpawner),
                credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
                services: crate::domains::BackendServices::unsupported(),
                local_asr_runtime: None,
                github_identity: Default::default(),
                mobile_product_whitelist: false,
                marketplace_config: None,
                selection_runtime: None,
                selection_polisher: None,
                qa_runtime: None,
            },
        )
        .unwrap(),
    );
    backend.start().await.unwrap();
    let mut events = backend.subscribe();
    let starting_backend = Arc::clone(&backend);
    let start_task = tokio::spawn(async move { starting_backend.start_dictation().await });
    entered.notified().await;

    let session = backend.snapshot().dictation.session_id.unwrap();
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Starting);
    backend.cancel_dictation(Some(session)).await.unwrap();
    release.notify_one();
    assert_eq!(
        start_task.await.unwrap().unwrap_err().code,
        BackendErrorCode::Cancelled
    );
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);

    let mut saw_recording_after_cancel = false;
    let mut cancelled_sequence = None;
    while let Ok(event) = events.try_recv() {
        if matches!(
            event.kind,
            BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                phase: DictationPhase::Cancelled,
                ..
            })
        ) {
            cancelled_sequence = Some(event.sequence);
        }
        if cancelled_sequence.is_some_and(|sequence| event.sequence > sequence)
            && matches!(
                event.kind,
                BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                    phase: DictationPhase::Recording,
                    ..
                })
            )
        {
            saw_recording_after_cancel = true;
        }
    }
    assert!(!saw_recording_after_cancel);
}

#[tokio::test]
async fn captured_duration_ms_updates_session_elapsed_ms_for_long_recording_threshold() {
    struct DualClockEngine {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    impl DictationEngine for DualClockEngine {
        fn start(
            &self,
            session_id: SessionId,
            _context: Arc<DictationContext>,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async move {
                progress.publish(session_id, EngineProgress::CaptureReady)?;
                progress.publish(
                    session_id,
                    EngineProgress::RecordingLevel {
                        elapsed_ms: 299_500,
                        level: 0.1,
                    },
                )?;
                Ok(())
            })
        }

        fn finish(
            &self,
            session_id: SessionId,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            boxed(async move {
                progress
                    .publish(session_id, EngineProgress::CapturedDurationMs(300_001))
                    .map_err(EngineFailure::from)?;
                progress
                    .publish(
                        session_id,
                        EngineProgress::TranscriptDelta(crate::types::TranscriptDelta {
                            text: "long recovered text".to_string(),
                            offset: 0,
                            is_final: true,
                        }),
                    )
                    .map_err(EngineFailure::from)?;
                progress
                    .publish(session_id, EngineProgress::Stage(EngineStage::Polishing))
                    .map_err(EngineFailure::from)?;
                entered.notify_one();
                release.notified().await;
                Ok(EngineResult {
                    corrections_applied: false,
                    raw_text: "long recovered text".to_string(),
                    asr_transcript: None,
                    polished_text: "long polished text".to_string(),
                    polish_source: None,
                    duration_ms: 300_001,
                    provider_failure: None,
                    polish_failed: false,
                    asr_ms: Some(50),
                    polish_ms: Some(25),
                    has_audio_recording: Some(true),
                    asr_call_label: None,
                    llm_call_label: None,
                })
            })
        }

        fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
    }

    let data_dir = TestDataDir::new("captured-duration-ms-long-recording");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let engine = Arc::new(DualClockEngine {
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
    });
    let backend = Arc::new(backend_with_dictation_engine(
        data_dir.path().to_path_buf(),
        engine,
    ));
    backend.start().await.unwrap();

    let session_id = backend.start_dictation().await.unwrap();
    assert_eq!(backend.snapshot().dictation.elapsed_ms, 299_500);

    let stop = tokio::spawn({
        let backend = Arc::clone(&backend);
        async move { backend.stop_dictation().await }
    });
    entered.notified().await;

    let mid_history = backend.list_history().unwrap();
    assert_eq!(mid_history.len(), 1);
    assert_eq!(mid_history[0].id, session_id.to_string());
    assert_eq!(mid_history[0].error_code.as_deref(), Some("recording"));
    assert_eq!(mid_history[0].raw_transcript, "long recovered text");
    assert_eq!(mid_history[0].duration_ms, Some(300_001));

    release.notify_one();
    let result = stop.await.unwrap().unwrap();
    assert_eq!(result.polished_text, "long polished text");

    let final_history = backend.list_history().unwrap();
    assert_eq!(final_history.len(), 1);
    assert_eq!(final_history[0].error_code, None);
    assert_eq!(final_history[0].final_text, "long polished text");
}

#[tokio::test]
async fn pipeline_asr_failure_preserves_archive_and_timing_diagnostics() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-asr-diagnostics-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::dictation_engine::PipelineDictationEngine::new(
        Arc::new(
            crate::testing::FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                vec![(80, 0.5)],
            )
            .with_archived_recording(true),
        ),
        Arc::new(crate::testing::FixtureTranscriptionEngine::failing(
            BackendError::new(BackendErrorCode::Provider, "fixture ASR failure"),
        )),
        Arc::new(crate::testing::FixtureTextPolisher::successful("unused")),
    );
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(crate::testing::FixtureTextInserter::with_outcome(
                InsertOutcome::Inserted,
            )),
            dictation_engine: Arc::new(engine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.expect_err("ASR must fail");

    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].error_code.as_deref(), Some("transcribeFailed"));
    assert_eq!(history[0].has_audio_recording, Some(true));
    assert!(history[0].asr_ms.is_some());

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn stop_during_provider_preparation_releases_capture_before_finalization() {
    use crate::ports::{
        ActiveRecording, AudioConsumer, AudioRecorder, PreparedTranscription, RecordingArchive,
        RecordingProgressSink, TextStreamSink, TranscriptionEngine, TranscriptionSession,
    };
    use crate::testing::{FixtureAudioRecorder, FixtureTextPolisher, FixtureTranscriptionEngine};

    struct BlockedPreparation {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        transcriber: FixtureTranscriptionEngine,
    }
    impl TranscriptionEngine for BlockedPreparation {
        fn prepare(
            self: Arc<Self>,
            session_id: SessionId,
            context: Arc<DictationContext>,
        ) -> BoxFuture<'static, Result<Arc<dyn PreparedTranscription>, BackendError>> {
            Box::pin(async move {
                self.entered.notify_one();
                self.release.notified().await;
                Arc::new(self.transcriber.clone())
                    .prepare(session_id, context)
                    .await
            })
        }
        fn start(
            &self,
            session_id: SessionId,
            context: Arc<DictationContext>,
            partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
            self.transcriber.start(session_id, context, partials)
        }
    }

    struct Recorder {
        inner: FixtureAudioRecorder,
        stop_fails: bool,
        archive: Arc<Mutex<Option<Arc<dyn RecordingArchive>>>>,
    }
    struct Recording {
        inner: Box<dyn ActiveRecording>,
        stop_fails: bool,
    }
    impl ActiveRecording for Recording {
        fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
            self.inner.archive()
        }
        fn stop(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
            let Recording { inner, stop_fails } = *self;
            let stopping = inner.stop();
            Box::pin(async move {
                stopping.await?;
                if stop_fails {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "fixture stop failure",
                    ))
                } else {
                    Ok(())
                }
            })
        }
    }
    impl AudioRecorder for Recorder {
        fn start(
            &self,
            session_id: SessionId,
            context: Arc<DictationContext>,
            consumer: Arc<dyn AudioConsumer>,
            progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            let starting = self.inner.start(session_id, context, consumer, progress);
            let archive = self.archive.clone();
            let stop_fails = self.stop_fails;
            Box::pin(async move {
                let recording = starting.await?;
                *archive.lock().unwrap() = recording.archive();
                Ok(Box::new(Recording {
                    inner: recording,
                    stop_fails,
                }) as Box<dyn ActiveRecording>)
            })
        }
    }

    for stable in [false, true] {
        for publish_level in [false, true] {
            for (stop_before_start, drop_stop, stop_fails) in [
                (false, false, false),
                (true, false, false),
                (true, true, false),
                (false, false, true),
                (true, false, true),
            ] {
                let entered = Arc::new(tokio::sync::Notify::new());
                let release = Arc::new(tokio::sync::Notify::new());
                let recorder = FixtureAudioRecorder::new(
                    vec![[1u8, 0, 2, 0].repeat(800)],
                    if publish_level {
                        vec![(1, 0.1)]
                    } else {
                        vec![]
                    },
                )
                .with_archived_recording(true);
                let archive = Arc::new(Mutex::new(None));
                let transcriber = FixtureTranscriptionEngine::successful("captured prefix", 1);
                let mut deps = BackendDependencies::unsupported();
                deps.credential_store =
                    Arc::new(crate::credentials::InMemoryCredentialStore::default());
                deps.dictation_engine = Arc::new(crate::DictationEngineRouter::new(Arc::new(
                    crate::PipelineDictationEngine::new(
                        Arc::new(Recorder {
                            inner: recorder.clone(),
                            stop_fails,
                            archive: archive.clone(),
                        }),
                        Arc::new(BlockedPreparation {
                            entered: entered.clone(),
                            release: release.clone(),
                            transcriber: transcriber.clone(),
                        }),
                        Arc::new(FixtureTextPolisher::successful("unused")),
                    ),
                )));
                let data_dir = TestDataDir::new("stop-during-provider-preparation");
                let backend = Arc::new(
                    OpenLessBackend::new(
                        BackendConfig {
                            data_dir: data_dir.path().to_path_buf(),
                            ..Default::default()
                        },
                        deps,
                    )
                    .unwrap(),
                );
                // Isolate capture failures from the unconfigured-LLM warning.
                backend.activate_style_pack("builtin.raw").unwrap();
                backend.start().await.unwrap();
                let mut prefs = backend.get_preferences();
                prefs.stable_transcription_enabled = stable;
                prefs.record_audio_for_debug = true;
                backend.set_preferences(prefs).unwrap();
                let options = DictationStartOptions {
                    insert_text: false,
                    ..Default::default()
                };
                let reservation = backend.reserve_dictation_session(&options, None).unwrap();
                let session_id = reservation.session_id;
                let mut events = backend.subscribe();
                let mut stopping = Some(Box::pin(backend.stop_dictation()));
                if stop_before_start {
                    assert!(futures_util::poll!(stopping.as_mut().unwrap().as_mut()).is_pending());
                    tokio::task::yield_now().await;
                    assert!(futures_util::poll!(stopping.as_mut().unwrap().as_mut()).is_pending());
                }
                if drop_stop {
                    drop(stopping.take());
                }
                let starting = tokio::spawn({
                    let backend = backend.clone();
                    async move { backend.start_reserved_dictation(reservation, options).await }
                });
                entered.notified().await;
                let wait_for_stop = async {
                    while recorder.stop_count() == 0 {
                        if let Some(stopping) = stopping.as_mut() {
                            tokio::select! {
                                result = stopping => panic!("finalized before provider preparation: {result:?}"),
                                _ = tokio::task::yield_now() => {}
                            }
                        } else {
                            tokio::task::yield_now().await;
                        }
                    }
                };
                let stopped_before_prepare =
                    tokio::time::timeout(std::time::Duration::from_secs(2), wait_for_stop).await;
                assert!(transcriber.pcm().is_empty());
                release.notify_one();
                assert_eq!(starting.await.unwrap().unwrap(), session_id);
                let result = match stopping {
                    Some(stopping) => stopping.await,
                    None => tokio::time::timeout(std::time::Duration::from_secs(2), async {
                        loop {
                            if let BackendEventKind::DictationCompleted(result) = events.recv().await.unwrap().kind {
                                break Ok(result);
                            }
                        }
                    }).await.expect("the original stop owns completion after its waiter drops"),
                };
                // A device can disconnect after delivering valid audio. Keep the captured samples.
                let result = result.unwrap();
                assert_eq!(result.session_id, session_id);
                assert_eq!(result.polished_text, "captured prefix");
                assert_eq!(transcriber.pcm(), [1u8, 0, 2, 0].repeat(800));
                assert_eq!(
                    backend.list_history().unwrap()[0].error_code.as_deref(),
                    None,
                    "a dropped capture stream must not be recorded as a transcription failure",
                );
                assert_eq!(recorder.stop_count(), 1);
                assert!(archive.lock().unwrap().as_ref().unwrap().is_available());
                assert_eq!(
                    backend.list_history().unwrap()[0].has_audio_recording,
                    Some(true)
                );
                assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
                assert!(stopped_before_prepare.is_ok(), "Stop kept capture open: stable={stable}, level={publish_level}, early={stop_before_start}, dropped={drop_stop}, failed={stop_fails}");
            }
        }
    }
}

#[tokio::test]
async fn external_audio_uses_the_same_pipeline_and_is_strictly_session_scoped() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-external-audio-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let transcription = crate::testing::FixtureTranscriptionEngine::successful("raw", 125);
    let recorder = crate::AudioRecorderRouter::new(
        Arc::new(crate::testing::FixtureAudioRecorder::new(
            Vec::new(),
            Vec::new(),
        )),
        crate::ExternalAudioRecorder::default(),
    );
    let engine = crate::PipelineDictationEngine::new(
        Arc::new(recorder),
        Arc::new(transcription.clone()),
        Arc::new(crate::testing::FixtureTextPolisher::successful("polished")),
    );
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine));
    backend.start().await.unwrap();

    let session_id = backend.start_external_dictation().await.unwrap();
    assert_eq!(
        backend
            .feed_external_pcm(SessionId::new(), &[1, 0])
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    backend
        .feed_external_pcm(session_id, &[1u8, 0, 2, 0].repeat(800))
        .unwrap();
    assert_eq!(backend.snapshot().dictation.elapsed_ms, 100);
    let result = backend.stop_dictation_session(session_id).await.unwrap();
    assert_eq!(result.polished_text, "polished");
    assert_eq!(transcription.pcm(), [1u8, 0, 2, 0].repeat(800));
    assert_eq!(
        backend
            .feed_external_pcm(session_id, &[3, 0])
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );

    let cancelled_session = backend.start_external_dictation().await.unwrap();
    backend
        .feed_external_pcm(cancelled_session, &[4, 0])
        .unwrap();
    backend
        .cancel_dictation(Some(cancelled_session))
        .await
        .unwrap();
    assert_eq!(
        backend
            .feed_external_pcm(cancelled_session, &[5, 0])
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn stalled_input_location_is_bounded_before_recording_and_stop_stays_bound() {
    use std::time::Duration;
    use tokio::time::{pause, resume, sleep, timeout};

    struct SlowLocation(Arc<tokio::sync::Semaphore>);
    impl HostContextAdapter for SlowLocation {
        fn capture_input_location(&self) -> BoxFuture<'static, Option<String>> {
            let permit = self.0.clone().try_acquire_owned().unwrap();
            boxed(async move {
                let _permit = permit;
                std::future::pending().await
            })
        }

        fn capture(
            &self,
            include: bool,
        ) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            boxed(async move {
                assert!(include);
                tokio::time::sleep(Duration::from_millis(100)).await;
                Ok(HostContextCapture {
                    front_app: Some("Fixture editor".into()),
                    cursor_context: Some("fixture context".into()),
                })
            })
        }
    }

    let data = TestDataDir::new("bounded-input-location");
    let engine = crate::testing::FixtureDictationEngine::successful("spoken", "result");
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = Arc::new(crate::InMemoryCredentialStore::default());
    deps.host_actions = Arc::new(FakeHost::default());
    deps.text_inserter = Arc::new(FakeInserter);
    deps.dictation_engine = Arc::new(engine.clone());
    let location = Arc::new(tokio::sync::Semaphore::new(1));
    deps.services.host_context = Arc::new(SlowLocation(location.clone()));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data.path().into(),
            ..BackendConfig::for_profile(crate::PlatformProfile::macos(false))
        },
        deps,
    )
    .unwrap();
    let mut prefs = backend.get_preferences();
    prefs.cursor_context_enabled = true;
    let style = prefs.active_style_pack_id.clone();
    backend.set_preferences(prefs).unwrap();
    backend.start().await.unwrap();

    for cancel in [true, false] {
        pause();
        let mut start = std::pin::pin!(backend.start_dictation());
        assert!(futures_util::poll!(start.as_mut()).is_pending());
        assert_eq!(location.available_permits(), 0);
        let id = backend.snapshot().dictation.session_id.unwrap();
        sleep(Duration::from_millis(110)).await;
        assert!(futures_util::poll!(start.as_mut()).is_pending());
        assert!(!backend.snapshot().dictation.recording_ready);
        assert!(engine.contexts().is_empty());
        if cancel {
            timeout(Duration::from_secs(2), backend.cancel_dictation(Some(id)))
                .await
                .unwrap()
                .unwrap();
        }
        let mut stop = std::pin::pin!(backend.stop_dictation());
        if !cancel {
            assert!(futures_util::poll!(stop.as_mut()).is_pending());
        }
        sleep(Duration::from_millis(150)).await;
        // The 100 ms app read and the 250 ms scene budget must overlap.
        let polled = futures_util::poll!(start.as_mut());
        assert_eq!(location.available_permits(), 1);
        resume();
        let result = match polled {
            std::task::Poll::Ready(result) => result,
            std::task::Poll::Pending => timeout(Duration::from_secs(2), start).await.unwrap(),
        };
        if cancel {
            assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
            assert!(engine.contexts().is_empty());
            continue;
        }
        assert_eq!(result.unwrap(), id);
        assert!(!backend.snapshot().dictation.recording_ready);
        let contexts = engine.contexts();
        assert_eq!(contexts.len(), 1);
        assert_eq!(
            contexts[0].polish.front_app.as_deref(),
            Some("Fixture editor")
        );
        assert_eq!(
            contexts[0].polish.cursor_context.as_deref(),
            Some("fixture context")
        );
        assert_eq!(contexts[0].polish.style_pack_id, style);
        backend
            .engine_progress_sink()
            .publish(
                id,
                EngineProgress::RecordingLevel {
                    elapsed_ms: 0,
                    level: 0.0,
                },
            )
            .unwrap();
        assert!(backend.snapshot().dictation.recording_ready);
        let finished = timeout(Duration::from_secs(2), stop)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(finished.session_id, id);
        assert_eq!(finished.raw_text, "spoken");
    }
}
