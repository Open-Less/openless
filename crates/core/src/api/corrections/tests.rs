use super::*;
use crate::api::tests::*;

#[test]
fn changing_only_vocabulary_card_position_invalidates_pending_and_stale_sink() {
    use crate::shared_types::VocabularySuggestionPosition;
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = true;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let before = backend.get_preferences();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: before.vocabulary_learning_settings,
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: Arc::clone(&backend.edit_observation_generation),
        typed_text: "ZIP".into(),
        pending: Arc::clone(&backend.pending_corrections),
        events: Arc::clone(&backend.events),
        dictionary: Arc::clone(&backend.vocabulary),
    };
    let edit = crate::host_document::minimal_edit("ZIP", "VIP").unwrap();
    assert!(sink.publish(edit.clone()));
    assert!(!backend.pending_corrections().is_empty());
    let mut prefs = before.clone();
    prefs.vocabulary_learning_settings.suggestion_position =
        VocabularySuggestionPosition::BottomRight;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert!(backend.pending_corrections().is_empty());
    assert!(!sink.publish(edit));
    let saved = backend.get_preferences();
    assert!(saved.vocabulary_learning_enabled);
    assert_eq!(
        saved.vocabulary_learning_settings.suggestion_position,
        VocabularySuggestionPosition::BottomRight
    );
    assert_eq!(
        saved.vocabulary_learning_settings.observation_seconds,
        before.vocabulary_learning_settings.observation_seconds
    );
    assert_eq!(
        saved.vocabulary_learning_settings.suggestion_seconds,
        before.vocabulary_learning_settings.suggestion_seconds
    );
    assert_eq!(
        saved.vocabulary_learning_settings.max_phrase_chars,
        before.vocabulary_learning_settings.max_phrase_chars
    );
}

#[test]
fn expression_observation_obeys_generation_and_never_persists_text() {
    let directory = TestDataDir::new("expression-observation");
    let path = directory.path().join("profile.json");
    let profile = Arc::new(
        crate::expression_observation::ExpressionProfileStore::open(path.clone()).unwrap(),
    );
    let generation = Arc::new(AtomicU64::new(4));
    let gate = Arc::new(Mutex::new(()));
    let sink = CombinedEditObservationSink {
        vocabulary: None,
        expression_generation: Some(profile.generation()),
        expression_profile: Some(profile),
        typed_text: "今天我们先完成这个工作然后再讨论".into(),
        session_id: SessionId::new(),
        clock: Arc::new(SystemClock),
        generation: Arc::clone(&generation),
        expected_generation: 4,
        settings_gate: Arc::clone(&gate),
        duration: std::time::Duration::from_secs(60),
    };
    let edit = crate::host_document::EditPair {
        source: String::new(),
        target: "\n".into(),
        before: "今天我们先完成这个工作".into(),
        after: "然后再讨论".into(),
    };
    {
        let _guard = gate.lock().unwrap();
        assert!(!sink.publish(edit.clone()));
        assert!(!path.exists());
    }
    assert!(sink.publish(edit.clone()));
    let saved = crate::store::debug_file_document_bytes(&path, "expression-profile.json")
        .expect("expression payload");
    let saved = String::from_utf8(saved).unwrap();
    assert!(!saved.contains("今天"));
    generation.fetch_add(1, Ordering::AcqRel);
    assert!(!sink.publish(edit));
    assert_eq!(
        crate::store::debug_file_document_text(&path, "expression-profile.json").unwrap(),
        saved
    );
}

#[test]
fn vocabulary_observer_does_not_offer_fact_changes_as_words() {
    let (backend, _) = backend();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: crate::shared_types::VocabularyLearningSettings::default(),
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: Arc::clone(&backend.edit_observation_generation),
        typed_text: "今天买了十个苹果".into(),
        pending: Arc::clone(&backend.pending_corrections),
        events: Arc::clone(&backend.events),
        dictionary: Arc::clone(&backend.vocabulary),
    };
    let edit = crate::host_document::EditPair {
        before: "今天买了".into(),
        source: "十".into(),
        target: "九".into(),
        after: "个苹果".into(),
    };
    assert!(!sink.publish(edit));
    assert!(backend.pending_corrections().is_empty());
}

