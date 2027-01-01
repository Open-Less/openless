#[cfg(target_os = "macos")]
pub(crate) mod macos_streaming_input;
#[cfg(target_os = "macos")]
pub(crate) mod unicode_keystroke;
#[cfg(windows)]
pub(crate) mod windows_ime_ipc;
#[cfg(windows)]
pub(crate) mod windows_ime_session;
#[cfg_attr(target_os = "macos", path = "insertion/macos/mod.rs")]
#[cfg_attr(windows, path = "insertion/windows/mod.rs")]
pub(crate) mod native;

use crate::dictation_references::{ClipboardWrites, References};
use crate::selection::SelectionInsertionTarget;
use crate::types::PasteShortcut;
use openless_core::text_delivery::lease::{
    ClipboardError, ClipboardSnapshot, LeaseBackend, LeaseCoordinator, WriteIntent, WriteOutcome,
    WriteReceipt, DEFAULT_CONSUMPTION_WINDOW,
};
use openless_core::text_delivery::{
    clipboard_delivery::{CopyMode, PasteMode, PasteResult},
    Permission,
};
use std::sync::Arc;

pub(crate) use openless_core::text_delivery::clipboard_delivery;
pub(crate) use openless_core::text_delivery::material_delivery;

pub(crate) use native::owned_clipboard;

struct NativeLeaseBackend(ClipboardWrites);

impl LeaseBackend for NativeLeaseBackend {
    fn current_revision(&self) -> Option<u64> {
        owned_clipboard::sequence()
    }

    fn restore_if_revision(
        &self,
        snapshot: &ClipboardSnapshot,
        expected: u64,
    ) -> Result<bool, String> {
        restore_snapshot(&self.0, snapshot, expected).map(|revision| revision.is_some())
    }
}

pub(crate) fn clipboard_sequence() -> Option<u64> {
    owned_clipboard::sequence()
}

#[derive(Clone)]
pub(crate) struct Clipboard {
    leases: Arc<LeaseCoordinator>,
    pub(crate) references: Arc<References>,
}

impl Clipboard {
    pub(crate) fn new() -> Self {
        let references = Arc::new(References::default());
        let backend = NativeLeaseBackend(references.writes.clone());
        Self {
            leases: LeaseCoordinator::new(Arc::new(backend)),
            references,
        }
    }

    pub(crate) fn session(&self) -> clipboard_delivery::ClipboardSession {
        clipboard_delivery::ClipboardSession::Deferred(self.leases.clone())
    }

    pub(crate) fn flush_on_exit(&self) {
        self.leases.flush_on_exit();
    }

    pub(crate) fn copy(
        &self,
        text: &str,
        mode: CopyMode,
        still_current: impl FnOnce() -> bool,
    ) -> Result<Option<u64>, String> {
        clipboard_delivery::copy(
            &mut NativeClipboardDelivery::new(self, PasteShortcut::CtrlV, None),
            text,
            mode,
            still_current,
        )
    }

    pub(crate) fn for_dictation(&self, original: Option<u64>) -> DictationClipboard {
        DictationClipboard {
            owner: self.clone(),
            original,
        }
    }
}

/// Deferred insertion must use the revision captured with the recording target.
#[derive(Clone)]
pub(crate) struct DictationClipboard {
    owner: Clipboard,
    original: Option<u64>,
}

impl DictationClipboard {
    /// Core requests this copy after a settled stream or a verified rollback.
    /// Manual clipboard actions use the explicit-copy path.
    pub(crate) fn preserve_transcript(
        &self,
        text: String,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        use openless_core::{BackendError, BackendErrorCode};
        let clipboard = self.clone();
        Box::pin(async move {
            crate::desktop_host::runtime::spawn_blocking(move || {
                clipboard.copy_recovery(&text, || {
                    cancelled.load(std::sync::atomic::Ordering::Acquire)
                })
            })
            .await
            .map_err(|error| {
                BackendError::new(BackendErrorCode::OutcomeUnknown, error.to_string())
            })?
        })
    }

    pub(crate) fn recover_text(
        &self,
        text: &str,
        target: &SelectionInsertionTarget,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
        self.copy_recovery(text, || {
            cancelled.load(std::sync::atomic::Ordering::Acquire)
                || crate::selection::selection_insertion_target_is_cancelled(target)
        })?;
        Ok(openless_core::InsertOutcome::CopiedFallback)
    }

