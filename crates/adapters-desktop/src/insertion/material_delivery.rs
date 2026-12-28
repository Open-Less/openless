use super::clipboard_delivery::{self, ClipboardDelivery, DispatchError};
use super::lease::{
    ClipboardSnapshot, DeferredPasteLease, WriteIntent, DEFAULT_CONSUMPTION_WINDOW,
};
use openless_core::dictation_references::DeliveryPart;
use openless_core::shared_types::InsertStatus;

pub fn prepare(
    parts: Vec<DeliveryPart>,
    reactivate: impl FnOnce() -> Result<(), openless_core::BackendError>,
) -> Result<Option<Vec<DeliveryPart>>, openless_core::BackendError> {
    if !parts
        .iter()
        .any(|part| matches!(part, DeliveryPart::Image { .. }))
    {
        return Ok(None);
    }
    reactivate()?;
    Ok(Some(parts))
}

pub trait MaterialClipboard: ClipboardDelivery {
    /// Backends that prepare key events asynchronously can recheck the bound
    /// field at the point of dispatch, after the shared preflight.
    fn paste_part(
        &mut self,
        _target: &mut dyn MaterialTarget,
        _first: bool,
    ) -> Result<(), DispatchError> {
        self.paste()
    }

    fn set_image(&mut self, path: &std::path::Path) -> Result<(), String>;

    fn set_image_if_revision(
        &mut self,
        path: &std::path::Path,
        expected: Option<u64>,
    ) -> Result<bool, String> {
        if let Some(expected) = expected {
            if !clipboard_delivery::revision_matches(Some(expected), self.sequence()) {
                return Ok(false);
            }
        }
        self.set_image(path)?;
        Ok(true)
    }
}

pub trait MaterialTarget {
    fn before(&mut self) -> bool;
    fn after(&mut self, part: &DeliveryPart) -> bool;
    fn can_paste_image(&mut self) -> bool {
        true
    }
}

pub struct TargetContinuity<I, P, E> {
    expected: Option<(u64, u64)>,
    identity: I,
    position: P,
    activity: E,
    epoch: Option<u64>,
}

impl<I: FnMut() -> bool, P: FnMut() -> Option<(u64, u64)>, E: FnMut() -> Option<u64>>
    TargetContinuity<I, P, E>
{
    pub fn new(expected: Option<(u64, u64)>, identity: I, position: P, mut activity: E) -> Self {
        let epoch = activity();
        Self::from_epoch(expected, identity, position, activity, epoch)
    }

    pub fn from_epoch(
        expected: Option<(u64, u64)>,
        identity: I,
        position: P,
        activity: E,
        epoch: Option<u64>,
    ) -> Self {
        Self {
            expected,
            identity,
            position,
            activity,
            epoch,
        }
    }
}

impl<I: FnMut() -> bool, P: FnMut() -> Option<(u64, u64)>, E: FnMut() -> Option<u64>> MaterialTarget
    for TargetContinuity<I, P, E>
{
    fn can_paste_image(&mut self) -> bool {
        self.epoch.is_some() && (self.activity)() == self.epoch
    }
    fn before(&mut self) -> bool {
        if (self.activity)() != self.epoch || !(self.identity)() {
            return false;
        }
        match self.expected {
            // Only after() may advance a replacement range to a caret.
            Some(range) if range.1 != 0 => (self.position)() == Some(range),
            Some(expected) => match (self.position)() {
                Some((pos, sel_len)) => sel_len == 0 && pos >= expected.0,
                None => true,
            },
            None => true,
        }
    }
    fn after(&mut self, part: &DeliveryPart) -> bool {
        if (self.activity)() != self.epoch || !(self.identity)() {
            return false;
        }
        let Some(before) = self.expected else {
            return match part {
                DeliveryPart::Text(_) => true,
                DeliveryPart::Image { .. } => self.epoch.is_some(),
            };
        };
        let observed = (self.position)();
        if before.1 != 0 && observed.is_none() {
            return false;
        }
        let valid = match (part, observed) {
            (DeliveryPart::Text(_), Some((pos, sel_len))) => sel_len == 0 && pos >= before.0,
            (DeliveryPart::Text(_), None) => true,
            (DeliveryPart::Image { .. }, Some((pos, sel_len))) => {
                self.epoch.is_some() && sel_len == 0 && pos >= before.0
            }
            (DeliveryPart::Image { .. }, None) => self.epoch.is_some(),
        };
        if valid {
            self.expected = observed;
        }
        valid
    }
}

