use super::*;

#[test]
fn fresh_windows_profile_accepts_a_strict_settings_save() {
    let dir = TestDataDir::new("windows-profile-defaults");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().into(),
            ..BackendConfig::for_profile(HostProfiles::windows())
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let prefs = backend.get_preferences();
    assert_eq!(
        prefs.active_asr_provider,
        crate::local_asr_catalog::FOUNDRY_PROVIDER_ID
    );
    assert!(prefs.skip_auto_style_hotkey.is_unassigned());
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
}

#[test]
fn focused_microphone_selection_persists_and_publishes_once() {
    let (backend, _) = backend();
    let mut events = backend.subscribe();

    backend
        .select_microphone_device("Studio microphone".to_string())
        .unwrap();

    assert_eq!(
        backend.get_preferences().microphone_device_name,
        "Studio microphone"
    );
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    ));
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
}

#[test]
fn previous_style_use_case_owns_cycle_order_and_preferences_event() {
    let (backend, _) = backend();
    let before = backend.get_preferences();
    let mut events = backend.subscribe();

    let selected = backend
        .activate_previous_style_pack()
        .unwrap()
        .expect("default store has multiple enabled packs");

    assert_ne!(selected.id, before.active_style_pack_id);
    assert!(selected.active);
    assert_eq!(backend.get_preferences().active_style_pack_id, selected.id);
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert_eq!(backend.snapshot().style_pack_revision, 0);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    ));
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
}

#[test]
fn preferences_facade_persists_shared_contract_and_publishes_revisions() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-backend-preferences-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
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
    let mut events = backend.subscribe();

    let mut preferences = backend.get_preferences();
    preferences.microphone_device_name = "Shared microphone".to_string();
    backend.set_preferences(preferences).unwrap();

    assert_eq!(
        backend.get_preferences().microphone_device_name,
        "Shared microphone"
    );
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert_eq!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    );
    assert!(
        crate::store::debug_document_bytes(&data_dir, "preferences.json").is_some(),
        "preferences are persisted in the store"
    );

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[test]
fn validated_preferences_write_syncs_legacy_fields_and_publishes_once() {
    let (backend, _) = backend();
    let mut events = backend.subscribe();
    let mut preferences = backend.get_preferences();
    preferences.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "RightControl".to_string(),
        modifiers: Vec::new(),
    };

    backend.set_preferences_validated(preferences).unwrap();

    let saved = backend.get_preferences();
    assert_eq!(
        saved.hotkey.trigger,
        crate::shared_types::HotkeyTrigger::RightControl
    );
    assert_eq!(saved.custom_combo_hotkey, None);
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert_eq!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    );
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
}

#[test]
fn validated_preferences_write_rejects_conflicts_without_mutation_or_event() {
    let (backend, _) = backend();
    let before = backend.get_preferences();
    let before_json = serde_json::to_value(&before).unwrap();
    let mut events = backend.subscribe();
    let mut conflicting = before.clone();
    conflicting.translation_hotkey = conflicting.dictation_hotkey.clone();

    let error = backend
        .set_preferences_validated(conflicting)
        .expect_err("conflicting shortcut must be rejected");

    assert_eq!(error.code, BackendErrorCode::InvalidArgument);
    assert_eq!(
        serde_json::to_value(backend.get_preferences()).unwrap(),
        before_json
    );
    assert_eq!(backend.snapshot().preferences_revision, 0);
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
}

#[test]
fn validated_preferences_write_can_preserve_current_style_fields() {
    let (backend, _) = backend();
    let before = backend.get_preferences();
    let mut events = backend.subscribe();
    let mut incoming = before.clone();
    incoming.microphone_device_name = "Updated microphone".to_string();
    incoming.default_mode = crate::types::PolishMode::Raw;
    incoming.enabled_modes = vec![crate::types::PolishMode::Raw];
    incoming.active_style_pack_id = "incoming.style".to_string();
    incoming.custom_style_prompts.raw = "incoming prompt".to_string();

    backend
        .set_preferences_preserving_style_validated(incoming)
        .unwrap();

    let saved = backend.get_preferences();
    assert_eq!(saved.microphone_device_name, "Updated microphone");
    assert_eq!(saved.default_mode, before.default_mode);
    assert_eq!(saved.enabled_modes, before.enabled_modes);
    assert_eq!(saved.active_style_pack_id, before.active_style_pack_id);
    assert_eq!(saved.style_system_prompts, before.style_system_prompts);
    assert_eq!(saved.custom_style_prompts, before.custom_style_prompts);
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert_eq!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    );
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
}

