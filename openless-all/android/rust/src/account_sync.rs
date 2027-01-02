//! Thin, typed Android export of Core's E2EE protocol. No host-owned keys or revisions.
use openless_core::{cloud_sync_e2ee::*, OpenLessBackend};
use serde::Deserialize;
use serde_json::Value;

pub const COMMANDS: &[&str] = &[
    "cloud_sync_e2ee_prepare_enable",
    "cloud_sync_e2ee_create",
    "cloud_sync_e2ee_unlock",
    "cloud_sync_e2ee_lock",
    "cloud_sync_e2ee_set_enabled",
    "cloud_sync_e2ee_sync_now",
    "cloud_sync_e2ee_cancel",
    "cloud_sync_e2ee_preview_restore",
    "cloud_sync_e2ee_apply_restore",
    "cloud_sync_e2ee_change_password",
    "cloud_sync_e2ee_delete_remote",
];
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Prepare {
    consent_version: String,
    expected_scope: Option<ConsentScope>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    password: String,
    password_confirmation: String,
    remember_key: bool,
    consent_version: String,
    observed_revision: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Unlock {
    password: String,
    remember_key: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    current_password: String,
    new_password: String,
    confirmation: String,
    remember_key: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restore {
    preview_id: String,
    mode: RestoreMode,
    conflict_choices: Vec<SyncConflictChoice>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Delete {
    expected_vault_id: String,
    observed_revision: String,
    confirmed: bool,
}
fn decode<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    // Never echo payloads containing passwords into errors.
    serde_json::from_value(args).map_err(|_| "Invalid account sync arguments".into())
}
pub async fn dispatch(b: &OpenLessBackend, command: &str, args: Value) -> Result<Value, String> {
    let status = match command {
        "cloud_sync_e2ee_prepare_enable" => {
            let a: Prepare = decode(args)?;
            return b
                .cloud_sync_e2ee_prepare_enable(a.consent_version, a.expected_scope)
                .await
                .map(|v| serde_json::to_value(v).unwrap())
                .map_err(|e| e.to_string());
        }
        "cloud_sync_e2ee_create" => {
            let a: Create = decode(args)?;
            b.cloud_sync_e2ee_create(
                a.password,
                a.password_confirmation,
                a.remember_key,
                a.consent_version,
                a.observed_revision,
            )
            .await
        }
        "cloud_sync_e2ee_unlock" => {
            let a: Unlock = decode(args)?;
            b.cloud_sync_e2ee_unlock(a.password, a.remember_key).await
        }
        "cloud_sync_e2ee_change_password" => {
            let a: Change = decode(args)?;
            b.cloud_sync_e2ee_change_password(
                a.current_password,
                a.new_password,
                a.confirmation,
                a.remember_key,
            )
            .await
        }
        "cloud_sync_e2ee_lock" => b.cloud_sync_e2ee_lock().await,
        "cloud_sync_e2ee_set_enabled" => {
            b.cloud_sync_e2ee_set_enabled(
                args["enabled"]
                    .as_bool()
                    .ok_or("enabled must be a boolean")?,
            )
            .await
        }
        "cloud_sync_e2ee_sync_now" => b.cloud_sync_e2ee_sync_now().await,
        "cloud_sync_e2ee_cancel" => {
            b.cloud_sync_e2ee_cancel(crate::required(&args, "taskId")?.into())
        }
        "cloud_sync_e2ee_preview_restore" => {
            return b
                .cloud_sync_e2ee_preview_restore(crate::required(&args, "observedRevision")?.into())
                .await
                .map(|v| serde_json::to_value(v).unwrap())
                .map_err(|e| e.to_string())
        }
        "cloud_sync_e2ee_apply_restore" => {
            let a: Restore = decode(args).map_err(|error| {
                log::warn!(target: "openless_sync_restore", "stage=jni_restore_decode outcome=invalid_arguments"); error
            })?;
            log::info!(target: "openless_sync_restore", "stage=jni_apply_restore choices={}", a.conflict_choices.len());
            b.cloud_sync_e2ee_apply_restore(a.preview_id, a.mode, a.conflict_choices)
                .await
        }
        "cloud_sync_e2ee_delete_remote" => {
            let a: Delete = decode(args)?;
            b.cloud_sync_e2ee_delete_remote(a.expected_vault_id, a.observed_revision, a.confirmed)
                .await
        }
        _ => return Err("Unsupported account sync command".into()),
    }
    .map_err(|e| e.to_string())?;
    Ok(crate::account_sync_status(status))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn passwords_and_revision_proofs_are_required_and_not_echoed() {
        assert!(
            decode::<Create>(json!({"password":"SECRET"}))
                .err()
                .unwrap()
                .contains("SECRET")
                == false
        );
        assert!(decode::<Create>(json!({"password":"p", "passwordConfirmation":"p", "rememberKey":false, "consentVersion":CONSENT_VERSION, "observedRevision":"opaque"})).is_ok());
        assert!(decode::<Delete>(json!({"expectedVaultId":"v", "confirmed":true})).is_err());
        assert!(decode::<Unlock>(json!({"password":"p", "rememberKey":"true"})).is_err());
        assert!(decode::<Restore>(
            json!({"previewId":"p", "mode":"invented", "conflictChoices":[]})
        )
        .is_err());
    }
    #[test]
    fn restore_preserves_exact_preview_and_explicit_conflict_choices() {
        let a: Restore = decode(json!({"previewId":"proof", "mode":"merge", "conflictChoices":[{"id":"conflict", "side":"cloud"}]})).unwrap();
        assert_eq!(a.preview_id, "proof");
        assert_eq!(a.mode, RestoreMode::Merge);
        assert_eq!(a.conflict_choices[0].side, ConflictSide::Cloud);
    }
}
