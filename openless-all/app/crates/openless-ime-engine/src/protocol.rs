//! Unified three-platform input protocol (implementation plan §3, §7.3).
//!
//! Text-bearing types do not reveal raw text in their `Debug` output; the
//! host logging layer must never dump keyboard input.
//!
//! All offsets in [`InputRange`] are Unicode scalar offsets (the same
//! convention used by `openless-core`), not bytes or UTF-16 units.

use std::fmt;

/// Identifies one backend input session generation.
///
/// Every key event, candidate batch, prediction request, cloud result and
/// voice result carries a [`SessionId`]. If any field differs from the
/// active session, the result is stale and must be discarded (see
/// [`crate::session::SessionTracker`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId {
    /// Changes whenever the editor connection / input box changes.
    pub editor_epoch: u64,
    /// Changes whenever a new composition begins or ends.
    pub composition_id: u64,
    /// Advances on every input-mutating or context-changing event.
    pub input_revision: u64,
    /// Platform keyboard layout generation used for touch hit-testing.
    pub layout_generation: u64,
    /// Lexicon / model resource generation.
    pub resource_generation: u64,
}

impl SessionId {
    /// All-zero starting session (no editor bound yet).
    pub const INITIAL: Self = Self {
        editor_epoch: 0,
        composition_id: 0,
        input_revision: 0,
        layout_generation: 0,
        resource_generation: 0,
    };

    /// Builds a session id from explicit generations.
    pub const fn new(
        editor_epoch: u64,
        composition_id: u64,
        input_revision: u64,
        layout_generation: u64,
        resource_generation: u64,
    ) -> Self {
        Self {
            editor_epoch,
            composition_id,
            input_revision,
            layout_generation,
            resource_generation,
        }
    }
}

impl Default for SessionId {
    fn default() -> Self {
        Self::INITIAL
    }
}

/// Keyboard key identity normalized across platforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A printable character key (Latin letter, pinyin letter, digit, punctuation).
    Char(char),
    Space,
    Backspace,
    ForwardDelete,
    Enter,
    Tab,
    Escape,
    Shift,
    CapsLock,
    Control,
    Alt,
    Meta,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
}

impl KeyCode {
    /// `true` for modifier keys that do not change composition text or context.
    pub const fn is_modifier(self) -> bool {
        matches!(
            self,
            Self::Shift | Self::CapsLock | Self::Control | Self::Alt | Self::Meta
        )
    }

    /// `true` for keys that insert or delete text.
    pub const fn edits_text(self) -> bool {
        matches!(self, Self::Char(_) | Self::Space | Self::Backspace)
    }
}

/// Text-deletion granularity for [`InputEvent::Delete`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeleteGranularity {
    Character,
    Syllable,
    Word,
    /// Delete the whole active composition and reset it.
    All,
}

/// Touch sample captured on key-down (implementation plan §7.3).
///
/// Layout and hit-box geometry are locked on key-down so that the hit
/// decision cannot change before key-up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchSample {
    pub x: f32,
    pub y: f32,
    pub key_width: f32,
    pub key_height: f32,
    pub raw_key: u8,
    pub layout_id: u64,
    pub timestamp_ms: u64,
    pub quality: f32,
}

/// Range over the active audio sample stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AudioRange {
    /// Inclusive start sample offset.
    pub start: u64,
    /// Exclusive end sample offset.
    pub end: u64,
}

impl AudioRange {
    /// Number of audio samples covered (saturating on inverted ranges).
    pub const fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// `true` when the range covers no samples.
    pub const fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// Editor field classification used by the safety policy (plan §7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldKind {
    Normal,
    Password,
    Url,
    Email,
    Code,
    Unknown,
}

impl FieldKind {
    /// `true` when auto-correction / rewriting must be disabled.
    pub const fn is_protected(self) -> bool {
        !matches!(self, Self::Normal)
    }
}

/// Snapshot of the host editor around the cursor.
#[derive(Clone, PartialEq)]
pub struct EditorSnapshot {
    /// Session generation at which the snapshot was captured.
    pub session: SessionId,
    /// Text before the cursor (or before the selection start).
    pub text_before_cursor: String,
    /// Text after the cursor (or after the selection end).
    pub text_after_cursor: String,
    /// Selection start in Unicode scalar offsets; equals end when collapsed.
    pub selection_start: i32,
    /// Selection end in Unicode scalar offsets.
    pub selection_end: i32,
    /// Safety classification of the focused editor field.
    pub field_kind: FieldKind,
}

impl fmt::Debug for EditorSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorSnapshot")
            .field("session", &self.session)
            .field("before_len", &self.text_before_cursor.chars().count())
            .field("after_len", &self.text_after_cursor.chars().count())
            .field("selection_start", &self.selection_start)
            .field("selection_end", &self.selection_end)
            .field("field_kind", &self.field_kind)
            .finish()
    }
}