#[test]
fn settings_transaction_success_persists_and_publishes_once() {
    let (backend, _) = backend();
    let mut events = backend.subscribe();
    let mut next = backend.get_preferences();
    next.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "RightControl".into(),
        modifiers: vec![],
    };

    let outcome = backend
        .update_settings(
            next,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();

    assert_eq!(
        outcome.preferences.hotkey.trigger,
        crate::shared_types::HotkeyTrigger::RightControl
    );
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    ));
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
}

#[test]
fn capsule_display_whole_settings_updates_preserve_v2_intent() {
    let (backend, _) = backend();
    let mut next = backend.get_preferences();
    next.show_capsule = false;
    backend
        .update_settings(
            next,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert_eq!(backend.get_preferences().capsule_display_mode_v2, None);
    for mode in [
        crate::CapsuleDisplayMode::AllScreens,
        crate::CapsuleDisplayMode::CursorScreen,
    ] {
        let mut next = backend.get_preferences();
        next.capsule_display_mode = mode;
        next.capsule_display_mode_v2 = None;
        backend
            .update_settings(
                next,
                crate::SettingsUpdateOptions::STRICT,
                &crate::NoopSettingsRuntime,
            )
            .unwrap();
        assert_eq!(
            backend.get_preferences().capsule_display_mode_v2,
            Some(mode)
        );
        let mut unrelated = backend.get_preferences();
        unrelated.show_capsule = !unrelated.show_capsule;
        unrelated.capsule_display_mode_v2 = None;
        backend
            .update_settings(
                unrelated,
                crate::SettingsUpdateOptions::STRICT,
                &crate::NoopSettingsRuntime,
            )
            .unwrap();
        assert_eq!(
            backend.get_preferences().capsule_display_mode_v2,
            Some(mode)
        );
    }
}

#[test]
fn a_restore_during_runtime_commit_cannot_be_overwritten_by_the_old_settings_draft() {
    struct RestoreDuringCommit<'a> {
        backend: &'a OpenLessBackend,
        compensated: AtomicBool,
    }

    impl crate::SettingsRuntime for RestoreDuringCommit<'_> {
        fn commit(
            &self,
            _: &crate::SettingsEffectPlan,
            _: &mut crate::SettingsEffectReceipt,
        ) -> Result<(), crate::SettingsEffectFailure> {
            let gate =
                crate::local_store::gate::open_for_data_dir(self.backend.data_dir()).unwrap();
            let permit = gate.try_exclusive().unwrap();
            let store = &self.backend.preferences;
            let mut replacement = store.sync_snapshot(&permit).unwrap();
            replacement["historyRetentionDays"] = serde_json::json!(41);
            store.sync_replace_raw(replacement, &permit).unwrap();
            Ok(())
        }

        fn restore(
            &self,
            _: &crate::SettingsEffectPlan,
            _: &crate::SettingsEffectReceipt,
        ) -> Result<(), BackendError> {
            self.compensated.store(true, Ordering::Release);
            Ok(())
        }
    }

    let (backend, _) = backend();
    let runtime = RestoreDuringCommit {
        backend: &backend,
        compensated: AtomicBool::new(false),
    };
    let (mut draft, revision) = backend.settings_snapshot();
    assert_ne!(draft.history_retention_days, 41);
    let initial_microphone = draft.microphone_device_name.clone();
    draft.microphone_device_name = "old draft".into();
    let result = backend.update_settings(
        draft,
        crate::SettingsUpdateOptions::STRICT.at_revision(revision),
        &runtime,
    );
    let (saved, version) = backend.settings_snapshot();
    assert_eq!(saved.history_retention_days, 41);
    assert_eq!(saved.microphone_device_name, initial_microphone);
    assert_eq!(
        version,
        revision + 1,
        "only the restore may advance the revision"
    );
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Busy);
    assert!(runtime.compensated.load(Ordering::Acquire));
}

#[test]
fn settings_runtime_failure_preserves_preferences_revision_and_events() {
    let (backend, _) = backend();
    let previous = backend.get_preferences();
    let mut events = backend.subscribe();
    let mut next = previous.clone();
    next.active_asr_provider = "fixture-asr".into();

    let error = backend
        .update_settings(
            next,
            crate::SettingsUpdateOptions::STRICT,
            &FailingSettingsRuntime::default(),
        )
        .unwrap_err();

    assert_eq!(error.code, BackendErrorCode::Platform);
    assert_eq!(
        serde_json::to_value(backend.get_preferences()).unwrap(),
        serde_json::to_value(previous).unwrap()
    );
    assert_eq!(backend.snapshot().preferences_revision, 0);
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
}

