//! Exercises the real wire dispatcher against an isolated, disposable sandbox.
use crate::{credentials::HarmonyCredentials, dispatch, Host};
use openless_core::{BackendConfig, BackendDependencies, OpenLessBackend};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn styles(owner: &Host) -> Result<Value, String> {
    let root = owner.backend.config().cache_dir.join(format!(
        "native-selftest-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    ));
    std::fs::create_dir(&root).map_err(|e| e.to_string())?;
    let result = (|| {
        let data = root.join("data");
        std::fs::create_dir(&data).map_err(|e| e.to_string())?;
        let credentials = Arc::new(HarmonyCredentials::new(data.join("channels.json")));
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.credential_store = credentials.clone();
        let config = BackendConfig {
            data_dir: data,
            cache_dir: root.clone(),
            platform_profile: openless_core::PlatformProfile::harmony().with_capabilities(crate::capabilities()),
            ..Default::default()
        };
        let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
        let backend =
            OpenLessBackend::new(config.clone(), dependencies).map_err(|e| e.to_string())?;
        runtime
            .block_on(backend.start())
            .map_err(|e| e.to_string())?;
        let test = Host {
            runtime: Arc::new(runtime),
            backend: Arc::new(backend),
            credentials,
        };
        let channel = dispatch(
            &test,
            "create_channel",
            json!({"kind":"asr","providerType":"openai","name":"isolated test"}),
        )?;
        let channel_id = channel.as_str().ok_or("missing channel id")?;
        dispatch(
            &test,
            "record_channel_test",
            json!({"kind":"asr","id":channel_id,"ok":false,"latencyMs":23,"error":"fixture failure"}),
        )?;
        let channels = dispatch(&test, "list_channels", json!({"kind":"asr"}))?;
        if !channels.as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["id"] == channel_id
                    && item["lastTest"]["ok"] == false
                    && item["lastTest"]["latencyMs"] == 23
            })
        }) {
            return Err("channel test result was not persisted".into());
        }
        dispatch(&test, "add_learned_vocab", json!({"phrase":"鸿蒙接线测试"}))?;
        dispatch(&test, "add_learned_vocab", json!({"phrase":"鸿蒙接线测试"}))?;
        let vocab = dispatch(&test, "list_vocab", json!({}))?;
        if vocab.as_array().ok_or("invalid vocab list")?.len() != 1 {
            return Err("learned vocabulary did not deduplicate".into());
        }
        let rule = dispatch(
            &test,
            "add_correction_rule",
            json!({"pattern":"测试错词","replacement":"测试正词"}),
        )?;
        let rule_id = rule["id"].as_str().ok_or("missing rule id")?;
        dispatch(
            &test,
            "set_correction_rule_enabled",
            json!({"id":rule_id,"enabled":false}),
        )?;
        let rules = dispatch(&test, "list_correction_rules", json!({}))?;
        if rules[0]["enabled"] != json!(false) {
            return Err("correction rule disable did not persist".into());
        }
        dispatch(&test, "remove_correction_rule", json!({"id":rule_id}))?;
        if dispatch(&test, "list_correction_rules", json!({}))? != json!([]) {
            return Err("correction rule delete failed".into());
        }
        let mut presets = dispatch(&test, "list_vocab_presets", json!({}))?;
        presets["disabledBuiltinPresetIds"] = json!(["harmony-selftest"]);
        dispatch(&test, "save_vocab_presets", json!({"store":presets}))?;
        if dispatch(&test, "list_vocab_presets", json!({}))? != presets {
            return Err("vocabulary presets roundtrip failed".into());
        }
        let list = dispatch(&test, "list_style_packs", json!({}))?;
        let mut template = list
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .ok_or("no builtin styles")?;
        template["name"] = json!("Harmony isolated self-test");
        let mut created = dispatch(
            &test,
            "create_style_pack_from_template",
            json!({"template":template}),
        )?;
        let id = created["id"].as_str().ok_or("missing style id")?.to_owned();
        created["prompt"] = json!("Harmony persistence and ZIP roundtrip test.");
        dispatch(&test, "save_style_pack", json!({"stylePack":created}))?;
        dispatch(
            &test,
            "preview_style_pack_runtime",
            json!({"stylePack":created}),
        )?;
        dispatch(&test, "set_active_style_pack", json!({"id":id}))?;
        if test.backend.get_preferences().active_style_pack_id != id {
            return Err("activation did not update preferences".into());
        }
        dispatch(
            &test,
            "set_style_pack_enabled",
            json!({"id":id,"enabled":false}),
        )?;
        let zip = root.join("test.zip");
        dispatch(
            &test,
            "export_style_pack_to_zip",
            json!({"id":id,"targetPath":zip}),
        )?;
        let imported = dispatch(&test, "import_style_pack_from_zip", json!({"zipPath":zip}))?;
        if imported["prompt"] != created["prompt"] {
            return Err("ZIP roundtrip changed prompt".into());
        }
        let imported_id = imported["id"]
            .as_str()
            .ok_or("missing imported id")?
            .to_owned();
        dispatch(&test, "delete_style_pack", json!({"id":id}))?;
        if test.backend.get_style_pack(&id).is_ok() {
            return Err("deleted style still present".into());
        }
        let reopened = OpenLessBackend::new(config, BackendDependencies::unsupported())
            .map_err(|e| e.to_string())?;
        if reopened.list_vocabulary().map_err(|e| e.to_string())?.len() != 1
            || json!(reopened
                .list_vocabulary_presets()
                .map_err(|e| e.to_string())?)
                != presets
        {
            return Err("vocabulary data did not survive repository reopen".into());
        }
        if reopened
            .get_style_pack(&imported_id)
            .map_err(|e| e.to_string())?
            .prompt
            != created["prompt"].as_str().ok_or("missing prompt")?
        {
            return Err("saved prompt did not survive repository reopen".into());
        }
        Ok(
            json!({"create":true,"save":true,"preview":true,"activate":true,"enabled":true,"export":true,"import":true,"delete":true,"persistence":true,"learnedVocabulary":true,"correctionRules":true,"vocabularyPresets":true}),
        )
    })();
    if result.is_ok() {
        std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    }
    result
}

