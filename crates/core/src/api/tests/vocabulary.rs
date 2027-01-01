use super::*;
use crate::types::VocabularyChange;

#[test]
fn vocabulary_learning_settings_migrate_normalize_and_roundtrip() {
    let old: UserPreferences = serde_json::from_str("{}").unwrap();
    assert!(old.vocabulary_learning_enabled);
    assert!(old.expression_learning_enabled);
    let disabled: UserPreferences = serde_json::from_str(
        r#"{"vocabularyLearningEnabled": false, "expressionLearningEnabled": false}"#,
    )
    .unwrap();
    assert!(!disabled.vocabulary_learning_enabled);
    assert!(!disabled.expression_learning_enabled);
    assert_eq!(old.vocabulary_learning_settings, Default::default());
    let prefs: UserPreferences = serde_json::from_value(serde_json::json!({
        "vocabularyLearningSettings": {
            "observationSeconds": 0, "suggestionSeconds": 999, "maxPhraseChars": 99
        }
    }))
    .unwrap();
    assert_eq!(prefs.vocabulary_learning_settings.observation_seconds, 10);
    assert_eq!(prefs.vocabulary_learning_settings.suggestion_seconds, 60);
    assert_eq!(prefs.vocabulary_learning_settings.max_phrase_chars, 32);
    assert_eq!(
        prefs.vocabulary_learning_settings.suggestion_position,
        crate::shared_types::VocabularySuggestionPosition::NearInput
    );
    let restored: UserPreferences =
        serde_json::from_value(serde_json::to_value(&prefs).unwrap()).unwrap();
    assert_eq!(
        restored.vocabulary_learning_settings,
        prefs.vocabulary_learning_settings
    );
}

#[test]
fn vocabulary_suggestion_position_roundtrips_and_defaults_for_old_settings() {
    use crate::shared_types::{VocabularyLearningSettings, VocabularySuggestionPosition};
    let old: VocabularyLearningSettings = serde_json::from_value(serde_json::json!({
        "observationSeconds": 20, "suggestionSeconds": 30, "maxPhraseChars": 16
    }))
    .unwrap();
    assert_eq!(
        old.suggestion_position,
        VocabularySuggestionPosition::NearInput
    );
    for (value, expected) in [
        ("nearInput", VocabularySuggestionPosition::NearInput),
        ("bottomRight", VocabularySuggestionPosition::BottomRight),
    ] {
        let prefs: UserPreferences = serde_json::from_value(serde_json::json!({
            "vocabularyLearningSettings": { "suggestionPosition": value }
        }))
        .unwrap();
        assert_eq!(
            prefs.vocabulary_learning_settings.suggestion_position,
            expected
        );
        let encoded = serde_json::to_value(&prefs).unwrap();
        assert_eq!(
            encoded["vocabularyLearningSettings"]["suggestionPosition"],
            value
        );
        let restored: UserPreferences = serde_json::from_value(encoded).unwrap();
        assert_eq!(
            restored.vocabulary_learning_settings.suggestion_position,
            expected
        );
    }
}

