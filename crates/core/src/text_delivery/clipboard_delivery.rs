use super::lease::{
    same_clipboard_text, ClipboardSnapshot, DeferredPasteLease, LeaseCoordinator, WriteIntent,
    DEFAULT_CONSUMPTION_WINDOW,
};
use super::Permission;
use crate::shared_types::InsertStatus;
use std::sync::Arc;

/// Clones share one physical clipboard. Independent hosts and private test
/// boards never wait for each other's deliveries.
#[derive(Clone)]
pub enum ClipboardSession {
    Immediate(Arc<parking_lot::Mutex<()>>),
    Deferred(Arc<LeaseCoordinator>),
}

impl Default for ClipboardSession {
    fn default() -> Self {
        Self::Immediate(Arc::default())
    }
}

impl ClipboardSession {
    fn gate(&self) -> &parking_lot::Mutex<()> {
        match self {
            Self::Immediate(gate) => gate,
            Self::Deferred(coordinator) => &coordinator.delivery,
        }
    }

    pub(super) fn leases(&self) -> Option<&Arc<LeaseCoordinator>> {
        match self {
            Self::Immediate(_) => None,
            Self::Deferred(coordinator) => Some(coordinator),
        }
    }

    pub fn lock(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.gate().lock()
    }

    pub fn try_lock(&self) -> Option<parking_lot::MutexGuard<'_, ()>> {
        self.gate().try_lock()
    }

    pub(super) fn settled(&self) -> parking_lot::MutexGuard<'_, ()> {
        let Some(leases) = self.leases() else {
            return self.lock();
        };
        loop {
            leases.wait_for_active_lease();
            let guard = self.lock();
            if !leases.has_active_consuming_lease() {
                return guard;
            }
        }
    }

    /// Settle the last temporary write before a new selection can replace it.
    pub fn capture(&self) -> parking_lot::MutexGuard<'_, ()> {
        let guard = self.settled();
        if let Some(leases) = self.leases() {
            leases.settle_expired_restore_unless(None);
        }
        guard
    }
}

pub trait ClipboardDelivery {
    fn session(&self) -> ClipboardSession;
    fn text(&mut self) -> Result<Option<String>, String>;
    fn sequence(&self) -> Option<u64>;
    fn owned_sequence(&self) -> Option<u64> {
        self.sequence()
    }
    fn owns_write(&mut self, receipt: Option<u64>) -> bool {
        revision_matches(receipt, self.sequence())
    }
    /// Finish any modifier release or wait before the final target and ownership checks.
    fn prepare_paste(&mut self) {}
    /// Invoke the guard at the native dispatch boundary, after building the events.
    fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError>;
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
    fn take_owned_failed_clear(&mut self) -> Option<u64> {
        None
    }

    /// Only backends that implement this operation may return an Items backup.
    fn restore_items(
        &mut self,
        _items: &[super::lease::ClipboardItem],
        _expected: u64,
    ) -> Result<bool, String> {
        Err("multiple clipboard formats unsupported".into())
    }

    /// A failed or unsupported clear is not a restoration receipt.
    fn clear_if_revision(&mut self, _expected: u64) -> Result<bool, String> {
        Err("empty clipboard restoration unsupported".into())
    }

    /// Check the expected revision and publish the text as one native operation.
    fn write_text(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: WriteIntent,
    ) -> Result<bool, String>;

    /// Returns `true` when the backend already verified ownership/retention natively
    /// inside `write_text`, eliminating redundant re-open + readback checks.
    fn verifies_write_natively(&self) -> bool {
        false
    }

    /// Hands off consumption protection and optional restore to the backend's lease
    /// coordinator. Returning `true` transfers ownership of waiting and restoration.
    fn handoff_deferred_lease(&mut self, lease: DeferredPasteLease) -> bool {
        self.session()
            .leases()
            .is_some_and(|leases| leases.register(lease))
    }
}

pub enum DispatchError {
    NotSent,
    OutcomeUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteResult {
    Confirmed,
    Unconfirmed { retained: bool },
    Sent,
    Uncertain,
    Copied,
    Skipped,
    Cancelled,
    Secure,
    Protected,
    Failed,
}

impl PasteResult {
    pub fn status(self) -> InsertStatus {
        match self {
            Self::Confirmed => InsertStatus::Inserted,
            Self::Sent | Self::Uncertain | Self::Unconfirmed { .. } => InsertStatus::PasteSent,
            Self::Copied => InsertStatus::CopiedFallback,
            Self::Skipped | Self::Cancelled | Self::Secure => InsertStatus::NotRequested,
            Self::Protected | Self::Failed => InsertStatus::Failed,
        }
    }