#[test]
fn settings_transaction_reports_primary_and_compensation_errors() {
    let (backend, _) = backend();
    let mut next = backend.get_preferences();
    next.active_asr_provider = "fixture-asr".into();
    let runtime = FailingSettingsRuntime {
        restore_error: Some(BackendError::new(
            BackendErrorCode::Platform,
            "runtime restore failed",
        )),
    };

    let error = backend
        .update_settings(next, crate::SettingsUpdateOptions::STRICT, &runtime)
        .unwrap_err();

    assert_eq!(error.message, "runtime apply failed");
    let details = error.details.expect("structured transaction details");
    assert_eq!(details["primaryError"]["message"], "runtime apply failed");
    assert_eq!(
        details["compensationErrors"][0]["message"],
        "runtime restore failed"
    );
}

#[test]
fn settings_commit_failure_never_persists_or_publishes() {
    let (backend, _) = backend();
    let previous = backend.get_preferences();
    let mut next = previous.clone();
    next.dictation_hotkey = crate::shared_types::ShortcutBinding {
        primary: "F9".into(),
        modifiers: vec!["ctrl".into()],
    };
    let mut events = backend.subscribe();
    let runtime = RecordingSettingsRuntime {
        fail_commit: true,
        ..RecordingSettingsRuntime::default()
    };

    let error = backend
        .update_settings(next, crate::SettingsUpdateOptions::STRICT, &runtime)
        .unwrap_err();

    assert_eq!(error.code, BackendErrorCode::Platform);
    assert_eq!(
        serde_json::to_value(backend.get_preferences()).unwrap(),
        serde_json::to_value(&previous).unwrap()
    );
    assert_eq!(backend.snapshot().preferences_revision, 0);
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
    assert_eq!(
        runtime.actions.lock().unwrap().as_slice(),
        ["prepare", "commit", "restore"]
    );
}

#[test]
fn settings_persistence_failure_restores_prepared_effects() {
    let host = Arc::new(FakeHost::default());
    let data_dir = TestDataDir::new("settings-persistence-failure");
    let mut repositories =
        BackendRepositories::open(data_dir.path(), &crate::PlatformProfile::portable()).unwrap();
    repositories.preferences = Arc::new(crate::PreferencesStore::in_memory(
        &crate::PlatformProfile::portable(),
    ));
    let backend = OpenLessBackend::new_with_repositories(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: host,
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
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
        repositories,
    )
    .unwrap();
    let previous = backend.get_preferences();
    let mut next = previous.clone();
    next.active_asr_provider = "fixture-asr".into();
    let runtime = RecordingSettingsRuntime::default();
    let mut events = backend.subscribe();

    let error = backend
        .update_settings(next, crate::SettingsUpdateOptions::STRICT, &runtime)
        .unwrap_err();

    assert_eq!(error.code, BackendErrorCode::Persistence);
    assert_eq!(
        serde_json::to_value(backend.get_preferences()).unwrap(),
        serde_json::to_value(previous).unwrap()
    );
    assert_eq!(backend.snapshot().preferences_revision, 0);
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
    assert_eq!(
        runtime.actions.lock().unwrap().as_slice(),
        ["prepare", "commit", "restore"]
    );
}

#[test]
fn settings_document_reconciles_conflicts_and_preserves_current_style() {
    let (backend, _) = backend();
    let previous = backend.get_preferences();
    let mut next = previous.clone();
    next.microphone_device_name = "updated microphone".into();
    next.default_mode = crate::types::PolishMode::Raw;
    next.enabled_modes = vec![crate::types::PolishMode::Raw];
    next.active_style_pack_id = "stale-style".into();
    next.translation_hotkey = next.dictation_hotkey.clone();
    let mut events = backend.subscribe();

    let outcome = backend
        .update_settings(
            next,
            crate::SettingsUpdateOptions::SETTINGS_DOCUMENT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();

    assert!(outcome.reconciled_hotkey_count > 0);
    assert_eq!(
        outcome.preferences.microphone_device_name,
        "updated microphone"
    );
    assert_eq!(outcome.preferences.default_mode, previous.default_mode);
    assert_eq!(outcome.preferences.enabled_modes, previous.enabled_modes);
    assert_eq!(
        outcome.preferences.active_style_pack_id,
        previous.active_style_pack_id
    );
    crate::reject_hotkey_collisions(&outcome.preferences, backend.platform_profile()).unwrap();
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    ));
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
}

