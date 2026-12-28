//! Platform-neutral JSON commands shared by the two native mobile bridges.
//! Deliberately accepts neither platform handles nor raw credential access.
use openless_core::{BackendError, OpenLessBackend};
use serde_json::{json, Value};

fn reason(error: BackendError) -> String {
    error
        .details
        .as_ref()
        .and_then(|details| details["reason"].as_str())
        .filter(|s| s.len() <= 80 && s.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'))
        .unwrap_or("operation_failed")
        .to_owned()
}

pub(crate) const COMMANDS: &[&str] = &[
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

pub(crate) fn handles(command: &str) -> bool {
    COMMANDS.contains(&command)
}

pub(crate) async fn invoke(
    b: &OpenLessBackend,
    command: &str,
    args: Value,
) -> Result<Value, String> {
    if !args.is_object() {
        return Err("invalid_arguments".into());
    }
    let string = |key: &str| {
        args[key]
            .as_str()
            .map(str::to_owned)
            .ok_or("invalid_arguments")
    };
    let optional = |key: &str| match &args[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err("invalid_arguments"),
    };
    let scopes = || serde_json::from_value(args["scopes"].clone()).map_err(|_| "invalid_scopes");
    macro_rules! call {
        ($method:ident($($arg:expr),*)) => { json!(b.$method($($arg),*).await.map_err(reason)?) };
    }
    Ok(match command {
        "syncStatus" => json!(b.sync_status().map_err(reason)?),
        "syncCancel" => json!(b.sync_cancel().map_err(reason)?),
        "syncConfigureOfficial" => call!(sync_configure_official(scopes()?)),
        "syncConfigureCustomWebdav" => call!(sync_configure_custom_webdav(
            string("url")?,
            string("username")?,
            string("password")?,
            scopes()?
        )),
        "syncProbeWebdav" => call!(sync_probe_webdav(
            string("url")?,
            string("username")?,
            string("password")?
        )),
        "syncCreateVault" => call!(sync_create_vault(optional("passphrase")?)),
        "syncPairingRequest" => call!(sync_pairing_request(
            string("vaultAddress")?,
            string("remotePin")?
        )),
        "syncApproveDevice" => call!(sync_approve_device(
            string("requestJson")?,
            string("verifiedFingerprint")?
        )),
        "syncDeviceReceipt" => call!(sync_device_receipt(string("deviceFingerprint")?)),
        "syncEnrollDevice" => call!(sync_enroll_device(
            string("receiptJson")?,
            optional("passphrase")?
        )),
        "syncRecoverWithPhrase" => call!(sync_recover_with_phrase(
            string("recoveryPhrase")?,
            optional("receiptJson")?,
            optional("passphrase")?
        )),
        "syncUnlock" => call!(sync_unlock(string("passphrase")?)),
        "syncLock" => call!(sync_lock()),
        "syncChangeLocalPassphrase" => call!(sync_change_local_passphrase(
            optional("old")?,
            optional("new")?
        )),
        "syncListDevices" => call!(sync_list_devices()),
        "syncRevokeDevice" => call!(sync_revoke_device(string("deviceFingerprint")?)),
        "syncRotateKeys" => call!(sync_rotate_keys()),
        "syncSetScopes" => call!(sync_set_scopes(scopes()?)),
        "syncNow" => call!(sync_now()),
        "syncCheckpoint" => call!(sync_checkpoint()),
        "syncCollectGarbage" => call!(sync_collect_garbage()),
        "syncListConflicts" => call!(sync_list_conflicts()),
        "syncResolveConflict" => {
            if args.get("choice").is_none() {
                return Err("missing_choice".into());
            }
            let versions = serde_json::from_value(args["reviewedVersions"].clone())
                .map_err(|_| "invalid_versions")?;
            call!(sync_resolve_conflict(
                string("conflictId")?,
                versions,
                optional("choice")?
            ))
        }
        "syncDisconnect" => call!(sync_disconnect(
            args["clearLocalSyncStateOnly"]
                .as_bool()
                .ok_or("local_only_required")?
        )),
        "githubAuthStatus" => call!(github_auth_status()),
        "githubStartDeviceFlow" => call!(github_start_device_flow()),
        "githubPollDeviceFlow" => call!(github_poll_device_flow(string("flowId")?)),
        "githubCancelDeviceFlow" => call!(github_cancel_device_flow(optional("flowId")?)),
        "signOutAccount" => call!(sign_out_account()),
        "localSyncRecoveryStatus" => json!(b.local_sync_recovery_status().map_err(reason)?),
        "localSyncRecoveryReport" => json!(b.local_sync_recovery_report().map_err(reason)?),
        "retryLocalRecovery" => call!(retry_local_recovery()),
        "retryLocalSyncRecovery" => call!(retry_local_sync_recovery()),
        "quarantineLocalSyncRecovery" => call!(quarantine_local_sync_recovery()),
        "acceptQuarantinedLocalState" => {
            call!(accept_quarantined_local_state(&string("quarantineId")?))
        }
        "inspectQuarantinedSyncRecovery" => {
            call!(inspect_quarantined_sync_recovery(&string("quarantineId")?))
        }
        _ => return Err("unknown_operation".into()),
    })
}
