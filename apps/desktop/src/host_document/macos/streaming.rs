//! Confirm and conditionally undo this session's native keystrokes.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct StreamingBaseline {
    anchor_utf16: usize,
    initial_total_utf16: usize,
    before_text: String,
    after_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RollbackOutcome {
    NothingToRollback,
    RolledBack,
    Skipped(RollbackSkipReason),
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RollbackSkipReason {
    NoBaseline,
    DeliveryNotSettled,
    TargetUnavailable,
    NotWritable,
    SelectionChanged,
    DocumentModified,
    SelectionSetFailed,
}

fn split_utf16_boundary(text: &str, utf16_offset: usize) -> Option<(String, String)> {
    let mut units = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if units == utf16_offset {
            return Some((text[..byte_idx].to_string(), text[byte_idx..].to_string()));
        }
        units = units.checked_add(ch.len_utf16())?;
        if units > utf16_offset {
            return None;
        }
    }
    if units == utf16_offset {
        Some((text.to_string(), String::new()))
    } else {
        None
    }
}

// The editor can contain millions of characters. Bind the transaction to
// the caret and a small window on each side, never to an unbounded AXValue.
const STREAM_CONTEXT: usize = 256;

impl StreamingBaseline {
    fn capture(
        anchor: usize,
        total: usize,
        mut read: impl FnMut(usize, usize) -> Option<String>,
    ) -> Option<Self> {
        if anchor > total || total > isize::MAX as usize {
            return None;
        }
        let before = anchor.min(STREAM_CONTEXT);
        let after = (total - anchor).min(STREAM_CONTEXT);
        // A UTF-16 boundary at either outer edge can split a surrogate pair.
        // Only adjust that outer edge. Never round a broken caret position.
        for (left, right) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if (left != 0 && before == anchor) || (right != 0 && after == total - anchor) {
                continue;
            }
            let prefix = before - left;
            let length = prefix + after - right;
            let Some(text) = read(anchor - prefix, length) else {
                continue;
            };
            if text.encode_utf16().count() != length {
                continue;
            }
            if let Some((before_text, after_text)) = split_utf16_boundary(&text, prefix) {
                return Some(Self {
                    anchor_utf16: anchor,
                    initial_total_utf16: total,
                    before_text,
                    after_text,
                });
            }
        }
        None
    }

    fn window_start(&self) -> usize {
        self.anchor_utf16 - self.before_text.encode_utf16().count()
    }

    fn matches(&self, ops: &impl RollbackAxOps, emitted: &str) -> bool {
        let Some(total) = self
            .initial_total_utf16
            .checked_add(emitted.encode_utf16().count())
        else {
            return false;
        };
        if ops.number_of_characters() != Some(total) {
            return false;
        }
        let expected = format!("{}{}{}", self.before_text, emitted, self.after_text);
        ops.text_window(self.window_start(), expected.encode_utf16().count())
            .as_deref()
            == Some(&expected)
    }
}

