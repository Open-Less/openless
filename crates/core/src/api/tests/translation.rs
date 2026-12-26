use super::*;

#[tokio::test]
async fn stop_time_translation_updates_only_the_frozen_polish_choice() {
    use crate::testing::FixtureEngineAction;

    let data_dir = std::env::temp_dir().join(format!(
        "openless-stop-time-translation-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.microphone_device_name = "Frozen microphone".to_string();
    preferences.active_asr_provider = "local-qwen3".to_string();
    preferences.active_llm_provider = "openai-compatible".to_string();
    preferences.local_asr_active_model = "frozen-asr-model".to_string();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();
    let mut events = backend.subscribe();

    let session_id = backend.start_dictation().await.unwrap();
    assert!(!backend.snapshot().dictation.translation_active);
    let mut changed = backend.get_preferences();
    changed.microphone_device_name = "Changed microphone".to_string();
    changed.active_asr_provider = "changed-provider".to_string();
    changed.active_llm_provider = "changed-provider".to_string();
    changed.local_asr_active_model = "changed-asr-model".to_string();
    changed.translation_target_language = "日本語".to_string();
    changed.working_languages = vec!["English".to_string()];
    backend.set_preferences(changed).unwrap();

    backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: Some(true),
            ..DictationStopOptions::default()
        })
        .await
        .unwrap();

    assert_eq!(
        engine.actions(),
        vec![
            FixtureEngineAction::Start(session_id),
            FixtureEngineAction::UpdateContext(session_id),
            FixtureEngineAction::Finish(session_id),
        ]
    );
    let contexts = engine.contexts();
    assert_eq!(contexts.len(), 2);
    assert!(!contexts[0].polish.translation_active);
    let expected = contexts[0].with_translation_requested(true);
    assert_eq!(*contexts[1], expected);
    assert_eq!(
        contexts[1].recording.microphone_device_name.as_deref(),
        Some("Frozen microphone")
    );
    assert_eq!(contexts[1].asr.provider_id, "local-qwen3");
    assert_eq!(contexts[1].asr.model.as_deref(), Some("frozen-asr-model"));
    assert_eq!(contexts[1].llm.provider_id, "openai-compatible");
    assert_eq!(contexts[1].polish.translation_target_language, "English");
    assert_eq!(
        contexts[1].polish.working_languages,
        vec!["简体中文".to_string()]
    );
    assert!(backend.list_history().unwrap()[0].translation_active);
    let mut saw_translation_finalization = false;
    while let Ok(event) = events.try_recv() {
        if matches!(
            event.kind,
            BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                phase: DictationPhase::Transcribing,
                translation_active: true,
                ..
            })
        ) {
            saw_translation_finalization = true;
        }
    }
    assert!(saw_translation_finalization);

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn stop_time_translation_can_disable_the_start_time_choice() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-stop-time-translation-off-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();

    backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: true,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    assert!(backend.snapshot().dictation.translation_active);
    backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: Some(false),
            ..DictationStopOptions::default()
        })
        .await
        .unwrap();

    let contexts = engine.contexts();
    assert_eq!(contexts.len(), 2);
    assert!(contexts[0].polish.translation_active);
    assert!(!contexts[1].polish.translation_active);
    assert!(!backend.list_history().unwrap()[0].translation_active);

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn active_translation_update_changes_only_the_session_polish_choice() {
    use crate::testing::FixtureEngineAction;

    let data_dir = std::env::temp_dir().join(format!(
        "openless-active-translation-update-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    let mut preferences = backend.get_preferences();
    preferences.microphone_device_name = "Frozen microphone".to_string();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();

    let session_id = backend.start_dictation().await.unwrap();
    backend
        .update_dictation_translation_requested(true)
        .await
        .unwrap();
    assert!(backend.snapshot().dictation.translation_active);
    backend.stop_dictation().await.unwrap();

    assert_eq!(
        engine.actions(),
        vec![
            FixtureEngineAction::Start(session_id),
            FixtureEngineAction::UpdateContext(session_id),
            FixtureEngineAction::Finish(session_id),
        ]
    );
    let contexts = engine.contexts();
    assert_eq!(contexts.len(), 2);
    assert_eq!(
        contexts[1].recording.microphone_device_name.as_deref(),
        Some("Frozen microphone")
    );
    assert!(!contexts[0].polish.translation_active);
    assert!(contexts[1].polish.translation_active);
    assert!(backend.list_history().unwrap()[0].translation_active);

    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn session_translation_toggle_never_claims_an_ineffective_target_or_a_new_session() {
    let data = TestDataDir::new("translation-toggle-effective");
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
    let backend = backend_with_dictation_engine(data.path().into(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    for language in ["", "English"] {
        let mut prefs = backend.get_preferences();
        prefs.translation_target_language = language.into();
        prefs.working_languages = vec!["English".into()];
        backend.set_preferences(prefs).unwrap();
        let id = backend.start_dictation().await.unwrap();
        for _ in 0..2 {
            backend
                .toggle_dictation_translation_for_session(id)
                .unwrap();
            assert!(!backend.snapshot().dictation.translation_active);
        }
        backend.stop_dictation().await.unwrap();
        let next = backend.start_dictation().await.unwrap();
        assert!(backend
            .toggle_dictation_translation_for_session(id)
            .is_err());
        assert!(!backend.snapshot().dictation.translation_active);
        backend.cancel_dictation(Some(next)).await.unwrap();
    }
    assert!(engine
        .contexts()
        .iter()
        .all(|context| !context.polish.translation_active));
    assert!(backend
        .list_history()
        .unwrap()
        .iter()
        .all(|entry| !entry.translation_active));
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn translation_requested_during_context_capture_is_session_scoped() {
    struct SlowContext {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl HostContextAdapter for SlowContext {
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            let entered = self.entered.clone();
            let release = self.release.clone();
            boxed(async move {
                entered.notify_one();
                release.notified().await;
                Ok(HostContextCapture::default())
            })
        }
    }
    let data_dir = TestDataDir::new("translation-during-context");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "translated");
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.host_actions = Arc::new(FakeHost::default());
    dependencies.text_inserter = Arc::new(FakeInserter);
    dependencies.dictation_engine = Arc::new(engine.clone());
    dependencies.services.host_context = Arc::new(SlowContext {
        entered: entered.clone(),
        release: release.clone(),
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
    preferences.translation_target_language = "English".into();
    preferences.working_languages = vec!["简体中文".into()];
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    for requested in [true, false] {
        let start = tokio::spawn({
            let backend = backend.clone();
            async move { backend.start_dictation().await }
        });
        entered.notified().await;
        if requested {
            let id = backend.snapshot().dictation.session_id.unwrap();
            backend
                .toggle_dictation_translation_for_session(id)
                .unwrap();
            backend
                .toggle_dictation_translation_for_session(id)
                .unwrap();
            let result = backend.toggle_dictation_translation_for_session(id);
            release.notify_one();
            assert!(
                result.is_ok(),
                "Starting must retain translation before context exists: {result:?}"
            );
        } else {
            release.notify_one();
        }
        start.await.unwrap().unwrap();
        assert_eq!(backend.snapshot().dictation.translation_active, requested);
        backend.stop_dictation().await.unwrap();
        assert_eq!(
            engine.contexts().last().unwrap().polish.translation_active,
            requested
        );
    }
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn streaming_translation_deltas_flush_without_duplicate_final_text() {
    assert_streaming_polish_delivery(true, None).await;
}
