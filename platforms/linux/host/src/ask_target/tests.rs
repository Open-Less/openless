use super::*;
use std::sync::atomic::AtomicUsize;
struct Native {
    writes: AtomicUsize,
    uncertain: bool,
}
impl AskNativeTarget for Native {
    fn selection(&self) -> Option<String> {
        None
    }
    fn has_caret(&self) -> bool {
        true
    }
    fn deliver(
        &self,
        _operation: AskWriteOperation,
        _text: &str,
        claim: Box<dyn FnOnce() -> bool + Send>,
    ) -> Result<(), BackendError> {
        if !claim() {
            return Err(stale());
        }
        self.writes.fetch_add(1, Ordering::AcqRel);
        if self.uncertain {
            Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "lost native reply",
            ))
        } else {
            Ok(())
        }
    }
}
#[test]
fn native_dispatch_needs_an_observed_postimage_before_claiming_written() {
    assert!(verify_receipt(|| Ok(1), std::time::Duration::ZERO).is_ok());
    for status in [0, -1] {
        assert_eq!(
            verify_receipt(|| Ok(status), std::time::Duration::ZERO)
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
    }
    let mut replies = [Ok(0), Ok(1)].into_iter();
    assert!(verify_receipt(
        || replies.next().unwrap(),
        std::time::Duration::from_secs(1)
    )
    .is_ok());
}

#[test]
fn denied_claim_never_dispatches_a_native_effect() {
    let native = Native {
        writes: AtomicUsize::new(0),
        uncertain: false,
    };
    let attempted = AtomicBool::new(false);
    assert_eq!(
        deliver_once(
            &native,
            &attempted,
            AskWriteOperation::Insert,
            "text",
            Box::new(|| false)
        ),
        AskWriteOutcome::NotWritten
    );
    assert_eq!(native.writes.load(Ordering::Acquire), 0);
}
#[test]
fn a_lost_native_receipt_is_unknown_and_never_replayed() {
    let native = Native {
        writes: AtomicUsize::new(0),
        uncertain: true,
    };
    let attempted = AtomicBool::new(false);
    assert_eq!(
        deliver_once(
            &native,
            &attempted,
            AskWriteOperation::Insert,
            "text",
            Box::new(|| true)
        ),
        AskWriteOutcome::Unknown
    );
    assert_eq!(
        deliver_once(
            &native,
            &attempted,
            AskWriteOperation::Insert,
            "text",
            Box::new(|| true)
        ),
        AskWriteOutcome::NotWritten
    );
    assert_eq!(native.writes.load(Ordering::Acquire), 1);
}
#[test]
fn successful_write_is_single_use_for_both_operations() {
    for operation in [AskWriteOperation::Insert, AskWriteOperation::Replace] {
        let native = Native {
            writes: AtomicUsize::new(0),
            uncertain: false,
        };
        let attempted = AtomicBool::new(false);
        assert_eq!(
            deliver_once(&native, &attempted, operation, "text", Box::new(|| true)),
            AskWriteOutcome::Written
        );
        assert_eq!(
            deliver_once(
                &native,
                &attempted,
                operation,
                "duplicate",
                Box::new(|| true)
            ),
            AskWriteOutcome::NotWritten
        );
        assert_eq!(native.writes.load(Ordering::Acquire), 1);
    }
}
