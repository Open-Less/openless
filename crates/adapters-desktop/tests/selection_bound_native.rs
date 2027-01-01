#![allow(dead_code)]
use openless_core::text_delivery::Permission;
use openless_core::text_delivery::clipboard_delivery;
use openless_core::text_delivery::bound_native::{
    self, Binding, Failure, Native, PasteBaseline, TextRange,
};
use openless_core::text_delivery::direct_delivery;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Clone)]
struct Field {
    text: Vec<u16>,
    range: TextRange,
}

struct Desktop {
    session: clipboard_delivery::ClipboardSession,
    fields: RefCell<HashMap<u32, Field>>,
    focus: Cell<u32>,
    permission: Cell<bool>,
    no_length: Cell<bool>,
    missing_ranges: Cell<usize>,
    unavailable_guards: Cell<usize>,
    switch_during_gate: Cell<bool>,
    switch_after_submit: Cell<bool>,
    submit_error_after_write: Cell<bool>,
    submit_noop: Cell<bool>,
    paste_only: Cell<bool>,
    move_caret_only: Cell<bool>,
    reads: RefCell<Vec<u32>>,
    writes: RefCell<Vec<u32>>,
    focus_trace: RefCell<Vec<u32>>,
}
impl Desktop {
    fn fixture() -> (Self, Binding<u32, u32>, String) {
        let original = format!(
            " \t{} UNIQUE_MIDDLE_😀 {}\n ",
            "字".repeat(9000),
            "尾".repeat(9000)
        );
        let field = Field {
            text: format!("前{original}后").encode_utf16().collect(),
            range: TextRange {
                start: 1,
                length: original.encode_utf16().count() as u64,
            },
        };
        let range = field.range;
        (
            Self {
                session: Default::default(),
                fields: RefCell::new(HashMap::from([(1, field.clone()), (2, field)])),
                focus: Cell::new(1),
                permission: Cell::new(true),
                no_length: Cell::new(false),
                missing_ranges: Cell::new(0),
                unavailable_guards: Cell::new(0),
                switch_during_gate: Cell::new(false),
                switch_after_submit: Cell::new(false),
                submit_error_after_write: Cell::new(false),
                submit_noop: Cell::new(false),
                paste_only: Cell::new(false),
                move_caret_only: Cell::new(false),
                reads: RefCell::new(Vec::new()),
                writes: RefCell::new(Vec::new()),
                focus_trace: RefCell::new(vec![1]),
            },
            Binding {
                control: 1,
                window: 10,
                range,
            },
            original,
        )
    }
}
impl Native for Desktop {
    type Control = u32;
    type Window = u32;
    fn guard(&self, control: &u32, window: &u32) -> Result<(), Failure> {
        if self.unavailable_guards.get() > 0 {
            self.unavailable_guards
                .set(self.unavailable_guards.get() - 1);
            return Err(Failure::Unavailable);
        }
        if !self.permission.get() {
            return Err(Failure::Unavailable);
        }
        if *control != 1 || *window != 10 || self.focus.get() != 1 {
            return Err(Failure::TargetChanged);
        }
        if self.switch_during_gate.replace(false) {
            self.focus.set(2);
            self.focus_trace.borrow_mut().push(2);
            self.focus.set(1);
            self.focus_trace.borrow_mut().push(1);
        }
        Ok(())
    }
    fn selected_range(&self, control: &u32) -> Result<TextRange, Failure> {
        self.reads.borrow_mut().push(*control);
        if self.missing_ranges.get() > 0 {
            self.missing_ranges.set(self.missing_ranges.get() - 1);
            return Err(Failure::Unavailable);
        }
        Ok(self.fields.borrow()[control].range)
    }
    fn text_length(&self, control: &u32) -> Option<u64> {
        if self.no_length.get() {
            return None;
        }
        Some(self.fields.borrow().get(control)?.text.len() as u64)
    }
    fn text(&self, control: &u32, range: TextRange) -> Result<String, Failure> {
        self.reads.borrow_mut().push(*control);
        let fields = self.fields.borrow();
        let text = fields[control]
            .text
            .get(range.start as usize..(range.start + range.length) as usize)
            .ok_or(Failure::Unavailable)?;
        String::from_utf16(text).map_err(|_| Failure::Unavailable)
    }
    fn writable(&self, control: &u32) -> Result<(), Failure> {
        assert_eq!(*control, 1, "capabilities must belong to the frozen object");
        if self.paste_only.get() {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }
    fn submit(&self, control: &u32, replacement: &str) -> Result<(), Failure> {
        self.writes.borrow_mut().push(*control);
        if self.submit_noop.get() { return Err(Failure::WriteUnconfirmed); }
        let mut fields = self.fields.borrow_mut();
        let field = fields.get_mut(control).unwrap();
        let replacement: Vec<u16> = replacement.encode_utf16().collect();
        let start = field.range.start as usize;
        let end = start + field.range.length as usize;
        if !self.move_caret_only.get() {
            field.text.splice(start..end, replacement.iter().copied());
        }
        field.range = TextRange {
            start: (start + replacement.len()) as u64,
            length: 0,
        };
        if self.switch_after_submit.get() {
            self.focus.set(2);
        }
        if self.submit_error_after_write.get() {
            return Err(Failure::WriteUnconfirmed);
        }
        Ok(())
    }
}

#[test]
fn ignored_shortcut_and_a_matching_draft_cannot_authorize_return() {
    let (desktop, mut binding, original) = Desktop::fixture();
    binding.range.length = 0;
    desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
    let baseline =
        PasteBaseline::capture(&desktop, &1, &10, Some(binding.range), &original).unwrap();
    desktop.reads.borrow_mut().clear();
    let mut polls = 0;
    assert!(!baseline.confirm(&desktop, &1, &10, &original, || {
        polls += 1;
        polls < 4
    }));
    assert_eq!(polls, 4);
    assert_eq!(desktop.reads.borrow().len(), 4, "only the caret may be read");
    assert!(desktop.writes.borrow().is_empty());
}

#[test]
fn delayed_multiline_paste_must_match_both_text_and_caret_without_replaying() {
    for scenario in ["accepted", "focus", "permission", "selection", "draft"] {
        let (desktop, mut binding, _) = Desktop::fixture();
        let text = "第一行 😀\nlet x = format_value(0.05);\n".repeat(300);
        let caret = TextRange { start: 1 + text.encode_utf16().count() as u64, length: 0 };
        binding.range.length = 0;
        desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
        desktop.fields.borrow_mut().get_mut(&1).unwrap().text = "前后".encode_utf16().collect();
        let baseline =
            PasteBaseline::capture(&desktop, &1, &10, Some(binding.range), &text).unwrap();
        let mut polls = 0;
        let verified = baseline.confirm(&desktop, &1, &10, &text, || {
            polls += 1;
            match polls {
                1 => desktop.fields.borrow_mut().get_mut(&1).unwrap().range = caret,
                2 => {
                    let mut fields = desktop.fields.borrow_mut();
                    let field = fields.get_mut(&1).unwrap();
                    field.text = format!("前{text}后").encode_utf16().collect();
                    match scenario {
                        "focus" => desktop.focus.set(2),
                        "permission" => desktop.permission.set(false),
                        "selection" => field.range.length = 1,
                        "draft" => field.text[1] = b'x' as u16,
                        _ => {}
                    }
                }
                _ => return false,
            }
            true
        });
        assert_eq!(verified, scenario == "accepted", "{scenario}");
        assert!(desktop.writes.borrow().is_empty());
        assert!(desktop.reads.borrow().iter().all(|control| *control == 1));
        // A delayed Return must recheck even a previously confirmed receipt.
        desktop.fields.borrow_mut().get_mut(&1).unwrap().text[1] = b'y' as u16;
        assert!(!baseline.confirm(&desktop, &1, &10, &text, || false));
    }
}

#[test]
fn a_caret_move_over_matching_draft_text_does_not_confirm_a_paste() {
    let (desktop, mut binding, original) = Desktop::fixture();
    let selected = binding.range;
    binding.range.length = 0;
    desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
    let before = PasteBaseline::capture(&desktop, &1, &10, Some(binding.range), &original).unwrap();
    desktop.fields.borrow_mut().get_mut(&1).unwrap().range = TextRange {
        start: 1 + original.encode_utf16().count() as u64,
        length: 0,
    };
    assert!(!before.confirm(&desktop, &1, &10, &original, || false));
    for (no_length, initial) in [(true, binding.range), (true, selected), (false, selected)] {
        desktop.no_length.set(no_length);
        desktop.fields.borrow_mut().get_mut(&1).unwrap().range = initial;
        assert!(PasteBaseline::capture(&desktop, &1, &10, Some(initial), &original).is_none());
    }
    assert!(desktop.writes.borrow().is_empty());
}

#[test]
fn utf16_delta_verifies_the_exact_replacement_and_rejects_duplicate_writes() {
    for copies in [1, 2] {
        let (desktop, binding, _) = Desktop::fixture();
        let input = "Code 😀\n下一段";
        let baseline =
            PasteBaseline::capture(&desktop, &1, &10, Some(binding.range), input).unwrap();
        {
            let mut fields = desktop.fields.borrow_mut();
            let field = fields.get_mut(&1).unwrap();
            field.text = format!("前{}后", input.repeat(copies))
                .encode_utf16()
                .collect();
            field.range = TextRange {
                start: 1 + input.encode_utf16().count() as u64,
                length: 0,
            };
        }
        assert_eq!(
            baseline.confirm(&desktop, &1, &10, input, || false),
            copies == 1
        );
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn equal_length_edits_require_a_genuine_text_change_even_without_a_length_attribute() {
    for missing in [false, true] {
        let (desktop, _, _) = Desktop::fixture();
        desktop.no_length.set(missing);
        let selection = TextRange {
            start: 1,
            length: 3,
        };
        {
            let mut fields = desktop.fields.borrow_mut();
            let field = fields.get_mut(&1).unwrap();
            field.text = "前abc后".encode_utf16().collect();
            field.range = selection;
        }
        assert!(PasteBaseline::capture(&desktop, &1, &10, Some(selection), "abc").is_none());
        let before = PasteBaseline::capture(&desktop, &1, &10, Some(selection), "x😀").unwrap();
        desktop.fields.borrow_mut().get_mut(&1).unwrap().range = TextRange {
            start: 4,
            length: 0,
        };
        assert!(!before.confirm(&desktop, &1, &10, "x😀", || false));
        desktop.fields.borrow_mut().get_mut(&1).unwrap().text = "前x😀后".encode_utf16().collect();
        assert!(before.confirm(&desktop, &1, &10, "x😀", || false));
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn a_caretless_empty_editor_must_echo_the_entire_text_once_in_the_same_field() {
    let text = "🎙️ hello\n第二行 0.05\n".repeat(500);
    for scenario in [
        "accepted",
        "wrong",
        "focus",
        "permission",
        "duplicate",
        "unchanged",
    ] {
        let (desktop, _, _) = Desktop::fixture();
        assert!(PasteBaseline::capture(&desktop, &1, &10, None, &text).is_none());
        desktop
            .fields
            .borrow_mut()
            .get_mut(&1)
            .unwrap()
            .text
            .clear();
        desktop.no_length.set(true);
        assert!(PasteBaseline::capture(&desktop, &1, &10, None, &text).is_none());
        desktop.no_length.set(false);
        let baseline = PasteBaseline::capture(&desktop, &1, &10, None, &text).unwrap();
        assert!(!baseline.permits_return());
        let mut polls = 0;
        let ok = baseline.confirm(&desktop, &1, &10, &text, || {
            polls += 1;
            if polls > 1 {
                return false;
            }
            let mut fields = desktop.fields.borrow_mut();
            let field = fields.get_mut(&1).unwrap();
            field.text = text.encode_utf16().collect();
            match scenario {
                "wrong" => field.text[9] = b'x' as u16,
                "focus" => desktop.focus.set(2),
                "permission" => desktop.permission.set(false),
                "duplicate" => field.text.extend(text.encode_utf16()),
                "unchanged" => field.text.clear(),
                _ => {}
            }
            true
        });
        assert_eq!(ok, scenario == "accepted", "{scenario}");
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn moving_over_matching_text_is_not_a_direct_insert_receipt() {
    for no_length in [false, true] {
        let (desktop, mut binding, existing) = Desktop::fixture();
        binding.range.length = 0;
        desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
        desktop.no_length.set(no_length);
        desktop.move_caret_only.set(true);
        assert_eq!(
            bound_native::insert_at_caret(&desktop, &binding, &existing, || true),
            Err(Failure::WriteUnconfirmed),
        );
        assert_eq!(*desktop.writes.borrow(), [1]);
    }
}

#[test]
fn activity_after_the_final_ax_read_prevents_the_only_write() {
    let (desktop, mut binding, _) = Desktop::fixture();
    binding.range.length = 0;
    desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
    assert_eq!(
        bound_native::insert_at_caret(&desktop, &binding, "new", || false),
        Err(Failure::TargetChanged)
    );
    assert!(desktop.writes.borrow().is_empty());
}

#[test]
fn direct_dictation_checks_the_complete_multiline_utf16_receipt_without_pasting_twice() {
    let text = "文件 src/main.rs 🧑‍💻\nlet value = do_work();\n".repeat(650);
    for case in 0..7 {
        let (desktop, mut binding, _) = Desktop::fixture();
        binding.range = TextRange { start: 1, length: 0 };
        desktop.fields.borrow_mut().get_mut(&1).unwrap().range = binding.range;
        let sibling = desktop.fields.borrow()[&2].text.clone();
        match case {
            1 => desktop.permission.set(false),
            2 => desktop.fields.borrow_mut().get_mut(&1).unwrap().range.start += 1,
            3 => desktop.fields.borrow_mut().get_mut(&1).unwrap().range.length = 1,
            4 => desktop.switch_after_submit.set(true),
            5 => desktop.submit_error_after_write.set(true),
            6 => desktop.submit_noop.set(true),
            _ => {}
        }
        let result = bound_native::insert_at_caret(&desktop, &binding, &text, || true);
        match case {
            0 => {
                result.unwrap();
                let fields = desktop.fields.borrow();
                assert_eq!(fields[&1].range.start, 1 + text.encode_utf16().count() as u64);
                assert!(String::from_utf16(&fields[&1].text).unwrap().starts_with(&format!("前{text}")));
            }
            1..=3 => assert!(matches!(result, Err(Failure::Unavailable | Failure::SelectionChanged))),
            _ => assert_eq!(result, Err(Failure::WriteUnconfirmed)),
        }
        assert_eq!(desktop.writes.borrow().len(), usize::from(!matches!(case, 1..=3)));
        assert_eq!(desktop.fields.borrow()[&2].text, sibling);
    }
}

#[test]
fn a_to_b_to_a_can_only_operate_on_frozen_a_even_when_b_is_identical() {
    let (desktop, binding, original) = Desktop::fixture();
    let b = desktop.fields.borrow()[&2].text.clone();
    desktop.switch_during_gate.set(true);
    bound_native::replace(&desktop, &binding, &original, "替换😀").unwrap();
    assert_eq!(*desktop.focus_trace.borrow(), [1, 2, 1]);
    assert_eq!(*desktop.writes.borrow(), [1]);
    assert!(desktop.reads.borrow().iter().all(|object| *object == 1));
    assert_eq!(desktop.fields.borrow()[&2].text, b);
    assert_eq!(
        String::from_utf16(&desktop.fields.borrow()[&1].text).unwrap(),
        "前替换😀后"
    );
}

#[test]
fn another_control_or_window_or_permission_cannot_authorize_a_write() {
    for case in 0..4 {
        let (desktop, mut binding, original) = Desktop::fixture();
        match case {
            0 => binding.control = 2,
            1 => binding.window = 20,
            2 => desktop.focus.set(2),
            _ => desktop.permission.set(false),
        }
        assert!(bound_native::replace(&desktop, &binding, &original, "result").is_err());
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn original_range_and_complete_text_must_both_match_before_submission() {
    for change_range in [false, true] {
        let (desktop, binding, original) = Desktop::fixture();
        let mut fields = desktop.fields.borrow_mut();
        if change_range {
            fields.get_mut(&1).unwrap().range.start += 1;
        } else {
            fields.get_mut(&1).unwrap().text[5000] = '改' as u16;
        }
        drop(fields);
        assert_eq!(
            bound_native::replace(&desktop, &binding, &original, "result"),
            Err(Failure::SelectionChanged)
        );
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn submission_failure_is_unknown_and_never_retried_or_read_from_new_focus() {
    for setter_error in [false, true] {
        let (desktop, binding, original) = Desktop::fixture();
        desktop.switch_after_submit.set(true);
        desktop.submit_error_after_write.set(setter_error);
        assert_eq!(
            bound_native::replace(&desktop, &binding, &original, "already written"),
            Err(Failure::WriteUnconfirmed)
        );
        assert_eq!(*desktop.writes.borrow(), [1]);
        assert!(desktop.reads.borrow().iter().all(|object| *object == 1));
        assert_eq!(
            String::from_utf16(&desktop.fields.borrow()[&1].text).unwrap(),
            "前already written后"
        );
        assert!(String::from_utf16(&desktop.fields.borrow()[&2].text)
            .unwrap()
            .contains(&original));
    }
}

#[test]
fn unexpected_cf_type_and_non_range_axvalue_never_reach_the_range_decoder() {
    for (is_ax_value, is_range) in [(false, true), (true, false), (true, true)] {
        let kind_calls = Cell::new(0);
        let decode_calls = Cell::new(0);
        let result = bound_native::checked_range(
            || is_ax_value,
            || {
                kind_calls.set(kind_calls.get() + 1);
                is_range
            },
            || {
                decode_calls.set(decode_calls.get() + 1);
                Some((5, 3))
            },
        );
        assert_eq!(kind_calls.get(), usize::from(is_ax_value));
        assert_eq!(decode_calls.get(), usize::from(is_ax_value && is_range));
        assert_eq!(result.is_some(), is_ax_value && is_range);
    }
}

struct RecoveryClipboard<'a> {
    desktop: &'a Desktop,
    text: String,
    revision: u64,
    writes: Vec<String>,
    pastes: usize,
    accept_paste: bool,
}

impl clipboard_delivery::ClipboardDelivery for RecoveryClipboard<'_> {
    fn session(&self) -> clipboard_delivery::ClipboardSession {
        self.desktop.session.clone()
    }
    fn text(&mut self) -> Result<Option<String>, String> {
        Ok(Some(self.text.clone()))
    }
    fn write_text(&mut self,text: &str,expected:Option<u64>, _:openless_core::text_delivery::lease::WriteIntent)->Result<bool,String>{
        if expected.is_some() && self.sequence()!=expected {return Ok(false);}
        self.text = text.into();
        self.revision += 1;
        self.writes.push(text.into());
        Ok(true)
    }
    fn sequence(&self) -> Option<u64> {
        Some(self.revision)
    }
    fn paste(
        &mut self,
        current: impl FnOnce(&mut Self) -> bool,
    ) -> Result<(), clipboard_delivery::DispatchError> {
        if !current(self) {
            return Err(clipboard_delivery::DispatchError::NotSent);
        }
        self.pastes += 1;
        if self.accept_paste {
            self.desktop.submit_noop.set(false);
            self.desktop.submit(&1, &self.text).unwrap();
        }
        Ok(())
    }
    fn wait_for_consumption(&mut self) {}
}

fn recover(
    desktop: &Desktop,
    binding: &Binding<u32, u32>,
    original: &str,
    clipboard: &RefCell<RecoveryClipboard<'_>>,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    use openless_core::{BackendError, BackendErrorCode, InsertOutcome};
    direct_delivery::deliver(
        || {
            direct_delivery::native_result(
                bound_native::replace(desktop, binding, original, "replacement😀")
                    .map_err(|failure| failure.message().into()),
            )
        },
        |error| {
            if error.code == BackendErrorCode::OutcomeUnknown
                && bound_native::confirm_replacement(desktop, binding, "replacement😀").is_ok()
            {
                return Ok(InsertOutcome::Inserted);
            }
            direct_delivery::after_selection_rejection(
                error,
                || {
                    clipboard_delivery::paste(
                        &mut *clipboard.borrow_mut(),
                        "replacement😀",
                        false,
                        clipboard_delivery::PasteMode::Guarded(Some(1)),
                        || {
                            if bound_native::verify(desktop, binding, original).is_ok() {
                                Permission::Allowed
                            } else {
                                Permission::Moved
                            }
                        },
                        Some(&mut || {
                            bound_native::confirm_replacement(desktop, binding, "replacement😀")
                                .is_ok()
                        }),
                    )
                    .outcome()
                },
                || {
                    let copied = clipboard_delivery::copy(
                        &mut *clipboard.borrow_mut(),
                        "replacement😀",
                        clipboard_delivery::CopyMode::IfCurrent(Some(1)),
                        || true,
                    )
                    .map(|revision| revision.is_some())
                    .unwrap();
                    if copied {
                        Ok(InsertOutcome::CopiedFallback)
                    } else {
                        Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "selectionResultInHistory",
                        ))
                    }
                },
            )
        },
    )
}

#[test]
fn unsupported_ax_setter_allows_one_guarded_paste_without_post_success_copy() {
    let (desktop, binding, original) = Desktop::fixture();
    desktop.paste_only.set(true);
    let clipboard = RefCell::new(RecoveryClipboard {
        desktop: &desktop, text: original.clone(), revision: 1,
        writes: Vec::new(), pastes: 0, accept_paste: true,
    });
    assert_eq!(recover(&desktop, &binding, &original, &clipboard).unwrap(), openless_core::InsertOutcome::Inserted);
    let clipboard = clipboard.borrow();
    assert_eq!(clipboard.pastes, 1);
    assert_eq!(clipboard.writes, ["replacement😀"]);
    assert_eq!(String::from_utf16(&desktop.fields.borrow()[&1].text).unwrap(), "前replacement😀后");
    assert!(String::from_utf16(&desktop.fields.borrow()[&2].text).unwrap().contains(&original));
}

#[test]
fn ax_already_wrote_despite_setter_error_is_confirmed_without_duplicate_paste_or_copy() {
    let (desktop, binding, original) = Desktop::fixture();
    desktop.submit_error_after_write.set(true);
    let clipboard = RefCell::new(RecoveryClipboard {
        desktop: &desktop, text: original.clone(), revision: 1,
        writes: Vec::new(), pastes: 0, accept_paste: true,
    });
    assert_eq!(recover(&desktop, &binding, &original, &clipboard).unwrap(), openless_core::InsertOutcome::Inserted);
    assert_eq!(clipboard.borrow().pastes, 0);
    assert!(clipboard.borrow().writes.is_empty());
    assert_eq!(*desktop.writes.borrow(), [1]);
}

#[test]
fn changed_focus_or_window_copies_result_without_native_write_or_paste() {
    for changed_window in [false, true] {
        let (desktop, mut binding, original) = Desktop::fixture();
        if changed_window { binding.window = 20; } else { desktop.focus.set(2); }
        let clipboard = RefCell::new(RecoveryClipboard {
            desktop: &desktop, text: original.clone(), revision: 1,
            writes: Vec::new(), pastes: 0, accept_paste: true,
        });
        assert_eq!(recover(&desktop, &binding, &original, &clipboard).unwrap(), openless_core::InsertOutcome::CopiedFallback);
        assert!(desktop.writes.borrow().is_empty());
        assert_eq!(clipboard.borrow().pastes, 0);
        assert_eq!(clipboard.borrow().writes, ["replacement😀"]);
    }
}

#[test]
fn unconfirmed_paste_retains_result_reports_unknown_and_never_retries() {
    let (desktop, binding, original) = Desktop::fixture();
    desktop.paste_only.set(true);
    let clipboard = RefCell::new(RecoveryClipboard {
        desktop: &desktop, text: original.clone(), revision: 1,
        writes: Vec::new(), pastes: 0, accept_paste: false,
    });
    let error = recover(&desktop, &binding, &original, &clipboard).unwrap_err();
    assert_eq!(error.code, openless_core::BackendErrorCode::OutcomeUnknown);
    assert_eq!(error.message, "selectionPolishWriteUnconfirmed");
    assert_eq!(error.details.unwrap()["result_copied"], true);
    assert_eq!(clipboard.borrow().pastes, 1);
    assert_eq!(clipboard.borrow().writes, ["replacement😀"]);
    assert!(
        desktop.writes.borrow().is_empty(),
        "no AX setter was attempted"
    );
}

#[test]
fn recovery_respects_a_newer_user_clipboard_revision() {
    let (desktop, binding, original) = Desktop::fixture();
    desktop.submit_noop.set(true);
    let clipboard = RefCell::new(RecoveryClipboard {
        desktop: &desktop, text: "user copy".into(), revision: 2,
        writes: Vec::new(), pastes: 0, accept_paste: true,
    });
    let error = recover(&desktop, &binding, &original, &clipboard).unwrap_err();
    assert_eq!(error.code, openless_core::BackendErrorCode::OutcomeUnknown);
    assert!(error.details.is_none());
    assert_eq!(clipboard.borrow().text, "user copy");
    assert_eq!(clipboard.borrow().pastes, 0);
    assert!(clipboard.borrow().writes.is_empty());
}

#[test]
fn transient_focus_and_range_reads_retry_but_a_real_move_is_terminal() {
    let (desktop, binding, _) = Desktop::fixture();
    let baseline = PasteBaseline::capture(&desktop, &1, &10, Some(binding.range), "文").unwrap();
    desktop.submit(&1, "文").unwrap();
    desktop.unavailable_guards.set(1);
    desktop.missing_ranges.set(1);
    let mut remaining = 2;
    assert!(baseline.confirm(&desktop, &1, &10, "文", || {
        remaining -= 1;
        remaining >= 0
    }));
    assert_eq!(remaining, 0);
    desktop.fields.borrow_mut().get_mut(&1).unwrap().range.start += 1;
    assert!(!baseline.confirm(&desktop, &1, &10, "文", || panic!("caret moved")));
    desktop.focus.set(2);
    assert!(!baseline.confirm(&desktop, &1, &10, "文", || panic!("focus changed")));
    assert_eq!(&*desktop.writes.borrow(), &[1]);
}

#[test]
fn short_range_less_editors_need_one_exact_insertion_and_never_authorize_return() {
    for (before, pasted, after, expected) in [
        ("前😀后", "你好", "前😀你好后", true),
        ("前😀后", "你好", "前你好后", false),
        ("前😀后", "你好", "前😀你好尾", false),
        ("前😀后", "你好", "前😀你好你好后", false),
        ("aaa", "aa", "aaaaa", false),
        ("aba", "aba", "abaaba", false),
    ] {
        let (desktop, _, _) = Desktop::fixture();
        desktop.missing_ranges.set(10);
        desktop.fields.borrow_mut().get_mut(&1).unwrap().text = before.encode_utf16().collect();
        let baseline = PasteBaseline::capture(&desktop, &1, &10, None, pasted).unwrap();
        assert!(!baseline.permits_return());
        desktop.fields.borrow_mut().get_mut(&1).unwrap().text = after.encode_utf16().collect();
        assert_eq!(
            baseline.confirm(&desktop, &1, &10, pasted, || false),
            expected
        );
        desktop.focus.set(2);
        assert!(!baseline.confirm(&desktop, &1, &10, pasted, || panic!("focus changed")));
        assert!(desktop.writes.borrow().is_empty());
    }
}

#[test]
fn lost_native_ack_is_not_permission_to_replay_even_if_the_field_still_looks_unchanged() {
    let error = openless_core::BackendError::new(
        openless_core::BackendErrorCode::OutcomeUnknown,
        Failure::WriteUnconfirmed.message(),
    );
    let result = direct_delivery::after_selection_rejection(
        error,
        || panic!("must not paste a second time while AX can still commit"),
        || panic!("must not replace the clipboard on a lost acknowledgement"),
    );
    assert_eq!(
        result.unwrap_err().code,
        openless_core::BackendErrorCode::OutcomeUnknown
    );
}
