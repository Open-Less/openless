use super::*;

#[tokio::test]
async fn edit_observation_is_core_gated_and_rejects_stale_reports() {
    let data_dir = TestDataDir::new("edit-observation");
    let observation = Arc::new(FakeEditObservation::default());
    let mut services = crate::domains::BackendServices::unsupported();
    services.edit_observation = observation.clone();
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services,
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.vocabulary_learning_enabled = true;
    preferences.cursor_context_enabled = false;
    assert!(
        !preferences.cursor_context_enabled,
        "learning must not require uploading cursor context"
    );
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    let observation_id = {
        let sinks = observation.sinks.lock().unwrap();
        assert_eq!(sinks[0].session_id(), Some(session_id));
        sinks[0]
            .observation_id()
            .expect("host needs observation identity")
    };
    assert_eq!(
        observation.typed_texts.lock().unwrap().as_slice(),
        ["polished"]
    );
    let edit = crate::host_document::EditPair {
        source: "polished".into(),
        target: "Polished".into(),
        before: String::new(),
        after: String::new(),
    };
    observation.publish(0, edit.clone());
    assert_eq!(backend.pending_corrections().len(), 1);
    assert_eq!(
        backend.pending_corrections()[0].observation_id,
        Some(observation_id)
    );

    backend.dismiss_pending_corrections();
    let mut preferences = backend.get_preferences();
    preferences.vocabulary_learning_enabled = false;
    backend
        .update_settings(
            preferences,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    observation.publish(0, edit);
    assert!(backend.pending_corrections().is_empty());
}

#[tokio::test]
async fn delayed_cancel_reply_cannot_hide_a_successor_session() {
    let (backend, host) = backend();
    backend.start().await.unwrap();
    let first = backend.start_dictation().await.unwrap();
    let mut cancelling = Box::pin(backend.cancel_dictation(Some(first)));
    assert!(futures_util::poll!(cancelling.as_mut()).is_pending());
    // Run executor-owned native cleanup, but intentionally do not resume
    // its caller. Releasing resources must not authorize a late Hide of B.
    let second = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            match backend.start_dictation().await {
                Ok(id) => break id,
                Err(error) if error.code == BackendErrorCode::Busy => {
                    tokio::task::yield_now().await;
                }
                Err(error) => panic!("unexpected start failure: {error}"),
            }
        }
    })
    .await
    .unwrap();
    cancelling.await.unwrap();
    assert_eq!(backend.snapshot().dictation.session_id, Some(second));
    assert_eq!(
        host.0.lock().unwrap().last(),
        Some(&HostAction::ShowDictationFeedback)
    );
    backend.cancel_dictation(Some(second)).await.unwrap();
}

#[tokio::test]
async fn question_prefix_handoff_cancels_dictation_and_discards_its_late_release() {
    let data_dir = TestDataDir::new("question-prefix-handoff");
    let engine = crate::testing::FixtureDictationEngine::successful("must not insert", "unused");
    let qa = Arc::new(FakeQaControl::default());
    let mut deps = BackendDependencies::unsupported();
    deps.dictation_engine = Arc::new(engine.clone());
    deps.host_actions = Arc::new(FakeHost::default());
    deps.text_inserter = Arc::new(crate::testing::FixtureTextInserter::with_outcome(
        InsertOutcome::Inserted,
    ));
    deps.credential_store = llm_configured_credentials();
    deps.services.qa = qa.clone();
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..Default::default()
        },
        deps,
    )
    .unwrap();
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.hotkey.mode = crate::HotkeyMode::Hold;
    backend.set_preferences(prefs).unwrap();
    let at = std::time::Instant::now();
    backend
        .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Pressed { press_id: 7, at })
        .await
        .unwrap();
    assert_eq!(
        backend.snapshot().dictation.phase,
        DictationPhase::Recording
    );
    backend
        .start_voice_question_from_recording_key()
        .await
        .unwrap();
    assert_eq!(qa.starts.load(Ordering::Acquire), 1);
    backend
        .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
            press_id: 7,
            at: std::time::Instant::now(),
        })
        .await
        .unwrap();
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(backend.list_history().unwrap().is_empty());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn cancelling_wrong_session_is_rejected_without_mutating_state() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let active = backend.start_dictation().await.unwrap();
    let wrong = SessionId::new();
    let error = backend.cancel_dictation(Some(wrong)).await.unwrap_err();
    assert_eq!(error.code, BackendErrorCode::InvalidArgument);
    assert_eq!(backend.snapshot().dictation.session_id, Some(active));
}

#[tokio::test]
async fn cancellation_emits_cancelled_state_and_clears_the_session() {
    let (backend, host) = backend();
    let mut events = backend.subscribe();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(session)).await.unwrap();

    assert_eq!(
        backend.snapshot().dictation,
        DictationStateSnapshot::default()
    );
    assert_eq!(
        *host.0.lock().unwrap(),
        vec![
            HostAction::ShowDictationFeedback,
            HostAction::HideDictationFeedback
        ]
    );
    let mut saw_cancelled = false;
    while let Ok(event) = events.try_recv() {
        if matches!(
            event.kind,
            BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                phase: DictationPhase::Cancelled,
                ..
            })
        ) {
            saw_cancelled = true;
        }
    }
    assert!(saw_cancelled);
    assert_eq!(
        backend.stop_dictation().await.unwrap_err().code,
        BackendErrorCode::InvalidState
    );
}

