use openless_core::{BackendConfig, BackendDependencies, InMemoryCredentialStore, OpenLessBackend};
use openless_mobile_sync::{handles, invoke, COMMANDS};
use serde_json::{json, Value};
use std::sync::Arc;

const EXPECTED: &[&str] = &[
    "syncStatus",
    "syncCancel",
    "syncConfigureOfficial",
    "syncConfigureCustomWebdav",
    "syncProbeWebdav",
    "syncCreateVault",
    "syncPairingRequest",
    "syncApproveDevice",
    "syncDeviceReceipt",
    "syncEnrollDevice",
    "syncRecoverWithPhrase",
    "syncUnlock",
    "syncLock",
    "syncChangeLocalPassphrase",
    "syncListDevices",
    "syncRevokeDevice",
    "syncRotateKeys",
    "syncSetScopes",
    "syncNow",
    "syncCheckpoint",
    "syncCollectGarbage",
    "syncListConflicts",
    "syncResolveConflict",
    "syncDisconnect",
    "githubAuthStatus",
    "githubStartDeviceFlow",
    "githubPollDeviceFlow",
    "githubCancelDeviceFlow",
    "signOutAccount",
    "localSyncRecoveryStatus",
    "localSyncRecoveryReport",
    "retryLocalRecovery",
    "retryLocalSyncRecovery",
    "quarantineLocalSyncRecovery",
    "acceptQuarantinedLocalState",
    "inspectQuarantinedSyncRecovery",
];

fn backend(root: &tempfile::TempDir) -> OpenLessBackend {
    openless_adapters_storage::filesystem::install();
    OpenLessBackend::new(
        BackendConfig {
            data_dir: root.path().join("data"),
            cache_dir: root.path().join("cache"),
            ..BackendConfig::default()
        },
        BackendDependencies {
            mobile_product_whitelist: true,
            credential_store: Arc::new(InMemoryCredentialStore::default()),
            ..BackendDependencies::unsupported()
        },
    )
    .unwrap()
}

#[test]
fn enumerates_exactly_the_native_mobile_sync_commands() {
    assert_eq!(COMMANDS, EXPECTED);
    for command in EXPECTED {
        assert!(handles(command), "{command}");
    }
    for command in [
        "",
        "sync_status",
        "syncstatus",
        "read_credential",
        "__drain_sync_events",
    ] {
        assert!(!handles(command), "{command}");
    }
}

#[tokio::test]
async fn rejects_unknown_commands_and_malformed_arguments() {
    let root = tempfile::tempdir().unwrap();
    let backend = backend(&root);
    for (command, args, expected) in [
        ("sync_status", json!({}), "unknown_operation"),
        ("syncStatus", Value::Null, "invalid_arguments"),
        ("syncStatus", json!([]), "invalid_arguments"),
        ("syncUnlock", json!({}), "invalid_arguments"),
        (
            "syncUnlock",
            json!({"passphrase": false}),
            "invalid_arguments",
        ),
        (
            "syncCreateVault",
            json!({"passphrase": true}),
            "invalid_arguments",
        ),
        ("syncSetScopes", json!({"scopes": "Core"}), "invalid_scopes"),
        ("syncDisconnect", json!({}), "local_only_required"),
        (
            "syncDisconnect",
            json!({"clearLocalSyncStateOnly": "true"}),
            "local_only_required",
        ),
    ] {
        assert_eq!(
            invoke(&backend, command, args).await.unwrap_err(),
            expected,
            "{command}"
        );
    }
}

#[tokio::test]
async fn conflict_resolution_requires_reviewed_versions_and_an_explicit_choice() {
    let root = tempfile::tempdir().unwrap();
    let backend = backend(&root);
    for (args, expected) in [
        (
            json!({"conflictId": "conflict", "reviewedVersions": [null, "v1"]}),
            "missing_choice",
        ),
        (
            json!({"conflictId": "conflict", "choice": null}),
            "invalid_versions",
        ),
        (
            json!({"conflictId": "conflict", "reviewedVersions": [false], "choice": null}),
            "invalid_versions",
        ),
        (
            json!({"conflictId": "conflict", "reviewedVersions": [null, "v1"], "choice": false}),
            "invalid_arguments",
        ),
        // An explicit null becomes a deletion choice and reaches the unconfigured Core.
        (
            json!({"conflictId": "conflict", "reviewedVersions": [null, "v1"], "choice": null}),
            "vault_required",
        ),
    ] {
        assert_eq!(
            invoke(&backend, "syncResolveConflict", args.clone())
                .await
                .unwrap_err(),
            expected,
            "{args}"
        );
    }
}

#[tokio::test]
async fn dispatches_status_and_the_offline_recovery_aliases() {
    let root = tempfile::tempdir().unwrap();
    let backend = backend(&root);
    let status = invoke(&backend, "syncStatus", json!({})).await.unwrap();
    assert_eq!(status["mode"], "Disabled");
    assert_eq!(status["state"], "Unconfigured");

    let recovery = invoke(&backend, "localSyncRecoveryReport", json!({}))
        .await
        .unwrap();
    for command in [
        "localSyncRecoveryStatus",
        "retryLocalRecovery",
        "retryLocalSyncRecovery",
    ] {
        assert_eq!(
            invoke(&backend, command, json!({})).await.unwrap(),
            recovery,
            "{command}"
        );
    }
}
