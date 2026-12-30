mod record;
mod reports;

use super::*;
use crate::types::HistoryChange;

#[test]
fn draft_cleanup_and_repolish_are_independent_of_unrelated_history_rows() {
    let (backend, _) = backend();
    let id = SessionId::new();
    let mut recording = history_session(&id.to_string());
    recording.error_code = Some("recording".into());
    let mut note = history_session("note");
    note.source = HistorySource::QuickNote;
    for row in [recording, note, history_session("other")] {
        backend.append_history(row, 0, None).unwrap();
    }
    crate::store::debug_set_row_payload(backend.data_dir(), "history_session", "other", "{");
    assert!(backend.read_history_entry("other").is_err());
    assert!(backend.history.list().is_err());

    backend.remove_recording_draft(id);
    assert!(backend
        .read_history_entry(&id.to_string())
        .unwrap()
        .is_none());
    let updated = backend
        .apply_history_repolish("note", "revised".into(), None)
        .unwrap();
    assert_eq!(backend.list_history().unwrap(), [updated]);
    assert!(backend.history.contains("other").unwrap());
}

#[test]
fn history_facade_persists_shared_types_and_publishes_revisions() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-backend-history-{}",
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

    let mut entry = history_session("one");
    backend.append_history(entry.clone(), 30, Some(20)).unwrap();
    let asr_call = crate::auxiliary::AsrCallLabel {
        provider: "channel-b".into(),
        model: Some("model-b".into()),
    };
    let completed_error = backend
        .apply_history_retranscription(
            &entry.id,
            "must not replace history".into(),
            None,
            crate::auxiliary::RetranscriptionChannel::Asr,
            &asr_call,
            1,
        )
        .unwrap_err();
    assert_eq!(completed_error.code, BackendErrorCode::InvalidState);

    entry.final_text = "updated".to_string();
    entry.error_code = Some("polishFailed".to_string());
    assert!(backend.update_history_entry(entry.clone()).unwrap());
    let polish_error = backend
        .apply_history_retranscription(
            &entry.id,
            "must remain a preview".into(),
            None,
            crate::auxiliary::RetranscriptionChannel::Asr,
            &asr_call,
            1,
        )
        .unwrap_err();
    assert_eq!(polish_error.code, BackendErrorCode::InvalidState);

    entry.error_code = Some("transcribeFailed".to_string());
    assert!(backend.update_history_entry(entry.clone()).unwrap());
    assert!(!backend
        .update_history_entry(history_session("missing"))
        .unwrap());
    let retranscribed = backend
        .apply_history_retranscription(
            &entry.id,
            "retranscribed".into(),
            None,
            crate::auxiliary::RetranscriptionChannel::Asr,
            &asr_call,
            480,
        )
        .unwrap();
    assert_eq!(retranscribed.raw_transcript, "retranscribed");
    assert_eq!(retranscribed.final_text, "retranscribed");
    assert!(retranscribed.polish_source.is_none());
    assert_eq!(retranscribed.asr_provider.as_deref(), Some("channel-b"));
    assert_eq!(retranscribed.asr_model.as_deref(), Some("model-b"));
    assert_eq!(retranscribed.asr_ms, Some(480));
    assert!(retranscribed.error_code.is_none());
    assert!(retranscribed.llm_provider.is_none());
    assert!(retranscribed.llm_model.is_none());
    assert!(retranscribed.polish_ms.is_none());
    entry.error_code = Some("transcribeFailed".to_string());
    entry.asr_provider = Some("old-asr".into());
    entry.asr_model = Some("old-asr-model".into());
    entry.asr_ms = Some(1);
    entry.llm_provider = None;
    entry.llm_model = None;
    entry.polish_ms = None;
    assert!(backend.update_history_entry(entry.clone()).unwrap());
    let omni_call = crate::auxiliary::AsrCallLabel {
        provider: "recorded-omni-channel".into(),
        model: Some("omni-model".into()),
    };
    let omni_retranscribed = backend
        .apply_history_retranscription(
            &entry.id,
            "omni retranscribed".into(),
            Some("omni source".into()),
            crate::auxiliary::RetranscriptionChannel::Omni,
            &omni_call,
            960,
        )
        .unwrap();
    assert_eq!(omni_retranscribed.raw_transcript, "omni source");
    assert_eq!(omni_retranscribed.final_text, "omni retranscribed");
    assert_eq!(
        omni_retranscribed.polish_source.as_deref(),
        Some("omni source")
    );
    assert_eq!(omni_retranscribed.asr_provider, None);
    assert_eq!(omni_retranscribed.asr_model, None);
    assert_eq!(omni_retranscribed.asr_ms, None);
    assert_eq!(
        omni_retranscribed.llm_provider.as_deref(),
        Some("recorded-omni-channel")
    );
    assert_eq!(omni_retranscribed.llm_model.as_deref(), Some("omni-model"));
    assert_eq!(omni_retranscribed.polish_ms, Some(960));

    backend.delete_history(&entry.id).unwrap();
    backend.clear_history().unwrap();
    backend.record_activity("2026-08-27", 42, 1000).unwrap();

    assert!(backend.list_history().unwrap().is_empty());
    assert_eq!(backend.list_activity().unwrap()[0].chars, 42);
    assert_eq!(backend.snapshot().history_revision, 9);
    for expected_revision in 1..=9 {
        assert_eq!(
            events.try_recv().unwrap().kind,
            BackendEventKind::HistoryChanged(HistoryChange {
                revision: expected_revision,
            })
        );
    }
    assert_eq!(events.try_recv(), Err(crate::events::EventRecvError::Empty));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn voice_edit_handoff_keeps_polish_without_inserting_or_recording_intermediate_history() {
    let data_dir = TestDataDir::new("voice-edit-dictation-handoff");
    let engine = crate::testing::FixtureDictationEngine::successful("raw draft", "polished draft");
    let backend =
        backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine.clone()));
    let mut preferences = backend.get_preferences();
    preferences.streaming_insert = true;
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    let session = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::Undecided,
            ..Default::default()
        })
        .await
        .unwrap();
    let result = backend
        .stop_dictation_session_with_options(
            Some(session),
            DictationStopOptions::default(),
            Some(DictationOutputTarget::VoiceEdit),
        )
        .await
        .unwrap();
    assert_eq!(result.raw_text, "raw draft");
    assert_eq!(result.polished_text, "polished draft");
    assert_eq!(result.inserted, crate::types::InsertStatus::NotRequested);
    assert!(backend.list_history().unwrap().is_empty());
    let contexts = engine.contexts();
    let context = contexts.last().unwrap();
    assert_eq!(context.output_target, DictationOutputTarget::VoiceEdit);
    assert!(!context.insertion.enabled);
    assert!(!context.insertion.streaming);
    assert!(context.uses_llm_polisher());
    // Later instructions use the same output contract without another foreground handoff.
    let instruction = backend
        .start_dictation_with_options(DictationStartOptions {
            insert_text: false,
            output_target: DictationOutputTarget::VoiceEdit,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        backend
            .stop_dictation_session(instruction)
            .await
            .unwrap()
            .inserted,
        crate::types::InsertStatus::NotRequested
    );
    let contexts = engine.contexts();
    assert!(!contexts.last().unwrap().insertion.streaming);
    assert!(backend.list_history().unwrap().is_empty());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn ask_composer_has_no_draft_or_terminal_history_side_effect_at_cap() {
    use crate::testing::FixtureDictationEngine;
    let data = TestDataDir::new("ask-composer-history-cap");
    let backend = backend_with_dictation_engine(
        data.path().to_owned(),
        Arc::new(FixtureDictationEngine::successful(
            "spoken sentinel",
            "ordinary polish",
        )),
    );
    let mut preferences = backend.get_preferences();
    preferences.history_max_entries = Some(5);
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();
    for _ in 0..5 {
        let id = backend.start_dictation().await.unwrap();
        backend.stop_dictation_session(id).await.unwrap();
    }
    let original = backend.list_history().unwrap();
    assert_eq!(original.len(), 5);
    backend.shutdown().await.unwrap();

    for (engine, succeeds) in [
        (
            FixtureDictationEngine::successful("Ask-only speech", "Ask-only composer text"),
            true,
        ),
        (
            FixtureDictationEngine::failing(BackendError::new(
                BackendErrorCode::Provider,
                "fixture failure",
            )),
            false,
        ),
    ] {
        let backend = backend_with_dictation_engine(data.path().to_owned(), Arc::new(engine));
        backend.start().await.unwrap();
        let id = SessionId::new();
        backend
            .start_dictation_for_ask_composer(id, || true)
            .await
            .unwrap();
        assert_eq!(backend.list_history().unwrap(), original);
        assert_eq!(backend.stop_dictation_session(id).await.is_ok(), succeeds);
        assert_eq!(backend.list_history().unwrap(), original);
        let cancelled_id = SessionId::new();
        backend
            .start_dictation_for_ask_composer(cancelled_id, || true)
            .await
            .unwrap();
        backend.cancel_dictation(Some(cancelled_id)).await.unwrap();
        assert_eq!(backend.list_history().unwrap(), original);
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn cloud_notes_never_retain_history_or_audio_on_success_failure_or_cancel() {
    for outcome in [
        "success",
        "failure",
        "polish_failure",
        "empty",
        "cancel",
        "recording_fault",
    ] {
        let data_dir =
            std::env::temp_dir().join(format!("openless-cloud-note-{}", uuid::Uuid::new_v4()));
        let transcription = if outcome == "failure" {
            crate::testing::FixtureTranscriptionEngine::failing(BackendError::new(
                BackendErrorCode::Provider,
                "fixture",
            ))
        } else {
            crate::testing::FixtureTranscriptionEngine::successful(
                if outcome == "empty" {
                    ""
                } else {
                    "private text"
                },
                1000,
            )
        };
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(crate::ExternalAudioRecorder::with_recordings_directory(
                data_dir.join("recordings"),
            )),
            Arc::new(transcription),
            Arc::new(if outcome == "polish_failure" {
                crate::testing::FixtureTextPolisher::failing(BackendError::new(
                    BackendErrorCode::Provider,
                    "fixture polish",
                ))
            } else {
                crate::testing::FixtureTextPolisher::successful("polished private text")
            }),
        );
        let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine));
        backend.start().await.unwrap();
        let mut prefs = backend.get_preferences();
        prefs.record_audio_for_debug = true;
        backend.set_preferences(prefs).unwrap();
        let id = backend.start_external_dictation().await.unwrap();
        backend.feed_external_pcm(id, &vec![1; 32000]).unwrap();
        backend.set_dictation_cloud_note(id, true).unwrap();
        if outcome == "cancel" {
            backend.cancel_dictation(Some(id)).await.unwrap();
        } else if outcome == "recording_fault" {
            backend
                .report_recording_fault(
                    id,
                    BackendError::new(BackendErrorCode::Platform, "fixture recording fault"),
                )
                .await
                .unwrap();
        } else {
            let result = backend.stop_dictation_session(id).await;
            assert_eq!(result.is_ok(), outcome == "success");
            if let Ok(result) = result {
                assert_eq!(result.polished_text, "polished private text");
            }
        }
        assert!(backend.list_history().unwrap().is_empty(), "{outcome}");
        assert!(
            !data_dir
                .join("recordings")
                .join(format!("{id}.wav"))
                .exists(),
            "{outcome}"
        );
        assert!(backend.set_dictation_cloud_note(id, true).is_err());
        backend.shutdown().await.unwrap();
        // Crash recovery may only remove recordings with an explicit cleanup marker.
        crate::fs_ops::create_dir_all(data_dir.join("cloud-note-cleanup")).unwrap();
        crate::fs_ops::write(data_dir.join("cloud-note-cleanup").join(id.to_string()), "").unwrap();
        let private_wav = data_dir.join("recordings").join(format!("{id}.wav"));
        crate::fs_ops::write(&private_wav, "private").unwrap();
        let retained = data_dir.join("recordings/ordinary.wav");
        crate::fs_ops::write(&retained, "ordinary").unwrap();
        backend.start().await.unwrap();
        assert!(!private_wav.exists());
        assert!(retained.exists());
        backend.shutdown().await.unwrap();
        crate::fs_ops::remove_dir_all(data_dir).unwrap();
    }
}

