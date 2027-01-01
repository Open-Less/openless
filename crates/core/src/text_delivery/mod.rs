//! A delivery has one destination and one physical submission.
//! A receipt can confirm the result but never authorize another write.
pub mod bound_native;
pub mod captured_target;
pub mod clipboard_capture;
pub mod clipboard_delivery;
pub mod direct_delivery;
pub mod editor;
pub mod lease;
pub mod material_delivery;
pub mod non_native;
pub mod scalar_receipt;
pub mod target_position;
pub mod terminal;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Destination {
    Cursor,
    Terminal,
    Editor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    Allowed,
    Moved,
    Cancelled,
    Secure,
}

impl Destination {
    pub fn dictation(follow: bool, terminal: bool) -> Self {
        match (follow, terminal) {
            (true, _) => Self::Cursor,
            (false, true) => Self::Terminal,
            (false, false) => Self::Editor,
        }
    }

    pub fn check(
        self,
        cancelled: impl Fn() -> bool,
        secure: impl FnOnce() -> bool,
        same_window: impl FnOnce() -> bool,
        same_editor: impl FnOnce() -> bool,
    ) -> Permission {
        if cancelled() {
            return Permission::Cancelled;
        }
        if secure() {
            return Permission::Secure;
        }
        let current = match self {
            Self::Cursor => true,
            Self::Terminal => same_window(),
            Self::Editor => same_editor(),
        };
        if cancelled() {
            Permission::Cancelled
        } else if current {
            Permission::Allowed
        } else {
            Permission::Moved
        }
    }
}

impl TryFrom<crate::shared_types::InsertStatus> for crate::InsertOutcome {
    type Error = crate::BackendError;

