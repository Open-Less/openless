pub mod input_method;

use super::clipboard_delivery::{self, ClipboardDelivery, DispatchError, PasteResult};
use super::lease::{
    ClipboardSnapshot, DeferredPasteLease, WriteIntent, DEFAULT_CONSUMPTION_WINDOW,
};
use super::Permission;
use crate::dictation_references::DeliveryPart;

pub fn image_plan(parts: Vec<DeliveryPart>) -> Option<Vec<DeliveryPart>> {
    parts
        .iter()
        .any(|part| matches!(part, DeliveryPart::Image { .. }))
        .then_some(parts)
}

pub struct ClipboardPlan {
    pub parts: Vec<DeliveryPart>,
    /// Last clipboard revision observed while collecting these references.
    pub reference_revision: u64,
}

pub trait MaterialClipboard: ClipboardDelivery {
    fn write_image(
        &mut self,
        path: &std::path::Path,
        expected: Option<u64>,
    ) -> Result<bool, String>;
}

pub trait MaterialTarget {
    fn before(&mut self, boundary: Boundary) -> Permission;
    fn after(&mut self, part: &DeliveryPart) -> Permission;
    fn can_paste_image(&mut self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Boundary {
    Preflight,
    Dispatch,
}

#[derive(Clone, Copy)]
pub enum MaterialBinding {
    AtDispatch,
    Captured {
        position: Option<(u64, u64)>,
        epoch: Option<u64>,
    },
}

impl MaterialBinding {
    pub fn for_destination(
        destination: super::Destination,
        original_position: impl FnOnce() -> Option<(u64, u64)>,
        epoch: Option<u64>,
    ) -> Self {
        match destination {
            super::Destination::Cursor | super::Destination::Terminal => Self::AtDispatch,
            super::Destination::Editor => Self::Captured {
                position: original_position(),
                epoch,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditPhase {
    Original,
    Continuation,
}

pub struct TargetContinuity<I, P, E> {
    phase: EditPhase,
    binding: MaterialBinding,
    identity: I,
    position: P,
    activity: E,
}

impl<
        I: FnMut(EditPhase) -> Permission,
        P: FnMut() -> Option<(u64, u64)>,
        E: FnMut() -> Option<u64>,
    > TargetContinuity<I, P, E>
{
    pub fn new(binding: MaterialBinding, identity: I, position: P, activity: E) -> Self {
        Self {
            phase: EditPhase::Original,
            binding,
            identity,
            position,
            activity,
        }
    }

    fn check_identity(&mut self) -> Permission {
        match ((self.identity)(self.phase), self.binding) {
            (Permission::Allowed, MaterialBinding::Captured { epoch, .. })
                if (self.activity)() != epoch =>
            {
                Permission::Moved
            }
            (permission, _) => permission,
        }
    }
}

impl<
        I: FnMut(EditPhase) -> Permission,
        P: FnMut() -> Option<(u64, u64)>,
        E: FnMut() -> Option<u64>,
    > MaterialTarget for TargetContinuity<I, P, E>
{
    fn can_paste_image(&mut self) -> bool {
        match self.binding {
            MaterialBinding::AtDispatch => (self.activity)().is_some(),
            MaterialBinding::Captured { epoch, .. } => {
                epoch.is_some() && (self.activity)() == epoch
            }
        }
    }

    fn before(&mut self, boundary: Boundary) -> Permission {
        let permission = self.check_identity();
        if permission != Permission::Allowed {
            return permission;
        }
        let MaterialBinding::Captured { position, .. } = self.binding else {
            // Movement while queued is valid. Only changes after the first
            // submission could split one message between different fields.
            if boundary == Boundary::Dispatch {
                self.phase = EditPhase::Continuation;
                self.binding = MaterialBinding::Captured {
                    position: None,
                    epoch: (self.activity)(),
                };
            }
            return Permission::Allowed;
        };
        let valid = match (self.phase, position) {
            (EditPhase::Original, expected) => (self.position)() == expected,
            (EditPhase::Continuation, Some(expected)) => match (self.position)() {
                Some((pos, sel_len)) => sel_len == 0 && pos >= expected.0,
                None => true,
            },
            (EditPhase::Continuation, None) => true,
        };
        if valid {
            Permission::Allowed
        } else {
            Permission::Moved
        }
    }

    fn after(&mut self, part: &DeliveryPart) -> Permission {
        // The first edit has consumed the original selection. From here on
        // verify the same control and the advancing caret, not the old text.
        self.phase = EditPhase::Continuation;
        let permission = self.check_identity();
        if permission != Permission::Allowed {
            return permission;
        }
        let MaterialBinding::Captured { position, epoch } = self.binding else {
            return Permission::Moved;
        };
        let Some(before) = position else {
            return match part {
                DeliveryPart::Image { .. } if epoch.is_none() => Permission::Moved,
                _ => Permission::Allowed,
            };
        };
        let observed = (self.position)();
        if before.1 != 0 && observed.is_none() {
            return Permission::Moved;
        }
        let valid = match (part, observed) {
            (DeliveryPart::Text(_), Some((pos, sel_len))) => sel_len == 0 && pos >= before.0,
            (DeliveryPart::Text(_), None) => true,
            (DeliveryPart::Image { .. }, Some((pos, sel_len))) => {
                epoch.is_some() && sel_len == 0 && pos >= before.0
            }
            (DeliveryPart::Image { .. }, None) => epoch.is_some(),
        };
        if valid {
            self.binding = MaterialBinding::Captured {
                position: observed,
                epoch,
            };
            Permission::Allowed
        } else {
            Permission::Moved
        }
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

fn settle(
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
    copy_remaining(clipboard, &parts[from..], revision, previous) == PasteResult::Copied
}

fn copy_remaining(
    clipboard: &mut impl MaterialClipboard,
    parts: &[DeliveryPart],
    revision: u64,
    previous: Option<&ClipboardSnapshot>,
) -> PasteResult {
    let pending = parts.iter().map(part_text).collect::<String>();
    if pending.is_empty() {
        return PasteResult::Failed;
    }
    match clipboard_delivery::publish_copy(clipboard, &pending, Some(revision), previous) {
        Ok(Some(_)) => PasteResult::Copied,
        Ok(None) => PasteResult::Protected,
        Err(error) => {
            log::warn!("[insertion] material copy failed: {error}");
            PasteResult::Failed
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

impl From<Interrupted> for crate::BackendError {
    fn from(report: Interrupted) -> Self {
        Self::new(
            crate::BackendErrorCode::OutcomeUnknown,
            format!(
                "Material paste interrupted (dispatched={}, uncertain={}, unsent={}). Check the destination before copying from history.",
                report.dispatched, report.uncertain, report.unsent
            ),
        )
    }
}

pub type DeliveryResult = Result<PasteResult, Interrupted>;

fn refusal(permission: Permission, unsent: PasteResult) -> PasteResult {
    match permission {
        Permission::Cancelled => PasteResult::Cancelled,
        Permission::Secure => PasteResult::Secure,
        Permission::Moved | Permission::Allowed => unsent,
    }
}

pub fn deliver<C: MaterialClipboard>(
    clipboard: &mut C,
    plan: &ClipboardPlan,
    restore_after_paste: bool,
    mut target: impl MaterialTarget,
) -> DeliveryResult {
    let session = clipboard.session();
    let _delivery = session.settled();
    let parts = plan.parts.as_slice();
    let start = clipboard.sequence();
    let newer = start != Some(plan.reference_revision);
    let restore_after_paste = restore_after_paste || newer;
    let first = target.before(Boundary::Preflight);
    if matches!(first, Permission::Cancelled | Permission::Secure)
        || (newer && first == Permission::Moved)
    {
        return Ok(refusal(first, PasteResult::Skipped));
    }
    let required =
        first == Permission::Moved || restore_after_paste || clipboard.requires_rollback_snapshot();
    let (previous, expected_first_rev) =
        match clipboard_delivery::backup(&session, clipboard, required, start) {
            Ok(value) => value,
            Err(status) => return Ok(status),
        };

    let copy_before_write = |clipboard: &mut C| {
        let Some(revision) = expected_first_rev.filter(|_| previous.is_some() && !newer) else {
            return PasteResult::Protected;
        };
        copy_remaining(clipboard, parts, revision, previous.as_ref())
    };
    let must_restore = |permission| {
        restore_after_paste || matches!(permission, Permission::Secure | Permission::Cancelled)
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
        let stop = |clipboard: &mut C, receipt, status, restore| {
            let copied = settle(clipboard, parts, index, receipt, previous.as_ref(), restore);
            if dispatched > 0 {
                Err(interrupted(index, false))
            } else if copied {
                Ok(PasteResult::Copied)
            } else {
                Ok(status)
            }
        };
        let mut image = matches!(part, DeliveryPart::Image { .. }) && target.can_paste_image();
        loop {
            let permission = target.before(Boundary::Preflight);
            if dispatched == 0
                && matches!(permission, Permission::Allowed | Permission::Moved)
                && (first == Permission::Moved || permission == Permission::Moved)
            {
                return Ok(copy_before_write(clipboard));
            }
            if permission != Permission::Allowed
                || last_receipt.is_some() && !clipboard.owns_write(last_receipt)
            {
                return stop(
                    clipboard,
                    last_receipt,
                    refusal(permission, PasteResult::Skipped),
                    must_restore(permission),
                );
            }
            let expected = last_receipt.or(expected_first_rev);
            let before = clipboard.sequence();
            let write = match part {
                DeliveryPart::Image { path, .. } if image => clipboard.write_image(path, expected),
                _ => {
                    let intent = if restore_after_paste || !last {
                        WriteIntent::Transient
                    } else {
                        WriteIntent::Explicit
                    };
                    clipboard.write_text(part_text(part), expected, intent)
                }
            };
            match write {
                Ok(true) => {
                    if let Some(leases) = session.leases() {
                        leases.clear_lease();
                    }
                }
                Ok(false) => return stop(clipboard, None, PasteResult::Skipped, true),
                Err(_) => {
                    clipboard_delivery::undo_failed_clear(clipboard, previous.as_ref());
                    if image && clipboard.sequence() == before {
                        if dispatched == 0 {
                            let permission = target.before(Boundary::Preflight);
                            return Ok(match permission {
                                Permission::Secure => PasteResult::Secure,
                                Permission::Cancelled => PasteResult::Cancelled,
                                _ => copy_before_write(clipboard),
                            });
                        }
                        image = false;
                        continue;
                    }
                    return stop(
                        clipboard,
                        last_receipt,
                        PasteResult::Failed,
                        must_restore(target.before(Boundary::Preflight)),
                    );
                }
            }

            last_receipt = clipboard.owned_sequence();
            let Some(revision) = last_receipt else {
                return stop(clipboard, None, PasteResult::Skipped, true);
            };
            clipboard.prepare_paste();
            let mut permission = None;
            let sent = clipboard.paste(|clipboard| {
                let current = target.before(Boundary::Dispatch);
                permission = Some(current);
                current == Permission::Allowed && clipboard.owns_write(last_receipt)
            });
            let uncertain = match sent {
                Ok(()) => false,
                Err(DispatchError::OutcomeUnknown) => true,
                Err(DispatchError::NotSent) => {
                    let permission = permission
                        .filter(|p| *p != Permission::Allowed)
                        .unwrap_or_else(|| target.before(Boundary::Preflight));
                    if !clipboard.owns_write(last_receipt) {
                        return stop(
                            clipboard,
                            None,
                            refusal(permission, PasteResult::Skipped),
                            true,
                        );
                    }
                    if dispatched == 0 {
                        // A refused first shortcut cannot be fixed by sending another format.
                        return stop(
                            clipboard,
                            last_receipt,
                            refusal(permission, PasteResult::Failed),
                            newer
                                || matches!(permission, Permission::Cancelled | Permission::Secure),
                        );
                    }
                    if permission != Permission::Allowed {
                        return stop(
                            clipboard,
                            last_receipt,
                            refusal(permission, PasteResult::Failed),
                            must_restore(permission),
                        );
                    }
                    if image {
                        image = false;
                        continue;
                    }
                    let restore = restore_after_paste || matches!(part, DeliveryPart::Image { .. });
                    return stop(clipboard, last_receipt, PasteResult::Failed, restore);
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
                    settle(
                        clipboard,
                        parts,
                        index + 1,
                        last_receipt,
                        previous.as_ref(),
                        must_restore(target.before(Boundary::Preflight)),
                    );
                }
                return Err(interrupted(index + 1, true));
            }
            if deferred {
                return Ok(PasteResult::Sent);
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
            let permission = if last {
                Permission::Allowed
            } else {
                target.after(sent)
            };
            if last || !clipboard.owns_write(last_receipt) || permission != Permission::Allowed {
                settle(
                    clipboard,
                    parts,
                    index + 1,
                    last_receipt,
                    previous.as_ref(),
                    must_restore(permission),
                );
                return if last {
                    Ok(PasteResult::Sent)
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
    Ok(PasteResult::Failed)
}