#[tokio::test]
async fn expression_prompt_requires_consent_and_clear_removes_stable_directions() {
    let (backend, _) = backend();
    assert!(Arc::ptr_eq(
        &backend.expression_profile,
        &backend.repositories().expression_profile
    ));
    backend
        .set_credential(
            crate::CredentialKey::new(
                crate::CredentialNamespace::Llm,
                Some("ark".into()),
                crate::credentials::LLM_API_KEY_ACCOUNT,
            )
            .unwrap(),
            crate::SecretValue::new("fixture-key"),
        )
        .await
        .unwrap();
    let profile = backend
        .expression_profile
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .clone();
    let signal = crate::expression_observation::ExpressionSignal {
        line_breaks: 1,
        exclamations: 0,
        terminal_punctuation: 0,
        ..Default::default()
    };
    for index in 0..10 {
        profile
            .record(uuid::Uuid::new_v4(), 100 + index % 4, signal)
            .unwrap();
    }
    assert_eq!(profile.stable_directions().unwrap().len(), 1);
    let options = DictationStartOptions::default();
    let mut opt_out_prefs = backend.get_preferences();
    opt_out_prefs.expression_learning_enabled = false;
    backend.set_preferences(opt_out_prefs).unwrap();
    let capture =
        || backend.capture_dictation_context(&options, DictationContextPurpose::Dictation);
    assert!(!capture()
        .await
        .unwrap()
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
    let mut prefs = backend.get_preferences();
    prefs.expression_learning_enabled = true;
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    backend.set_preferences(prefs).unwrap();
    assert!(backend.get_preferences().expression_learning_enabled);
    let context = capture().await.unwrap();
    assert!(
        context
            .effective_polish_system_prompt()
            .contains("用户经多次编辑"),
        "translation={} prompt={:?}",
        context.polish.translation_active,
        context.effective_polish_system_prompt()
    );
    assert!(!context
        .polish
        .style_system_prompt
        .contains("用户经多次编辑"));
    assert_eq!(
        context
            .effective_polish_system_prompt()
            .matches("用户经多次编辑")
            .count(),
        1
    );
    let translated = context.with_translation_requested(true);
    assert_eq!(
        translated.polish.style_system_prompt,
        context.polish.style_system_prompt
    );
    assert!(!translated
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
    let normal = translated.with_translation_requested(false);
    assert_eq!(
        normal.polish.style_system_prompt,
        context.polish.style_system_prompt
    );
    assert_eq!(
        normal.effective_polish_system_prompt(),
        context.effective_polish_system_prompt()
    );
    let mut translated_options = options.clone();
    translated_options.translation_requested = true;
    // Enable an effective target while keeping the original profile frozen.
    let mut prefs = backend.get_preferences();
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    backend.set_preferences(prefs).unwrap();
    let translated_start = backend
        .capture_dictation_context(&translated_options, DictationContextPurpose::Dictation)
        .await
        .unwrap();
    assert!(translated_start.polish.translation_active);
    assert!(!translated_start
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
    backend.clear_expression_profile().unwrap();
    assert!(translated_start
        .with_translation_requested(false)
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
    assert!(backend.expression_profile_directions().unwrap().is_empty());
    assert!(!capture()
        .await
        .unwrap()
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
}

#[tokio::test]
async fn expression_capture_does_not_wait_for_busy_settings_gate() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.expression_learning_enabled = true;
    backend.set_preferences(prefs).unwrap();
    let gate = Arc::clone(&backend.settings_write_gate);
    let (locked_tx, locked_rx) = std::sync::mpsc::sync_channel(1);
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _guard = gate.lock().unwrap();
        locked_tx.send(()).unwrap();
        let _ = release_rx.recv();
    });
    locked_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let options = DictationStartOptions::default();
    let context = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        backend.capture_dictation_context(&options, DictationContextPurpose::Dictation),
    )
    .await
    .expect("busy settings must not block capture")
    .unwrap();
    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert!(!context
        .effective_polish_system_prompt()
        .contains("用户经多次编辑"));
}

#[test]
fn expression_profile_corruption_requires_explicit_clear() {
    let directory = TestDataDir::new("expression-corruption");
    let path = directory.path().join("expression-profile.json");
    crate::fs_ops::create_dir_all(directory.path()).unwrap();
    crate::fs_ops::write(&path, b"unknown profile").unwrap();
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: directory.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies::unsupported(),
    )
    .unwrap();
    assert!(backend.expression_profile_directions().is_err());
    assert_eq!(
        crate::store::debug_document_bytes(directory.path(), "expression-profile.json").as_deref(),
        Some(&b"unknown profile"[..])
    );
    backend.clear_expression_profile().unwrap();
    assert!(backend.expression_profile_directions().unwrap().is_empty());
}

#[test]
fn expression_opt_out_preserves_pending_vocabulary_suggestions() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.expression_learning_enabled = true;
    prefs.vocabulary_learning_enabled = true;
    backend.set_preferences(prefs.clone()).unwrap();
    backend
        .queue_pending_correction("原词".into(), "新词".into())
        .unwrap();
    prefs.expression_learning_enabled = false;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert_eq!(backend.pending_corrections().len(), 1);
}

