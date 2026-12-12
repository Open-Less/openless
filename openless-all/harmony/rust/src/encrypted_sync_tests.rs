//! Exercises the production host's actual SQLite/credential/journal restore
//! adapter. The Core service tests separately exercise HTTP + E2EE conflicts.
use super::*;

#[test]
fn production_restore_preserves_remote_channel_orders_and_sparse_defaults() {
    use openless_core::cloud_sync_e2ee_documents::{DocumentKind, LogicalDocument, Revision};
    use openless_core::local_migration_bundle::{decode_bundle, export_validated_bundle};
    let root = std::env::temp_dir().join(format!("harmony-remote-orders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data"); let cache = root.join("cache");
    std::fs::create_dir_all(&data).unwrap(); std::fs::create_dir_all(&cache).unwrap();
    let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = crate::build_unstarted_host(data, cache, runtime.clone()).unwrap();
    crate::dispatch(&host, "__credentials_ready", json!({})).unwrap();
    let password = BundlePassword::new("FixtureOpenLess!2684").unwrap();
    let options = || BundleExportOptions {
        mode: BundleMode::PersonalMigration, credential_policy: CredentialPolicy::PasswordEncrypted,
        password: Some(password.clone()), ..BundleExportOptions::default()
    };
    let base = runtime.block_on(host.backend.export_local_migration_bundle(options())).unwrap();
    let decoded = decode_bundle(&base.bytes, Some(&password), Revision::new(0)).unwrap();
    let mut set = decoded.documents.documents().clone();
    set.documents.retain(|doc| !matches!(doc.kind, DocumentKind::Channels | DocumentKind::ProviderCredentials));
    for (id, order, enabled, active) in [("disabled", 2, false, false), ("enabled", 17, true, true)] {
        for namespace in ["asr", "llm"] {
            set.documents.push(LogicalDocument { id: format!("{namespace}:{id}"), kind: DocumentKind::Channels, schema_version: 1,
                value: json!({"id":id,"namespace":namespace,"providerType":"openai","name":id,"enabled":enabled,"order":order,"active":active}) });
            set.documents.push(LogicalDocument { id: format!("{namespace}:{id}"), kind: DocumentKind::ProviderCredentials, schema_version: 1,
                value: json!({"channelId":id,"namespace":namespace,"accounts":{}}) });
        }
    }
    set.documents.iter_mut().find(|doc| doc.kind == DocumentKind::Preferences && doc.id == "styleSystemPrompts").unwrap().value = json!({});
    let validated = openless_core::cloud_sync_e2ee_documents::validate_sync_documents(set, Revision::new(0)).unwrap();
    let incoming = export_validated_bundle(&validated, options()).unwrap();
    let preview = runtime.block_on(host.backend.preview_local_migration_bundle(&incoming.bytes, Some(password.clone()), RestoreMode::Replace)).unwrap();
    let choices: Vec<_> = preview.conflicts.iter().map(|conflict| openless_core::cloud_sync_e2ee_documents::ConflictChoice {
        conflict_id: conflict.conflict_id.clone(), side: openless_core::cloud_sync_e2ee_documents::ConflictSide::Remote,
    }).collect();
    runtime.block_on(host.backend.import_local_migration_bundle(&incoming.bytes, Some(password.clone()), RestoreMode::Replace,
        &choices, Some(preview.observed_generation), preview.observed_android_revision)).unwrap();
    let result = runtime.block_on(host.backend.export_local_migration_bundle(options())).unwrap();
    let exported = decode_bundle(&result.bytes, Some(&password), Revision::new(0)).unwrap();
    let channels: Vec<_> = exported.documents.documents().documents.iter().filter(|doc| doc.kind == DocumentKind::Channels).collect();
    assert_eq!(channels.len(), 4);
    for channel in channels {
        assert_eq!(channel.value["order"], if channel.value["id"] == "disabled" { 2 } else { 17 });
        assert_eq!(channel.value["configuration"], json!({}));
    }
    assert_eq!(dispatch(&host, "cloud_sync_e2ee_status", &json!({})).unwrap()["recoveryRequired"], false);
    runtime.block_on(host.backend.shutdown()).unwrap(); drop(host);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn untouched_host_round_trips_default_preferences() {
    let root = std::env::temp_dir().join(format!("harmony-default-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data"); let cache = root.join("cache");
    std::fs::create_dir_all(&data).unwrap(); std::fs::create_dir_all(&cache).unwrap();
    let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = crate::build_unstarted_host(data, cache, runtime.clone()).unwrap();
    crate::dispatch(&host, "__credentials_ready", json!({})).unwrap();
    let password = BundlePassword::new("FixtureOpenLess!2684").unwrap();
    let bundle = runtime.block_on(host.backend.export_local_migration_bundle(BundleExportOptions {
        mode: BundleMode::PersonalMigration, credential_policy: CredentialPolicy::PasswordEncrypted,
        password: Some(password.clone()), ..BundleExportOptions::default()
    })).unwrap();
    let preview = runtime.block_on(host.backend.preview_local_migration_bundle(&bundle.bytes, Some(password.clone()), RestoreMode::Replace)).unwrap();
    runtime.block_on(host.backend.import_local_migration_bundle(&bundle.bytes, Some(password), RestoreMode::Replace, &[], Some(preview.observed_generation), preview.observed_android_revision)).unwrap();
    runtime.block_on(host.backend.shutdown()).unwrap(); drop(host);
    let _ = std::fs::remove_dir_all(root);
}
use openless_core::local_migration_bundle::{
    BundleExportOptions, BundleMode, BundlePassword, CredentialPolicy, RestoreMode,
};

#[test]
fn production_host_reopens_after_last_sync_gate_owner_is_dropped() {
    let root = std::env::temp_dir().join(format!("harmony-gate-reopen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let cache = root.join("cache");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = crate::build_unstarted_host(data.clone(), cache.clone(), runtime.clone()).unwrap();
    let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&data).unwrap();
    let previous_gate = std::sync::Arc::downgrade(&gate);
    drop(gate);
    drop(host);
    assert!(previous_gate.upgrade().is_none(), "no old gate owner may mask the cold boot");
    let cold = crate::build_unstarted_host(data, cache, runtime).unwrap();
    drop(cold);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn production_host_binds_restore_effects_before_start_and_applies_real_journal() {
    let root = std::env::temp_dir().join(format!(
        "harmony-restore-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let data = root.join("data");
    let cache = root.join("cache");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = crate::build_unstarted_host(data.clone(), cache.clone(), runtime.clone()).unwrap();
    crate::dispatch(&host, "__credentials_ready", json!({})).unwrap();
    let set_language = |language: &str| {
        let settings = crate::dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
        crate::dispatch(
            &host,
            "update_setting_fields",
            json!({
                "expectedRevision":settings["revision"],
                "edits":{"/translationTargetLanguage":language}
            }),
        )
        .unwrap();
    };
    set_language("日本語");
    let channel = crate::dispatch(
        &host,
        "create_channel",
        json!({
            "kind":"llm", "providerType":"openai", "name":"Restore fixture"
        }),
    )
    .unwrap();
    let channel_id = channel.as_str().unwrap();
    crate::dispatch(
        &host,
        "set_credential",
        json!({
            "account":"ark.api_key", "provider":channel_id, "value":"cloud-provider-canary"
        }),
    )
    .unwrap();
    let password = BundlePassword::new("FixtureOpenLess!2684").unwrap();
    let bundle = runtime
        .block_on(
            host.backend
                .export_local_migration_bundle(BundleExportOptions {
                    mode: BundleMode::PersonalMigration,
                    credential_policy: CredentialPolicy::PasswordEncrypted,
                    password: Some(password.clone()),
                    ..BundleExportOptions::default()
                }),
        )
        .unwrap();
    set_language("English");
    crate::dispatch(
        &host,
        "set_credential",
        json!({
            "account":"ark.api_key", "provider":channel_id, "value":"local-provider-canary"
        }),
    )
    .unwrap();
    let preview = runtime
        .block_on(host.backend.preview_local_migration_bundle(
            &bundle.bytes,
            Some(password.clone()),
            RestoreMode::Replace,
        ))
        .unwrap();
    let stale = runtime
        .block_on(host.backend.import_local_migration_bundle(
            &bundle.bytes,
            Some(password.clone()),
            RestoreMode::Replace,
            &[],
            Some(openless_core::cloud_sync_e2ee_documents::Revision::new(
                preview.observed_generation.get() + 1,
            )),
            preview.observed_android_revision.clone(),
        ))
        .unwrap_err();
    assert_eq!(stale.message, "migration_bundle_stale_preview");
    let choices: Vec<_> = preview
        .conflicts
        .iter()
        .map(
            |conflict| openless_core::cloud_sync_e2ee_documents::ConflictChoice {
                conflict_id: conflict.conflict_id.clone(),
                side: openless_core::cloud_sync_e2ee_documents::ConflictSide::Remote,
            },
        )
        .collect();
    runtime
        .block_on(host.backend.import_local_migration_bundle(
            &bundle.bytes,
            Some(password),
            RestoreMode::Replace,
            &choices,
            Some(preview.observed_generation),
            preview.observed_android_revision,
        ))
        .expect(
            "the real host must not reject restore as Unsupported due to a missing effects hook",
        );
    let settings = crate::dispatch(&host, "get_settings_snapshot", json!({})).unwrap();
    assert_eq!(
        settings["preferences"]["translationTargetLanguage"],
        "日本語"
    );
    assert_eq!(
        dispatch(&host, "cloud_sync_e2ee_status", &json!({})).unwrap()["recoveryRequired"],
        false
    );
    assert_eq!(
        crate::dispatch(
            &host,
            "read_credential",
            json!({
                "account":"ark.api_key", "provider":channel_id
            })
        )
        .unwrap(),
        "cloud-provider-canary"
    );
    let restored_writes = host.credentials.dirty_records().unwrap();
    assert!(
        restored_writes
            .as_array()
            .unwrap()
            .iter()
            .any(|record| record["account"] == "ark.api_key"
                && record["value"] == "cloud-provider-canary"),
        "restored provider key must be queued for ArkTS Asset persistence"
    );
    // Recovery has released the exclusive fence; ordinary settings writes work.
    set_language("");
    let writes = host.credentials.dirty_records().unwrap();
    runtime.block_on(host.backend.shutdown()).unwrap();
    drop(host);
    // Finish all old background tasks so the cold boot cannot accidentally reuse
    // a still-live sync write gate from the previous backend.
    drop(runtime);
    let runtime = std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap());
    let cold = crate::build_unstarted_host(data, cache, runtime.clone()).unwrap();
    for record in writes
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["value"].is_string())
    {
        crate::dispatch(&cold, "__hydrate_credential", record.clone()).unwrap();
    }
    crate::dispatch(&cold, "__credentials_ready", json!({})).unwrap();
    assert_eq!(
        crate::dispatch(&cold, "get_settings_snapshot", json!({})).unwrap()["preferences"]
            ["translationTargetLanguage"],
        ""
    );
    assert_eq!(
        dispatch(&cold, "cloud_sync_e2ee_status", &json!({})).unwrap()["recoveryRequired"],
        false
    );
    assert_eq!(
        crate::dispatch(
            &cold,
            "read_credential",
            json!({
                "account":"ark.api_key", "provider":channel_id
            })
        )
        .unwrap(),
        "cloud-provider-canary"
    );
    runtime.block_on(cold.backend.shutdown()).unwrap();
    drop(cold);
    let _ = std::fs::remove_dir_all(root);
}
