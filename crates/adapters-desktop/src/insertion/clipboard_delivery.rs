use super::lease::{
    same_clipboard_text, ClipboardSnapshot, DeferredPasteLease, WriteIntent,
    DEFAULT_CONSUMPTION_WINDOW,
};
use openless_core::shared_types::InsertStatus;

static CLIPBOARD_DELIVERY: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

pub fn lock() -> parking_lot::MutexGuard<'static, ()> {
    CLIPBOARD_DELIVERY.lock()
}

pub fn try_lock() -> Option<parking_lot::MutexGuard<'static, ()>> {
    CLIPBOARD_DELIVERY.try_lock()
}

pub trait ClipboardDelivery {
    fn text(&mut self) -> Result<Option<String>, String>;
    fn set_text(&mut self, text: &str) -> Result<(), String>;

    /// Conditionally writes `text` only when `expected` is `Some(rev)` and matches
    /// the current clipboard revision. `None` is rejected to prevent blind overwrites.
    fn set_text_if_revision(&mut self, text: &str, expected: Option<u64>) -> Result<bool, String> {
        let Some(expected) = expected else {
            return Ok(false);
        };
        if !revision_matches(Some(expected), self.sequence()) {
            return Ok(false);
        }
        self.set_text(text)?;
        Ok(true)
    }

    fn sequence(&self) -> Option<u64>;
    fn owned_sequence(&self) -> Option<u64> {
        self.sequence()
    }
    fn owns_write(&mut self, receipt: Option<u64>) -> bool {
        revision_matches(receipt, self.sequence())
    }
    /// Finish any modifier release or wait before the final target and ownership checks.
    fn prepare_paste(&mut self) {}
    fn paste(&mut self) -> Result<(), DispatchError>;
    fn wait_for_consumption(&mut self);

    /// Captures a typed backup snapshot paired with
    /// the clipboard revision at backup time in a single native clipboard access.
    fn backup_snapshot(&mut self) -> Result<(ClipboardSnapshot, Option<u64>), String> {
        let rev = self.sequence();
        let snapshot = match self.text()? {
            Some(text) => ClipboardSnapshot::Text(text),
            None => ClipboardSnapshot::Empty,
        };
        Ok((snapshot, rev))
    }

    /// Paste writes may clear the clipboard before publishing their payload.
    fn requires_rollback_snapshot(&self) -> bool {
        false
    }

    /// A write can fail after the OS accepted a destructive clear. Only an exact
    /// native ownership receipt authorizes replacing that failed write.
    fn take_owned_failed_clear(&mut self) -> Option<u64> { None }

    /// Only backends that implement this operation may return an Items backup.
    fn restore_items(
        &mut self,
        _items: &[super::lease::ClipboardItem],
        _expected: u64,
    ) -> Result<bool, String> {
        Err("multiple clipboard formats unsupported".into())
    }

    /// Clears the clipboard only when `expected` is `Some(rev)` and matches the current
    /// clipboard revision, restoring a genuinely empty clipboard without writing `""`.
    fn clear_if_revision(&mut self, expected: Option<u64>) -> Result<bool, String> {
        let Some(expected) = expected else {
            return Ok(false);
        };
        Ok(revision_matches(Some(expected), self.sequence()))
    }

    /// Writes text with explicit intent so native backends can apply OS history-exclusion
    /// hints for temporary pastes and restores while keeping explicit copies in history.
    fn write_text_with_intent(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: WriteIntent,
    ) -> Result<bool, String> {
        let _ = intent;
        match expected {
            Some(rev) => self.set_text_if_revision(text, Some(rev)),
            None => {
                self.set_text(text)?;
                Ok(true)
            }
        }
    }

    /// Returns `true` when the backend already verified ownership/retention natively
    /// inside `write_text_with_intent`, eliminating redundant re-open + readback checks.
    fn verifies_write_natively(&self) -> bool {
        false
    }

    /// Waits outside `clipboard_delivery::lock()` for any active deferred paste lease's
    /// consumption window to elapse (or be superseded by an external user copy).
    fn wait_for_active_lease(&mut self) {}

    /// Checks inside `clipboard_delivery::lock()` whether an active deferred paste lease
    /// is still inside its consumption window.
    fn has_active_consuming_lease(&mut self) -> bool {
        false
    }

    /// Inspects an expired deferred paste lease's original backup so a chained temporary
    /// paste can inherit it without backing up the prior paste payload.
    fn inspect_inherited_backup(&mut self) -> Option<(ClipboardSnapshot, u64)> {
        None
    }

