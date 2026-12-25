use super::*;

#[test]
fn mouse_shortcut_registration_failure_rolls_back_before_retry() {
    let (backend, _) = backend();
    let previous = backend.get_preferences().dictation_hotkey;
    let mut next = backend.get_preferences();
    next.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "Mouse4".into(),
        modifiers: vec!["ctrl".into()],
    };
    let runtime = RecordingSettingsRuntime {
        fail_commit: true,
        ..RecordingSettingsRuntime::default()
    };
    assert!(backend
        .update_settings(next.clone(), crate::SettingsUpdateOptions::STRICT, &runtime)
        .is_err());
    assert_eq!(backend.get_preferences().dictation_hotkey, previous);
    assert_eq!(backend.snapshot().preferences_revision, 0);
    assert_eq!(
        runtime.actions.lock().unwrap().as_slice(),
        ["prepare", "commit", "restore"]
    );
    backend
        .update_settings(
            next.clone(),
            crate::SettingsUpdateOptions::STRICT,
            &RecordingSettingsRuntime::default(),
        )
        .unwrap();
    assert_eq!(
        backend.get_preferences().dictation_hotkey,
        next.dictation_hotkey
    );
    assert_eq!(backend.snapshot().preferences_revision, 1);
}

#[tokio::test]
async fn start_survives_persistent_vault_read_failure() {
    let data_dir = TestDataDir::new("vault-persistence-start");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(PersistenceOnlyCredentialStore),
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
    let first = backend.start().await.expect("first start must not fail");
    let second = backend
        .start()
        .await
        .expect("handshake start must not fail");
    assert!(first.backend.running);
    assert!(second.backend.running);
    let _ = data_dir;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delayed_completed_callback_cannot_reset_or_observe_a_new_session() {
    struct ReleaseAwareEngine;
    impl DictationEngine for ReleaseAwareEngine {
        fn start(
            &self,
            id: SessionId,
            context: Arc<DictationContext>,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.start(id, context, progress)
        }
        fn stop_recording(&self, _: SessionId) -> BoxFuture<'static, Result<bool, BackendError>> {
            boxed(async { Ok(true) })
        }
        fn finish(
            &self,
            id: SessionId,
            progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            FakeEngine.finish(id, progress)
        }
        fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            FakeEngine.cancel(id)
        }
    }

    struct BlockingCommit {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }
    impl crate::SettingsRuntime for BlockingCommit {
        fn prepare(
            &self,
            _: &crate::SettingsEffectPlan,
        ) -> Result<crate::SettingsEffectReceipt, crate::SettingsEffectFailure> {
            Ok(crate::SettingsEffectReceipt::default())
        }
        fn commit(
            &self,
            _: &crate::SettingsEffectPlan,
            _: &mut crate::SettingsEffectReceipt,
        ) -> Result<(), crate::SettingsEffectFailure> {
            self.entered.notify_one();
            let mut released = self.release.0.lock().unwrap();
            while !*released {
                released = self.release.1.wait(released).unwrap();
            }
            Ok(())
        }
        fn restore(
            &self,
            _: &crate::SettingsEffectPlan,
            _: &crate::SettingsEffectReceipt,
        ) -> Result<(), BackendError> {
            Ok(())
        }
    }
    struct ReleaseCommit(Arc<(Mutex<bool>, std::sync::Condvar)>);
    impl ReleaseCommit {
        fn release(&self) {
            *self
                .0
                 .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            self.0 .1.notify_all();
        }
    }
    impl Drop for ReleaseCommit {
        fn drop(&mut self) {
            self.release();
        }
    }

    // This fixture acknowledges device release before delaying observation;
    // a legacy engine without that acknowledgement must retain capture ownership.
    // Settings effects may synchronously wait for native hotkey registration.
    // Leave executor workers available while stop waits on that native
    // gate, so cancellation and a successor can make progress normally.
    let data_dir = TestDataDir::new("completed-callback-owner");
    let observation = Arc::new(FakeEditObservation::default());
    let host = Arc::new(FakeHost::default());
    let mut services = crate::domains::BackendServices::unsupported();
    services.edit_observation = observation.clone();
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                voice_activation_runtime: None,
                host_actions: host.clone(),
                text_inserter: Arc::new(FakeInserter),
                dictation_engine: Arc::new(ReleaseAwareEngine),
                credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
                task_spawner: Arc::new(TokioTaskSpawner),
                services,
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap(),
    );
    let mut preferences = backend.get_preferences();
    preferences.vocabulary_learning_enabled = true;
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let first = backend.start_dictation().await.unwrap();
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let release_guard = ReleaseCommit(release.clone());
    let settings_backend = backend.clone();
    let settings = std::thread::spawn({
        let entered = entered.clone();
        move || {
            let mut preferences = settings_backend.get_preferences();
            preferences.microphone_device_name = "pending settings microphone".into();
            settings_backend.update_settings(
                preferences,
                crate::SettingsUpdateOptions::STRICT,
                &BlockingCommit { entered, release },
            )
        }
    });
    entered.notified().await;
    let mut events = backend.subscribe();
    let stopping_backend = backend.clone();
    let stopping = tokio::spawn(async move { stopping_backend.stop_dictation().await });
    loop {
        let event = events.recv().await.unwrap();
        if event.session_id == Some(first)
            && matches!(
                event.kind,
                BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                    phase: DictationPhase::Completed,
                    ..
                })
            )
        {
            break;
        }
    }
    backend.cancel_dictation(Some(first)).await.unwrap();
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
    .expect("successor dictation should become available after cancel");
    release_guard.release();
    settings.join().unwrap().unwrap();
    stopping.await.unwrap().unwrap();
    assert_eq!(backend.snapshot().dictation.session_id, Some(second));
    assert_eq!(
        backend.snapshot().dictation.phase,
        DictationPhase::Recording
    );
    assert!(
        observation.typed_texts.lock().unwrap().is_empty(),
        "old completion cannot arm observation for the successor"
    );
    assert_eq!(
        host.0.lock().unwrap().last(),
        Some(&HostAction::ShowDictationFeedback)
    );
    backend.cancel_dictation(Some(second)).await.unwrap();
}