fn part_text(part: &DeliveryPart) -> &str {
    match part {
        DeliveryPart::Text(text) => text.as_str(),
        DeliveryPart::Image { fallback, .. } => fallback.as_str(),
    }
}

fn nonempty(part: &DeliveryPart) -> bool {
    !matches!(part, DeliveryPart::Text(text) if text.is_empty())
}

fn recover(
    clipboard: &mut impl MaterialClipboard,
    parts: &[DeliveryPart],
    from: usize,
    receipt: Option<u64>,
    previous: Option<&ClipboardSnapshot>,
    restore: bool,
) -> bool {
    let Some(revision) = receipt else {
        return false;
    };
    if !clipboard.owns_write(receipt) {
        return false;
    }
    if restore {
        if let Some(snapshot) = previous {
            clipboard_delivery::restore_snapshot(clipboard, snapshot, revision);
        }
        return false;
    }
    let pending = parts[from..].iter().map(part_text).collect::<String>();
    if pending.is_empty() {
        return false;
    }
    match clipboard.write_text_with_intent(&pending, receipt, WriteIntent::Explicit) {
        Ok(copied) => copied,
        Err(_) => {
            clipboard_delivery::undo_failed_clear(clipboard, previous);
            false
        }
    }
}

/// A dispatched prefix must never be replayed. An uncertain part is excluded
/// from both counts until the user checks the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interrupted {
    pub dispatched: usize,
    pub uncertain: bool,
    pub unsent: usize,
}

impl From<Interrupted> for openless_core::BackendError {
    fn from(report: Interrupted) -> Self {
        Self::new(
            openless_core::BackendErrorCode::OutcomeUnknown,
            format!(
                "Material paste interrupted (dispatched={}, uncertain={}, unsent={}). Check the destination before copying from history.",
                report.dispatched, report.uncertain, report.unsent
            ),
        )
    }
}

pub type DeliveryResult = Result<InsertStatus, Interrupted>;

