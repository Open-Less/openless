//! Pure Windows dictation target, streaming position, input preemption, and
//! fallback-disposition policy helpers.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationTargetCheck {
    Valid,
    Cancelled,
    Unavailable,
    TargetChanged,
    PositionChanged,
    Unwritable,
}

impl DictationTargetCheck {
    pub const fn is_valid(self) -> bool {
        matches!(self, Self::Valid)
    }
}

/// Evaluates whether a captured dictation target is still safe to write to.
///
/// Cheap checks (cancellation, captured unwritability, foreground/focused window)
/// short-circuit before expensive UIA/COM queries (`control_matches`,
/// `position_matches`, `live_unwritable`). After UIA queries complete,
/// cancellation and window focus are re-verified to close the TOCTOU window.
pub fn verify_captured_target(
    cancelled: impl Fn() -> bool,
    captured_unwritable: bool,
    captured_window_present: bool,
    window_matches: impl Fn() -> bool,
    control_matches: impl FnOnce() -> bool,
    position_matches: impl FnOnce() -> bool,
    live_unwritable: impl FnOnce() -> bool,
) -> DictationTargetCheck {
    if cancelled() {
        return DictationTargetCheck::Cancelled;
    }
    if captured_unwritable {
        return DictationTargetCheck::Unwritable;
    }
    if !captured_window_present {
        return DictationTargetCheck::Unavailable;
    }
    if !window_matches() {
        return DictationTargetCheck::TargetChanged;
    }
    if !control_matches() {
        return DictationTargetCheck::TargetChanged;
    }
    if !position_matches() {
        return DictationTargetCheck::PositionChanged;
    }
    if live_unwritable() {
        return DictationTargetCheck::Unwritable;
    }
    if cancelled() {
        return DictationTargetCheck::Cancelled;
    }
    if !window_matches() {
        return DictationTargetCheck::TargetChanged;
    }
    DictationTargetCheck::Valid
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingNewlineAdvance {
    /// `VK_RETURN` or `Shift+Enter`: the host editor may insert `\n`, `\r\n`,
    /// or additional auto-indentation.
    EditorEnter,
    /// Explicit `\r\n` Unicode events: advances by 1 (`TextUnit_Character`) or
    /// 2 (UTF-16 `EM_GETSEL`).
    CrLf,
}

/// Tracks verifiable caret/selection progress for a Windows `SendInput`
/// streaming session without comparing subsequent chunks against the original
/// pre-stream caret offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamingPositionTracker {
    initial_position: Option<(u64, u64)>,
    last_verified_start: Option<u64>,
    upper_anchor: Option<u64>,
    max_advance_since_anchor: u64,
    has_expandable_keystroke: bool,
    dispatched_keystrokes: usize,
    emitted_chars: usize,
}

impl StreamingPositionTracker {
    pub fn new(initial_position: Option<(u64, u64)>) -> Self {
        let start = initial_position.map(|(start, _)| start);
        Self {
            initial_position,
            last_verified_start: start,
            upper_anchor: start,
            max_advance_since_anchor: 0,
            has_expandable_keystroke: false,
            dispatched_keystrokes: 0,
            emitted_chars: 0,
        }
    }

    pub const fn tracks_position(&self) -> bool {
        self.initial_position.is_some()
    }

    pub const fn has_dispatched(&self) -> bool {
        self.dispatched_keystrokes > 0
    }

    #[cfg(test)]
    pub const fn emitted_chars(&self) -> usize {
        self.emitted_chars
    }

    /// Verifies the live `(start, selection_length)` position before a write.
    ///
    /// - Before any keystroke is dispatched, requires an exact match with the
    ///   captured initial caret/selection (when captured).
    /// - After keystrokes have been dispatched, requires the position to remain
    ///   readable (when initially captured), collapsed (`sel_len == 0`),
    ///   monotonically non-decreasing from the last verified offset, and within
    ///   the maximum UTF-16/character advance of sent text (unless an editor-
    ///   expandable `Enter`/`Shift+Enter`/`Tab` keystroke has been sent).
    pub fn verify_and_advance(&mut self, observed: Option<(u64, u64)>) -> bool {
        let Some(initial) = self.initial_position else {
            return true;
        };
        if self.dispatched_keystrokes == 0 {
            return observed == Some(initial);
        }
        let Some((pos, sel_len)) = observed else {
            return false;
        };
        if sel_len != 0 {
            return false;
        }
        let Some(min_start) = self.last_verified_start else {
            return false;
        };
        if pos < min_start {
            return false;
        }
        if !self.has_expandable_keystroke {
            let Some(anchor) = self.upper_anchor else {
                return false;
            };
            let Some(max_start) = anchor.checked_add(self.max_advance_since_anchor) else {
                return false;
            };
            if pos > max_start {
                return false;
            }
        }
        self.last_verified_start = Some(pos);
        true
    }

