use super::*;

pub(super) const PREPARE: &str = "cloud_sync_e2ee_prepare_enable";
pub(super) const PREVIEW: &str = "cloud_sync_e2ee_preview_restore";
pub(super) const APPLY: &str = "cloud_sync_e2ee_apply_restore";
pub(super) const ENABLE: &str = "cloud_sync_e2ee_set_enabled";
pub(super) const UNLOCK: &str = "cloud_sync_e2ee_unlock";
pub(super) const CREATE: &str = "cloud_sync_e2ee_create";
pub(super) const PASSWORD: &str = "cloud_sync_e2ee_change_password";

pub(super) fn busy(view: &View<'_>) -> bool {
    [
        PREPARE,
        PREVIEW,
        APPLY,
        ENABLE,
        UNLOCK,
        CREATE,
        PASSWORD,
        REFRESH_BACKUP,
        "cloud_sync_e2ee_sign_in_with_token",
        "cloud_sync_e2ee_configure_server",
        "cloud_sync_e2ee_delete_remote",
        "cloud_sync_e2ee_sign_out",
        "cloud_sync_e2ee_sync_now",
        "cloud_sync_e2ee_lock",
        "cloud_sync_e2ee_cancel",
        "marketplace_logout",
        "update_setting_fields",
        crate::SAVE_INTERFACE,
    ]
    .iter()
    .any(|name| view.busy(name))
}

fn present(value: &Value) -> bool {
    value.as_str().is_some_and(|value| !value.trim().is_empty())
}

