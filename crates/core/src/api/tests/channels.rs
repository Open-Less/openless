use super::*;

#[tokio::test]
async fn credentials_facade_keeps_secrets_out_of_snapshots_and_publishes_status() {
    let credential_store = Arc::new(crate::credentials::InMemoryCredentialStore::default());
    credential_store.set_status(CredentialsStatus {
        active_asr_provider: "fixture-asr".to_string(),
        active_llm_provider: "fixture-llm".to_string(),
        asr_configured: true,
        ..CredentialsStatus::default()
    });
    let dir = TestDataDir::new("credentials");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: credential_store.clone(),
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
    let startup = backend.start().await.unwrap();
    assert_eq!(
        startup.backend.credentials.active_asr_provider,
        "fixture-asr"
    );
    assert!(startup.backend.credentials.asr_configured);
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::BackendStarted
    ));

    let key = crate::credentials::CredentialKey::new(
        crate::credentials::CredentialNamespace::Asr,
        Some("fixture-asr".to_string()),
        "api_key",
    )
    .unwrap();
    backend
        .set_credential(
            key.clone(),
            crate::credentials::SecretValue::new("not-in-the-snapshot"),
        )
        .await
        .unwrap();
    assert_eq!(
        backend
            .read_credential(key)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "not-in-the-snapshot"
    );
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::CredentialsChanged(_)
    ));
    let snapshot_json = serde_json::to_string(&backend.snapshot()).unwrap();
    assert!(!snapshot_json.contains("not-in-the-snapshot"));
    assert!(!snapshot_json.contains("api_key"));
}

#[tokio::test]
async fn provider_channel_facade_owns_mutations_and_active_selection() {
    let credential_store = Arc::new(crate::credentials::InMemoryCredentialStore::default());
    let dir = TestDataDir::new("provider-channels");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store,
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

    let id = backend
        .create_channel(
            crate::credentials::ChannelKind::Asr,
            "openai-compatible".to_string(),
            "Primary".to_string(),
        )
        .await
        .unwrap();
    backend
        .rename_channel(
            crate::credentials::ChannelKind::Asr,
            id.clone(),
            "Renamed".to_string(),
        )
        .await
        .unwrap();
    backend
        .set_active_provider(crate::credentials::ProviderSlot::Asr, id.clone())
        .await
        .unwrap();

    let channels = backend
        .list_channels(crate::credentials::ChannelKind::Asr)
        .await
        .unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].name, "Renamed");
    assert_eq!(
        backend
            .active_provider(crate::credentials::ProviderSlot::Asr)
            .await
            .unwrap(),
        id
    );
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::CredentialsChanged(_)
    ));
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::CredentialsChanged(_)
    ));
    assert!(matches!(
        events.try_recv().unwrap().kind,
        BackendEventKind::CredentialsChanged(_)
    ));
}

#[tokio::test]
async fn invalidating_llm_tests_preserves_asr_test_results() {
    let (backend, _) = backend();
    for (kind, provider, name) in [
        (ChannelKind::Llm, "custom", "first"),
        (ChannelKind::Llm, "custom_messages", "second"),
        (ChannelKind::Asr, "openai-compatible", "asr"),
    ] {
        let id = backend
            .create_channel(kind, provider.into(), name.into())
            .await
            .unwrap();
        backend
            .record_channel_test(kind, id, true, Some(1), None)
            .await
            .unwrap();
    }

    backend
        .invalidate_channel_tests(ChannelKind::Llm)
        .await
        .unwrap();

    assert!(backend
        .list_channels(ChannelKind::Llm)
        .await
        .unwrap()
        .iter()
        .all(|channel| channel.last_test.is_none()));
    assert!(backend.list_channels(ChannelKind::Asr).await.unwrap()[0]
        .last_test
        .is_some());
}

