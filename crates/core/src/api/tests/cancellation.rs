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
    assert!(
        !backend.runtime_activity.runtime_restore_idle(),
        "activation and note cleanup must still exclude a simultaneous restore"
    );
    cancelling.await.unwrap();
    assert!(backend.runtime_activity.runtime_restore_idle());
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
async fn cancellation_discards_only_unpublished_reference_copies_and_preserves_history_urls() {
    use crate::dictation_references::{self, ClipboardContent, Collector, Reference, ReferenceStore};
    struct Materials(Mutex<Collector>, std::sync::Weak<()>);
    impl TextInserter for Materials {
        fn begin(&self, id: SessionId, context: Arc<DictationContext>)
            -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>
        {
            FakeInserter.begin(id, context)
        }
        fn dictation_references(&self, _: SessionId) -> Vec<Reference> {
            self.0.lock().unwrap().references.clone()
        }
        fn enrich_dictation_text(&self, _: SessionId, text: String, duration: u64) -> String {
            dictation_references::enrich(&text, &self.0.lock().unwrap().references, duration)
        }
        fn discard_unpublished_references(&self, _: SessionId) -> BoxFuture<'static, ()> {
            assert!(self.1.upgrade().is_some(), "capture must still be registered for cleanup");
            let collector = std::mem::take(&mut *self.0.lock().unwrap());
            boxed(async move { collector.discard_unpublished(); })
        }
    }
    let registration = Arc::new(());
    let materials = Arc::new(Materials(Mutex::new(Collector::default()), Arc::downgrade(&registration)));
    let (data, backend, _) = cancellation_test_backend("cancel-copies", Arc::new(FakeEngine), materials.clone());
    let store = ReferenceStore::open(data.path(), &data.path().join("cache")).unwrap();
    let source = data.path().join("source.log");
    crate::fs_ops::write(&source, b"original").unwrap();
    backend.start().await.unwrap();
    let first = backend.start_dictation().await.unwrap();
    let saved = {
        let mut collector = materials.0.lock().unwrap();
        collector.capture(&store, 0, ClipboardContent::Files(vec![source.clone()]), None);
        collector.references[0].path.clone()
    };
    backend.stop_dictation_session(first).await.unwrap();
    let history = backend.list_history().unwrap();
    assert!(history[0].final_text.contains(".copy1.log"));
    let second = backend.start_dictation().await.unwrap();
    assert!(backend.retain_dictation_references(second, registration));
    assert!(!backend.retain_dictation_references(second, ()));
    let copies = {
        let mut collector = materials.0.lock().unwrap();
        *collector = Collector::default();
        collector.capture(&store, 0, ClipboardContent::Files(vec![source.clone()]), None);
        collector.capture(&store, 1, ClipboardContent::Image(b"image".to_vec(), "png"), None);
        collector.capture(&store, 2, ClipboardContent::Text("temporary".into()), None);
        collector.capture(&store, 3, ClipboardContent::Image(b"another".to_vec(), "png"), None);
        collector.references.iter().map(|r| r.path.clone()).collect::<Vec<_>>()
    };
    crate::fs_ops::write(&copies[3], b"user edit").unwrap();
    backend.cancel_dictation(Some(second)).await.unwrap();
    assert!(materials.1.upgrade().is_none());
    assert!(!backend.retain_dictation_references(second, ()));
    assert!(copies[..3].iter().all(|path| !path.exists()));
    assert_eq!(crate::fs_ops::read(&copies[3]).unwrap(), b"user edit");
    assert_eq!(crate::fs_ops::read(&source).unwrap(), b"original");
    assert_eq!(crate::fs_ops::read(&saved).unwrap(), b"original");
    assert_eq!(backend.list_history().unwrap(), history);
    backend.shutdown().await.unwrap();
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

struct BlockingFailingSession {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}
impl TextInsertionSession for BlockingFailingSession {
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        boxed(async { unreachable!("non-streaming insertion must not call write") })
    }
    fn copy(&self, _: String) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { unreachable!("final insertion failure must not copy") })
    }
    fn finish(&self, _: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let (entered, release) = (Arc::clone(&self.entered), Arc::clone(&self.release));
        boxed(async move {
            entered.notify_one();
            release.notified().await;
            Err(BackendError::new(
                BackendErrorCode::Platform,
                "fixture insert failed after cancel",
            ))
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        boxed(async { Ok(()) })
    }
}
struct BlockingFailingInserter(Arc<BlockingFailingSession>);
impl TextInserter for BlockingFailingInserter {
    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session: Arc<dyn TextInsertionSession> = self.0.clone();
        boxed(async move { Ok(session) })
    }
}

