//! Cloud Sync E2EE protocol invariant validation & optimistic-concurrency snapshots.

use serde_json::{json, Value};

pub const CONSENT_VERSION: &str = "v1";

pub fn present(value: &Value) -> bool {
    value.as_str().is_some_and(|value| !value.trim().is_empty())
}

pub fn valid_status(status: &Value) -> bool {
    present(&status["serviceOrigin"])
        && present(&status["localGeneration"])
        && status["sequence"].as_str().is_some_and(|value| {
            value
                .parse::<u64>()
                .is_ok_and(|number| number.to_string() == value)
        })
        && status["enabled"].is_boolean()
        && status["recoveryRequired"].is_boolean()
        && matches!(
            status["authState"].as_str(),
            Some("signed_in" | "signed_out" | "expired")
        )
        && matches!(status["keyState"].as_str(), Some("unlocked" | "locked"))
        && matches!(
            status["syncState"].as_str(),
            Some(
                "disabled"
                    | "sign_in_required"
                    | "unlock_required"
                    | "ready"
                    | "pending"
                    | "syncing"
                    | "conflict"
                    | "failed"
                    | "outcome_unknown"
                    | "recovery_required"
            )
        )
        && (status["account"].is_null() || present(&status["account"]["githubId"]))
        && (status["authState"] != "signed_in" || present(&status["account"]["githubId"]))
        && ["vaultId", "keyId", "remoteRevision", "consentVersion"]
            .iter()
            .all(|key| status[*key].is_null() || present(&status[*key]))
}

pub fn server_matches(prefs: &Value, status: &Value) -> bool {
    let configured = prefs["syncCustomServerOrigin"]
        .as_str()
        .unwrap_or_default()
        .trim();
    prefs.is_object()
        && status["serviceOrigin"].as_str().is_some_and(|origin| {
            !origin.is_empty()
                && (configured.is_empty()
                    || configured.trim_end_matches('/') == origin.trim_end_matches('/'))
        })
}

pub fn identity(status: &Value) -> Value {
    json!({
        "serviceOrigin": status["serviceOrigin"],
        "accountId": status["account"]["githubId"],
        "vaultId": status["vaultId"],
    })
}

pub fn snapshot(status: &Value) -> Value {
    let mut expected = identity(status);
    for key in [
        "keyId",
        "remoteRevision",
        "localGeneration",
        "sequence",
        "consentVersion",
        "enabled",
    ] {
        expected[key] = status[key].clone();
    }
    expected
}

pub fn checked(status: &Value, mut args: Value) -> Value {
    args["expectedStatus"] = snapshot(status);
    args["confirmed"] = Value::Bool(true);
    args
}

pub fn stable(status: &Value) -> bool {
    valid_status(status)
        && status["recoveryRequired"] == false
        && status["taskId"].is_null()
        && status["pendingOperationId"].is_null()
        && !matches!(
            status["syncState"].as_str(),
            Some("syncing" | "outcome_unknown" | "recovery_required")
        )
}

pub fn authenticated(status: &Value) -> bool {
    stable(status)
        && status["authState"] == "signed_in"
        && status["syncState"] != "sign_in_required"
        && status["consentVersion"] == CONSENT_VERSION
        && present(&status["remoteRevision"])
}

pub fn restorable(status: &Value) -> bool {
    authenticated(status)
        && status["keyState"] == "unlocked"
        && status["hasCloudSnapshot"] == true
        && present(&status["vaultId"])
        && present(&status["keyId"])
}

pub fn preview_matches(preview: &Value, status: &Value) -> bool {
    restorable(status)
        && present(&preview["previewId"])
        && preview["observedRevision"] == status["remoteRevision"]
        && preview["localGeneration"] == status["localGeneration"]
        && preview["counts"]
            .as_object()
            .is_some_and(|counts| counts.values().all(Value::is_u64))
        && preview["conflicts"].is_array()
        && preview["unconfirmedOperationId"].is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_status_and_builds_checked_snapshot() {
        let st = json!({
            "serviceOrigin": "https://sync.example.com",
            "localGeneration": "gen-1",
            "sequence": "42",
            "enabled": true,
            "recoveryRequired": false,
            "authState": "signed_in",
            "keyState": "unlocked",
            "syncState": "ready",
            "account": { "githubId": "123" },
            "vaultId": "v1",
            "keyId": "k1",
            "remoteRevision": "rev-9",
            "consentVersion": "v1",
            "hasCloudSnapshot": true,
            "taskId": null,
            "pendingOperationId": null,
        });
        assert!(valid_status(&st));
        assert!(restorable(&st));
        let wrapped = checked(&st, json!({}));
        assert_eq!(wrapped["confirmed"], true);
        assert_eq!(wrapped["expectedStatus"]["sequence"], "42");
    }
}