#[test]
fn settings_revision_guard_rejects_one_of_two_concurrent_stale_documents() {
    let (backend, _) = backend();
    let backend = Arc::new(backend);
    let expected_revision = backend.snapshot().preferences_revision;
    let mut microphone_update = backend.get_preferences();
    microphone_update.microphone_device_name = "concurrent microphone".into();
    let mut theme_update = backend.get_preferences();
    theme_update.theme_mode = crate::shared_types::ThemeMode::Light;
    let barrier = Arc::new(std::sync::Barrier::new(3));
    let spawn = |preferences| {
        let backend = Arc::clone(&backend);
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            backend.update_settings(
                preferences,
                crate::SettingsUpdateOptions::STRICT.at_revision(expected_revision),
                &crate::NoopSettingsRuntime,
            )
        })
    };
    let first = spawn(microphone_update);
    let second = spawn(theme_update);
    let mut events = backend.subscribe();
    barrier.wait();

    let results = [first.join().unwrap(), second.join().unwrap()];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let stale = results
        .iter()
        .find_map(|result| result.as_ref().err())
        .expect("one stale settings document");
    assert_eq!(stale.code, BackendErrorCode::Busy);
    assert!(stale.retryable);
    assert_eq!(backend.snapshot().preferences_revision, 1);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(PreferencesChange { revision: 1 })
    ));
    assert!(matches!(
        events.try_recv(),
        Err(crate::EventRecvError::Empty)
    ));
}

#[tokio::test]
async fn terminal_silence_stop_uses_volume_and_does_not_change_desktop_preferences() {
    let (backend, _) = backend();
    backend.start().await.unwrap();
    let preferences = backend.get_preferences();
    assert!(!preferences.silence_auto_stop_enabled);
    let id = backend
        .start_terminal_dictation(
            DictationStartOptions::default(),
            false,
            std::future::pending(),
        )
        .await
        .unwrap();
    let context = backend
        .state
        .read()
        .unwrap()
        .dictation_context
        .clone()
        .unwrap();
    assert_eq!(context.recording.silence_after_ms, Some(15_000));
    let mut events = backend.subscribe();
    let progress = backend.engine_progress_sink();
    progress
        .publish(
            id,
            EngineProgress::RecordingLevel {
                elapsed_ms: 9_000,
                level: 0.0,
            },
        )
        .unwrap();
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(
            event.kind,
            BackendEventKind::RecordingControlRequested(_)
        ));
    }
    progress
        .publish(
            id,
            EngineProgress::RecordingLevel {
                elapsed_ms: 10_000,
                level: 0.0,
            },
        )
        .unwrap();
    let mut cancelled = false;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::RecordingControlRequested(control) = event.kind {
            assert_eq!(control.action, crate::RecordingControlAction::Cancel);
            cancelled = true;
        }
    }
    assert!(cancelled);
    backend.cancel_dictation(Some(id)).await.unwrap();
    let id = backend
        .start_terminal_dictation(
            DictationStartOptions::default(),
            false,
            std::future::pending(),
        )
        .await
        .unwrap();
    let mut events = backend.subscribe();
    for elapsed_ms in [100, 200, 300] {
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
    progress
        .publish(
            id,
            EngineProgress::RecordingLevel {
                elapsed_ms: 15_299,
                level: 0.0,
            },
        )
        .unwrap();
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(
            event.kind,
            BackendEventKind::RecordingControlRequested(_)
        ));
    }
    progress
        .publish(
            id,
            EngineProgress::RecordingLevel {
                elapsed_ms: 15_300,
                level: 0.0,
            },
        )
        .unwrap();
    let mut stopped = false;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::RecordingControlRequested(control) = event.kind {
            assert_eq!(control.action, crate::RecordingControlAction::Stop);
            stopped = true;
        }
    }
    assert!(stopped);
    backend.cancel_dictation(Some(id)).await.unwrap();
    assert_eq!(
        backend.get_preferences().silence_auto_stop_enabled,
        preferences.silence_auto_stop_enabled
    );
    backend
        .start_dictation_with_options(DictationStartOptions {
            insert_text: false,
            ..Default::default()
        })
        .await
        .unwrap();
    let context = backend
        .state
        .read()
        .unwrap()
        .dictation_context
        .clone()
        .unwrap();
    assert_eq!(context.recording.silence_after_ms, None);
    backend.cancel_dictation(None).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn aborted_startup_removes_orphan_recording_draft() {
    struct DelayedStartEngine {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Semaphore>,
    }

    impl DictationEngine for DelayedStartEngine {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<DictationContext>,
            _progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            boxed(async move {
                entered.notify_waiters();
                release.acquire().await.unwrap().forget();
                Ok(())
            })
        }

        fn finish(
            &self,
            _session_id: SessionId,
            _progress: Arc<dyn EngineProgressSink>,
        ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
            boxed(async {
                Ok(EngineResult {
                    corrections_applied: false,
                    raw_text: String::new(),
                    asr_transcript: None,
                    polished_text: String::new(),
                    polish_source: None,
                    duration_ms: 0,
                    provider_failure: None,
                    polish_failed: false,
                    asr_ms: None,
                    polish_ms: None,
                    has_audio_recording: None,
                    asr_call_label: None,
                    llm_call_label: None,
                })
            })
        }

        fn cancel(&self, _session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            boxed(async { Ok(()) })
        }
    }

    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let data_dir = TestDataDir::new("abort-startup-orphan-draft");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(DelayedStartEngine {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
            }),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            task_spawner: Arc::new(TokioTaskSpawner),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    backend.start().await.unwrap();

    let mut starting = Box::pin(backend.start_dictation_with_options(DictationStartOptions {
        output_target: DictationOutputTarget::Undecided,
        insert_text: false,
        ..DictationStartOptions::default()
    }));
    // Drive the starter until the provisional recording draft is written and
    // the delayed engine is waiting inside start().
    let wait_entered = entered.notified();
    tokio::pin!(wait_entered);
    tokio::select! {
        biased;
        _ = &mut wait_entered => {},
        _ = &mut starting => panic!("start settled before delayed engine entered"),
    }
    let draft = backend
        .list_history()
        .unwrap()
        .into_iter()
        .find(|entry| entry.error_code.as_deref() == Some("recording"));
    assert!(
        draft.is_some(),
        "undecided startup must persist a provisional recording draft"
    );

    // Shutdown settles provisional drafts immediately; the abandoned starter
    // must still observe Cancelled without leaving a recording row behind.
    backend.shutdown().await.unwrap();
    release.add_permits(1);
    let error = starting.await.unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    assert!(
        backend
            .list_history()
            .unwrap()
            .into_iter()
            .all(|entry| entry.error_code.as_deref() != Some("recording")),
        "aborted startup must not leave an orphan recording draft"
    );
}