fn cancellation_test_backend(
    label: &str,
    engine: Arc<dyn DictationEngine>,
    inserter: Arc<dyn TextInserter>,
) -> (TestDataDir, Arc<OpenLessBackend>, Arc<FakeHost>) {
    let data_dir = TestDataDir::new(label);
    let host = Arc::new(FakeHost::default());
    let mut deps = BackendDependencies::unsupported();
    deps.host_actions = host.clone();
    deps.text_inserter = inserter;
    deps.dictation_engine = engine;
    deps.credential_store = llm_configured_credentials();
    let cfg = BackendConfig {
        data_dir: data_dir.path().to_path_buf(),
        ..BackendConfig::default()
    };
    (
        data_dir,
        Arc::new(OpenLessBackend::new(cfg, deps).unwrap()),
        host,
    )
}

#[tokio::test]
async fn shutdown_revokes_queued_submissions_before_waiting_for_persistence() {
    use crate::testing::{FixtureInsertionAction, FixtureTextInserter};
    use std::time::Duration;
    let inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    let (_dir, backend, _) = cancellation_test_backend(
        "shutdown-before-paste", Arc::new(ControlledDictationEngine::releasing()), inserter.clone(),
    );
    backend.start().await.unwrap();
    let (ready, predecessor) = backend.dictation_delivery_queue.claim();
    assert!(ready.await);
    let mut pending = Vec::new();
    for insert_text in [true, false] {
        let id = backend.start_dictation_with_options(DictationStartOptions {
            insert_text, ..Default::default()
        }).await.unwrap();
        let owner = backend.clone();
        pending.push(tokio::spawn(async move { owner.stop_dictation_session(id).await }));
        tokio::time::timeout(Duration::from_secs(2), backend.wait_for_dictation_submission(id))
            .await.unwrap();
    }
    let mut events = backend.subscribe();
    backend.pending_persistence_count.store(1, Ordering::Release);
    let shutdown = backend.shutdown();
    tokio::pin!(shutdown);
    tokio::select! {
        biased;
        _ = &mut shutdown => panic!("persistence must still be draining"),
        _ = std::future::ready(()) => {}
    }
    let snapshot = backend.snapshot();
    assert!(!snapshot.running);
    assert_eq!(snapshot.processing_dictations.len(), 2);
    assert!(snapshot.processing_dictations.iter().all(|task| task.phase == DictationPhase::Cancelled));
    drop(predecessor);
    for task in pending {
        let result = tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
        assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
    }
    backend.pending_persistence_count.store(0, Ordering::Release);
    backend.persistence_drained.notify_waiters();
    shutdown.await.unwrap();
    assert!(backend.snapshot().processing_dictations.is_empty());
    assert!(inserter.actions().iter().all(|action| matches!(action,
        FixtureInsertionAction::Prepare(_) | FixtureInsertionAction::Cancel(_))));
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event.kind, BackendEventKind::DictationCompleted(_)));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn late_cancel_after_completion_cannot_rewrite_history_or_the_terminal_state() {
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
    for submitted in [false, true] {
        let engine = Arc::new(ControlledDictationEngine {
            release_capture_on_stop: submitted,
            cancel_gate: None,
        });
        let (_data_dir, backend, host) =
            cancellation_test_backend("cancel-after-completed", engine, Arc::new(FakeInserter));
        backend.start().await.unwrap();
        let mut events = backend.subscribe();
        let session_id = backend
            .start_dictation_with_options(DictationStartOptions {
                output_target: DictationOutputTarget::QuickNote,
                insert_text: false,
                ..Default::default()
            })
            .await
            .unwrap();
        let history_before = backend.list_history().unwrap();
        let revision_before = backend.snapshot().history_revision;
        assert_eq!(
            (
                history_before.len(),
                history_before[0].error_code.as_deref()
            ),
            (1, Some("recording"))
        );

        let (locked_tx, locked_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let gate = Arc::clone(&backend.settings_write_gate);
        let holder = std::thread::spawn(move || {
            let _guard = gate.lock().unwrap();
            let _ = locked_tx.send(());
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
        });
        tokio::time::timeout(TIMEOUT, locked_rx)
            .await
            .unwrap()
            .unwrap();
        let stopping = tokio::spawn({
            let b = Arc::clone(&backend);
            async move { b.stop_dictation_session(session_id).await }
        });
        let mut saw_completed = false;
        let completed = tokio::time::timeout(TIMEOUT, async {
            loop {
                let event = events.recv().await.unwrap();
                if matches!(&event.kind, BackendEventKind::DictationCompleted(r) if r.session_id == session_id) {
                    saw_completed = true;
                } else if saw_completed && event.session_id == Some(session_id)
                    && matches!(&event.kind, BackendEventKind::DictationStateChanged(s) if s.phase == DictationPhase::Completed)
                { break; }
            }
        }).await;
        let phase_of = |snap: &BackendSnapshot| {
            if submitted {
                snap.processing_dictations
                    .iter()
                    .find(|t| t.session_id == Some(session_id))
                    .map(|t| t.phase)
            } else {
                (snap.dictation.session_id == Some(session_id)).then_some(snap.dictation.phase)
            }
        };
        let phase_before = phase_of(&backend.snapshot());
        let cancel_result =
            tokio::time::timeout(TIMEOUT, backend.cancel_dictation(Some(session_id))).await;
        let (snapshot_after, history_after, host_after) = (
            backend.snapshot(),
            backend.list_history().unwrap(),
            host.0.lock().unwrap().clone(),
        );
        let mut saw_cancelled = false;
        while let Ok(event) = events.try_recv() {
            saw_cancelled |= event.session_id == Some(session_id)
                && matches!(
                    event.kind,
                    BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                        phase: DictationPhase::Cancelled,
                        ..
                    })
                );
        }
        let _ = release_tx.send(());
        let _ = holder.join();
        let stop_result = tokio::time::timeout(TIMEOUT, stopping).await;
        let _ = backend.shutdown().await;

        completed.expect("stop must publish Completed while settings gate is held");
        assert_eq!(phase_before, Some(DictationPhase::Completed));
        cancel_result
            .expect("cancel must not hang")
            .expect("late cancel remains idempotent");
        assert!(
            !saw_cancelled,
            "submitted={submitted}: cancel after Completed must not emit Cancelled"
        );
        assert_eq!(
            phase_of(&snapshot_after),
            Some(DictationPhase::Completed),
            "submitted={submitted}: terminal Completed state must remain"
        );
        assert_eq!(
            history_after, history_before,
            "submitted={submitted}: cancel after Completed must not rewrite history"
        );
        assert_eq!(
            snapshot_after.history_revision, revision_before,
            "submitted={submitted}: history revision must not change"
        );
        assert_eq!(
            host_after,
            vec![HostAction::ShowDictationFeedback],
            "submitted={submitted}: rejected cancel must not hide feedback"
        );
        stop_result.unwrap().unwrap().unwrap();
    }
}

