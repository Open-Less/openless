//! Invocation-bound standalone Ask writeback. No synthetic paste, focus
//! stealing, PRIMARY selection or recapture at delivery time.
#[cfg(test)]
mod tests;
use futures_util::future::BoxFuture;
use openless_core::{
    ask::{AskWriteClaim, AskWriteOperation, AskWriteOutcome, AskWriter},
    BackendError, BackendErrorCode,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Native implementations validate their retained snapshot before claiming the
/// effect. A false claim is a hard no-write boundary, not a clipboard fallback.
pub trait AskNativeTarget: Send + Sync {
    fn available(&self) -> bool {
        true
    }
    fn selection(&self) -> Option<String>;
    fn has_caret(&self) -> bool;
    fn deliver(
        &self,
        operation: AskWriteOperation,
        text: &str,
        claim: Box<dyn FnOnce() -> bool + Send>,
    ) -> Result<(), BackendError>;
}

pub fn capture_ask_target(access: &crate::TextAccess) -> Option<Arc<dyn AskNativeTarget>> {
    if crate::session_lifecycle::capture_blocked() {
        return None;
    }
    if crate::fcitx5::focused_input_program().is_some_and(|program| {
        !program.to_ascii_lowercase().contains("openless")
            && !crate::host_context::is_sensitive_program(&program)
    }) {
        if let Some(target) = FcitxTarget::capture() {
            return Some(Arc::new(target));
        }
    }
    access
        .capture_ask_field()
        .ok()
        .map(|field| Arc::new(field) as Arc<dyn AskNativeTarget>)
}
struct FcitxTarget {
    ticket: String,
    selection: Option<String>,
    used: AtomicBool,
}
impl FcitxTarget {
    fn capture() -> Option<Self> {
        let ticket = uuid::Uuid::new_v4().to_string();
        let mut target = Self {
            ticket,
            selection: None,
            used: AtomicBool::new(false),
        };
        // An old addon lacks this method; do not silently use its weaker
        // ordinary-dictation entry point. AT-SPI or retained result is safe.
        let captured = crate::fcitx5::send_bool_message("CaptureAskTarget", |message| {
            message.append1(target.ticket.clone())
        })
        .ok()?;
        if !captured {
            return None;
        }
        let text = crate::fcitx5::send_string_message("AskTargetSelection", |message| {
            message.append1(target.ticket.clone())
        })
        .ok()?;
        target.selection = (!text.is_empty()).then_some(text);
        Some(target)
    }
}
impl Drop for FcitxTarget {
    fn drop(&mut self) {
        let ticket = self.ticket.clone();
        // Cleanup must not hold the coordinator/state lock across D-Bus.
        let _ = std::thread::Builder::new()
            .name("openless-ask-release".into())
            .spawn(move || {
                let _ = crate::fcitx5::send_bool_message("CancelDictationTarget", |message| {
                    message.append1(ticket)
                });
            });
    }
}
impl AskNativeTarget for FcitxTarget {
    fn available(&self) -> bool {
        !self.used.load(Ordering::Acquire)
    }
    fn selection(&self) -> Option<String> {
        self.selection.clone()
    }
    fn has_caret(&self) -> bool {
        self.selection.is_none()
    }
    fn deliver(
        &self,
        operation: AskWriteOperation,
        text: &str,
        claim: Box<dyn FnOnce() -> bool + Send>,
    ) -> Result<(), BackendError> {
        let replace = operation == AskWriteOperation::Replace;
        if self.used.swap(true, Ordering::AcqRel) {
            return Err(stale());
        }
        if replace != self.selection.is_some() || !claim() {
            return Err(stale());
        }
        match crate::fcitx5::send_bool_message("CommitAskTarget", |message| {
            message.append3(self.ticket.clone(), text, replace)
        }) {
            Ok(true) => verify_receipt(
                || crate::fcitx5::ask_target_status(&self.ticket),
                std::time::Duration::from_millis(300),
            ),
            Ok(false) => Err(stale()),
            Err(_) => Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "Ask native write acknowledgement was lost",
            )),
        }
    }
}
impl AskNativeTarget for crate::text_access::AskField {
    fn available(&self) -> bool {
        self.available()
    }
    fn selection(&self) -> Option<String> {
        self.selection()
    }
    fn has_caret(&self) -> bool {
        true
    }
    fn deliver(
        &self,
        operation: AskWriteOperation,
        text: &str,
        claim: Box<dyn FnOnce() -> bool + Send>,
    ) -> Result<(), BackendError> {
        self.write(operation == AskWriteOperation::Replace, text, claim)
    }
}
fn verify_receipt(
    mut read: impl FnMut() -> Result<i32, BackendError>,
    timeout: std::time::Duration,
) -> Result<(), BackendError> {
    let started = std::time::Instant::now();
    loop {
        match read() {
            Ok(1) => return Ok(()),
            Ok(0) if started.elapsed() < timeout => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            _ => {
                return Err(BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    "Ask target did not acknowledge the expected postimage",
                ))
            }
        }
    }
}

fn stale() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidState,
        "Ask target was changed or revoked",
    )
}

fn deliver_once(
    target: &dyn AskNativeTarget,
    attempted: &AtomicBool,
    operation: AskWriteOperation,
    text: &str,
    admission: Box<dyn FnOnce() -> bool + Send>,
) -> AskWriteOutcome {
    if attempted.swap(true, Ordering::AcqRel) {
        return AskWriteOutcome::NotWritten;
    }
    match target.deliver(operation, text, admission) {
        Ok(()) => AskWriteOutcome::Written,
        Err(error) if error.code == BackendErrorCode::OutcomeUnknown => AskWriteOutcome::Unknown,
        Err(_) => AskWriteOutcome::NotWritten,
    }
}

pub struct LinuxAskWriter {
    target: Arc<dyn AskNativeTarget>,
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    attempted: Arc<AtomicBool>,
}
impl LinuxAskWriter {
    pub fn new(
        target: Arc<dyn AskNativeTarget>,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            target,
            current,
            attempted: Arc::default(),
        }
    }
}
impl AskWriter for LinuxAskWriter {
    fn has_original_caret(&self) -> bool {
        self.target.has_caret()
    }
    fn write(
        &self,
        operation: AskWriteOperation,
        text: String,
        claim: AskWriteClaim,
    ) -> BoxFuture<'_, AskWriteOutcome> {
        let target = self.target.clone();
        let current = self.current.clone();
        let attempted = self.attempted.clone();
        Box::pin(async move {
            let eligible = claim.still_current();
            let write = tokio::task::spawn_blocking(move || {
                if !current() || !eligible() || crate::session_lifecycle::capture_blocked() {
                    return AskWriteOutcome::NotWritten;
                }
                let admission = Box::new(move || {
                    current()
                        && eligible()
                        && !crate::session_lifecycle::capture_blocked()
                        && claim.claim()
                });
                deliver_once(target.as_ref(), &attempted, operation, &text, admission)
            })
            .await;
            write.unwrap_or(AskWriteOutcome::Unknown)
        })
    }
}
