//! segmentation
//! pinyin / syllable / mixed Chinese-English segmentation (plan §5, §6)
//!
//! This module holds the long-sentence segmentation state described in plan
//! §5.1: [`SegmentState`] tracks one segment (`start`, `end`, `reading`,
//! candidates and whether it is committed). [`IncrementalSegmenter`] appends
//! or edits input without recomputing the whole sentence: only the affected
//! suffix is rebuilt and the stable/committed prefix is protected, with at
//! most [`MAX_BACKTRACK_SEGMENTS`] segments reopened at the dirty boundary.
//!
//! Beam widths follow plan §4.2 (`beam_width_for_len`):
//!
//! | input length (chars) | beam |
//! |----------------------|-----:|
//! | 1–6                  | 32   |
//! | 7–16                 | 64   |
//! | 17–40                | 96   |
//! | > 40                 | sliding window (16–24 chars, carry state) |

use std::cmp::Ordering;

use crate::protocol::CandidateSource;

/// Beam width for short input (1–6 letters), plan §4.2.
pub const BEAM_SHORT: usize = 32;
/// Beam width for medium input (7–16 letters), plan §4.2.
pub const BEAM_MEDIUM: usize = 64;
/// Beam width for long input (17–40 letters), plan §4.2.
pub const BEAM_LONG: usize = 96;
/// Effective local beam inside a sliding window (> 40 letters).
///
/// The active window is 16–24 characters, which falls in the 17–40 band for
/// the 24-character window; the same width is used for every window step.
pub const SLIDING_WINDOW_BEAM: usize = BEAM_LONG;

/// Upper bound of the short-input band.
pub const SHORT_INPUT_MAX_CHARS: usize = 6;
/// Upper bound of the medium-input band.
pub const MEDIUM_INPUT_MAX_CHARS: usize = 16;
/// Upper bound of the long-input band; beyond this a sliding window is used.
pub const LONG_INPUT_MAX_CHARS: usize = 40;

/// Minimum sliding window width in characters (plan §4.2).
pub const SLIDING_WINDOW_MIN_CHARS: usize = 16;
/// Maximum sliding window width in characters (plan §4.2).
pub const SLIDING_WINDOW_MAX_CHARS: usize = 24;
/// Cross-window carry-over context kept before the active window.
pub const SLIDING_WINDOW_CARRY_CHARS: usize = 8;

/// Maximum number of segments stored per [`SegmentState`] (plan §5.1 uses
/// `SmallVec<[SegmentCandidate; 8]>`; this crate has zero external
/// dependencies, so a `Vec` capped at 8 is used instead).
pub const MAX_SEGMENT_CANDIDATES: usize = 8;

/// Maximum number of stable prefix segments that may be reopened at the dirty
/// boundary when new input changes the segmentation there (plan §5.1: only
/// limited backtracking is allowed; the rest of the stable prefix stays put).
pub const MAX_BACKTRACK_SEGMENTS: usize = 1;

/// Minimum top candidate score for an uncommitted segment to count as stable.
pub const STABLE_SCORE_THRESHOLD: f32 = 0.80;
/// Minimum score gap between the top two candidates for stability.
pub const STABLE_SCORE_MARGIN: f32 = 0.10;

/// Beam width for an input of `input_len` characters (plan §4.2).
///
/// Inputs of 1–6 characters use 32, 7–16 use 64 and 17–40 use 96. Inputs
/// longer than 40 characters are processed through a 16–24 character sliding
/// window; see [`sliding_window_for_len`]. The returned width for that band
/// is the effective local beam inside each window.
pub fn beam_width_for_len(input_len: usize) -> usize {
    match input_len {
        0..=SHORT_INPUT_MAX_CHARS => BEAM_SHORT,
        7..=MEDIUM_INPUT_MAX_CHARS => BEAM_MEDIUM,
        17..=LONG_INPUT_MAX_CHARS => BEAM_LONG,
        _ => SLIDING_WINDOW_BEAM,
    }
}