    fn copy_recovery(
        &self,
        text: &str,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), openless_core::BackendError> {
        use openless_core::{BackendError, BackendErrorCode};
        let copied = self
            .owner
            .copy(text, CopyMode::Recovery(self.original), || {
                !cancelled() && !crate::selection::secure_input_focused()
            })
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error))?;
        match copied {
            Some(_) => Ok(()),
            None if cancelled() => Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation cancelled",
            )),
            None => Err(BackendError::new(
                BackendErrorCode::Platform,
                "insert_clipboard_protected",
            )),
        }
    }

    pub(crate) fn paste(
        &self,
        target: Option<&SelectionInsertionTarget>,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        check: impl FnMut() -> Permission,
    ) -> PasteResult {
        self.owner.paste(
            target,
            text,
            restore,
            shortcut,
            PasteMode::Dictation(self.original),
            check,
        )
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn session(&self) -> clipboard_delivery::ClipboardSession {
        self.owner.session()
    }

    pub(crate) fn paste_materials(
        &self,
        destination: Option<&SelectionInsertionTarget>,
        plan: &material_delivery::ClipboardPlan,
        restore: bool,
        shortcut: PasteShortcut,
        target: impl material_delivery::MaterialTarget,
    ) -> material_delivery::DeliveryResult {
        let mut clipboard = NativeClipboardDelivery::new(&self.owner, shortcut, destination);
        material_delivery::deliver(&mut clipboard, plan, restore, target)
    }
}

impl Clipboard {
    pub(crate) fn paste(
        &self,
        target: Option<&SelectionInsertionTarget>,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        mode: PasteMode,
        check: impl FnMut() -> Permission,
    ) -> PasteResult {
        let mut clipboard = NativeClipboardDelivery::new(self, shortcut, target);
        clipboard_delivery::paste(&mut clipboard, text, restore, mode, check, None)
    }

    pub(crate) fn capture_selection(
        &self,
        target: &SelectionInsertionTarget,
    ) -> Result<(Option<String>, Option<u64>), String> {
        use openless_core::text_delivery::clipboard_capture::{
            capture_with_restore, ClipboardPollOutcome,
        };

        let session = self.session();
        let _delivery = session.capture();

        let mut capture = SelectionCopy {
            target,
            original: *target.original_clipboard.lock(),
            writes: &self.references.writes,
            restored_sequence: None,
        };
        let (post_ok, outcome) = capture_with_restore(&mut capture)?;
        if outcome == ClipboardPollOutcome::Protected {
            return Err("insert_clipboard_protected".into());
        }
        if !post_ok {
            return Err("failed to dispatch copy shortcut".into());
        }
        let text = match outcome {
            ClipboardPollOutcome::Unchanged => return Ok((None, capture.original)),
            ClipboardPollOutcome::Captured(text) if !text.is_empty() => Some(text),
            _ => None,
        };
        Ok((text, capture.restored_sequence))
    }
}

struct NativeClipboardDelivery<'a> {
    owner: &'a Clipboard,
    shortcut: PasteShortcut,
    receipt: Option<WriteReceipt>,
    failed_clear: Option<WriteReceipt>,
    #[cfg(target_os = "macos")]
    pid: Option<i32>,
}

impl<'a> NativeClipboardDelivery<'a> {
    fn observe_write(
        &mut self,
        result: Result<WriteOutcome, ClipboardError>,
    ) -> Result<WriteOutcome, String> {
        self.failed_clear = match &result {
            Err(ClipboardError::ClearedBeforeFailure(receipt)) => Some(*receipt),
            _ => None,
        };
        result.map_err(|error| error.to_string())
    }

    fn new(
        owner: &'a Clipboard,
        shortcut: PasteShortcut,
        _target: Option<&SelectionInsertionTarget>,
    ) -> Self {
        Self {
            owner,
            shortcut,
            receipt: None,
            failed_clear: None,
            #[cfg(target_os = "macos")]
            pid: _target.and_then(crate::selection::process_for_target),
        }
    }
}

