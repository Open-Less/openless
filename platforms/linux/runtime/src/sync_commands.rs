use base64::{engine::general_purpose::STANDARD, Engine};
use openless_core::{
    local_documents::ConflictChoice,
    local_migration_bundle::{BundleExportOptions, BundlePassword},
    BackendError, BackendErrorCode, OpenLessBackend,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};

pub(super) fn handles(command: &str) -> bool {
    command.starts_with("sync_")
        || command.starts_with("github_")
        || command.ends_with("_local_migration_bundle")
        || matches!(
            command,
            "sign_out_account"
                | "local_sync_recovery_status"
                | "local_sync_recovery_report"
                | "retry_local_recovery"
                | "retry_local_sync_recovery"
                | "quarantine_local_sync_recovery"
                | "accept_quarantined_local_state"
                | "inspect_quarantined_sync_recovery"
        )
}

// Never include the rejected value (password, recovery phrase, or signed JSON) in an error.
fn invalid(key: &str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, format!("Invalid {key}"))
}

fn arg<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T, BackendError> {
    T::deserialize(args.get(key).ok_or_else(|| invalid(key))?).map_err(|_| invalid(key))
}

fn optional(args: &Value, key: &str) -> Result<Option<String>, BackendError> {
    if args.get(key).is_none() {
        return Ok(None);
    }
    arg(args, key)
}

fn bundle_password(args: &Value) -> Result<Option<BundlePassword>, BackendError> {
    optional(args, "password")?
        .map(BundlePassword::new)
        .transpose()
        .map_err(|_| invalid("password"))
}

fn bundle_bytes(args: &Value) -> Result<Vec<u8>, BackendError> {
    let data = args
        .get("bytes")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("bytes"))?;
    STANDARD.decode(data).map_err(|_| invalid("bytes"))
}

fn reply(value: impl Serialize) -> Result<Value, BackendError> {
    serde_json::to_value(value)
        .map_err(|_| BackendError::new(BackendErrorCode::Internal, "Invalid response"))
}