/// Active sliding window for input longer than [`LONG_INPUT_MAX_CHARS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlidingWindow {
    /// Start character offset of the active window (inclusive).
    pub start: u16,
    /// End character offset of the active window (exclusive).
    pub end: u16,
    /// Width of the active window in characters, always within 16–24.
    pub window_chars: u16,
    /// Number of characters immediately before `start` kept as cross-window
    /// carry-over state (at most [`SLIDING_WINDOW_CARRY_CHARS`]).
    pub carry_chars: u16,
}

/// Returns the sliding window plan for `total_len` characters.
///
/// `None` when the input fits in the non-windowed bands (<= 40 chars).
pub fn sliding_window_for_len(total_len: usize) -> Option<SlidingWindow> {
    if total_len <= LONG_INPUT_MAX_CHARS {
        return None;
    }
    let end = total_len.min(u16::MAX as usize) as u16;
    let window_chars = total_len.clamp(SLIDING_WINDOW_MIN_CHARS, SLIDING_WINDOW_MAX_CHARS) as u16;
    let start = end.saturating_sub(window_chars);
    let carry_chars = (SLIDING_WINDOW_CARRY_CHARS as u16).min(start);
    Some(SlidingWindow {
        start,
        end,
        window_chars,
        carry_chars,
    })
}

/// One candidate for a segment (plan §5.1 `SegmentCandidate`).
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentCandidate {
    /// Candidate display text.
    pub text: String,
    /// Pinyin/reading this candidate was produced from.
    pub reading: String,
    /// Segment-local recall score (higher is better).
    pub score: f32,
    /// Recall source that produced this candidate.
    pub source: CandidateSource,
}

impl SegmentCandidate {
    /// Builds a segment candidate.
    pub fn new(
        text: impl Into<String>,
        reading: impl Into<String>,
        score: f32,
        source: CandidateSource,
    ) -> Self {
        Self {
            text: text.into(),
            reading: reading.into(),
            score,
            source,
        }
    }
}

/// Segmentation state of one span of the composition (plan §5.1).
///
/// Offsets are Unicode scalar offsets into the composition reading. The
/// candidate list holds at most [`MAX_SEGMENT_CANDIDATES`] entries.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentState {
    /// Inclusive start offset of the segment.
    pub start: u16,
    /// Exclusive end offset of the segment.
    pub end: u16,
    /// Reading covered by `[start, end)`.
    pub reading: String,
    /// Bounded candidate list, kept sorted by descending score.
    pub candidates: Vec<SegmentCandidate>,
    /// `true` once this segment is locked (user/engine decided it is final).
    pub committed: bool,
}

impl SegmentState {
    /// Creates an uncommitted segment with no candidates.
    pub fn new(start: u16, end: u16, reading: impl Into<String>) -> Self {
        Self {
            start,
            end,
            reading: reading.into(),
            candidates: Vec::with_capacity(MAX_SEGMENT_CANDIDATES),
            committed: false,
        }
    }

    /// Length of the segment in characters.
    pub const fn len(&self) -> u16 {
        self.end.saturating_sub(self.start)
    }