#[tokio::test]
async fn stop_time_context_update_failure_cancels_and_resets_the_session() {
    use crate::testing::FixtureEngineAction;

    let data_dir = std::env::temp_dir().join(format!(
        "openless-stop-time-translation-failure-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::failing_context_update(
        "raw",
        "polished",
        BackendError::new(BackendErrorCode::Platform, "fixture context update failure"),
    );
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();

    let failed_session = backend.start_dictation().await.unwrap();
    let error = backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: Some(true),
            ..DictationStopOptions::default()
        })
        .await
        .expect_err("context update failure must abort finalization");
    assert_eq!(error.code, BackendErrorCode::Platform);
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert_eq!(backend.snapshot().dictation.session_id, None);
    assert_eq!(
        engine.actions(),
        vec![
            FixtureEngineAction::Start(failed_session),
            FixtureEngineAction::UpdateContext(failed_session),
            FixtureEngineAction::Cancel(failed_session),
        ]
    );
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].error_code.as_deref(), Some("polishFailed"));
    assert!(history[0].translation_active);

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn cloud_note_destination_can_be_revoked_and_cleanup_failure_is_visible() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-cloud-destination-{}",
        uuid::Uuid::new_v4()
    ));
    let engine = Arc::new(crate::testing::FixtureDictationEngine::successful(
        "raw", "polished",
    ));
    let backend = backend_with_dictation_engine(data_dir.clone(), engine.clone());
    backend.start().await.unwrap();
    let id = backend.start_dictation().await.unwrap();
    backend.set_dictation_cloud_note(id, true).unwrap();
    backend.set_dictation_cloud_note(id, false).unwrap();
    backend.stop_dictation_session(id).await.unwrap();
    assert_eq!(backend.list_history().unwrap().len(), 1);
    assert_eq!(
        engine.contexts().last().unwrap().output_target,
        DictationOutputTarget::ForegroundApp
    );
    let cloud = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::CloudNote,
            ..Default::default()
        })
        .await
        .unwrap();
    let blocked_path = data_dir.join("recordings").join(format!("{cloud}.wav"));
    crate::fs_ops::create_dir_all(&blocked_path).unwrap();
    assert_eq!(
        backend
            .stop_dictation_session(cloud)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::Persistence
    );
    assert_eq!(backend.list_history().unwrap().len(), 1);
    assert!(data_dir
        .join("cloud-note-cleanup")
        .join(cloud.to_string())
        .exists());
    crate::fs_ops::remove_dir(&blocked_path).unwrap();
    backend.shutdown().await.unwrap();
    backend.start().await.unwrap();
    assert!(!data_dir
        .join("cloud-note-cleanup")
        .join(cloud.to_string())
        .exists());
    backend.shutdown().await.unwrap();
    crate::fs_ops::remove_dir_all(data_dir).unwrap();
}

#[tokio::test]
async fn engine_failure_publishes_failed_state_and_preserves_session_identity() {
    let host = Arc::new(FakeHost::default());
    let data_dir = TestDataDir::new("engine-failure");
    let engine = Arc::new(FailingEngine(std::sync::atomic::AtomicUsize::new(0)));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: host,
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: engine.clone(),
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

    let mut events = backend.subscribe();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    let error = backend.stop_dictation().await.unwrap_err();

    assert_eq!(error.code, BackendErrorCode::Provider);
    let snapshot = backend.snapshot();
    assert_eq!(snapshot.dictation.session_id, None);
    assert_eq!(snapshot.dictation.phase, DictationPhase::Idle);
    let mut failed_session = None;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            session_id,
            phase: DictationPhase::Failed,
            ..
        }) = event.kind
        {
            failed_session = session_id;
        }
    }
    assert_eq!(failed_session, Some(session));
    assert_eq!(
        engine.0.load(Ordering::Acquire),
        1,
        "finish errors must cancel remaining engine resources"
    );
}