// Require actual range reads, including the empty document case. A target
// that only exposes AXValue cannot safely support arbitrary document sizes.
unsafe fn streaming_window(element: AxUiElementRef, start: usize, length: usize) -> Option<String> {
    if start.checked_add(length)? > isize::MAX as usize {
        return None;
    }
    let text = copy_string_for_range(element, start, length)?;
    (text.encode_utf16().count() == length).then_some(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Echo {
    Exact,
    LineSeparator,
}

impl KeyboardDeliveryProgress {
    /// Between key events, verify a bounded suffix around the new caret.
    /// On terminal commit and rollback, verify the entire inserted range.
    fn echo(
        &self,
        baseline: &StreamingBaseline,
        ops: &impl RollbackAxOps,
        complete: bool,
    ) -> Option<Echo> {
        let expected = self.expected?;
        let growth = expected.checked_sub(baseline.anchor_utf16)?;
        let total = baseline.initial_total_utf16.checked_add(growth)?;
        if ops.number_of_characters()? != total {
            return None;
        }
        let offset = if complete || growth <= STREAM_CONTEXT {
            0
        } else {
            self.emitted
                .char_indices()
                .rev()
                .nth(STREAM_CONTEXT / 2 - 1)?
                .0
        };
        let tail = self.emitted.get(offset..)?;
        let prefix = if offset == 0 {
            &baseline.before_text
        } else {
            ""
        };
        let left = prefix
            .encode_utf16()
            .count()
            .checked_add(tail.encode_utf16().count())?;
        let len = left.checked_add(baseline.after_text.encode_utf16().count())?;
        let text = ops.text_window(expected.checked_sub(left)?, len)?;
        let actual = text
            .strip_prefix(prefix)?
            .strip_suffix(&baseline.after_text)?;
        let echo = if actual == tail {
            Echo::Exact
        } else if self.soft_return
            && actual.ends_with('\u{2028}')
            && actual.strip_suffix('\u{2028}') == tail.strip_suffix('\n')
        {
            Echo::LineSeparator
        } else {
            return None;
        };
        let range = ops.selected_range()?;
        (usize::try_from(range.location).ok()? == expected && range.length == 0).then_some(echo)
    }

    fn accept_echo(&mut self, echo: Echo) {
        if echo == Echo::LineSeparator {
            self.emitted.pop();
            self.emitted.push('\u{2028}');
        }
        self.soft_return = false;
    }
}

trait RollbackAxOps {
    fn verify_original_target(&self) -> bool;
    fn verify_writable(&self) -> bool;
    fn selected_range(&self) -> Option<CFRange>;
    fn number_of_characters(&self) -> Option<usize>;
    fn text_window(&self, start: usize, length: usize) -> Option<String>;
    fn selected_text(&self) -> Option<String>;
    fn set_selected_range(&mut self, range: CFRange) -> bool;
    fn set_selected_text(&mut self, text: &str) -> bool;
}

fn execute_conditional_rollback<Ops: RollbackAxOps>(
    ops: &mut Ops,
    baseline: &StreamingBaseline,
    emitted: &str,
) -> RollbackOutcome {
    if emitted.is_empty() {
        return RollbackOutcome::NothingToRollback;
    }
    let emitted_utf16 = emitted.encode_utf16().count();
    let Some(expected_caret_utf16) = baseline.anchor_utf16.checked_add(emitted_utf16) else {
        return RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified);
    };
    let (Ok(anchor_loc), Ok(emitted_len), Ok(post_loc)) = (
        isize::try_from(baseline.anchor_utf16),
        isize::try_from(emitted_utf16),
        isize::try_from(expected_caret_utf16),
    ) else {
        return RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified);
    };
    let expected_post_range = CFRange {
        location: post_loc,
        length: 0,
    };
    let rollback_range = CFRange {
        location: anchor_loc,
        length: emitted_len,
    };
    let original_caret_range = CFRange {
        location: anchor_loc,
        length: 0,
    };
    if !ops.verify_original_target() {
        return RollbackOutcome::Skipped(RollbackSkipReason::TargetUnavailable);
    }
    if !ops.verify_writable() {
        return RollbackOutcome::Skipped(RollbackSkipReason::NotWritable);
    }
    if ops.selected_range() != Some(expected_post_range) {
        return RollbackOutcome::Skipped(RollbackSkipReason::SelectionChanged);
    }
    if !baseline.matches(ops, emitted) {
        return RollbackOutcome::Skipped(RollbackSkipReason::DocumentModified);
    }
    if !ops.verify_original_target() {
        return RollbackOutcome::Skipped(RollbackSkipReason::TargetUnavailable);
    }

    if !ops.set_selected_range(rollback_range) {
        return RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed);
    }

    let selection_verified = ops.verify_original_target()
        && ops.selected_range() == Some(rollback_range)
        && baseline.matches(ops, emitted)
        && ops
            .selected_text()
            .is_some_and(|selected| selected == emitted)
        && ops.verify_original_target()
        && ops.selected_range() == Some(rollback_range);
    if !selection_verified {
        if ops.verify_original_target()
            && ops.selected_range() == Some(rollback_range)
            && baseline.matches(ops, emitted)
        {
            let _ = ops.set_selected_range(expected_post_range);
        }
        return RollbackOutcome::Skipped(RollbackSkipReason::SelectionSetFailed);
    }

    if !ops.set_selected_text("") {
        if ops.verify_original_target()
            && ops.selected_range() == Some(rollback_range)
            && baseline.matches(ops, emitted)
        {
            let _ = ops.set_selected_range(expected_post_range);
        }
        return RollbackOutcome::Unconfirmed;
    }

    // Do not move the user's caret if a new edit raced the deletion.
    if ops.verify_original_target()
        && baseline.matches(ops, "")
        && ops.selected_range() == Some(original_caret_range)
    {
        RollbackOutcome::RolledBack
    } else {
        RollbackOutcome::Unconfirmed
    }
}