    /// `true` when the segment covers no characters.
    pub const fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    fn compare_candidates(a: &SegmentCandidate, b: &SegmentCandidate) -> Ordering {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.text.cmp(&b.text))
    }

    /// Replaces the candidate list, sorting by score and capping its size.
    pub fn set_candidates(&mut self, mut candidates: Vec<SegmentCandidate>) {
        candidates.sort_by(Self::compare_candidates);
        candidates.truncate(MAX_SEGMENT_CANDIDATES);
        self.candidates = candidates;
    }

    /// Inserts one candidate keeping the list sorted and bounded.
    pub fn push_candidate(&mut self, candidate: SegmentCandidate) {
        self.candidates.push(candidate);
        self.candidates.sort_by(Self::compare_candidates);
        self.candidates.truncate(MAX_SEGMENT_CANDIDATES);
    }

    /// Best candidate by score, if any.
    pub fn best_candidate(&self) -> Option<&SegmentCandidate> {
        self.candidates.iter().max_by(|a, b| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| b.text.cmp(&a.text))
        })
    }

    /// Top two scores `(best, second)`; missing entries count as `0.0`.
    fn top_two_scores(&self) -> (f32, f32) {
        let mut best = f32::NEG_INFINITY;
        let mut second = f32::NEG_INFINITY;
        for candidate in &self.candidates {
            let score = candidate.score;
            if score > best {
                second = best;
                best = score;
            } else if score > second {
                second = score;
            }
        }
        if best == f32::NEG_INFINITY {
            return (0.0, 0.0);
        }
        let second = if second == f32::NEG_INFINITY {
            0.0
        } else {
            second
        };
        (best, second)
    }

    /// Score gap between the top candidate and the runner-up (clamped >= 0).
    ///
    /// This is the segment's boundary confidence: a large gap means the
    /// segmentation boundary is unlikely to be displaced by the suffix.
    pub fn boundary_confidence(&self) -> f32 {
        let (best, second) = self.top_two_scores();
        (best - second).max(0.0)
    }

    /// How stable this segment is, in `0.0..=1.0`.
    ///
    /// Committed segments are fully stable (`1.0`). Uncommitted segments use
    /// the top score scaled by how much it clears the stability margin.
    pub fn stability_score(&self) -> f32 {
        if self.committed {
            return 1.0;
        }
        let (best, _) = self.top_two_scores();
        if best <= 0.0 {
            return 0.0;
        }
        let margin_ratio = if STABLE_SCORE_MARGIN > 0.0 {
            (self.boundary_confidence() / STABLE_SCORE_MARGIN).clamp(0.0, 1.0)
        } else {
            1.0
        };
        (best.clamp(0.0, 1.0) * (0.5 + 0.5 * margin_ratio)).clamp(0.0, 1.0)
    }

    /// Uncertainty of the segment (`1.0 - stability_score`).
    pub fn uncertainty_score(&self) -> f32 {
        1.0 - self.stability_score()
    }

    /// `true` when the segment is committed or its candidates are decisive.
    pub fn is_stable(&self) -> bool {
        if self.committed {
            return true;
        }
        let (best, _) = self.top_two_scores();
        best >= STABLE_SCORE_THRESHOLD && self.boundary_confidence() >= STABLE_SCORE_MARGIN
    }

    /// Marks the segment as committed.
    pub fn commit(&mut self) {
        self.committed = true;
    }

    /// Reopens a committed segment for suffix recomputation.
    pub fn reopen(&mut self) {
        self.committed = false;
    }
}

/// Report returned by [`IncrementalSegmenter::update`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecomputePlan {
    /// End offset of the protected stable prefix (never recomputed).
    pub protected_prefix_end: u16,
    /// First recomputed character offset.
    pub recompute_from: u16,
    /// End of the recomputed suffix (new composition length).
    pub recompute_to: u16,
    /// Number of leading segments kept unchanged.
    pub protected_segments: usize,
    /// Number of old suffix segments discarded.
    pub replaced_segments: usize,
    /// Number of suffix segments rebuilt from `recompute_from`.
    pub rebuilt_segments: usize,
    /// Stable prefix segments reopened at the dirty boundary (<=
    /// [`MAX_BACKTRACK_SEGMENTS`]).
    pub backtracked_segments: usize,
    /// Sliding window active for inputs longer than 40 characters.
    pub sliding_window: Option<SlidingWindow>,
    /// Cross-window carry-over reading immediately before the active window.
    pub carry: String,
}

