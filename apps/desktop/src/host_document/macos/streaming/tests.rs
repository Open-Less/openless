use super::*;
use crate::types::MacosNewlineMode;
use std::cell::Cell;

#[test]
fn cumulative_receipt_counts_only_posted_unicode_and_ignores_swallowed_cr() {
    let mut progress = KeyboardDeliveryProgress::new(Some(7));
    assert_eq!(progress.expected(), DeliveryExpectation::NothingPosted);
    progress.record_posted("A🙂\r", MacosNewlineMode::ShiftReturn);
    progress.record_posted("\n界", MacosNewlineMode::ShiftReturn);
    assert_eq!(
        progress.expected(),
        DeliveryExpectation::Caret {
            start: 7,
            expected: 12
        }
    );
}

#[test]
fn submitting_return_and_unknown_offsets_keep_posted_input_fallback() {
    let mut progress = KeyboardDeliveryProgress::new(Some(5));
    progress.record_posted("first", MacosNewlineMode::Return);
    progress.record_posted("\nsecond", MacosNewlineMode::Return);
    progress.record_posted("more", MacosNewlineMode::Return);
    assert_eq!(progress.expected(), DeliveryExpectation::Unavailable);
    let mut unknown = KeyboardDeliveryProgress::new(None);
    unknown.record_posted("text", MacosNewlineMode::ShiftReturn);
    assert_eq!(unknown.expected(), DeliveryExpectation::Unavailable);
    let mut cr = KeyboardDeliveryProgress::new(None);
    cr.record_posted("\r", MacosNewlineMode::Return);
    assert_eq!(cr.expected(), DeliveryExpectation::NothingPosted);
}

#[test]
fn delivery_offset_overflow_does_not_wrap_into_a_false_receipt() {
    let mut progress = KeyboardDeliveryProgress::new(Some(usize::MAX));
    progress.record_posted("x", MacosNewlineMode::ShiftReturn);
    assert_eq!(progress.expected(), DeliveryExpectation::Unavailable);
}

#[test]
fn delivery_requires_the_exact_unselected_caret() {
    for sample in [(120, 20), (121, 0), (99, 0)] {
        assert_eq!(
            wait_for_caret_delivery(
                100,
                120,
                || Some(sample),
                || Duration::ZERO,
                || panic!("user changes must end the wait")
            ),
            KeyboardDeliveryOutcome::Unavailable
        );
    }
    let mut samples = [(100, 0), (101, 0), (119, 0), (120, 0)].into_iter();
    let clock = Cell::new(Duration::ZERO);
    assert_eq!(
        wait_for_caret_delivery(
            100,
            120,
            || samples.next(),
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(10))
        ),
        KeyboardDeliveryOutcome::Delivered
    );
    assert_eq!(clock.get(), Duration::from_millis(30));
}

#[test]
fn stale_readable_caret_stops_after_short_no_progress_budget() {
    let clock = Cell::new(Duration::ZERO);
    assert_eq!(
        wait_for_caret_delivery(
            100,
            120,
            || Some((100, 0)),
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(10))
        ),
        KeyboardDeliveryOutcome::NoProgress
    );
    assert_eq!(clock.get(), DELIVERY_NO_PROGRESS_BUDGET);
}

#[test]
fn progressing_target_can_take_longer_than_one_no_progress_budget() {
    let clock = Cell::new(Duration::ZERO);
    let offset = Cell::new(0);
    assert_eq!(
        wait_for_caret_delivery(
            0,
            5,
            || {
                offset.set(offset.get() + 1);
                Some((offset.get(), 0))
            },
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(200))
        ),
        KeyboardDeliveryOutcome::Delivered
    );
    assert_eq!(clock.get(), Duration::from_millis(800));
}

#[test]
fn even_progressing_targets_have_a_hard_deadline() {
    let clock = Cell::new(Duration::ZERO);
    let offset = Cell::new(0);
    assert_eq!(
        wait_for_caret_delivery(
            0,
            usize::MAX,
            || {
                offset.set(offset.get() + 1);
                Some((offset.get(), 0))
            },
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(100))
        ),
        KeyboardDeliveryOutcome::TimedOut
    );
    assert_eq!(clock.get(), DELIVERY_TOTAL_BUDGET);
}

#[test]
fn unavailable_range_never_waits() {
    assert_eq!(
        wait_for_caret_delivery(
            0,
            5,
            || None,
            || Duration::ZERO,
            || panic!("unavailable target must not wait")
        ),
        KeyboardDeliveryOutcome::Unavailable
    );
}