    fn try_from(status: crate::shared_types::InsertStatus) -> Result<Self, Self::Error> {
        use crate::shared_types::InsertStatus;
        match status {
            InsertStatus::Inserted => Ok(Self::Inserted),
            InsertStatus::PasteSent => Ok(Self::PasteSent),
            InsertStatus::CopiedFallback => Ok(Self::CopiedFallback),
            InsertStatus::Failed | InsertStatus::NotRequested => Err(crate::BackendError::new(
                crate::BackendErrorCode::Platform,
                "desktop text insertion failed",
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryEvidence {
    EditorCaret(u64),
    Text,
}

pub fn needs_receipt(result: &Result<crate::InsertOutcome, crate::BackendError>) -> bool {
    matches!(result, Ok(crate::InsertOutcome::PasteSent))
        || result
            .as_ref()
            .is_err_and(|error| error.code == crate::BackendErrorCode::OutcomeUnknown)
}

/// Only an editor position can arm a subsequent Return. A terminal echo
/// confirms the text without proving a safe destination for another key.
pub fn verified_delivery_outcome(
    delivery: Result<crate::InsertOutcome, crate::BackendError>,
    evidence: Option<DeliveryEvidence>,
) -> Result<(crate::InsertOutcome, Option<u64>), crate::BackendError> {
    if let Some(evidence) = evidence.filter(|_| needs_receipt(&delivery)) {
        let position = match evidence {
            DeliveryEvidence::EditorCaret(caret) => Some(caret),
            DeliveryEvidence::Text => None,
        };
        return Ok((crate::InsertOutcome::Inserted, position));
    }
    delivery.map(|outcome| (outcome, None))
}

/// Reading the editor and submitting Return are separate decisions. A sent
/// shortcut alone proves neither. Never issue another edit from this path.
pub fn settle_paste(
    outcome: crate::InsertOutcome,
    epoch: Option<u64>,
    allow_return: bool,
    current: impl Fn() -> bool,
    readback: impl FnOnce() -> bool,
) -> (crate::InsertOutcome, Option<u64>) {
    if outcome != crate::InsertOutcome::PasteSent || !current() || !readback() || !current() {
        return (outcome, None);
    }
    (
        crate::InsertOutcome::Inserted,
        epoch.filter(|_| allow_return),
    )
}

/// A refusal must stop selection of another adapter and retain the original error.
pub fn refused_target(error: crate::BackendError) -> crate::ports::CapturedTextTarget {
    use crate::ports::{
        CapturedTextTarget, NoopHostContextAdapter, TextInserter, TextInsertionSession,
    };
    use std::sync::Arc;

    struct RefusedInput(crate::BackendError);
    impl TextInserter for RefusedInput {
        fn begin(
            &self,
            _: crate::SessionId,
            _: Arc<crate::DictationContext>,
        ) -> futures_util::future::BoxFuture<
            'static,
            Result<Arc<dyn TextInsertionSession>, crate::BackendError>,
        > {
            let error = self.0.clone();
            Box::pin(async move { Err(error) })
        }
    }
    CapturedTextTarget {
        inserter: Arc::new(RefusedInput(error)),
        host_context: Arc::new(NoopHostContextAdapter),
    }
}

/// An adapter must distinguish a rejected preflight from an unacknowledged
/// write. The latter is terminal, even if the destination now looks empty.
pub fn preflight_rejected(error: &crate::BackendError) -> bool {
    matches!(
        error.code,
        crate::BackendErrorCode::Unsupported | crate::BackendErrorCode::InvalidState
    )
}

pub async fn recover_rejected<F>(
    result: Result<crate::InsertOutcome, crate::BackendError>,
    enabled: bool,
    copy: impl FnOnce() -> F,
) -> Result<crate::InsertOutcome, crate::BackendError>
where
    F: std::future::Future<Output = Result<(), crate::BackendError>>,
{
    match result {
        Err(error) if enabled && preflight_rejected(&error) => {
            copy().await?;
            Ok(crate::InsertOutcome::CopiedFallback)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BackendError, BackendErrorCode, InsertOutcome};

    #[tokio::test]
    async fn protected_focus_never_offers_an_editor_or_clipboard_recovery() {
        let capture = super::refused_target(BackendError::new(
            BackendErrorCode::PermissionDenied,
            "protected",
        ));
        let error = capture
            .inserter
            .begin(crate::SessionId::new(), Default::default())
            .await
            .err()
            .expect("must reject before admission");
        assert_eq!(error.code, BackendErrorCode::PermissionDenied);
        assert!(!super::preflight_rejected(&error));
        assert!(capture.host_context.input_app().is_none());
    }

    #[test]
    fn an_observation_cannot_upgrade_a_refusal_or_arm_return_after_a_terminal_echo() {
        let partial = BackendError::new(BackendErrorCode::OutcomeUnknown, "unconfirmed");
        for delivery in [Ok(InsertOutcome::PasteSent), Err(partial)] {
            assert!(needs_receipt(&delivery));
            assert_eq!(
                verified_delivery_outcome(delivery.clone(), None),
                delivery.clone().map(|outcome| (outcome, None))
            );
            assert_eq!(
                verified_delivery_outcome(delivery.clone(), Some(DeliveryEvidence::Text)),
                Ok((InsertOutcome::Inserted, None))
            );
            assert_eq!(
                verified_delivery_outcome(delivery, Some(DeliveryEvidence::EditorCaret(23))),
                Ok((InsertOutcome::Inserted, Some(23)))
            );
        }
        for result in [
            Ok(InsertOutcome::CopiedFallback),
            Err(BackendError::new(BackendErrorCode::Cancelled, "cancelled")),
        ] {
            assert!(!needs_receipt(&result));
            assert_eq!(
                verified_delivery_outcome(result.clone(), Some(DeliveryEvidence::EditorCaret(23))),
                result.map(|outcome| (outcome, None))
            );
        }
    }

    #[tokio::test]
    async fn copy_is_only_available_after_a_known_rejection_and_requires_its_own_receipt() {
        for code in [
            BackendErrorCode::Cancelled,
            BackendErrorCode::OutcomeUnknown,
            BackendErrorCode::PermissionDenied,
        ] {
            let original = BackendError::new(code, "not eligible");
            assert_eq!(
                recover_rejected(Err(original.clone()), true, || async {
                    panic!("no clipboard write")
                })
                .await,
                Err(original)
            );
        }
        for delivered in [
            InsertOutcome::Inserted,
            InsertOutcome::PasteSent,
            InsertOutcome::CopiedFallback,
        ] {
            assert_eq!(
                recover_rejected(Ok(delivered), true, || async { panic!("already sent") }).await,
                Ok(delivered)
            );
        }
        let refusal = BackendError::new(BackendErrorCode::InvalidState, "no write");
        assert_eq!(
            recover_rejected(Err(refusal.clone()), false, || async {
                panic!("forbidden")
            })
            .await,
            Err(refusal.clone())
        );
        assert_eq!(
            recover_rejected(Err(refusal.clone()), true, || async { Ok(()) }).await,
            Ok(InsertOutcome::CopiedFallback)
        );
        let protected = BackendError::new(BackendErrorCode::Platform, "protected");
        assert_eq!(
            recover_rejected(Err(refusal), true, || async { Err(protected.clone()) }).await,
            Err(protected)
        );
    }

    #[test]
    fn current_cursor_never_needs_the_old_control_the_epoch_or_a_receipt() {
        for terminal in [true, false] {
            let cursor = Destination::dictation(true, terminal);
            for (cancelled, secure, decision) in [
                (true, false, Permission::Cancelled),
                (false, true, Permission::Secure),
                (false, false, Permission::Allowed),
            ] {
                assert_eq!(
                    cursor.check(
                        || cancelled,
                        || secure,
                        || panic!("old window"),
                        || panic!("old editor")
                    ),
                    decision
                );
            }
        }
    }

    #[test]
    fn a_pinned_terminal_only_requires_the_same_app_and_window() {
        for same in [false, true] {
            let target = Destination::dictation(false, true);
            assert_eq!(
                target.check(|| false, || false, || same, || panic!("old caret")),
                if same {
                    Permission::Allowed
                } else {
                    Permission::Moved
                }
            );
        }
        assert_eq!(
            Destination::dictation(false, false).check(
                || false,
                || false,
                || panic!("weak identity"),
                || false
            ),
            Permission::Moved
        );
    }
}