#[tokio::test]
async fn startup_and_offline_editing_survive_corrupt_generation_and_missing_device_id() {
    for corrupt_mode in ["corrupt_generation", "missing_device_id"] {
        let data_dir = TestDataDir::new(&format!("startup-sync-fault-{corrupt_mode}"));
        let sync_dir = data_dir.path().join("encrypted-sync");
        crate::fs_ops::create_dir_all(sync_dir.join("protected")).unwrap();
        if corrupt_mode == "corrupt_generation" {
            crate::fs_ops::write(sync_dir.join("generation.json"), b"{not-json").unwrap();
        } else {
            crate::fs_ops::write(
                sync_dir.join("protected/orphan.enc"),
                b"existing-ciphertext",
            )
            .unwrap();
        }

        let mut deps = BackendDependencies::unsupported();
        deps.dictation_engine = Arc::new(FakeEngine);
        deps.credential_store = Arc::new(crate::credentials::InMemoryCredentialStore::default());
        deps.marketplace_config = Some(
            crate::marketplace::MarketplaceConfig::new("https://market.example")
                .unwrap(),
        );
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().into(),
                ..BackendConfig::default()
            },
            deps,
        )
        .expect("sync metadata/identity fault must not brick OpenLessBackend::new");
        backend.start().await.expect("offline startup must succeed");
        backend.ensure_runtime_ready().unwrap();

        // Local editing works immediately offline while cloud sync reports RecoveryRequired.
        let mut prefs = backend.get_preferences();
        prefs.theme_mode = crate::shared_types::ThemeMode::Dark;
        backend
            .update_settings(
                prefs,
                crate::SettingsUpdateOptions::STRICT,
                &crate::NoopSettingsRuntime,
            )
            .unwrap();
        assert_eq!(
            backend.get_preferences().theme_mode,
            crate::shared_types::ThemeMode::Dark
        );
        assert!(backend.local_sync_recovery_report().unwrap().sync_fenced);
        if corrupt_mode == "missing_device_id" {
            assert!(!sync_dir.join("device-id").exists());
        } else {
            assert_eq!(
                crate::fs_ops::read(sync_dir.join("generation.json")).unwrap(),
                b"{not-json"
            );
        }
    }
}

