//! Ordered final clipboard transaction. Successful image paste omits its
//! local-path fallback text; unavailable or unsent image pastes fall back to
//! pasting that text so the reference is not lost.
use super::clipboard_delivery::{self, ClipboardDelivery, DispatchError};
use crate::types::InsertStatus;
use openless_core::dictation_references::DeliveryPart;

/// The final-insertion gate runs before opening a clipboard transaction. A
/// missing original target must propagate to Core's history settlement, rather
/// than adopting a newer user copy as fallback clipboard ownership.
pub(crate) fn prepare(
    parts: Vec<DeliveryPart>,
    reactivate: impl FnOnce() -> Result<(), openless_core::BackendError>,
) -> Result<Option<Vec<DeliveryPart>>, openless_core::BackendError> {
    if !parts.iter().any(|part| matches!(part, DeliveryPart::Image { .. })) {
        return Ok(None);
    }
    reactivate()?;
    Ok(Some(parts))
}

pub(crate) trait MaterialClipboard: ClipboardDelivery {
    fn set_image(&mut self, path: &std::path::Path) -> Result<(), String>;
}
pub(crate) trait MaterialTarget {
    fn before(&mut self) -> bool;
    fn after(&mut self, part: &DeliveryPart) -> bool;
    fn can_paste_image(&mut self) -> bool { true }
}
pub(crate) struct TargetContinuity<I, P, E> { expected: Option<(u64, u64)>, identity: I, position: P, activity: E, epoch: Option<u64> }
impl<I: FnMut() -> bool, P: FnMut() -> Option<(u64, u64)>, E: FnMut() -> Option<u64>> TargetContinuity<I, P, E> {
    pub(crate) fn new(expected: Option<(u64, u64)>, identity: I, position: P, mut activity: E) -> Self { let epoch = activity(); Self { expected, identity, position, activity, epoch } }
}
impl<I: FnMut() -> bool, P: FnMut() -> Option<(u64, u64)>, E: FnMut() -> Option<u64>> MaterialTarget for TargetContinuity<I, P, E> {
    fn can_paste_image(&mut self) -> bool { self.epoch.is_some() && (self.activity)() == self.epoch }
    fn before(&mut self) -> bool {
        if (self.activity)() != self.epoch || !(self.identity)() { return false; }
        match self.expected {
            Some(expected) => match (self.position)() {
                Some((pos, sel_len)) => sel_len == 0 && pos >= expected.0,
                None => true,
            },
            None => true,
        }
    }
    fn after(&mut self, part: &DeliveryPart) -> bool {
        if (self.activity)() != self.epoch || !(self.identity)() { return false; }
        let Some(before) = self.expected else {
            return match part {
                DeliveryPart::Text(_) => true,
                DeliveryPart::Image { .. } => self.epoch.is_some(),
            };
        };
        let observed = (self.position)();
        let valid = match (part, observed) {
            // Zero physical user input + same foreground app/window already verified above.
            // Tolerate rich/Electron/WebView editors that normalize whitespace/newlines or
            // shift AX caret by >1 unit for image attachments, while still rejecting
            // non-empty user reselections (`sel_len != 0`) or backward caret jumps.
            (DeliveryPart::Text(_), Some((pos, sel_len))) => sel_len == 0 && pos >= before.0,
            (DeliveryPart::Text(_), None) => true,
            (DeliveryPart::Image { .. }, Some((pos, sel_len))) => {
                self.epoch.is_some() && sel_len == 0 && pos >= before.0
            }
            (DeliveryPart::Image { .. }, None) => self.epoch.is_some(),
        };
        if valid { self.expected = observed; }
        valid
    }
}
fn part_text(part: &DeliveryPart) -> &str {
    match part {
        DeliveryPart::Text(text) => text.as_str(),
        DeliveryPart::Image { fallback, .. } => fallback.as_str(),
    }
}
fn recover(clipboard: &mut impl MaterialClipboard, parts: &[DeliveryPart], from: usize, receipt: Option<u64>) -> bool {
    let pending = parts[from..].iter().map(part_text).collect::<String>();
    // Never replace a newer user copy. The complete result also remains in
    // history; this clipboard recovery contains only the unsent remainder.
    !pending.is_empty() && clipboard.owns_write(receipt) && clipboard.set_text_if_revision(&pending, receipt).unwrap_or(false)
}
pub(crate) fn deliver(
    clipboard: &mut impl MaterialClipboard,
    parts: &[DeliveryPart],
    restore_after_paste: bool,
    mut target: impl MaterialTarget,
) -> InsertStatus {
    let _delivery = clipboard_delivery::lock();
    if !target.before() { return InsertStatus::NotRequested; }
    let previous = clipboard.text().ok().flatten();
    let mut dispatched = false;
    let mut last_receipt = None;
    for (index, part) in parts.iter().enumerate() {
        if !target.before() || last_receipt.is_some() && !clipboard.owns_write(last_receipt) {
            let copied = recover(clipboard, parts, index, last_receipt);
            return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::NotRequested };
        }
        let text_to_paste: Option<&str> = match part {
            DeliveryPart::Text(text) => Some(text.as_str()),
            DeliveryPart::Image { path, fallback } => {
                if !target.can_paste_image() {
                    Some(fallback.as_str())
                } else {
                    let before = clipboard.sequence();
                    match clipboard.set_image(path) {
                        Err(error) => {
                            log::warn!("[references] clipboard material write: {error}");
                            if clipboard.sequence() == before {
                                Some(fallback.as_str())
                            } else {
                                let copied = recover(clipboard, parts, index, last_receipt);
                                return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::Failed };
                            }
                        }
                        Ok(()) => {
                            let receipt = clipboard.owned_sequence();
                            if !target.before() || !clipboard.owns_write(receipt) {
                                let copied = recover(clipboard, parts, index, receipt);
                                return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::NotRequested };
                            }
                            last_receipt = receipt;
                            match clipboard.paste() {
                                Ok(()) => {
                                    dispatched = true;
                                    clipboard.wait_for_consumption();
                                    if !clipboard.owns_write(receipt) || !target.after(part) {
                                        recover(clipboard, parts, index + 1, receipt);
                                        return InsertStatus::PasteSent;
                                    }
                                    None
                                }
                                Err(DispatchError::OutcomeUnknown) => {
                                    clipboard.wait_for_consumption();
                                    recover(clipboard, parts, index + 1, receipt);
                                    return InsertStatus::PasteSent;
                                }
                                Err(DispatchError::NotSent) => {
                                    // Definitely no image dispatch: fall back to pasting its text reference.
                                    Some(fallback.as_str())
                                }
                            }
                        }
                    }
                }
            }
        };
        let Some(text) = text_to_paste else { continue; };
        if text.is_empty() { continue; }
        if !target.before() || last_receipt.is_some() && !clipboard.owns_write(last_receipt) {
            let copied = recover(clipboard, parts, index, last_receipt);
            return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::NotRequested };
        }
        if let Err(error) = clipboard.set_text(text) {
            log::warn!("[references] clipboard material write: {error}");
            let copied = recover(clipboard, parts, index, last_receipt);
            return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::Failed };
        }
        let receipt = clipboard.owned_sequence();
        if !target.before() || !clipboard.owns_write(receipt) {
            let copied = recover(clipboard, parts, index, receipt);
            return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::NotRequested };
        }
        last_receipt = receipt;
        match clipboard.paste() {
            Ok(()) => dispatched = true,
            Err(DispatchError::OutcomeUnknown) => {
                clipboard.wait_for_consumption();
                recover(clipboard, parts, index + 1, receipt);
                return InsertStatus::PasteSent;
            }
            Err(DispatchError::NotSent) => {
                let copied = recover(clipboard, parts, index, receipt);
                return if dispatched { InsertStatus::PasteSent } else if copied { InsertStatus::CopiedFallback } else { InsertStatus::Failed };
            }
        }
        clipboard.wait_for_consumption();
        let text_part = DeliveryPart::Text(text.to_owned());
        if !clipboard.owns_write(receipt) || !target.after(&text_part) {
            recover(clipboard, parts, index + 1, receipt);
            return InsertStatus::PasteSent;
        }
    }
    if restore_after_paste && clipboard.owns_write(last_receipt) {
        if let Some(previous) = previous { let _ = clipboard.set_text_if_revision(&previous, last_receipt); }
    }
    if dispatched { InsertStatus::PasteSent } else { InsertStatus::Failed }
}
