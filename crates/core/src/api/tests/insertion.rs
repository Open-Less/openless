use super::*;

#[tokio::test]
async fn qa_handoff_releases_dictation_without_inserting_or_leaving_a_note() {
    let data_dir = TestDataDir::new("qa-dictation-handoff");
    let engine = crate::testing::FixtureDictationEngine::successful("question", "unused polish");
    let backend =
        backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let session = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::Undecided,
            ..Default::default()
        })
        .await
        .unwrap();
    let result = backend.stop_dictation_for_qa(session).await.unwrap();
    assert_eq!(result.raw_text, "question");
    assert_eq!(result.inserted, crate::types::InsertStatus::NotRequested);
    assert!(backend.list_history().unwrap().is_empty());
    let qa_session = SessionId::new();
    backend
        .voice_sessions
        .acquire(qa_session, crate::voice_session::VoiceSessionKind::Qa)
        .unwrap();
    backend.voice_sessions.release(qa_session);
    let contexts = engine.contexts();
    let context = contexts.last().unwrap();
    assert_eq!(context.output_target, DictationOutputTarget::Qa);
    assert!(!context.insertion.enabled);
    assert!(!context.uses_llm_polisher());
    backend.shutdown().await.unwrap();
}

/// Android IME contract: the caret snapshot taken at start informs polish for
/// ordinary dictation, quick notes and cloud notes alike, yet the result carries
/// only the polished text and nothing on disk ever holds the snapshot.
#[tokio::test]
async fn cursor_context_informs_polish_for_every_target_but_is_never_persisted() {
    struct ContextRecordingPolisher(Arc<Mutex<Vec<Option<String>>>>);
    impl crate::ports::TextPolisher for ContextRecordingPolisher {
        fn polish(
            &self,
            _session_id: SessionId,
            context: Arc<DictationContext>,
            _raw_text: String,
            _partials: Arc<dyn crate::ports::TextStreamSink>,
        ) -> BoxFuture<'static, Result<crate::ports::PolishOutput, BackendError>> {
            self.0
                .lock()
                .unwrap()
                .push(context.polish.cursor_context.clone());
            Box::pin(async { Ok(crate::ports::PolishOutput::text("polished words")) })
        }

        fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }
    fn files_containing(dir: &std::path::Path, needle: &str, found: &mut Vec<std::path::PathBuf>) {
        for entry in crate::fs_ops::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if crate::fs_ops::is_dir(&path) {
                files_containing(&path, needle, found);
            } else if crate::fs_ops::read(&path)
                .map(|bytes| bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
                .unwrap_or(false)
            {
                found.push(path);
            }
        }
    }

    const HOST_TEXT: &str = "host-document-text-7c1e";
    for target in ["dictation", "quick_note", "cloud_note"] {
        let data_dir =
            std::env::temp_dir().join(format!("openless-cursor-context-{}", uuid::Uuid::new_v4()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(crate::ExternalAudioRecorder::with_recordings_directory(
                data_dir.join("recordings"),
            )),
            Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
                "spoken words",
                1000,
            )),
            Arc::new(ContextRecordingPolisher(seen.clone())),
        );
        let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine));
        backend.start().await.unwrap();
        let mut prefs = backend.get_preferences();
        prefs.cursor_context_enabled = true;
        prefs.record_audio_for_debug = true;
        backend.set_preferences(prefs).unwrap();
        let id = backend
            .start_external_dictation_with_options(DictationStartOptions {
                insert_text: false,
                front_app: Some("com.example.notes".into()),
                cursor_context: Some(crate::prompts::cursor_context_input(HOST_TEXT, "")),
                ..DictationStartOptions::default()
            })
            .await
            .unwrap();
        backend.feed_external_pcm(id, &vec![1; 32000]).unwrap();
        if target == "cloud_note" {
            backend.set_dictation_cloud_note(id, true).unwrap();
        }
        let result = backend
            .stop_dictation_session_with_options(
                Some(id),
                DictationStopOptions {
                    quick_note: (target != "cloud_note").then_some(target == "quick_note"),
                    ..DictationStopOptions::default()
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.polished_text, "polished words", "{target}");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "{target}");
        assert!(
            seen[0]
                .as_deref()
                .is_some_and(|context| context.contains(HOST_TEXT)),
            "{target}: polish must still see the cursor context"
        );
        assert_eq!(
            backend.list_history().unwrap().is_empty(),
            target == "cloud_note",
            "{target}"
        );
        backend.shutdown().await.unwrap();
        let mut leaked = Vec::new();
        files_containing(&data_dir, HOST_TEXT, &mut leaked);
        assert!(
            leaked.is_empty(),
            "{target}: cursor context persisted in {leaked:?}"
        );
        // The scan is meaningful: what does get stored is readable the same way.
        let mut stored = Vec::new();
        files_containing(&data_dir, "polished words", &mut stored);
        assert_eq!(stored.is_empty(), target == "cloud_note", "{target}");
        crate::fs_ops::remove_dir_all(data_dir).unwrap();
    }
}