#[tokio::test]
async fn blocked_startup_does_not_require_a_usable_temporary_directory() {
    let fixture = TestDataDir::new("blocked-no-temp");
    crate::fs_ops::create_dir_all(fixture.path()).unwrap();
    let file = fixture.path().join("not-a-directory");
    crate::fs_ops::write(&file, b"untouched").unwrap();
    let original = fixture.path().join("original-user-data");
    let error = BackendError::new(BackendErrorCode::Persistence, "storage unavailable");
    let backend = OpenLessBackend::blocked_startup_at(
        BackendConfig {
            data_dir: original.clone(),
            ..BackendConfig::default()
        },
        error.clone(),
        file.join("unusable-placeholder"),
    );
    assert_eq!(backend.startup_error().unwrap().code, error.code);
    assert_eq!(
        backend.local_migration_store().err().unwrap().code,
        error.code
    );
    assert_eq!(backend.start().await.unwrap_err().code, error.code);
    assert_eq!(backend.ensure_runtime_ready().unwrap_err().code, error.code);
    assert!(!original.exists());
    assert_eq!(crate::fs_ops::read(file).unwrap(), b"untouched");
}

#[tokio::test]
async fn restore_host_blocked_startup_is_visible_and_never_opens_or_mutates_real_stores() {
    struct ForbiddenRuntime;
    impl crate::SettingsRuntime for ForbiddenRuntime {
        fn prepare(
            &self,
            _: &crate::SettingsEffectPlan,
        ) -> Result<crate::SettingsEffectReceipt, crate::SettingsEffectFailure> {
            panic!("blocked startup must not run Host effects")
        }
    }
    let data_dir = TestDataDir::new("blocked-startup");
    let error = BackendError::new(BackendErrorCode::Persistence, "local storage access denied");
    let backend = OpenLessBackend::blocked_startup(
        BackendConfig {
            data_dir: data_dir.path().into(),
            ..BackendConfig::default()
        },
        error,
    );
    assert!(!data_dir.path().exists());
    assert_eq!(
        backend.start().await.unwrap_err().code,
        BackendErrorCode::Persistence
    );
    assert!(!backend.snapshot().running);
    assert_eq!(
        backend.ensure_runtime_ready().unwrap_err().code,
        BackendErrorCode::Persistence
    );
    let mut target = backend.get_preferences();
    target.launch_at_login = true;
    assert_eq!(
        backend
            .update_settings(
                target,
                crate::SettingsUpdateOptions::STRICT,
                &ForbiddenRuntime
            )
            .unwrap_err()
            .code,
        BackendErrorCode::Persistence
    );
    assert_eq!(
        backend
            .begin_less_computer_capture(SessionId::new())
            .unwrap_err()
            .code,
        BackendErrorCode::Persistence
    );
    assert!(!data_dir.path().exists());
}

#[test]
fn style_deletion_preserves_assets_and_references_on_preference_failure() {
    let (backend, _) = backend();
    let pack = backend
        .create_style_pack(StylePack {
            name: "Temporary".into(),
            prompt: "prompt".into(),
            ..Default::default()
        })
        .unwrap();
    backend.activate_style_pack(&pack.id).unwrap();
    let assets = backend.data_dir().join("style-pack-assets").join(&pack.id);
    crate::fs_ops::create_dir_all(&assets).unwrap();
    crate::fs_ops::write(assets.join("icon.png"), b"fixture").unwrap();
    let before = backend.snapshot();
    for name in ["preferences.json", "style-packs.json"] {
        crate::store::fail_next_store_write(&backend.data_dir().join(name), false);
        assert!(backend.remove_style_pack(&pack.id).is_err());
        assert_eq!(backend.get_preferences().active_style_pack_id, pack.id);
        assert!(backend.style_packs.get(&pack.id).is_ok());
        assert!(assets.join("icon.png").exists());
        assert_eq!(
            backend.snapshot().preferences_revision,
            before.preferences_revision
        );
        assert_eq!(
            backend.snapshot().style_pack_revision,
            before.style_pack_revision
        );
    }
    // Fail inside SQLite after the style rows have been written, before the
    // preference upsert. Both documents must roll back together.
    let database = crate::store::Db::shared(&crate::store::Scope::data_dir(
        backend.data_dir().to_owned(),
    ))
    .unwrap();
    let sql = |statement: &str| {
        database
            .read(|conn| {
                conn.execute_batch(statement).unwrap();
                Ok(())
            })
            .unwrap()
    };
    sql(
        "CREATE TEMP TRIGGER refuse_preferences BEFORE INSERT ON store_document
         WHEN NEW.name = 'preferences.json' BEGIN SELECT RAISE(ABORT, 'fixture'); END",
    );
    assert_eq!(
        backend.remove_style_pack(&pack.id).unwrap_err().code,
        BackendErrorCode::Persistence
    );
    assert_eq!(backend.get_preferences().active_style_pack_id, pack.id);
    assert!(backend.style_packs.get(&pack.id).is_ok());
    assert!(assets.join("icon.png").exists());
    assert_eq!(
        backend.snapshot().style_pack_revision,
        before.style_pack_revision
    );
    sql("DROP TRIGGER refuse_preferences");
    backend.remove_style_pack(&pack.id).unwrap();
    assert!(!assets.exists());
    assert_ne!(backend.get_preferences().active_style_pack_id, pack.id);
}

