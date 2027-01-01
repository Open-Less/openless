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

fn string(args: &Value, key: &str) -> Result<String, &'static str> {
    args[key]
        .as_str()
        .map(str::to_owned)
        .ok_or("invalid_arguments")
}

fn optional(args: &Value, key: &str) -> Result<Option<String>, &'static str> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err("invalid_arguments"),
    }
}

fn scopes(args: &Value) -> Result<openless_core::sync::Scopes, &'static str> {
    serde_json::from_value(args["scopes"].clone()).map_err(|_| "invalid_scopes")
}

macro_rules! call {
    ($backend:ident.$method:ident($($arg:expr),*)) => {
        json!($backend.$method($($arg),*).await.map_err(reason)?)
    };
}

// Use the same command names and order for capabilities and dispatch.
macro_rules! mobile_commands {
    ($backend:ident, $args:ident; $($name:literal => $execute:expr),+ $(,)?) => {
        pub const COMMANDS: &[&str] = &[$($name),+];

        pub async fn invoke(
            $backend: &OpenLessBackend,
            command: &str,
            $args: Value,
        ) -> Result<Value, String> {
            if !$args.is_object() {
                return Err("invalid_arguments".into());
            }
            Ok(match command {
                $($name => $execute,)+
                _ => return Err("unknown_operation".into()),
            })
        }
    };
}

pub fn handles(command: &str) -> bool {
    COMMANDS.contains(&command)
}

mobile_commands! { b, args;
    "syncStatus" => json!(b.sync_status().map_err(reason)?),
    "syncCancel" => json!(b.sync_cancel().map_err(reason)?),
    "syncConfigureOfficial" => call!(b.sync_configure_official(scopes(&args)?)),
    "syncConfigureCustomWebdav" => call!(b.sync_configure_custom_webdav(
        string(&args, "url")?,
        string(&args, "username")?,
        string(&args, "password")?,
        scopes(&args)?
    )),
    "syncProbeWebdav" => call!(b.sync_probe_webdav(
        string(&args, "url")?,
        string(&args, "username")?,
        string(&args, "password")?
    )),
    "syncCreateVault" => call!(b.sync_create_vault(optional(&args, "passphrase")?)),
    "syncPairingRequest" => call!(b.sync_pairing_request(
        string(&args, "vaultAddress")?,
        string(&args, "remotePin")?
    )),
    "syncApproveDevice" => call!(b.sync_approve_device(
        string(&args, "requestJson")?,
        string(&args, "verifiedFingerprint")?
    )),
    "syncDeviceReceipt" => call!(b.sync_device_receipt(string(&args, "deviceFingerprint")?)),
    "syncEnrollDevice" => call!(b.sync_enroll_device(
        string(&args, "receiptJson")?,
        optional(&args, "passphrase")?
    )),
    "syncRecoverWithPhrase" => call!(b.sync_recover_with_phrase(
        string(&args, "recoveryPhrase")?,
        optional(&args, "receiptJson")?,
        optional(&args, "passphrase")?
    )),
    "syncUnlock" => call!(b.sync_unlock(string(&args, "passphrase")?)),
    "syncLock" => call!(b.sync_lock()),
    "syncChangeLocalPassphrase" => call!(b.sync_change_local_passphrase(
        optional(&args, "old")?,
        optional(&args, "new")?
    )),
    "syncListDevices" => call!(b.sync_list_devices()),
    "syncRevokeDevice" => call!(b.sync_revoke_device(string(&args, "deviceFingerprint")?)),
    "syncRotateKeys" => call!(b.sync_rotate_keys()),
    "syncSetScopes" => call!(b.sync_set_scopes(scopes(&args)?)),
    "syncNow" => call!(b.sync_now()),
    "syncCheckpoint" => call!(b.sync_checkpoint()),
    "syncCollectGarbage" => call!(b.sync_collect_garbage()),
    "syncListConflicts" => call!(b.sync_list_conflicts()),
    "syncResolveConflict" => {
        if args.get("choice").is_none() {
            return Err("missing_choice".into());
        }
        let versions = serde_json::from_value(args["reviewedVersions"].clone())
            .map_err(|_| "invalid_versions")?;
        call!(b.sync_resolve_conflict(
            string(&args, "conflictId")?,
            versions,
            optional(&args, "choice")?
        ))
    },
    "syncDisconnect" => call!(b.sync_disconnect(
        args["clearLocalSyncStateOnly"]
            .as_bool()
            .ok_or("local_only_required")?
    )),
    "githubAuthStatus" => call!(b.github_auth_status()),
    "githubStartDeviceFlow" => call!(b.github_start_device_flow()),
    "githubPollDeviceFlow" => call!(b.github_poll_device_flow(string(&args, "flowId")?)),
    "githubCancelDeviceFlow" => call!(b.github_cancel_device_flow(optional(&args, "flowId")?)),
    "signOutAccount" => call!(b.sign_out_account()),
    "localSyncRecoveryStatus" => json!(b.local_sync_recovery_status().map_err(reason)?),
    "localSyncRecoveryReport" => json!(b.local_sync_recovery_report().map_err(reason)?),
    "retryLocalRecovery" => call!(b.retry_local_recovery()),
    "retryLocalSyncRecovery" => call!(b.retry_local_sync_recovery()),
    "quarantineLocalSyncRecovery" => call!(b.quarantine_local_sync_recovery()),
    "acceptQuarantinedLocalState" => {
        call!(b.accept_quarantined_local_state(&string(&args, "quarantineId")?))
    },
    "inspectQuarantinedSyncRecovery" => {
        call!(b.inspect_quarantined_sync_recovery(&string(&args, "quarantineId")?))
    },
}