pub(crate) struct KeyboardDelivery {
    target: crate::selection::SelectionInsertionTarget,
    element: SendableElement,
    baseline: StreamingBaseline,
    progress: KeyboardDeliveryProgress,
}

impl KeyboardDelivery {
    pub(crate) fn capture_transactional(
        target: crate::selection::SelectionInsertionTarget,
    ) -> Option<Self> {
        if !crate::permissions::can_post_events()
            || crate::selection::selection_insertion_target_is_cancelled(&target)
            || !crate::selection::has_frozen_ax_binding(&target)
            || crate::selection::has_non_empty_captured_selection(&target)
            || crate::selection::is_terminal_target_metadata(
                crate::selection::bundle_id_for_target(&target).as_deref(),
                crate::selection::front_app_for_target(&target).as_deref(),
            )
        {
            return None;
        }
        let target_clone = target.clone();
        crate::selection::borrow_frozen_macos_target(&target, |lease| unsafe {
            let (control_raw, window_raw) = lease.ax_objects();
            let native = FrozenSelectionNative { lease };
            native
                .guard_with_cancel_policy(&control_raw, &window_raw, true)
                .map_err(|_| "guard".to_string())?;
            let element = control_raw.cast::<OpaqueAxRef>();
            if !is_ax_attr_settable(element, b"AXSelectedTextRange\0")
                || !is_ax_attr_settable(element, b"AXSelectedText\0")
            {
                return Err("notWritable".to_string());
            }
            let range = copy_selected_range(element).ok_or_else(|| "noRange".to_string())?;
            if range.location < 0
                || range.length != 0
                || copy_string_attr(element, b"AXSelectedText\0").as_deref() != Some("")
            {
                return Err("unreadableCaretSelection".to_string());
            }
            let anchor_utf16 = range.location as usize;
            let total = copy_index_attr(element, b"AXNumberOfCharacters\0")
                .ok_or_else(|| "noLength".to_string())?;
            if lease.range() != Some((anchor_utf16 as u64, 0)) {
                return Err("caretMoved".to_string());
            }
            let baseline = StreamingBaseline::capture(anchor_utf16, total, |start, length| {
                streaming_window(element, start, length)
            })
            .ok_or_else(|| "invalidCaretContext".to_string())?;
            native
                .guard_with_cancel_policy(&control_raw, &window_raw, true)
                .map_err(|_| "guardChanged".to_string())?;
            if copy_selected_range(element) != Some(range)
                || copy_index_attr(element, b"AXNumberOfCharacters\0") != Some(total)
            {
                return Err("changedDuringCapture".to_string());
            }
            Ok(Self {
                target: target_clone,
                element: SendableElement::retained(element),
                baseline,
                progress: KeyboardDeliveryProgress::new(Some(anchor_utf16)),
            })
        })
        .ok()
    }

    fn verify_original_target(&self, require_not_cancelled: bool) -> bool {
        crate::selection::borrow_frozen_macos_target(&self.target, |lease| {
            let (control, window) = unsafe { lease.ax_objects() };
            FrozenSelectionNative { lease }
                .guard_with_cancel_policy(&control, &window, require_not_cancelled)
                .map_err(|_| "targetChanged".to_string())
        })
        .is_ok()
    }

    fn owns_keyboard_focus(&self) -> bool {
        crate::selection::borrow_frozen_macos_target(&self.target, |lease| {
            Ok(lease.owns_keyboard_focus())
        })
        .unwrap_or(false)
    }