#[test]
fn vocabulary_learning_expired_suggestions_cannot_be_accepted() {
    let (backend, _) = backend();
    let suggestion = backend
        .queue_pending_correction("错词".into(), "Codex".into())
        .unwrap()
        .unwrap();
    backend.pending_corrections.lock().unwrap()[0].expires_at_ms = 0;
    assert!(backend
        .accept_pending_correction(&suggestion.id)
        .unwrap()
        .is_none());
    assert!(backend.list_vocabulary().unwrap().is_empty());
    assert!(backend.pending_corrections().is_empty());
}

#[test]
fn vocabulary_learning_explicit_collection_is_confirmed_and_idempotent() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    assert!(prefs.vocabulary_learning_enabled);
    prefs.vocabulary_learning_enabled = false;
    backend.set_preferences(prefs).unwrap();
    assert!(!backend.get_preferences().vocabulary_learning_enabled);
    let word = backend
        .add_learned_vocabulary(" Codex ".into())
        .unwrap()
        .unwrap();
    assert_eq!(word.phrase, "Codex");
    assert_eq!(word.note.as_deref(), Some(LEARNED_VOCAB_NOTE));
    assert!(backend
        .add_learned_vocabulary("Codex".into())
        .unwrap()
        .is_none());
    assert!(backend.add_learned_vocabulary("\n".into()).is_err());
    assert!(backend
        .add_learned_vocabulary("first\nsecond".into())
        .is_err());
    assert!(backend.add_learned_vocabulary("a".repeat(65)).is_err());
    assert_eq!(backend.list_vocabulary().unwrap().len(), 1);
}