#[test]
fn a_slow_ax_read_cannot_extend_the_total_deadline() {
    let clock = Cell::new(Duration::ZERO);
    assert_eq!(
        wait_for_caret_delivery(
            0,
            5,
            || {
                clock.set(DELIVERY_TOTAL_BUDGET);
                Some((5, 0))
            },
            || clock.get(),
            || panic!("deadline already elapsed"),
        ),
        KeyboardDeliveryOutcome::TimedOut
    );
}

struct FakeRollbackAx {
    text: String,
    selection: CFRange,
    original_target: bool,
    writable: bool,
    fail_set_range: bool,
    fail_set_text: bool,
    drop_target_after_select: bool,
    mutate_after_select: Option<String>,
    selected_text_override: Option<Option<String>>,
    set_range_calls: Vec<CFRange>,
    set_text_calls: Vec<String>,
}

impl FakeRollbackAx {
    fn after_streaming(before: &str, emitted: &str, after: &str) -> (Self, StreamingBaseline) {
        let anchor_utf16 = before.encode_utf16().count();
        let initial_total_utf16 = anchor_utf16 + after.encode_utf16().count();
        let emitted_utf16 = emitted.encode_utf16().count();
        let baseline = StreamingBaseline {
            anchor_utf16,
            initial_total_utf16,
            before_text: before.to_string(),
            after_text: after.to_string(),
        };
        let driver = Self {
            text: format!("{before}{emitted}{after}"),
            selection: CFRange {
                location: (anchor_utf16 + emitted_utf16) as isize,
                length: 0,
            },
            original_target: true,
            writable: true,
            fail_set_range: false,
            fail_set_text: false,
            drop_target_after_select: false,
            mutate_after_select: None,
            selected_text_override: None,
            set_range_calls: Vec::new(),
            set_text_calls: Vec::new(),
        };
        (driver, baseline)
    }
}

impl RollbackAxOps for FakeRollbackAx {
    fn verify_original_target(&self) -> bool {
        self.original_target
    }

    fn verify_writable(&self) -> bool {
        self.writable
    }

    fn selected_range(&self) -> Option<CFRange> {
        Some(self.selection)
    }

    fn number_of_characters(&self) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn text_window(&self, start: usize, length: usize) -> Option<String> {
        let units = self.text.encode_utf16().collect::<Vec<_>>();
        String::from_utf16(units.get(start..start.checked_add(length)?)?).ok()
    }

    fn selected_text(&self) -> Option<String> {
        if let Some(over) = &self.selected_text_override {
            return over.clone();
        }
        let start = usize::try_from(self.selection.location).ok()?;
        let len = usize::try_from(self.selection.length).ok()?;
        let units: Vec<u16> = self.text.encode_utf16().collect();
        let end = start.checked_add(len)?;
        String::from_utf16(units.get(start..end)?).ok()
    }

    fn set_selected_range(&mut self, range: CFRange) -> bool {
        self.set_range_calls.push(range);
        if self.fail_set_range {
            return false;
        }
        self.selection = range;
        if self.drop_target_after_select {
            self.original_target = false;
        }
        if let Some(mutated) = self.mutate_after_select.take() {
            self.text = mutated;
        }
        true
    }

    fn set_selected_text(&mut self, replacement: &str) -> bool {
        self.set_text_calls.push(replacement.to_string());
        if self.fail_set_text {
            return false;
        }
        let Ok(start) = usize::try_from(self.selection.location) else {
            return false;
        };
        let Ok(len) = usize::try_from(self.selection.length) else {
            return false;
        };
        let Some((before, rest)) = split_utf16_boundary(&self.text, start) else {
            return false;
        };
        let Some((_, after)) = split_utf16_boundary(&rest, len) else {
            return false;
        };
        self.text = format!("{before}{replacement}{after}");
        self.selection = CFRange {
            location: (start + replacement.encode_utf16().count()) as isize,
            length: 0,
        };
        true
    }
}

#[test]
fn split_utf16_boundary_handles_cjk_emoji_and_rejects_surrogate_midpoints() {
    assert_eq!(split_utf16_boundary("", 0), Some(("".into(), "".into())));
    assert_eq!(
        split_utf16_boundary("前缀🙂后缀", 4),
        Some(("前缀🙂".into(), "后缀".into()))
    );
    assert_eq!(split_utf16_boundary("前缀🙂后缀", 3), None);
    assert_eq!(split_utf16_boundary("前缀🙂后缀", 7), None);
}