#[test]
fn field_commits_keep_the_revision_of_their_own_document_and_reject_stale_edits() {
    use crate::settings::patch::PreferencePatch;
    let (backend, _) = backend();
    let edit =
        |days| PreferencePatch::from([("/historyRetentionDays".into(), serde_json::json!(days))]);
    let strict = crate::SettingsUpdateOptions::STRICT;
    let runtime = crate::NoopSettingsRuntime;
    let (_, start) = backend.settings_snapshot();
    let (first, first_revision) = backend
        .commit_preference_patch(&edit(19), strict.at_revision(start), &runtime)
        .unwrap();
    let (second, second_revision) = backend
        .commit_preference_patch(&edit(21), strict, &runtime)
        .unwrap();
    assert_eq!(
        (first.history_retention_days, first_revision),
        (19, start + 1)
    );
    assert_eq!(
        (second.history_retention_days, second_revision),
        (21, start + 2)
    );
    let stale = backend
        .commit_preference_patch(&edit(7), strict.at_revision(first_revision), &runtime)
        .unwrap_err();
    assert_eq!(stale.code, BackendErrorCode::Busy);
    assert_eq!(backend.settings_snapshot(), (second, second_revision));
}

#[test]
fn a_restore_after_persistence_cannot_relabel_the_original_commit() {
    struct Hook(Mutex<Option<Box<dyn FnOnce() + Send>>>);
    impl crate::TaskSpawner for Hook {
        fn spawn(&self, _task: BoxFuture<'static, ()>) {
            if let Some(callback) = self.0.lock().unwrap().take() {
                callback();
            }
        }
    }

    let dir = TestDataDir::new("post-write-restore");
    let hook = Arc::new(Hook(Mutex::new(None)));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().into(),
            ..Default::default()
        },
        BackendDependencies {
            task_spawner: hook.clone(),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let runtime = crate::NoopSettingsRuntime;
    let strict = crate::SettingsUpdateOptions::STRICT;
    let mut initial = backend.get_preferences();
    initial.testing_features_enabled = true;
    backend.update_settings(initial, strict, &runtime).unwrap();

    // Disabling testing dispatches cleanup after persistence and before publication.
    let store = backend.preferences.clone();
    let gate = crate::local_store::gate::open_for_data_dir(backend.data_dir()).unwrap();
    *hook.0.lock().unwrap() = Some(Box::new(move || {
        let permit = gate.try_exclusive().unwrap();
        let mut replacement = store.sync_snapshot(&permit).unwrap();
        replacement["historyRetentionDays"] = serde_json::json!(41);
        store.sync_replace_raw(replacement, &permit).unwrap();
    }));
    let patch = crate::settings::patch::PreferencePatch::from([
        ("/testingFeaturesEnabled".into(), serde_json::json!(false)),
        ("/historyRetentionDays".into(), serde_json::json!(19)),
    ]);
    let (reported, revision) = backend
        .commit_preference_patch(&patch, strict, &runtime)
        .unwrap();
    let (live, current) = backend.settings_snapshot();
    assert_eq!(reported.history_retention_days, 19);
    assert_eq!(live.history_retention_days, 41);
    assert_eq!(current, revision + 1);
    assert_eq!(backend.snapshot().preferences_revision, current);
}