    /// Clears any expired/active deferred lease after our write intentionally overwrote
    /// the clipboard.
    fn clear_expired_lease(&mut self) {}

    /// Immediately restores an expired deferred lease (while holding `lock()`) unless the
    /// caller explicitly targets `skip_if_revision`.
    fn settle_expired_lease_unless(&mut self, _skip_if_revision: Option<u64>) {}

    /// Returns `true` if this backend delegates consumption waiting and restore to a
    /// `LeaseCoordinator` so the global lock is never held across the consumption window.
    fn supports_deferred_lease(&self) -> bool {
        false
    }

    /// Hands off consumption protection and optional restore to the backend's lease
    /// coordinator. Returning `true` transfers ownership of waiting and restoration.
    fn handoff_deferred_lease(&mut self, _lease: DeferredPasteLease) -> bool {
        false
    }
}

pub enum DispatchError {
    NotSent,
    OutcomeUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteDeliveryResult {
    pub status: InsertStatus,
    /// True only when paste dispatch completed without uncertainty (`Ok(())` or confirmed write).
    pub dispatch_confirmed: bool,
}

struct ClipboardRestorePlan {
    inserted_text: String,
    previous: Option<ClipboardSnapshot>,
    sequence: u64,
}

pub fn revision_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected.is_some() && expected == current
}

pub(crate) fn acquire_settled_lock(
    clipboard: &mut impl ClipboardDelivery,
) -> parking_lot::MutexGuard<'static, ()> {
    loop {
        clipboard.wait_for_active_lease();
        let guard = lock();
        if !clipboard.has_active_consuming_lease() {
            return guard;
        }
        drop(guard);
    }
}

/// Before capturing a new selection, settle any previous temporary paste.
/// The guard also prevents a new paste from racing the capture and restore.
pub fn acquire_capture_lock(
    clipboard: &mut impl ClipboardDelivery,
) -> parking_lot::MutexGuard<'static, ()> {
    let guard = acquire_settled_lock(clipboard);
    clipboard.settle_expired_lease_unless(None);
    guard
}

