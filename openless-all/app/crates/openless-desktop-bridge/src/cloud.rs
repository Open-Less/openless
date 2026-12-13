//! Desktop-only preconditions for encrypted sync. Core remains responsible for
//! credential ownership, the vault transaction, preview contents and remote CAS.
use openless_core::cloud_sync_e2ee::{
    AuthState, EncryptedSyncStatus, KeyState, RestoreMode, SyncConflictChoice, SyncState,
    CONSENT_VERSION,
};
use openless_core::OpenLessBackend;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;

// The host schedules requests on independent blocking workers. Do not queue a
// second desktop mutation behind a long-running operation with an old snapshot.
static MUTATION: Mutex<()> = Mutex::new(());

type Handler = dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync;

/// Call after the host command allowlist. A rejection is final, including for
/// commands added to the allowlist before their preconditions are defined here.
pub(crate) fn dispatch(
    core: &OpenLessBackend,
    command: &str,
    args: &Value,
    handler: &Handler,
) -> Result<Value, String> {
    let operation = command
        .strip_prefix("cloud_sync_e2ee_")
        .ok_or("unsupported_protocol")?;
    match operation {
        // Local reads and the device-local one-time prompt marker.
        "status" | "get_ui_preferences_snapshot" | "claim_setup_prompt" => {
            if !args.is_null() && !args.as_object().is_some_and(|fields| fields.is_empty()) {
                return Err("invalid_response".into());
            }
            return handler(command, args);
        }
        // Local UI preferences have their own compare-and-set revision. An
        // explicit null denotes first use. Never downgrade a missing or malformed
        // revision to null through the RPC's optional string conversion.
        "set_ui_preferences_checked" => {
            match args.get("expectedRevision") {
                Some(Value::Null) => {}
                Some(Value::String(value)) if !value.trim().is_empty() => {}
                _ => return Err("revision_conflict".into()),
            }
            return handler(command, args);
        }
        _ => {}
    }
    if args["confirmed"] != true {
        return Err("consent_required".into());
    }
    // Cancellation has to reach Core while the original handler is running.
    // Core checks the task ID again under the begin/finish status lock.
    let _guard = if operation == "cancel" {
        None
    } else {
        Some(MUTATION.try_lock().map_err(|_| "busy")?)
    };
    let status = core
        .cloud_sync_e2ee_status()
        .map_err(|error| error.to_string())?;
    validate(&status, operation, args)?;
    if operation == "sign_in_with_token"
        && core.get_preferences().sync_custom_server_origin.as_deref()
            != Some(status.service_origin.as_str())
    {
        return Err("account_changed".into());
    }
    handler(command, args)
}

fn present(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.trim().is_empty())
}

fn scope(status: &EncryptedSyncStatus) -> Value {
    json!({
        "serviceOrigin": status.service_origin,
        "accountId": status.account.as_ref().map(|account| &account.github_id),
        "vaultId": status.vault_id,
    })
}

fn validate_snapshot(status: &EncryptedSyncStatus, args: &Value) -> Result<(), &'static str> {
    let identity = scope(status);
    let expected = &args["expectedStatus"];
    if !expected.is_object()
        || status.service_origin.trim().is_empty()
        || status.local_generation.trim().is_empty()
        || status
            .sequence
            .parse::<u64>()
            .map_or(true, |seq| seq.to_string() != status.sequence)
        || status
            .account
            .as_ref()
            .is_some_and(|account| account.github_id.trim().is_empty())
        || (status.auth_state == AuthState::SignedIn && status.account.is_none())
    {
        return Err("revision_conflict");
    }
    for key in ["serviceOrigin", "accountId", "vaultId"] {
        if expected.get(key) != identity.get(key) {
            return Err("account_changed");
        }
    }
    let mut current = identity;
    current["keyId"] = json!(status.key_id);
    current["remoteRevision"] = json!(status.remote_revision);
    current["localGeneration"] = json!(status.local_generation);
    current["sequence"] = json!(status.sequence);
    current["consentVersion"] = json!(status.consent_version);
    current["enabled"] = json!(status.enabled);
    // Whole-object comparison distinguishes omitted fields from explicit nulls
    // and preserves decimal revision strings without floating-point conversion.
    if expected != &current {
        return Err("revision_conflict");
    }
    Ok(())
}

fn observed_revision(status: &EncryptedSyncStatus, args: &Value) -> Result<(), &'static str> {
    if !present(status.remote_revision.as_deref())
        || args["observedRevision"].as_str() != status.remote_revision.as_deref()
    {
        return Err("revision_conflict");
    }
    Ok(())
}

fn deletion_matches(status: &EncryptedSyncStatus, args: &Value) -> bool {
    let (Some(account), Some(vault), Some(revision)) =
        (&status.account, &status.vault_id, &status.remote_revision)
    else {
        return false;
    };
    !status.recovery_required
        && status.pending_operation_id.is_none()
        && status.has_cloud_snapshot == Some(true)
        && args["confirmed"] == true
        && args["expectedOrigin"] == status.service_origin
        && args["expectedAccountId"] == account.github_id
        && args["expectedVaultId"] == vault.as_str()
        && args["observedRevision"] == revision.as_str()
        && !vault.trim().is_empty()
        && !revision.trim().is_empty()
}