/// Incremental long-sentence segmenter with stable-prefix protection.
///
/// Call [`update`](Self::update) on every reading change. Only the suffix at
/// or after the first changed character is rebuilt; leading stable segments
/// are kept as-is. At most [`MAX_BACKTRACK_SEGMENTS`] trailing stable segments
/// are reopened when the new boundary list invalidates the old boundary at
/// the dirty edge.
#[derive(Clone, Debug, Default)]
pub struct IncrementalSegmenter {
    reading: String,
    segments: Vec<SegmentState>,
    stable_prefix_end: u16,
    carry: String,
}

impl IncrementalSegmenter {
    /// Creates an empty segmenter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current composition reading.
    pub fn reading(&self) -> &str {
        &self.reading
    }

    /// Current segment list.
    pub fn segments(&self) -> &[SegmentState] {
        &self.segments
    }

    /// End offset of the protected stable prefix.
    pub const fn stable_prefix_end(&self) -> u16 {
        self.stable_prefix_end
    }

    /// Cross-window carry-over reading for long inputs.
    pub fn carry(&self) -> &str {
        &self.carry
    }

    /// Current number of characters in the reading.
    pub fn char_len(&self) -> u16 {
        self.reading.chars().count().min(u16::MAX as usize) as u16
    }

    /// Mutable access to a segment (for tests / candidate updates).
    pub fn segment_mut(&mut self, index: usize) -> Option<&mut SegmentState> {
        self.segments.get_mut(index)
    }

    /// Marks one segment committed.
    pub fn commit_segment(&mut self, index: usize) -> bool {
        if index >= self.segments.len() {
            return false;
        }
        self.segments[index].commit();
        let prefix_end = self
            .segments
            .iter()
            .take_while(|segment| segment.committed)
            .last()
            .map(|segment| segment.end)
            .unwrap_or(0);
        self.stable_prefix_end = prefix_end;
        true
    }

    /// Commits all segments ending at or before `end` and returns how many
    /// were newly committed.
    pub fn commit_prefix(&mut self, end: u16) -> usize {
        let mut newly_committed = 0usize;
        for segment in &mut self.segments {
            if segment.end <= end && !segment.committed {
                segment.commit();
                newly_committed += 1;
            }
        }
        let prefix_end = self
            .segments
            .iter()
            .take_while(|segment| segment.committed)
            .last()
            .map(|segment| segment.end)
            .unwrap_or(0);
        self.stable_prefix_end = prefix_end;
        newly_committed
    }

    /// Resets the segmenter to the empty composition.
    pub fn reset(&mut self) {
        self.reading.clear();
        self.segments.clear();
        self.stable_prefix_end = 0;
        self.carry.clear();
    }