#[tokio::test]
async fn insertion_failure_persists_generated_text_and_releases_the_session() {
    crate::testing::logging::start();
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-insert-failure-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(crate::testing::FixtureTextInserter::failing(
                BackendError::new(BackendErrorCode::Platform, "fixture insertion failure"),
            )),
            dictation_engine: Arc::new(
                crate::testing::FixtureDictationEngine::successful_with_metadata(
                    "raw voice",
                    "generated text",
                    Some("polished source".to_string()),
                    600,
                ),
            ),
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
    let error = backend
        .stop_dictation()
        .await
        .expect_err("insertion must fail");

    assert_eq!(error.code, BackendErrorCode::Platform);
    assert!(backend.replay_events_after(0).events.iter().any(|event| {
        matches!(&event.kind, crate::BackendEventKind::DictationStateChanged(snapshot)
            if snapshot.phase == DictationPhase::Failed
                && snapshot.message.as_deref() == Some("insertFailed"))
    }));
    let logs = crate::testing::logging::matching(&format!(
        "[insert-diagnostics] session_id={session_id} "
    ));
    assert!(logs
        .iter()
        .any(|line| line.contains("attempt=1 operation=insert_final result=Err(Platform)")));
    assert!(!logs
        .iter()
        .any(|line| line.contains("generated text") || line.contains("fixture insertion failure")));
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, session_id.to_string());
    assert_eq!(history[0].raw_transcript, "raw voice");
    assert_eq!(history[0].final_text, "generated text");
    assert_eq!(history[0].polish_source.as_deref(), Some("polished source"));
    assert_eq!(history[0].error_code.as_deref(), Some("insertFailed"));
    assert_eq!(
        history[0].insert_status,
        crate::types::HistoryInsertStatus::Failed
    );
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(backend.list_activity().unwrap().is_empty());

    assert!(backend.unsaved_dictation_text(session_id, false).is_none());

    // Foreground capture skips the provisional write. Seed a stale draft for
    // this session so the final upsert encounters a real storage error.
    let failed = backend.start_dictation().await.unwrap();
    let mut draft = history_session(&failed.to_string());
    draft.error_code = Some("recording".into());
    backend.append_history(draft, 0, None).unwrap();
    crate::store::debug_set_row_payload(&data_dir, "history_session", &failed.to_string(), "{");
    assert!(backend.read_history_entry(&failed.to_string()).is_err());
    assert_eq!(
        backend.stop_dictation().await.unwrap_err().code,
        BackendErrorCode::Platform
    );
    assert_eq!(
        backend.unsaved_dictation_text(failed, false).as_deref(),
        Some("generated text")
    );
    assert_eq!(
        backend.unsaved_dictation_text(failed, true).as_deref(),
        Some("raw voice")
    );
    assert!(backend.replay_events_after(0).events.iter().any(|event| {
        event.session_id == Some(failed)
            && matches!(&event.kind,
            BackendEventKind::InsertFallback(payload)
            if payload.reason == crate::history::UNSAVED_DICTATION && payload.copied_text.is_none())
    }));
    let _ = backend.delete_history(&failed.to_string());
    assert!(backend.unsaved_dictation_text(failed, true).is_none());

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn dictation_runs_through_engine_inserter_and_host_actions() {
    let (backend, host) = backend();
    let mut events = backend.subscribe();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    assert_eq!(
        backend.stop_dictation().await.unwrap().polished_text,
        "polished"
    );
    let mut emitted = Vec::new();
    while let Ok(event) = events.try_recv() {
        emitted.push(event);
    }
    assert!(matches!(emitted[0].kind, BackendEventKind::BackendStarted));
    assert_eq!(
        emitted
            .iter()
            .filter(|event| event.session_id == Some(session))
            .filter_map(|event| match &event.kind {
                BackendEventKind::DictationStateChanged(snapshot) => Some(snapshot.phase),
                _ => None,
            })
            .collect::<Vec<_>>(),
        vec![
            DictationPhase::Starting,
            DictationPhase::Recording,
            DictationPhase::Transcribing,
            DictationPhase::Inserting,
            DictationPhase::Completed,
        ]
    );
    assert!(emitted.iter().any(|event| {
        event.session_id == Some(session)
            && matches!(event.kind, BackendEventKind::DictationCompleted(_))
    }));
    let actions = host.0.lock().unwrap();
    assert_eq!(
        actions.as_slice(),
        &[
            HostAction::ShowDictationFeedback,
            HostAction::HideDictationFeedback
        ]
    );
}