fn validate_restore(status: &EncryptedSyncStatus, args: &Value) -> Result<(), &'static str> {
    observed_revision(status, args)?;
    if !present(args["previewId"].as_str()) || args["localGeneration"] != status.local_generation {
        return Err("stale_preview");
    }
    if args["consentVersion"] != CONSENT_VERSION {
        return Err("consent_required");
    }
    let mode: RestoreMode =
        serde_json::from_value(args["mode"].clone()).map_err(|_| "invalid_response")?;
    let choices: Vec<SyncConflictChoice> = serde_json::from_value(args["conflictChoices"].clone())
        .map_err(|_| "sync_conflict_choice_required")?;
    let mut seen = HashSet::new();
    for choice in &choices {
        if mode != RestoreMode::Merge || choice.id.trim().is_empty() || !seen.insert(&choice.id) {
            return Err("sync_conflict_choice_required");
        }
    }
    // Only Core owns the actual preview. Its apply_restore rechecks the ID,
    // generation, remote revision, vault, key and the full set of conflict IDs.
    Ok(())
}

fn validate(
    status: &EncryptedSyncStatus,
    operation: &str,
    args: &Value,
) -> Result<(), &'static str> {
    validate_snapshot(status, args)?;
    if operation == "cancel" {
        return if present(status.task_id.as_deref())
            && args["taskId"].as_str() == status.task_id.as_deref()
        {
            Ok(())
        } else {
            Err("stale_task")
        };
    }
    if status.task_id.is_some() || status.sync_state == SyncState::Syncing {
        return Err("busy");
    }
    let signed_in = status.auth_state == AuthState::SignedIn
        && status.sync_state != SyncState::SignInRequired
        && status
            .account
            .as_ref()
            .is_some_and(|account| !account.github_id.trim().is_empty());
    // Preserve the user's ability to suspend or sign out of an unhealthy vault.
    if operation == "set_enabled" && args["enabled"] == false && status.enabled {
        return Ok(());
    }
    if operation == "sign_out" && signed_in {
        return Ok(());
    }
    if status.recovery_required || status.sync_state == SyncState::RecoveryRequired {
        return Err("recovery_required");
    }
    let pending =
        status.pending_operation_id.is_some() || status.sync_state == SyncState::OutcomeUnknown;
    if pending && !matches!(operation, "sync_now" | "lock") {
        return Err("outcome_unknown");
    }
    match operation {
        "prepare_enable" => {
            if args["expectedScope"] != scope(status) {
                return Err("account_changed");
            }
            if args["consentVersion"] != CONSENT_VERSION {
                return Err("consent_required");
            }
            // First-time setup may discover an owner and vault during connection.
            // Core revalidates expectedScope and the established owner under lock.
            return Ok(());
        }
        "configure_server" => {
            // Core canonicalizes the URL. Require the explicit wire shape before
            // the platform RPC can coerce an absent or non-string origin to None.
            return match (args.get("origin"), args["token"].as_str()) {
                (Some(Value::Null), Some("")) => Ok(()),
                (Some(Value::String(origin)), Some(token))
                    if !origin.trim().is_empty() && !token.trim().is_empty() =>
                {
                    Ok(())
                }
                _ => Err("unsupported_protocol"),
            };
        }
        "sign_in_with_token" => return Ok(()),
        _ if !signed_in => return Err("sign_in_required"),
        "delete_remote" => {
            return if deletion_matches(status, args) {
                Ok(())
            } else {
                Err("revision_conflict")
            };
        }
        "refresh_backup_metadata"
            if status.consent_version.is_some()
                && status.consent_version.as_deref() != Some(CONSENT_VERSION) =>
        {
            return Ok(())
        }
        _ => {}
    }
    if status.consent_version.as_deref() != Some(CONSENT_VERSION) {
        return Err("consent_required");
    }
    if operation == "create" {
        if args["consentVersion"] != CONSENT_VERSION {
            return Err("consent_required");
        }
        if status.has_cloud_snapshot != Some(false) {
            return Err("revision_conflict");
        }
        return observed_revision(status, args);
    }
    if operation == "lock" && status.key_state == KeyState::Unlocked {
        return Ok(());
    }
    if operation == "sync_now" && pending && status.key_state == KeyState::Unlocked {
        return Ok(());
    }
    if status.has_cloud_snapshot != Some(true)
        || !present(status.vault_id.as_deref())
        || !present(status.key_id.as_deref())
        || !present(status.remote_revision.as_deref())
    {
        return Err("revision_conflict");
    }
    if operation == "unlock" && status.key_state == KeyState::Locked {
        return Ok(());
    }
    if status.key_state != KeyState::Unlocked {
        return Err("unlock_required");
    }
    match operation {
        "set_enabled" if args["enabled"] == true && !status.enabled => Ok(()),
        "sync_now" if status.enabled => Ok(()),
        "change_password" => Ok(()),
        "preview_restore" => observed_revision(status, args),
        "apply_restore" => validate_restore(status, args),
        _ => Err("unsupported_protocol"),
    }
}
