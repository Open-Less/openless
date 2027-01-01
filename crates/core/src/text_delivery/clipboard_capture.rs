use super::lease::ClipboardSnapshot;

#[derive(Debug, PartialEq, Eq)]
pub enum ClipboardPollOutcome {
    Captured(String),
    Unchanged,
    Unreadable,
    /// A protected offer is never evidence that the selection owns this revision.
    Protected,
}

pub trait ClipboardCapture {
    type Error;

    fn backup(&mut self) -> Result<(ClipboardSnapshot, u64), Self::Error>;
    fn copy_selection(&mut self, expected: u64) -> (bool, ClipboardPollOutcome, u64);
    fn sequence(&self) -> Option<u64>;
    fn restore_if_current(&mut self, snapshot: &ClipboardSnapshot, expected: u64);
}

pub fn capture_with_restore<C: ClipboardCapture>(
    clipboard: &mut C,
) -> Result<(bool, ClipboardPollOutcome), C::Error> {
    let (original, revision) = clipboard.backup()?;
    if matches!(original, ClipboardSnapshot::NonText) || clipboard.sequence() != Some(revision) {
        return Ok((false, ClipboardPollOutcome::Protected));
    }
    let (post_ok, outcome, copied_sequence) = clipboard.copy_selection(revision);

    if matches!(
        &outcome,
        ClipboardPollOutcome::Captured(_) | ClipboardPollOutcome::Unreadable
    ) {
        if clipboard.sequence() != Some(copied_sequence) {
            return Ok((post_ok, ClipboardPollOutcome::Unreadable));
        }
        clipboard.restore_if_current(&original, copied_sequence);
    }

    Ok((post_ok, outcome))
}
