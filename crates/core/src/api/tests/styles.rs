use super::*;

#[test]
fn style_pack_facade_owns_mutations_and_publishes_revisions() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-backend-style-packs-{}",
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
    let pack = backend
        .create_style_pack(StylePack {
            name: "Linux contract".to_string(),
            prompt: "prompt".to_string(),
            ..StylePack::default()
        })
        .unwrap();
    backend.set_style_pack_enabled(&pack.id, false).unwrap();
    backend.remove_style_pack(&pack.id).unwrap();

    assert_eq!(backend.snapshot().style_pack_revision, 3);
    let mut style_revisions = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::StylePacksChanged(change) = event.kind {
            style_revisions.push(change.revision);
        }
    }
    assert_eq!(style_revisions, vec![1, 2, 3]);
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[test]
fn activating_style_pack_publishes_preferences_and_style_revisions() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-activate-style-pack-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let pack = backend
        .create_style_pack(StylePack {
            name: "Activate me".to_string(),
            prompt: "prompt".to_string(),
            ..StylePack::default()
        })
        .unwrap();
    let mut events = backend.subscribe();
    let before = backend.snapshot();

    let active = backend.activate_style_pack(&pack.id).unwrap();

    assert!(active.active);
    assert_eq!(backend.get_preferences().active_style_pack_id, pack.id);
    let after = backend.snapshot();
    assert_eq!(after.preferences_revision, before.preferences_revision + 1);
    assert_eq!(after.style_pack_revision, before.style_pack_revision + 1);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::PreferencesChanged(_)
    ));
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::StylePacksChanged(_)
    ));
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[test]
fn removing_style_pack_cleans_active_id_and_orphan_hotkey() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-remove-style-pack-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    let pack = backend
        .create_style_pack(StylePack {
            name: "Temporary pack".to_string(),
            prompt: "prompt".to_string(),
            ..StylePack::default()
        })
        .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.active_style_pack_id = pack.id.clone();
    preferences
        .style_pack_hotkeys
        .push(crate::shared_types::StylePackHotkey {
            pack_id: pack.id.clone(),
            binding: crate::shared_types::ShortcutBinding {
                primary: "K".to_string(),
                modifiers: vec!["ctrl".to_string()],
            },
        });
    backend.set_preferences(preferences).unwrap();

    let outcome = backend.remove_style_pack(&pack.id).unwrap();

    let preferences = backend.get_preferences();
    assert_ne!(preferences.active_style_pack_id, pack.id);
    assert!(preferences
        .style_pack_hotkeys
        .iter()
        .all(|entry| entry.pack_id != pack.id));
    let hotkey_change = outcome
        .effects
        .hotkeys
        .expect("removal must expose the host hotkey effect");
    assert!(hotkey_change
        .previous
        .style_packs
        .iter()
        .any(|entry| entry.pack_id == pack.id));
    assert!(hotkey_change
        .next
        .style_packs
        .iter()
        .all(|entry| entry.pack_id != pack.id));
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn translation_picker_updates_current_engine_and_remembers_only_the_language() {
    let data_dir = TestDataDir::new("translation-picker-current");
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend =
        backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    prefs.microphone_device_name = "captured microphone".into();
    backend.set_preferences(prefs).unwrap();
    let session = backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let mut changed = backend.get_preferences();
    changed.microphone_device_name = "next microphone".into();
    backend.set_preferences(changed).unwrap();
    let selected = backend
        .select_dictation_translation_target(session, "ja".into())
        .unwrap();
    assert_eq!(selected.target_language, "日本語");
    assert_eq!(
        backend.get_preferences().translation_target_language,
        "日本語"
    );
    assert_eq!(
        backend.get_preferences().microphone_device_name,
        "next microphone"
    );
    backend.stop_dictation().await.unwrap();
    let contexts = engine.contexts();
    let last = contexts.last().unwrap();
    assert_eq!(last.polish.translation_target_language, "日本語");
    assert_eq!(
        last.recording.microphone_device_name.as_deref(),
        Some("captured microphone")
    );
    assert!(last.polish.translation_active);
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn translation_picker_save_failure_keeps_active_and_saved_targets() {
    let data_dir = TestDataDir::new("translation-picker-save-failure");
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend = backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine));
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    backend.set_preferences(prefs).unwrap();
    let session = backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let file = backend.preferences.persistence_path().to_path_buf();
    crate::store::fail_next_write(&file, false);
    assert!(backend
        .select_dictation_translation_target(session, "日本語".into())
        .is_err());
    assert_eq!(
        backend
            .dictation_translation_target()
            .unwrap()
            .target_language,
        "English"
    );
    assert_eq!(
        backend.get_preferences().translation_target_language,
        "English"
    );
    backend.cancel_dictation(Some(session)).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn translation_picker_rejects_stale_sessions_finalization_and_redundant_targets() {
    let data_dir = TestDataDir::new("translation-picker-stale");
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend = backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine));
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    backend.set_preferences(prefs).unwrap();
    let options = DictationStartOptions {
        translation_requested: true,
        ..Default::default()
    };
    let first = backend
        .start_dictation_with_options(options.clone())
        .await
        .unwrap();
    backend.cancel_dictation(Some(first)).await.unwrap();
    let second = backend.start_dictation_with_options(options).await.unwrap();
    assert!(backend
        .select_dictation_translation_target(first, "日本語".into())
        .is_err());
    assert!(backend
        .select_dictation_translation_target(second, "简体中文".into())
        .is_err());
    assert!(backend
        .select_dictation_translation_target(second, "unknown".into())
        .is_err());
    assert_eq!(
        backend
            .dictation_translation_target()
            .unwrap()
            .target_language,
        "English"
    );
    backend.stop_dictation().await.unwrap();
    assert!(backend
        .select_dictation_translation_target(second, "日本語".into())
        .is_err());
    assert_eq!(
        backend.get_preferences().translation_target_language,
        "English"
    );
    backend.shutdown().await.unwrap();
}

