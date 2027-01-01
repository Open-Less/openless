use super::bound_native::Failure;
use crate::{BackendError, BackendErrorCode, InsertOutcome};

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

pub fn deliver<T, E>(
    direct: impl FnOnce() -> Result<T, E>,
    fallback: impl FnOnce(E) -> Result<T, E>,
) -> Result<T, E> {
    match direct() {
        Ok(outcome) => Ok(outcome),
        Err(error) => fallback(error),
    }
}

pub fn finish_selection_paste(
    result: super::clipboard_delivery::PasteResult,
    backup: impl FnOnce() -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    match result {
        super::clipboard_delivery::PasteResult::Skipped => backup(),
        _ => result.outcome(),
    }
}

pub fn after_selection_rejection(
    error: crate::BackendError,
    paste: impl FnOnce() -> Result<crate::InsertOutcome, crate::BackendError>,
    backup: impl FnOnce() -> Result<crate::InsertOutcome, crate::BackendError>,
) -> Result<crate::InsertOutcome, crate::BackendError> {
    if error.code != crate::BackendErrorCode::Platform {
        // AX may still be processing the write. The caller can read the
        // original control again, but must never post Cmd+V here.
        return Err(error);
    }
    if error.message != Failure::Unavailable.message() {
        return backup();
    }
    // A rejected preflight has made no edit. Send exactly one guarded paste.
    paste()
}

/// A direct setter can return an error after editing. Only an explicit
/// pre-write refusal permits a clipboard copy. Never post a second edit.
pub fn direct_or_copy(
    write: impl FnOnce() -> Result<bool, Failure>,
    copy: impl FnOnce() -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    match write() {
        Ok(true) => Ok(InsertOutcome::Inserted),
        Err(Failure::WriteUnconfirmed) => Err(BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            "editor did not acknowledge the write",
        )),
        Ok(false)
        | Err(Failure::Unavailable | Failure::TargetChanged | Failure::SelectionChanged) => copy(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_or_failed_write_never_authorizes_another_clipboard_operation() {
        use super::super::clipboard_delivery::PasteResult;
        for result in [
            PasteResult::Failed,
            PasteResult::Protected,
            PasteResult::Cancelled,
            PasteResult::Secure,
            PasteResult::Uncertain,
            PasteResult::Unconfirmed { retained: true },
        ] {
            assert_eq!(
                finish_selection_paste(result, || panic!("not an unsubmitted selection")),
                result.outcome()
            );
        }
    }

    #[test]
    fn a_direct_setter_runs_once_and_only_rejection_can_copy() {
        for (result, expected_writes, expected_copies) in [
            (Ok(true), 1, 0),
            (Err(Failure::WriteUnconfirmed), 1, 0),
            (Ok(false), 0, 1),
            (Err(Failure::TargetChanged), 0, 1),
        ] {
            let mut writes = 0;
            let mut copies = 0;
            let outcome = direct_or_copy(
                || {
                    if matches!(result, Ok(true) | Err(Failure::WriteUnconfirmed)) {
                        writes += 1;
                    }
                    result
                },
                || {
                    copies += 1;
                    Ok(InsertOutcome::CopiedFallback)
                },
            );
            assert_eq!((writes, copies), (expected_writes, expected_copies));
            match result {
                Err(Failure::WriteUnconfirmed) => {
                    assert_eq!(outcome.unwrap_err().code, BackendErrorCode::OutcomeUnknown)
                }
                Ok(true) => assert_eq!(outcome.unwrap(), InsertOutcome::Inserted),
                _ => assert_eq!(outcome.unwrap(), InsertOutcome::CopiedFallback),
            }
        }
    }
}