/// Input event sent from the platform adapter into the shared backend.
#[derive(Clone, PartialEq)]
pub enum InputEvent {
    KeyDown {
        key: KeyCode,
        touch: Option<TouchSample>,
    },
    KeyUp {
        key: KeyCode,
    },
    Delete {
        granularity: DeleteGranularity,
    },
    MoveCursor {
        position: i32,
    },
    SelectionChanged {
        start: i32,
        end: i32,
    },
    CommitCandidate {
        candidate_id: CandidateId,
    },
    CommitRaw,
    VoiceDraft {
        draft_id: u64,
        text: String,
        audio_range: AudioRange,
    },
    EditorSnapshot(EditorSnapshot),
    Reset,
}

impl fmt::Debug for InputEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyDown { key, touch } => f
                .debug_struct("KeyDown")
                .field("key", key)
                .field("touch", touch)
                .finish(),
            Self::KeyUp { key } => f.debug_struct("KeyUp").field("key", key).finish(),
            Self::Delete { granularity } => f
                .debug_struct("Delete")
                .field("granularity", granularity)
                .finish(),
            Self::MoveCursor { position } => f
                .debug_struct("MoveCursor")
                .field("position", position)
                .finish(),
            Self::SelectionChanged { start, end } => f
                .debug_struct("SelectionChanged")
                .field("start", start)
                .field("end", end)
                .finish(),
            Self::CommitCandidate { candidate_id } => f
                .debug_struct("CommitCandidate")
                .field("candidate_id", candidate_id)
                .finish(),
            Self::CommitRaw => f.write_str("CommitRaw"),
            Self::VoiceDraft {
                draft_id,
                text,
                audio_range,
            } => f
                .debug_struct("VoiceDraft")
                .field("draft_id", draft_id)
                .field("text_len", &text.chars().count())
                .field("audio_range", audio_range)
                .finish(),
            Self::EditorSnapshot(snapshot) => {
                f.debug_tuple("EditorSnapshot").field(snapshot).finish()
            }
            Self::Reset => f.write_str("Reset"),
        }
    }
}

/// Stable identifier of a candidate within a candidate batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CandidateId(pub u64);

/// Which recall stage produced a candidate (plan §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CandidateSource {
    /// Original pinyin path; always kept as a selectable candidate.
    RawPinyin,
    /// Pinyin word graph (full pinyin, initials, syllable segmentation, long phrases).
    PinyinWordGraph,
    UserLexicon,
    HistoryPhrase,
    ContextAssociation,
    PinyinCorrection,
    TouchCorrection,
    MixedScript,
    NumericSymbol,
    /// Optional cloud candidates; cancellable and never blocking typing.
    Cloud,
}

/// Range of consumed input positions (Unicode scalar offsets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputRange {
    pub start: u32,
    pub end: u32,
}

impl InputRange {
    /// Creates a range from `start..end`.
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    /// Number of consumed positions (saturating on inverted ranges).
    pub const fn len(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// `true` when the range consumes no input.
    pub const fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// `true` when `offset` falls inside `[start, end)`.
    pub const fn contains(&self, offset: u32) -> bool {
        offset >= self.start && offset < self.end
    }

    /// `true` when two ranges share at least one position.
    pub const fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// One syllable inside a [`SyllablePath`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyllableSpan {
    /// Normalized pinyin reading of this syllable (for example `"zhong"`).
    pub reading: String,
    /// Input positions this syllable was segmented from.
    pub range: InputRange,
}

/// Syllable segmentation attached to a candidate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SyllablePath {
    pub spans: Vec<SyllableSpan>,
}

impl SyllablePath {
    /// Builds a path from ordered syllable spans.
    pub fn new(spans: Vec<SyllableSpan>) -> Self {
        Self { spans }
    }

    /// Number of syllables in the path.
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    /// `true` when the path has no syllables.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Covers all spans: `start` = first span start, `end` = last span end.
    pub fn total_range(&self) -> Option<InputRange> {
        let first = self.spans.first()?;
        let last = self.spans.last()?;
        Some(InputRange::new(first.range.start, last.range.end))
    }
}

/// A recall candidate (implementation plan §3.3).
///
/// The same `text` with a different `consumed_input`, `source` or
/// `syllable_path` is a distinct candidate; use [`Candidate::same_identity`]
/// before deduplicating.
#[derive(Clone, PartialEq)]
pub struct Candidate {
    pub id: CandidateId,
    pub text: String,
    pub source: CandidateSource,
    pub consumed_input: InputRange,
    pub syllable_path: Option<SyllablePath>,
    pub raw_score: f32,
    pub edit_cost: f32,
    pub touch_cost: f32,
    pub protected: bool,
    pub model_generation: u64,
}