#[tokio::test]
async fn engine_receives_start_finish_and_cancel_lifecycle_calls() {
    use crate::testing::{
        FixtureDictationEngine, FixtureEngineAction, FixtureInsertionAction, FixtureTextInserter,
    };

    let completed_engine = FixtureDictationEngine::successful("raw", "polished");
    let completed_inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let completed_data_dir = TestDataDir::new("engine-lifecycle-completed");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: completed_data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(completed_inserter.clone()),
            dictation_engine: Arc::new(completed_engine.clone()),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    backend.start().await.unwrap();
    let completed = backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();
    assert_eq!(
        completed_engine.actions(),
        vec![
            FixtureEngineAction::Start(completed),
            FixtureEngineAction::Finish(completed),
        ]
    );
    assert_eq!(
        completed_inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(completed),
            FixtureInsertionAction::Insert {
                session_id: completed,
                text: "polished".to_string(),
            },
        ]
    );

    let cancelled_engine = FixtureDictationEngine::successful("raw", "polished");
    let cancelled_inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let cancelled_data_dir = TestDataDir::new("engine-lifecycle-cancelled");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: cancelled_data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(cancelled_inserter.clone()),
            dictation_engine: Arc::new(cancelled_engine.clone()),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    backend.start().await.unwrap();
    let cancelled = backend.start_dictation().await.unwrap();
    backend.cancel_dictation(Some(cancelled)).await.unwrap();
    assert_eq!(
        cancelled_engine.actions(),
        vec![
            FixtureEngineAction::Start(cancelled),
            FixtureEngineAction::Cancel(cancelled),
        ]
    );
    assert_eq!(
        cancelled_inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(cancelled),
            FixtureInsertionAction::Cancel(cancelled),
        ]
    );

    let shutdown_engine = FixtureDictationEngine::successful("raw", "polished");
    let shutdown_inserter = FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let shutdown_data_dir = TestDataDir::new("engine-lifecycle-shutdown");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: shutdown_data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(shutdown_inserter.clone()),
            dictation_engine: Arc::new(shutdown_engine.clone()),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services: crate::domains::BackendServices::unsupported(),
            local_asr_runtime: None,
            voice_activation_runtime: None,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        },
    )
    .unwrap();
    backend.start().await.unwrap();
    let interrupted = backend.start_dictation().await.unwrap();
    backend.shutdown().await.unwrap();
    assert_eq!(
        shutdown_engine.actions(),
        vec![
            FixtureEngineAction::Start(interrupted),
            FixtureEngineAction::Cancel(interrupted),
        ]
    );
    assert_eq!(
        shutdown_inserter.actions(),
        vec![
            FixtureInsertionAction::Prepare(interrupted),
            FixtureInsertionAction::Cancel(interrupted),
        ]
    );
}

#[tokio::test]
async fn runtime_restore_cancelled_apply_ticket_stays_busy_until_native_completion() {
    let (backend, _) = backend_with_original_protection(true);
    let service = &backend.services().selection_voice;
    let session = service
        .begin(crate::domains::SelectionCapture {
            text: "fixture".into(),
            source_app: None,
        })
        .await
        .unwrap();
    service.mark_processing(session).await.unwrap();
    service
        .set_preview(crate::domains::SelectionVoicePreviewUpdate {
            session_id: session,
            owner_session_id: None,
            text: "replacement".into(),
            summary: None,
        })
        .await
        .unwrap();
    let ticket = service
        .begin_preview_apply(None, "replacement".into())
        .unwrap();
    assert_eq!(
        service
            .apply_at_focus(ticket.ticket_id)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    service.cancel(Some(session)).await.unwrap();
    assert!(
        !service.runtime_restore_idle(),
        "cancel does not complete a native apply ticket"
    );
    assert_eq!(
        service
            .finish_preview_apply(
                ticket.ticket_id,
                crate::domains::SelectionVoiceApplyOutcome::Failed
            )
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Cancelled
    );
    assert!(service.runtime_restore_idle());
}

#[tokio::test]
async fn runtime_restore_selection_cancel_retains_lease_after_waiter_drop() {
    let polisher = Arc::new(RestoreCancelPolisher {
        entered: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
        drained: Arc::new(tokio::sync::Notify::new()),
    });
    let backend = runtime_restore_backend_with_polisher(polisher.clone());
    let mut preferences = backend.get_preferences();
    preferences.selection_polish_output_mode =
        crate::shared_types::SelectionPolishOutputMode::PreviewConfirm;
    backend
        .update_settings(
            preferences,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let selection = backend.services().selection.clone();
    selection
        .begin_polish(crate::domains::SelectionPolishRequest {
            selected_text: Some("fixture".into()),
            mode: crate::PolishMode::Raw,
            instruction: None,
        })
        .await
        .unwrap();
    let cancel = tokio::spawn(selection.cancel(None));
    polisher.entered.notified().await;
    assert_eq!(
        selection.snapshot().await.unwrap().phase,
        crate::domains::SelectionPhase::Cancelled
    );
    assert!(!selection.runtime_restore_idle());
    cancel.abort();
    assert!(cancel.await.unwrap_err().is_cancelled());
    assert!(!selection.runtime_restore_idle());
    polisher.release.notify_one();
    polisher.drained.notified().await;
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
    assert!(selection.runtime_restore_idle());
}
