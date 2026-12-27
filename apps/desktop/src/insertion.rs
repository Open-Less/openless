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

use crate::types::{InsertStatus, PasteShortcut};
use openless_desktop_host::insertion::lease::{
    ClipboardError, ClipboardSnapshot, DeferredPasteLease, LeaseBackend, LeaseCoordinator, WriteIntent,
    WriteOutcome, WriteReceipt, DEFAULT_CONSUMPTION_WINDOW,
};
use std::sync::{Arc, OnceLock};

pub(crate) use openless_desktop_host::insertion::clipboard_delivery;
pub(crate) use openless_desktop_host::insertion::material_delivery;

pub(crate) use native::owned_clipboard;

struct NativeLeaseBackend;

impl LeaseBackend for NativeLeaseBackend {
    fn current_revision(&self) -> Option<u64> {
        owned_clipboard::sequence()
    }

    fn restore_if_revision(
        &self,
        snapshot: &ClipboardSnapshot,
        expected: u64,
    ) -> Result<bool, String> {
        restore_snapshot(snapshot, expected).map(|revision| revision.is_some())
    }
}

static LEASE_COORDINATOR: OnceLock<Arc<LeaseCoordinator<NativeLeaseBackend>>> = OnceLock::new();

fn lease_coordinator() -> &'static Arc<LeaseCoordinator<NativeLeaseBackend>> {
    LEASE_COORDINATOR.get_or_init(|| LeaseCoordinator::new(Arc::new(NativeLeaseBackend)))
}

pub(crate) fn flush_pending_clipboard_restore() {
    if let Some(coordinator) = LEASE_COORDINATOR.get() {
        coordinator.flush_on_exit();
    }
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    copy_text_to_clipboard_guarded(text, || true)
        .map(|_| ())
        .map_err(|error| {
            log::warn!("[insertion] clipboard write failed: {error}");
            "clipboard write failed".to_string()
        })
}

pub(crate) fn clipboard_sequence() -> Option<u64> {
    owned_clipboard::sequence()
}

pub struct TextInserter;

impl TextInserter {
    #[cfg(windows)]
    pub(crate) fn insert_materials(
        &self,
        parts: &[openless_core::dictation_references::DeliveryPart],
        restore: bool,
        shortcut: PasteShortcut,
        target: impl material_delivery::MaterialTarget,
    ) -> InsertStatus {
        let mut clipboard = NativeClipboardDelivery::new(shortcut);
        material_delivery::deliver(&mut clipboard, parts, restore, target)
    }

    pub fn new() -> Self {
        Self
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn insert_selection_guarded(
        &self,
        text: &str,
        expected_clipboard: Option<u64>,
        still_current: impl FnMut() -> bool,
        confirm: impl FnOnce() -> bool,
    ) -> InsertStatus {
        if expected_clipboard.is_none() {
            return InsertStatus::NotRequested;
        }
        let mut clipboard = NativeClipboardDelivery::new(PasteShortcut::CtrlV);
        clipboard_delivery::insert_with_confirmation(
            &mut clipboard,
            text,
            false,
            expected_clipboard,
            still_current,
            Some(confirm),
        )
    }

    pub(crate) fn insert_guarded(
        &self,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        expected_clipboard: Option<u64>,
        still_current: impl FnMut() -> bool,
    ) -> InsertStatus {
        self.insert_guarded_with_certainty(
            text,
            restore,
            shortcut,
            expected_clipboard,
            still_current,
        )
        .status
    }

    pub(crate) fn insert_guarded_with_certainty(
        &self,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        expected_clipboard: Option<u64>,
        still_current: impl FnMut() -> bool,
    ) -> clipboard_delivery::PasteDeliveryResult {
        let mut clipboard = NativeClipboardDelivery::new(shortcut);
        clipboard_delivery::insert_with_certainty(
            &mut clipboard,
            text,
            restore,
            expected_clipboard,
            still_current,
        )
    }

    pub fn copy_fallback(&self, text: &str) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        if copy_text_to_clipboard(text).is_ok() {
            InsertStatus::CopiedFallback
        } else {
            InsertStatus::Failed
        }
    }
}

impl Default for TextInserter {
    fn default() -> Self {
        Self::new()
    }
}

struct NativeClipboardDelivery {
    shortcut: PasteShortcut,
    receipt: Option<WriteReceipt>,
    failed_clear: Option<WriteReceipt>,
    #[cfg(target_os = "macos")]
    backup_unavailable: bool,
    #[cfg(target_os = "macos")]
    destination: Option<native::DictationDestination>,
}

impl NativeClipboardDelivery {
    fn observe_write(&mut self, result: Result<WriteOutcome, ClipboardError>) -> Result<WriteOutcome, String> {
        self.failed_clear = match &result {
            Err(ClipboardError::ClearedBeforeFailure(receipt)) => Some(*receipt),
            _ => None,
        };
        result.map_err(|error| error.to_string())
    }