pub fn voice(owner: &Host) -> Result<Value, String> {
    use openless_core::{credentials::*, BackendError, SessionId};
    struct SelfTestTranscriber {
        pcm: Arc<std::sync::Mutex<Vec<u8>>>,
        cancels: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl SelfTestTranscriber {
        fn new() -> Self {
            Self {
                pcm: Arc::new(std::sync::Mutex::new(Vec::new())),
                cancels: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            }
        }
        fn pcm(&self) -> Vec<u8> {
            self.pcm.lock().unwrap().clone()
        }
        fn cancel_count(&self) -> usize {
            self.cancels.load(std::sync::atomic::Ordering::SeqCst)
        }
    }
    struct SelfTestSession {
        pcm: Arc<std::sync::Mutex<Vec<u8>>>,
        cancels: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl openless_core::AudioConsumer for SelfTestSession {
        fn consume_pcm_chunk(&self, pcm: &[u8]) {
            self.pcm.lock().unwrap().extend_from_slice(pcm);
        }
    }
    impl openless_core::TranscriptionSession for SelfTestSession {
        fn finish(
            &self,
        ) -> futures_util::future::BoxFuture<'static, Result<openless_core::TranscriptOutput, BackendError>> {
            Box::pin(async {
                Ok(openless_core::TranscriptOutput {
                    text: "语音管线原文".to_string(),
                    duration_ms: 1000,
                })
            })
        }
        fn cancel(&self) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
            self.cancels.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }
    impl openless_core::TranscriptionEngine for SelfTestTranscriber {
        fn start(
            &self,
            _session_id: SessionId,
            _context: Arc<openless_core::DictationContext>,
            _partials: Arc<dyn openless_core::TextStreamSink>,
        ) -> futures_util::future::BoxFuture<
            'static,
            Result<Arc<dyn openless_core::TranscriptionSession>, BackendError>,
        > {
            let session = SelfTestSession {
                pcm: self.pcm.clone(),
                cancels: self.cancels.clone(),
            };
            Box::pin(async move { Ok(Arc::new(session) as Arc<dyn openless_core::TranscriptionSession>) })
        }
    }
    struct SelfTestPolisher;
    impl openless_core::TextPolisher for SelfTestPolisher {
        fn polish(
            &self,
            _session_id: SessionId,
            _context: Arc<openless_core::DictationContext>,
            _raw_text: String,
            _partials: Arc<dyn openless_core::TextStreamSink>,
        ) -> futures_util::future::BoxFuture<'static, Result<openless_core::PolishOutput, BackendError>> {
            Box::pin(async { Ok(openless_core::PolishOutput::text("语音管线结果")) })
        }
        fn cancel(&self, _session_id: SessionId) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }
    let root = owner.backend.config().cache_dir.join(format!(
        "voice-selftest-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let result = (|| {
        let transcription = Arc::new(SelfTestTranscriber::new());
        let polisher = Arc::new(SelfTestPolisher);
        let mut dependencies = BackendDependencies::unsupported();
        let fixture_credentials = Arc::new(InMemoryCredentialStore::default());
        let runtime = Arc::new(tokio::runtime::Runtime::new().map_err(|e| e.to_string())?);
        runtime
            .block_on(
                fixture_credentials.write(
                    CredentialKey::new(
                        CredentialNamespace::Llm,
                        Some("ark".into()),
                        LLM_API_KEY_ACCOUNT,
                    )
                    .map_err(|e| e.to_string())?,
                    SecretValue::new("isolated-fixture"),
                ),
            )
            .map_err(|e| e.to_string())?;
        dependencies.credential_store = fixture_credentials.clone();
        dependencies.services.configure_auxiliary_runtime(
            Arc::new(openless_core::SharedAuxiliaryTextPolisher::new(
                fixture_credentials,
                polisher.clone(),
            )),
            transcription.clone(),
        );
        dependencies.dictation_engine = Arc::new(openless_core::PipelineDictationEngine::new(
            Arc::new(
                openless_core::ExternalAudioRecorder::with_recordings_directory(
                    root.join("data/recordings"),
                ),
            ),
            transcription.clone(),
            polisher.clone(),
        ));
        let backend = Arc::new(
            OpenLessBackend::new(
                BackendConfig {
                    data_dir: root.join("data"),
                    cache_dir: root.clone(),
                    platform_profile: openless_core::PlatformProfile::harmony().with_capabilities(crate::capabilities()),
                    ..Default::default()
                },
                dependencies,
            )
            .map_err(|e| e.to_string())?,
        );
        runtime
            .block_on(backend.start())
            .map_err(|e| e.to_string())?;
        let mut prefs = backend.get_preferences();
        prefs.record_audio_for_debug = true;
        {
            let _entered = runtime.enter();
            backend
                .update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
                    &openless_core::settings::NoopSettingsRuntime,
                )
                .map_err(|e| e.to_string())?;
        }
        let test = Host {
            runtime,
            backend,
            credentials: Arc::new(HarmonyCredentials::new(root.join("channels.json"))),
        };
        let session = dispatch(&test, "start_dictation", json!({}))?;
        let id: SessionId = serde_json::from_value(session.clone()).map_err(|e| e.to_string())?;
        let pcm = vec![1u8; 32000];
        test.backend
            .feed_external_pcm(id, &pcm)
            .map_err(|e| e.to_string())?;
        let result = dispatch(&test, "stop_dictation", json!({"session":session}))?;
        if result["rawText"] != "语音管线原文"
            || result["polishedText"] != "语音管线结果"
            || result["inserted"] != json!("notRequested")
            || transcription.pcm() != pcm
        {
            return Err("voice PCM and preview roundtrip failed".into());
        }
        if test.backend.feed_external_pcm(id, &[1, 0]).is_ok() {
            return Err("completed session accepted stale audio".into());
        }
        dispatch(&test, "cancel_dictation", json!({"session":id.to_string()}))?;
        let audio = dispatch(
            &test,
            "read_audio_recording",
            json!({"sessionId":id.to_string()}),
        )?;
        if !audio
            .as_str()
            .is_some_and(|value| value.starts_with("data:audio/wav;base64,UklGR"))
        {
            return Err("archived audio was not returned as WAV".into());
        }
        if dispatch(
            &test,
            "read_audio_recording",
            json!({"sessionId":"../channels"}),
        )
        .is_ok()
        {
            return Err("recording path escaped session UUID validation".into());
        }
        let history_before = test.backend.list_history().map_err(|e| e.to_string())?;
        let retried = dispatch(
            &test,
            "retranscribe_recording",
            json!({"sessionId":id.to_string()}),
        )?;
        if retried["text"] != "语音管线原文"
            || !retried["updatedEntry"].is_null()
            || json!(history_before)
                != json!(test.backend.list_history().map_err(|e| e.to_string())?)
        {
            return Err("retranscription overwrote completed history".into());
        }
        if dispatch(&test, "repolish", json!({"rawText":"再次润色"}))? != "语音管线结果" {
            return Err("history repolish did not use the shared runtime".into());
        }
        let next = dispatch(&test, "start_dictation", json!({}))?;
        let next_id: SessionId = serde_json::from_value(next.clone()).map_err(|e| e.to_string())?;
        if dispatch(&test, "cancel_dictation", json!({"session":id.to_string()})).is_ok() {
            return Err("stale cancellation targeted a newer session".into());
        }
        if test.backend.feed_external_pcm(id, &[1, 0]).is_ok() {
            return Err("new session accepted previous session audio".into());
        }
        dispatch(&test, "cancel_dictation", json!({"session":next}))?;
        dispatch(&test, "cancel_dictation", json!({"session":next}))?;
        if test.backend.feed_external_pcm(next_id, &[1, 0]).is_ok()
            || transcription.cancel_count() == 0
        {
            return Err("cancelled session still accepts audio".into());
        }
        dispatch(&test, "delete_history_entry", json!({"id":id.to_string()}))?;
        if test
            .backend
            .config()
            .data_dir
            .join("recordings")
            .join(format!("{id}.wav"))
            .exists()
        {
            return Err("history deletion left archived audio behind".into());
        }
        test.runtime
            .block_on(test.backend.shutdown())
            .map_err(|e| e.to_string())?;
        Ok(
            json!({"fixtureProviders":true,"pcm":true,"preview":true,"noAutoInsert":true,
                "cancel":true,"staleAudioRejected":true,"audioRead":true,"retranscribe":true,"repolish":true}),
        )
    })();
    if result.is_ok() {
        std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn offline_voice_dispatch_and_session_boundaries() {
        let root = std::env::temp_dir().join(format!("openless-host-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
        let host = crate::build_host(root.join("data"), root.join("cache"), runtime).unwrap();
        assert_eq!(super::voice(&host).unwrap()["staleAudioRejected"], true);
        assert_eq!(super::styles(&host).unwrap()["persistence"], true);
        host.runtime.block_on(host.backend.shutdown()).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