    pub fn outcome(self) -> Result<crate::InsertOutcome, crate::BackendError> {
        use crate::{BackendError, BackendErrorCode, InsertOutcome};
        match self {
            Self::Confirmed => Ok(InsertOutcome::Inserted),
            Self::Unconfirmed { retained } => {
                let mut error = BackendError::new(
                    BackendErrorCode::OutcomeUnknown,
                    super::bound_native::Failure::WriteUnconfirmed.message(),
                );
                error.details = Some(serde_json::json!({"result_copied":retained}));
                Err(error)
            }
            Self::Sent | Self::Uncertain => Ok(InsertOutcome::PasteSent),
            Self::Copied => Ok(InsertOutcome::CopiedFallback),
            Self::Cancelled => Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "dictation cancelled",
            )),
            Self::Protected => Err(BackendError::new(
                BackendErrorCode::Platform,
                "insert_clipboard_protected",
            )),
            Self::Skipped | Self::Secure => Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "input target changed",
            )
            .target_unavailable()),
            Self::Failed => Err(BackendError::new(
                BackendErrorCode::Platform,
                "clipboard write failed",
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PasteMode {
    /// A manual fallback may replace only the revision captured at recording start.
    Dictation(Option<u64>),
    /// A selection operation can only replace its own expected revision.
    Guarded(Option<u64>),
}

impl PasteMode {
    pub fn for_selection(revision: Option<u64>) -> Result<Self, PasteResult> {
        revision
            .map(|value| Self::Guarded(Some(value)))
            .ok_or(PasteResult::Skipped)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyMode {
    Explicit,
    /// Automatic recovery must preserve protected data and a newer copy.
    Recovery(Option<u64>),
    IfCurrent(Option<u64>),
}

struct ClipboardRestorePlan<'a> {
    inserted_text: &'a str,
    previous: Option<ClipboardSnapshot>,
    sequence: u64,
    protect_newer: bool,
}

pub fn revision_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected.is_some() && expected == current
}

pub fn copy(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    mode: CopyMode,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<u64>, String> {
    let session = clipboard.session();
    let _delivery = session.settled();
    let (previous, expected) = match mode {
        CopyMode::Explicit => (None, None),
        CopyMode::Recovery(_) if text.is_empty() => return Ok(None),
        CopyMode::Recovery(None) => return Err("insert_clipboard_protected".into()),
        CopyMode::Recovery(expected) => backup(&session, clipboard, true, expected)
            .map_err(|_| "insert_clipboard_protected".to_string())?,
        CopyMode::IfCurrent(None) => return Ok(None),
        CopyMode::IfCurrent(Some(revision)) => {
            if let Some(leases) = session.leases() {
                leases.settle_expired_restore_unless(Some(revision));
            }
            if !revision_matches(Some(revision), clipboard.sequence()) {
                return Ok(None);
            }
            (None, Some(revision))
        }
    };
    if !still_current() {
        return if expected.is_some() {
            Ok(None)
        } else {
            Err("selection session cancelled".into())
        };
    }
    publish_copy(clipboard, text, expected, previous.as_ref())
}

/// The caller holds the clipboard session lock and the original revision.
pub(super) fn publish_copy(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    expected: Option<u64>,
    previous: Option<&ClipboardSnapshot>,
) -> Result<Option<u64>, String> {
    match clipboard.write_text(text, expected, WriteIntent::Explicit) {
        Ok(true) => {}
        Ok(false) if expected.is_some() => return Ok(None),
        Ok(false) => return Err("clipboard ownership changed".into()),
        Err(error) => {
            undo_failed_clear(clipboard, previous);
            return Err(error);
        }
    }
    if let Some(leases) = clipboard.session().leases() {
        leases.clear_lease();
    }
    if !clipboard.verifies_write_natively()
        && !clipboard
            .text()?
            .as_deref()
            .is_some_and(|actual| same_clipboard_text(text, actual))
    {
        return Err("clipboard write was not retained".into());
    }
    let receipt = clipboard.owned_sequence();
    if receipt.is_some() && clipboard.owns_write(receipt) {
        Ok(receipt)
    } else if expected.is_some() {
        Ok(None)
    } else {
        Err("clipboard ownership changed".into())
    }
}

fn owns(clipboard: &mut impl ClipboardDelivery, plan: &ClipboardRestorePlan<'_>) -> bool {
    if !clipboard.owns_write(Some(plan.sequence)) {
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
        .is_some_and(|actual| same_clipboard_text(plan.inserted_text, actual))
        && clipboard.sequence() == Some(plan.sequence)
}

pub(crate) fn restore_snapshot(
    clipboard: &mut impl ClipboardDelivery,
    snapshot: &ClipboardSnapshot,
    expected: u64,
) {
    match snapshot {
        ClipboardSnapshot::Text(previous) => {
            if clipboard
                .write_text(previous, Some(expected), WriteIntent::Restore)
                .is_err()
            {
                log::warn!("[insertion] clipboard restore failed");
            }
        }
        ClipboardSnapshot::Empty => {
            if clipboard.clear_if_revision(expected).is_err() {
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
    let Some(revision) = clipboard.take_owned_failed_clear() else {
        return;
    };
    if clipboard.sequence() != Some(revision) {
        return;
    }
    // A verified failed clear already restored an empty clipboard.
    if let Some(snapshot @ (ClipboardSnapshot::Text(_) | ClipboardSnapshot::Items(_))) = previous {
        restore_snapshot(clipboard, snapshot, revision);
    }
}

fn restore(clipboard: &mut impl ClipboardDelivery, plan: &ClipboardRestorePlan<'_>) {
    if owns(clipboard, plan) {
        if let Some(previous) = &plan.previous {
            restore_snapshot(clipboard, previous, plan.sequence);
        }
    }
}

fn finish_unsent(
    clipboard: &mut impl ClipboardDelivery,
    plan: &ClipboardRestorePlan<'_>,
    mode: PasteMode,
    permission: Permission,
    restore_after_paste: bool,
) -> PasteResult {
    match permission {
        Permission::Cancelled | Permission::Secure => {
            restore(clipboard, plan);
            return if permission == Permission::Cancelled {
                PasteResult::Cancelled
            } else {
                PasteResult::Secure
            };
        }
        Permission::Moved | Permission::Allowed => {}
    }
    if plan.protect_newer {
        restore(clipboard, plan);
        return PasteResult::Protected;
    }
    if matches!(mode, PasteMode::Guarded(_)) && restore_after_paste {
        restore(clipboard, plan);
    }
    if owns(clipboard, plan) {
        PasteResult::Copied
    } else if matches!(mode, PasteMode::Dictation(_)) {
        PasteResult::Protected
    } else {
        PasteResult::Skipped
    }
}

/// A snapshot and its revision always travel together. Refuse unsupported
/// data and missing revisions before either a paste or an automatic copy.
pub(super) fn backup(
    session: &ClipboardSession,
    clipboard: &mut impl ClipboardDelivery,
    required: bool,
    expected: Option<u64>,
) -> Result<(Option<ClipboardSnapshot>, Option<u64>), PasteResult> {
    if required {
        if let Some((snapshot, revision)) = session
            .leases()
            .and_then(|leases| leases.inspect_inherited_backup())
            .filter(|(_, rev)| expected.is_none_or(|value| value == *rev))
        {
            if snapshot == ClipboardSnapshot::NonText {
                return Err(PasteResult::Protected);
            }
            return Ok((Some(snapshot), Some(revision)));
        }
    }
    if required || expected.is_some() {
        if let Some(leases) = session.leases() {
            leases.settle_expired_restore_unless(expected);
        }
    }
    if expected.is_some() && !revision_matches(expected, clipboard.sequence()) {
        return Err(PasteResult::Skipped);
    }
    if !required {
        return Ok((None, expected));
    }
    let (snapshot, revision) = clipboard.backup_snapshot().map_err(|error| {
        log::warn!("[insertion] clipboard backup failed: {error}");
        PasteResult::Protected
    })?;
    if snapshot == ClipboardSnapshot::NonText || revision.is_none() {
        return Err(PasteResult::Protected);
    }
    if expected.is_some() && expected != revision {
        return Err(PasteResult::Skipped);
    }
    Ok((Some(snapshot), revision))
}

/// A gate may change during platform IPC. Once the shortcut leaves this
/// process, only observation and a revision-checked restore remain legal.
pub fn paste(
    clipboard: &mut impl ClipboardDelivery,
    text: &str,
    restore_after_paste: bool,
    mode: PasteMode,
    mut check: impl FnMut() -> Permission,
    confirm: Option<&mut dyn FnMut() -> bool>,
) -> PasteResult {
    if text.is_empty() {
        return PasteResult::Skipped;
    }
    let session = clipboard.session();
    let delivery = session.settled();
    let dictation = matches!(mode, PasteMode::Dictation(_));
    let expected = match mode {
        PasteMode::Dictation(_) => None,
        PasteMode::Guarded(revision) => revision,
    };
    let permitted = |permission| match permission {
        Permission::Allowed => Ok(false),
        Permission::Moved if dictation => Ok(true),
        Permission::Cancelled => Err(PasteResult::Cancelled),
        Permission::Secure => Err(PasteResult::Secure),
        _ => Err(PasteResult::Skipped),
    };
    let mut copy_only = match permitted(check()) {
        Ok(value) => value,
        Err(status) => return status,
    };
    let required = dictation
        || expected.is_some()
        || restore_after_paste
        || clipboard.requires_rollback_snapshot();
    let (previous, write_expected) = match backup(&session, clipboard, required, expected) {
        Ok(value) => value,
        Err(status) => return status,
    };
    if previous.is_some() {
        match permitted(check()) {
            Ok(value) => copy_only |= value,
            Err(status) => return status,
        }
    }
    // A newer user copy may be borrowed for the shortcut, never kept as a fallback.
    let protect_newer = matches!(
        mode,
        PasteMode::Dictation(captured) if !revision_matches(captured, write_expected)
    );
    if copy_only && protect_newer {
        return PasteResult::Protected;
    }
    let restore_after_paste = restore_after_paste || protect_newer;
    let intent = if restore_after_paste && !copy_only {
        WriteIntent::Transient
    } else {
        WriteIntent::Explicit
    };
    match clipboard.write_text(text, write_expected, intent) {
        Ok(true) => {
            if let Some(leases) = session.leases() {
                leases.clear_lease();
            }
        }
        Ok(false) if dictation => return PasteResult::Protected,
        Ok(false) => return PasteResult::Skipped,
        Err(error) => {
            log::warn!("[insertion] clipboard write failed: {error}");
            undo_failed_clear(clipboard, previous.as_ref());
            return PasteResult::Failed;
        }
    }
    let Some(sequence) = clipboard.owned_sequence() else {
        return PasteResult::Failed;
    };
    let plan = ClipboardRestorePlan {
        inserted_text: text,
        previous,
        sequence,
        protect_newer,
    };
    if copy_only {
        return finish_unsent(clipboard, &plan, mode, check(), restore_after_paste);
    }
    clipboard.prepare_paste();
    let mut permission = None;
    let result = clipboard.paste(|clipboard| {
        let verdict = check();
        permission = Some(verdict);
        verdict == Permission::Allowed && owns(clipboard, &plan)
    });
    let status = match result {
        Ok(()) => PasteResult::Sent,
        Err(DispatchError::OutcomeUnknown) => PasteResult::Uncertain,
        Err(DispatchError::NotSent) => {
            // Event preparation may have failed before reaching the guard.
            let verdict = permission.unwrap_or_else(check);
            return finish_unsent(clipboard, &plan, mode, verdict, restore_after_paste);
        }
    };
    let lease = DeferredPasteLease {
        receipt_revision: plan.sequence,
        restore: plan
            .previous
            .as_ref()
            .filter(|_| restore_after_paste && confirm.is_none())
            .cloned(),
        window: DEFAULT_CONSUMPTION_WINDOW,
    };
    let (confirmed, _delivery) = if clipboard.handoff_deferred_lease(lease) {
        drop(delivery);
        let Some(confirm) = confirm else {
            return status;
        };
        clipboard.wait_for_consumption();
        (Some(confirm()), session.lock())
    } else {
        clipboard.wait_for_consumption();
        (confirm.map(|check| check()), delivery)
    };
    if protect_newer || (restore_after_paste && confirmed != Some(false)) {
        restore(clipboard, &plan);
    }
    match confirmed {
        Some(true) => PasteResult::Confirmed,
        Some(false) => PasteResult::Unconfirmed {
            retained: owns(clipboard, &plan),
        },
        None => status,
    }
}
