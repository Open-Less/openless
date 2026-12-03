use super::tests::{audio, event, next, reply, send};
use super::*;
use credentials::{IosCredentialStore, MemoryVault};
use openless_core::credentials::{CredentialKey, CredentialNamespace, SecretValue};

#[test]
fn audio_settings_are_available_without_developer_mode_and_persist() {
    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (handle, context) = open_at(directory.path(), false, storage.clone());
    let initial = result(control(handle, context, json!({"action":"audioSettings"})));
    assert_eq!(initial["enabled"], false);
    let saved = result(control(handle, context, json!({"action":"updateAudioSettings","enabled":true,"dsp":{"noiseReduction":"off","gainDb":100,"androidAecEnabled":true}})));
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["dsp"]["gainDb"], 50);
    assert_eq!(saved["dsp"]["androidAecEnabled"], false);
    ol_ios_destroy(handle);
    let (handle, context) = open_at(directory.path(), false, storage);
    assert_eq!(result(control(handle, context, json!({"action":"audioSettings"}))), saved);
    ol_ios_destroy(handle);
}

#[test]
fn native_capture_enhancement_and_stop_flush_match_shared_processor() {
    #[derive(Default)]
    struct Sink(Mutex<Vec<u8>>);
    impl AudioConsumer for Sink {
        fn consume_pcm_chunk(&self, pcm: &[u8]) { self.0.lock().unwrap().extend_from_slice(pcm); }
    }
    impl RecordingProgressSink for Sink {
        fn publish_level(&self, _: u64, _: f32) -> Result<(), BackendError> { Ok(()) }
    }
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), false, Arc::new(MemoryVault::default()));
    let owner = host(handle).unwrap();
    let id = SessionId::new();
    let config = openless_core::AudioProcessingConfig {
        enhancement_enabled: true,
        echo_cancellation_enabled: false,
        dsp: openless_core::AudioDspConfig { noise_reduction: openless_core::NoiseReduction::Off, gain_db: 6, agc_enabled: false, ..Default::default() },
    };
    let sink = Arc::new(Sink::default());
    owner.broker.captures.lock().unwrap().insert(id, Arc::new(Capture {
        processing: Some(Mutex::new((openless_core::AudioProcessor::new(config), Vec::new()))),
        consumer: sink.clone(), progress: sink.clone(), bytes: AtomicU64::new(0), archive: None,
    }));
    let mut reference = openless_core::AudioProcessor::new(config);
    let mut expected = Vec::new();
    let pcm: Vec<u8> = (0..1001).flat_map(|i| (((i as f32 * 0.07).sin() * 3000.0) as i16).to_le_bytes()).collect();
    let session = CString::new(id.to_string()).unwrap();
    for bytes in pcm.chunks(640) {
        assert_eq!(unsafe { ol_ios_feed_pcm(handle, session.as_ptr(), bytes.as_ptr(), bytes.len()) }, 0);
        let samples: Vec<f32> = bytes.chunks_exact(2).map(|p| i16::from_le_bytes([p[0],p[1]]) as f32 / 32768.0).collect();
        if let Some(chunk) = reference.process(&samples, 1, 16_000) { expected.extend(chunk.pcm_i16_le); }
    }
    if let Some(chunk) = reference.finish() { expected.extend(chunk.pcm_i16_le); }
    let task = owner.executor.spawn(Box::new(Recording {
        broker: owner.broker.clone(), id, archive: None, uses_native_capture: true,
    }).stop());
    loop {
        let request = next(context);
        if request["kind"] == "nativeRequest" {
            assert_eq!(request["operation"], "captureStop");
            reply(handle, &request, Value::Null);
            break;
        }
    }
    owner.executor.block_on(task).unwrap().unwrap();
    assert_eq!(*sink.0.lock().unwrap(), expected);
    assert_eq!(expected.len(), pcm.len());
    assert_ne!(expected, pcm);
    ol_ios_destroy(handle);
}

pub(super) fn open_at(directory: &std::path::Path, developer: bool, storage: Arc<MemoryVault>) -> (u64, u64) {
    static CONTEXT: AtomicU64 = AtomicU64::new(10_000);
    let context = CONTEXT.fetch_add(1, Ordering::Relaxed);
    let handle = create_with_store(
        Config {
            data_dir: directory.into(),
            developer_mode: developer,
        },
        Callbacks {
            event,
            audio,
            context,
        },
        Arc::new(IosCredentialStore::open(storage).unwrap()),
    )
    .unwrap();
    (handle, context)
}
pub(super) fn control(handle: u64, context: u64, action: Value) -> Value {
    let mut command = action;
    command["operation"] = json!("control");
    command["requestID"] = json!("test-request");
    assert_eq!(send(handle, command), 0);
    loop {
        let value = next(context);
        if value["kind"] == "controlResult" {
            assert_eq!(value["requestID"], "test-request");
            return value;
        }
    }
}
pub(super) fn result(value: Value) -> Value {
    assert_eq!(value["ok"], true, "{value}");
    serde_json::from_str(value["json"].as_str().unwrap()).unwrap()
}
fn save(handle: u64, context: u64, kind: &str, provider: &str, key: &str) -> String {
    result(control(handle,context,json!({"action":"saveChannel","kind":kind,"providerType":provider,"name":"Test channel","endpoint":"https://invalid.example/v1","model":"test-model","apiKey":key})))["channelID"].as_str().unwrap().into()
}

#[test]
fn config_defaults_and_control_unknown_action_are_correlated() {
    let config: Config = serde_json::from_value(json!({"dataDir":"/tmp/unused"})).unwrap();
    assert!(!config.developer_mode);
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    let initial = result(control(handle, context, json!({"action":"snapshot"})));
    assert_eq!(initial["polishEnabled"], false);
    assert_eq!(initial["preferences"]["pipelineMode"], "traditional");
    assert!(initial["channels"]["llm"].as_array().unwrap().is_empty());
    let value = control(handle, context, json!({"action":"notAnAction"}));
    assert_eq!(value["ok"], false);
    assert_eq!(value["message"], "unknown control action");
    ol_ios_destroy(handle);
}