#[tokio::test]
async fn external_audio_saves_failed_recordings_for_history_retry_and_prunes_successful_audio() {
    for fail in [false, true] {
        let data_dir =
            std::env::temp_dir().join(format!("openless-remote-history-{}", uuid::Uuid::new_v4()));
        let transcription = if fail {
            crate::testing::FixtureTranscriptionEngine::failing(BackendError::new(
                BackendErrorCode::Provider,
                "fixture ASR failure",
            ))
        } else {
            crate::testing::FixtureTranscriptionEngine::successful("received speech", 120_000)
        };
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(crate::ExternalAudioRecorder::with_recordings_directory(
                data_dir.join("recordings"),
            )),
            Arc::new(transcription.clone()),
            Arc::new(crate::testing::FixtureTextPolisher::successful(
                "complete transcription",
            )),
        );
        let backend = backend_with_dictation_engine(data_dir.clone(), Arc::new(engine));
        backend.start().await.unwrap();
        let mut prefs = backend.get_preferences();
        prefs.record_audio_for_debug = false;
        backend.set_preferences(prefs).unwrap();
        let session = backend.start_external_dictation().await.unwrap();
        let path = data_dir.join("recordings").join(format!("{session}.wav"));
        for second in 0..120 {
            backend
                .feed_external_pcm(session, &vec![second; 32_000])
                .unwrap();
        }
        let expected = transcription.pcm();
        assert_eq!(&crate::fs_ops::read(&path).unwrap()[44..], expected);
        let result = backend.stop_dictation_session(session).await;
        assert_eq!(result.is_err(), fail);
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].id, session.to_string());
        assert_eq!(history[0].has_audio_recording, Some(fail));
        if fail {
            assert_eq!(history[0].error_code.as_deref(), Some("transcribeFailed"));
            assert_eq!(&crate::fs_ops::read(path).unwrap()[44..], expected);
        } else {
            assert_eq!(history[0].final_text, "complete transcription");
            assert!(!path.exists());
        }
        backend.shutdown().await.unwrap();
        let _ = crate::fs_ops::remove_dir_all(data_dir);
    }
}

