use super::*;
fn host(directory: &std::path::Path) -> crate::Host {
    let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
    let backend = Arc::new(
        OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: directory.to_owned(),
                ..Default::default()
            },
            openless_core::BackendDependencies::unsupported(),
        )
        .unwrap(),
    );
    runtime.block_on(backend.start()).unwrap();
    let ask = Arc::new(AskHost::new(backend.clone()));
    crate::Host {
        headless: true,
        shutdown: Default::default(),
        backend: Some(backend),
        runtime: Some(runtime),
        ask: Some(ask),
        settings_runtime: None,
        cloud_sync_status_cache: Default::default(),
        shortcut_recording_active: Default::default(),
        host_events: tokio::sync::mpsc::channel(32).0,
        selection_preview_pending: Default::default(),
        voice_edit: Default::default(),
        text_access: Default::default(),
        insertion_priority: Default::default(),
        overlay_priority: Default::default(),
        active_app_priority: Default::default(),
        selection_priority: Default::default(),
        global_shortcuts: Default::default(),
        x11_hotkeys_active: Default::default(),
        mic_monitor: Default::default(),
    }
}
#[test]
fn commands_use_standalone_sessions_and_reject_stale_ids() {
    let directory = tempfile::tempdir().unwrap();
    let host = host(directory.path());
    let call = |command, args: Value| dispatch(&host, command, &args).unwrap();
    call("ask_window_open", json!({})).unwrap();
    let id = call("ask_current", json!({})).unwrap()["conversationId"].clone();
    let snapshot = call("ask_snapshot", json!({"conversationId":id})).unwrap();
    assert_eq!(snapshot["turns"], json!([]));
    assert_eq!(snapshot["sequence"], 0);
    let next = call("ask_new_conversation", json!({})).unwrap()["conversationId"].clone();
    assert_ne!(id, next);
    assert!(call("ask_snapshot", json!({"conversationId":id})).is_err());
    assert!(call(
        "ask_events",
        json!({"conversationId":next,"afterSequence":0})
    )
    .unwrap()["events"]
        .is_array());
    host.ask.as_ref().unwrap().revoke();
    assert!(call("ask_snapshot", json!({"conversationId":next})).is_err());
}
#[test]
fn manual_reference_is_transient_and_revocation_erases_it() {
    let directory = tempfile::tempdir().unwrap();
    let host = host(directory.path());
    let ask = host.ask.as_ref().unwrap();
    let id = ask.open(false).unwrap();
    let result = ask
        .command(
            &host,
            "ask_set_turn_reference",
            &json!({"conversationId":id,"text":"private quotation"}),
        )
        .unwrap();
    let next: Uuid = serde_json::from_value(result["conversationId"].clone()).unwrap();
    assert_ne!(id, next);
    assert!(ask.service.current_is_transient());
    assert_eq!(
        ask.context.reference_snapshot(next).unwrap()["text"].as_str(),
        Some("private quotation")
    );
    assert!(ask.context.reference_snapshot(id).is_none());
    ask.command(
        &host,
        "ask_revoke_turn_reference",
        &json!({"conversationId":next}),
    )
    .unwrap();
    assert!(ask.context.reference_snapshot(next).is_none());
    assert!(ask.registry.scope(&next.to_string()).is_err());
}
#[test]
fn native_close_command_revokes_unsaved_and_reference_sessions_before_hide() {
    for reference in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let host = host(directory.path());
        let ask = host.ask.as_ref().unwrap();
        assert!(
            !host
                .backend
                .as_ref()
                .unwrap()
                .get_preferences()
                .qa_save_history
        );
        let mut id = ask.open(false).unwrap();
        if reference {
            let result = ask
                .command(
                    &host,
                    "ask_set_turn_reference",
                    &json!({"conversationId":id,"text":"sensitive native-close quotation"}),
                )
                .unwrap();
            id = serde_json::from_value(result["conversationId"].clone()).unwrap();
            assert!(ask.context.reference_snapshot(id).is_some());
        }
        ask.command(&host, "ask_window_hide", &json!({})).unwrap();
        assert!(ask.context.reference_snapshot(id).is_none());
        assert!(ask.registry.scope(&id.to_string()).is_err());
        assert!(ask
            .command(&host, "ask_snapshot", &json!({"conversationId":id}))
            .is_err());
        let reopened = ask.open(false).unwrap();
        assert_ne!(id, reopened);
        assert_eq!(
            ask.command(&host, "ask_snapshot", &json!({"conversationId":reopened}))
                .unwrap()["turns"],
            json!([])
        );
    }
}
#[test]
fn permission_storage_and_unsupported_readers_never_report_false_grants() {
    let directory = tempfile::tempdir().unwrap();
    let host = host(directory.path());
    let ask = host.ask.as_ref().unwrap();
    assert_eq!(
        ask.command(&host, "ask_get_context_permission", &json!({}))
            .unwrap(),
        false
    );
    ask.command(
        &host,
        "ask_set_context_permission",
        &json!({"allowed":true}),
    )
    .unwrap();
    let reload = AskHost::new(host.backend.as_ref().unwrap().clone());
    assert!(reload.context.app_metadata_allowed());
    let denied = ask.command(&host,"ask_set_read_permissions",&json!({"permissions":{"browserTab":true,"browserSelection":true,"voiceHistory":false}})).unwrap_err();
    assert_eq!(denied.code, BackendErrorCode::Unsupported);
    assert_eq!(ask.context.read_permissions(), Permissions::default());
    std::fs::remove_file(directory.path().join("ask-app-context.json")).unwrap();
    std::fs::create_dir(directory.path().join("ask-app-context.json")).unwrap();
    assert!(ask
        .command(
            &host,
            "ask_set_context_permission",
            &json!({"allowed":false})
        )
        .is_err());
    assert!(!ask.context.app_metadata_allowed());
}
#[test]
fn unknown_command_and_invalid_arguments_are_not_successful_noops() {
    let directory = tempfile::tempdir().unwrap();
    let host = host(directory.path());
    let ask = host.ask.as_ref().unwrap();
    let id = ask.open(false).unwrap();
    assert_eq!(
        ask.command(&host, "ask_missing", &json!({"conversationId":id}))
            .unwrap_err()
            .code,
        BackendErrorCode::Unsupported
    );
    assert!(ask
        .command(&host, "ask_cancel", &json!({"conversationId":"bad"}))
        .is_err());
    assert!(dispatch(&host, "qa_get_snapshot", &json!({})).is_none());
}