#[test]
fn normal_mode_uses_configured_pipeline_without_disclosing_provider_configuration() {
    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (handle, context) = open_at(directory.path(), true, storage.clone());
    let channel = save(handle, context, "llm", "custom", "never-return-this-key");
    result(control(
        handle,
        context,
        json!({"action":"setActive","kind":"llm","channelID":channel}),
    ));
    save(handle, context, "omni", "custom", "omni-key");
    result(control(
        handle,
        context,
        json!({"action":"setActive","kind":"omni","channelID":"custom"}),
    ));
    result(control(
        handle,
        context,
        json!({"action":"updateSettings","pipelineMode":"multimodal","polishEnabled":true}),
    ));
    let saved_style = host(handle).unwrap().backend.get_preferences().active_style_pack_id;
    ol_ios_destroy(handle);
    let (handle, context) = open_at(directory.path(), false, storage);
    let snapshot = result(control(handle, context, json!({"action":"snapshot"})));
    assert_eq!(snapshot["asr"]["providerType"], "ios-sensevoice");
    assert_eq!(snapshot["polishEnabled"], true);
    assert_eq!(snapshot["activeProviderType"], "custom");
    assert_eq!(snapshot["supportsCloudDirect"], true);
    assert_eq!(snapshot["canPolish"], true);
    assert!(!snapshot.to_string().contains("omni-key"));
    assert!(snapshot.get("preferences").is_none());
    assert!(snapshot.get("channels").is_none());
    for action in [
        "saveChannel",
        "listModels",
        "validate",
        "deleteChannel",
        "rewrite",
    ] {
        let value = control(
            handle,
            context,
            json!({"action":action,"kind":"llm","channelID":"custom","providerType":"custom","name":"X","endpoint":"","model":"","pipelineMode":"multimodal","polishEnabled":true,"text":"hi","instruction":"edit"}),
        );
        assert_eq!(value["ok"], false, "{action}");
        assert_eq!(value["message"], "developer mode required");
    }
    assert_eq!(
        host(handle)
            .unwrap()
            .backend
            .get_preferences()
            .pipeline_mode,
        openless_core::shared_types::PipelineMode::Multimodal
    );
    assert_eq!(
        host(handle)
            .unwrap()
            .backend
            .get_preferences()
            .active_style_pack_id,
        saved_style
    );
    ol_ios_destroy(handle);
}

#[test]
fn ordinary_startup_preserves_the_selected_asr_and_can_switch_it() {
    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (handle, context) = open_at(directory.path(), true, storage.clone());
    let native = result(control(handle, context, json!({"action":"snapshot"})))["active"]["asr"]
        .as_str().unwrap().to_owned();
    let cloud = save(handle, context, "asr", "openai-compatible", "fixture-key");
    result(control(handle, context, json!({"action":"setActive","kind":"asr","channelID":cloud})));
    ol_ios_destroy(handle);

    let (handle, context) = open_at(directory.path(), false, storage);
    let caps = result(control(handle, context, json!({"action":"capabilitySnapshot"})));
    assert_eq!(caps["asr"]["channelId"], cloud);
    assert_eq!(caps["activeProviderType"], "openai-compatible");
    assert_eq!(caps["activeProviderTitle"], "Test channel");
    assert_eq!(caps["supportsCloudDirect"], true);
    result(control(handle, context, json!({"action":"setActive","kind":"asr","channelID":native})));
    let caps = result(control(handle, context, json!({"action":"capabilitySnapshot"})));
    assert_eq!(caps["asr"]["channelId"], native);
    assert_eq!(caps["activeProviderType"], "ios-sensevoice");
    assert_eq!(caps["supportsCloudDirect"], false);
    ol_ios_destroy(handle);
}

#[test]
fn staged_audio_uses_core_dictation_without_capture_or_insertion_and_records_once() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), false, Arc::new(MemoryVault::default()));
    let staging = directory.path().join("voice-audio");
    let name = format!("{}.pcm", Uuid::new_v4());
    let action = json!({"operation":"control","requestID":"staged-audio","action":"processAudio",
        "stagedFileName": name, "intent":{"kind":"dictation","stylePackID":"builtin.raw"}});

    let unsafe_file = format!("{}.pcm", Uuid::new_v4());
    let outside = directory.path().join("private.pcm");
    std::fs::write(&outside, vec![16; 32000]).unwrap();
    std::os::unix::fs::symlink(&outside, staging.join(&unsafe_file)).unwrap();
    assert_eq!(control(handle, context, json!({"action":"processAudio","stagedFileName":unsafe_file}))["code"], "InvalidArgument");
    assert!(outside.is_file());

    let path = staging.join(&name);
    std::fs::write(&path, vec![16; 9601]).unwrap();
    assert_eq!(control(handle, context, action.clone())["code"], "InvalidArgument");
    assert!(path.is_file());

    std::fs::write(&path, vec![16; 32000]).unwrap();
    assert_eq!(send(handle, action.clone()), 0);
    let mut operations = Vec::new();
    let completed = loop {
        let event = next(context);
        match event["kind"].as_str() {
            Some("nativeRequest") => {
                operations.push(event["operation"].as_str().unwrap().to_owned());
                match event["operation"].as_str() {
                    Some("speechStart") => reply(handle, &event, Value::Null),
                    Some("speechFinish") => reply(handle, &event, json!({"text":"staged words","durationMs":1000})),
                    _ => panic!("{event}"),
                }
            }
            Some("controlResult") => break event,
            _ => ()
        }
    };
    assert_eq!(completed["requestID"], "staged-audio");
    assert_eq!(result(completed)["polishedText"], "staged words");
    assert_eq!(operations, ["speechStart", "speechFinish"]);
    assert!(!path.exists());
    assert_eq!(control(handle, context, action)["code"], "InvalidArgument");
    let history = host(handle).unwrap().backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].final_text, "staged words");
    assert_ne!(history[0].has_audio_recording, Some(true));
    ol_ios_destroy(handle);
}