#[tokio::test]
async fn completed_dictation_persists_history_and_activity_from_the_session_snapshot() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-completed-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::testing::FixtureDictationEngine::successful_with_metadata(
        "raw voice",
        "translated output",
        Some("polished source".to_string()),
        1250,
    );
    let stamp = crate::timestamps::parse_timestamp("2026-08-28T12:34:56Z").unwrap();
    let fixed_clock = Arc::new(crate::testing::FixedClock::new(
        stamp,
        jiff::tz::Offset::UTC.to_datetime(stamp).date(),
    ));
    let backend = OpenLessBackend::new_with_clock(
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
        fixed_clock,
    )
    .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.translation_target_language = "English".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    // This fixed-clock test checks snapshot persistence, not wall-clock retention.
    // Retention is covered independently by history::tests.
    preferences.history_retention_days = 0;
    preferences.history_max_entries = Some(20);
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();

    let session_id = backend
        .start_dictation_with_options(DictationStartOptions {
            translation_requested: true,
            front_app: Some("Visual Studio Code".to_string()),
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    let before_completion = backend.snapshot().history_revision;
    let result = backend.stop_dictation().await.unwrap();

    assert_eq!(
        backend.snapshot().history_revision,
        before_completion + 1,
        "history and activity become visible together at completion"
    );
    assert_eq!(result.session_id, session_id);
    assert_eq!(result.polish_source.as_deref(), Some("polished source"));
    assert_eq!(result.duration_ms, 1250);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    let entry = &history[0];
    assert_eq!(entry.id, session_id.to_string());
    assert_eq!(entry.created_at, crate::timestamps::utc_text(stamp));
    assert_eq!(entry.raw_transcript, "raw voice");
    assert_eq!(entry.final_text, "translated output");
    assert_eq!(entry.polish_source.as_deref(), Some("polished source"));
    assert!(entry.translation_active);
    assert_eq!(entry.duration_ms, Some(1250));
    assert_eq!(
        entry.insert_status,
        crate::types::HistoryInsertStatus::Inserted
    );
    let activity = backend.list_activity().unwrap();
    assert_eq!(activity.len(), 1);
    assert_eq!(
        activity[0].date,
        jiff::tz::Offset::UTC.to_datetime(stamp).date().to_string()
    );
    assert_eq!(
        activity[0].chars,
        "translated output".chars().count() as u64
    );
    assert_eq!(activity[0].duration_ms, 1250);

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn polish_fallback_persists_the_polish_failed_history_code() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-polish-fallback-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::dictation_engine::PipelineDictationEngine::new(
        Arc::new(
            crate::testing::FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                vec![(25, 0.5)],
            )
            .with_archived_recording(true),
        ),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "raw fallback",
            25,
        )),
        Arc::new(crate::testing::FixtureTextPolisher::failing(
            crate::llm_protocol::reasoning_no_text_error().into_backend(),
        )),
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
    let mut prefs = backend.get_preferences();
    prefs.record_audio_for_debug = false;
    backend.set_preferences(prefs).unwrap();
    // Configure the default LLM channel so the polish call is actually dispatched
    // and fails; an unconfigured channel now runs as Raw (issue #1032).
    backend
        .set_credential(
            CredentialKey::new(
                crate::credentials::CredentialNamespace::Llm,
                Some("ark".to_string()),
                crate::credentials::LLM_API_KEY_ACCOUNT,
            )
            .unwrap(),
            SecretValue::new("fixture-key"),
        )
        .await
        .unwrap();

    backend.start_dictation().await.unwrap();
    let result = backend.stop_dictation().await.unwrap();

    assert_eq!(result.polished_text, "raw fallback");
    assert!(result.polish_failed);
    assert_eq!(
        result.provider_failure,
        Some(crate::ProviderFailure::ReasoningNoText)
    );
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].provider_failure, result.provider_failure);
    assert_eq!(
        serde_json::to_value(&history[0]).unwrap()["providerFailure"],
        "reasoning_no_text"
    );
    assert_eq!(history[0].error_code.as_deref(), Some("polishFailed"));
    assert!(history[0].asr_ms.is_some());
    assert!(history[0].polish_ms.is_some());
    assert_eq!(history[0].has_audio_recording, Some(false));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn short_polish_history_matches_the_executed_path() {
    #[derive(Clone, Copy)]
    struct Case {
        raw: &'static str,
        threshold: u32,
        translation: bool,
        insert_failed: bool,
        correction: Option<(&'static str, &'static str)>,
        polish_failed: bool,
        uses_polisher: bool,
    }
    let short = Case {
        raw: "确定",
        threshold: 8,
        translation: false,
        insert_failed: false,
        correction: None,
        polish_failed: false,
        uses_polisher: false,
    };
    let long = "确定重试确定重试好";
    let cases = [
        ("short", short),
        (
            "insert-failed",
            Case {
                insert_failed: true,
                ..short
            },
        ),
        (
            "long",
            Case {
                raw: long,
                uses_polisher: true,
                ..short
            },
        ),
        (
            "disabled",
            Case {
                threshold: 0,
                uses_polisher: true,
                ..short
            },
        ),
        (
            "translation",
            Case {
                translation: true,
                uses_polisher: true,
                ..short
            },
        ),
        (
            "expanded",
            Case {
                correction: Some(("确定", long)),
                uses_polisher: true,
                ..short
            },
        ),
        (
            "shortened",
            Case {
                raw: long,
                correction: Some((long, "确定")),
                ..short
            },
        ),
        (
            "polish-failed",
            Case {
                raw: long,
                polish_failed: true,
                uses_polisher: true,
                ..short
            },
        ),
    ];
    for (name, case) in cases {
        let data_dir = TestDataDir::new(name);
        let polisher = Arc::new(if case.polish_failed {
            crate::testing::FixtureTextPolisher::failing(BackendError::new(
                BackendErrorCode::Provider,
                "fixture polish failure",
            ))
        } else {
            crate::testing::FixtureTextPolisher::successful("polished text")
        });
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(crate::testing::FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                vec![(25, 0.5)],
            )),
            Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
                case.raw, 25,
            )),
            polisher.clone(),
        );
        let mut backend =
            backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine));
        if case.insert_failed {
            backend.deps.text_inserter = Arc::new(crate::testing::FixtureTextInserter::failing(
                BackendError::new(BackendErrorCode::Platform, "fixture insert failure"),
            ));
        }
        backend
            .set_credential(
                CredentialKey::new(
                    crate::credentials::CredentialNamespace::Llm,
                    Some("ark".to_string()),
                    crate::credentials::LLM_MODEL_ACCOUNT,
                )
                .unwrap(),
                SecretValue::new("fixture-model"),
            )
            .await
            .unwrap();
        let mut preferences = backend.get_preferences();
        preferences.polish_skip_max_chars = case.threshold;
        preferences.streaming_insert = false;
        preferences.translation_target_language = "English".to_string();
        preferences.working_languages = vec!["简体中文".to_string(), "English".to_string()];
        backend.set_preferences(preferences).unwrap();
        if let Some((from, to)) = case.correction {
            backend
                .add_correction_rule(from.to_string(), to.to_string())
                .unwrap();
        }
        backend.start().await.unwrap();
        backend
            .activate_style_pack(crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID)
            .unwrap();
        backend
            .start_dictation_with_options(DictationStartOptions {
                translation_requested: case.translation,
                ..Default::default()
            })
            .await
            .unwrap();
        let result = backend.stop_dictation().await;
        assert_eq!(result.is_err(), case.insert_failed, "{name}");
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1, "{name}");
        let entry = &history[0];
        assert_eq!(
            polisher.inputs().len(),
            if case.uses_polisher { 1 } else { 0 },
            "{name}"
        );
        assert_eq!(
            entry.llm_provider.as_deref(),
            case.uses_polisher.then_some("ark"),
            "{name}"
        );
        assert_eq!(
            entry.llm_model.as_deref(),
            case.uses_polisher.then_some("fixture-model"),
            "{name}"
        );
        assert_eq!(entry.polish_ms.is_some(), case.uses_polisher, "{name}");
        assert_eq!(entry.mode, crate::types::PolishMode::Light, "{name}");
        assert_eq!(entry.translation_active, case.translation, "{name}");
        let expected_error = if case.insert_failed {
            Some("insertFailed")
        } else if case.polish_failed {
            Some("polishFailed")
        } else {
            None
        };
        assert_eq!(entry.error_code.as_deref(), expected_error, "{name}");
        if !case.uses_polisher {
            assert_eq!(
                entry.final_text,
                case.correction.map_or(case.raw, |(_, to)| to),
                "{name}"
            );
        }
    }
}