#[tokio::test]
async fn channel_context_window_follows_reorder_and_never_expands_global_consent() {
    use crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    let (backend, _) = backend();
    let mut prefs = backend.get_preferences();
    prefs.polish_context_window_minutes = 5;
    backend.set_preferences(prefs).unwrap();
    let custom = backend
        .create_channel(ChannelKind::Llm, "custom".into(), "local".into())
        .await
        .unwrap();
    let cloud = backend
        .create_channel(ChannelKind::Llm, "openai".into(), "cloud".into())
        .await
        .unwrap();
    let key = |id: &str| {
        CredentialKey::new(
            crate::CredentialNamespace::Llm,
            Some(id.into()),
            CONTEXT_WINDOW_ACCOUNT,
        )
        .unwrap()
    };
    assert_eq!(
        backend
            .read_credential(key(&custom))
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "0"
    );
    assert!(backend
        .read_credential(key(&cloud))
        .await
        .unwrap()
        .is_none());

    let options = DictationStartOptions::default();
    let capture =
        || backend.capture_dictation_context(&options, DictationContextPurpose::Dictation);
    let local = capture().await.unwrap();
    assert_eq!(local.llm.provider_id, custom);
    assert_eq!(local.polish.context_window_minutes, 0);
    backend
        .set_credential(key(&custom), SecretValue::new("2"))
        .await
        .unwrap();
    assert_eq!(capture().await.unwrap().polish.context_window_minutes, 2);
    for bad in ["61", "-1", "+1", "1.5", "1m", "９"] {
        assert!(backend
            .set_credential(key(&custom), SecretValue::new(bad))
            .await
            .is_err());
    }
    assert_eq!(capture().await.unwrap().polish.context_window_minutes, 2);
    backend
        .reorder_channels(ChannelKind::Llm, vec![cloud.clone(), custom.clone()])
        .await
        .unwrap();
    let active = capture().await.unwrap();
    assert_eq!(active.llm.provider_id, cloud);
    assert_eq!(active.polish.context_window_minutes, 5);
    backend
        .set_credential(key(&cloud), SecretValue::new("60"))
        .await
        .unwrap();
    assert_eq!(capture().await.unwrap().polish.context_window_minutes, 5);
    let mut prefs = backend.get_preferences();
    prefs.polish_context_window_minutes = 0;
    backend.set_preferences(prefs).unwrap();
    assert_eq!(capture().await.unwrap().polish.context_window_minutes, 0);
    assert_eq!(active.polish.context_window_minutes, 5);
    backend
        .set_credential(key(&custom), SecretValue::new(" "))
        .await
        .unwrap();
    assert!(backend
        .read_credential(key(&custom))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn channel_context_window_does_not_promote_or_retain_empty_drafts() {
    let (backend, _) = backend();
    let store = &backend.deps.credential_store;
    let pending = store
        .mutate_channel(ChannelMutation::CreateDisabled {
            kind: ChannelKind::Llm,
            provider_type: "custom".into(),
            name: String::new(),
        })
        .await
        .unwrap();
    let ChannelMutationResult::Created(id) = pending else {
        panic!("missing draft")
    };
    assert!(!store.list_channels(ChannelKind::Llm).await.unwrap()[0].enabled);
    assert!(crate::provider_resolution::resolve_session_provider(
        store,
        ProviderSlot::Llm,
        "legacy"
    )
    .await
    .is_err());
    assert!(backend
        .delete_channel_if_blank(ChannelKind::Llm, id)
        .await
        .unwrap());
    for protocol in ["custom", "custom_responses", "custom_messages", "lmstudio"] {
        let id = backend
            .create_channel(ChannelKind::Llm, protocol.into(), String::new())
            .await
            .unwrap();
        let key = CredentialKey::new(
            crate::CredentialNamespace::Llm,
            Some(id.clone()),
            crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT,
        )
        .unwrap();
        assert_eq!(
            backend
                .read_credential(key.clone())
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "0"
        );
        assert!(backend
            .delete_channel_if_blank(ChannelKind::Llm, id)
            .await
            .unwrap());
        assert!(backend.read_credential(key).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn llm_protocol_mutations_reset_protocol_overrides_and_invalidate_tests() {
    use crate::credentials::{CredentialNamespace, InMemoryCredentialStore, SecretValue};
    use crate::llm_protocol::*;
    let dir = TestDataDir::new("protocol");
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_path_buf(),
            ..BackendConfig::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(FakeInserter),
            dictation_engine: Arc::new(FakeEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(InMemoryCredentialStore::default()),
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
    let id = backend
        .create_channel(ChannelKind::Llm, "custom".into(), "test".into())
        .await
        .unwrap();
    let key = |account: &str| {
        CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), account).unwrap()
    };
    backend
        .set_credential(key(REQUEST_FORMAT_ACCOUNT), SecretValue::new("messages"))
        .await
        .unwrap();
    backend
        .set_credential(key(SERVICE_TIER_ACCOUNT), SecretValue::new("fast"))
        .await
        .unwrap();
    assert_eq!(
        backend
            .read_credential(key(SERVICE_TIER_ACCOUNT))
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "fast"
    );
    backend
        .set_credential(
            key(crate::credentials::LLM_API_KEY_ACCOUNT),
            SecretValue::new("fixture-key"),
        )
        .await
        .unwrap();
    backend
        .record_channel_test(ChannelKind::Llm, id.clone(), true, Some(1), None)
        .await
        .unwrap();
    assert!(backend.list_channels(ChannelKind::Llm).await.unwrap()[0]
        .last_test
        .is_some());
    backend
        .set_credential(
            key(crate::credentials::LLM_MODEL_ACCOUNT),
            SecretValue::new("new-model"),
        )
        .await
        .unwrap();
    assert!(backend.list_channels(ChannelKind::Llm).await.unwrap()[0]
        .last_test
        .is_none());
    assert_eq!(
        backend
            .read_credential(key(REQUEST_FORMAT_ACCOUNT))
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "messages"
    );
    assert!(backend
        .set_credential(key(REQUEST_FORMAT_ACCOUNT), SecretValue::new("invalid"))
        .await
        .is_err());
    backend
        .set_channel_provider_type(ChannelKind::Llm, id.clone(), "custom_responses".into())
        .await
        .unwrap();
    assert!(backend
        .read_credential(key(REQUEST_FORMAT_ACCOUNT))
        .await
        .unwrap()
        .is_none());
    assert!(backend
        .read_credential(key(SERVICE_TIER_ACCOUNT))
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        backend
            .read_credential(key(crate::credentials::LLM_API_KEY_ACCOUNT))
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "fixture-key"
    );
    assert_eq!(
        backend
            .read_credential(key(crate::credentials::LLM_MODEL_ACCOUNT))
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "new-model"
    );
}

#[tokio::test]
async fn dictation_freezes_channel_identity_protocol_and_model_for_the_session() {
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-channel-snapshot-{}",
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
    let first_asr = backend
        .create_channel(
            ChannelKind::Asr,
            "openai-compatible".to_string(),
            "ASR first".to_string(),
        )
        .await
        .unwrap();
    let second_asr = backend
        .create_channel(
            ChannelKind::Asr,
            "openai-compatible".to_string(),
            "ASR second".to_string(),
        )
        .await
        .unwrap();
    let first_llm = backend
        .create_channel(
            ChannelKind::Llm,
            "deepseek".to_string(),
            "LLM first".to_string(),
        )
        .await
        .unwrap();
    let second_llm = backend
        .create_channel(
            ChannelKind::Llm,
            "deepseek".to_string(),
            "LLM second".to_string(),
        )
        .await
        .unwrap();
    for (namespace, provider_id, account, model) in [
        (
            crate::credentials::CredentialNamespace::Asr,
            first_asr.clone(),
            "asr.model",
            "asr-model-first",
        ),
        (
            crate::credentials::CredentialNamespace::Asr,
            second_asr.clone(),
            "asr.model",
            "asr-model-second",
        ),
        (
            crate::credentials::CredentialNamespace::Llm,
            first_llm.clone(),
            "ark.model_id",
            "llm-model-first",
        ),
        (
            crate::credentials::CredentialNamespace::Llm,
            second_llm.clone(),
            "ark.model_id",
            "llm-model-second",
        ),
    ] {
        backend
            .set_credential(
                CredentialKey::new(namespace, Some(provider_id), account).unwrap(),
                SecretValue::new(model),
            )
            .await
            .unwrap();
    }
    backend
        .set_active_provider(ProviderSlot::Asr, first_asr.clone())
        .await
        .unwrap();
    backend
        .set_active_provider(ProviderSlot::Llm, first_llm.clone())
        .await
        .unwrap();
    let mut prefs = backend.get_preferences();
    prefs
        .asr_failover_channels
        .push(crate::shared_types::BackupChannel {
            id: second_asr.clone(),
            provider_type: "openai-compatible".into(),
        });
    prefs
        .llm_failover_channels
        .push(crate::shared_types::BackupChannel {
            id: second_llm.clone(),
            provider_type: "deepseek".into(),
        });
    backend.set_preferences(prefs).unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    let captured = engine.contexts().remove(0);
    assert!(captured.can_retry_asr() && captured.can_retry_polish());
    assert_eq!(captured.failover.asr[0].provider_id, second_asr);
    assert_eq!(captured.failover.llm[0].provider_id, second_llm);
    assert_eq!(
        captured.failover.asr[0].model.as_deref(),
        Some("asr-model-second")
    );
    assert_eq!(
        captured.failover.llm[0].model.as_deref(),
        Some("llm-model-second")
    );
    backend
        .set_active_provider(ProviderSlot::Asr, second_asr)
        .await
        .unwrap();
    backend
        .set_active_provider(ProviderSlot::Llm, second_llm)
        .await
        .unwrap();
    assert!(!captured.can_retry_asr() && !captured.can_retry_polish());
    backend.stop_dictation().await.unwrap();

    let contexts = engine.contexts();
    let context = &contexts[0];
    assert_eq!(context.asr.provider_id, first_asr);
    assert_eq!(context.asr.provider_type, "openai-compatible");
    assert_eq!(context.asr.model.as_deref(), Some("asr-model-first"));
    assert_eq!(context.llm.provider_id, first_llm);
    assert_eq!(context.llm.provider_type, "deepseek");
    assert_eq!(context.llm.model.as_deref(), Some("llm-model-first"));

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn pipeline_passes_corrected_asr_text_to_the_polisher_and_preserves_original_history() {
    let data_dir = TestDataDir::new("correction-before-polish");
    let polisher = Arc::new(crate::testing::FixtureTextPolisher::successful("10例"));
    let engine = crate::PipelineDictationEngine::new(
        Arc::new(crate::testing::FixtureAudioRecorder::new(
            vec![[1u8, 0, 2, 0].repeat(800)],
            vec![],
        )),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "10粒", 10,
        )),
        polisher.clone(),
    );
    let backend = backend_with_dictation_engine(data_dir.path().to_path_buf(), Arc::new(engine));
    backend
        .add_correction_rule("{num}粒".to_string(), "{num}例".to_string())
        .unwrap();
    backend.start().await.unwrap();

    backend.start_dictation().await.unwrap();
    backend.stop_dictation().await.unwrap();

    assert_eq!(polisher.inputs(), vec!["10例"]);
    let history = backend.list_history().unwrap();
    assert_eq!(history[0].raw_transcript, "10例");
    assert_eq!(history[0].asr_transcript.as_deref(), Some("10粒"));
}

#[tokio::test]
async fn raw_marker_only_and_unchanged_polish_correct_speech_once_and_keep_material_history() {
    use crate::dictation_references::{self, ClipboardContent, Collector, PreparedMaterials, Reference, ReferenceStore};

    struct Materials(Vec<Reference>);
    impl TextInserter for Materials {
        fn dictation_references(&self, _: SessionId) -> Vec<Reference> {
            self.0.clone()
        }
        fn enrich_dictation_text(&self, _: SessionId, text: String, duration: u64) -> String {
            dictation_references::enrich(&text, &self.0, duration)
        }
        fn begin(&self, id: SessionId, context: Arc<DictationContext>)
            -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>>
        {
            FakeInserter.begin(id, context)
        }
    }

    for mode in ["raw", "marker", "unknown", "punctuation", "echo", "echo-image", "echo-missing-image"] {
        let data = TestDataDir::new("material-corrections");
        let store = ReferenceStore::open(data.path(), &data.path().join("cache")).unwrap();
        let mut collector = Collector::default();
        let has_image = mode != "echo";
        if has_image {
            collector.capture(&store, 10, ClipboardContent::Image(b"image".to_vec(), "png"), None);
        }
        let image_name = collector.references.first().map(|entry| {
            let name = entry.path.file_name().unwrap().to_str().unwrap();
            let id = name.strip_prefix(".copy1-").unwrap().strip_suffix(".png").unwrap();
            assert_eq!(uuid::Uuid::parse_str(id).unwrap().simple().to_string(), id);
            name.to_owned()
        });
        assert_eq!(image_name.is_some(), has_image, "{mode}");
        let materials = PreparedMaterials::new("hello world", collector.references.clone(), 10);
        let reply = match mode {
            "unknown" => "[OPENLESS_MATERIAL_fake_42]",
            "punctuation" => "[OPENLESS_MATERIAL_unknown]。",
            "echo" | "echo-image" => &materials.marked_text,
            "echo-missing-image" => "hello world",
            _ => materials.marked_text.split_whitespace().find(|s| s.starts_with("[OPENLESS_")).unwrap(),
        };
        let polisher = Arc::new(crate::testing::FixtureTextPolisher::successful(reply));
        let engine = crate::PipelineDictationEngine::new(
            Arc::new(crate::testing::FixtureAudioRecorder::new(vec![[1u8, 0, 2, 0].repeat(800)], vec![])),
            Arc::new(crate::testing::FixtureTranscriptionEngine::successful("hello", 10)),
            polisher.clone(),
        );
        let mut backend = backend_with_dictation_engine(data.path().to_owned(), Arc::new(engine));
        backend.deps.text_inserter = Arc::new(Materials(collector.references));
        backend.add_correction_rule("hello".into(), "hello world".into()).unwrap();
        let mut prefs = backend.get_preferences();
        prefs.polish_skip_max_chars = 0;
        prefs.dictation_references_enabled = true;
        backend.set_preferences(prefs).unwrap();
        backend.start().await.unwrap();
        backend.start_dictation().await.unwrap();
        let result = backend.stop_dictation_with_options(DictationStopOptions {
            raw_requested: Some(mode == "raw"),
            ..Default::default()
        }).await.unwrap();
        assert_eq!(polisher.inputs().len(), usize::from(mode != "raw"));
        assert_eq!(result.polish_failed, matches!(mode, "marker" | "unknown" | "punctuation"), "{mode}");
        assert_eq!(result.polished_text.matches("world").count(), 1, "{mode}");
        if let Some(name) = image_name {
            assert_eq!(result.polished_text.matches(&name).count(), 1, "{mode}");
        } else {
            assert!(!result.polished_text.contains(".copy"), "{mode}");
        }
        assert!(!result.polished_text.contains("OPENLESS_MATERIAL"));
        let history = backend.list_history().unwrap();
        assert_eq!(history[0].final_text, result.polished_text);
        assert_eq!(history[0].references.len(), usize::from(has_image));
        backend.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn unconfigured_llm_runs_as_raw_without_polish_failure() {
    // Issue #1032: with no LLM API key the default Light mode must not dispatch
    // polish (which would fail and record polishFailed); the dictation runs as Raw.
    let data_dir = std::env::temp_dir().join(format!(
        "openless-core-unconfigured-llm-history-{}",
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
            BackendError::new(BackendErrorCode::Provider, "polish must not be called"),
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

    backend.start_dictation().await.unwrap();
    let result = backend.stop_dictation().await.unwrap();

    assert_eq!(result.polished_text, "raw fallback");
    assert!(!result.polish_failed);
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].error_code.as_deref(), Some("llmNotConfigured"));
    assert_eq!(history[0].polish_ms, None);

    let _ = crate::fs_ops::remove_dir_all(data_dir);
}

#[tokio::test]
async fn style_pack_missing_llm_matches_runtime_rules() {
    let (backend, _) = backend();
    let raw = crate::style_packs::builtin_style_pack_for_mode(crate::types::PolishMode::Raw);
    let light = crate::style_packs::builtin_style_pack_for_mode(crate::types::PolishMode::Light);

    assert!(!backend.style_pack_missing_llm(&raw).await);
    assert!(backend.style_pack_missing_llm(&light).await);

    let mut prefs = backend.get_preferences();
    prefs.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    prefs.multimodal_pipeline_enabled = true;
    backend.set_preferences(prefs.clone()).unwrap();
    assert!(!backend.style_pack_missing_llm(&light).await);

    prefs.pipeline_mode = crate::shared_types::PipelineMode::Traditional;
    backend.set_preferences(prefs).unwrap();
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
    assert!(!backend.style_pack_missing_llm(&light).await);
}

#[tokio::test]
async fn raw_style_runs_through_the_real_pipeline_without_a_polishing_stage() {
    let data_dir = TestDataDir::new("raw-real-pipeline");
    let polisher = crate::testing::FixtureTextPolisher::successful("must not run");
    let recorder = Arc::new(crate::testing::FixtureAudioRecorder::new(
        vec![[1u8, 0, 2, 0].repeat(800)],
        Vec::new(),
    ));
    let engine = Arc::new(crate::PipelineDictationEngine::new(
        recorder.clone(),
        Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
            "raw words",
            80,
        )),
        Arc::new(polisher.clone()),
    ));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data_dir.path().to_path_buf(),
            ..Default::default()
        },
        BackendDependencies {
            host_actions: Arc::new(FakeHost::default()),
            text_inserter: Arc::new(crate::testing::FixtureTextInserter::with_outcome(
                InsertOutcome::Inserted,
            )),
            dictation_engine: engine,
            credential_store: Arc::new(crate::credentials::InMemoryCredentialStore::default()),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap();
    backend.activate_style_pack("builtin.raw").unwrap();
    backend.start().await.unwrap();
    // Exercise the production backend progress validator, not the loose
    // sink used by engine-only tests; Raw never enters the LLM stage.
    for _ in 0..2 {
        backend.start_dictation().await.unwrap();
        let result = backend
            .stop_dictation()
            .await
            .expect("Raw ASR must remain usable");
        assert_eq!(result.raw_text, "raw words");
        assert_eq!(result.polished_text, "raw words");
        assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    }
    assert!(polisher.inputs().is_empty(), "Raw must not call the LLM");
    assert_eq!(recorder.stop_count(), 2);
    assert!(backend
        .list_history()
        .unwrap()
        .iter()
        .all(|entry| entry.error_code.is_none()));
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn local_recognition_with_a_disabled_llm_dictates_raw_text() {
    let data_dir = TestDataDir::new("local-disabled-llm");
    let polisher = Arc::new(crate::testing::FixtureTextPolisher::successful(
        "must not run",
    ));
    let backend = backend_with_dictation_engine(
        data_dir.path().to_path_buf(),
        Arc::new(crate::PipelineDictationEngine::new(
            Arc::new(crate::testing::FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                Vec::new(),
            )),
            Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
                "raw words",
                80,
            )),
            polisher.clone(),
        )),
    );
    let llm = backend
        .create_channel(
            ChannelKind::Llm,
            "ark".to_string(),
            "Unused LLM".to_string(),
        )
        .await
        .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.active_llm_provider = llm.clone();
    preferences.active_asr_provider = "sherpa-onnx-local".to_string();
    backend.set_preferences(preferences).unwrap();
    backend
        .set_active_provider(ProviderSlot::Llm, llm.clone())
        .await
        .unwrap();
    backend
        .set_channel_enabled(ChannelKind::Llm, llm, false)
        .await
        .unwrap();
    // A polishing style: with cloud ASR this start would be refused.
    backend.activate_style_pack("builtin.light").unwrap();
    backend.start().await.unwrap();

    backend
        .start_dictation()
        .await
        .expect("local recognition dictates raw text without a polish channel");
    let result = backend.stop_dictation().await.unwrap();

    assert_eq!(result.polished_text, "raw words");
    assert!(polisher.inputs().is_empty());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn raw_dictation_remains_usable_when_the_last_llm_channel_is_disabled() {
    let data_dir = TestDataDir::new("raw-disabled-llm");
    let polisher = Arc::new(crate::testing::FixtureTextPolisher::successful(
        "must not run",
    ));
    let backend = backend_with_dictation_engine(
        data_dir.path().to_path_buf(),
        Arc::new(crate::PipelineDictationEngine::new(
            Arc::new(crate::testing::FixtureAudioRecorder::new(
                vec![[1u8, 0, 2, 0].repeat(800)],
                Vec::new(),
            )),
            Arc::new(crate::testing::FixtureTranscriptionEngine::successful(
                "raw words",
                80,
            )),
            polisher.clone(),
        )),
    );
    let llm = backend
        .create_channel(
            ChannelKind::Llm,
            "ark".to_string(),
            "Unused LLM".to_string(),
        )
        .await
        .unwrap();
    let mut preferences = backend.get_preferences();
    preferences.active_llm_provider = llm.clone();
    // Cloud ASR: with local recognition a disabled LLM means raw output
    // instead (local_recognition_with_a_disabled_llm_dictates_raw_text).
    preferences.active_asr_provider = "volcengine".to_string();
    preferences.working_languages = vec!["简体中文".to_string()];
    preferences.translation_target_language = "English".to_string();
    backend.set_preferences(preferences).unwrap();
    backend
        .set_active_provider(ProviderSlot::Llm, llm.clone())
        .await
        .unwrap();
    backend
        .set_channel_enabled(ChannelKind::Llm, llm.clone(), false)
        .await
        .unwrap();
    backend.activate_style_pack("builtin.raw").unwrap();
    backend.start().await.unwrap();

    backend
        .start_dictation()
        .await
        .expect("Raw does not require an enabled LLM channel");
    let result = backend.stop_dictation().await.unwrap();
    assert_eq!(result.polished_text, "raw words");

    // A late translation gesture may use only the start-time channel
    // snapshot, not the channel the user enables during this recording.
    backend.start_dictation().await.unwrap();
    backend
        .set_channel_enabled(ChannelKind::Llm, llm.clone(), true)
        .await
        .unwrap();
    let error = backend
        .stop_dictation_with_options(DictationStopOptions {
            translation_requested: Some(true),
            ..DictationStopOptions::default()
        })
        .await
        .expect_err("translation must retain the unavailable LLM snapshot");
    assert_eq!(error.code, BackendErrorCode::InvalidState);
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);

    // Unlike Raw, a normal polish route still rejects a disabled LLM.
    backend
        .set_channel_enabled(ChannelKind::Llm, llm, false)
        .await
        .unwrap();
    backend.activate_style_pack("builtin.light").unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(polisher.inputs().is_empty());
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn omni_dictation_ignores_disabled_traditional_channels() {
    let data_dir = TestDataDir::new("omni-disabled-traditional-channels");
    let backend = backend_with_dictation_engine(
        data_dir.path().to_path_buf(),
        Arc::new(crate::testing::FixtureDictationEngine::successful(
            "omni raw",
            "omni final",
        )),
    );
    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = true;
    preferences.pipeline_mode = crate::shared_types::PipelineMode::Multimodal;
    for (kind, slot, provider_type) in [
        (ChannelKind::Asr, ProviderSlot::Asr, "volcengine"),
        (ChannelKind::Llm, ProviderSlot::Llm, "ark"),
    ] {
        let id = backend
            .create_channel(kind, provider_type.to_string(), "Unused".to_string())
            .await
            .unwrap();
        match slot {
            ProviderSlot::Asr => preferences.active_asr_provider = id.clone(),
            ProviderSlot::Llm => preferences.active_llm_provider = id.clone(),
            ProviderSlot::Omni => unreachable!(),
        }
        backend.set_active_provider(slot, id.clone()).await.unwrap();
        backend.set_channel_enabled(kind, id, false).await.unwrap();
    }
    backend.set_preferences(preferences).unwrap();
    backend.start().await.unwrap();

    backend
        .start_dictation()
        .await
        .expect("Omni does not require traditional ASR or LLM channels");
    let result = backend.stop_dictation().await.unwrap();
    assert_eq!(result.polished_text, "omni final");

    let mut preferences = backend.get_preferences();
    preferences.multimodal_pipeline_enabled = false;
    backend.set_preferences(preferences).unwrap();
    assert_eq!(
        backend.start_dictation().await.unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        backend
            .capture_host_dictation_context(DictationStartOptions::default())
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    let llm = backend
        .list_channels(ChannelKind::Llm)
        .await
        .unwrap()
        .remove(0)
        .id;
    backend
        .set_channel_enabled(ChannelKind::Llm, llm.clone(), true)
        .await
        .unwrap();
    backend
        .set_active_provider(ProviderSlot::Llm, llm)
        .await
        .unwrap();
    let qa_text = backend
        .capture_host_dictation_context(DictationStartOptions::default())
        .await
        .expect("text QA needs its LLM but not the disabled ASR channel");
    assert_eq!(qa_text.llm.provider_type, "ark");
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn draft_switch_applies_privacy_before_discard_and_respects_external_edits() {
    let (backend, _) = backend();
    let id = backend
        .create_channel(ChannelKind::Llm, "ark".into(), "My draft".into())
        .await
        .unwrap();
    let key = CredentialKey::new(
        crate::CredentialNamespace::Llm,
        Some(id.clone()),
        crate::llm_protocol::CONTEXT_WINDOW_ACCOUNT,
    )
    .unwrap();
    let saved = || backend.read_credential(key.clone());
    let mut applied = None;
    backend
        .switch_llm_draft_provider(&id, "custom", &mut applied)
        .await
        .unwrap();
    assert_eq!(applied, Some(0));
    assert!(!backend
        .delete_channel_if_blank(ChannelKind::Llm, id.clone())
        .await
        .unwrap());
    assert_eq!(saved().await.unwrap().unwrap().expose_secret(), "0");
    backend
        .switch_llm_draft_provider(&id, "ark", &mut applied)
        .await
        .unwrap();
    assert_eq!(applied, None);
    assert!(saved().await.unwrap().is_none());
    backend
        .switch_llm_draft_provider(&id, "lmstudio", &mut applied)
        .await
        .unwrap();
    assert!(backend
        .switch_llm_draft_provider(&id, " ", &mut applied)
        .await
        .is_err());
    assert_eq!(saved().await.unwrap().unwrap().expose_secret(), "0");
    backend
        .set_credential(key.clone(), SecretValue::new("15"))
        .await
        .unwrap();
    backend
        .switch_llm_draft_provider(&id, "ark", &mut applied)
        .await
        .unwrap();
    assert_eq!(saved().await.unwrap().unwrap().expose_secret(), "15");
    backend
        .switch_llm_draft_provider(&id, "custom_messages", &mut applied)
        .await
        .unwrap();
    assert_eq!(saved().await.unwrap().unwrap().expose_secret(), "15");
}

#[tokio::test]
async fn standalone_android_switches_a_disabled_cloud_channel_to_installed_sherpa() {
    let dir = TestDataDir::new("android-sherpa-fallback");
    let profile = HostProfiles::android(true).with_capabilities(crate::PlatformCapabilities {
        platform: "android".into(),
        supports_in_app_dictation: true,
        ..Default::default()
    });
    let config = crate::ModelStoreConfig::new(dir.path().join("models")).unwrap();
    let store = Arc::new(crate::ModelStore::new(config).unwrap());
    let model =
        crate::LocalAsrTarget::parse(crate::LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh")
            .unwrap();
    let files = store.model_dir(&model).unwrap();
    crate::fs_ops::create_dir_all(&files).unwrap();
    for name in [crate::MODEL_READY_SENTINEL, "model.int8.onnx", "tokens.txt"] {
        crate::fs_ops::write(files.join(name), b"fixture").unwrap();
    }
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = Arc::new(crate::InMemoryCredentialStore::default());
    deps.services.configure_model_store(store);
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().into(),
            ..BackendConfig::for_profile(profile)
        },
        deps,
    )
    .unwrap();
    assert!(!backend.platform_capabilities().supports_local_asr);
    let channel = backend
        .create_channel(ChannelKind::Asr, "whisper".into(), "Cloud".into())
        .await
        .unwrap();
    backend
        .set_active_provider(ProviderSlot::Asr, channel.clone())
        .await
        .unwrap();
    backend
        .set_channel_enabled(ChannelKind::Asr, channel, false)
        .await
        .unwrap();
    let mut prefs = backend.get_preferences();
    prefs.sherpa_onnx_model = model.model_id().into();
    let asr = backend
        .resolve_dictation_asr_provider(&prefs)
        .await
        .unwrap();
    assert_eq!(asr.provider_type, "sherpa-onnx-local");
}

#[tokio::test]
async fn queued_channel_delete_preserves_renamed_channel_and_credentials() {
    let (backend, _) = backend();
    let kind = ChannelKind::Asr;
    let id = backend
        .create_channel(kind, "custom".into(), "first".into())
        .await
        .unwrap();
    let target = backend.list_channels(kind).await.unwrap().remove(0);
    let key =
        CredentialKey::new(crate::CredentialNamespace::Asr, Some(id.clone()), "api_key").unwrap();
    let store = &backend.deps.credential_store;
    store
        .write(key.clone(), crate::SecretValue::new("fixture"))
        .await
        .unwrap();

    // Pause after confirmation but before the store commits, then simulate a sync edit.
    let gate = backend.local_asr_channel_gate.lock().await;
    let mut delete = std::pin::pin!(backend.delete_matching_channel(kind, target));
    assert!(futures_util::poll!(&mut delete).is_pending());
    store
        .mutate_channel(ChannelMutation::Rename {
            kind,
            id,
            name: "second".into(),
        })
        .await
        .unwrap();
    drop(gate);

    assert_eq!(delete.await.unwrap_err().code, BackendErrorCode::Busy);
    let current = backend.list_channels(kind).await.unwrap().remove(0);
    assert_eq!(current.name, "second");
    assert!(store.read(key.clone()).await.unwrap().is_some());

    backend
        .delete_matching_channel(kind, current)
        .await
        .unwrap();
    assert!(store.read(key).await.unwrap().is_none());
}

#[tokio::test]
async fn queued_channel_check_cannot_write_to_a_rebound_provider() {
    let (backend, _) = backend();
    let kind = ChannelKind::Asr;
    let id = backend
        .create_channel(kind, "custom".into(), "one".into())
        .await
        .unwrap();
    let target = backend.list_channels(kind).await.unwrap().remove(0);
    let gate = backend.local_asr_channel_gate.lock().await;
    let mut check = std::pin::pin!(backend.check_channel(kind, target, false));
    assert!(futures_util::poll!(&mut check).is_pending());
    backend
        .deps
        .credential_store
        .mutate_channel(ChannelMutation::SetProviderType {
            kind,
            id,
            provider_type: "openai-compatible".into(),
        })
        .await
        .unwrap();
    drop(gate);

    assert!(matches!(
        check.await.unwrap(),
        crate::provider_settings::ChannelCheck::Changed
    ));
    assert!(backend.list_channels(kind).await.unwrap()[0]
        .last_test
        .is_none());
}

#[tokio::test]
async fn queued_channel_checks_ignore_other_results_and_display_names() {
    let (backend, _) = backend();
    let kind = ChannelKind::Asr;
    for name in ["first", "second"] {
        backend
            .create_channel(kind, "custom".into(), name.into())
            .await
            .unwrap();
    }
    let mut rows = backend.list_channels(kind).await.unwrap();
    let first = rows.remove(0);
    let id = first.id.clone();
    let gate = backend.local_asr_channel_gate.lock().await;
    let mut one = std::pin::pin!(backend.check_channel(kind, first, false));
    let mut two = std::pin::pin!(backend.check_channel(kind, rows.remove(0), false));
    assert!(futures_util::poll!(&mut one).is_pending());
    assert!(futures_util::poll!(&mut two).is_pending());
    backend
        .deps
        .credential_store
        .mutate_channel(ChannelMutation::Rename {
            kind,
            id,
            name: "renamed".into(),
        })
        .await
        .unwrap();
    drop(gate);
    tokio::try_join!(one, two).unwrap();
    let rows = backend.list_channels(kind).await.unwrap();
    assert_eq!(rows[0].name, "renamed");
    assert!(rows.iter().all(|row| row.last_test.is_some()));
}