    /// Updates the composition reading and rebuilds only the dirty suffix.
    ///
    /// `boundaries` are character offsets in the new reading. They are
    /// normalized (clamped, sorted, deduplicated, and extended with `0` and
    /// the reading length). `build` is called once per rebuilt suffix segment
    /// with `(start, end, reading_slice)`. Segments in the protected stable
    /// prefix are never passed to `build`.
    pub fn update<F>(&mut self, reading: &str, boundaries: &[u16], mut build: F) -> RecomputePlan
    where
        F: FnMut(u16, u16, &str) -> Vec<SegmentCandidate>,
    {
        // Offsets are u16 in SegmentState; clamp pathological inputs.
        let reading: String = reading.chars().take(u16::MAX as usize).collect();
        let chars: Vec<char> = reading.chars().collect();
        let total_len = chars.len() as u16;

        let old_chars: Vec<char> = self.reading.chars().collect();
        let old_segment_count = self.segments.len();
        let common_prefix = old_chars
            .iter()
            .zip(chars.iter())
            .take_while(|(old, new)| old == new)
            .count()
            .min(old_chars.len())
            .min(chars.len());
        let first_change = common_prefix as u16;

        let points = normalize_boundaries(boundaries, total_len);

        // 1. Maximal leading run of stable segments entirely before the edit.
        let mut protected_count = 0usize;
        while protected_count < self.segments.len() {
            let segment = &self.segments[protected_count];
            if !segment.is_stable() || segment.end > first_change {
                break;
            }
            protected_count += 1;
        }

        // 2. Limited backtracking: if the new boundary list drops the boundary
        //    at the dirty edge, reopen at most MAX_BACKTRACK_SEGMENTS stable
        //    segments; any remaining prefix is force-protected so a suffix
        //    error can never drag the whole stable prefix down.
        let mut backtracked_segments = 0usize;
        while protected_count > 0 && backtracked_segments < MAX_BACKTRACK_SEGMENTS {
            let boundary = self.segments[protected_count - 1].end;
            if boundary >= total_len || points.binary_search(&boundary).is_ok() {
                break;
            }
            protected_count -= 1;
            backtracked_segments += 1;
        }

        let protected_prefix_end = if protected_count > 0 {
            self.segments[protected_count - 1].end
        } else {
            0
        };

        // 3. Rebuild the dirty suffix, clipping new boundaries to the protected
        //    prefix boundary so protected segments cannot be split.
        let mut dirty_points = vec![protected_prefix_end];
        for &point in &points {
            if point > protected_prefix_end && point < total_len {
                dirty_points.push(point);
            }
        }
        if total_len > protected_prefix_end {
            dirty_points.push(total_len);
        }
        dirty_points.sort_unstable();
        dirty_points.dedup();

        let mut rebuilt: Vec<SegmentState> = Vec::new();
        for window in dirty_points.windows(2) {
            let (start, end) = (window[0], window[1]);
            if end <= start {
                continue;
            }
            let segment_reading: String = chars[start as usize..end as usize].iter().collect();
            let candidates = build(start, end, &segment_reading);
            let mut segment = SegmentState::new(start, end, segment_reading);
            segment.set_candidates(candidates);
            rebuilt.push(segment);
        }
        let rebuilt_segments = rebuilt.len();

        // 4. Keep the protected prefix untouched and append rebuilt suffix.
        let mut next_segments: Vec<SegmentState> =
            Vec::with_capacity(protected_count + rebuilt.len());
        next_segments.extend(self.segments.drain(..protected_count));
        next_segments.extend(rebuilt);
        self.segments = next_segments;
        self.stable_prefix_end = protected_prefix_end;
        self.reading = reading;

        // 5. Sliding window and cross-window carry state for long inputs.
        let sliding_window = sliding_window_for_len(chars.len());
        let carry = match sliding_window {
            Some(window) => {
                let carry_start = window.start.saturating_sub(window.carry_chars);
                chars[carry_start as usize..window.start as usize]
                    .iter()
                    .collect()
            }
            None => String::new(),
        };
        self.carry = carry.clone();

        RecomputePlan {
            protected_prefix_end,
            recompute_from: protected_prefix_end,
            recompute_to: total_len,
            protected_segments: protected_count,
            replaced_segments: old_segment_count.saturating_sub(protected_count),
            rebuilt_segments,
            backtracked_segments,
            sliding_window,
            carry,
        }
    }
}