#[tokio::test]
async fn empty_transcript_persists_a_failed_history_entry_without_activity() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-empty-transcript-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let polisher = Arc::new(crate::testing::FixtureTextPolisher::failing(
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            "polish input must not be empty",
        ),
    ));
    let engine = crate::dictation_engine::PipelineDictationEngine::new(
        Arc::new(crate::testing::FixtureAudioRecorder::new(
            vec![[1u8, 0, 2, 0].repeat(800)],
            vec![(40, 0.25)],
        )),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "   ", 40,
        )),
        polisher.clone(),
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
            credential_store: llm_configured_credentials(),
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
    let mut prefs = backend.get_preferences();
    prefs.polish_skip_max_chars = 0;
    backend.set_preferences(prefs).unwrap();
    backend.start().await.unwrap();
    backend
        .activate_style_pack(crate::style_packs::BUILTIN_STYLE_PACK_STRUCTURED_ID)
        .unwrap();

    let session_id = backend.start_dictation().await.unwrap();
    let error = backend
        .stop_dictation()
        .await
        .expect_err("empty transcript must fail");

    assert_eq!(error.code, BackendErrorCode::Provider);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, session_id.to_string());
    assert_eq!(history[0].error_code.as_deref(), Some("emptyTranscript"));
    assert_eq!(
        history[0].insert_status,
        crate::types::HistoryInsertStatus::Failed
    );
    assert!(backend.list_activity().unwrap().is_empty());
    assert!(polisher.inputs().is_empty());
    assert!(history[0].llm_provider.is_none());
    assert!(history[0].polish_ms.is_none());

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn asr_finish_failure_persists_history_and_releases_the_session() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-asr-failure-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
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
            dictation_engine: Arc::new(crate::testing::FixtureDictationEngine::failing(
                BackendError::new(
                    BackendErrorCode::Provider,
                    "fixture ASR timeout after release",
                ),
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
    backend.start().await.unwrap();
    assert!(!backend.main_dictation_trace_enabled());
    backend.enable_main_dictation_trace();

    let session_id = backend.start_dictation().await.unwrap();
    backend
        .engine_progress_sink()
        .publish(
            session_id,
            EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                text: "draft before provider failure".into(),
                offset: 0,
                is_final: false,
            }),
        )
        .unwrap();
    let error = backend.stop_dictation().await.expect_err("ASR must fail");

    assert_eq!(error.code, BackendErrorCode::Provider);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, session_id.to_string());
    assert_eq!(history[0].error_code.as_deref(), Some("transcribeFailed"));
    assert_eq!(history[0].raw_transcript, "draft before provider failure");
    assert!(history[0].final_text.is_empty());
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    let successor = backend.start_dictation().await.unwrap();
    assert_ne!(session_id, successor);
    assert_eq!(
        backend.main_dictation_trace.previous(successor),
        Some(Some(session_id)),
    );
    let late = backend.engine_progress_sink().publish(
        session_id,
        EngineProgress::TranscriptDelta(crate::TranscriptDelta {
            text: "late prior delta".into(),
            offset: 0,
            is_final: false,
        }),
    );
    assert!(late.is_err());
    backend
        .engine_progress_sink()
        .publish(
            successor,
            EngineProgress::TranscriptDelta(crate::TranscriptDelta {
                text: "discard this on explicit cancel".into(),
                offset: 0,
                is_final: false,
            }),
        )
        .unwrap();
    backend.cancel_dictation(Some(successor)).await.unwrap();
    let preserved = backend.list_history().unwrap();
    assert_eq!(preserved.len(), 1);
    assert_eq!(preserved[0].id, session_id.to_string());
    assert_eq!(preserved[0].raw_transcript, "draft before provider failure");

    // Five is the smallest supported cap for ordinary dictation history.
    let mut preferences = backend.get_preferences();
    preferences.history_max_entries = Some(5);
    backend.set_preferences(preferences).unwrap();
    for _ in 0..4 {
        let mut fixture_row = preserved[0].clone();
        fixture_row.id = SessionId::new().to_string();
        backend.append_history(fixture_row, 0, Some(5)).unwrap();
    }
    let last = backend.start_dictation().await.unwrap();
    backend
        .stop_dictation()
        .await
        .expect_err("fixture times out after release");
    let retained = backend.list_history().unwrap();
    assert_eq!(retained.len(), 5);
    assert_eq!(retained[0].id, last.to_string());
    assert!(!retained.iter().any(|row| row.id == session_id.to_string()));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn engine_start_failure_persists_history_and_releases_the_session() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-start-failure-history-{}",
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
            dictation_engine: Arc::new(StartFailingEngine),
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

    let error = backend
        .start_dictation()
        .await
        .expect_err("engine start must fail");

    assert_eq!(error.code, BackendErrorCode::Platform);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].error_code.as_deref(), Some("transcribeFailed"));
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    let actions = inserter.actions();
    assert_eq!(actions.len(), 2);
    let prepared_session = match &actions[0] {
        crate::testing::FixtureInsertionAction::Prepare(session_id) => *session_id,
        action => panic!("unexpected first insertion action: {action:?}"),
    };
    assert_eq!(
        actions[1],
        crate::testing::FixtureInsertionAction::Cancel(prepared_session)
    );
    assert!(backend.start_dictation().await.is_err());
    assert_eq!(backend.list_history().unwrap().len(), 2);

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn slow_history_write_allows_snapshot_and_cancel_during_draft_and_long_final() {
    use std::time::Duration;
    for long_final in [false, true] {
        let (backend, _) = backend();
        let backend = Arc::new(backend);
        backend.start().await.unwrap();
        let mut events = backend.subscribe();
        let options = DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            insert_text: false,
            ..Default::default()
        };
        let work;
        let (entered, release);
        if long_final {
            let id = backend.start_dictation_with_options(options).await.unwrap();
            let progress = backend.engine_progress_sink();
            progress
                .publish(
                    id,
                    EngineProgress::RecordingLevel {
                        elapsed_ms: crate::long_recording::THRESHOLD_MS + 1,
                        level: 0.15,
                    },
                )
                .unwrap();
            (entered, release) = backend.history.pause_next_recording_write();
            work = tokio::task::spawn_blocking(move || {
                progress.publish(
                    id,
                    EngineProgress::TranscriptDelta(crate::types::TranscriptDelta {
                        text: "recoverable".into(),
                        offset: 0,
                        is_final: true,
                    }),
                )
            });
        } else {
            (entered, release) = backend.history.pause_next_recording_write();
            let b = Arc::clone(&backend);
            work =
                tokio::spawn(
                    async move { b.start_dictation_with_options(options).await.map(|_| ()) },
                );
        }
        tokio::time::timeout(Duration::from_secs(2), entered)
            .await
            .unwrap()
            .unwrap();
        let b = Arc::clone(&backend);
        let id = tokio::time::timeout(
            Duration::from_secs(1),
            tokio::task::spawn_blocking(move || b.snapshot().dictation.session_id.unwrap()),
        )
        .await
        .expect("snapshot blocked by disk")
        .unwrap();
        let b = Arc::clone(&backend);
        let cancel = tokio::spawn(async move { b.cancel_dictation(Some(id)).await });
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let event = events.recv().await.unwrap();
                if event.session_id == Some(id) && matches!(event.kind,
                    BackendEventKind::DictationStateChanged(ref s) if s.phase == DictationPhase::Cancelled) { break; }
            }
        }).await.expect("cancel not accepted while disk blocked");
        release.send(()).unwrap();
        cancel.await.unwrap().unwrap();
        let result = work.await.unwrap();
        if long_final {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, BackendErrorCode::Cancelled);
        }
        let row = backend
            .history
            .read_entry(&id.to_string())
            .unwrap()
            .unwrap();
        assert_eq!(row.error_code.as_deref(), Some("cancelled"));
        if long_final {
            assert_eq!(row.raw_transcript, "recoverable");
        }
    }
}