#[test]
fn conditional_rollback_precisely_removes_only_emitted_prefix_with_surrogates_and_duplicates() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("重复🙂", "重复🚀\n段", "重复");
    let outcome = execute_conditional_rollback(&mut ax, &baseline, "重复🚀\n段");
    assert_eq!(outcome, RollbackOutcome::RolledBack);
    assert_eq!(ax.text, "重复🙂重复");
    assert_eq!(
        ax.selection,
        CFRange {
            location: 4,
            length: 0,
        }
    );
    assert_eq!(ax.set_text_calls, vec![""]);
}

#[test]
fn conditional_rollback_skips_without_mutation_when_any_proof_fails() {
    // 1. Focus / target lost
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("前", "已发", "后");
    ax.original_target = false;
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "已发"),
        RollbackOutcome::Skipped(RollbackSkipReason::TargetUnavailable)
    );
    assert!(ax.set_range_calls.is_empty());
    assert!(ax.set_text_calls.is_empty());

    // 2. Not writable
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("前", "已发", "后");
    ax.writable = false;
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "已发"),
        RollbackOutcome::Skipped(RollbackSkipReason::NotWritable)
    );
    assert!(ax.set_text_calls.is_empty());

    // 3. Caret moved or user selected text
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("前", "已发", "后");
    ax.selection = CFRange {
        location: 1,
        length: 0,
    };
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "已发"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionChanged)
    );
    assert!(ax.set_text_calls.is_empty());

    // 4. Before-context changed with identical length
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("abc", "123", "def");
    ax.text = "xyz123def".to_string();
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "123"),
        RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified)
    );
    assert_eq!(ax.text, "xyz123def");
    assert!(ax.set_text_calls.is_empty());

    // 5. After-context changed with identical length
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("abc", "123", "def");
    ax.text = "abc123uvw".to_string();
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "123"),
        RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified)
    );
    assert_eq!(ax.text, "abc123uvw");
    assert!(ax.set_text_calls.is_empty());

    // 6. Editor transformed emitted prefix (e.g. smart quote or soft break)
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("a", "b\nc", "d");
    ax.text = "ab\u{2028}cd".to_string();
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "b\nc"),
        RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified)
    );
    assert_eq!(ax.text, "ab\u{2028}cd");
    assert!(ax.set_text_calls.is_empty());

    // 7. User typed an extra char
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("a", "bc", "d");
    ax.text = "abcxd".to_string();
    ax.selection = CFRange {
        location: 4,
        length: 0,
    };
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "bc"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionChanged)
    );
    assert_eq!(ax.text, "abcxd");
    assert!(ax.set_text_calls.is_empty());
}

#[test]
fn conditional_rollback_aborts_before_mutation_if_target_or_text_changes_after_select() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "mid", "post");
    ax.fail_set_range = true;
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "mid"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed)
    );
    assert!(ax.set_text_calls.is_empty());
    assert_eq!(ax.text, "premidpost");

    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "mid", "post");
    ax.drop_target_after_select = true;
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "mid"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed)
    );
    assert!(ax.set_text_calls.is_empty());
    assert_eq!(ax.text, "premidpost");

    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "mid", "post");
    ax.mutate_after_select = Some("preUSERpost".to_string());
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "mid"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed)
    );
    assert!(ax.set_text_calls.is_empty());
    assert_eq!(ax.text, "preUSERpost");

    // If AXSelectedText disagrees with expected emitted text, restore caret and do not mutate.
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "mid", "post");
    ax.selected_text_override = Some(Some("other".to_string()));
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "mid"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed)
    );
    assert!(ax.set_text_calls.is_empty());
    assert_eq!(
        ax.selection,
        CFRange {
            location: 6,
            length: 0,
        }
    );
}

#[test]
fn failed_ax_selected_text_write_restores_caret_and_returns_unconfirmed() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "mid", "post");
    ax.fail_set_text = true;
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "mid"),
        RollbackOutcome::Unconfirmed
    );
    assert_eq!(ax.text, "premidpost");
    assert_eq!(
        ax.selection,
        CFRange {
            location: 6,
            length: 0,
        }
    );
}