#[test]
fn channels_credentials_active_slots_and_settings_survive_store_and_host_reload() {
    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (handle, context) = open_at(directory.path(), true, storage.clone());
    let asr = save(handle, context, "asr", "openai-compatible", "asr-secret");
    let llm = save(handle, context, "llm", "custom", "llm-secret");
    let second_llm = save(handle, context, "llm", "custom", "second-secret");
    assert_ne!(llm, second_llm);
    save(handle, context, "omni", "custom", "omni-secret");
    for (kind, id) in [
        ("asr", asr.as_str()),
        ("llm", llm.as_str()),
        ("omni", "custom"),
    ] {
        result(control(
            handle,
            context,
            json!({"action":"setActive","kind":kind,"channelID":id}),
        ));
    }
    // Blank API key preserves the existing secret, endpoint/model are patched.
    result(control(
        handle,
        context,
        json!({"action":"saveChannel","kind":"llm","channelID":llm,"providerType":"custom","name":"Renamed","endpoint":"https://invalid.example/v2","model":"updated","apiKey":""}),
    ));
    result(control(
        handle,
        context,
        json!({"action":"updateSettings","pipelineMode":"multimodal","polishEnabled":true}),
    ));
    ol_ios_destroy(handle);
    let (handle, context) = open_at(directory.path(), true, storage);
    let value = control(handle, context, json!({"action":"snapshot"}));
    assert!(!value.to_string().contains("llm-secret"));
    assert!(!value.to_string().contains("omni-secret"));
    let snapshot = result(value);
    assert_eq!(
        snapshot["active"],
        json!({"asr":asr,"llm":llm,"omni":"custom"})
    );
    assert_eq!(snapshot["preferences"]["pipelineMode"], "multimodal");
    assert_eq!(
        snapshot["preferences"]["activeStylePackId"],
        "builtin.light"
    );
    assert_eq!(snapshot["channels"]["llm"][0]["model"], "updated");
    assert_eq!(snapshot["channels"]["llm"][0]["name"], "Renamed");
    assert_eq!(snapshot["channels"]["llm"][0]["hasAPIKey"], true);
    assert_eq!(snapshot["credentialsStatus"]["llmConfigured"], true);
    assert_eq!(snapshot["credentialsStatus"]["omniConfigured"], true);
    let owner = host(handle).unwrap();
    let secret = owner
        .executor
        .block_on(owner.backend.read_credential(
            CredentialKey::new(CredentialNamespace::Llm, Some(llm.clone()), "ark.api_key").unwrap(),
        ))
        .unwrap()
        .unwrap();
    assert_eq!(secret.expose_secret(), "llm-secret");
    let context_snapshot = owner
        .executor
        .block_on(
            owner
                .backend
                .capture_host_dictation_context(DictationStartOptions::default()),
        )
        .unwrap();
    assert_eq!(context_snapshot.omni.model.as_deref(), Some("test-model"));
    result(control(
        handle,
        context,
        json!({"action":"deleteChannel","kind":"llm","channelID":llm}),
    ));
    assert!(owner
        .executor
        .block_on(owner.backend.read_credential(
            CredentialKey::new(CredentialNamespace::Llm, Some(llm), "ark.api_key").unwrap()
        ))
        .unwrap()
        .is_none());
    assert!(
        !result(control(handle, context, json!({"action":"snapshot"})))["channels"]["llm"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    ol_ios_destroy(handle);
}

#[test]
fn management_is_rejected_during_start_admission_and_rewrite_requires_llm() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    let value = control(
        handle,
        context,
        json!({"action":"rewrite","text":"hello","instruction":"shorten"}),
    );
    assert_eq!(value["ok"], false);
    assert_eq!(value["message"], "configured LLM required");
    result(control(
        handle,
        context,
        json!({"action":"updateSettings","pipelineMode":"traditional","polishEnabled":false}),
    ));
    let client = Uuid::new_v4();
    assert_eq!(
        send(
            handle,
            json!({"operation":"start","clientSessionID":client})
        ),
        0
    );
    let request = next(context);
    assert_eq!(request["kind"], "nativeRequest");
    // Recorder and transcription preparation can run concurrently.
    assert!(["captureStart", "speechStart"].contains(&request["operation"].as_str().unwrap()));
    let busy = control(
        handle,
        context,
        json!({"action":"updateSettings","pipelineMode":"multimodal","polishEnabled":true}),
    );
    assert_eq!(busy["ok"], false);
    assert_eq!(busy["message"], "recording or processing is active");
    let audio = result(control(handle, context, json!({"action":"audioSettings"})));
    let busy_audio = control(handle, context, json!({"action":"updateAudioSettings","enabled":true,"dsp":audio["dsp"]}));
    assert_eq!(busy_audio["ok"], false);
    assert_eq!(busy_audio["message"], "recording or processing is active");
    // Snapshot is allowed during capture and doesn't mutate settings.
    result(control(handle, context, json!({"action":"snapshot"})));
    assert_eq!(
        send(
            handle,
            json!({"operation":"cancel","clientSessionID":client})
        ),
        0
    );
    ol_ios_destroy(handle);
}

#[test]
fn provider_service_uses_core_catalog_and_rejects_invalid_omni_selection_without_network() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    // Every model-list transport in tests is an explicit in-process fixture.
    let asr = save(handle, context, "asr", "apple-speech", "");
    let models = result(control(
        handle,
        context,
        json!({"action":"listModels","kind":"asr","channelID":asr}),
    ));
    assert_eq!(models["models"], json!(["fixture-model"]));
    let invalid = control(
        handle,
        context,
        json!({"action":"listModels","kind":"omni","channelID":"gemini"}),
    );
    assert_eq!(invalid["ok"], false);
    let invalid = control(
        handle,
        context,
        json!({"action":"saveChannel","kind":"omni","channelID":"uuid-not-supported","providerType":"custom","name":"","endpoint":"","model":""}),
    );
    assert_eq!(invalid["ok"], false);
    ol_ios_destroy(handle);
}