pub fn copy_with(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<u64>, String> {
    let _delivery = acquire_settled_lock(clipboard);
    if !still_current() {
        return Err("selection session cancelled".into());
    }
    if !clipboard.write_text_with_intent(text, None, WriteIntent::Explicit)? {
        return Err("clipboard ownership changed".into());
    }
    clipboard.clear_expired_lease();
    if !clipboard.verifies_write_natively()
        && !clipboard
            .text()?
            .as_deref()
            .is_some_and(|actual| same_clipboard_text(text, actual))
    {
        return Err("clipboard write was not retained".into());
    }
    let receipt = clipboard.owned_sequence();
    if receipt.is_none() || !clipboard.owns_write(receipt) {
        return Err("clipboard ownership changed".into());
    }
    Ok(receipt)
}

pub fn copy_if_current_with(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    expected: Option<u64>,
    still_current: impl FnOnce() -> bool,
) -> Result<bool, String> {
    let _delivery = acquire_settled_lock(clipboard);
    if !still_current() {
        return Ok(false);
    }
    let Some(expected_rev) = expected else {
        return Ok(false);
    };
    clipboard.settle_expired_lease_unless(Some(expected_rev));
    if !revision_matches(Some(expected_rev), clipboard.sequence()) {
        return Ok(false);
    }
    if !clipboard.write_text_with_intent(text, Some(expected_rev), WriteIntent::Explicit)? {
        return Ok(false);
    }
    clipboard.clear_expired_lease();
    if !clipboard.verifies_write_natively()
        && !clipboard
            .text()?
            .as_deref()
            .is_some_and(|actual| same_clipboard_text(text, actual))
    {
        return Err("clipboard write was not retained".into());
    }
    let receipt = clipboard.owned_sequence();
    Ok(receipt.is_some() && clipboard.owns_write(receipt))
}

fn owns(clipboard: &mut impl ClipboardDelivery, plan: &ClipboardRestorePlan) -> bool {
    if !clipboard.owns_write(Some(plan.sequence)) || clipboard.sequence() != Some(plan.sequence) {
        return false;
    }
    if clipboard.verifies_write_natively() {
        return true;
    }
    clipboard
        .text()
        .ok()
        .flatten()
        .as_deref()
        .is_some_and(|actual| same_clipboard_text(&plan.inserted_text, actual))
}

pub(crate) fn restore_snapshot(
    clipboard: &mut impl ClipboardDelivery,
    snapshot: &ClipboardSnapshot,
    expected: u64,
) {
    match snapshot {
        ClipboardSnapshot::Text(previous) => {
            if clipboard
                .write_text_with_intent(previous, Some(expected), WriteIntent::Restore)
                .is_err()
            {
                log::warn!("[insertion] clipboard restore failed");
            }
        }
        ClipboardSnapshot::Empty => {
            if clipboard.clear_if_revision(Some(expected)).is_err() {
                log::warn!("[insertion] clipboard empty restore failed");
            }
        }
        ClipboardSnapshot::Items(items) => {
            if clipboard.restore_items(items, expected).is_err() {
                log::warn!("[insertion] clipboard item restore failed");
            }
        }
        ClipboardSnapshot::NonText => {}
    }
}

pub(crate) fn undo_failed_clear(
    clipboard: &mut impl ClipboardDelivery,
    previous: Option<&ClipboardSnapshot>,
) {
    let Some(revision) = clipboard.take_owned_failed_clear() else { return };
    if clipboard.sequence() != Some(revision) { return; }
    // A verified failed clear already restored an empty clipboard.
    if let Some(snapshot @ (ClipboardSnapshot::Text(_) | ClipboardSnapshot::Items(_))) = previous {
        restore_snapshot(clipboard, snapshot, revision);
    }
}

fn restore(clipboard: &mut impl ClipboardDelivery, plan: &ClipboardRestorePlan) {
    if owns(clipboard, plan) {
        if let Some(previous) = &plan.previous {
            restore_snapshot(clipboard, previous, plan.sequence);
        }
    }
}

fn finish_unsent(
    clipboard: &mut impl ClipboardDelivery,
    plan: &ClipboardRestorePlan,
) -> PasteDeliveryResult {
    if plan.previous.is_some() {
        restore(clipboard, plan);
    }
    // A failed rollback may still leave our exact write available for manual paste.
    unconfirmed(if owns(clipboard, plan) {
        InsertStatus::CopiedFallback
    } else {
        InsertStatus::NotRequested
    })
}

pub fn insert_with(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    restore_after_paste: bool,
    expected: Option<u64>,
    mut still_current: impl FnMut() -> bool,
) -> InsertStatus {
    insert_with_certainty(
        clipboard,
        text,
        restore_after_paste,
        expected,
        &mut still_current,
    )
    .status
}

pub fn insert_with_certainty(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    restore_after_paste: bool,
    expected: Option<u64>,
    mut still_current: impl FnMut() -> bool,
) -> PasteDeliveryResult {
    insert_with_confirmation_result(
        clipboard,
        text,
        restore_after_paste,
        expected,
        &mut still_current,
        None::<fn() -> bool>,
    )
}

pub fn insert_with_confirmation(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    restore_after_paste: bool,
    expected: Option<u64>,
    mut still_current: impl FnMut() -> bool,
    confirm: Option<impl FnOnce() -> bool>,
) -> InsertStatus {
    insert_with_confirmation_result(
        clipboard,
        text,
        restore_after_paste,
        expected,
        &mut still_current,
        confirm,
    )
    .status
}

fn unconfirmed(status: InsertStatus) -> PasteDeliveryResult {
    PasteDeliveryResult {
        status,
        dispatch_confirmed: false,
    }
}

pub fn insert_with_confirmation_result(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    restore_after_paste: bool,
    expected: Option<u64>,
    mut still_current: impl FnMut() -> bool,
    confirm: Option<impl FnOnce() -> bool>,
) -> PasteDeliveryResult {
    if text.is_empty() {
        return unconfirmed(InsertStatus::CopiedFallback);
    }
    let delivery = acquire_settled_lock(clipboard);
    if !still_current() {
        return unconfirmed(InsertStatus::NotRequested);
    }

    let (previous, write_expected) = if restore_after_paste || clipboard.requires_rollback_snapshot() {
        let inherited = clipboard
            .inspect_inherited_backup()
            .filter(|(_, lease_rev)| expected.is_none() || expected == Some(*lease_rev));
        if let Some((snapshot, lease_rev)) = inherited {
            if matches!(snapshot, ClipboardSnapshot::NonText) {
                log::warn!("[insertion] refusing temporary overwrite of non-text clipboard");
                return unconfirmed(InsertStatus::Failed);
            }
            (Some(snapshot), Some(lease_rev))
        } else {
            if let Some(exp) = expected {
                clipboard.settle_expired_lease_unless(Some(exp));
                if !revision_matches(Some(exp), clipboard.sequence()) {
                    return unconfirmed(InsertStatus::NotRequested);
                }
            } else {
                clipboard.settle_expired_lease_unless(None);
            }
            let (snapshot, backup_rev) = match clipboard.backup_snapshot() {
                Ok(pair) => pair,
                Err(_) => {
                    log::warn!("[insertion] clipboard backup failed");
                    return unconfirmed(InsertStatus::Failed);
                }
            };
            if matches!(snapshot, ClipboardSnapshot::NonText) {
                log::warn!("[insertion] refusing temporary overwrite of non-text clipboard");
                return unconfirmed(InsertStatus::Failed);
            }
            let Some(backup_rev) = backup_rev else {
                log::warn!("[insertion] clipboard revision unavailable; refusing blind write");
                return unconfirmed(InsertStatus::Failed);
            };
            if expected.is_some() && expected != Some(backup_rev) {
                return unconfirmed(InsertStatus::NotRequested);
            }
            (Some(snapshot), Some(backup_rev))
        }
    } else {
        if let Some(exp) = expected {
            clipboard.settle_expired_lease_unless(Some(exp));
            if !revision_matches(Some(exp), clipboard.sequence()) {
                return unconfirmed(InsertStatus::NotRequested);
            }
        }
        (None, expected)
    };

    // A native backup can block while the user changes the selection.
    // Leave the original clipboard intact if the target expired meanwhile.
    if previous.is_some() && !still_current() {
        return unconfirmed(InsertStatus::NotRequested);
    }
    let intent = if restore_after_paste {
        WriteIntent::Transient
    } else {
        WriteIntent::Explicit
    };
    match clipboard.write_text_with_intent(text, write_expected, intent) {
        Ok(true) => {
            clipboard.clear_expired_lease();
        }
        Ok(false) => return unconfirmed(InsertStatus::NotRequested),
        Err(_) => {
            log::warn!("[insertion] clipboard write failed");
            undo_failed_clear(clipboard, previous.as_ref());
            return unconfirmed(InsertStatus::Failed);
        }
    }

    let Some(write_rev) = clipboard.owned_sequence() else {
        log::warn!("[insertion] clipboard write did not yield an owned revision");
        return unconfirmed(InsertStatus::Failed);
    };
    let plan = ClipboardRestorePlan {
        inserted_text: text.to_string(),
        previous: previous.filter(|_| restore_after_paste),
        sequence: write_rev,
    };
    clipboard.prepare_paste();
    if !still_current() {
        return finish_unsent(clipboard, &plan);
    }
    if !owns(clipboard, &plan) {
        return unconfirmed(InsertStatus::NotRequested);
    }

    let (status, dispatch_confirmed) = match clipboard.paste() {
        Ok(()) => (InsertStatus::PasteSent, true),
        Err(DispatchError::OutcomeUnknown) => (InsertStatus::PasteSent, false),
        Err(DispatchError::NotSent) => {
            return finish_unsent(clipboard, &plan);
        }
    };

    if let Some(confirm_fn) = confirm {
        if clipboard.supports_deferred_lease() {
            let _ = clipboard.handoff_deferred_lease(DeferredPasteLease {
                receipt_revision: plan.sequence,
                restore: None,
                window: DEFAULT_CONSUMPTION_WINDOW,
            });
            drop(delivery);
            clipboard.wait_for_consumption();
            let confirmed = confirm_fn();
            // The lease worker expires this consumption-only lease. A newer
            // paste may already own the clipboard by the time confirmation returns.
            if restore_after_paste && confirmed {
                let _restore_delivery = lock();
                restore(clipboard, &plan);
            }
            return if confirmed {
                PasteDeliveryResult {
                    status: InsertStatus::Inserted,
                    dispatch_confirmed: true,
                }
            } else {
                PasteDeliveryResult {
                    status,
                    dispatch_confirmed,
                }
            };
        }

        clipboard.wait_for_consumption();
        let confirmed = confirm_fn();
        if restore_after_paste && confirmed {
            restore(clipboard, &plan);
        }
        return if confirmed {
            PasteDeliveryResult {
                status: InsertStatus::Inserted,
                dispatch_confirmed: true,
            }
        } else {
            PasteDeliveryResult {
                status,
                dispatch_confirmed,
            }
        };
    }

    if clipboard.handoff_deferred_lease(DeferredPasteLease {
        receipt_revision: plan.sequence,
        restore: plan.previous.clone(),
        window: DEFAULT_CONSUMPTION_WINDOW,
    }) {
        return PasteDeliveryResult {
            status,
            dispatch_confirmed,
        };
    }

    clipboard.wait_for_consumption();
    if restore_after_paste {
        restore(clipboard, &plan);
    }
    PasteDeliveryResult {
        status,
        dispatch_confirmed,
    }
}