    fn wait_for_receipt(&mut self, complete: bool, rollback: bool) -> KeyboardDeliveryOutcome {
        let started = Instant::now();
        let ops = LiveRollbackAxOps { delivery: self };
        let mut echo = None;
        let outcome = match self.progress.expected() {
            DeliveryExpectation::NothingPosted => {
                echo = self.progress.echo(&self.baseline, &ops, complete);
                if echo.is_none() {
                    return KeyboardDeliveryOutcome::Unavailable;
                }
                KeyboardDeliveryOutcome::Delivered
            }
            DeliveryExpectation::Unavailable => KeyboardDeliveryOutcome::Unavailable,
            DeliveryExpectation::Caret { start, expected } => wait_for_echo_delivery(
                start,
                expected,
                || {
                    if crate::insertion::unicode_keystroke::is_secure_input_enabled()
                        || (!rollback && !self.owns_keyboard_focus())
                        || (rollback && !self.verify_original_target(false))
                    {
                        return None;
                    }
                    let range = ops.selected_range()?;
                    Some((caret_offset_from_location(range.location)?, range.length))
                },
                || {
                    echo = self.progress.echo(&self.baseline, &ops, complete);
                    echo.is_some()
                },
                || started.elapsed(),
                || std::thread::sleep(Duration::from_millis(10)),
            ),
        };
        if outcome == KeyboardDeliveryOutcome::Delivered {
            if !rollback && !self.owns_keyboard_focus() {
                return KeyboardDeliveryOutcome::Unavailable;
            }
            if let Some(echo) = echo {
                self.progress.accept_echo(echo);
            }
        }
        outcome
    }

    pub(crate) fn is_ready_for_write(&mut self) -> bool {
        self.wait_for_receipt(false, false) == KeyboardDeliveryOutcome::Delivered
    }

    pub(crate) fn record_posted(
        &mut self,
        posted_text: &str,
        newline_mode: crate::types::MacosNewlineMode,
    ) {
        self.progress.record_posted(posted_text, newline_mode);
    }

    pub(crate) fn emitted_chars(&self) -> usize {
        self.progress.emitted.chars().count()
    }

    pub(crate) fn finish(self) -> KeyboardDeliveryOutcome {
        if !self.progress.posted {
            return KeyboardDeliveryOutcome::Delivered;
        }
        if !matches!(self.progress.expected(), DeliveryExpectation::Caret { .. }) {
            return KeyboardDeliveryOutcome::Unavailable;
        }
        let started = Instant::now();
        let ops = LiveRollbackAxOps { delivery: &self };
        crate::selection::with_ax_deadline(started + DELIVERY_TOTAL_BUDGET, || {
            wait_for_committed_text(
                &self.baseline,
                &self.progress.emitted,
                &ops,
                || self.verify_original_target(true),
                || started.elapsed(),
                || std::thread::sleep(Duration::from_millis(16)),
            )
        })
    }

    pub(crate) fn abort_and_rollback(mut self) -> RollbackOutcome {
        if !self.progress.posted || self.progress.emitted.is_empty() {
            return RollbackOutcome::NothingToRollback;
        }
        let started = Instant::now();
        let delivery_outcome = self.wait_for_receipt(true, true);
        if delivery_outcome != KeyboardDeliveryOutcome::Delivered {
            log::info!(
                "[insertion] skipping macOS streaming rollback: delivery_outcome={delivery_outcome:?} elapsed_ms={}",
                started.elapsed().as_millis()
            );
            return RollbackOutcome::Skipped(RollbackSkipReason::DeliveryNotSettled);
        }
        let mut ops = LiveRollbackAxOps { delivery: &self };
        let outcome =
            execute_conditional_rollback(&mut ops, &self.baseline, &self.progress.emitted);
        log::info!(
            "[insertion] macOS streaming rollback outcome={outcome:?} emitted_chars={} elapsed_ms={}",
            self.progress.emitted.chars().count(),
            started.elapsed().as_millis()
        );
        outcome
    }
}

struct LiveRollbackAxOps<'a> {
    delivery: &'a KeyboardDelivery,
}