#[test]
fn empty_emitted_prefix_is_a_noop_rollback() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("pre", "", "post");
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, ""),
        RollbackOutcome::NothingToRollback
    );
    assert!(ax.set_range_calls.is_empty());
    assert!(ax.set_text_calls.is_empty());
}

#[test]
fn rollback_preserves_prior_segments_and_uses_bounded_windows_in_large_files() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("第一句完成。", "第二句半截", "");
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "第二句半截"),
        RollbackOutcome::RolledBack
    );
    assert_eq!(ax.text, "第一句完成。");
    assert_eq!(
        ax.selection,
        CFRange {
            location: "第一句完成。".encode_utf16().count() as isize,
            length: 0,
        }
    );

    let before = "🙂x".repeat(FULL_TEXT_MAX_UTF16);
    let after = "文🙂".repeat(FULL_TEXT_MAX_UTF16);
    let (mut ax, _) = FakeRollbackAx::after_streaming(&before, "🌍x", &after);
    let total = before.encode_utf16().count() + after.encode_utf16().count();
    let original = format!("{before}{after}")
        .encode_utf16()
        .collect::<Vec<_>>();
    let baseline =
        StreamingBaseline::capture(before.encode_utf16().count(), total, |start, len| {
            assert!(len <= STREAM_CONTEXT * 2);
            String::from_utf16(&original[start..start + len]).ok()
        })
        .unwrap();
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "🌍x"),
        RollbackOutcome::RolledBack
    );
    assert_eq!(ax.text, format!("{before}{after}"));
}

#[test]
fn event_echo_is_bounded_but_commit_requires_every_posted_character() {
    let emitted = "代码🦀".repeat(2000);
    let (mut editor, baseline) = FakeRollbackAx::after_streaming("left", &emitted, "right");
    let mut progress = KeyboardDeliveryProgress::new(Some(baseline.anchor_utf16));
    progress.record_posted(&emitted, MacosNewlineMode::ShiftReturn);
    assert_eq!(progress.echo(&baseline, &editor, false), Some(Echo::Exact));
    editor.text = editor.text.replacen("代码", "原文", 1);
    assert_eq!(progress.echo(&baseline, &editor, false), Some(Echo::Exact));
    assert_eq!(progress.echo(&baseline, &editor, true), None);
    editor.text = editor.text.replace("🦀right", "🙂right");
    assert_eq!(progress.echo(&baseline, &editor, false), None);
    assert!(StreamingBaseline::capture(0, 0, |_, _| None).is_none());
}

#[test]
fn shift_return_tracks_the_actual_editor_line_separator_for_rollback() {
    let (mut editor, baseline) = FakeRollbackAx::after_streaming("a", "代码\u{2028}", "b");
    let mut progress = KeyboardDeliveryProgress::new(Some(1));
    progress.record_posted("代码\n", MacosNewlineMode::ShiftReturn);
    let echo = progress.echo(&baseline, &editor, false).unwrap();
    assert_eq!(echo, Echo::LineSeparator);
    progress.accept_echo(echo);
    assert_eq!(progress.echo(&baseline, &editor, true), Some(Echo::Exact));
    assert_eq!(
        execute_conditional_rollback(&mut editor, &baseline, &progress.emitted),
        RollbackOutcome::RolledBack
    );
    assert_eq!(editor.text, "ab");
}

#[test]
fn missing_selection_readback_does_not_authorize_deletion() {
    let (mut ax, baseline) = FakeRollbackAx::after_streaming("prev", "new", "suffix");
    ax.selected_text_override = Some(None);
    assert_eq!(
        execute_conditional_rollback(&mut ax, &baseline, "new"),
        RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed)
    );
    assert!(ax.set_text_calls.is_empty());
    assert_eq!(ax.text, "prevnewsuffix");
}

fn wait_for_caret_delivery(
    start: usize,
    expected: usize,
    read: impl FnMut() -> Option<(usize, isize)>,
    elapsed: impl FnMut() -> Duration,
    pause: impl FnMut(),
) -> KeyboardDeliveryOutcome {
    wait_for_echo_delivery(start, expected, read, || true, elapsed, pause)
}