#[test]
fn removing_a_style_warns_about_hotkey_failure_after_the_deletion_commits() {
    struct UnavailableHotkeys;

    impl crate::SettingsRuntime for UnavailableHotkeys {
        fn commit(
            &self,
            _: &crate::SettingsEffectPlan,
            _: &mut crate::SettingsEffectReceipt,
        ) -> Result<(), crate::SettingsEffectFailure> {
            Err(crate::SettingsEffectFailure::before_side_effect(
                BackendError::new(BackendErrorCode::Platform, "hotkey adapter unavailable"),
            ))
        }
    }

    let (backend, _) = backend();
    let create = |name: &str| {
        backend
            .create_style_pack(StylePack::from_local_template(
                name.to_owned(),
                String::new(),
            ))
            .unwrap()
    };
    let plain = create("No shortcut");
    assert_eq!(
        backend
            .remove_style_pack_with_runtime(&plain.id, &UnavailableHotkeys)
            .unwrap(),
        None,
    );

    let bound = create("With shortcut");
    let mut prefs = backend.get_preferences();
    prefs
        .style_pack_hotkeys
        .push(crate::shared_types::StylePackHotkey {
            pack_id: bound.id.clone(),
            binding: crate::ShortcutBinding {
                primary: "K".into(),
                modifiers: vec!["ctrl".into()],
            },
        });
    backend.set_preferences(prefs).unwrap();
    let warning = backend
        .remove_style_pack_with_runtime(&bound.id, &UnavailableHotkeys)
        .unwrap()
        .expect("a runtime failure should be reported separately");
    assert_eq!(warning.code, BackendErrorCode::Platform);
    assert!(backend.get_style_pack(&bound.id).is_err());
    assert!(backend.get_preferences().style_pack_hotkeys.is_empty());
}

#[test]
fn stale_style_editor_cannot_replace_a_newer_pack() {
    let (backend, _) = backend();
    let mut draft = backend
        .create_style_pack(StylePack::from_local_template(
            "Saved".into(),
            "First".into(),
        ))
        .unwrap();
    let id = draft.id.clone();
    draft.name = "Stale".into();
    draft.updated_at = Some("2000-01-01T00:00:00Z".into());
    let error = backend.update_style_pack_if_current(draft).unwrap_err();
    assert!(error.is_style_pack_conflict());
    assert_eq!(backend.get_style_pack(&id).unwrap().name, "Saved");
}

#[test]
fn hotkey_picker_uses_the_current_recording_and_its_output_only() {
    use DictationOutputTarget::*;
    let (core, _) = backend();
    assert!(core.hotkey_picker_state().is_none());
    let id = SessionId::new();
    {
        let mut state = core.state.write().unwrap();
        state.running = true;
        state.dictation.phase = DictationPhase::Starting;
        state.dictation.session_id = Some(id);
        state.dictation_style_picker_enabled = true;
        state.dictation_style_epoch = 9;
    }
    for output in [Qa, VoiceEdit, AskComposer] {
        core.state.write().unwrap().dictation_start_output_target = Some(output);
        assert!(core.hotkey_picker_state().is_none());
        assert!(core.dictation_picker_state().is_some());
    }
    for output in [ForegroundApp, QuickNote, Undecided, CloudNote] {
        core.state.write().unwrap().dictation_start_output_target = Some(output);
        let picker = core.hotkey_picker_state().unwrap();
        assert_eq!(picker.session_id, id);
        assert_eq!(picker.epoch, 9);
        assert!(!picker.mutable);
    }
    core.state.write().unwrap().dictation_style_picker_enabled = false;
    assert!(core.hotkey_picker_state().is_none());
    {
        let mut state = core.state.write().unwrap();
        state.dictation_style_picker_enabled = true;
        state.dictation.phase = DictationPhase::Completed;
    }
    assert!(core.hotkey_picker_state().is_none());
}
