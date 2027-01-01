use openless_core::text_delivery::clipboard_capture::*;
use openless_core::text_delivery::lease::ClipboardSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadError {
    Occupied,
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
struct ClipboardContents {
    text: String,
    rich_text: bool,
}

impl ClipboardContents {
    fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            rich_text: false,
        }
    }
}

struct FakeClipboard {
    backup_error: Option<ReadError>,
    has_text: bool,
    protected: bool,
    contents: ClipboardContents,
    copy_result: Option<(bool, ClipboardPollOutcome)>,
    copies: usize,
    restores: usize,
    sequence: u64,
    newer_copy: bool,
}

impl FakeClipboard {
    fn new(original: &str, outcome: ClipboardPollOutcome) -> Self {
        Self {
            backup_error: None,
            has_text: true,
            protected: false,
            contents: ClipboardContents::plain(original),
            copy_result: Some((true, outcome)),
            copies: 0,
            restores: 0,
            sequence: 1,
            newer_copy: false,
        }
    }
}

impl ClipboardCapture for FakeClipboard {
    type Error = ReadError;

    fn backup(&mut self) -> Result<(ClipboardSnapshot, u64), ReadError> {
        if let Some(error) = self.backup_error {
            return Err(error);
        }
        let saved = if self.protected {
            ClipboardSnapshot::NonText
        } else if self.has_text {
            ClipboardSnapshot::Text(self.contents.text.clone())
        } else {
            ClipboardSnapshot::Empty
        };
        Ok((saved, self.sequence))
    }

    fn copy_selection(&mut self, _: u64) -> (bool, ClipboardPollOutcome, u64) {
        self.copies += 1;
        let result = self.copy_result.take().expect("copy requested only once");
        match &result.1 {
            ClipboardPollOutcome::Captured(text) => {
                self.contents = ClipboardContents {
                    text: text.clone(),
                    rich_text: true,
                };
            }
            ClipboardPollOutcome::Unreadable => {
                self.contents = ClipboardContents::plain("");
                self.has_text = false;
            }
            ClipboardPollOutcome::Protected => {
                self.contents = ClipboardContents::plain("protected external offer");
            }
            ClipboardPollOutcome::Unchanged => {}
        }
        self.sequence += 1;
        let copied_sequence = self.sequence;
        if self.newer_copy {
            self.contents = ClipboardContents::plain("new external copy");
            self.sequence += 1;
        }
        (result.0, result.1, copied_sequence)
    }

    fn sequence(&self) -> Option<u64> {
        Some(self.sequence)
    }

    fn restore_if_current(&mut self, snapshot: &ClipboardSnapshot, expected: u64) {
        assert_eq!(self.sequence, expected);
        self.restores += 1;
        self.has_text = matches!(snapshot, ClipboardSnapshot::Text(_));
        self.contents = match snapshot {
            ClipboardSnapshot::Text(text) => ClipboardContents::plain(text),
            ClipboardSnapshot::Empty => ClipboardContents::plain(""),
            ClipboardSnapshot::NonText | ClipboardSnapshot::Items(_) => unreachable!(),
        };
    }
}

#[test]
fn a_protected_offer_during_selection_is_not_used_or_overwritten() {
    let mut initial = FakeClipboard::new(
        "protected",
        ClipboardPollOutcome::Captured("selection".into()),
    );
    initial.protected = true;
    assert_eq!(
        capture_with_restore(&mut initial),
        Ok((false, ClipboardPollOutcome::Protected))
    );
    assert_eq!((initial.copies, initial.restores), (0, 0));
    assert_eq!(initial.contents, ClipboardContents::plain("protected"));

    let mut clipboard = FakeClipboard::new("original", ClipboardPollOutcome::Protected);
    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Protected))
    );
    assert_eq!((clipboard.copies, clipboard.restores), (1, 0));
    assert_eq!(
        clipboard.contents,
        ClipboardContents::plain("protected external offer")
    );
}

#[test]
fn newer_external_copy_is_not_replaced_by_capture_restore() {
    let mut clipboard = FakeClipboard::new(
        "original",
        ClipboardPollOutcome::Captured("selection".into()),
    );
    clipboard.newer_copy = true;
    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Unreadable)),
        "a racing clipboard value must never be passed to the selection engine",
    );
    assert_eq!(
        clipboard.contents,
        ClipboardContents::plain("new external copy")
    );
    assert_eq!(clipboard.restores, 0);
}

#[test]
fn backup_failure_never_copies_or_clears_original_text() {
    for error in [ReadError::Occupied, ReadError::Unknown] {
        let mut clipboard = FakeClipboard::new(
            "original",
            ClipboardPollOutcome::Captured("selected".into()),
        );
        clipboard.backup_error = Some(error);

        assert_eq!(capture_with_restore(&mut clipboard), Err(error));
        assert_eq!(clipboard.contents, ClipboardContents::plain("original"));
        assert_eq!(clipboard.copies, 0);
        assert_eq!(clipboard.restores, 0);
    }
}

#[test]
fn equal_text_from_rich_selection_restores_original_plain_clipboard() {
    let mut clipboard = FakeClipboard::new("same", ClipboardPollOutcome::Captured("same".into()));

    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Captured("same".into())))
    );
    assert_eq!(clipboard.contents, ClipboardContents::plain("same"));
    assert_eq!(clipboard.restores, 1);
}

#[test]
fn captured_selection_is_returned_after_restoring_original_text() {
    let mut clipboard = FakeClipboard::new(
        "original",
        ClipboardPollOutcome::Captured("selected".into()),
    );

    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Captured("selected".into())))
    );
    assert_eq!(clipboard.contents, ClipboardContents::plain("original"));
    assert_eq!(clipboard.restores, 1);
}

#[test]
fn unchanged_clipboard_is_not_written_again() {
    let mut clipboard = FakeClipboard::new("original", ClipboardPollOutcome::Unchanged);
    clipboard.contents.rich_text = true;

    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Unchanged))
    );
    assert_eq!(clipboard.contents.text, "original");
    assert!(clipboard.contents.rich_text);
    assert_eq!(clipboard.restores, 0);
}

#[test]
fn changed_but_unreadable_clipboard_still_restores_backup() {
    let mut clipboard = FakeClipboard::new("original", ClipboardPollOutcome::Unreadable);

    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((true, ClipboardPollOutcome::Unreadable))
    );
    assert_eq!(clipboard.contents, ClipboardContents::plain("original"));
    assert_eq!(clipboard.restores, 1);
}

#[test]
fn absent_text_backup_clears_the_selection_copy() {
    let mut clipboard = FakeClipboard::new("", ClipboardPollOutcome::Captured("selected".into()));
    clipboard.has_text = false;

    assert!(capture_with_restore(&mut clipboard).is_ok());
    assert!(!clipboard.has_text);
    assert_eq!(clipboard.contents, ClipboardContents::plain(""));
    assert_eq!(clipboard.restores, 1);
}

#[test]
fn failed_shortcut_still_restores_an_observed_clipboard_change() {
    let mut clipboard = FakeClipboard::new("original", ClipboardPollOutcome::Unreadable);
    clipboard.copy_result.as_mut().unwrap().0 = false;

    assert_eq!(
        capture_with_restore(&mut clipboard),
        Ok((false, ClipboardPollOutcome::Unreadable))
    );
    assert_eq!(clipboard.contents, ClipboardContents::plain("original"));
}