#[tokio::test]
async fn shutdown_while_recording_settles_provisional_history() {
    let data_dir = TestDataDir::new("shutdown-while-recording-settles-draft");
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
            task_spawner: Arc::new(TokioTaskSpawner),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    backend.start().await.unwrap();

    let _undecided = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::Undecided,
            insert_text: false,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    assert_eq!(
        backend.list_history().unwrap()[0].error_code.as_deref(),
        Some("recording")
    );
    backend.shutdown().await.unwrap();
    assert!(
        backend.list_history().unwrap().is_empty(),
        "shutdown must drop undecided recording drafts"
    );

    backend.start().await.unwrap();
    let _quick_note = backend
        .start_dictation_with_options(DictationStartOptions {
            output_target: DictationOutputTarget::QuickNote,
            insert_text: false,
            ..DictationStartOptions::default()
        })
        .await
        .unwrap();
    let history_before = backend.list_history().unwrap();
    assert_eq!(history_before.len(), 1);
    assert_eq!(history_before[0].error_code.as_deref(), Some("recording"));
    let quick_note_id = history_before[0].id.clone();
    backend.shutdown().await.unwrap();
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, quick_note_id);
    assert_eq!(history[0].error_code.as_deref(), Some("cancelled"));
    assert_eq!(history[0].source, HistorySource::QuickNote);
}