#[test]
fn native_transcript_and_core_preview_are_separate_stage_scoped_paths() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), false, Arc::new(MemoryVault::default()));
    let client = Uuid::new_v4();
    assert_eq!(
        send(
            handle,
            json!({"operation":"start","clientSessionID":client})
        ),
        0
    );
    let session = loop {
        let event = next(context);
        match event["kind"].as_str() {
            Some("nativeRequest") => reply(handle, &event, Value::Null),
            Some("started") => break event["sessionID"].as_str().unwrap().to_string(),
            Some("failed") => panic!("{event}"),
            _ => {}
        }
    };
    assert_eq!(
        send(
            handle,
            json!({"operation":"transcript","sessionID":session,"text":"原始预览"})
        ),
        0
    );
    let preview = next(context);
    assert_eq!(preview["kind"], "preview");
    assert_eq!(preview["stage"], "asr");
    assert_eq!(preview["text"], "原始预览");
    assert_eq!(preview["sessionID"], session);
    assert_eq!(
        send(
            handle,
            json!({"operation":"cancel","clientSessionID":client})
        ),
        0
    );
    ol_ios_destroy(handle);
}

#[test]
fn failed_vault_write_does_not_publish_unpersisted_secret() {
    struct FailingVault;
    impl credentials::VaultStorage for FailingVault {
        fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
            Ok(None)
        }
        fn save(&self, _: &[u8]) -> Result<(), BackendError> {
            Err(error(BackendErrorCode::Platform, "injected write failure"))
        }
    }
    let store = IosCredentialStore::open(Arc::new(FailingVault)).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("custom".into()),
        "ark.api_key",
    )
    .unwrap();
    assert!(runtime
        .block_on(store.write(key.clone(), SecretValue::new("not-persisted")))
        .is_err());
    assert!(runtime.block_on(store.read(key)).unwrap().is_none());
}

#[test]
fn multi_field_save_can_commit_endpoint_before_later_field_failure() {
    struct PartialVault(Mutex<Option<Vec<u8>>>);
    impl credentials::VaultStorage for PartialVault {
        fn load(&self) -> Result<Option<Vec<u8>>, BackendError> { Ok(self.0.lock().unwrap().clone()) }
        fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
            if bytes.windows(b"reject-this-model".len()).any(|part| part == b"reject-this-model") {
                return Err(error(BackendErrorCode::Persistence, "fixture later-field failure"));
            }
            *self.0.lock().unwrap() = Some(bytes.to_vec()); Ok(())
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let context = 890_123;
    let vault = Arc::new(PartialVault(Mutex::new(None)));
    let handle = create_with_store(Config { data_dir: directory.path().into(), developer_mode:true },
        Callbacks { event, audio, context }, Arc::new(IosCredentialStore::open(vault).unwrap())).unwrap();
    let id = save(handle, context, "llm", "custom", "fixture-key");
    let response = control(handle,context,json!({"action":"saveChannel","kind":"llm","channelID":id,
        "providerType":"custom","name":"Fixture","endpoint":"https://new.invalid/v1","model":"reject-this-model"}));
    assert_eq!(response["ok"],false);
    let snapshot = result(control(handle,context,json!({"action":"snapshot"})));
    assert_eq!(snapshot["channels"]["llm"][0]["endpoint"],"https://new.invalid/v1");
    assert_eq!(snapshot["channels"]["llm"][0]["model"],"test-model");
    ol_ios_destroy(handle);
}

pub(crate) struct ModelListFixture;
impl openless_core::ProviderTransport for ModelListFixture {
    fn execute(
        &self,
        _request: openless_core::ProviderTransportRequest,
        _cancellation: openless_core::ProviderCancellation,
    ) -> BoxFuture<
        'static,
        Result<openless_core::ProviderTransportResponse, openless_core::ProviderTransportError>,
    > {
        Box::pin(async {
            Ok(openless_core::ProviderTransportResponse {
                status: 200,
                body: br#"{"data":[{"id":"fixture-model"}]}"#.to_vec(),
            })
        })
    }
}

#[test]
fn validate_uses_native_apple_provider_and_request_correlated_result() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    let asr = save(handle, context, "asr", "apple-speech", "");
    assert_eq!(
        send(
            handle,
            json!({"operation":"control","requestID":"native-validation","action":"validate","kind":"asr","channelID":asr})
        ),
        0
    );
    let mut saw_start = false;
    loop {
        let value = next(context);
        match value["kind"].as_str() {
            Some("nativeRequest") => {
                let result = match value["operation"].as_str() {
                    Some("speechStart") => {
                        assert_eq!(value["payload"]["provider"], "apple-speech");
                        saw_start = true;
                        Value::Null
                    }
                    Some("speechFinish") => json!({"text":"","durationMs":500}),
                    _ => panic!("unexpected native validation request: {value}"),
                };
                reply(handle, &value, result);
            }
            Some("controlResult") => {
                assert!(saw_start);
                assert_eq!(value["requestID"], "native-validation");
                assert_eq!(result(value), json!({"ok":true}));
                break;
            }
            _ => {}
        }
    }
    ol_ios_destroy(handle);
}