#[test]
fn vocabulary_facade_persists_shared_types_and_publishes_revisions() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-backend-vocab-{}",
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

    let entry = backend.add_vocabulary("OpenLess".into(), None).unwrap();
    let rule = backend
        .add_correction_rule("几粒".into(), "几例".into())
        .unwrap();
    backend.set_vocabulary_enabled(&entry.id, false).unwrap();
    backend.remove_correction_rule(&rule.id).unwrap();

    assert!(!backend.list_vocabulary().unwrap()[0].enabled);
    assert!(backend.list_correction_rules().unwrap().is_empty());
    assert_eq!(backend.snapshot().vocabulary_revision, 4);
    for expected_revision in 1..=4 {
        let event = events.try_recv().unwrap();
        assert_eq!(
            event.kind,
            BackendEventKind::VocabularyChanged(VocabularyChange {
                revision: expected_revision,
            })
        );
    }
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[test]
fn correction_suggestions_are_bounded_idempotent_and_committed_by_core() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-correction-suggestions-{}",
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
    let mut events = backend.subscribe();

    let first = backend
        .queue_pending_correction("扣的爱思".into(), "Codex".into())
        .unwrap()
        .unwrap();
    assert_eq!(first.observation_id, None);
    assert!(serde_json::to_value(&first)
        .unwrap()
        .get("observationId")
        .is_none());
    assert!(backend
        .queue_pending_correction("扣的爱思".into(), "Codex".into())
        .unwrap()
        .is_none());
    for index in 0..MAX_PENDING_CORRECTIONS {
        backend
            .queue_pending_correction(format!("old-{index}"), format!("new-{index}"))
            .unwrap();
    }
    let pending = backend.pending_corrections();
    assert_eq!(pending.len(), MAX_PENDING_CORRECTIONS);
    assert!(pending.iter().all(|item| item.id != first.id));

    let accepted = pending[0].clone();
    assert_eq!(
        backend
            .accept_pending_correction(&accepted.id)
            .unwrap()
            .unwrap(),
        accepted
    );
    assert!(backend
        .accept_pending_correction(&accepted.id)
        .unwrap()
        .is_none());
    let learned = backend
        .list_vocabulary()
        .unwrap()
        .into_iter()
        .find(|entry| entry.phrase == accepted.replacement)
        .unwrap();
    assert_eq!(learned.note.as_deref(), Some("从手改中自动收集"));

    let rejected = backend.pending_corrections()[0].id.clone();
    assert!(backend.reject_pending_correction(&rejected));
    assert!(!backend.reject_pending_correction(&rejected));
    backend.dismiss_pending_corrections();
    backend.dismiss_pending_corrections();
    assert!(backend.pending_corrections().is_empty());

    let mut suggestion_events = 0;
    let mut vocabulary_events = 0;
    while let Ok(event) = events.try_recv() {
        match event.kind {
            BackendEventKind::VocabularySuggestionsChanged(_) => suggestion_events += 1,
            BackendEventKind::VocabularyChanged(_) => vocabulary_events += 1,
            _ => {}
        }
    }
    assert_eq!(suggestion_events, MAX_PENDING_CORRECTIONS + 4);
    assert_eq!(vocabulary_events, 1);
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn expression_learning_can_observe_without_vocabulary_and_stops_on_opt_out() {
    let data_dir = TestDataDir::new("expression-consent");
    let observation = Arc::new(FakeEditObservation::default());
    let mut services = crate::domains::BackendServices::unsupported();
    services.edit_observation = observation.clone();
    let text = "今天我们先完成这个工作然后再讨论";
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(crate::testing::FixtureDictationEngine::successful(
                text, text,
            )),
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            services,
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    let mut prefs = backend.get_preferences();
    assert!(prefs.expression_learning_enabled);
    prefs.expression_learning_enabled = true;
    prefs.vocabulary_learning_enabled = false;
    backend.set_preferences(prefs).unwrap();
    backend.start().await.unwrap();
    let session_id = backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();
    {
        let sinks = observation.sinks.lock().unwrap();
        assert_eq!(sinks[0].session_id(), Some(session_id));
        assert!(sinks[0].observation_id().is_some());
    }
    assert_eq!(observation.typed_texts.lock().unwrap().as_slice(), [text]);
    let edit = crate::host_document::EditPair {
        source: String::new(),
        target: "\n".into(),
        before: "今天我们先完成这个工作".into(),
        after: "然后再讨论".into(),
    };
    observation.publish(0, edit.clone());
    let saved = crate::store::debug_document_bytes(data_dir.path(), "expression-profile.json")
        .expect("expression payload");
    let saved = String::from_utf8(saved).unwrap();
    assert!(!saved.contains(text));
    assert!(backend.pending_corrections().is_empty());
    let mut prefs = backend.get_preferences();
    prefs.expression_learning_enabled = false;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    observation.publish(0, edit);
    assert_eq!(
        crate::store::debug_document_bytes(data_dir.path(), "expression-profile.json")
            .expect("expression payload"),
        saved.into_bytes()
    );
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn expression_opt_out_during_dictation_does_not_arm_an_observer() {
    let data_dir = TestDataDir::new("expression-opt-out-during-dictation");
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
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = false;
    prefs.expression_learning_enabled = true;
    backend.set_preferences(prefs).unwrap();
    backend.start().await.unwrap();
    backend.start_dictation().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.expression_learning_enabled = false;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    backend.stop_dictation().await.unwrap();
    assert!(observation.typed_texts.lock().unwrap().is_empty());
    assert!(!data_dir.path().join("expression-profile.json").exists());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn disabled_vocabulary_learning_is_not_rearmed_by_an_older_dictation() {
    for streaming in [false, true] {
        let data_dir = TestDataDir::new("privacy-disabled-during-dictation");
        let observation = Arc::new(FakeEditObservation::default());
        let mut services = crate::domains::BackendServices::unsupported();
        services.edit_observation = observation.clone();
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: data_dir.path().to_path_buf(),
                ..BackendConfig::default()
            },
            BackendDependencies {
                voice_activation_runtime: None,
                host_actions: Arc::new(FakeHost::default()),
                text_inserter: Arc::new(FakeInserter),
                dictation_engine: Arc::new(FakeEngine),
                credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
                task_spawner: Arc::new(TokioTaskSpawner),
                services,
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap();
        let mut preferences = backend.get_preferences();
        preferences.vocabulary_learning_enabled = true;
        preferences.expression_learning_enabled = false;
        preferences.streaming_insert = streaming;
        backend.set_preferences(preferences).unwrap();
        backend.start().await.unwrap();
        backend.start_dictation().await.unwrap();
        let mut preferences = backend.get_preferences();
        preferences.vocabulary_learning_enabled = false;
        backend
            .update_settings(
                preferences,
                crate::SettingsUpdateOptions::STRICT,
                &crate::NoopSettingsRuntime,
            )
            .unwrap();
        backend.stop_dictation().await.unwrap();
        assert!(
            observation.typed_texts.lock().unwrap().is_empty(),
            "a frozen true preference cannot restart native document observation"
        );
    }
}

#[tokio::test]
async fn vocabulary_group_switch_is_applied_to_the_next_dictation_snapshot() {
    let data = TestDataDir::new("dictation-vocabulary-groups");
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
    let backend =
        backend_with_dictation_engine(data.path().to_path_buf(), Arc::new(engine.clone()));
    backend.start().await.unwrap();
    backend.add_vocabulary("张雨辰".to_string(), None).unwrap();
    let create_group = |name: &str, phrase: Option<&str>| {
        backend
            .write_vocabulary_group(
                None,
                crate::VocabPreset {
                    id: format!("user-{}", uuid::Uuid::new_v4().simple()),
                    name: name.into(),
                    phrases: phrase.into_iter().map(str::to_string).collect(),
                },
            )
            .unwrap()
    };
    let class_one = create_group("一班", Some("张宇晨"));
    let class_two = create_group("二班", Some("张雨辰"));
    let empty = create_group("空词库", None);
    backend
        .set_active_vocabulary_group(Some(&class_one.id))
        .unwrap();
    backend.start_dictation().await.unwrap();
    backend
        .set_active_vocabulary_group(Some(&class_two.id))
        .unwrap();
    backend.stop_dictation().await.unwrap();
    backend.start_dictation().await.unwrap();
    backend
        .set_active_vocabulary_group(Some(&empty.id))
        .unwrap();
    backend.stop_dictation().await.unwrap();
    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();
    backend.set_active_vocabulary_group(None).unwrap();
    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    let contexts = engine.contexts();
    assert_eq!(contexts.len(), 4);
    for (context, phrase) in
        contexts
            .iter()
            .zip([Some("张宇晨"), Some("张雨辰"), None, Some("张雨辰")])
    {
        assert_eq!(
            context.asr.prompt,
            phrase.map(|phrase| format!("{phrase}."))
        );
        assert_eq!(
            context.polish.hotwords,
            phrase.into_iter().collect::<Vec<_>>()
        );
    }
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn dictation_captures_preferences_style_and_vocabulary_once_per_session() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-context-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful("raw", "polished");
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
            dictation_engine: Arc::new(engine.clone()),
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
    let mut preferences = backend.get_preferences();
    preferences.microphone_device_name = "Session microphone".to_string();
    preferences.active_asr_provider = "local-qwen3".to_string();
    preferences.active_llm_provider = "openai-compatible".to_string();
    preferences.local_asr_active_model = "qwen3-asr-1.7b".to_string();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    backend.set_preferences(preferences).unwrap();
    backend
        .add_vocabulary("OpenLess".to_string(), None)
        .unwrap();

    backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: true,
            style_pack_id: None,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    assert!(backend.snapshot().dictation.translation_active);
    let mut changed = backend.get_preferences();
    changed.microphone_device_name = "Changed microphone".to_string();
    changed.active_asr_provider = "changed-provider".to_string();
    changed.translation_target_language = "日本語".to_string();
    backend.set_preferences(changed).unwrap();
    backend.stop_dictation().await.unwrap();

    let contexts = engine.contexts();
    assert_eq!(contexts.len(), 1);
    let context = &contexts[0];
    assert_eq!(
        context.recording.microphone_device_name.as_deref(),
        Some("Session microphone")
    );
    assert_eq!(context.asr.provider_id, "local-qwen3");
    assert_eq!(context.asr.model.as_deref(), Some("qwen3-asr-1.7b"));
    assert_eq!(context.asr.prompt.as_deref(), Some("OpenLess."));
    assert_eq!(context.polish.translation_target_language, "English");
    assert!(context.polish.translation_active);
    backend.shutdown().await.unwrap();
    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn completed_dictation_applies_enabled_correction_rules_before_insert_and_history() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-completed-correction-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let inserter = crate::testing::FixtureTextInserter::with_outcome(InsertOutcome::Inserted);
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(inserter.clone()),
            dictation_engine: Arc::new(crate::testing::FixtureDictationEngine::successful(
                "10粒样品和禁用词",
                "10粒样品和禁用词",
            )),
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
    backend
        .add_correction_rule("{num}粒".to_string(), "{num}例".to_string())
        .unwrap();
    let disabled = backend
        .add_correction_rule("禁用词".to_string(), "不应出现".to_string())
        .unwrap();
    backend
        .set_correction_rule_enabled(&disabled.id, false)
        .unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    let result = backend.stop_dictation().await.unwrap();

    assert_eq!(result.polished_text, "10例样品和禁用词");
    assert!(inserter.actions().iter().any(|action| matches!(
        action,
        crate::testing::FixtureInsertionAction::Insert { text, .. }
            if text == "10例样品和禁用词"
    )));
    assert_eq!(
        backend.list_history().unwrap()[0].final_text,
        result.polished_text
    );

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn post_polish_corrections_span_stream_chunks_and_reach_both_target_and_history() {
    assert_streaming_polish_delivery(false, Some(("你好", false))).await;
    assert_streaming_polish_delivery(false, Some(("你(好)$", true))).await;
}

#[test]
fn history_feedback_confirmation_updates_next_recognition_vocabulary_only_once() {
    let (backend, _) = backend();
    let entry = history_learning_fixture(&backend, "请使用 codx 完成这个任务");
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let old_snapshot = backend.asr_vocabulary_phrases();
    let result = backend
        .submit_history_learning(
            &source.feedback_id,
            "请使用 codex 完成这个任务".into(),
            true,
            false,
        )
        .unwrap();
    assert_eq!(result.candidates.len(), 1);
    assert!(!result.expression_recorded);
    assert!(!backend.asr_vocabulary_phrases().contains(&"codex".into()));
    let retry = backend
        .submit_history_learning(
            &source.feedback_id,
            "请使用 codex 完成这个任务".into(),
            true,
            false,
        )
        .unwrap();
    assert_eq!(retry.candidates[0].id, result.candidates[0].id);
    let id = &result.candidates[0].id;
    assert!(backend
        .accept_history_learning(&source.feedback_id, id)
        .unwrap());
    assert!(!backend
        .accept_history_learning(&source.feedback_id, id)
        .unwrap());
    assert!(backend.asr_vocabulary_phrases().contains(&"codex".into()));
    assert!(backend
        .enabled_vocabulary_phrases()
        .contains(&"codex".into()));
    assert!(!old_snapshot.contains(&"codex".into()));
    assert_eq!(
        backend.list_history().unwrap()[0].final_text,
        entry.final_text
    );
    assert_eq!(
        backend
            .submit_history_learning(&source.feedback_id, "another payload".into(), true, false)
            .err()
            .unwrap()
            .message,
        "learningPayloadConflict"
    );
}

#[test]
fn history_expression_opt_in_is_abstract_and_once_per_session_on_feedback_day() {
    let (backend, _) = backend();
    let original = "今天我们先完成这个工作然后再讨论";
    let corrected = "今天我们先完成这个工作\n然后再讨论";
    let entry = history_learning_fixture(&backend, original);
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let no_expression = backend
        .submit_history_learning(&source.feedback_id, corrected.into(), true, false)
        .unwrap();
    assert!(!no_expression.expression_recorded);
    assert!(no_expression.candidates.is_empty());
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let result = backend
        .submit_history_learning(&source.feedback_id, corrected.into(), true, true)
        .unwrap();
    assert!(result.expression_recorded);
    assert!(result.candidates.is_empty());
    let retry = backend
        .submit_history_learning(&source.feedback_id, corrected.into(), true, true)
        .unwrap();
    assert!(retry.expression_recorded);
    let another = backend.begin_history_learning(&entry.id).unwrap();
    assert!(
        !backend
            .submit_history_learning(&another.feedback_id, corrected.into(), false, true)
            .unwrap()
            .expression_recorded
    );
    let stored = String::from_utf8(
        crate::store::debug_document_bytes(&backend.config.data_dir, "expression-profile.json")
            .unwrap(),
    )
    .unwrap();
    assert!(!stored.contains(original));
    assert!(!stored.contains("今天"));
    let document: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(document["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(
        document["evidence"][0]["day"].as_i64().unwrap(),
        i64::from(crate::timestamps::learning_day(backend.clock.today_local()))
    );
    assert!(backend.expression_profile_directions().unwrap().is_empty());
}

#[test]
fn group_delete_and_edit_cannot_overwrite_a_newer_group() {
    use crate::vocabulary::editor::GroupDraft;
    let (backend, _) = backend();
    let draft = GroupDraft::new(None);
    backend
        .save_vocabulary_group(draft.clone(), " Terms ".into(), "One\nTwo\none")
        .unwrap();
    backend
        .save_vocabulary_group(draft, " Terms ".into(), "One\nTwo\none")
        .unwrap();
    let snapshot = backend.vocabulary_snapshot().unwrap();
    assert_eq!(snapshot.groups.len(), 1);
    assert_eq!(snapshot.current().unwrap().name, "Terms");
    assert_eq!(snapshot.words.len(), 2);
    let remove = snapshot.removal([snapshot.words[0].id.clone()].into());
    let edit = snapshot.edit_target(1).unwrap();
    backend
        .append_vocabulary_phrases(snapshot.active.as_deref(), vec!["Three".into()])
        .unwrap();
    assert_eq!(
        backend.remove_words(remove).unwrap_err().code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        backend.edit_word(edit, "Other".into()).unwrap_err().code,
        BackendErrorCode::Busy
    );
    let fresh = backend.vocabulary_snapshot().unwrap();
    assert_eq!(fresh.current().unwrap().phrases, ["One", "Two", "Three"]);
    backend
        .remove_words(fresh.removal([fresh.words[0].id.clone(), fresh.words[2].id.clone()].into()))
        .unwrap();
    assert_eq!(
        backend
            .vocabulary_snapshot()
            .unwrap()
            .current()
            .unwrap()
            .phrases,
        ["Two"]
    );
}

#[test]
fn default_word_edit_reenables_disabled_entries_and_preserves_learned_filter() {
    use crate::vocabulary::{editor::WordFilter, import::ImportSource};
    let (backend, _) = backend();
    backend.add_learned_vocabulary("spoken".into()).unwrap();
    let manual = backend.add_vocabulary("Editor".into(), None).unwrap();
    backend.set_vocabulary_enabled(&manual.id, false).unwrap();
    let snapshot = backend.vocabulary_snapshot().unwrap();
    let learned = snapshot.matching_words("", WordFilter::Learned);
    assert_eq!(learned.len(), 1);
    assert_eq!(snapshot.words[learned[0]].phrase, "spoken");
    let index = snapshot.matching_words(" EDItor ", WordFilter::Manual)[0];
    backend
        .edit_word(snapshot.edit_target(index).unwrap(), "Writer".into())
        .unwrap();
    let after = backend.vocabulary_snapshot().unwrap();
    assert!(after
        .words
        .iter()
        .any(|w| w.phrase == "Writer" && w.enabled));
    let preview = ImportSource::Lines("writer\nTERMS\nterms\nNew")
        .preview(&after.words)
        .unwrap();
    backend.add_vocabulary("Terms".into(), None).unwrap();
    let summary = backend.import_vocabulary(None, preview).unwrap();
    assert_eq!((summary.added, summary.skipped), (1, 3));
}

#[test]
fn input_rule_rejects_no_op_and_keeps_create_and_edit_semantics() {
    let (backend, _) = backend();
    let noop = backend.edit_correction_rule(None, " same ".into(), "same".into(), false);
    assert_eq!(noop.unwrap_err().code, BackendErrorCode::InvalidArgument);
    let rule = backend
        .edit_correction_rule(None, " cat ".into(), " dog ".into(), false)
        .unwrap();
    let updated = backend
        .edit_correction_rule(Some(&rule.id), "cat".into(), "cot".into(), false)
        .unwrap();
    assert_eq!(updated.id, rule.id);
    assert_eq!(updated.replacement, "cot");
    assert_eq!(backend.list_correction_rules().unwrap(), [updated]);
}