#[tokio::test]
async fn quick_note_cancel_during_startup_preserves_cancelled_history() {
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
    let data_dir = TestDataDir::new("quick-note-cancel-startup-preserve");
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
        output_target: DictationOutputTarget::QuickNote,
        insert_text: false,
        ..DictationStartOptions::default()
    }));
    let wait_entered = entered.notified();
    tokio::pin!(wait_entered);
    tokio::select! {
        biased;
        _ = &mut wait_entered => {},
        _ = &mut starting => panic!("start settled before delayed engine entered"),
    }
    let session_id = backend
        .snapshot()
        .dictation
        .session_id
        .expect("active session");
    assert_eq!(
        backend.list_history().unwrap()[0].error_code.as_deref(),
        Some("recording")
    );

    let cancel = backend.cancel_dictation(Some(session_id));
    release.add_permits(1);
    let (start_result, cancel_result) = tokio::join!(starting, cancel);
    assert_eq!(start_result.unwrap_err().code, BackendErrorCode::Cancelled);
    cancel_result.unwrap();

    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, session_id.to_string());
    assert_eq!(history[0].error_code.as_deref(), Some("cancelled"));
    assert_eq!(history[0].source, HistorySource::QuickNote);
    assert_eq!(history[0].has_audio_recording, Some(true));
}