#[test]
fn rewrite_uses_core_selection_prompt_and_returns_preview_without_insertion() {
    struct CapturingPolisher(Arc<Mutex<Option<Arc<DictationContext>>>>);
    impl TextPolisher for CapturingPolisher {
        fn polish(
            &self,
            _id: SessionId,
            context: Arc<DictationContext>,
            text: String,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
            assert_eq!(text, " \nsource text\t ");
            *self.0.lock().unwrap() = Some(context);
            Box::pin(async { Ok(PolishOutput::text("fixture rewrite")) })
        }
        fn cancel(&self, _id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = Arc::new(IosCredentialStore::open(Arc::new(MemoryVault::default())).unwrap());
    let captured = Arc::new(Mutex::new(None));
    let capturing_polisher = Arc::new(CapturingPolisher(captured.clone()));
    let polisher_router = Arc::new(TextPolisherRouter::default());
    polisher_router.register("custom", capturing_polisher.clone()).unwrap();
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = store.clone();
    deps.services.configure_auxiliary_runtime(
        polisher_router.clone(),
        Arc::new(NativeTranscriber(Arc::new(Broker {
            callbacks: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            captures: Mutex::new(HashMap::new()),
            partials: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(true),
        }))),
    );
    deps.selection_runtime = Some(Arc::new(selection::SuppliedTextRuntime));
    deps.selection_polisher = Some(capturing_polisher);
    deps.host_actions = Arc::new(selection::SelectionPreviewActions);
    let repos = BackendRepositories::open(directory.path()).unwrap();
    let mut prefs = repos.preferences.get();
    prefs.selection_polish_output_mode =
        openless_core::shared_types::SelectionPolishOutputMode::PreviewConfirm;
    repos.preferences.set(prefs).unwrap();
    let backend = Arc::new(
        OpenLessBackend::new_with_repositories(
            BackendConfig {
                data_dir: directory.path().into(),
                cache_dir: directory.path().join("cache"),
                ..Default::default()
            },
            deps,
            repos,
        )
        .unwrap(),
    );
    runtime.block_on(async {
        let id = backend
            .create_channel(ChannelKind::Llm, "custom".into(), "Fixture".into())
            .await
            .unwrap();
        for (account, value) in [
            ("ark.api_key", "fixture-key"),
            ("ark.endpoint", "https://invalid.example/v1"),
            ("ark.model_id", "fixture-model"),
        ] {
            backend
                .set_credential(
                    CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), account)
                        .unwrap(),
                    SecretValue::new(value),
                )
                .await
                .unwrap();
        }
    });
    let broker = Arc::new(Broker {
        callbacks: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        captures: Mutex::new(HashMap::new()),
        partials: Mutex::new(HashMap::new()),
        closed: AtomicBool::new(false),
    });
    let owner = Host {
        account_sync: account_sync::AccountSync::new(backend.services().marketplace.clone(), store.clone()),
        credentials: store,
        backend,
        polisher: polisher_router,
        broker,
        admission: Mutex::new(None),
        executor: runtime.handle().clone(),
        developer_mode: true,
        recordings_directory: PathBuf::new(),
        control_busy: Arc::new(AtomicBool::new(false)),
    };
    let result = runtime
        .block_on(owner.control(control::ControlAction::Rewrite {
            text: " \nsource text\t ".into(),
            instruction: "make this concise".into(),
        }))
        .unwrap();
    assert_eq!(result, json!({"text":"fixture rewrite"}));
    let context = captured.lock().unwrap().clone().unwrap();
    assert!(context.polish.selection_input);
    assert!(context
        .polish
        .style_system_prompt
        .contains("make this concise"));
    assert_eq!(
        runtime
            .block_on(owner.backend.services().selection.snapshot())
            .unwrap()
            .phase,
        openless_core::domains::SelectionPhase::Cancelled
    );
    let history = owner.backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].raw_transcript, " \nsource text\t ");
    assert_eq!(history[0].final_text, "fixture rewrite");
    assert_eq!(history[0].insert_status, openless_core::types::HistoryInsertStatus::NotRequested);
    assert!(owner.broker.pending.lock().unwrap().is_empty());
}

#[test]
fn core_transcript_and_polish_deltas_use_independent_unicode_accumulators() {
    use openless_core::events::BackendEventKind;
    use openless_core::types::{PolishDelta, TranscriptDelta};
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    let owner = host(handle).unwrap();
    let session = SessionId::new();
    let publisher = owner.backend.event_publisher();
    publisher.publish(
        Some(session),
        BackendEventKind::TranscriptDelta(TranscriptDelta {
            text: "语音文本".into(),
            offset: 0,
            is_final: false,
        }),
    );
    publisher.publish(
        Some(session),
        BackendEventKind::PolishDelta(PolishDelta {
            text: "润色".into(),
            offset: 0,
            is_final: false,
        }),
    );
    publisher.publish(
        Some(session),
        BackendEventKind::PolishDelta(PolishDelta {
            text: "完成".into(),
            offset: 2,
            is_final: true,
        }),
    );
    let asr = next(context);
    let llm = next(context);
    let final_llm = next(context);
    assert_eq!(asr["text"], "语音文本");
    assert_eq!(asr["stage"], "asr");
    assert_eq!(llm["text"], "润色");
    assert_eq!(llm["stage"], "llm");
    assert_eq!(final_llm["text"], "润色完成");
    assert_eq!(final_llm["isFinal"], true);
    assert!(owner.broker.partials.lock().unwrap().is_empty());
    ol_ios_destroy(handle);
}

