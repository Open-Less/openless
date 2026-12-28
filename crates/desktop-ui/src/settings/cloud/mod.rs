mod account;
mod events;
mod forms;
mod local_recovery;
mod operations;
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
use openless_core::{BackendEventKind as Event, OpenLessBackend, SecretValue, sync::*};
use operations::{Command, Outcome, WebDav};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnectionView {
    Configure,
    Manage,
    RetryDisconnect,
}

impl ConnectionView {
    fn from_status(status: &SyncStatus) -> Self {
        // Core persists this warning before deleting secrets. After a restart
        // the error may be absent or describe the remote session instead.
        if status.warning_code.as_deref() == Some("cleanup_pending") {
            Self::RetryDisconnect
        } else if status.mode == SyncMode::Disabled {
            Self::Configure
        } else {
            Self::Manage
        }
    }
}

#[derive(Default)]
pub(super) struct Cloud {
    marketplace: Option<bool>,
    market_loading: bool,
    epoch: u64,
    busy: bool,
    checked: bool,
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

impl Cloud {
    pub(super) fn leave(&mut self) {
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
        (self.marketplace == Some(true)).then_some(Command::Official)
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
        (current.is_some_and(|id| id != target)
            && self.devices.as_ref()?.iter().any(|id| id == target))
        .then(|| Command::Revoke(target.to_owned()))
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
            Outcome::Created(vault) => {
                self.checked = false;
                self.created = Some(vault);
            }
            Outcome::Request(request) => self.pairing = Some(request),
            Outcome::Receipt(receipt) => self.receipt = Some(receipt),
            Outcome::Devices(devices) => self.devices = Some(devices),
            Outcome::Conflicts(items) => self.conflicts = items,
            Outcome::Clear => self.leave(),
            Outcome::Updated => {}
        }
    }
}

fn full_fingerprint(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn safe_conflict(item: &SyncConflict) -> bool {
    item.scope != SyncScope::Credentials
        || (item
            .conflict_id
            .strip_prefix("credentials:")
            .is_some_and(full_fingerprint)
            && item
                .reviewed_versions
                .iter()
                .flatten()
                .all(|text| full_fingerprint(text)))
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
