#[derive(Debug, PartialEq, Eq)]
pub enum ClipboardPollOutcome {
    Captured(String),
    Unchanged,
    Unreadable,
}

pub trait ClipboardCapture {
    type Error;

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
    let original = clipboard.backup_text()?;
    let (post_ok, outcome, copied_sequence) = clipboard.copy_selection();

    if !matches!(&outcome, ClipboardPollOutcome::Unchanged)
        && clipboard.sequence() == copied_sequence
    {
        clipboard.restore_text_if_current(original.as_deref().unwrap_or(""), copied_sequence);
    }

    Ok((post_ok, outcome))
}