    fn new(shortcut: PasteShortcut) -> Self {
        Self {
            shortcut,
            receipt: None,
            failed_clear: None,
            #[cfg(target_os = "macos")]
            backup_unavailable: false,
            #[cfg(target_os = "macos")]
            destination: None,
        }
    }
}

impl material_delivery::MaterialClipboard for NativeClipboardDelivery {
    #[cfg(target_os = "macos")]
    fn paste_part(
        &mut self,
        target: &mut dyn material_delivery::MaterialTarget,
        first: bool,
    ) -> Result<(), clipboard_delivery::DispatchError> {
        let dest = self
            .destination
            .as_ref()
            .ok_or(clipboard_delivery::DispatchError::NotSent)?;
        dest.paste(
            // The clipboard lease may have waited behind another paste.
            // Recheck the exact original caret/selection until the first
            // dispatch. Subsequent segments follow the resulting caret.
            || target.before() && (!first || dest.current()),
            || self.receipt.as_ref().is_some_and(owned_clipboard::owns),
        )
    }

    fn set_image(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.set_image_if_revision(path, None)?
            .then_some(())
            .ok_or_else(|| "clipboard ownership changed".into())
    }

    fn set_image_if_revision(
        &mut self,
        path: &std::path::Path,
        expected: Option<u64>,
    ) -> Result<bool, String> {
        let own_write = crate::dictation_references::self_write();
        match self.observe_write(owned_clipboard::write_image(path, expected))? {
            WriteOutcome::Written(receipt) => {
                own_write.commit_revision(Some(receipt.revision));
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }
}

impl clipboard_delivery::ClipboardDelivery for NativeClipboardDelivery {
    fn text(&mut self) -> Result<Option<String>, String> {
        owned_clipboard::read_text().map_err(|error| error.to_string())
    }

    fn backup_snapshot(&mut self) -> Result<(ClipboardSnapshot, Option<u64>), String> {
        let backup = owned_clipboard::snapshot();
        #[cfg(target_os = "macos")]
        {
            self.backup_unavailable = matches!(&backup, Err(_) | Ok((ClipboardSnapshot::NonText, _)));
        }
        backup
            .map(|(snapshot, revision)| (snapshot, Some(revision)))
            .map_err(|error| error.to_string())
    }

    #[cfg(target_os = "macos")]
    fn restore_items(
        &mut self,
        items: &[openless_desktop_host::insertion::lease::ClipboardItem],
        expected: u64,
    ) -> Result<bool, String> {
        let own_write = crate::dictation_references::self_write();
        match owned_clipboard::restore_items(items, expected).map_err(|error| error.to_string())? {
            WriteOutcome::Written(receipt) => {
                own_write.commit_revision(Some(receipt.revision));
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        self.write_text_with_intent(text, None, WriteIntent::Explicit)?
            .then_some(())
            .ok_or_else(|| "clipboard ownership changed".into())
    }

    fn set_text_if_revision(&mut self, text: &str, expected: Option<u64>) -> Result<bool, String> {
        let Some(expected) = expected else {
            return Ok(false);
        };
        self.write_text_with_intent(text, Some(expected), WriteIntent::Explicit)
    }

    fn write_text_with_intent(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: WriteIntent,
    ) -> Result<bool, String> {
        let own_write = crate::dictation_references::self_write();
        match self.observe_write(owned_clipboard::write_text(text, expected, intent))? {
            WriteOutcome::Written(receipt) => {
                own_write.commit_revision(Some(receipt.revision));
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn clear_if_revision(&mut self, expected: Option<u64>) -> Result<bool, String> {
        let Some(expected) = expected else {
            return Ok(false);
        };
        let own_write = crate::dictation_references::self_write();
        match owned_clipboard::clear_if_revision(expected).map_err(|error| error.to_string())? {
            WriteOutcome::Written(receipt) => {
                own_write.commit_revision(Some(receipt.revision));
                self.receipt = Some(receipt);
                Ok(true)
            }
            WriteOutcome::CasMismatch => Ok(false),
        }
    }

    fn requires_rollback_snapshot(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn take_owned_failed_clear(&mut self) -> Option<u64> {
        self.failed_clear.take().filter(owned_clipboard::owns).map(|r| r.revision)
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

    fn paste(&mut self) -> Result<(), clipboard_delivery::DispatchError> {
        #[cfg(target_os = "macos")]
        if let Some(destination) = self.destination.as_ref() {
            return destination.paste(
                || destination.current(),
                || self.receipt.as_ref().is_some_and(owned_clipboard::owns),
            );
        }
        native::paste(self.shortcut)
    }

    fn wait_for_consumption(&mut self) {
        std::thread::sleep(DEFAULT_CONSUMPTION_WINDOW);
    }

    fn wait_for_active_lease(&mut self) {
        lease_coordinator().wait_for_active_lease();
    }

    fn has_active_consuming_lease(&mut self) -> bool {
        lease_coordinator().has_active_consuming_lease()
    }

    fn inspect_inherited_backup(&mut self) -> Option<(ClipboardSnapshot, u64)> {
        lease_coordinator().inspect_inherited_backup()
    }

    fn clear_expired_lease(&mut self) {
        lease_coordinator().clear_lease();
    }

    fn settle_expired_lease_unless(&mut self, skip_if_revision: Option<u64>) {
        lease_coordinator().settle_expired_restore_unless(skip_if_revision);
    }

    fn supports_deferred_lease(&self) -> bool {
        true
    }

    fn handoff_deferred_lease(&mut self, lease: DeferredPasteLease) -> bool {
        lease_coordinator().register(lease)
    }
}

pub(crate) fn copy_text_to_clipboard_guarded(
    text: &str,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<u64>, String> {
    clipboard_delivery::copy_with(
        &mut NativeClipboardDelivery::new(PasteShortcut::CtrlV),
        text,
        still_current,
    )
}

pub(crate) fn copy_text_to_clipboard_if_current(
    text: &str,
    expected: Option<u64>,
    still_current: impl FnOnce() -> bool,
) -> Result<bool, String> {
    clipboard_delivery::copy_if_current_with(
        &mut NativeClipboardDelivery::new(PasteShortcut::CtrlV),
        text,
        expected,
        still_current,
    )
}

#[derive(Default)]
struct SelectionCopy {
    restored_sequence: Option<u64>,
}

impl openless_desktop_host::selection::clipboard_capture::ClipboardCapture for SelectionCopy {
    type Error = String;

    fn backup(&mut self) -> Result<(ClipboardSnapshot, u64), Self::Error> {
        owned_clipboard::snapshot().map_err(|error| error.to_string())
    }

    fn copy_selection(
        &mut self,
        before: u64,
    ) -> (
        bool,
        openless_desktop_host::selection::clipboard_capture::ClipboardPollOutcome,
        u64,
    ) {
        use openless_desktop_host::selection::clipboard_capture::ClipboardPollOutcome;

        if !native::copy_selection() {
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
        match restore_snapshot(snapshot, expected) {
            Ok(revision) => self.restored_sequence = revision,
            Err(error) => log::warn!("[selection] clipboard restore failed: {error}"),
        }
    }
}

fn restore_snapshot(snapshot: &ClipboardSnapshot, expected: u64) -> Result<Option<u64>, String> {
    let own_write = crate::dictation_references::self_write();
    let outcome = match snapshot {
        ClipboardSnapshot::Text(text) => {
            owned_clipboard::write_text(text, Some(expected), WriteIntent::Restore)
        }
        ClipboardSnapshot::Empty => owned_clipboard::clear_if_revision(expected),
        #[cfg(target_os = "macos")]
        ClipboardSnapshot::Items(items) => owned_clipboard::restore_items(items, expected),
        #[cfg(windows)]
        ClipboardSnapshot::Items(_) => return Ok(None),
        ClipboardSnapshot::NonText => return Ok(None),
    }
    .map_err(|error| error.to_string())?;
    match outcome {
        WriteOutcome::Written(receipt) => {
            own_write.commit_revision(Some(receipt.revision));
            Ok(Some(receipt.revision))
        }
        WriteOutcome::CasMismatch => Ok(None),
    }
}

pub(crate) fn capture_selection_via_clipboard_with_receipt(
) -> Result<(Option<String>, Option<u64>), String> {
    use openless_desktop_host::selection::clipboard_capture::{
        capture_with_restore, ClipboardPollOutcome,
    };

    let mut clipboard = NativeClipboardDelivery::new(PasteShortcut::CtrlV);
    let _delivery = clipboard_delivery::acquire_capture_lock(&mut clipboard);

    let mut capture = SelectionCopy::default();
    let (post_ok, outcome) = capture_with_restore(&mut capture)?;
    if !post_ok {
        return Err("failed to dispatch copy shortcut".into());
    }
    let text = match outcome {
        ClipboardPollOutcome::Captured(text) if !text.is_empty() => Some(text),
        _ => None,
    };
    Ok((text, capture.restored_sequence))
}

pub(crate) fn capture_selection_via_clipboard() -> Result<Option<String>, String> {
    capture_selection_via_clipboard_with_receipt().map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_guarded_refuses_blind_write_without_expected_revision() {
        let inserter = TextInserter::new();
        assert_eq!(
            inserter.insert_selection_guarded("hello", None, || true, || true),
            InsertStatus::NotRequested
        );
    }
}