impl RollbackAxOps for LiveRollbackAxOps<'_> {
    fn verify_original_target(&self) -> bool {
        self.delivery.verify_original_target(false)
    }

    fn verify_writable(&self) -> bool {
        let element = self.delivery.element.as_ref();
        unsafe {
            is_ax_attr_settable(element, b"AXSelectedTextRange\0")
                && is_ax_attr_settable(element, b"AXSelectedText\0")
        }
    }

    fn selected_range(&self) -> Option<CFRange> {
        unsafe { copy_selected_range(self.delivery.element.as_ref()) }
    }

    fn number_of_characters(&self) -> Option<usize> {
        unsafe { copy_index_attr(self.delivery.element.as_ref(), b"AXNumberOfCharacters\0") }
    }

    fn text_window(&self, start: usize, length: usize) -> Option<String> {
        unsafe { streaming_window(self.delivery.element.as_ref(), start, length) }
    }

    fn selected_text(&self) -> Option<String> {
        unsafe { copy_string_attr(self.delivery.element.as_ref(), b"AXSelectedText\0") }
    }

    fn set_selected_range(&mut self, range: CFRange) -> bool {
        unsafe {
            let Some(attribute) = cfstring_from_static(b"AXSelectedTextRange\0") else {
                return false;
            };
            let value = AXValueCreate(
                K_AX_VALUE_CF_RANGE_TYPE,
                &range as *const _ as *const c_void,
            );
            if value.is_null() {
                CFRelease(attribute);
                return false;
            }
            let ok = AXUIElementSetAttributeValue(self.delivery.element.as_ref(), attribute, value)
                == AX_ERROR_SUCCESS;
            CFRelease(attribute);
            CFRelease(value);
            ok
        }
    }

    fn set_selected_text(&mut self, text: &str) -> bool {
        unsafe {
            let value = core_foundation::string::CFString::new(text);
            let Some(attribute) = cfstring_from_static(b"AXSelectedText\0") else {
                return false;
            };
            let ok = AXUIElementSetAttributeValue(
                self.delivery.element.as_ref(),
                attribute,
                value.as_concrete_TypeRef().cast(),
            ) == AX_ERROR_SUCCESS;
            CFRelease(attribute);
            ok
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardDeliveryOutcome {
    Delivered,
    Unavailable,
    NoProgress,
    TimedOut,
}

const DELIVERY_NO_PROGRESS_BUDGET: Duration = Duration::from_millis(250);
const DELIVERY_TOTAL_BUDGET: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq, Eq)]
enum DeliveryExpectation {
    NothingPosted,
    Unavailable,
    Caret { start: usize, expected: usize },
}

#[derive(Debug)]
struct KeyboardDeliveryProgress {
    start: Option<usize>,
    expected: Option<usize>,
    posted: bool,
    soft_return: bool,
    emitted: String,
}

impl KeyboardDeliveryProgress {
    fn new(start: Option<usize>) -> Self {
        Self {
            start,
            expected: start,
            posted: false,
            soft_return: false,
            emitted: String::new(),
        }
    }

    fn record_posted(&mut self, text: &str, newline_mode: crate::types::MacosNewlineMode) {
        let mut units = 0usize;
        for ch in text.chars().filter(|ch| *ch != '\r') {
            self.posted = true;
            self.emitted.push(ch);
            self.soft_return =
                ch == '\n' && newline_mode == crate::types::MacosNewlineMode::ShiftReturn;
            units = units.saturating_add(ch.len_utf16());
            if ch == '\n' && newline_mode == crate::types::MacosNewlineMode::Return {
                self.expected = None;
            }
        }
        self.expected = self.expected.and_then(|offset| offset.checked_add(units));
    }

    fn expected(&self) -> DeliveryExpectation {
        if !self.posted {
            return DeliveryExpectation::NothingPosted;
        }
        match (self.start, self.expected) {
            (Some(start), Some(expected)) => DeliveryExpectation::Caret { start, expected },
            _ => DeliveryExpectation::Unavailable,
        }
    }
}