fn normalize_boundaries(boundaries: &[u16], total_len: u16) -> Vec<u16> {
    let mut points: Vec<u16> = boundaries
        .iter()
        .copied()
        .filter(|&boundary| boundary <= total_len)
        .collect();
    points.push(0);
    points.push(total_len);
    points.sort_unstable();
    points.dedup();
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(text: &str, score: f32) -> SegmentCandidate {
        SegmentCandidate::new(text, text, score, CandidateSource::PinyinWordGraph)
    }

    fn stable_build(_start: u16, _end: u16, reading: &str) -> Vec<SegmentCandidate> {
        vec![SegmentCandidate::new(
            format!("[{reading}]"),
            reading,
            0.95,
            CandidateSource::PinyinWordGraph,
        )]
    }

    #[test]
    fn beam_width_matches_plan_bands() {
        assert_eq!(beam_width_for_len(0), 32);
        assert_eq!(beam_width_for_len(1), 32);
        assert_eq!(beam_width_for_len(6), 32);
        assert_eq!(beam_width_for_len(7), 64);
        assert_eq!(beam_width_for_len(16), 64);
        assert_eq!(beam_width_for_len(17), 96);
        assert_eq!(beam_width_for_len(40), 96);
        // > 40 uses a sliding window; the local beam stays in the 17-40 band.
        assert_eq!(beam_width_for_len(41), SLIDING_WINDOW_BEAM);
        assert_eq!(beam_width_for_len(120), 96);
    }

    #[test]
    fn sliding_window_only_applies_beyond_40_chars() {
        assert_eq!(sliding_window_for_len(40), None);
        let window = sliding_window_for_len(41).expect("41 chars needs a window");
        assert_eq!(window.end, 41);
        assert!(
            (SLIDING_WINDOW_MIN_CHARS as u16..=SLIDING_WINDOW_MAX_CHARS as u16)
                .contains(&window.window_chars)
        );
        assert_eq!(window.window_chars, 24);
        assert_eq!(window.start, 17);
        assert_eq!(window.carry_chars, SLIDING_WINDOW_CARRY_CHARS as u16);

        let long = sliding_window_for_len(200).unwrap();
        assert_eq!(long.end, 200);
        assert_eq!(long.start, 176);
        assert_eq!(long.window_chars, 24);
    }

    #[test]
    fn segment_state_sorts_trims_and_scores() {
        let mut state = SegmentState::new(0, 5, "zhong");
        assert_eq!(state.len(), 5);
        assert!(!state.is_empty());
        assert!(!state.is_stable());
        assert_eq!(state.stability_score(), 0.0);
        assert_eq!(state.boundary_confidence(), 0.0);

        for index in 0..12 {
            state.push_candidate(candidate(&format!("c{index}"), index as f32 / 20.0));
        }
        assert_eq!(state.candidates.len(), MAX_SEGMENT_CANDIDATES);
        // Sorted descending after insert.
        for pair in state.candidates.windows(2) {
            assert!(pair[0].score >= pair[1].score);
        }
        // Top candidate is 11/20 = 0.55, still below stability threshold.
        assert_eq!(state.best_candidate().unwrap().text, "c11");
        assert!(!state.is_stable());

        state.set_candidates(vec![candidate("zhong", 0.92), candidate("zong", 0.70)]);
        assert!(state.is_stable());
        assert!((state.boundary_confidence() - 0.22).abs() < 1e-6);
        assert!(state.stability_score() > 0.9);
        assert!(state.stability_score() <= 1.0);
        assert!(state.uncertainty_score() < 0.1);

        state.commit();
        assert!(state.is_stable());
        assert_eq!(state.stability_score(), 1.0);
        state.reopen();
        assert!(!state.committed);
    }

    #[test]
    fn segment_state_requires_both_score_and_margin_for_stability() {
        let mut state = SegmentState::new(0, 2, "ni");
        state.set_candidates(vec![candidate("你", 0.95), candidate("泥", 0.90)]);
        // High score but margin below STABLE_SCORE_MARGIN.
        assert!(!state.is_stable());

        state.set_candidates(vec![candidate("你", 0.70)]);
        // Margin is large but score below STABLE_SCORE_THRESHOLD.
        assert!(!state.is_stable());

        state.set_candidates(vec![candidate("你", 0.90), candidate("泥", 0.60)]);
        assert!(state.is_stable());
    }

    #[test]
    fn append_recomputes_only_dirty_suffix_and_protects_prefix() {
        let mut segmenter = IncrementalSegmenter::new();
        let plan = segmenter.update("nihao", &[0, 2, 5], |start, end, reading| {
            assert!((start, end) == (0, 2) || (start, end) == (2, 5));
            assert!(!reading.is_empty());
            stable_build(start, end, reading)
        });
        assert_eq!(plan.rebuilt_segments, 2);
        assert_eq!(plan.protected_prefix_end, 0);
        assert_eq!(segmenter.segments().len(), 2);
        assert_eq!(segmenter.segments()[0].reading, "ni");
        assert_eq!(segmenter.segments()[1].reading, "hao");

        // Both segments are high confidence, so commit them explicitly too.
        assert_eq!(segmenter.commit_prefix(5), 2);
        assert_eq!(segmenter.stable_prefix_end(), 5);

        let mut built_ranges = Vec::new();
        let plan = segmenter.update("nihaoma", &[0, 2, 5, 7], |start, end, reading| {
            built_ranges.push((start, end, reading.to_string()));
            stable_build(start, end, reading)
        });
        // Only the new suffix segment was rebuilt; the stable prefix is intact.
        assert_eq!(built_ranges, vec![(5, 7, "ma".to_string())]);
        assert_eq!(plan.protected_prefix_end, 5);
        assert_eq!(plan.recompute_from, 5);
        assert_eq!(plan.recompute_to, 7);
        assert_eq!(plan.protected_segments, 2);
        assert_eq!(plan.replaced_segments, 0);
        assert_eq!(plan.rebuilt_segments, 1);
        assert_eq!(plan.backtracked_segments, 0);
        assert_eq!(segmenter.segments().len(), 3);
        assert!(segmenter.segments()[0].committed);
        assert!(segmenter.segments()[1].committed);
        assert!(!segmenter.segments()[2].committed);
        assert_eq!(segmenter.segments()[2].reading, "ma");
    }

    #[test]
    fn unstable_tail_is_reopened_but_stable_prefix_is_not() {
        let mut segmenter = IncrementalSegmenter::new();
        // First segment decisive, second segment ambiguous.
        segmenter.update("zhongg", &[0, 5, 6], |start, end, _reading| {
            if (start, end) == (0, 5) {
                vec![candidate("中", 0.95)]
            } else {
                vec![candidate("g", 0.51), candidate("h", 0.50)]
            }
        });
        assert_eq!(segmenter.segments().len(), 2);
        assert!(segmenter.segments()[0].is_stable());
        assert!(!segmenter.segments()[1].is_stable());

        // Extending the ambiguous tail must not touch the stable first segment.
        let mut built_ranges = Vec::new();
        let plan = segmenter.update("zhongguo", &[0, 5, 8], |start, end, reading| {
            built_ranges.push((start, end));
            stable_build(start, end, reading)
        });
        assert_eq!(plan.protected_segments, 1);
        assert_eq!(plan.protected_prefix_end, 5);
        assert_eq!(built_ranges, vec![(5, 8)]);
        assert_eq!(plan.replaced_segments, 1);
    }

    #[test]
    fn boundary_change_reopens_at_most_one_stable_segment() {
        let mut segmenter = IncrementalSegmenter::new();
        segmenter.update("nihao", &[0, 2, 5], stable_build);
        segmenter.commit_prefix(5);
        assert_eq!(segmenter.segments().len(), 2);

        // New input merges the last boundary (5) away; only the trailing
        // committed segment (2..5) may be reopened.
        let mut built_ranges = Vec::new();
        let plan = segmenter.update("nihaoma", &[0, 2, 7], |start, end, reading| {
            built_ranges.push((start, end, reading.to_string()));
            stable_build(start, end, reading)
        });
        assert_eq!(plan.backtracked_segments, 1);
        assert_eq!(plan.protected_prefix_end, 2);
        assert_eq!(built_ranges, vec![(2, 7, "haoma".to_string())]);
        assert!(segmenter.segments()[0].committed);
        assert_eq!(segmenter.segments()[0].reading, "ni");
        assert!(!segmenter.segments()[1].committed);
    }

    #[test]
    fn extensive_boundary_changes_never_backtrack_more_than_limit() {
        let mut segmenter = IncrementalSegmenter::new();
        segmenter.update("zhongwen", &[0, 5, 8], stable_build);
        segmenter.update("zhongwenca", &[0, 5, 8, 10], stable_build);
        segmenter.commit_prefix(10);
        assert_eq!(segmenter.segments().len(), 3);

        // Every old boundary disappears: at most one stable segment is
        // reopened, the rest of the prefix is force-protected.
        let plan = segmenter.update("zhongwencao", &[0, 11], |start, end, reading| {
            stable_build(start, end, reading)
        });
        assert_eq!(plan.backtracked_segments, MAX_BACKTRACK_SEGMENTS);
        assert_eq!(plan.protected_prefix_end, 8);
        assert_eq!(plan.recompute_from, 8);
        assert_eq!(plan.rebuilt_segments, 1);
        assert!(segmenter.segments()[0].committed);
        assert!(segmenter.segments()[1].committed);
        assert_eq!(segmenter.segments()[1].end, 8);
        assert_eq!(segmenter.segments()[2].reading, "cao");
    }

    #[test]
    fn middle_delete_rebuilds_only_affected_suffix() {
        let mut segmenter = IncrementalSegmenter::new();
        segmenter.update("zhongwen", &[0, 5, 8], stable_build);
        segmenter.commit_prefix(8);

        // Delete trailing part of the second segment and continue typing.
        let mut built_ranges = Vec::new();
        let plan = segmenter.update("zhongn", &[0, 5, 6], |start, end, reading| {
            built_ranges.push((start, end, reading.to_string()));
            stable_build(start, end, reading)
        });
        // "zhong" (0..5) is unchanged, only the changed suffix is rebuilt.
        assert_eq!(plan.protected_prefix_end, 5);
        assert_eq!(plan.protected_segments, 1);
        assert_eq!(built_ranges, vec![(5, 6, "n".to_string())]);

        // Delete a character inside the first segment: nothing before the
        // edit can be protected.
        let plan = segmenter.update("zhon", &[0, 4], stable_build);
        assert_eq!(plan.protected_prefix_end, 0);
        assert_eq!(plan.protected_segments, 0);
        assert_eq!(plan.rebuilt_segments, 1);
        assert_eq!(segmenter.segments()[0].reading, "zhon");
    }

    #[test]
    fn long_input_uses_sliding_window_and_carries_state() {
        let mut segmenter = IncrementalSegmenter::new();
        let reading: String = "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrs".into();
        assert_eq!(reading.chars().count(), 45);
        let boundaries: Vec<u16> = (0..=45).step_by(3).map(|i| i as u16).collect();
        let plan = segmenter.update(&reading, &boundaries, stable_build);
        let window = plan.sliding_window.expect("45 chars uses sliding window");
        assert_eq!(window.end, 45);
        assert!(
            (SLIDING_WINDOW_MIN_CHARS as u16..=SLIDING_WINDOW_MAX_CHARS as u16)
                .contains(&window.window_chars)
        );
        assert_eq!(plan.carry.chars().count(), SLIDING_WINDOW_CARRY_CHARS);
        assert_eq!(segmenter.carry(), plan.carry.as_str());
        assert_eq!(plan.recompute_to, 45);
    }

    #[test]
    fn empty_input_resets_to_clean_plan() {
        let mut segmenter = IncrementalSegmenter::new();
        segmenter.update("ni", &[0, 2], stable_build);
        let plan = segmenter.update("", &[], stable_build);
        assert_eq!(plan.recompute_from, 0);
        assert_eq!(plan.recompute_to, 0);
        assert_eq!(plan.rebuilt_segments, 0);
        assert_eq!(plan.protected_segments, 0);
        assert!(segmenter.segments().is_empty());
        assert_eq!(segmenter.stable_prefix_end(), 0);
        assert_eq!(segmenter.carry(), "");
    }
}