    /// Records text actually sent via Windows `SendInput`.
    pub fn record_sent(&mut self, text: &str, newline: StreamingNewlineAdvance) {
        for ch in text.chars() {
            self.emitted_chars = self.emitted_chars.saturating_add(1);
            match ch {
                '\r' => {}
                '\n' => {
                    self.dispatched_keystrokes = self.dispatched_keystrokes.saturating_add(1);
                    match newline {
                        StreamingNewlineAdvance::CrLf => {
                            self.max_advance_since_anchor =
                                self.max_advance_since_anchor.saturating_add(2);
                        }
                        StreamingNewlineAdvance::EditorEnter => {
                            self.has_expandable_keystroke = true;
                            self.max_advance_since_anchor =
                                self.max_advance_since_anchor.saturating_add(2);
                        }
                    }
                }
                '\t' => {
                    self.dispatched_keystrokes = self.dispatched_keystrokes.saturating_add(1);
                    self.has_expandable_keystroke = true;
                    self.max_advance_since_anchor = self.max_advance_since_anchor.saturating_add(1);
                }
                other => {
                    self.dispatched_keystrokes = self.dispatched_keystrokes.saturating_add(1);
                    self.max_advance_since_anchor = self
                        .max_advance_since_anchor
                        .saturating_add(other.len_utf16() as u64);
                }
            }
        }
    }
}

/// Checks whether the observed input activity epoch still matches the baseline
/// captured when the write began.
pub fn input_epoch_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected == current
}

/// Post-insert auto-enter requires a live input monitor epoch (`Some`) that has
/// not advanced during the delay window.
pub fn post_insert_epoch_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected.is_some() && expected == current
}

