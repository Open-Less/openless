use super::PasteReceipt;
use openless_core::text_delivery::bound_native::{Failure, Native, TextRange};
use std::cell::{Cell, RefCell};

struct Editor {
    value: RefCell<String>,
    range: Cell<Option<TextRange>>,
    focused: Cell<bool>,
    readable: Cell<bool>,
    reports_length: Cell<bool>,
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
            reports_length: Cell::new(true),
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
        (self.readable.get() && self.reports_length.get())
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
fn an_empty_editor_can_drop_its_placeholder_without_authorizing_return() {
    for after in ["工具🙂", "工具🙂\n"] {
        let editor = Editor::new("\n", Some(span(0, 0)));
        let proof = editor.capture("工具🙂");
        assert!(!proof.permits_return());
        assert!(proof.unchanged(&editor, &()));
        editor.value.replace(after.into());
        editor.range.set(Some(span(4, 0)));
        assert!(proof.confirm(&editor, &(), &(), "工具🙂", || false));
    }
}

#[test]
fn a_placeholder_receipt_never_discards_real_context_or_accepts_a_partial_write() {
    for (before, text, after, end) in [
        (" ", "x", "x", 1),
        ("\n\n", "x", "x", 1),
        ("z", "x", "x", 1),
        ("\n", "x", "y", 1),
        ("\n", "abc", "ab", 2),
        ("\n", "x", "xx", 2),
        ("\n", "x", "x", 0),
        ("\n", "x\n", "x\n", 2),
        ("\n", "\n", "\n", 1),
    ] {
        let editor = Editor::new(before, Some(span(0, 0)));
        let proof = editor.capture(text);
        editor.value.replace(after.into());
        editor.range.set(Some(span(end, 0)));
        assert!(!proof.confirm(&editor, &(), &(), text, || false), "{before:?} -> {after:?}");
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

#[test]
fn matching_length_caret_and_inserted_span_do_not_hide_collateral_edits() {
    for after in ["错🙂新尾", "前🙂新错", "前🙂新尾"] {
        let editor = Editor::new("前🙂旧尾", Some(span(3, 1)));
        let proof = editor.capture("新");
        editor.value.replace(after.into());
        editor.range.set(Some(span(4, 0)));
        assert_eq!(
            proof.confirm(&editor, &(), &(), "新", || false),
            after == "前🙂新尾",
            "{after}"
        );
    }
}

#[test]
fn selection_source_and_position_must_agree_before_dispatch() {
    let editor = Editor::new("前甲尾", Some(span(1, 1)));
    assert!(PasteReceipt::capture(&editor, &(), &(), editor.range.get(), "乙", "新").is_none());
    assert!(PasteReceipt::capture(&editor, &(), &(), None, "", "新").is_none());
}

#[test]
fn long_document_receipt_checks_both_edges_without_splitting_surrogate_pairs() {
    let prefix = "🙂".repeat(15_000);
    let editor = Editor::new(&format!("{prefix}左尾"), Some(span(30_001, 0)));
    let proof = editor.capture("段落\n第二行");
    for (left, right, ok) in [("左", "尾", true), ("变", "尾", false), ("左", "改", false)] {
        editor
            .value
            .replace(format!("{prefix}{left}段落\n第二行{right}"));
        editor.range.set(Some(span(30_007, 0)));
        assert_eq!(
            proof.confirm(&editor, &(), &(), "段落\n第二行", || false),
            ok
        );
    }
}

#[test]
fn final_preflight_blocks_same_length_edits_and_new_selections_during_clipboard_wait() {
    for range in [Some(span(1, 1)), None] {
        let original = if range.is_some() { "前旧尾" } else { "" };
        let editor = Editor::new(original, range);
        let proof = editor.capture("新");
        assert!(proof.unchanged(&editor, &()));
        editor.value.replace("前错尾".into());
        assert!(!proof.unchanged(&editor, &()));
        editor.value.replace(original.into());
        editor.range.set(Some(span(2, 0)));
        assert!(!proof.unchanged(&editor, &()));
    }
}

#[test]
fn missing_document_length_never_waives_the_final_range_check() {
    let editor = Editor::new("abcdef", Some(span(1, 0)));
    editor.reports_length.set(false);
    let proof = editor.capture("字");
    assert!(proof.unchanged(&editor, &()));
    editor.range.set(Some(span(2, 0)));
    assert!(!proof.unchanged(&editor, &()));
    editor.range.set(None);
    assert!(!proof.unchanged(&editor, &()));
}