impl Candidate {
    /// Creates a neutral candidate with zero costs and scores.
    pub fn new(
        id: CandidateId,
        text: impl Into<String>,
        source: CandidateSource,
        consumed_input: InputRange,
    ) -> Self {
        Self {
            id,
            text: text.into(),
            source,
            consumed_input,
            syllable_path: None,
            raw_score: 0.0,
            edit_cost: 0.0,
            touch_cost: 0.0,
            protected: false,
            model_generation: 0,
        }
    }

    /// Dedup identity: same text, consumed range, source and segmentation.
    ///
    /// Candidates that differ in any of these fields must not be collapsed
    /// into one, even when their display text is identical.
    pub fn same_identity(&self, other: &Self) -> bool {
        self.text == other.text
            && self.source == other.source
            && self.consumed_input == other.consumed_input
            && self.syllable_path == other.syllable_path
    }
}

impl fmt::Debug for Candidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Candidate")
            .field("id", &self.id)
            .field("text_len", &self.text.chars().count())
            .field("source", &self.source)
            .field("consumed_input", &self.consumed_input)
            .field("syllable_path", &self.syllable_path)
            .field("raw_score", &self.raw_score)
            .field("edit_cost", &self.edit_cost)
            .field("touch_cost", &self.touch_cost)
            .field("protected", &self.protected)
            .field("model_generation", &self.model_generation)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_range_helpers() {
        let range = InputRange::new(2, 5);
        assert_eq!(range.len(), 3);
        assert!(!range.is_empty());
        assert!(range.contains(2));
        assert!(range.contains(4));
        assert!(!range.contains(5));
        assert!(range.overlaps(&InputRange::new(4, 9)));
        assert!(!range.overlaps(&InputRange::new(5, 9)));
        assert!(InputRange::new(3, 3).is_empty());
    }

    #[test]
    fn syllable_path_reports_total_range() {
        let path = SyllablePath::new(vec![
            SyllableSpan {
                reading: "zhong".into(),
                range: InputRange::new(0, 5),
            },
            SyllableSpan {
                reading: "wen".into(),
                range: InputRange::new(5, 8),
            },
        ]);
        assert_eq!(path.len(), 2);
        assert_eq!(path.total_range(), Some(InputRange::new(0, 8)));
        assert_eq!(SyllablePath::default().total_range(), None);
    }

    #[test]
    fn identical_text_with_different_provenance_is_not_same_candidate() {
        let base = Candidate::new(
            CandidateId(1),
            "zhongwen",
            CandidateSource::RawPinyin,
            InputRange::new(0, 8),
        );
        let same = Candidate::new(
            CandidateId(2),
            "zhongwen",
            CandidateSource::RawPinyin,
            InputRange::new(0, 8),
        );
        assert!(base.same_identity(&same));

        let different_source = Candidate::new(
            CandidateId(3),
            "zhongwen",
            CandidateSource::UserLexicon,
            InputRange::new(0, 8),
        );
        let different_range = Candidate::new(
            CandidateId(4),
            "zhongwen",
            CandidateSource::RawPinyin,
            InputRange::new(0, 7),
        );
        let mut different_path = same.clone();
        different_path.syllable_path = Some(SyllablePath::new(vec![SyllableSpan {
            reading: "zhong".into(),
            range: InputRange::new(0, 5),
        }]));

        assert!(!base.same_identity(&different_source));
        assert!(!base.same_identity(&different_range));
        assert!(!base.same_identity(&different_path));
    }

    #[test]
    fn debug_output_redacts_text() {
        let candidate = Candidate::new(
            CandidateId(1),
            "secret-candidate",
            CandidateSource::RawPinyin,
            InputRange::new(0, 4),
        );
        assert!(!format!("{candidate:?}").contains("secret-candidate"));

        let event = InputEvent::VoiceDraft {
            draft_id: 7,
            text: "secret dictation".into(),
            audio_range: AudioRange {
                start: 0,
                end: 1600,
            },
        };
        let debug = format!("{event:?}");
        assert!(debug.contains("text_len"));
        assert!(!debug.contains("secret"));

        let snapshot = EditorSnapshot {
            session: SessionId::INITIAL,
            text_before_cursor: "hidden".into(),
            text_after_cursor: String::new(),
            selection_start: 6,
            selection_end: 6,
            field_kind: FieldKind::Password,
        };
        assert!(!format!("{snapshot:?}").contains("hidden"));
    }

    #[test]
    fn modifier_and_editing_key_classification() {
        assert!(KeyCode::Shift.is_modifier());
        assert!(!KeyCode::Shift.edits_text());
        assert!(KeyCode::Char('a').edits_text());
        assert!(!KeyCode::Char('a').is_modifier());
        assert!(KeyCode::Backspace.edits_text());
    }
}
