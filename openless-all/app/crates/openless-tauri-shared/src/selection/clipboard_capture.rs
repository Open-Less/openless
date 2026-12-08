//! Clipboard backup/restore ordering for Windows selection capture, independent of native I/O.

#[derive(Debug, PartialEq, Eq)]
pub enum ClipboardPollOutcome {
    /// The clipboard changed and its text was read successfully.
    Captured(String),
    /// The clipboard sequence never moved: the target app did not copy anything.
    Unchanged,
    /// The clipboard changed, but its text could not be read before the deadline.
    Unreadable,
}

pub trait ClipboardCapture {
    type Error;

    /// `None` means the text format is absent; access failures must return `Err`.
    fn backup_text(&mut self) -> Result<Option<String>, Self::Error>;
    fn copy_selection(&mut self) -> (bool, ClipboardPollOutcome, u64);
    fn sequence(&self) -> u64;
    fn restore_text(&mut self, text: &str);
    fn restore_text_if_current(&mut self, text: &str, expected: u64) -> bool {
        if self.sequence() != expected { return false; }
        self.restore_text(text); true
    }
}

pub fn capture_with_restore<C: ClipboardCapture>(
    clipboard: &mut C,
) -> Result<(bool, ClipboardPollOutcome), C::Error> {
    // An unreadable backup must never be treated as an empty clipboard: copying now could
    // destroy text that we cannot restore after the target app's Ctrl+C eventually succeeds.
    let original = clipboard.backup_text()?;
    let (post_ok, outcome, copied_sequence) = clipboard.copy_selection();

    // Equal text does not imply an unchanged clipboard: a browser or Word may also have
    // added HTML/RTF. Restore an observed change only while the same copy still owns the
    // clipboard; a newer external copy takes priority over this temporary borrow.
    if !matches!(&outcome, ClipboardPollOutcome::Unchanged)
        && clipboard.sequence() == copied_sequence
    {
        clipboard.restore_text_if_current(original.as_deref().unwrap_or(""), copied_sequence);
    }

    Ok((post_ok, outcome))
}
