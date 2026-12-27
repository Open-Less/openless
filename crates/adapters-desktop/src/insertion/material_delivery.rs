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
    fn paste_part(&mut self, _target: &mut dyn MaterialTarget) -> Result<(), DispatchError> {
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

fn has_following_non_empty(parts: &[DeliveryPart], index: usize) -> bool {
    parts[index + 1..].iter().any(|part| match part {
        DeliveryPart::Text(text) => !text.is_empty(),
        DeliveryPart::Image { .. } => true,
    })
}

fn recover(
    clipboard: &mut impl MaterialClipboard,
    parts: &[DeliveryPart],
    from: usize,
    receipt: Option<u64>,
    previous: Option<&ClipboardSnapshot>,
) -> bool {
    if receipt.is_none() || !clipboard.owns_write(receipt) { return false; }
    let pending = parts[from..].iter().map(part_text).collect::<String>();
    if pending.is_empty() { return false; }
    match clipboard.write_text_with_intent(&pending, receipt, WriteIntent::Explicit) {
        Ok(copied) => copied,
        Err(_) => {
            clipboard_delivery::undo_failed_clear(clipboard, previous);
            false
        }
    }
}

pub fn deliver(
    clipboard: &mut impl MaterialClipboard,
    parts: &[DeliveryPart],
    restore_after_paste: bool,
    mut target: impl MaterialTarget,
) -> InsertStatus {
    let _delivery = clipboard_delivery::acquire_settled_lock(clipboard);
    if !target.before() {
        return InsertStatus::NotRequested;
    }

    let (previous, expected_first_rev) = if restore_after_paste || clipboard.requires_rollback_snapshot() {
        if let Some((snapshot, lease_rev)) = clipboard.inspect_inherited_backup() {
            if matches!(snapshot, ClipboardSnapshot::NonText) {
                log::warn!("[references] refusing temporary overwrite of non-text clipboard");
                return InsertStatus::Failed;
            }
            (Some(snapshot), Some(lease_rev))
        } else {
            clipboard.settle_expired_lease_unless(None);
            let (snapshot, backup_rev) = match clipboard.backup_snapshot() {
                Ok(pair) => pair,
                Err(_) => {
                    log::warn!("[references] clipboard backup failed");
                    return InsertStatus::Failed;
                }
            };
            if matches!(snapshot, ClipboardSnapshot::NonText) {
                log::warn!("[references] refusing temporary overwrite of non-text clipboard");
                return InsertStatus::Failed;
            }
            let Some(backup_rev) = backup_rev else {
                log::warn!("[references] clipboard revision unavailable; refusing blind write");
                return InsertStatus::Failed;
            };
            (Some(snapshot), Some(backup_rev))
        }
    } else {
        (None, None)
    };

    let lease_restore = || previous.as_ref().filter(|_| restore_after_paste).cloned();
    let mut dispatched = false;
    let mut last_receipt: Option<u64> = None;

    for (index, part) in parts.iter().enumerate() {
        if !target.before() || last_receipt.is_some() && !clipboard.owns_write(last_receipt) {
            let copied = recover(clipboard, parts, index, last_receipt, previous.as_ref());
            return if dispatched {
                InsertStatus::PasteSent
            } else if copied {
                InsertStatus::CopiedFallback
            } else {
                InsertStatus::NotRequested
            };
        }

        let is_last = !has_following_non_empty(parts, index);
        let write_expected = last_receipt.or(expected_first_rev);

        let text_to_paste: Option<&str> = match part {
            DeliveryPart::Text(text) => Some(text.as_str()),
            DeliveryPart::Image { path, fallback } => {
                if !target.can_paste_image() {
                    Some(fallback.as_str())
                } else {
                    let before = clipboard.sequence();
                    match clipboard.set_image_if_revision(path, write_expected) {
                        Ok(false) => {
                            return if dispatched {
                                InsertStatus::PasteSent
                            } else {
                                InsertStatus::NotRequested
                            };
                        }
                        Err(_) => {
                            log::warn!("[references] clipboard material write failed");
                            clipboard_delivery::undo_failed_clear(clipboard, previous.as_ref());
                            if clipboard.sequence() == before {
                                Some(fallback.as_str())
                            } else {
                                let copied = recover(clipboard, parts, index, last_receipt, previous.as_ref());
                                return if dispatched {
                                    InsertStatus::PasteSent
                                } else if copied {
                                    InsertStatus::CopiedFallback
                                } else {
                                    InsertStatus::Failed
                                };
                            }
                        }
                        Ok(true) => {
                            clipboard.clear_expired_lease();
                            let receipt = clipboard.owned_sequence();
                            if receipt.is_none()
                                || !target.before()
                                || !clipboard.owns_write(receipt)
                            {
                                let copied = recover(clipboard, parts, index, receipt, previous.as_ref());
                                return if dispatched {
                                    InsertStatus::PasteSent
                                } else if copied {
                                    InsertStatus::CopiedFallback
                                } else {
                                    InsertStatus::NotRequested
                                };
                            }
                            last_receipt = receipt;
                            match clipboard.paste_part(&mut target) {
                                Ok(()) => {
                                    dispatched = true;
                                    if is_last {
                                        if let Some(receipt_rev) = receipt {
                                            if clipboard.handoff_deferred_lease(
                                                DeferredPasteLease {
                                                    receipt_revision: receipt_rev,
                                                    restore: lease_restore(),
                                                    window: DEFAULT_CONSUMPTION_WINDOW,
                                                },
                                            ) {
                                                return InsertStatus::PasteSent;
                                            }
                                        }
                                    }
                                    clipboard.wait_for_consumption();
                                    if !clipboard.owns_write(receipt) || !target.after(part) {
                                        recover(clipboard, parts, index + 1, receipt, previous.as_ref());
                                        return InsertStatus::PasteSent;
                                    }
                                    None
                                }
                                Err(DispatchError::OutcomeUnknown) => {
                                    if is_last {
                                        if let Some(receipt_rev) = receipt {
                                            if clipboard.handoff_deferred_lease(
                                                DeferredPasteLease {
                                                    receipt_revision: receipt_rev,
                                                    restore: lease_restore(),
                                                    window: DEFAULT_CONSUMPTION_WINDOW,
                                                },
                                            ) {
                                                return InsertStatus::PasteSent;
                                            }
                                        }
                                    }
                                    clipboard.wait_for_consumption();
                                    recover(clipboard, parts, index + 1, receipt, previous.as_ref());
                                    return InsertStatus::PasteSent;
                                }
                                Err(DispatchError::NotSent) => Some(fallback.as_str()),
                            }
                        }
                    }
                }
            }
        };

        let Some(text) = text_to_paste else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if !target.before() || last_receipt.is_some() && !clipboard.owns_write(last_receipt) {
            let copied = recover(clipboard, parts, index, last_receipt, previous.as_ref());
            return if dispatched {
                InsertStatus::PasteSent
            } else if copied {
                InsertStatus::CopiedFallback
            } else {
                InsertStatus::NotRequested
            };
        }

        let write_expected = last_receipt.or(expected_first_rev);
        let intent = if restore_after_paste || !is_last {
            WriteIntent::Transient
        } else {
            WriteIntent::Explicit
        };
        match clipboard.write_text_with_intent(text, write_expected, intent) {
            Ok(true) => {
                clipboard.clear_expired_lease();
            }
            Ok(false) => {
                return if dispatched {
                    InsertStatus::PasteSent
                } else {
                    InsertStatus::NotRequested
                };
            }
            Err(_) => {
                log::warn!("[references] clipboard material write failed");
                clipboard_delivery::undo_failed_clear(clipboard, previous.as_ref());
                let copied = recover(clipboard, parts, index, last_receipt, previous.as_ref());
                return if dispatched {
                    InsertStatus::PasteSent
                } else if copied {
                    InsertStatus::CopiedFallback
                } else {
                    InsertStatus::Failed
                };
            }
        }

        let receipt = clipboard.owned_sequence();
        if receipt.is_none() || !target.before() || !clipboard.owns_write(receipt) {
            let copied = recover(clipboard, parts, index, receipt, previous.as_ref());
            return if dispatched {
                InsertStatus::PasteSent
            } else if copied {
                InsertStatus::CopiedFallback
            } else {
                InsertStatus::NotRequested
            };
        }
        last_receipt = receipt;

        match clipboard.paste_part(&mut target) {
            Ok(()) => dispatched = true,
            Err(DispatchError::OutcomeUnknown) => {
                if is_last {
                    if let Some(receipt_rev) = receipt {
                        if clipboard.handoff_deferred_lease(DeferredPasteLease {
                            receipt_revision: receipt_rev,
                            restore: lease_restore(),
                            window: DEFAULT_CONSUMPTION_WINDOW,
                        }) {
                            return InsertStatus::PasteSent;
                        }
                    }
                }
                clipboard.wait_for_consumption();
                recover(clipboard, parts, index + 1, receipt, previous.as_ref());
                return InsertStatus::PasteSent;
            }
            Err(DispatchError::NotSent) => {
                let copied = recover(clipboard, parts, index, receipt, previous.as_ref());
                return if dispatched {
                    InsertStatus::PasteSent
                } else if copied {
                    InsertStatus::CopiedFallback
                } else {
                    InsertStatus::Failed
                };
            }
        }

        if is_last {
            if let Some(receipt_rev) = receipt {
                if clipboard.handoff_deferred_lease(DeferredPasteLease {
                    receipt_revision: receipt_rev,
                    restore: lease_restore(),
                    window: DEFAULT_CONSUMPTION_WINDOW,
                }) {
                    return InsertStatus::PasteSent;
                }
            }
        }
        clipboard.wait_for_consumption();
        let text_part = DeliveryPart::Text(text.to_owned());
        if !clipboard.owns_write(receipt) || !target.after(&text_part) {
            recover(clipboard, parts, index + 1, receipt, previous.as_ref());
            return InsertStatus::PasteSent;
        }
    }

    if restore_after_paste {
        if let (Some(previous), Some(receipt_rev)) = (previous, last_receipt) {
            if clipboard.owns_write(Some(receipt_rev)) {
                clipboard_delivery::restore_snapshot(clipboard, &previous, receipt_rev);
            }
        }
    }
    if dispatched {
        InsertStatus::PasteSent
    } else {
        InsertStatus::Failed
    }
}