#[test]
fn history_feedback_rewrite_punctuation_cancel_permissions_and_source_revision() {
    let (backend, _) = backend();
    let entry = history_learning_fixture(&backend, "请使用 codx 完成这个任务");
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let rewrite = backend
        .submit_history_learning(
            &source.feedback_id,
            "明天再去公园讨论完全不同的话题".into(),
            true,
            true,
        )
        .unwrap();
    assert!(rewrite.candidates.is_empty());
    assert!(!rewrite.expression_recorded);
    backend.cancel_history_learning(&source.feedback_id);
    assert!(backend
        .submit_history_learning(&source.feedback_id, entry.final_text.clone(), true, false)
        .is_err());
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let mut changed = entry.clone();
    changed.final_text = "changed".into();
    backend.update_history_entry(changed).unwrap();
    backend.update_history_entry(entry.clone()).unwrap();
    assert!(backend
        .submit_history_learning(
            &source.feedback_id,
            "请使用 codex 完成这个任务".into(),
            true,
            false
        )
        .is_err());
    let source = backend.begin_history_learning(&entry.id).unwrap();
    let result = backend
        .submit_history_learning(
            &source.feedback_id,
            "请使用 codex 完成这个任务".into(),
            true,
            false,
        )
        .unwrap();
    let mut prefs = backend.get_preferences();
    prefs.vocabulary_learning_enabled = false;
    backend
        .update_settings(
            prefs.clone(),
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert_eq!(
        backend
            .accept_history_learning(&source.feedback_id, &result.candidates[0].id)
            .err()
            .unwrap()
            .message,
        "learningPermissionOff"
    );
    prefs.vocabulary_learning_enabled = true;
    backend
        .update_settings(
            prefs,
            crate::SettingsUpdateOptions::STRICT,
            &crate::NoopSettingsRuntime,
        )
        .unwrap();
    assert!(backend
        .accept_history_learning(&source.feedback_id, &result.candidates[0].id)
        .is_err());
    let punctuation =
        history_learning_fixture(&backend, "这是一个足够长的句子，里面还有另一个，分隔符");
    let source = backend.begin_history_learning(&punctuation.id).unwrap();
    let result = backend
        .submit_history_learning(
            &source.feedback_id,
            "这是一个足够长的句子。里面还有另一个。分隔符".into(),
            true,
            true,
        )
        .unwrap();
    assert!(result.candidates.is_empty());
    assert!(backend.asr_vocabulary_phrases().is_empty());
}

#[test]
fn history_feedback_rejects_translation_selection_unknown_candidates_and_expiry() {
    let (backend, _) = backend();
    let mut entry = history_learning_fixture(&backend, "请使用 codx 完成这个任务");
    for source_kind in [
        HistorySource::Qa,
        HistorySource::SelectionPolish,
        HistorySource::VoiceEdit,
    ] {
        entry.source = source_kind;
        backend.update_history_entry(entry.clone()).unwrap();
        assert_eq!(
            backend
                .begin_history_learning(&entry.id)
                .err()
                .unwrap()
                .message,
            "learningNotEligible"
        );
    }
    entry.source = HistorySource::Voice;
    entry.translation_active = true;
    backend.update_history_entry(entry.clone()).unwrap();
    assert!(backend.begin_history_learning(&entry.id).is_err());
    entry.translation_active = false;
    backend.update_history_entry(entry.clone()).unwrap();
    let source = backend.begin_history_learning(&entry.id).unwrap();
    assert!(backend
        .accept_history_learning(&source.feedback_id, "invented")
        .is_err());
    backend
        .history_learning
        .lock()
        .unwrap()
        .tokens
        .get_mut(&source.feedback_id)
        .unwrap()
        .source
        .expires_at_ms = 0;
    assert!(backend
        .submit_history_learning(
            &source.feedback_id,
            "请使用 codex 完成这个任务".into(),
            true,
            false
        )
        .is_err());
}

#[tokio::test]
async fn multimodal_history_attributes_success_to_the_frozen_omni_provider() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-omni-success-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let engine = crate::dictation_engine::PipelineDictationEngine::new(
        Arc::new(crate::testing::FixtureAudioRecorder::new(
            vec![[1u8, 0, 2, 0].repeat(800)],
            vec![(40, 0.25)],
        )),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "omni raw", 40,
        )),
        Arc::new(crate::testing::FixtureTextPolisher::successful(
            "omni final",
        )),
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
    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    backend.set_preferences(preferences).unwrap();
    backend
        .set_active_provider(ProviderSlot::Omni, "omni-channel".to_string())
        .await
        .unwrap();
    backend
        .set_credential(
            CredentialKey::new(
                crate::credentials::CredentialNamespace::Omni,
                None,
                "omni.model",
            )
            .unwrap(),
            SecretValue::new("omni-model"),
        )
        .await
        .unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    let history = backend.list_history().unwrap();
    let entry = &history[0];
    assert_eq!(entry.pipeline_mode.as_deref(), Some("multimodal"));
    assert_eq!(entry.asr_provider, None);
    assert_eq!(entry.asr_model, None);
    assert_eq!(entry.asr_ms, None);
    assert_eq!(entry.llm_provider.as_deref(), Some("omni-channel"));
    assert_eq!(entry.llm_model.as_deref(), Some("omni-model"));
    assert!(entry.polish_ms.is_some());

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn multimodal_history_attributes_failure_to_the_frozen_omni_provider() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-omni-failure-history-{}",
        uuid::Uuid::new_v4().simple()
    ));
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
            dictation_engine: Arc::new(PolishMetadataFailingEngine),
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
    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    backend.set_preferences(preferences).unwrap();
    backend
        .set_active_provider(ProviderSlot::Omni, "omni-failure-channel".to_string())
        .await
        .unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap_err();

    let history = backend.list_history().unwrap();
    let entry = &history[0];
    assert_eq!(entry.pipeline_mode.as_deref(), Some("multimodal"));
    assert_eq!(entry.asr_provider, None);
    assert_eq!(entry.asr_model, None);
    assert_eq!(entry.asr_ms, None);
    assert_eq!(entry.llm_provider.as_deref(), Some("omni-failure-channel"));
    assert_eq!(entry.polish_ms, Some(600));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[test]
