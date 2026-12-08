use super::*;
use serde_json::json;

#[test]
fn model_editor_channel_fields_restore_from_assets_without_leaking_into_metadata() {
    let root = std::env::temp_dir().join(format!(
        "harmony-model-editor-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = crate::build_host(root.clone(), root.join("cache"), runtime.clone()).unwrap();
    let id = crate::dispatch(
        &host,
        "create_channel",
        json!({
            "kind":"llm", "providerType":"lmstudio", "name":"LAN LM Studio"
        }),
    )
    .unwrap()
    .as_str()
    .unwrap()
    .to_owned();
    crate::dispatch(&host, "set_active_llm_provider", json!({"provider":id})).unwrap();
    assert_eq!(
        crate::dispatch(&host, "get_credentials", json!({})).unwrap()["llmConfigured"],
        false
    );
    let fields = [
        ("ark.endpoint", "http://192.168.1.2:1234/v1"),
        ("ark.model_id", "local-qwen3"),
    ];
    for (account, value) in fields {
        crate::dispatch(
            &host,
            "set_credential",
            json!({"provider":id,"account":account,"value":value}),
        )
        .unwrap();
    }
    assert_eq!(
        crate::dispatch(&host, "get_credentials", json!({})).unwrap()["llmConfigured"],
        true,
        "LM Studio needs endpoint/model but no API key"
    );
    let snapshot = crate::dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
    crate::dispatch(
        &host,
        "update_setting_fields",
        json!({
            "expectedRevision":snapshot["revision"], "edits":{"/harmonySystemSpeechEnabled":false}
        }),
    )
    .unwrap();
    let metadata = std::fs::read_to_string(root.join("channels.json")).unwrap();
    assert!(metadata.contains("LAN LM Studio"));
    assert!(!metadata.contains("local-qwen3"));
    assert!(!metadata.contains("192.168.1.2"));
    host.runtime.block_on(host.backend.shutdown()).unwrap();
    drop(host);

    let restored = crate::build_host(root.clone(), root.join("cache"), runtime).unwrap();
    let channels = crate::dispatch(&restored, "list_channels", json!({"kind":"llm"})).unwrap();
    assert!(channels
        .as_array()
        .unwrap()
        .iter()
        .any(|channel| channel["id"] == id && channel["providerType"] == "lmstudio"));
    // Simulate HarmonyApi.restoreCredentials hydrating the independent system Asset vault.
    for (account, value) in fields {
        crate::dispatch(
            &restored,
            "__hydrate_credential",
            json!({"provider":id,"account":account,"value":value}),
        )
        .unwrap();
        assert_eq!(
            crate::dispatch(
                &restored,
                "read_credential",
                json!({"provider":id,"account":account})
            )
            .unwrap(),
            value
        );
    }
    let status = crate::dispatch(&restored, "get_credentials", json!({})).unwrap();
    assert_eq!(status["activeLlmProvider"], id);
    assert_eq!(status["llmConfigured"], true);
    assert_eq!(
        crate::dispatch(&restored, "get_settings_snapshot", json!({})).unwrap()["preferences"]
            ["harmonySystemSpeechEnabled"],
        false
    );
    crate::dispatch(&restored, "delete_channel", json!({"kind":"llm","id":id})).unwrap();
    assert!(
        !crate::dispatch(&restored, "list_channels", json!({"kind":"llm"}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|channel| channel["id"] == id)
    );
    restored
        .runtime
        .block_on(restored.backend.shutdown())
        .unwrap();
    drop(restored);
    std::fs::remove_dir_all(root).unwrap();
}
