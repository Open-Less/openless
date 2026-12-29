use super::*;
use std::cell::{Cell, RefCell};

struct Editor {
    value: RefCell<String>,
    range: Cell<Option<TextRange>>,
    focused: Cell<bool>,
    readable: Cell<bool>,
}

fn span(start: u64, length: u64) -> TextRange {
    TextRange { start, length }
}

impl Editor {
    fn new(text: &str, range: Option<TextRange>) -> Self {
        Self {
            value: RefCell::new(text.to_owned()),
            range: Cell::new(range),
            focused: Cell::new(true),
            readable: Cell::new(true),
        }
    }

    fn capture(&self, text: &str) -> PasteReceipt {
        PasteReceipt::capture(self, &(), &(), self.range.get(), "", text).unwrap()
    }
}

impl Native for Editor {
    type Control = ();
    type Window = ();

    fn guard(&self, _: &(), _: &()) -> Result<(), Failure> {
        self.focused
            .get()
            .then_some(())
            .ok_or(Failure::TargetChanged)
    }

    fn selected_range(&self, _: &()) -> Result<TextRange, Failure> {
        self.range.get().ok_or(Failure::Unavailable)
    }

    fn text_length(&self, _: &()) -> Option<u64> {
        self.readable
            .get()
            .then(|| self.value.borrow().encode_utf16().count() as u64)
    }

    fn text(&self, _: &(), range: TextRange) -> Result<String, Failure> {
        if !self.readable.get() {
            return Err(Failure::Unavailable);
        }
        let value: Vec<_> = self.value.borrow().encode_utf16().collect();
        let units = value
            .get(range.start as usize..(range.start + range.length) as usize)
            .ok_or(Failure::Unavailable)?;
        String::from_utf16(units).map_err(|_| Failure::Unavailable)
    }

    fn writable(&self, _: &()) -> Result<(), Failure> {
        panic!("confirmation is read-only")
    }

    fn submit(&self, _: &(), _: &str) -> Result<(), Failure> {
        panic!("confirmation must never replay the edit")
    }
}

#[test]
fn chromium_can_expose_intermediate_caret_before_delayed_text_and_ime_commit() {
    let editor = Editor::new("🙂尾", Some(span(2, 0)));
    let proof = editor.capture("é\n中");
    let mut step = 0;
    assert!(proof.confirm(&editor, &(), &(), "é\n中", || {
        step += 1;
        match step {
            1 => editor.range.set(None),
            2 => editor.range.set(Some(span(3, 0))),
            3 => editor.range.set(Some(span(7, 0))),
            4 => editor.readable.set(false),
            5 => {
                editor.readable.set(true);
                editor.value.replace("🙂e\u{301}\r\n中尾".into());
            }
            _ => return false,
        }
        true
    }));
    assert_eq!(step, 5);
}

#[test]
fn wrong_content_stale_edit_focus_loss_and_intervening_selection_never_confirm() {
    for (after, range, focused, readable) in [
        ("prefix", span(6, 0), true, true),
        ("prefixab", span(8, 0), true, true),
        ("prefixabd", span(9, 0), true, true),
        ("prefixabc", span(9, 0), false, true),
        ("prefixabc", span(9, 0), true, false),
        ("prefixabc", span(8, 1), true, true),
        ("prefixabc", span(8, 0), true, true),
        ("prefixabc!", span(9, 0), true, true),
    ] {
        let editor = Editor::new("prefix", Some(span(6, 0)));
        let proof = editor.capture("abc");
        editor.value.replace(after.into());
        editor.range.set(Some(range));
        editor.focused.set(focused);
        editor.readable.set(readable);
        assert!(!proof.confirm(&editor, &(), &(), "abc", || false));
    }
}

#[test]
fn replacing_the_selection_requires_an_actual_edit_even_if_the_caret_advances() {
    for (text, expected) in [("old", false), ("new", true)] {
        let editor = Editor::new("aoldb", Some(span(1, 3)));
        let proof = editor.capture(text);
        editor.value.replace(format!("a{text}b"));
        editor.range.set(Some(span(4, 0)));
        assert_eq!(proof.confirm(&editor, &(), &(), text, || false), expected);
    }
}

#[test]
fn ax_value_only_proof_requires_unique_growth_and_cannot_submit_return() {
    for (before, after, expected) in [
        ("abc", "axbc", true),
        ("x", "xx", false),
        ("ax", "ax", false),
    ] {
        let editor = Editor::new(before, None);
        let proof = editor.capture("x");
        editor.value.replace(after.into());
        assert!(!proof.permits_return());
        assert_eq!(proof.confirm(&editor, &(), &(), "x", || false), expected);
    }
}

#[test]
fn no_proof_when_the_editor_is_unreadable_or_blocked_at_capture() {
    let editor = Editor::new("", None);
    editor.readable.set(false);
    assert!(PasteReceipt::capture(&editor, &(), &(), None, "", "secret").is_none());
    editor.readable.set(true);
    editor.focused.set(false);
    assert!(PasteReceipt::capture(&editor, &(), &(), None, "", "secret").is_none());
}

#[test]
fn short_value_only_editor_can_prove_normalized_insertion_and_replacement() {
    for (before, source, after, expected) in [
        ("前后", "", "前e\u{301}\r\n后", true),
        ("前旧后", "旧", "前e\u{301}\r\n后", true),
        ("前旧后", "旧", "前e\u{301}\r\n旧后", false),
        ("前旧后", "旧", "改e\u{301}\r\n后", false),
        ("前旧后", "旧", "前旧后", false),
    ] {
        let editor = Editor::new(before, None);
        let proof = PasteReceipt::capture(&editor, &(), &(), None, source, "é\n").unwrap();
        editor.value.replace(after.into());
        assert_eq!(proof.confirm(&editor, &(), &(), "é\n", || false), expected);
        assert!(!proof.permits_return());
    }
}

#[test]
fn value_only_overlap_and_duplicate_paste_are_not_receipts() {
    assert_eq!(unique_change("aaa", "aa", "aa", "a"), None);
    assert_eq!(unique_change("a", "abb", "", "b"), None);
    assert_eq!(unique_change("a", "ab", "", "b"), Some(2));
    assert_eq!(unique_change("🙂ab", "🙂b", "ab", "b"), Some(3));
}

pub(crate) fn assert_appkit_receipt(text: &str, actual: &str, location: u64, length: u64) {
    let editor = Editor::new("prefix|suffix", Some(span(6, 1)));
    let receipt = editor.capture(text);
    editor.value.replace(actual.to_owned());
    editor.range.set(Some(span(location, length)));
    assert!(
        receipt.confirm(&editor, &(), &(), text, || false),
        "AppKit reported selection ({location}, {length}) after a {}-unit write",
        text.encode_utf16().count()
    );
}