// A terminal receipt cannot authorize another edit. It may wait longer than
// inter-keystroke preflight and compare a canonically normalized span. The
// rollback path still requires the exact posted bytes and original offsets.
fn wait_for_committed_text(
    baseline: &StreamingBaseline,
    emitted: &str,
    ops: &impl RollbackAxOps,
    current: impl Fn() -> bool,
    elapsed: impl Fn() -> Duration,
    mut pause: impl FnMut(),
) -> KeyboardDeliveryOutcome {
    let mut furthest = baseline.anchor_utf16;
    let maximum = emitted.encode_utf16().count().saturating_mul(4);
    while elapsed() < DELIVERY_TOTAL_BUDGET {
        if !current() {
            return KeyboardDeliveryOutcome::Unavailable;
        }
        if let Some(range) = ops.selected_range() {
            let Some(caret) = caret_offset_from_location(range.location) else {
                return KeyboardDeliveryOutcome::Unavailable;
            };
            if range.length != 0 || caret < furthest || caret - baseline.anchor_utf16 > maximum {
                return KeyboardDeliveryOutcome::Unavailable;
            }
            furthest = caret;
            let growth = caret - baseline.anchor_utf16;
            let total = baseline.initial_total_utf16.checked_add(growth);
            if growth > 0 && total.is_some() && ops.number_of_characters() == total {
                let length =
                    caret - baseline.window_start() + baseline.after_text.encode_utf16().count();
                let matched = ops
                    .text_window(baseline.window_start(), length)
                    .is_some_and(|value| {
                        value.encode_utf16().count() == length
                            && value
                                .strip_prefix(&baseline.before_text)
                                .and_then(|rest| rest.strip_suffix(&baseline.after_text))
                                .is_some_and(|actual| {
                                    openless_core::host_document::same_inserted_text(
                                        emitted, actual,
                                    )
                                })
                    });
                if matched
                    && ops.selected_range() == Some(range)
                    && ops.number_of_characters() == total
                {
                    return if !current() {
                        KeyboardDeliveryOutcome::Unavailable
                    } else if elapsed() >= DELIVERY_TOTAL_BUDGET {
                        KeyboardDeliveryOutcome::TimedOut
                    } else {
                        KeyboardDeliveryOutcome::Delivered
                    };
                }
            }
        }
        pause();
    }
    KeyboardDeliveryOutcome::TimedOut
}

fn wait_for_echo_delivery(
    start: usize,
    expected: usize,
    mut read: impl FnMut() -> Option<(usize, isize)>,
    mut confirmed: impl FnMut() -> bool,
    mut elapsed: impl FnMut() -> Duration,
    mut pause: impl FnMut(),
) -> KeyboardDeliveryOutcome {
    let mut high_water = start;
    let mut last_progress = Duration::ZERO;
    loop {
        let now = elapsed();
        if now >= DELIVERY_TOTAL_BUDGET {
            return KeyboardDeliveryOutcome::TimedOut;
        }
        if high_water != expected && now.saturating_sub(last_progress) >= DELIVERY_NO_PROGRESS_BUDGET {
            return KeyboardDeliveryOutcome::NoProgress;
        }
        let Some((offset, selected_length)) = read() else {
            return KeyboardDeliveryOutcome::Unavailable;
        };
        let now = elapsed();
        if now >= DELIVERY_TOTAL_BUDGET {
            return KeyboardDeliveryOutcome::TimedOut;
        }
        if selected_length != 0 || offset < high_water || offset > expected {
            return KeyboardDeliveryOutcome::Unavailable;
        }
        // Once the caret arrives, give the editor the remainder of the total
        // budget for text echo. A stationary caret before the target still
        // times out early. Only read back; never post a second keystroke.
        if offset == expected {
            let matched = confirmed();
            if elapsed() >= DELIVERY_TOTAL_BUDGET {
                return KeyboardDeliveryOutcome::TimedOut;
            }
            if matched {
                return KeyboardDeliveryOutcome::Delivered;
            }
        }
        if offset > high_water {
            high_water = offset;
            last_progress = now;
        }
        if high_water != expected && now.saturating_sub(last_progress) >= DELIVERY_NO_PROGRESS_BUDGET {
            return KeyboardDeliveryOutcome::NoProgress;
        }
        pause();
    }
}

#[cfg(test)]
mod tests;