/// Post-insert auto-enter rejects non-empty selections, backwards caret jumps,
/// or loss of position readability when the target exposed an initial position.
pub fn post_insert_return_position_allows(
    initial_position: Option<(u64, u64)>,
    observed: Option<(u64, u64)>,
) -> bool {
    match observed {
        None => initial_position.is_none(),
        Some((pos, sel_len)) => {
            sel_len == 0 && initial_position.is_none_or(|(start, _)| pos >= start)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackDisposition {
    ReturnCancelled,
    ReturnOutcomeUnknown,
    CopyTranscriptOnly,
    ReturnTargetUnavailable,
}

/// Classifies how whole-text delivery should settle when target verification
/// fails, guaranteeing no fallback after uncertain/partial output or
/// cancellation, and respecting strict TSF no-fallback configuration.
pub fn target_rejection_disposition(
    check: DictationTargetCheck,
    tsf_strict_no_fallback: bool,
    prior_output_or_unknown: bool,
) -> FallbackDisposition {
    if prior_output_or_unknown {
        return FallbackDisposition::ReturnOutcomeUnknown;
    }
    match check {
        DictationTargetCheck::Cancelled => FallbackDisposition::ReturnCancelled,
        DictationTargetCheck::Valid => FallbackDisposition::ReturnTargetUnavailable,
        DictationTargetCheck::Unavailable
        | DictationTargetCheck::TargetChanged
        | DictationTargetCheck::PositionChanged
        | DictationTargetCheck::Unwritable => {
            if tsf_strict_no_fallback {
                FallbackDisposition::ReturnTargetUnavailable
            } else {
                FallbackDisposition::CopyTranscriptOnly
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn verify_captured_target_short_circuits_before_uia_on_cancel_unwritable_or_window_switch() {
        let uia_calls = Cell::new(0usize);
        let bump = || {
            uia_calls.set(uia_calls.get() + 1);
            true
        };

        assert_eq!(
            verify_captured_target(|| true, false, true, || true, bump, bump, || false),
            DictationTargetCheck::Cancelled
        );
        assert_eq!(
            verify_captured_target(|| false, true, true, || true, bump, bump, || false),
            DictationTargetCheck::Unwritable
        );
        assert_eq!(
            verify_captured_target(|| false, false, false, || true, bump, bump, || false),
            DictationTargetCheck::Unavailable
        );
        assert_eq!(
            verify_captured_target(|| false, false, true, || false, bump, bump, || false),
            DictationTargetCheck::TargetChanged
        );
        assert_eq!(uia_calls.get(), 0);
    }

    #[test]
    fn verify_captured_target_rejects_control_position_live_unwritable_and_toctou_focus_race() {
        assert_eq!(
            verify_captured_target(
                || false,
                false,
                true,
                || true,
                || false,
                || panic!("position check must not run after control mismatch"),
                || panic!("unwritable check must not run after control mismatch"),
            ),
            DictationTargetCheck::TargetChanged
        );

        assert_eq!(
            verify_captured_target(
                || false,
                false,
                true,
                || true,
                || true,
                || false,
                || panic!("unwritable check must not run after position mismatch"),
            ),
            DictationTargetCheck::PositionChanged
        );

        assert_eq!(
            verify_captured_target(|| false, false, true, || true, || true, || true, || true),
            DictationTargetCheck::Unwritable
        );

        // Window matched before UIA, then focus switched while UIA was running.
        let window_checks = Cell::new(0usize);
        assert_eq!(
            verify_captured_target(
                || false,
                false,
                true,
                || {
                    let count = window_checks.get();
                    window_checks.set(count + 1);
                    count == 0
                },
                || true,
                || true,
                || false,
            ),
            DictationTargetCheck::TargetChanged
        );
        assert_eq!(window_checks.get(), 2);

        // Cancellation arrived during UIA check.
        let cancel_checks = Cell::new(0usize);
        assert_eq!(
            verify_captured_target(
                || {
                    let count = cancel_checks.get();
                    cancel_checks.set(count + 1);
                    count > 0
                },
                false,
                true,
                || true,
                || true,
                || true,
                || false,
            ),
            DictationTargetCheck::Cancelled
        );
        assert_eq!(cancel_checks.get(), 2);

        assert_eq!(
            verify_captured_target(|| false, false, true, || true, || true, || true, || false),
            DictationTargetCheck::Valid
        );
    }

    #[test]
    fn streaming_tracker_checks_exact_initial_range_then_verifiable_advanced_caret() {
        let mut tracker = StreamingPositionTracker::new(Some((10, 4)));
        assert!(tracker.tracks_position());
        assert!(!tracker.has_dispatched());

        // Before first keystroke: exact initial selection required.
        assert!(!tracker.verify_and_advance(Some((10, 0))));
        assert!(!tracker.verify_and_advance(Some((11, 4))));
        assert!(!tracker.verify_and_advance(None));
        assert!(tracker.verify_and_advance(Some((10, 4))));

        // Chunk 1 replaces selection (10..14) with "Hello " (6 BMP chars).
        tracker.record_sent("Hello ", StreamingNewlineAdvance::EditorEnter);
        assert!(tracker.has_dispatched());
        assert_eq!(tracker.emitted_chars(), 6);

        // Subsequent chunk must NOT compare against original (10, 4); accepts moved caret (16, 0).
        assert!(!tracker.verify_and_advance(Some((10, 4))));
        assert!(tracker.verify_and_advance(Some((16, 0))));

        // Chunk 2 sends surrogate-pair emoji + ASCII: "🙂!" (2 chars, 3 UTF-16 units).
        tracker.record_sent("🙂!", StreamingNewlineAdvance::EditorEnter);
        // Accepts both TextUnit_Character (+2 -> 18) and UTF-16 EM_GETSEL (+3 -> 19),
        // as well as async in-flight lag (17).
        let mut uia_tracker = tracker.clone();
        assert!(uia_tracker.verify_and_advance(Some((18, 0))));
        let mut utf16_tracker = tracker.clone();
        assert!(utf16_tracker.verify_and_advance(Some((19, 0))));
        let mut lag_tracker = tracker.clone();
        assert!(lag_tracker.verify_and_advance(Some((17, 0))));

        // Rejects backwards jump, jump past max sent, new selection, or lost readability.
        assert!(!tracker.verify_and_advance(Some((15, 0))));
        assert!(!tracker.verify_and_advance(Some((20, 0))));
        assert!(!tracker.verify_and_advance(Some((18, 2))));
        assert!(!tracker.verify_and_advance(None));
    }

    #[test]
    fn streaming_tracker_handles_skipped_cr_crlf_and_editor_auto_indent() {
        // Pure '\r' sends 0 OS keystrokes, so initial selection still applies.
        let mut cr_only = StreamingPositionTracker::new(Some((5, 2)));
        cr_only.record_sent("\r", StreamingNewlineAdvance::CrLf);
        assert!(!cr_only.has_dispatched());
        assert!(cr_only.verify_and_advance(Some((5, 2))));
        assert!(!cr_only.verify_and_advance(Some((5, 0))));

        // CrLf mode bounds newline advance to at most +2.
        let mut crlf = StreamingPositionTracker::new(Some((10, 0)));
        crlf.record_sent("a\r\nb", StreamingNewlineAdvance::CrLf);
        assert!(crlf.verify_and_advance(Some((14, 0))));
        assert!(!crlf.verify_and_advance(Some((15, 0))));

        // Editor Enter/Tab allows forward auto-indent while still blocking backwards jump,
        // non-empty selection, or unreadable position (e.g. single-line submit clearing field).
        let mut enter = StreamingPositionTracker::new(Some((10, 0)));
        enter.record_sent("fn() {\n", StreamingNewlineAdvance::EditorEnter);
        assert!(enter.verify_and_advance(Some((21, 0)))); // newline + 4 spaces indent
        assert!(!enter.verify_and_advance(Some((0, 0)))); // field cleared/submitted
        assert!(!enter.verify_and_advance(Some((20, 0)))); // jumped backwards
        assert!(!enter.verify_and_advance(Some((21, 1)))); // selection created
        assert!(!enter.verify_and_advance(None));
    }

    #[test]
    fn streaming_tracker_without_initial_position_stays_unpositioned() {
        let mut tracker = StreamingPositionTracker::new(None);
        assert!(!tracker.tracks_position());
        assert!(tracker.verify_and_advance(None));
        tracker.record_sent("hello", StreamingNewlineAdvance::EditorEnter);
        assert!(tracker.has_dispatched());
        assert!(tracker.verify_and_advance(None));
    }

    #[test]
    fn input_epoch_and_post_insert_return_guards_fail_closed() {
        assert!(input_epoch_matches(Some(7), Some(7)));
        assert!(!input_epoch_matches(Some(7), Some(8)));
        assert!(!input_epoch_matches(Some(7), None));
        assert!(input_epoch_matches(None, None));
        assert!(!input_epoch_matches(None, Some(1)));

        assert!(post_insert_epoch_matches(Some(7), Some(7)));
        assert!(!post_insert_epoch_matches(Some(7), Some(8)));
        assert!(!post_insert_epoch_matches(None, None));

        assert!(post_insert_return_position_allows(
            Some((10, 0)),
            Some((15, 0))
        ));
        assert!(post_insert_return_position_allows(
            Some((10, 4)),
            Some((12, 0))
        ));
        assert!(!post_insert_return_position_allows(
            Some((10, 0)),
            Some((9, 0))
        ));
        assert!(!post_insert_return_position_allows(
            Some((10, 0)),
            Some((15, 2))
        ));
        assert!(!post_insert_return_position_allows(Some((10, 0)), None));
        assert!(post_insert_return_position_allows(None, None));
        assert!(post_insert_return_position_allows(None, Some((5, 0))));
        assert!(!post_insert_return_position_allows(None, Some((5, 1))));
    }

    #[test]
    fn target_rejection_disposition_never_repeats_after_unknown_or_cancel_and_respects_tsf_policy()
    {
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::TargetChanged, false, true),
            FallbackDisposition::ReturnOutcomeUnknown
        );
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::Cancelled, false, false),
            FallbackDisposition::ReturnCancelled
        );
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::TargetChanged, true, false),
            FallbackDisposition::ReturnTargetUnavailable
        );
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::Unwritable, true, false),
            FallbackDisposition::ReturnTargetUnavailable
        );
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::PositionChanged, false, false),
            FallbackDisposition::CopyTranscriptOnly
        );
        assert_eq!(
            target_rejection_disposition(DictationTargetCheck::Unwritable, false, false),
            FallbackDisposition::CopyTranscriptOnly
        );
    }
}
