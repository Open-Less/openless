use super::bound_native::Failure;
use openless_core::{BackendError, BackendErrorCode, InsertOutcome};

pub fn replace_value<E>(
    preflight: impl FnOnce() -> Result<(), String>,
    selection_current: impl FnOnce() -> bool,
    identity_current: impl Fn() -> bool,
    submit: impl FnOnce() -> Result<(), E>,
    confirm: impl FnOnce() -> Result<bool, E>,
) -> Result<(), String> {
    preflight()?;
    if !selection_current() {
        return Err(Failure::Unavailable.message().into());
    }
    submit_and_confirm(identity_current, submit, confirm)
}

pub fn submit_and_confirm<E>(
    identity_current: impl Fn() -> bool,
    submit: impl FnOnce() -> Result<(), E>,
    confirm: impl FnOnce() -> Result<bool, E>,
) -> Result<(), String> {
    submit().map_err(|_| Failure::WriteUnconfirmed.message().to_string())?;
    if !identity_current() {
        return Err(Failure::WriteUnconfirmed.message().into());
    }
    match confirm() {
        Ok(true) if identity_current() => Ok(()),
        _ => Err(Failure::WriteUnconfirmed.message().into()),
    }
}

pub fn native_result(result: Result<(), String>) -> Result<InsertOutcome, BackendError> {
    result.map(|()| InsertOutcome::Inserted).map_err(|reason| {
        BackendError::new(
            if reason == Failure::WriteUnconfirmed.message() {
                BackendErrorCode::OutcomeUnknown
            } else {
                BackendErrorCode::Platform
            },
            reason,
        )
    })
}

pub fn fallback_result(
    mut error: BackendError,
    fallback: Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    if error.code == BackendErrorCode::OutcomeUnknown {
        error.details = Some(serde_json::json!({
            "original_saved": true,
            "result_copied": matches!(fallback, Ok(InsertOutcome::CopiedFallback)),
        }));
        Err(error)
    } else {
        fallback
    }
}

pub fn deliver<T, E>(
    direct: impl FnOnce() -> Result<T, E>,
    fallback: impl FnOnce(E) -> Result<T, E>,
) -> Result<T, E> {
    match direct() {
        Ok(outcome) => Ok(outcome),
        Err(error) => fallback(error),
    }
}

pub fn recover_with_paste(
    error: BackendError,
    confirmed: impl FnOnce() -> bool,
    paste: impl FnOnce() -> openless_core::shared_types::InsertStatus,
    fallback: impl FnOnce() -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    use openless_core::shared_types::InsertStatus;
    // A failed setter may still commit asynchronously. The only safe
    // recovery is observation of the same control, never another edit.
    if error.code == BackendErrorCode::OutcomeUnknown {
        return if confirmed() {
            Ok(InsertOutcome::Inserted)
        } else {
            Err(error)
        };
    }
    if error.code != BackendErrorCode::Platform || error.message != Failure::Unavailable.message() {
        return fallback();
    }
    match paste() {
        InsertStatus::Inserted => Ok(InsertOutcome::Inserted),
        InsertStatus::CopiedFallback => Ok(InsertOutcome::CopiedFallback),
        InsertStatus::PasteSent => fallback_result(
            BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                Failure::WriteUnconfirmed.message(),
            ),
            Ok(InsertOutcome::CopiedFallback),
        ),
        _ => fallback_result(error, fallback()),
    }
}