#[tokio::test]
async fn cancel_during_inserting_prevents_late_insert_error_from_failing_or_writing_history() {
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
    for submitted in [false, true] {
        let (insert_entered, insert_release) = (
            Arc::new(tokio::sync::Notify::new()),
            Arc::new(tokio::sync::Notify::new()),
        );
        let (cancel_entered, cancel_release) = (
            Arc::new(tokio::sync::Notify::new()),
            Arc::new(tokio::sync::Notify::new()),
        );
        let engine = Arc::new(ControlledDictationEngine {
            release_capture_on_stop: submitted,
            cancel_gate: submitted
                .then(|| (Arc::clone(&cancel_entered), Arc::clone(&cancel_release))),
        });
        let inserter = Arc::new(BlockingFailingInserter(Arc::new(BlockingFailingSession {
            entered: Arc::clone(&insert_entered),
            release: Arc::clone(&insert_release),
        })));
        let (_data_dir, backend, _) =
            cancellation_test_backend("cancel-during-inserting", engine, inserter);
        backend.start().await.unwrap();
        let mut events = backend.subscribe();
        let session_id = backend.start_dictation().await.unwrap();
        let stopping = tokio::spawn({
            let b = Arc::clone(&backend);
            async move { b.stop_dictation_session(session_id).await }
        });
        tokio::time::timeout(TIMEOUT, insert_entered.notified())
            .await
            .expect("insertion did not start");
        let cancelling = tokio::spawn({
            let b = Arc::clone(&backend);
            async move { b.cancel_dictation(Some(session_id)).await }
        });
        let (mut saw_cancelled, mut saw_failed) = (false, false);
        let mut record = |event: &crate::events::BackendEvent| {
            if event.session_id == Some(session_id) {
                if let BackendEventKind::DictationStateChanged(snap) = &event.kind {
                    saw_cancelled |= snap.phase == DictationPhase::Cancelled;
                    saw_failed |= snap.phase == DictationPhase::Failed;
                }
            }
        };
        if submitted {
            tokio::time::timeout(TIMEOUT, cancel_entered.notified())
                .await
                .expect("submitted cancel must enter engine.cancel");
        } else {
            tokio::time::timeout(TIMEOUT, async {
                loop {
                    let event = events.recv().await.unwrap();
                    record(&event);
                    if matches!(event.kind, BackendEventKind::HistoryChanged(_)) {
                        break;
                    }
                }
            })
            .await
            .expect("active cancel must settle history while insertion is blocked");
        }
        let history_after_cancel = backend.list_history().unwrap();
        insert_release.notify_one();
        let stop_result = tokio::time::timeout(TIMEOUT, stopping).await;
        let history_after_stop = backend.list_history().unwrap();
        if submitted {
            cancel_release.notify_one();
        }
        let cancel_result = tokio::time::timeout(TIMEOUT, cancelling).await;
        while let Ok(event) = events.try_recv() {
            record(&event);
        }
        let _ = backend.shutdown().await;

        cancel_result.expect("cancel must finish").unwrap().unwrap();
        assert!(stop_result.expect("stop must finish").unwrap().is_err());
        assert!(
            saw_cancelled,
            "submitted={submitted}: expected Cancelled event"
        );
        assert!(
            !saw_failed,
            "submitted={submitted}: late insert error after cancel must not publish Failed"
        );
        assert_eq!(
            history_after_stop, history_after_cancel,
            "submitted={submitted}: late insert error must not overwrite history"
        );
    }
}
