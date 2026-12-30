mod account;
mod conflicts;
mod devices;
mod events;
mod forms;
mod local_recovery;
mod operations;
mod recovery;
mod setup;
mod state;
mod surface;
#[cfg(test)]
mod tests;

use crate::{
    actions::{DialogSpec, Field},
    locale::Language,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    BackendEventKind as Event,
    sync::{
        workflow::{
            self, Command, Outcome, PendingRecovery, SetupStage as Screen, WebDav, safe_conflict,
        },
        *,
    },
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    #[default]
    Closed,
    Join,
    Invite,
    LostKey,
    Advanced,
}

#[derive(Default)]
pub(super) struct Cloud {
    marketplace: Option<bool>,
    market_loading: bool,
    epoch: u64,
    busy: bool,
    pending_scopes: Option<Scopes>,
    checked: bool,
    panel: Panel,
    pending_recovery: Option<PendingRecovery>,
    custom_origin: Option<String>,
    reset: bool,
    error: Option<SharedString>,
    tested: Option<WebDav>,
    created: Option<CreatedVault>,
    pairing: Option<PairingRequest>,
    receipt: Option<String>,
    devices: Option<Vec<String>>,
    conflicts: Vec<SyncConflict>,
    pending_sync: Option<Task<()>>,
    last_sync: Option<i64>,
    recovery_epoch: u64,
    recovery_loading: bool,
    recovery_inspecting: bool,
    recovery_error: Option<SharedString>,
    local_recovery: Option<openless_core::local_store::LocalRecoveryReport>,
    quarantine_inspection: Option<openless_core::local_store::QuarantinedCandidateSummary>,
}

#[cfg(all(target_os = "macos", debug_assertions))]
impl Workspace {
    pub(crate) fn seed_capture_recovery(&mut self, vault: Option<CreatedVault>) {
        self.settings.cloud.created = vault;
    }
}

impl Cloud {
    fn screen(&self, status: &SyncStatus) -> Screen {
        status.setup_stage(self.created.is_some())
    }

    pub(super) fn leave(&mut self) {
        self.pending_recovery = None;
        self.reset = false;
        self.clear_view();
    }

    fn clear_view(&mut self) {
        self.panel = Panel::Closed;
        self.checked = false;
        self.tested = None;
        self.pairing = None;
        self.receipt = None;
        self.devices = None;
        self.conflicts.clear();
        self.error = None;
        self.recovery_error = None;
        self.quarantine_inspection = None;
        // A lost upload response may still have committed the vault. Only the
        // user's explicit acknowledgement may discard its sole recovery copy.
    }

    fn official(&self) -> Option<Command> {
        Command::official(self.marketplace)
    }

    fn clear_stale_official_sign_in(&mut self, reason: &str, official_mode: bool) {
        if reason == "sign_in_required" && official_mode {
            self.marketplace = Some(false);
        }
    }

    fn connect(&mut self) -> Option<Command> {
        self.tested.take().map(Command::Connect)
    }

    fn revoke(&self, current: Option<&str>, target: &str) -> Option<Command> {
        Command::revoke(current, target, self.devices.as_deref()?)
    }

    fn acknowledge(&mut self) -> bool {
        if !self.checked || self.created.is_none() {
            return false;
        }
        self.checked = false;
        self.created = None;
        true
    }

    fn apply(&mut self, result: Outcome) {
        match result {
            Outcome::Tested(login) => self.tested = Some(login),
            Outcome::Connected(origin) => {
                self.clear_view();
                self.custom_origin = origin;
            }
            Outcome::Restart(recovery) => {
                self.leave();
                self.pending_sync = None;
                self.custom_origin = None;
                self.reset = recovery.is_none();
                self.pending_recovery = recovery;
            }
            Outcome::Created(vault) => {
                self.leave();
                self.created = Some(vault);
            }
            Outcome::Request(request) => {
                self.panel = Panel::Join;
                self.pairing = Some(request);
            }
            Outcome::Receipt(receipt) => {
                self.panel = Panel::Invite;
                self.receipt = Some(receipt);
            }
            Outcome::Devices(devices) => self.devices = Some(devices),
            Outcome::Conflicts(items) => self.conflicts = items,
            Outcome::Clear => self.leave(),
            Outcome::Updated => {}
        }
    }
}

fn error_reason(error: &anyhow::Error) -> &str {
    let Some(err) = error.downcast_ref::<openless_core::BackendError>() else {
        return "unknown";
    };
    err.details
        .as_ref()
        .and_then(|v| v["reason"].as_str())
        .unwrap_or(&err.message)
}

fn error_message(lang: Language, reason: &str) -> SharedString {
    lang.t(match reason {
        "cleanup_pending" => "vaultSync.cleanupPending",
        "session_revocation_unconfirmed" => "vaultSync.unconfirmed",
        "sign_in_required" => "vaultSync.signIn",
        "unlock_required" => "vaultSync.locked",
        "wrong_passphrase" => "vaultSync.wrongPassphrase",
        "invalid_passphrase" => "vaultSync.invalidPassphrase",
        "invalid_recovery_phrase" => "vaultSync.invalidPhrase",
        "invalid_receipt" => "vaultSync.invalidReceipt",
        "disconnect_first" | "stale_binding" => "vaultSync.changed",
        "strong_etag_required" | "invalid_url" | "dav_access_denied" => "vaultSync.davError",
        "device_revoked" => "vaultSync.revoked",
        "rollback_detected" | "integrity_failed" | "vault_missing" | "recovery_required" => {
            "vaultSync.integrityError"
        }
        "secure_storage_denied" | "local_storage_unavailable" => "vaultSync.storageError",
        "transport_failed"
        | "rate_limited"
        | "runtime_busy"
        | "busy"
        | "sync_documents_source_changed" => "vaultSync.retryLater",
        _ => "vaultSync.failed",
    })
}

fn warning_key(status: &SyncStatus) -> Option<&'static str> {
    match status.warning_code.as_deref()? {
        "recovery_without_anchor" => Some("vaultSync.noAnchor"),
        "cleanup_pending"
            if status.error_code.as_deref() == Some("session_revocation_unconfirmed") =>
        {
            Some("vaultSync.unconfirmed")
        }
        "session_revocation_unconfirmed" => Some("vaultSync.unconfirmed"),
        _ => None,
    }
}
