use crate::types::InsertStatus;
use crate::insertion::windows_ime_ipc::{submit_text, ImeSubmitRequest, WindowsImeIpcError};
use openless_windows::ime_protocol::ImeSubmitStatus;

#[derive(Debug)]
pub enum WindowsImeSessionError {
    Ipc(String),
    TargetChanged,
    TargetUnavailable(String),
    Busy(String),
    NotDispatched(String),
    CompositionConflict(String),
    CompositionRecoveryRequired(String),
    OutcomeUnknown(String),
}

impl std::fmt::Display for WindowsImeSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TargetChanged => write!(f, "dictation target changed before TSF submission"),
            Self::Ipc(message)
            | Self::TargetUnavailable(message)
            | Self::Busy(message)
            | Self::NotDispatched(message)
            | Self::CompositionConflict(message)
            | Self::CompositionRecoveryRequired(message)
            | Self::OutcomeUnknown(message) => {
                write!(f, "{message}")
            }
        }
    }
}

impl std::error::Error for WindowsImeSessionError {}

impl WindowsImeSessionError {
    pub fn is_outcome_unknown(&self) -> bool {
        matches!(self, Self::OutcomeUnknown(_))
    }

    pub fn is_target_unavailable(&self) -> bool {
        matches!(self, Self::TargetUnavailable(_))
    }

    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Busy(_))
    }

    pub fn is_composition_conflict(&self) -> bool {
        matches!(self, Self::CompositionConflict(_))
    }

    pub fn is_composition_recovery_required(&self) -> bool {
        matches!(self, Self::CompositionRecoveryRequired(_))
    }

    pub fn is_not_dispatched(&self) -> bool {
        matches!(self, Self::NotDispatched(_))
    }
}

fn map_ipc_error(error: WindowsImeIpcError) -> WindowsImeSessionError {
    match error {
        WindowsImeIpcError::TargetChanged => WindowsImeSessionError::TargetChanged,
        WindowsImeIpcError::NoReadyClient => {
            WindowsImeSessionError::TargetUnavailable(error.to_string())
        }
        WindowsImeIpcError::Busy(_) => WindowsImeSessionError::Busy(error.to_string()),
        error if error.is_outcome_unknown() => {
            WindowsImeSessionError::OutcomeUnknown(error.to_string())
        }
        error => WindowsImeSessionError::Ipc(error.to_string()),
    }
}

fn map_submit_status(status: ImeSubmitStatus) -> Result<InsertStatus, WindowsImeSessionError> {
    match status {
        ImeSubmitStatus::Committed => Ok(InsertStatus::Inserted),
        ImeSubmitStatus::CompositionRecoveryRequired => {
            Err(WindowsImeSessionError::CompositionRecoveryRequired(
                "the prior process still owns the native TSF composition".to_string(),
            ))
        }
        ImeSubmitStatus::CompositionConflict => Err(WindowsImeSessionError::CompositionConflict(
            "another dictation still owns a live TSF composition".to_string(),
        )),
        ImeSubmitStatus::NotDispatched => Err(WindowsImeSessionError::NotDispatched(
            "TSF edit session was rejected before dispatch".to_string(),
        )),
    }
}

pub(crate) async fn submit_guarded(
    request: ImeSubmitRequest,
    can_dispatch: impl Fn() -> bool + Send + 'static,
) -> Result<InsertStatus, WindowsImeSessionError> {
    let status = submit_text(request, can_dispatch)
        .await
        .map_err(map_ipc_error)?;
    map_submit_status(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_windows::ime_protocol::ImeSubmitOp;

    #[test]
    fn ipc_errors_map_busy_target_unavailable_and_outcome_unknown_distinctly() {
        assert!(matches!(
            map_ipc_error(WindowsImeIpcError::TargetChanged),
            WindowsImeSessionError::TargetChanged
        ));
        let busy = map_ipc_error(WindowsImeIpcError::Busy("busy".to_string()));
        assert!(busy.is_busy());
        assert!(!busy.is_outcome_unknown());
        assert!(!busy.is_not_dispatched());
        assert!(matches!(busy, WindowsImeSessionError::Busy(_)));

        let unavailable = map_ipc_error(WindowsImeIpcError::NoReadyClient);
        assert!(unavailable.is_target_unavailable());
        assert!(!unavailable.is_busy());

        let unknown = map_ipc_error(WindowsImeIpcError::OutcomeUnknown("unknown".to_string()));
        assert!(unknown.is_outcome_unknown());
        assert!(!unknown.is_busy());

        for error in [
            WindowsImeIpcError::Protocol("bad".to_string()),
            WindowsImeIpcError::Io("io".to_string()),
        ] {
            let mapped = map_ipc_error(error);
            assert!(matches!(mapped, WindowsImeSessionError::Ipc(_)));
            assert!(!mapped.is_outcome_unknown());
            assert!(!mapped.is_busy());
        }
    }

    #[test]
    fn submit_statuses_keep_conflict_recovery_and_not_dispatched_distinct() {
        assert_eq!(
            map_submit_status(ImeSubmitStatus::Committed).unwrap(),
            InsertStatus::Inserted
        );
        assert!(map_submit_status(ImeSubmitStatus::CompositionConflict)
            .unwrap_err()
            .is_composition_conflict());
        assert!(
            map_submit_status(ImeSubmitStatus::CompositionRecoveryRequired)
                .unwrap_err()
                .is_composition_recovery_required()
        );
        assert!(map_submit_status(ImeSubmitStatus::NotDispatched)
            .unwrap_err()
            .is_not_dispatched());
    }

    #[test]
    fn outcome_unknown_is_distinct_from_a_definite_ipc_failure() {
        assert!(WindowsImeSessionError::OutcomeUnknown("fixture".to_string()).is_outcome_unknown());
        assert!(!WindowsImeSessionError::Ipc("fixture".to_string()).is_outcome_unknown());
    }

    #[tokio::test]
    async fn submit_without_a_target_reports_target_unavailable() {
        let error = submit_guarded(
            ImeSubmitRequest {
                session_id: "session-1".to_string(),
                text: "hello".to_string(),
                target: None,
                op: ImeSubmitOp::Commit,
                composition_owner: 0,
                composition_process_id: 0,
                allow_same_process_fallback: false,
            },
            || panic!("missing target must fail before dispatch"),
        )
        .await
        .unwrap_err();

        assert!(matches!(
            error,
            WindowsImeSessionError::TargetUnavailable(_)
        ));
        assert!(error.is_target_unavailable());
        assert!(!error.is_outcome_unknown());
        assert!(!error.is_busy());
    }
}