#[tokio::test]
async fn streaming_polish_deltas_flush_before_the_final_insert() {
    assert_streaming_polish_delivery(false, None).await;
}

#[tokio::test]
async fn a_failed_archive_only_offers_recovery_for_unacknowledged_pastes() {
    use crate::testing::{FixtureDictationEngine, FixtureTextInserter};

    for (outcome, deferred) in [
        (InsertOutcome::PasteSent, false),
        (InsertOutcome::PasteSent, true),
        (InsertOutcome::Inserted, false),
        (InsertOutcome::CopiedFallback, true),
    ] {
        let (mut test, _) = backend();
        test.backend.deps.text_inserter = Arc::new(FixtureTextInserter::with_outcome(outcome));
        test.backend.deps.dictation_engine = Arc::new(FixtureDictationEngine::successful(
            "synthetic raw text",
            "synthetic final text",
        ));
        let core = Arc::new(test.backend);
        core.start().await.unwrap();
        let id = core.start_dictation().await.unwrap();
        let mut draft = history_session(&id.to_string());
        draft.error_code = Some("recording".into());
        core.append_history(draft, 0, None).unwrap();
        crate::store::debug_set_row_payload(
            test._data_dir.path(),
            "history_session",
            &id.to_string(),
            "{",
        );
        let result = if deferred {
            core.stop_dictation_session_fast(id).await.unwrap()
        } else {
            core.stop_dictation_session(id).await.unwrap()
        };
        assert_eq!(result.inserted, outcome.into_status());
        core.flush_pending_persistence().await;
        assert!(core.read_history_entry(&id.to_string()).is_err());

        let unknown = outcome == InsertOutcome::PasteSent;
        assert_eq!(core.has_unsaved_dictation(id), unknown);
        let sessions = core.unsaved_dictation_sessions();
        assert_eq!(sessions.len(), usize::from(unknown));
        if let Some((session, remaining)) = sessions.first() {
            assert_eq!(*session, id);
            assert!(!remaining.is_zero());
        }
        assert_eq!(
            core.unsaved_dictation_text(id, true).as_deref(),
            unknown.then_some("synthetic raw text")
        );
        assert_eq!(
            core.unsaved_dictation_text(id, false).as_deref(),
            unknown.then_some("synthetic final text")
        );
        let offered = core.replay_events_after(0).events.into_iter().filter(|event| {
            event.session_id == Some(id) && matches!(&event.kind,
                BackendEventKind::InsertFallback(payload)
                if payload.reason == crate::history::UNSAVED_DICTATION && payload.copied_text.is_none())
        }).count();
        assert_eq!(offered, usize::from(unknown));
        let _ = core.delete_history(&id.to_string());
        assert!(!core.has_unsaved_dictation(id));
        assert!(core.unsaved_dictation_sessions().is_empty());
        assert!(core.unsaved_dictation_text(id, false).is_none());
        core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn clipboard_fallback_is_an_explicit_event() {
    for outcome in [
        InsertOutcome::CopiedFallback,
        InsertOutcome::PasteSent,
        InsertOutcome::Inserted,
    ] {
        let host = Arc::new(FakeHost::default());
        let data_dir = TestDataDir::new("insert-outcome");
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                voice_activation_runtime: None,
                host_actions: host,
                text_inserter: Arc::new(crate::testing::FixtureTextInserter::with_outcome(outcome)),
                dictation_engine: Arc::new(FakeEngine),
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
        .unwrap();
        let mut events = backend.subscribe();
        backend.start().await.unwrap();
        backend.start_dictation().await.unwrap();
        let result = backend.stop_dictation().await.unwrap();
        assert_eq!(result.inserted, outcome.into_status());

        let mut offers = Vec::new();
        loop {
            match events.try_recv() {
                Ok(event) => {
                    if let BackendEventKind::InsertFallback(payload) = event.kind {
                        assert_eq!(event.session_id, Some(result.session_id));
                        assert_eq!(payload.reason, "clipboard_fallback");
                        offers.push(payload);
                    }
                }
                Err(crate::events::EventRecvError::Empty) => break,
                Err(error) => panic!("unexpected event error: {error}"),
            }
        }
        assert_eq!(
            offers.len(),
            usize::from(outcome == InsertOutcome::CopiedFallback)
        );
        if outcome == InsertOutcome::CopiedFallback {
            let offer = offers
                .pop()
                .expect("fallback outcome must be visible to both hosts");
            assert_eq!(offer.copied_text.as_deref(), Some("polished"));
            assert!(matches!(
                offer.recovery(Some(result.session_id), || None),
                crate::events::feedback::Fallback::OfferCopy("polished")
            ));
            assert!(matches!(
                offer.recovery(Some(result.session_id), || Some(SessionId::new())),
                crate::events::feedback::Fallback::Ignore
            ));
        }
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn cancelling_pending_insertion_joins_preparation_and_native_restore() {
    assert_pending_insertion_cleanup(false).await;
}

#[tokio::test]
async fn pending_insertion_cleanup_survives_a_dropped_start_caller() {
    assert_pending_insertion_cleanup(true).await;
}

#[tokio::test]
async fn immediate_and_deferred_history_keep_the_editor_receipt_without_replaying() {
    use crate::testing::{FixtureInsertionAction, FixtureTextInserter};
    for deferred in [false, true] {
        for outcome in [
            InsertOutcome::Inserted,
            InsertOutcome::PasteSent,
            InsertOutcome::CopiedFallback,
        ] {
            let (mut test, _) = backend();
            let target = FixtureTextInserter::with_outcome(outcome);
            test.backend.deps.text_inserter = Arc::new(target.clone());
            let core = Arc::new(test.backend);
            core.start().await.unwrap();
            let id = core.start_dictation().await.unwrap();
            let result = if deferred {
                core.stop_dictation_session_fast(id).await.unwrap()
            } else {
                core.stop_dictation_session(id).await.unwrap()
            };
            core.flush_pending_persistence().await;
            let row = core.read_history_entry(&id.to_string()).unwrap().unwrap();
            assert_eq!(result.inserted, outcome.into_status());
            let status = match outcome {
                InsertOutcome::Inserted => crate::types::HistoryInsertStatus::Inserted,
                InsertOutcome::PasteSent => crate::types::HistoryInsertStatus::PasteSent,
                InsertOutcome::CopiedFallback => crate::types::HistoryInsertStatus::CopiedFallback,
            };
            assert_eq!(row.insert_status, status);
            assert_ne!(row.error_code.as_deref(), Some("insertOutcomeUnknown"));
            assert_eq!(
                target
                    .actions()
                    .iter()
                    .filter(|action| matches!(action, FixtureInsertionAction::Insert { .. }))
                    .count(),
                1
            );
        }
    }
}

#[tokio::test]
async fn protected_clipboard_saves_generated_text_without_an_extra_write_or_copy_card() {
    use crate::testing::{FixtureDictationEngine, FixtureInsertionAction, FixtureTextInserter};
    use crate::text_delivery::clipboard_delivery::PasteResult;

    for deferred in [false, true] {
        let (mut test, _) = backend();
        let protected = PasteResult::Protected.outcome().unwrap_err();
        let target = FixtureTextInserter::failing(protected.clone());
        test.backend.deps.text_inserter = Arc::new(target.clone());
        test.backend.deps.dictation_engine = Arc::new(FixtureDictationEngine::successful(
            "synthetic raw text",
            "synthetic final text",
        ));
        let core = Arc::new(test.backend);
        core.start().await.unwrap();
        let id = core.start_dictation().await.unwrap();
        let result = if deferred {
            core.stop_dictation_session_fast(id).await
        } else {
            core.stop_dictation_session(id).await
        };
        assert_eq!(result.unwrap_err(), protected);
        core.flush_pending_persistence().await;
        let row = core.read_history_entry(&id.to_string()).unwrap().unwrap();
        assert_eq!(row.error_code.as_deref(), Some("insertClipboardProtected"));
        assert_eq!(row.insert_status, crate::types::HistoryInsertStatus::Failed);
        assert_eq!(row.raw_transcript, "synthetic raw text");
        assert_eq!(row.final_text, "synthetic final text");
        let actions = target.actions();
        assert_eq!(
            actions
                .iter()
                .filter(|action| matches!(action, FixtureInsertionAction::Insert { .. }))
                .count(),
            1
        );
        assert!(!actions.iter().any(|action| matches!(
            action,
            FixtureInsertionAction::Copy { .. }
                | FixtureInsertionAction::Write { .. }
                | FixtureInsertionAction::SendReturn(_)
        )));
        assert!(!core
            .replay_events_after(0)
            .events
            .iter()
            .any(|event| { matches!(event.kind, BackendEventKind::InsertFallback(_)) }));
        core.shutdown().await.unwrap();
    }
}