impl material_delivery::MaterialClipboard for NativeClipboardDelivery<'_> {
    fn write_image(
        &mut self,
        path: &std::path::Path,
        expected: Option<u64>,
    ) -> Result<bool, String> {
        let _own_write = self.owner.references.writes.begin();
        match self.observe_write(owned_clipboard::write_image(path, expected))? {
            WriteOutcome::Written(receipt) => {
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }
}

impl clipboard_delivery::ClipboardDelivery for NativeClipboardDelivery<'_> {
    fn text(&mut self) -> Result<Option<String>, String> {
        owned_clipboard::read_text().map_err(|error| error.to_string())
    }

    fn backup_snapshot(&mut self) -> Result<(ClipboardSnapshot, Option<u64>), String> {
        owned_clipboard::snapshot()
            .map(|(snapshot, revision)| (snapshot, Some(revision)))
            .map_err(|error| error.to_string())
    }

    fn restore_items(
        &mut self,
        items: &[openless_core::text_delivery::lease::ClipboardItem],
        expected: u64,
    ) -> Result<bool, String> {
        let _own_write = self.owner.references.writes.begin();
        match owned_clipboard::restore_items(items, expected).map_err(|error| error.to_string())? {
            WriteOutcome::Written(receipt) => {
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn write_text(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: WriteIntent,
    ) -> Result<bool, String> {
        let _own_write = self.owner.references.writes.begin();
        match self.observe_write(owned_clipboard::write_text(text, expected, intent))? {
            WriteOutcome::Written(receipt) => {
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn clear_if_revision(&mut self, expected: u64) -> Result<bool, String> {
        let _own_write = self.owner.references.writes.begin();
        match owned_clipboard::clear_if_revision(expected).map_err(|error| error.to_string())? {
            WriteOutcome::Written(receipt) => {
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn requires_rollback_snapshot(&self) -> bool {
        // Both NSPasteboard and Win32 can clear before publication fails.
        true
    }

    fn take_owned_failed_clear(&mut self) -> Option<u64> {
        self.failed_clear
            .take()
            .filter(owned_clipboard::owns)
            .map(|r| r.revision)
    }

    fn verifies_write_natively(&self) -> bool {
        true
    }

    fn owned_sequence(&self) -> Option<u64> {
        self.receipt.map(|receipt| receipt.revision)
    }

    fn owns_write(&mut self, revision: Option<u64>) -> bool {
        self.receipt.as_ref().is_some_and(|receipt| {
            Some(receipt.revision) == revision && owned_clipboard::owns(receipt)
        })
    }

    fn sequence(&self) -> Option<u64> {
        clipboard_sequence()
    }

    #[cfg(windows)]
    fn prepare_paste(&mut self) {
        native::prepare_paste(self.shortcut);
    }

    fn paste(
        &mut self,
        current: impl FnOnce(&mut Self) -> bool,
    ) -> Result<(), clipboard_delivery::DispatchError> {
        native::paste(
            self.shortcut,
            #[cfg(target_os = "macos")]
            self.pid,
            || current(self),
        )
    }

    fn wait_for_consumption(&mut self) {
        std::thread::sleep(DEFAULT_CONSUMPTION_WINDOW);
    }

    fn session(&self) -> clipboard_delivery::ClipboardSession {
        self.owner.session()
    }
}

struct SelectionCopy<'a> {
    target: &'a SelectionInsertionTarget,
    original: Option<u64>,
    writes: &'a ClipboardWrites,
    restored_sequence: Option<u64>,
}

impl openless_core::text_delivery::clipboard_capture::ClipboardCapture for SelectionCopy<'_> {
    type Error = String;

    fn backup(&mut self) -> Result<(ClipboardSnapshot, u64), Self::Error> {
        let (snapshot, revision) = owned_clipboard::snapshot().map_err(|error| error.to_string())?;
        // Only a restore of the captured original can advance the selection's revision.
        if self.original != Some(revision) {
            return Err("insert_clipboard_protected".into());
        }
        Ok((snapshot, revision))
    }

    fn copy_selection(
        &mut self,
        before: u64,
    ) -> (
        bool,
        openless_core::text_delivery::clipboard_capture::ClipboardPollOutcome,
        u64,
    ) {
        use openless_core::text_delivery::clipboard_capture::ClipboardPollOutcome;

        if !native::copy_selection(|| {
            !crate::selection::secure_input_focused()
                && crate::selection::capture_is_current(self.target)
                && clipboard_sequence() == Some(before)
        }) {
            return (false, ClipboardPollOutcome::Unchanged, before);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(220);
        while std::time::Instant::now() < deadline {
            if let Some(current) = clipboard_sequence() {
                if current != before {
                    return match owned_clipboard::read_text() {
                        Ok(Some(text)) if !text.is_empty() => {
                            (true, ClipboardPollOutcome::Captured(text), current)
                        }
                        Err(
                            ClipboardError::Protected
                            | ClipboardError::TooLarge
                            | ClipboardError::OwnershipLost,
                        ) => (true, ClipboardPollOutcome::Protected, current),
                        _ => (true, ClipboardPollOutcome::Unreadable, current),
                    };
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        (true, ClipboardPollOutcome::Unchanged, before)
    }

    fn sequence(&self) -> Option<u64> {
        clipboard_sequence()
    }

    fn restore_if_current(&mut self, snapshot: &ClipboardSnapshot, expected: u64) {
        match restore_snapshot(self.writes, snapshot, expected) {
            Ok(revision) => self.restored_sequence = revision,
            Err(error) => log::warn!("[selection] clipboard restore failed: {error}"),
        }
    }
}

fn restore_snapshot(
    writes: &ClipboardWrites,
    snapshot: &ClipboardSnapshot,
    expected: u64,
) -> Result<Option<u64>, String> {
    let _own_write = writes.begin();
    let outcome = match snapshot {
        ClipboardSnapshot::Text(text) => {
            owned_clipboard::write_text(text, Some(expected), WriteIntent::Restore)
        }
        ClipboardSnapshot::Empty => owned_clipboard::clear_if_revision(expected),
        ClipboardSnapshot::Items(items) => owned_clipboard::restore_items(items, expected),
        ClipboardSnapshot::NonText => return Ok(None),
    }
    .map_err(|error| error.to_string())?;
    match outcome {
        WriteOutcome::Written(receipt) => Ok(Some(receipt.revision)),
        WriteOutcome::CasMismatch => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_guarded_refuses_blind_write_without_expected_revision() {
        assert_eq!(PasteMode::for_selection(None), Err(PasteResult::Skipped));
        assert_eq!(
            PasteMode::for_selection(Some(5)),
            Ok(PasteMode::Guarded(Some(5)))
        );
    }
}