#[test]
fn an_uncertain_commit_invalidates_the_draft_if_reread_confirms_the_write() {
    let (backend, _) = backend();
    let (mut old, revision) = backend.settings_snapshot();
    let strict = crate::SettingsUpdateOptions::STRICT;
    let runtime = crate::NoopSettingsRuntime;
    let mut next = old.clone();
    next.show_capsule = !old.show_capsule;
    crate::store::fail_next_store_write(&backend.data_dir().join("preferences.json"), true);
    let failed = backend
        .update_settings(next, strict.at_revision(revision), &runtime)
        .unwrap_err();
    let (saved, after) = backend.settings_snapshot();
    assert_ne!(saved.show_capsule, old.show_capsule);
    old.microphone_device_name = "USB mic".into();
    assert_eq!(failed.code, BackendErrorCode::OutcomeUnknown);
    assert_eq!(after, revision + 1);
    let stale = backend
        .update_settings(old, strict.at_revision(revision), &runtime)
        .unwrap_err();
    assert_eq!(stale.code, BackendErrorCode::Busy);
    assert_eq!(backend.settings_snapshot(), (saved, after));
}

#[test]
fn windows_mode_round_trips_before_an_unrelated_save() {
    use crate::shared_types::WindowsInsertionMode;
    let root = TestDataDir::new("windows-insertion");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: root.path().into(),
            ..BackendConfig::for_profile(HostProfiles::windows())
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let (mut draft, revision) = backend.settings_snapshot();
    draft.windows_insertion_mode = WindowsInsertionMode::SendInput;
    let strict = crate::SettingsUpdateOptions::STRICT;
    let runtime = crate::NoopSettingsRuntime;
    let first = backend
        .update_settings(draft, strict.at_revision(revision), &runtime)
        .unwrap();
    let (mut next, current) = backend.settings_snapshot();
    assert_eq!(first.preferences, next);
    let disk = crate::store::debug_document_bytes(root.path(), "preferences.json").unwrap();
    let decoded =
        crate::UserPreferences::decode_with_profile(&disk, backend.platform_profile()).unwrap();
    next.microphone_device_name = "USB mic".into();
    assert_eq!(
        next.windows_sendinput_insertion_only,
        decoded.windows_sendinput_insertion_only
    );
    let saved = backend
        .update_settings(next, strict.at_revision(current), &runtime)
        .unwrap();
    assert_eq!(
        saved.preferences.windows_insertion_mode,
        WindowsInsertionMode::SendInput
    );
    let mut reset = saved.preferences;
    reset.windows_insertion_mode = WindowsInsertionMode::Tsf;
    let reset = backend.update_settings(reset, strict, &runtime).unwrap();
    assert!(!reset.preferences.windows_sendinput_insertion_only);
}

#[test]
fn a_rejected_host_extension_edit_refreshes_the_next_draft() {
    use crate::{NoopSettingsRuntime, SettingsUpdateOptions};
    let root = TestDataDir::new("extension-conflict");
    let profile =
        HostProfiles::linux().with_preference_extensions(vec![crate::PreferenceExtensionSpec {
            key: "localRules".into(),
            editable: true,
            syncable: false,
        }]);
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: root.path().into(),
            ..BackendConfig::for_profile(profile)
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let strict = SettingsUpdateOptions::STRICT;
    let runtime = NoopSettingsRuntime;
    let mut initial = backend.get_preferences();
    initial
        .host_extensions
        .insert("localRules".into(), serde_json::json!("A"));
    backend.update_settings(initial, strict, &runtime).unwrap();
    let (mut stale, revision) = backend.settings_snapshot();
    let mut disk: serde_json::Value = serde_json::from_slice(
        &crate::store::debug_document_bytes(root.path(), "preferences.json").unwrap(),
    )
    .unwrap();
    disk["localRules"] = serde_json::json!("B");
    crate::store::write_document_payload(
        root.path(),
        "preferences.json",
        &serde_json::to_vec(&disk).unwrap(),
    )
    .unwrap();
    stale
        .host_extensions
        .insert("localRules".into(), serde_json::json!("C"));
    let refused = backend
        .update_settings(stale, strict.at_revision(revision), &runtime)
        .unwrap_err();
    assert_eq!(refused.code, BackendErrorCode::Busy);
    let (fresh, latest) = backend.settings_snapshot();
    let patch = crate::settings::patch::PreferencePatch::from([(
        "/historyRetentionDays".into(),
        serde_json::json!(19),
    )]);
    assert_eq!(fresh.host_extensions["localRules"], "B");
    assert!(latest > revision);
    let (saved, _) = backend
        .commit_preference_patch(&patch, strict.at_revision(latest), &runtime)
        .unwrap();
    assert_eq!(saved.host_extensions["localRules"], "B");
    assert_eq!(saved.history_retention_days, 19);
}