#[tokio::test]
async fn stop_is_rejected_after_the_session_has_reached_idle() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    let error = backend.stop_dictation().await.unwrap_err();
    assert_eq!(error.code, BackendErrorCode::InvalidState);
}

#[tokio::test]
async fn engine_progress_is_session_scoped_and_orders_stage_delta_and_terminal_events() {
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
    let data_dir = TestDataDir::new("engine-progress");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(engine),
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
    let mut events = backend.subscribe();
    backend.start().await.unwrap();
    let session = backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    let mut session_events = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.session_id == Some(session) {
            session_events.push(event);
        }
    }
    assert!(session_events
        .windows(2)
        .all(|pair| pair[0].sequence < pair[1].sequence));
    assert!(matches!(
        session_events[0].kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Starting,
            ..
        })
    ));
    assert!(session_events.iter().any(|event| matches!(
        event.kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Recording,
            ..
        })
    )));
    assert!(session_events.iter().any(|event| matches!(
        event.kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Transcribing,
            ..
        })
    )));
    assert!(session_events
        .iter()
        .any(|event| matches!(event.kind, BackendEventKind::TranscriptDelta(_))));
    assert!(session_events.iter().any(|event| matches!(
        event.kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Polishing,
            ..
        })
    )));
    assert!(session_events
        .iter()
        .any(|event| matches!(event.kind, BackendEventKind::PolishDelta(_))));
    assert!(session_events.iter().any(|event| matches!(
        event.kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Inserting,
            ..
        })
    )));
    assert!(matches!(
        session_events[session_events.len() - 2].kind,
        BackendEventKind::DictationCompleted(_)
    ));
    assert!(matches!(
        session_events.last().unwrap().kind,
        BackendEventKind::DictationStateChanged(DictationStateSnapshot {
            phase: DictationPhase::Completed,
            ..
        })
    ));
}

#[tokio::test]
async fn stop_requested_while_engine_starts_waits_and_finishes_same_session() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let data_dir = TestDataDir::new("stop-during-start");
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
                marketplace_config: None,
                selection_runtime: None,
                selection_polisher: None,
                qa_runtime: None,
            },
        )
        .unwrap(),
    );
    backend.start().await.unwrap();
    let starting_backend = Arc::clone(&backend);
    let start_task = tokio::spawn(async move { starting_backend.start_dictation().await });
    entered.notified().await;
    let expected_session = backend.snapshot().dictation.session_id.unwrap();

    let stopping_backend = Arc::clone(&backend);
    let stop_task = tokio::spawn(async move { stopping_backend.stop_dictation().await });
    tokio::task::yield_now().await;
    assert!(!stop_task.is_finished());

    release.notify_one();
    assert_eq!(start_task.await.unwrap().unwrap(), expected_session);
    let result = stop_task.await.unwrap().unwrap();
    assert_eq!(result.session_id, expected_session);
    assert_eq!(result.polished_text, "polished");
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
}

#[tokio::test]
async fn pending_stop_does_not_follow_a_replacement_dictation_session() {
    let release = Arc::new(tokio::sync::Notify::new());
    let data_dir = TestDataDir::new("stop-does-not-follow-replacement");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(BlockingStartEngine {
                entered: Arc::new(tokio::sync::Notify::new()),
                release: Arc::clone(&release),
            }),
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

    // Poll the public requests explicitly: the old stop has already seen
    // Starting, but cannot resume until after cancellation and replacement.
    // This fixes the interleaving without relying on scheduler timing.
    let mut first_start = std::pin::pin!(backend.start_dictation());
    assert!(futures_util::poll!(first_start.as_mut()).is_pending());
    let first_session = backend.snapshot().dictation.session_id.unwrap();
    let mut pending_stop = std::pin::pin!(backend.stop_dictation());
    assert!(futures_util::poll!(pending_stop.as_mut()).is_pending());
    backend.cancel_dictation(Some(first_session)).await.unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::Busy
    );
    // Native startup still owns resources after logical cancellation. Let
    // it clean up before B starts, while deliberately not polling A's old
    // stop request: that request must remain bound to A after B is ready.
    release.notify_one();
    assert_eq!(
        first_start.await.unwrap_err().code,
        BackendErrorCode::Cancelled
    );

    let mut second_start = std::pin::pin!(backend.start_dictation());
    assert!(futures_util::poll!(second_start.as_mut()).is_pending());
    let second_session = backend.snapshot().dictation.session_id.unwrap();
    assert_ne!(first_session, second_session);
    // Owned startup may not have polled the engine yet. Keep the permit
    // instead of sending a broadcast which only wakes existing waiters.
    release.notify_one();
    assert_eq!(second_start.await.unwrap(), second_session);

    let error = pending_stop
        .await
        .expect_err("old stop must not finalize the new recording");
    assert_eq!(error.code, BackendErrorCode::InvalidState);
    assert_eq!(
        backend.snapshot().dictation.session_id,
        Some(second_session)
    );
    assert_eq!(
        backend.snapshot().dictation.phase,
        DictationPhase::Recording
    );
    backend
        .cancel_dictation(Some(second_session))
        .await
        .unwrap();
}
