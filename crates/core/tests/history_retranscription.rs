use openless_core::history_retranscription::retranscribe_recording;
use openless_core::testing::{FixtureTextPolisher, FixtureTranscriptionEngine};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, DictationSession,
    InMemoryCredentialStore, OpenLessBackend,
};
use std::sync::Arc;

#[tokio::test]
async fn history_command_decodes_audio_repairs_legacy_empty_failure_and_preserves_errors() {
    openless_adapters_storage::filesystem::install();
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
        std::fs::create_dir_all(dir.join("recordings")).unwrap();
        let path = dir.join("recordings").join(format!("{id}.wav"));
        if outcome != "missing" {
            std::fs::write(&path, &wav).unwrap();
        }
        let result = retranscribe_recording(&backend, id.clone()).await;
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

    // Pure digital zeros (no input signal entered the pipeline) short-circuit
    // before ASR and report `historyRetranscribeCaptureFiltered`.
    let zero_dir = root.join("all_zeros");
    let zero_transcription = Arc::new(FixtureTranscriptionEngine::successful(
        "should not run",
        100,
    ));
    let zero_polisher = Arc::new(FixtureTextPolisher::successful("must not polish"));
    let mut zero_deps = BackendDependencies::unsupported();
    zero_deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    zero_deps
        .services
        .configure_auxiliary_runtime(zero_polisher.clone(), zero_transcription.clone());
    let zero_backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: zero_dir.clone(),
            ..Default::default()
        },
        zero_deps,
    )
    .unwrap();
    let zero_id = uuid::Uuid::new_v4().to_string();
    let zero_entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": zero_id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
        "finalText": "", "mode": "structured", "insertStatus": "failed",
        "errorCode": "emptyTranscript", "durationMs": 1400, "hasAudioRecording": true,
        "asrProvider": "volcengine", "pipelineMode": "traditional"
    }))
    .unwrap();
    zero_backend
        .append_history(zero_entry.clone(), 0, None)
        .unwrap();
    let zero_pcm = vec![0u8; 3200];
    let zero_wav = openless_core::audio::encode_dictation_wav(&zero_pcm).unwrap();
    std::fs::create_dir_all(zero_dir.join("recordings")).unwrap();
    let zero_path = zero_dir.join("recordings").join(format!("{zero_id}.wav"));
    std::fs::write(&zero_path, &zero_wav).unwrap();
    let zero_result = retranscribe_recording(&zero_backend, zero_id).await;
    assert_eq!(
        zero_result.err().unwrap(),
        "historyRetranscribeCaptureFiltered"
    );
    assert!(zero_transcription.pcm().is_empty());
    assert_eq!(zero_backend.list_history().unwrap(), [zero_entry]);

    // Heavily gated non-zero captures (e.g. macOS Voice Isolation crushing speech
    // to small fragments surrounded by zeros) still reach ASR and, if empty,
    // surface `historyRetranscribeCaptureFiltered` instead of blaming user silence.
    let gated_dir = root.join("gated");
    let gated_transcription = Arc::new(FixtureTranscriptionEngine::successful("", 100));
    let mut gated_deps = BackendDependencies::unsupported();
    gated_deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    gated_deps
        .services
        .configure_auxiliary_runtime(zero_polisher.clone(), gated_transcription.clone());
    let gated_backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: gated_dir.clone(),
            ..Default::default()
        },
        gated_deps,
    )
    .unwrap();
    let gated_id = uuid::Uuid::new_v4().to_string();
    let gated_entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": gated_id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
        "finalText": "", "mode": "structured", "insertStatus": "failed",
        "errorCode": "emptyTranscript", "durationMs": 1400, "hasAudioRecording": true,
        "asrProvider": "volcengine", "pipelineMode": "traditional"
    }))
    .unwrap();
    gated_backend
        .append_history(gated_entry.clone(), 0, None)
        .unwrap();
    let mut gated_pcm = vec![0u8; 3200];
    gated_pcm[0..2].copy_from_slice(&500i16.to_le_bytes());
    let gated_wav = openless_core::audio::encode_dictation_wav(&gated_pcm).unwrap();
    std::fs::create_dir_all(gated_dir.join("recordings")).unwrap();
    let gated_path = gated_dir.join("recordings").join(format!("{gated_id}.wav"));
    std::fs::write(&gated_path, &gated_wav).unwrap();
    let gated_result = retranscribe_recording(&gated_backend, gated_id).await;
    assert_eq!(
        gated_result.err().unwrap(),
        "historyRetranscribeCaptureFiltered"
    );
    assert_eq!(gated_transcription.pcm(), gated_pcm);

    // Long attenuated speech bursts (>=250ms, >=5% non-zero, low peak) receive
    // bounded adaptive gain on ASR retry while preserving the WAV file on disk.
    let boosted_dir = root.join("boosted");
    let boosted_transcription = Arc::new(FixtureTranscriptionEngine::successful(
        "restored speech",
        100,
    ));
    let mut boosted_deps = BackendDependencies::unsupported();
    boosted_deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    boosted_deps
        .services
        .configure_auxiliary_runtime(zero_polisher.clone(), boosted_transcription.clone());
    let boosted_backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: boosted_dir.clone(),
            ..Default::default()
        },
        boosted_deps,
    )
    .unwrap();
    let boosted_id = uuid::Uuid::new_v4().to_string();
    let boosted_entry: DictationSession = serde_json::from_value(serde_json::json!({
        "id": boosted_id, "createdAt": "2026-11-23T04:28:16Z", "rawTranscript": "",
        "finalText": "", "mode": "structured", "insertStatus": "failed",
        "errorCode": "emptyTranscript", "durationMs": 500, "hasAudioRecording": true,
        "asrProvider": "volcengine", "pipelineMode": "traditional"
    }))
    .unwrap();
    boosted_backend
        .append_history(boosted_entry, 0, None)
        .unwrap();
    let mut boosted_pcm = vec![0u8; 8_000];
    for i in 0..400 {
        boosted_pcm[i * 2..i * 2 + 2].copy_from_slice(&500i16.to_le_bytes());
    }
    let boosted_wav = openless_core::audio::encode_dictation_wav(&boosted_pcm).unwrap();
    std::fs::create_dir_all(boosted_dir.join("recordings")).unwrap();
    let boosted_path = boosted_dir
        .join("recordings")
        .join(format!("{boosted_id}.wav"));
    std::fs::write(&boosted_path, &boosted_wav).unwrap();
    let boosted_result = retranscribe_recording(&boosted_backend, boosted_id)
        .await
        .unwrap();
    assert_eq!(boosted_result.text, "restored speech");
    let sent_samples: Vec<i16> = boosted_transcription
        .pcm()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| i16::from_le_bytes(*p))
        .collect();
    assert_eq!(sent_samples[0], 12_000);
    assert_eq!(std::fs::read(&boosted_path).unwrap(), boosted_wav);

    std::fs::remove_dir_all(root).unwrap();
}
