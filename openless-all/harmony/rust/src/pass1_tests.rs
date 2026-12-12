use super::*;

fn fixture() -> (Host, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "harmony-pass1-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = build_host(root.join("data"), root.join("cache"), runtime).unwrap();
    (host, root)
}

#[test]
fn concurrent_settings_reads_and_acks_pair_the_document_with_its_revision() {
    let (host, root) = fixture();
    let (initial, base) = host.backend.settings_snapshot();
    let original = initial.harmony_system_speech_enabled;
    let check = |snapshot: &Value| {
        let step = snapshot["revision"].as_u64().unwrap() - base;
        assert_eq!(
            snapshot["preferences"]["harmonySystemSpeechEnabled"],
            original ^ (step % 2 == 1)
        );
    };
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            for _ in 0..100 {
                check(&dispatch(&host, "get_settings_snapshot", json!({})).unwrap());
            }
        });
        for step in 0..12 {
            let saved = dispatch(
                &host,
                "update_setting_fields",
                json!({
                    "expectedRevision": base + step,
                    "edits": {"/harmonySystemSpeechEnabled": original ^ (step % 2 == 0)}
                }),
            )
            .unwrap();
            assert_eq!(saved["revision"], base + step + 1);
            check(&saved);
        }
        reader.join().unwrap();
    });
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn multimodal_patch_disables_system_speech_in_the_same_revision_and_survives_restart() {
    let (host, root) = fixture();
    let before = host.backend.snapshot().preferences_revision;
    let saved = dispatch(
        &host,
        "update_setting_fields",
        json!({
            "expectedRevision": before,
            "edits": {"/pipelineMode":"multimodal", "/multimodalPipelineEnabled":true}
        }),
    )
    .unwrap();
    assert_eq!(saved["preferences"]["harmonySystemSpeechEnabled"], false);
    assert!(dispatch(
        &host,
        "update_setting_fields",
        json!({
            "expectedRevision": before, "edits": {"/harmonySystemSpeechEnabled":true}
        })
    )
    .is_err());
    assert!(!host.backend.get_preferences().harmony_system_speech_enabled);
    let reopened = build_host(root.join("data"), root.join("cache"), host.runtime.clone()).unwrap();
    assert!(
        !reopened
            .backend
            .get_preferences()
            .harmony_system_speech_enabled
    );
    drop(reopened);
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selecting_omni_disables_system_speech_but_failed_selection_does_not() {
    let (host, root) = fixture();
    let id = dispatch(
        &host,
        "create_channel",
        json!({"kind":"omni", "providerType":"gemini", "name":"Pass 1"}),
    )
    .unwrap()["id"]
        .clone();
    dispatch(
        &host,
        "set_channel_enabled",
        json!({"kind":"omni", "id":id, "enabled":false}),
    )
    .unwrap();
    assert!(dispatch(&host, "set_active_omni_provider", json!({"provider":id})).is_err());
    assert!(host.backend.get_preferences().harmony_system_speech_enabled);
    dispatch(
        &host,
        "set_channel_enabled",
        json!({"kind":"omni", "id":id, "enabled":true}),
    )
    .unwrap();
    dispatch(&host, "set_active_omni_provider", json!({"provider":id})).unwrap();
    assert!(!host.backend.get_preferences().harmony_system_speech_enabled);
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn external_transcription_dispatch_persists_core_corrections_without_asr_credentials() {
    let (host, root) = fixture();
    host.backend
        .activate_style_pack(openless_core::style_packs::builtin_style_pack_id(
            openless_core::PolishMode::Raw,
        ))
        .unwrap();
    host.backend
        .add_correction_rule("扣的".into(), "Codex".into())
        .unwrap();
    let result = dispatch(
        &host,
        "complete_external_transcription",
        json!({"text":"扣的"}),
    )
    .unwrap();
    assert_eq!(result["rawText"], "Codex");
    assert_eq!(result["polishedText"], "Codex");
    assert_eq!(host.backend.list_history().unwrap().len(), 1);
    assert_eq!(
        host.backend.list_history().unwrap()[0]
            .asr_transcript
            .as_deref(),
        Some("扣的")
    );
    assert!(dispatch(&host, "complete_external_transcription", json!({"text":""})).is_err());
    dispatch(
        &host,
        "update_setting_fields",
        json!({"edits": {
            "/translationTargetLanguage":"English", "/workingLanguages":["简体中文"]
        }}),
    )
    .unwrap();
    // Harmony's configured translation target enters Core even for system ASR.
    // Missing LLM credentials preserve recognition and mark the history failure.
    let translated = dispatch(
        &host,
        "complete_external_transcription",
        json!({"text":"保留原文"}),
    )
    .unwrap();
    assert_eq!(translated["polishedText"], "保留原文");
    assert!(host.backend.list_history().unwrap().iter().any(
        |entry| entry.translation_active && entry.error_code.as_deref() == Some("polishFailed")
    ));
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pending_corrections_dispatch_reads_the_ephemeral_core_queue() {
    let (host, root) = fixture();
    assert_eq!(
        dispatch(&host, "pending_corrections", json!({})).unwrap(),
        json!([])
    );
    host.backend
        .queue_pending_correction("错词".into(), "正确词".into())
        .unwrap();
    let pending = dispatch(&host, "pending_corrections", json!({})).unwrap();
    assert_eq!(pending[0]["pattern"], "错词");
    dispatch(
        &host,
        "reject_pending_correction",
        json!({"id":pending[0]["id"]}),
    )
    .unwrap();
    assert_eq!(
        dispatch(&host, "pending_corrections", json!({})).unwrap(),
        json!([])
    );
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}