fn failed_archive_reports_session_even_when_activity_succeeds() {
    let (backend, _) = backend();
    let id = SessionId::new();
    let mut row = history_session(&id.to_string());
    backend.append_history(row.clone(), 0, None).unwrap();
    crate::store::debug_set_row_payload(backend.data_dir(), "history_session", &row.id, "{");
    let revision = backend.history_revision();
    let mut events = backend.subscribe();
    row.final_text = "private input".repeat(1024);
    assert!(!backend.input_history.complete(row, &backend.get_preferences()));
    assert_eq!(backend.history_revision(), revision);
    assert_eq!(backend.list_activity().unwrap()[0].count, 1);
    let event = events.try_recv().unwrap();
    assert_eq!(event.session_id, Some(id));
    assert!(matches!(
        event.kind,
        BackendEventKind::Notification(payload)
            if payload.level == crate::types::NotificationLevel::Warning
                && !payload.message.contains("private input")
    ));
}

#[test]
fn terminal_write_replaces_draft_once_and_preserves_recent_recording() {
    let (backend, _) = backend();
    let mut row = history_session(&SessionId::new().to_string());
    let mut draft = row.clone();
    draft.error_code = Some("recording".into());
    draft.has_audio_recording = Some(true);
    draft.raw_transcript.clear();
    draft.final_text.clear();
    backend.append_history(draft, 0, None).unwrap();
    row.raw_transcript = "long original".repeat(1024);
    row.has_audio_recording = None;
    let prefs = backend.get_preferences();
    assert!(backend.input_history.complete(row.clone(), &prefs));
    backend.input_history.write_session(row.clone(), &prefs).unwrap();
    let recent = backend.recent_history_within_minutes(5).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, row.id);
    assert_eq!(recent[0].raw_transcript, row.raw_transcript);
    assert_eq!(recent[0].has_audio_recording, Some(true));
    assert_eq!(backend.list_activity().unwrap()[0].count, 1);
}

#[test]
fn retention_pruned_terminal_row_is_not_reported_as_saved() {
    let (backend, _) = backend();
    let mut expired = history_session("expired");
    expired.created_at = "2000-01-01T00:00:00Z".into();
    let mut prefs = backend.get_preferences();
    prefs.history_retention_days = 1;
    assert!(!backend.input_history.archive(expired, &prefs));
    assert!(backend.read_history_entry("expired").unwrap().is_none());
}

#[tokio::test]
async fn recovery_survives_failed_history_mutations_and_records_arriving_during_clear() {
    let (backend, _) = backend();
    let backend = Arc::new(backend);
    let id = SessionId::new();
    let new = SessionId::new();
    let keep = |id| {
        assert!(backend
            .input_history
            .recovery
            .keep(id, "raw".into(), "edited".into()))
    };
    keep(id);
    backend.delete_history(&id.to_string()).unwrap();
    assert!(backend.has_unsaved_dictation(id));
    backend
        .append_history(history_session(&id.to_string()), 0, None)
        .unwrap();
    let path = backend.data_dir().join("history.json");
    for single in [true, false] {
        crate::store::fail_next_store_write(&path, false);
        let result = if single {
            backend.delete_history(&id.to_string())
        } else {
            backend.clear_history()
        };
        assert_eq!(result.unwrap_err().code, BackendErrorCode::Persistence);
        assert_eq!(
            backend.unsaved_dictation_text(id, false).as_deref(),
            Some("edited")
        );
    }
    let (entered, resume) = backend.history.pause_next_recording_write();
    let clearing = Arc::clone(&backend);
    let task = tokio::task::spawn_blocking(move || clearing.clear_history());
    entered.await.unwrap();
    assert!(backend.has_unsaved_dictation(id));
    keep(new);
    resume.send(()).unwrap();
    task.await.unwrap().unwrap();
    assert!(!backend.has_unsaved_dictation(id));
    assert!(backend.has_unsaved_dictation(new));
    backend
        .append_history(history_session(&new.to_string()), 0, None)
        .unwrap();
    backend.delete_history(&new.to_string()).unwrap();
    assert!(!backend.has_unsaved_dictation(new));
}

#[tokio::test]
async fn failed_recording_cleanup_retries_only_committed_deletions_on_restart() {
    let dir = TestDataDir::new("retry-wav");
    let open = || backend_with_dictation_engine(dir.path().to_owned(), Arc::new(FakeEngine));
    let backend = open();
    let id = SessionId::new().to_string();
    let path = dir.path().join("recordings").join(format!("{id}.raw.wav"));
    crate::fs_ops::create_dir_all(&path).unwrap();
    backend
        .append_history(history_session(&id), 0, None)
        .unwrap();
    crate::store::fail_next_store_write(&dir.path().join("history.json"), false);
    assert!(crate::recording_retention::delete_history_with_recordings(&backend, None).is_err());
    assert!(backend
        .history
        .pending_recording_cleanup()
        .unwrap()
        .is_empty());
    crate::recording_retention::delete_history_with_recordings(&backend, None).unwrap();
    assert_eq!(backend.history.pending_recording_cleanup().unwrap(), [id]);
    drop(backend);
    crate::fs_ops::remove_dir_all(&path).unwrap();
    crate::fs_ops::write(&path, "retry").unwrap();
    let restarted = open();
    restarted.start().await.unwrap();
    assert!(!path.exists());
    assert!(restarted
        .history
        .pending_recording_cleanup()
        .unwrap()
        .is_empty());
    restarted.shutdown().await.unwrap();
}