#[test]
fn polish_mode_persists_across_reload_and_changes_actual_polisher_strategy_vs_raw_and_translation() {
    use openless_core::ports::{PolishOutput, TextPolisher, TextStreamSink};
    use openless_core::dictation_context::DictationContext;
    struct StrategyCapturingPolisher(Arc<Mutex<Vec<(openless_core::types::PolishMode, String, bool, String)>>>);
    impl TextPolisher for StrategyCapturingPolisher {
        fn polish(
            &self,
            _session: SessionId,
            context: Arc<DictationContext>,
            raw_text: String,
            _partials: Arc<dyn TextStreamSink>,
        ) -> BoxFuture<'static, Result<PolishOutput, BackendError>> {
            let log = self.0.clone();
            Box::pin(async move {
                log.lock().unwrap().push((
                    context.polish.mode,
                    context.polish.style_pack_id.clone(),
                    context.polish.translation_active,
                    context.polish.translation_target_language.clone(),
                ));
                let prefix = if context.polish.translation_active {
                    format!("translated[{}]:", context.polish.translation_target_language)
                } else {
                    format!("polished[{:?}]:", context.polish.mode)
                };
                Ok(PolishOutput::text(format!("{prefix}{raw_text}")))
            })
        }
        fn cancel(&self, _session: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (handle, context) = open_at(directory.path(), true, storage.clone());
    let llm = save(handle, context, "llm", "custom", "llm-secret");
    result(control(handle, context, json!({"action":"setActive","kind":"llm","channelID":llm})));
    result(control(handle, context, json!({"action":"activateStyle","id":"builtin.formal"})));
    result(control(handle, context, json!({"action":"setTranslationTargets","targets":["en"]})));
    assert_eq!(
        result(control(handle, context, json!({"action":"styleLibrary"})))["activeStylePackId"],
        "builtin.formal"
    );
    ol_ios_destroy(handle);

    let runtime = Runtime::new().unwrap();
    let repos = BackendRepositories::open(directory.path()).unwrap();
    let store = Arc::new(IosCredentialStore::open(storage).unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let capturing = Arc::new(StrategyCapturingPolisher(calls.clone()));
    let polisher_router = Arc::new(TextPolisherRouter::default());
    polisher_router.register("custom", capturing.clone()).unwrap();
    let broker = Arc::new(Broker {
        callbacks: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        captures: Mutex::new(HashMap::new()),
        partials: Mutex::new(HashMap::new()),
        closed: AtomicBool::new(false),
    });
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = store.clone();
    deps.services.configure_auxiliary_runtime(
        polisher_router.clone(),
        Arc::new(NativeTranscriber(broker.clone())),
    );
    deps.selection_runtime = Some(Arc::new(selection::SuppliedTextRuntime));
    deps.selection_polisher = Some(capturing);
    let backend = Arc::new(
        OpenLessBackend::new_with_repositories(
            BackendConfig {
                data_dir: directory.path().into(),
                cache_dir: directory.path().join("cache"),
                ..Default::default()
            },
            deps,
            repos,
        )
        .unwrap(),
    );
    let owner = Host {
        account_sync: account_sync::AccountSync::new(backend.services().marketplace.clone(), store.clone()),
        credentials: store,
        backend,
        polisher: polisher_router,
        broker,
        admission: Mutex::new(None),
        executor: runtime.handle().clone(),
        developer_mode: true,
        recordings_directory: PathBuf::new(),
        control_busy: Arc::new(AtomicBool::new(false)),
    };

    // 1. Persisted active style survived reload.
    assert_eq!(owner.backend.get_preferences().active_style_pack_id, "builtin.formal");

    // 2. Explicit Raw passes through without invoking LLM polisher.
    let raw_out = runtime
        .block_on(owner.process_transcript(
            "hello world".into(),
            Some(serde_json::from_value(json!({"kind":"dictation","stylePackID":"builtin.raw"})).unwrap()),
        ))
        .unwrap();
    assert_eq!(raw_out["text"], "hello world");
    assert_eq!(raw_out["mode"], "raw");
    assert!(calls.lock().unwrap().is_empty());

    // 3. Saved Formal mode actually routes through Core polisher with PolishMode::Formal.
    let formal_out = runtime
        .block_on(owner.process_transcript("hello world".into(), None))
        .unwrap();
    assert_eq!(formal_out["text"], "polished[Formal]:hello world");
    assert_eq!(formal_out["stylePackId"], "builtin.formal");

    // 4. Translation request applies translation strategy while preserving saved Formal style.
    let tr_out = runtime
        .block_on(owner.process_transcript(
            "你好".into(),
            Some(serde_json::from_value(json!({"kind":"translation","targetLanguage":"English","stylePackID":"builtin.formal"})).unwrap()),
        ))
        .unwrap();
    assert_eq!(tr_out["text"], "translated[English]:你好");
    assert_eq!(tr_out["translationActive"], true);
    assert_eq!(owner.backend.get_preferences().active_style_pack_id, "builtin.formal");

    let recorded = calls.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].0, openless_core::types::PolishMode::Formal);
    assert_eq!(recorded[0].1, "builtin.formal");
    assert!(!recorded[0].2);
    assert_eq!(recorded[1].0, openless_core::types::PolishMode::Formal);
    assert_eq!(recorded[1].1, "builtin.formal");
    assert!(recorded[1].2);
    assert_eq!(recorded[1].3, "English");
}

