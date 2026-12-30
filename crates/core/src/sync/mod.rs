//! One WebDAV actor per local installation.
mod bridge;
mod ledger;
mod service;
mod types;
pub mod workflow;
use crate::{BackendError, BackendErrorCode};
pub(crate) use service::{Action, SyncService};
pub use types::*;
pub(crate) type SyncResult<T> = Result<T, BackendError>;

pub(crate) fn error(reason: &'static str) -> BackendError {
    let code = match reason {
        "busy" | "stale_preview" | "revision_conflict" => BackendErrorCode::Busy,
        "cancelled" | "account_changed" => BackendErrorCode::Cancelled,
        "sign_in_required" | "unlock_required" | "secure_storage_denied" => {
            BackendErrorCode::PermissionDenied
        }
        "service_unavailable" | "unsupported_protocol" => BackendErrorCode::Unsupported,
        "outcome_unknown" => BackendErrorCode::OutcomeUnknown,
        "recovery_required" | "local_storage_unavailable" => BackendErrorCode::Persistence,
        "transport_failed" | "rate_limited" => BackendErrorCode::Provider,
        _ => BackendErrorCode::InvalidState,
    };
    let mut error = BackendError::new(code, reason);
    error.details = Some(serde_json::json!({"reason": reason}));
    error
}

pub(crate) fn document_error(value: crate::local_documents::DocumentError) -> BackendError {
    let reason = value.to_string();
    let code = if matches!(
        value,
        crate::local_documents::DocumentError::RuntimeBusy
            | crate::local_documents::DocumentError::SourceChanged
            | crate::local_documents::DocumentError::StalePreview
    ) {
        BackendErrorCode::Busy
    } else {
        BackendErrorCode::InvalidState
    };
    let mut result = BackendError::new(code, reason.clone());
    result.details = Some(serde_json::json!({"reason": reason}));
    result
}

impl From<openless_sync_client::Fault> for BackendError {
    fn from(value: openless_sync_client::Fault) -> Self {
        use openless_sync_client::Fault::*;
        error(match value {
            Integrity => "integrity_failed",
            Revoked => "device_revoked",
            Rollback => "rollback_detected",
            Missing => "vault_missing",
            State => "invalid_state",
            Busy | Precondition => "busy",
            Weak => "strong_etag_required",
            Format => "invalid_input",
            Limit => "payload_too_large",
            Storage => "local_storage_unavailable",
            Offline => "transport_failed",
            Status(401 | 403) => "sign_in_required",
            Status(429) => "rate_limited",
            Status(_) => "service_failed",
        })
    }
}
impl From<openless_sync_client::protocol::Fault> for BackendError {
    fn from(value: openless_sync_client::protocol::Fault) -> Self {
        openless_sync_client::Fault::from(value).into()
    }
}

#[cfg(test)]
tokio::task_local! {pub(crate) static TEST_BROKER_ORIGIN: String;}

#[cfg(test)]
tokio::task_local! {pub(crate) static INTERRUPT_PROJECTION: ();}