#[test]
fn vocabulary_learning_config_change_invalidates_pending_and_stale_sink() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = true;
    prefs.vocabulary_learning_settings.observation_seconds = 20;
    prefs.vocabulary_learning_settings.suggestion_seconds = 30;
    prefs.vocabulary_learning_settings.max_phrase_chars = 16;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: backend.get_preferences().vocabulary_learning_settings,
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: Arc::clone(&backend.edit_observation_generation),
        typed_text: "请使用 codx 完成任务".into(),
        pending: Arc::clone(&backend.pending_corrections),
        events: Arc::clone(&backend.events),
        dictionary: Arc::clone(&backend.vocabulary),
    };
    assert_eq!(
        sink.observation_duration(),
        std::time::Duration::from_secs(20)
    );
    let edit = crate::host_document::EditPair {
        source: "x".into(),
        target: "ex".into(),
        before: "请使用 cod".into(),
        after: " 完成任务".into(),
    };
    let before = jiff::Timestamp::now().as_millisecond();
    assert!(sink.publish(edit.clone()));
    let after = jiff::Timestamp::now().as_millisecond();
    let suggestion = backend.pending_corrections().pop().unwrap();
    assert!((before + 30_000..=after + 30_000).contains(&suggestion.expires_at_ms));
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_settings.observation_seconds = 999;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert_eq!(
        backend
            .get_preferences()
            .vocabulary_learning_settings
            .observation_seconds,
        60
    );
    assert!(backend.pending_corrections().is_empty());
    assert!(!sink.publish(edit));
    assert!(backend.pending_corrections().is_empty());
    assert!(backend.get_preferences().vocabulary_learning_enabled);
}

#[test]
fn observed_spelling_correction_saves_only_the_complete_confirmed_word() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = true;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: backend.get_preferences().vocabulary_learning_settings,
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: Arc::clone(&backend.edit_observation_generation),
        typed_text: "你好，ZIP和codx".into(),
        pending: Arc::clone(&backend.pending_corrections),
        events: Arc::clone(&backend.events),
        dictionary: Arc::clone(&backend.vocabulary),
    };
    assert!(sink.publish(
        crate::host_document::minimal_edit("你好，ZIP和codx", "你好，VIP和codex。").unwrap()
    ));
    let suggestions = backend.pending_corrections();
    assert_eq!(suggestions.len(), 2);
    assert_eq!(suggestions[0].observation_id, sink.observation_id());
    assert_eq!(suggestions[1].observation_id, sink.observation_id());
    assert_eq!(suggestions[0].pattern, "ZIP");
    assert_eq!(suggestions[0].replacement, "VIP");
    assert_eq!(suggestions[1].pattern, "codx");
    assert_eq!(suggestions[1].replacement, "codex");
    assert!(backend.list_vocabulary().unwrap().is_empty());
    backend
        .accept_pending_correction(&suggestions[0].id)
        .unwrap();
    let vocabulary = backend.list_vocabulary().unwrap();
    assert_eq!(vocabulary.len(), 1);
    assert_eq!(vocabulary[0].phrase, "VIP");
    assert!(backend
        .asr_vocabulary_phrases()
        .contains(&"VIP".to_string()));
    assert!(backend
        .enabled_vocabulary_phrases()
        .contains(&"VIP".to_string()));
    assert!(backend.list_correction_rules().unwrap().is_empty());

    // A matching changed letter is insufficient when the recovered word
    // came from outside this insertion.
    assert!(!sink.publish(crate::host_document::minimal_edit("Zebra", "Vebra").unwrap()));
    assert_eq!(backend.pending_corrections().len(), 1);
    // Confirmation is the commit boundary. A later recording snapshots
    // the complete corrected name for ASR and postprocessing, never "x".
    backend
        .accept_pending_correction(&suggestions[1].id)
        .unwrap();
    assert!(backend
        .asr_vocabulary_phrases()
        .contains(&"codex".to_string()));
    assert!(!backend.asr_vocabulary_phrases().contains(&"x".to_string()));
    assert!(backend.pending_corrections().is_empty());
    assert_eq!(backend.list_vocabulary().unwrap().len(), 2);
}