pub fn deliver<C: MaterialClipboard>(
    clipboard: &mut C,
    parts: &[DeliveryPart],
    restore_after_paste: bool,
    mut target: impl MaterialTarget,
) -> DeliveryResult {
    let _delivery = clipboard_delivery::acquire_settled_lock(clipboard);
    if !target.before() {
        return Ok(InsertStatus::NotRequested);
    }

    let (previous, expected_first_rev) =
        if restore_after_paste || clipboard.requires_rollback_snapshot() {
            if let Some((snapshot, lease_rev)) = clipboard.inspect_inherited_backup() {
                if matches!(snapshot, ClipboardSnapshot::NonText) {
                    log::warn!("[references] refusing temporary overwrite of non-text clipboard");
                    return Ok(InsertStatus::Failed);
                }
                (Some(snapshot), Some(lease_rev))
            } else {
                clipboard.settle_expired_lease_unless(None);
                let (snapshot, backup_rev) = match clipboard.backup_snapshot() {
                    Ok(pair) => pair,
                    Err(_) => {
                        log::warn!("[references] clipboard backup failed");
                        return Ok(InsertStatus::Failed);
                    }
                };
                if matches!(snapshot, ClipboardSnapshot::NonText) {
                    log::warn!("[references] refusing temporary overwrite of non-text clipboard");
                    return Ok(InsertStatus::Failed);
                }
                let Some(backup_rev) = backup_rev else {
                    log::warn!("[references] clipboard revision unavailable; refusing blind write");
                    return Ok(InsertStatus::Failed);
                };
                (Some(snapshot), Some(backup_rev))
            }
        } else {
            (None, None)
        };

    let mut last_receipt = None;
    let mut remaining = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| nonempty(part))
        .peekable();
    let mut dispatched = 0;
    while let Some((index, part)) = remaining.next() {
        let last = remaining.peek().is_none();
        let interrupted = |from, uncertain| Interrupted {
            dispatched,
            uncertain,
            unsent: parts[from..].iter().filter(|part| nonempty(part)).count(),
        };
        let stop = |clipboard: &mut C, receipt, status| {
            let copied = recover(
                clipboard,
                parts,
                index,
                receipt,
                previous.as_ref(),
                restore_after_paste,
            );
            if dispatched > 0 {
                Err(interrupted(index, false))
            } else if copied {
                Ok(InsertStatus::CopiedFallback)
            } else {
                Ok(status)
            }
        };
        let mut image = matches!(part, DeliveryPart::Image { .. }) && target.can_paste_image();
        loop {
            if !target.before() || last_receipt.is_some() && !clipboard.owns_write(last_receipt) {
                return stop(clipboard, last_receipt, InsertStatus::NotRequested);
            }
            let expected = last_receipt.or(expected_first_rev);
            let before = clipboard.sequence();
            let write = match part {
                DeliveryPart::Image { path, .. } if image => {
                    clipboard.set_image_if_revision(path, expected)
                }
                _ => {
                    let intent = if restore_after_paste || !last {
                        WriteIntent::Transient
                    } else {
                        WriteIntent::Explicit
                    };
                    clipboard.write_text_with_intent(part_text(part), expected, intent)
                }
            };
            match write {
                Ok(true) => clipboard.clear_expired_lease(),
                Ok(false) => return stop(clipboard, None, InsertStatus::NotRequested),
                Err(_) => {
                    clipboard_delivery::undo_failed_clear(clipboard, previous.as_ref());
                    if image && clipboard.sequence() == before {
                        image = false;
                        continue;
                    }
                    return stop(clipboard, last_receipt, InsertStatus::Failed);
                }
            }

            last_receipt = clipboard.owned_sequence();
            let Some(revision) = last_receipt else {
                return stop(clipboard, None, InsertStatus::NotRequested);
            };
            clipboard.prepare_paste();
            if !target.before() || !clipboard.owns_write(last_receipt) {
                return stop(clipboard, last_receipt, InsertStatus::NotRequested);
            }
            let uncertain = match clipboard.paste_part(&mut target, dispatched == 0) {
                Ok(()) => false,
                Err(DispatchError::OutcomeUnknown) => true,
                Err(DispatchError::NotSent) if image => {
                    image = false;
                    continue;
                }
                Err(DispatchError::NotSent) => {
                    return stop(clipboard, last_receipt, InsertStatus::Failed)
                }
            };
            let deferred = last
                && clipboard.handoff_deferred_lease(DeferredPasteLease {
                    receipt_revision: revision,
                    restore: previous.as_ref().filter(|_| restore_after_paste).cloned(),
                    window: DEFAULT_CONSUMPTION_WINDOW,
                });
            if !deferred {
                clipboard.wait_for_consumption();
            }
            if uncertain {
                if !deferred {
                    recover(
                        clipboard,
                        parts,
                        index + 1,
                        last_receipt,
                        previous.as_ref(),
                        restore_after_paste,
                    );
                }
                return Err(interrupted(index + 1, true));
            }
            if deferred {
                return Ok(InsertStatus::PasteSent);
            }
            dispatched += 1;
            let fallback;
            let sent = match part {
                DeliveryPart::Image { fallback: text, .. } if !image => {
                    fallback = DeliveryPart::Text(text.clone());
                    &fallback
                }
                _ => part,
            };
            if last || !clipboard.owns_write(last_receipt) || !target.after(sent) {
                recover(
                    clipboard,
                    parts,
                    index + 1,
                    last_receipt,
                    previous.as_ref(),
                    restore_after_paste,
                );
                return if last {
                    Ok(InsertStatus::PasteSent)
                } else {
                    Err(Interrupted {
                        dispatched,
                        uncertain: false,
                        unsent: remaining.count(),
                    })
                };
            }
            break;
        }
    }
    Ok(InsertStatus::Failed)
}