pub(super) fn valid_status(status: &Value) -> bool {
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

pub(super) fn server_matches(view: &View<'_>, status: &Value) -> bool {
    let configured = view.prefs()["syncCustomServerOrigin"]
        .as_str()
        .unwrap_or_default()
        .trim();
    view.prefs().is_object()
        && status["serviceOrigin"].as_str().is_some_and(|origin| {
            !origin.is_empty()
                && (configured.is_empty()
                    || configured.trim_end_matches('/') == origin.trim_end_matches('/'))
        })
}

pub(super) fn identity(status: &Value) -> Value {
    json!({"serviceOrigin":status["serviceOrigin"],"accountId":status["account"]["githubId"],"vaultId":status["vaultId"]})
}

pub(super) fn snapshot(status: &Value) -> Value {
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

pub(super) fn checked(status: &Value, mut args: Value) -> Value {
    args["expectedStatus"] = snapshot(status);
    args["confirmed"] = Value::Bool(true);
    args
}

pub(super) fn stable(status: &Value) -> bool {
    valid_status(status)
        && status["recoveryRequired"] == false
        && status["taskId"].is_null()
        && status["pendingOperationId"].is_null()
        && !matches!(
            status["syncState"].as_str(),
            Some("syncing" | "outcome_unknown" | "recovery_required")
        )
}

pub(super) fn authenticated(status: &Value) -> bool {
    stable(status)
        && status["authState"] == "signed_in"
        && status["syncState"] != "sign_in_required"
        && status["consentVersion"] == CONSENT_VERSION
        && present(&status["remoteRevision"])
}

pub(super) fn restorable(status: &Value) -> bool {
    authenticated(status)
        && status["keyState"] == "unlocked"
        && status["hasCloudSnapshot"] == true
        && present(&status["vaultId"])
        && present(&status["keyId"])
}

pub(super) fn preview_matches(preview: &Value, status: &Value) -> bool {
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

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Intent {
    #[default]
    Enable,
    Restore,
    Unlock,
}

pub(super) struct Pending {
    command: &'static str,
    before: u64,
    source: Value,
}

impl Cloud {
    pub(super) fn reset_review(&mut self) {
        self.restore_preview_id = None;
        self.restore_read = false;
        self.restore_choices.clear();
        self.restore_mode = "merge".into();
        self.review_page = 0;
        self.confirm_restore = false;
    }

    pub(super) fn reset_flow(&mut self) {
        self.wipe_passwords();
        self.reset_review();
        self.setup_step = None;
        self.pending = None;
        self.bound = None;
        self.protocol_read = false;
        self.remember_key = false;
        self.intent = Intent::Enable;
        self.notice = None;
    }

    pub(super) fn submit(
        &mut self,
        view: &mut View<'_>,
        status: &Value,
        command: &'static str,
        args: Value,
    ) {
        if busy(view)
            || !view.settled(STATUS)
            || !stable(status)
            || !server_matches(view, status)
            || self.bound.as_ref() != Some(&snapshot(status))
            || self.pending.is_some()
        {
            return;
        }
        self.pending = Some(Pending {
            command,
            before: view.success(command),
            source: snapshot(status),
        });
        self.notice = None;
        view.run(
            command,
            checked(status, args),
            if command == APPLY {
                &["*"]
            } else {
                INVALIDATE_STATUS
            },
        );
    }

    // Resolve only the reply belonging to this interaction, after a fresh host status read.
    // Rendering a reply can expose the next button, but never submits another cloud operation.
    pub(super) fn reconcile(&mut self, view: &View<'_>, status: &Value) {
        if !view.settled(STATUS) {
            return;
        }
        if !valid_status(status) || !server_matches(view, status) {
            self.reset_flow();
            return;
        }
        let current = snapshot(status);
        if let Some(pending) = &self.pending {
            if view.busy(pending.command) {
                return;
            }
        }
        if let Some(pending) = self.pending.take() {
            let command = pending.command;
            if view.success(command) != pending.before + 1 {
                self.reset_flow();
                self.bound = Some(current);
                return;
            }
            let response = view.data(command);
            let returned = if command == PREPARE {
                &response["status"]
            } else {
                response
            };
            let source = &pending.source;
            let same_owner = source["serviceOrigin"] == current["serviceOrigin"]
                && (source["accountId"] == current["accountId"]
                    || (command == PREPARE && source["accountId"].is_null()))
                && (source["vaultId"] == current["vaultId"]
                    || (command == PREPARE && source["vaultId"].is_null())
                    || command == CREATE)
                && (source["keyId"] == current["keyId"]
                    || (command == PREPARE && source["keyId"].is_null())
                    || matches!(command, CREATE | PASSWORD));
            let same_version = matches!(command, CREATE | PASSWORD | APPLY)
                || ((source["remoteRevision"] == current["remoteRevision"]
                    || (command == PREPARE && source["remoteRevision"].is_null()))
                    && source["localGeneration"] == current["localGeneration"]);
            let advanced = source["sequence"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .zip(
                    current["sequence"]
                        .as_str()
                        .and_then(|s| s.parse::<u64>().ok()),
                )
                .is_some_and(|(old, new)| new > old);
            let fresh = if command == PREVIEW {
                preview_matches(response, status)
            } else {
                valid_status(returned) && snapshot(returned) == current
            };
            if !advanced || !same_owner || !same_version || !fresh || !authenticated(status) {
                self.reset_flow();
                self.bound = Some(current);
                self.notice = Some("cloudSyncE2ee.errors.changed");
                return;
            }
            self.bound = Some(current);
            self.protocol_read = false;
            self.setup_step = None;
            self.reset_review();
            self.wipe_passwords();
            let step = match command {
                PREPARE => response["nextStep"].as_str(),
                UNLOCK if status["syncState"] == "conflict" => Some("restore_review"),
                UNLOCK => Some("ready"),
                PREVIEW => {
                    self.restore_preview_id = response["previewId"].as_str().map(str::to_owned);
                    self.restore_mode = match response["recommendedMode"].as_str() {
                        Some("replace") => "replace",
                        Some("keep_local") => "keep_local",
                        _ => "merge",
                    }
                    .into();
                    return;
                }
                APPLY => {
                    self.notice = Some("cloudSyncE2ee.restored");
                    if self.intent == Intent::Enable
                        && status["enabled"] == false
                        && restorable(status)
                    {
                        self.setup_step = Some("enable".into());
                    }
                    return;
                }
                ENABLE | CREATE | PASSWORD => {
                    self.notice = Some(if command == PASSWORD || status["enabled"] == true {
                        "cloudSyncE2ee.done"
                    } else {
                        "cloudSyncE2ee.stepClosedTitle"
                    });
                    return;
                }
                _ => None,
            };
            match step {
                Some("create")
                    if self.intent == Intent::Enable && status["hasCloudSnapshot"] == false =>
                {
                    self.setup_step = Some("create".into())
                }
                Some("unlock")
                    if status["hasCloudSnapshot"] == true
                        && present(&status["vaultId"])
                        && present(&status["keyId"]) =>
                {
                    self.setup_step = Some("unlock".into())
                }
                Some("restore_review" | "ready") if restorable(status) => {
                    if step == Some("restore_review") || self.intent == Intent::Restore {
                        self.setup_step = Some("preview".into());
                    } else if self.intent == Intent::Enable && status["enabled"] == false {
                        self.setup_step = Some("enable".into());
                    } else {
                        self.notice = Some("cloudSyncE2ee.done");
                    }
                }
                _ => self.notice = Some("cloudSyncE2ee.errors.changed"),
            }
        } else if self.bound.as_ref() != Some(&current) {
            let stale = self.restore_preview_id.is_some() || self.setup_step.is_some();
            self.reset_flow();
            self.bound = Some(current);
            if stale {
                self.notice = Some("cloudSyncE2ee.errors.changed");
            }
        }
    }
}