#[test]
fn dismissed_observation_confirmation_and_sensitive_queue_are_rejected() {
    let (backend, _) = backend();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: backend.get_preferences().vocabulary_learning_settings,
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: Arc::clone(&backend.edit_observation_generation),
        typed_text: "请使用 codx 完成任务".into(),
        pending: Arc::clone(&backend.pending_corrections),
        events: Arc::clone(&backend.events),
        dictionary: Arc::clone(&backend.vocabulary),
    };
    assert!(sink.publish(
        crate::host_document::minimal_edit("请使用 codx 完成任务", "请使用 codex 完成任务",)
            .unwrap()
    ));
    let suggestion = backend.pending_corrections().pop().unwrap();
    backend.disarm_edit_observation();
    backend.dismiss_pending_corrections();
    assert!(backend
        .accept_pending_correction(&suggestion.id)
        .unwrap()
        .is_none());
    assert!(backend.list_vocabulary().unwrap().is_empty());
    assert!(backend
        .queue_pending_correction("old".into(), "api_key: fixture".into(),)
        .is_err());
}

#[test]
fn vocabulary_learning_old_generation_cannot_queue_after_opt_out() {
    let (backend, _) = backend();
    let generation = AtomicU64::new(2);
    assert!(queue_pending_correction_state(
        &backend.pending_corrections,
        &backend.events,
        "错词".into(),
        "Codex".into(),
        Some((&generation, 1)),
        10
    )
    .unwrap()
    .is_none());
    assert!(backend.pending_corrections().is_empty());
}

#[tokio::test]
async fn a_confirmed_name_only_changes_subsequent_asr_and_polish_snapshots() {
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = true;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    let options = DictationStartOptions::default();
    let before = backend
        .capture_dictation_context(&options, DictationContextPurpose::Dictation)
        .await
        .unwrap();
    let sink = CoreEditObservationSink {
        session_id: SessionId::new(),
        settings: backend.get_preferences().vocabulary_learning_settings,
        expected_generation: backend.edit_observation_generation.load(Ordering::Acquire),
        generation: backend.edit_observation_generation.clone(),
        typed_text: "请使用 codx 完成任务".into(),
        pending: backend.pending_corrections.clone(),
        events: backend.events.clone(),
        dictionary: backend.vocabulary.clone(),
    };
    assert!(sink.publish(
        crate::host_document::minimal_edit("请使用 codx 完成任务", "请使用 codex 完成任务")
            .unwrap()
    ));
    let pending = backend.pending_corrections().pop().unwrap();
    let unconfirmed = backend
        .capture_dictation_context(&options, DictationContextPurpose::Dictation)
        .await
        .unwrap();
    assert!(!unconfirmed
        .polish
        .hotwords
        .iter()
        .any(|word| word == "codex"));
    backend.accept_pending_correction(&pending.id).unwrap();
    let next = backend
        .capture_dictation_context(&options, DictationContextPurpose::Dictation)
        .await
        .unwrap();
    assert!(next.polish.hotwords.iter().any(|word| word == "codex"));
    assert!(next
        .asr
        .prompt
        .as_deref()
        .is_some_and(|prompt| prompt.contains("codex")));
    assert!(!before.polish.hotwords.iter().any(|word| word == "codex"));
    assert!(!before
        .asr
        .prompt
        .as_deref()
        .is_some_and(|prompt| prompt.contains("codex")));
    // A second settled report against the same original insertion must
    // not offer the already confirmed word again.
    assert!(!sink.publish(
        crate::host_document::minimal_edit("请使用 codx 完成任务", "请使用 codex 完成任务")
            .unwrap()
    ));
    assert!(backend.pending_corrections().is_empty());
}
