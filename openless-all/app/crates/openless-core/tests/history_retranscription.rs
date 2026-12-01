use openless_core::testing::{FixtureTextPolisher, FixtureTranscriptionEngine};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, DictationSession,
    InMemoryCredentialStore, OpenLessBackend,
};
use std::sync::Arc;

// The same command implementation used by Tauri, with only its archive path supplied locally.
#[path = "../../../src-tauri/src/commands/history_retranscription.rs"]
mod command;

#[tokio::test]
async fn history_command_decodes_audio_repairs_legacy_empty_failure_and_preserves_errors() {
    let root = std::env::temp_dir().join(format!("openless-retranscribe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    for outcome in [
        "success",
        "empty",
        "provider",
        "corrupt",
        "missing",
        "completed",
    ] {
        let dir = root.join(outcome);
        let transcription = Arc::new(if outcome == "provider" {
            FixtureTranscriptionEngine::failing(BackendError::new(
                BackendErrorCode::Provider,
                "untrusted provider body: secret-marker",
            ))
        } else {
            FixtureTranscriptionEngine::successful(
                if outcome == "empty" { "" } else { "recovered" },
                938,
            )
        });
        let polisher = Arc::new(FixtureTextPolisher::successful("must not polish"));
        let mut deps = BackendDependencies::unsupported();
        deps.credential_store = Arc::new(InMemoryCredentialStore::default());
        deps.services
            .configure_auxiliary_runtime(polisher.clone(), transcription.clone());
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.clone(),
                ..Default::default()
            },
            deps,
        )
        .unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let mut entry: DictationSession = serde_json::from_value(serde_json::json!({
            "id": id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
            "finalText": "", "mode": "structured", "insertStatus": "failed",
            "errorCode": "polishFailed", "durationMs": 720, "hasAudioRecording": true,
            "asrProvider": "volcengine", "llmProvider": "ark", "llmModel": "deepseek-flash",
            "polishMs": 0, "pipelineMode": "traditional"
        }))
        .unwrap();
        if outcome == "completed" {
            entry.raw_transcript = "original raw".into();
            entry.final_text = "original final".into();
            entry.error_code = None;
        }
        backend.append_history(entry.clone(), 0, None).unwrap();
        let pcm = vec![1, 1, 1, 2, 1, 3];
        let mut wav = openless_core::audio::encode_dictation_wav(&pcm).unwrap();
        // A legal metadata chunk must not be passed to ASR as sound.
        wav.splice(36..36, *b"JUNK\x02\0\0\0xx");
        let size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&size.to_le_bytes());
        if outcome == "corrupt" {
            wav.truncate(45);
        }
        let path = dir.join("recording.wav");
        if outcome != "missing" {
            std::fs::write(&path, &wav).unwrap();
        }
        let result =
            command::retranscribe_recording_with_path(&backend, id.clone(), |_| Ok(path.clone()))
                .await;
        match outcome {
            "success" => {
                let result = result.unwrap();
                assert_eq!(result.text, "recovered");
                let updated = result.updated_entry.unwrap();
                assert_eq!(updated.id, id);
                assert_eq!(updated.raw_transcript, "recovered");
                assert!(updated.error_code.is_none());
                assert!(updated.llm_provider.is_none());
                assert_eq!(backend.list_history().unwrap(), [updated]);
            }
            "completed" => {
                let result = result.unwrap();
                assert_eq!(result.text, "recovered");
                assert!(result.updated_entry.is_none());
                assert_eq!(backend.list_history().unwrap(), [entry]);
            }
            _ => {
                let expected = match outcome {
                    "empty" => "historyRetranscribeNoSpeech",
                    "provider" => "historyRetranscribeProvider",
                    "corrupt" => "historyRetranscribeInvalidAudio",
                    "missing" => "historyRetranscribeMissing",
                    _ => unreachable!(),
                };
                assert_eq!(result.err().unwrap(), expected);
                assert_eq!(backend.list_history().unwrap(), [entry]);
            }
        }
        assert!(polisher.inputs().is_empty());
        assert_eq!(
            transcription.pcm(),
            if matches!(outcome, "corrupt" | "missing") {
                vec![]
            } else {
                pcm
            }
        );
        if outcome != "missing" {
            assert_eq!(std::fs::read(&path).unwrap(), wav);
        }
    }

    // Effectively silent PCM (digital zeros / noise floor) must short-circuit
    // before contacting ASR and report `historyRetranscribeSilentAudio`.
    let silent_dir = root.join("silent");
    let silent_transcription = Arc::new(FixtureTranscriptionEngine::successful("should not run", 100));
    let silent_polisher = Arc::new(FixtureTextPolisher::successful("must not polish"));
    let mut silent_deps = BackendDependencies::unsupported();
    silent_deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    silent_deps.services.configure_auxiliary_runtime(
        silent_polisher.clone(),
        silent_transcription.clone(),
    );
    let silent_backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: silent_dir.clone(),
            ..Default::default()
        },
        silent_deps,
    )
    .unwrap();
    let silent_id = uuid::Uuid::new_v4().to_string();
    let silent_entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": silent_id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
        "finalText": "", "mode": "structured", "insertStatus": "failed",
        "errorCode": "emptyTranscript", "durationMs": 1400, "hasAudioRecording": true,
        "asrProvider": "volcengine", "pipelineMode": "traditional"
    }))
    .unwrap();
    silent_backend.append_history(silent_entry.clone(), 0, None).unwrap();
    let mut silent_pcm = vec![0u8; 3200];
    silent_pcm[0..2].copy_from_slice(&47i16.to_le_bytes());
    let silent_wav = openless_core::audio::encode_dictation_wav(&silent_pcm).unwrap();
    let silent_path = silent_dir.join("silent.wav");
    std::fs::write(&silent_path, &silent_wav).unwrap();
    let silent_result = command::retranscribe_recording_with_path(
        &silent_backend,
        silent_id,
        |_| Ok(silent_path.clone()),
    )
    .await;
    assert_eq!(silent_result.err().unwrap(), "historyRetranscribeSilentAudio");
    assert!(silent_transcription.pcm().is_empty());
    assert_eq!(silent_backend.list_history().unwrap(), [silent_entry]);

    // Low-energy ambient clicks still let ASR attempt recovery, and classify an
    // empty result as silent audio rather than blaming the ASR provider.
    let noise_dir = root.join("low_noise");
    let noise_transcription = Arc::new(FixtureTranscriptionEngine::successful("", 100));
    let mut noise_deps = BackendDependencies::unsupported();
    noise_deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    noise_deps.services.configure_auxiliary_runtime(
        silent_polisher.clone(),
        noise_transcription.clone(),
    );
    let noise_backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: noise_dir.clone(),
            ..Default::default()
        },
        noise_deps,
    )
    .unwrap();
    let noise_id = uuid::Uuid::new_v4().to_string();
    let noise_entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": noise_id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
        "finalText": "", "mode": "structured", "insertStatus": "failed",
        "errorCode": "emptyTranscript", "durationMs": 1400, "hasAudioRecording": true,
        "asrProvider": "volcengine", "pipelineMode": "traditional"
    }))
    .unwrap();
    noise_backend.append_history(noise_entry.clone(), 0, None).unwrap();
    let mut noise_pcm = vec![0u8; 3200];
    noise_pcm[0..2].copy_from_slice(&500i16.to_le_bytes());
    let noise_wav = openless_core::audio::encode_dictation_wav(&noise_pcm).unwrap();
    let noise_path = noise_dir.join("noise.wav");
    std::fs::write(&noise_path, &noise_wav).unwrap();
    let noise_result = command::retranscribe_recording_with_path(
        &noise_backend,
        noise_id,
        |_| Ok(noise_path.clone()),
    )
    .await;
    assert_eq!(noise_result.err().unwrap(), "historyRetranscribeSilentAudio");
    assert_eq!(noise_transcription.pcm(), noise_pcm);

    std::fs::remove_dir_all(root).unwrap();
}