#[test]
fn llm_asr_and_omni_model_switches_send_exact_new_http_model_and_survive_reload() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn parse_chunked(raw: &[u8]) -> Vec<u8> {
        let mut cursor = 0usize;
        let mut out = Vec::new();
        while cursor < raw.len() {
            let Some(line_end) = raw[cursor..].windows(2).position(|w| w == b"\r\n") else {
                break;
            };
            let size_str = std::str::from_utf8(&raw[cursor..cursor + line_end])
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .trim();
            let size = usize::from_str_radix(size_str, 16).unwrap_or(0);
            cursor += line_end + 2;
            if size == 0 {
                break;
            }
            if cursor + size <= raw.len() {
                out.extend_from_slice(&raw[cursor..cursor + size]);
                cursor += size + 2;
            } else {
                break;
            }
        }
        out
    }

    fn spawn_http_recorder(
        response_text: &'static str,
    ) -> (String, mpsc::Receiver<(String, Vec<u8>)>, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let header_end = loop {
                            let n = socket.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break None;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break Some(pos);
                            }
                        };
                        let Some(header_end) = header_end else { continue };
                        let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
                        let request_line = headers.lines().next().unwrap_or("").to_string();
                        let lower = headers.to_ascii_lowercase();
                        let content_len = lower
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok());
                        let is_chunked = lower.contains("transfer-encoding: chunked");
                        let mut body_raw = buf[header_end + 4..].to_vec();
                        if let Some(len) = content_len {
                            while body_raw.len() < len {
                                let n = socket.read(&mut tmp).unwrap_or(0);
                                if n == 0 { break; }
                                body_raw.extend_from_slice(&tmp[..n]);
                            }
                            body_raw.truncate(len);
                        } else if is_chunked {
                            while !body_raw.windows(5).any(|w| w == b"0\r\n\r\n") {
                                let n = socket.read(&mut tmp).unwrap_or(0);
                                if n == 0 { break; }
                                body_raw.extend_from_slice(&tmp[..n]);
                            }
                            body_raw = parse_chunked(&body_raw);
                        }
                        let _ = tx.send((request_line.clone(), body_raw));

                        let payload = if request_line.contains("/audio/transcriptions") {
                            json!({"text": response_text}).to_string()
                        } else {
                            let sse = headers.to_ascii_lowercase().contains("text/event-stream");
                            if sse {
                                let chunk = json!({"choices":[{"delta":{"content": response_text},"finish_reason":"stop"}]}).to_string();
                                let sse_body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                                let reply = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    sse_body.len(),
                                    sse_body
                                );
                                let _ = socket.write_all(reply.as_bytes());
                                continue;
                            }
                            json!({"choices":[{"message":{"content": response_text}}]}).to_string()
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            payload.len(),
                            payload
                        );
                        let _ = socket.write_all(reply.as_bytes());
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        (endpoint, rx, stop)
    }

    let (ep1, rx1, stop1) = spawn_http_recorder("result-from-ep1");
    let (ep2, rx2, stop2) = spawn_http_recorder("result-from-ep2");
    let directory = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());
    let (h, c) = open_at(directory.path(), true, storage.clone());

    // 1. Configure LLM Channel 1 with model-a and activate it + formal style.
    let ch1 = result(control(h, c, json!({
        "action": "saveChannel", "kind": "llm", "providerType": "custom",
        "name": "Channel One", "endpoint": ep1, "model": "model-a", "apiKey": "k1"
    })))["channelID"].as_str().unwrap().to_string();
    result(control(h, c, json!({"action": "setActive", "kind": "llm", "channelID": ch1})));
    result(control(h, c, json!({"action": "activateStyle", "id": "builtin.light"})));

    let run_polish = |handle: u64, ctx: u64, text: &str| {
        result(control(handle, ctx, json!({
            "action": "processTranscript",
            "rawText": text,
            "intent": {"kind": "dictation", "stylePackID": "builtin.light"}
        })))
    };

    // Initial request sends model-a to ep1.
    assert_eq!(run_polish(h, c, "first")["text"], "result-from-ep1");
    let (line, body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(line.contains("/chat/completions"), "{line}");
    let json_body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json_body["model"], "model-a");

    // 2. Draft validate with unsaved model tests model-draft without mutating saved model-a.
    let draft_check = result(control(h, c, json!({
        "action": "validate", "kind": "llm", "channelID": ch1,
        "providerType": "custom", "endpoint": ep1, "model": "model-draft"
    })));
    assert_eq!(draft_check["ok"], true);
    let (_, body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["model"], "model-draft");
    let snap = result(control(h, c, json!({"action": "snapshot"})));
    assert_eq!(snap["channels"]["llm"][0]["model"], "model-a");

    // 3. Same-channel model edit A -> B sends model-b on the very next session!
    result(control(h, c, json!({
        "action": "saveChannel", "kind": "llm", "channelID": ch1, "providerType": "custom",
        "name": "Channel One", "endpoint": ep1, "model": "model-b", "apiKey": ""
    })));
    assert_eq!(run_polish(h, c, "second")["text"], "result-from-ep1");
    let (_, body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["model"], "model-b");
    assert_eq!(
        result(control(h, c, json!({"action": "capabilitySnapshot"})))["llm"]["model"],
        "model-b"
    );

    // 4. Persisted model-b survives destroy + reopen.
    ol_ios_destroy(h);
    let (h, c) = open_at(directory.path(), true, storage.clone());
    assert_eq!(run_polish(h, c, "reloaded")["text"], "result-from-ep1");
    let (_, body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["model"], "model-b");

    // 5. Cross-channel switch ch1 -> ch2 (with ep2 & model-c) hits ep2 with model-c.
    let ch2 = result(control(h, c, json!({
        "action": "saveChannel", "kind": "llm", "providerType": "custom",
        "name": "Channel Two", "endpoint": ep2, "model": "model-c", "apiKey": "k2"
    })))["channelID"].as_str().unwrap().to_string();
    // Saving inactive channel must not silently switch away from active ch1 until setActive runs.
    assert_eq!(run_polish(h, c, "still ch1")["text"], "result-from-ep1");
    let (_, body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["model"], "model-b");

    result(control(h, c, json!({"action": "setActive", "kind": "llm", "channelID": ch2})));
    assert_eq!(run_polish(h, c, "now ch2")["text"], "result-from-ep2");
    let (_, body) = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["model"], "model-c");

    // 6. Real dictation session (start -> PCM -> stop) with cloud ASR model switch (whisper-a -> whisper-b) + LLM ch2 (model-c).
    let asr1 = result(control(h, c, json!({
        "action": "saveChannel", "kind": "asr", "providerType": "openai-compatible",
        "name": "Cloud ASR", "endpoint": ep1, "model": "whisper-a", "apiKey": "ak1"
    })))["channelID"].as_str().unwrap().to_string();
    result(control(h, c, json!({"action": "setActive", "kind": "asr", "channelID": asr1})));
    result(control(h, c, json!({
        "action": "saveChannel", "kind": "asr", "channelID": asr1, "providerType": "openai-compatible",
        "name": "Cloud ASR", "endpoint": ep1, "model": "whisper-b", "apiKey": ""
    })));
    assert_eq!(
        result(control(h, c, json!({"action": "capabilitySnapshot"})))["asr"]["model"],
        "whisper-b"
    );

    let client = Uuid::new_v4();
    assert_eq!(send(h, json!({"operation": "start", "clientSessionID": client, "insert": false})), 0);
    let session = loop {
        let ev = next(c);
        match ev["kind"].as_str() {
            Some("nativeRequest") => reply(h, &ev, Value::Null),
            Some("started") => break ev["sessionID"].as_str().unwrap().to_string(),
            Some("failed") | Some("commandError") => panic!("{ev}"),
            _ => {}
        }
    };
    let c_session = CString::new(session).unwrap();
    let pcm = vec![12u8; 3200];
    assert_eq!(unsafe { ol_ios_feed_pcm(h, c_session.as_ptr(), pcm.as_ptr(), pcm.len()) }, 0);
    assert_eq!(send(h, json!({"operation": "stop", "clientSessionID": client})), 0);
    loop {
        let ev = next(c);
        match ev["kind"].as_str() {
            Some("nativeRequest") => reply(h, &ev, Value::Null),
            Some("completed") => break,
            Some("failed") => panic!("{ev}"),
            _ => {}
        }
    }
    let (asr_line, asr_body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(asr_line.contains("/audio/transcriptions"), "{asr_line}");
    let asr_text = String::from_utf8_lossy(&asr_body);
    assert!(asr_text.contains("whisper-b"), "expected whisper-b in multipart body: {asr_text}");
    let (_, llm_body) = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&llm_body).unwrap()["model"], "model-c");
    let history = host(h).unwrap().backend.list_history().unwrap();
    assert_eq!(history[0].asr_model.as_deref(), Some("whisper-b"));
    assert_eq!(history[0].llm_model.as_deref(), Some("model-c"));

    // Staged WebView PCM uses the same active ASR and LLM without opening native capture.
    let name = format!("{}.pcm", Uuid::new_v4());
    std::fs::write(directory.path().join("voice-audio").join(&name), &pcm).unwrap();
    let staged = result(control(h, c, json!({"action":"processAudio","stagedFileName":name,
        "intent":{"kind":"dictation","stylePackID":"builtin.light"}})));
    assert_eq!(staged["polishedText"], "result-from-ep2");
    let (asr_line, asr_body) = rx1.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(asr_line.contains("/audio/transcriptions"));
    assert!(String::from_utf8_lossy(&asr_body).contains("whisper-b"));
    let (_, llm_body) = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&llm_body).unwrap()["model"], "model-c");
    assert_eq!(host(h).unwrap().backend.list_history().unwrap().len(), 2);

    // 7. Omni model switch sends new omni model in HTTP body and updates history attribution.
    result(control(h, c, json!({
        "action": "saveChannel", "kind": "omni", "channelID": "custom", "providerType": "custom",
        "name": "Omni", "endpoint": ep2, "model": "omni-v2", "apiKey": "ok1"
    })));
    result(control(h, c, json!({"action": "setActive", "kind": "omni", "channelID": "custom"})));
    result(control(h, c, json!({"action": "updateSettings", "pipelineMode": "multimodal", "polishEnabled": true})));
    assert_eq!(
        result(control(h, c, json!({"action": "capabilitySnapshot"})))["omni"]["model"],
        "omni-v2"
    );
    let client2 = Uuid::new_v4();
    assert_eq!(send(h, json!({"operation": "start", "clientSessionID": client2, "insert": false})), 0);
    let session2 = loop {
        let ev = next(c);
        match ev["kind"].as_str() {
            Some("nativeRequest") => reply(h, &ev, Value::Null),
            Some("started") => break ev["sessionID"].as_str().unwrap().to_string(),
            Some("failed") | Some("commandError") => panic!("{ev}"),
            _ => {}
        }
    };
    let c_session2 = CString::new(session2).unwrap();
    let loud_pcm: Vec<u8> = (0..1600).flat_map(|i| (((i as f32 * 0.1).sin() * 8000.0) as i16).to_le_bytes()).collect();
    assert_eq!(unsafe { ol_ios_feed_pcm(h, c_session2.as_ptr(), loud_pcm.as_ptr(), loud_pcm.len()) }, 0);
    assert_eq!(send(h, json!({"operation": "stop", "clientSessionID": client2})), 0);
    loop {
        let ev = next(c);
        match ev["kind"].as_str() {
            Some("nativeRequest") => reply(h, &ev, Value::Null),
            Some("completed") => break,
            Some("failed") => panic!("{ev}"),
            _ => {}
        }
    }
    let (_, omni_body) = rx2.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&omni_body).unwrap()["model"], "omni-v2");
    let history2 = host(h).unwrap().backend.list_history().unwrap();
    assert_eq!(history2[0].llm_model.as_deref(), Some("omni-v2"));

    stop1.store(true, Ordering::Release);
    stop2.store(true, Ordering::Release);
    ol_ios_destroy(h);
}

#[test]
fn provider_errors_do_not_echo_secrets_in_failed_events() {
    let directory = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(directory.path(), true, Arc::new(MemoryVault::default()));
    let message = "server echoed api_key=SECRET-SENTINEL";
    host(handle).unwrap().failed(Uuid::new_v4(), &error(BackendErrorCode::Provider, message));
    let value = next(context);
    assert_eq!(value["kind"], "failed");
    assert!(!value.to_string().contains("SECRET-SENTINEL"));
    assert_eq!(value["code"], "Provider");
    let snapshot = result(control(handle, context, json!({"action":"snapshot"})));
    let oauth = snapshot["providerDescriptors"].as_array().unwrap().iter()
        .find(|v| v["providerType"] == "codex_oauth").unwrap();
    assert_eq!(oauth["supported"], false);
    ol_ios_destroy(handle);
}