#[test]
fn caret_can_precede_text_but_cannot_confirm_missing_text() {
    for (delay, outcome) in [
        (100, KeyboardDeliveryOutcome::Delivered),
        (500, KeyboardDeliveryOutcome::Delivered),
        (1_200, KeyboardDeliveryOutcome::TimedOut),
    ] {
        let clock = Cell::new(Duration::ZERO);
        assert_eq!(
            wait_for_echo_delivery(
                0,
                2,
                || Some((2, 0)),
                || clock.get() >= Duration::from_millis(delay),
                || clock.get(),
                || clock.set(clock.get() + Duration::from_millis(10)),
            ),
            outcome
        );
        assert_eq!(clock.get(), Duration::from_millis(delay).min(DELIVERY_TOTAL_BUDGET));
    }
}

#[test]
fn pending_echo_stops_on_target_loss_selection_or_caret_regression() {
    for changed in [None, Some((2, 1)), Some((1, 0)), Some((3, 0))] {
        let mut samples = [Some((2, 0)), changed].into_iter();
        let mut checks = 0;
        assert_eq!(
            wait_for_echo_delivery(
                0,
                2,
                || samples.next().unwrap(),
                || {
                    checks += 1;
                    false
                },
                || Duration::ZERO,
                || {},
            ),
            KeyboardDeliveryOutcome::Unavailable
        );
        assert_eq!(checks, 1);
    }
}

#[test]
fn late_matching_text_cannot_extend_the_total_deadline() {
    let clock = Cell::new(Duration::ZERO);
    assert_eq!(
        wait_for_echo_delivery(
            0,
            2,
            || Some((2, 0)),
            || {
                clock.set(DELIVERY_TOTAL_BUDGET);
                true
            },
            || clock.get(),
            || panic!("deadline already elapsed"),
        ),
        KeyboardDeliveryOutcome::TimedOut
    );
}

#[test]
fn commit_waits_for_a_late_caret_and_normalized_echo_without_weakening_rollback() {
    let (editor, mut baseline) = FakeRollbackAx::after_streaming("头", "e\u{301}\r\n🙂", "尾");
    let clock = Cell::new(Duration::ZERO);
    let mut editor = editor;
    editor.selection.location = baseline.anchor_utf16 as isize;
    let delayed = DelayedCaret {
        editor: &editor,
        clock: &clock,
    };
    assert_eq!(
        wait_for_committed_text(
            &baseline,
            "é\n🙂",
            &delayed,
            || true,
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(20)),
        ),
        KeyboardDeliveryOutcome::Delivered
    );
    assert_eq!(clock.get(), Duration::from_millis(540));
    assert!(!baseline.matches(&delayed, "é\n🙂"));
    baseline.before_text = "错".into();
    clock.set(Duration::ZERO);
    assert_eq!(
        wait_for_committed_text(
            &baseline,
            "é\n🙂",
            &delayed,
            || true,
            || clock.get(),
            || clock.set(clock.get() + Duration::from_millis(20)),
        ),
        KeyboardDeliveryOutcome::TimedOut
    );
}

struct DelayedCaret<'a> {
    editor: &'a FakeRollbackAx,
    clock: &'a Cell<Duration>,
}

impl RollbackAxOps for DelayedCaret<'_> {
    fn verify_original_target(&self) -> bool {
        true
    }
    fn verify_writable(&self) -> bool {
        panic!("no writes allowed")
    }
    fn selected_range(&self) -> Option<CFRange> {
        match self.clock.get().as_millis() {
            0..200 => None,
            200..540 => self.editor.selected_range(),
            _ => Some(CFRange {
                location: 7,
                length: 0,
            }),
        }
    }
    fn number_of_characters(&self) -> Option<usize> {
        self.editor.number_of_characters()
    }
    fn text_window(&self, start: usize, length: usize) -> Option<String> {
        self.editor.text_window(start, length)
    }
    fn selected_text(&self) -> Option<String> {
        panic!("no selection changes")
    }
    fn set_selected_range(&mut self, _: CFRange) -> bool {
        panic!("no selection changes")
    }
    fn set_selected_text(&mut self, _: &str) -> bool {
        panic!("no writes allowed")
    }
}

#[test]
fn final_commit_stops_on_focus_loss_or_selection_change() {
    let (mut editor, baseline) = FakeRollbackAx::after_streaming("a", "word", "b");
    for focused in [false, true] {
        editor.selection.length = isize::from(focused);
        assert_eq!(
            wait_for_committed_text(
                &baseline,
                "word",
                &editor,
                || focused,
                || Duration::ZERO,
                || panic!("lost focus or selection must end observation"),
            ),
            KeyboardDeliveryOutcome::Unavailable
        );
    }
}