pub(super) async fn execute(
    backend: &OpenLessBackend,
    command: &str,
    args: &Value,
) -> Result<Value, BackendError> {
    let string = |key: &str| arg::<String>(args, key);
    let passphrase = || optional(args, "passphrase");
    match command {
        "sync_status" => reply(backend.sync_status()?),
        "sync_ui_preferences_snapshot" => reply(backend.sync_ui_preferences_snapshot().await?),
        "sync_set_ui_preferences_checked" => {
            backend
                .sync_set_ui_preferences_checked(
                    string("locale")?,
                    string("fontScale")?,
                    optional(args, "expectedRevision")?,
                )
                .await?;
            Ok(Value::Null)
        }
        "sync_cancel" => reply(backend.sync_cancel()?),
        "sync_configure_official" => reply(
            backend
                .sync_configure_official(arg(args, "scopes")?)
                .await?,
        ),
        "sync_configure_custom_webdav" => reply(
            backend
                .sync_configure_custom_webdav(
                    string("url")?,
                    string("username")?,
                    string("password")?,
                    arg(args, "scopes")?,
                )
                .await?,
        ),
        "sync_probe_webdav" => reply(
            backend
                .sync_probe_webdav(string("url")?, string("username")?, string("password")?)
                .await?,
        ),
        "sync_create_vault" => reply(backend.sync_create_vault(passphrase()?).await?),
        "sync_pairing_request" => reply(
            backend
                .sync_pairing_request(string("vaultAddress")?, string("remotePin")?)
                .await?,
        ),
        "sync_approve_device" => reply(
            backend
                .sync_approve_device(string("requestJson")?, string("verifiedFingerprint")?)
                .await?,
        ),
        "sync_device_receipt" => reply(
            backend
                .sync_device_receipt(string("deviceFingerprint")?)
                .await?,
        ),
        "sync_enroll_device" => reply(
            backend
                .sync_enroll_device(string("receiptJson")?, passphrase()?)
                .await?,
        ),
        "sync_recover_with_phrase" => reply(
            backend
                .sync_recover_with_phrase(
                    string("recoveryPhrase")?,
                    optional(args, "receiptJson")?,
                    passphrase()?,
                )
                .await?,
        ),
        "sync_unlock" => reply(backend.sync_unlock(string("passphrase")?).await?),
        "sync_lock" => reply(backend.sync_lock().await?),
        "sync_change_local_passphrase" => reply(
            backend
                .sync_change_local_passphrase(optional(args, "old")?, optional(args, "new")?)
                .await?,
        ),
        "sync_list_devices" => reply(backend.sync_list_devices().await?),
        "sync_revoke_device" => reply(
            backend
                .sync_revoke_device(string("deviceFingerprint")?)
                .await?,
        ),
        "sync_rotate_keys" => reply(backend.sync_rotate_keys().await?),
        "sync_set_scopes" => {
            let status = backend.sync_set_scopes(arg(args, "scopes")?).await?;
            if status.device_id.is_some() && status.remote_pin.is_some() {
                return reply(backend.sync_now().await?);
            }
            reply(status)
        }
        "sync_now" => reply(backend.sync_now().await?),
        "sync_checkpoint" => reply(backend.sync_checkpoint().await?),
        "sync_collect_garbage" => reply(backend.sync_collect_garbage().await?),
        "sync_list_conflicts" => reply(backend.sync_list_conflicts().await?),
        // A missing choice must never be interpreted as a reviewed deletion.
        "sync_resolve_conflict" => reply(
            backend
                .sync_resolve_conflict(
                    string("conflictId")?,
                    arg(args, "reviewedVersions")?,
                    arg(args, "choice")?,
                )
                .await?,
        ),
        "sync_disconnect" => reply(
            backend
                .sync_disconnect(arg(args, "clearLocalSyncStateOnly")?)
                .await?,
        ),
        "github_auth_status" => reply(backend.github_auth_status().await?),
        "github_start_device_flow" => reply(backend.github_start_device_flow().await?),
        "github_poll_device_flow" => {
            reply(backend.github_poll_device_flow(string("flowId")?).await?)
        }
        "github_cancel_device_flow" => {
            backend
                .github_cancel_device_flow(optional(args, "flowId")?)
                .await?;
            Ok(Value::Null)
        }
        "sign_out_account" => {
            backend.sign_out_account().await?;
            Ok(Value::Null)
        }
        "local_sync_recovery_status" => reply(backend.local_sync_recovery_status()?),
        "local_sync_recovery_report" => reply(backend.local_sync_recovery_report()?),
        "retry_local_recovery" => reply(backend.retry_local_recovery().await?),
        "retry_local_sync_recovery" => reply(backend.retry_local_sync_recovery().await?),
        "quarantine_local_sync_recovery" => reply(backend.quarantine_local_sync_recovery().await?),
        "accept_quarantined_local_state" => reply(
            backend
                .accept_quarantined_local_state(&string("quarantineId")?)
                .await?,
        ),
        "inspect_quarantined_sync_recovery" => reply(
            backend
                .inspect_quarantined_sync_recovery(&string("quarantineId")?)
                .await?,
        ),
        "export_local_migration_bundle" => {
            let artifact = backend
                .export_local_migration_bundle(BundleExportOptions {
                    mode: arg(args, "mode")?,
                    credential_policy: arg(args, "credentialPolicy")?,
                    password: bundle_password(args)?,
                    app_version: openless_linux_host::update_check::app_version().into(),
                    portable_android_preferences: None,
                })
                .await?;
            Ok(
                json!({"bytes": STANDARD.encode(artifact.bytes.as_slice()), "inspection": artifact.inspection}),
            )
        }
        "inspect_local_migration_bundle" => {
            reply(backend.inspect_local_migration_bundle(&bundle_bytes(args)?)?)
        }
        "preview_local_migration_bundle" => reply(
            backend
                .preview_local_migration_bundle(
                    &bundle_bytes(args)?,
                    bundle_password(args)?,
                    arg(args, "mode")?,
                )
                .await?,
        ),
        "import_local_migration_bundle" => reply(
            backend
                .import_local_migration_bundle(
                    &bundle_bytes(args)?,
                    bundle_password(args)?,
                    arg(args, "mode")?,
                    &arg::<Vec<ConflictChoice>>(args, "choices")?,
                    Some(arg(args, "expectedGeneration")?),
                    optional(args, "expectedAndroidRevision")?,
                )
                .await?,
        ),
        _ => Err(invalid("command")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::{BackendConfig, BackendDependencies, BackendEventKind};
    use std::sync::Arc;

    #[tokio::test]
    async fn local_commands_do_not_require_a_webdav_connection_or_login() {
        openless_linux_host::install_host_ports().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = openless_linux_host::LinuxCredentialStore::open(dir.path()).unwrap();
        let backend = OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.path().into(),
                ..BackendConfig::for_profile(openless_linux_host::default_linux_platform_profile())
            },
            BackendDependencies {
                credential_store: Arc::new(store),
                ..BackendDependencies::unsupported()
            },
        )
        .unwrap();
        for command in ["sync_status", "sync_cancel"] {
            assert!(handles(command));
            let value = execute(&backend, command, &json!({})).await.unwrap();
            assert_eq!(value["mode"], "Disabled");
            assert_eq!(value["state"], "Unconfigured");
            assert_eq!(value["scopes"], json!(["Core"]));
        }
        let report = execute(&backend, "local_sync_recovery_status", &json!({}))
            .await
            .unwrap();
        assert_eq!(report["syncFenced"], false);
        let auth = execute(&backend, "github_auth_status", &json!({}))
            .await
            .unwrap();
        assert_eq!(auth["signedIn"], false);
        assert_eq!(
            execute(
                &backend,
                "sync_disconnect",
                &json!({"clearLocalSyncStateOnly": false})
            )
            .await
            .unwrap_err()
            .message,
            "local_only_required"
        );
        let rejected = execute(&backend, "sync_configure_official", &json!({"scopes":[]}))
            .await
            .unwrap_err();
        assert_eq!(rejected.message, "core_required");
        assert!(backend.ensure_runtime_ready().is_ok());
        let events = backend.replay_events_after(0);
        assert!(events.events.iter().any(|event| matches!(&event.kind, BackendEventKind::SyncStateChanged(status) if status.error_code.as_deref() == Some("core_required"))));
    }

    #[test]
    fn signed_json_and_explicit_deletion_are_preserved() {
        let signed = " { \"signed\":true, \"z\":1 }\n";
        let args = json!({"receiptJson":signed, "choice":null, "reviewedVersions":[null, "x"]});
        assert_eq!(
            optional(&args, "receiptJson").unwrap().as_deref(),
            Some(signed)
        );
        assert_eq!(arg::<Option<String>>(&args, "choice").unwrap(), None);
        assert!(arg::<Option<String>>(&json!({}), "choice").is_err());
        assert_eq!(
            arg::<openless_core::sync::Versions>(&args, "reviewedVersions").unwrap(),
            [None, Some("x".into())].into()
        );
        let err = optional(&json!({"passphrase":{"private":"secret"}}), "passphrase").unwrap_err();
        assert_eq!(err.message, "Invalid passphrase");
    }
}
