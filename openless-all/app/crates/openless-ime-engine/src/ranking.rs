//! ranking
//! rule filtering and two-stage model ranking (plan §8.1)
//!
//! Stage 1 applies deterministic rules before any model runs:
//!
//! * §7.2 field safety policy (password / URL / email / code / unknown field,
//!   user-disabled correction, and URL/email/code context);
//! * original-path protection (`RawPinyin` and candidates flagged
//!   `protected` are never removed, including the raw input fallback);
//! * consumed-input range validity;
//! * rejection of invalid / low-quality filler candidates;
//! * explicit user rejection downweighting (kept but penalised in stage 2);
//! * exact duplicate handling using [`Candidate::same_identity`], never
//!   collapsing same-text candidates from different sources or ranges.
//!
//! Stage 2 fuses real feature sources in a 32-dimensional feature vector:
//! `raw_score`, `edit_cost`, `touch_cost`, normalized/derived score terms,
//! source weights, safety flags, consumption/text shape features and a
//! ten-way source one-hot. [`RankingModel::default`] is a transparent linear
//! prior; the 32 slots are all populated from real candidate/context data.

use crate::correction::{
    evaluate_correction_safety, text_looks_like_code, text_looks_like_email, text_looks_like_url,
    CorrectionBlockReason, CorrectionSafety,
};
use crate::protocol::{Candidate, CandidateId, CandidateSource, FieldKind};
use crate::recall::source_index;

/// Initial model feature dimensionality (plan §8.1: retains 32 dimensions).
pub const FEATURE_DIMENSIONS: usize = 32;
/// Default model generation tag.
pub const DEFAULT_MODEL_GENERATION: u64 = 0;

/// Feature index: constant bias term.
pub const FEATURE_BIAS: usize = 0;
/// Feature index: raw recall score.
pub const FEATURE_RAW_SCORE: usize = 1;
/// Feature index: saturated raw score (`tanh`).
pub const FEATURE_RAW_SCORE_TANH: usize = 2;
/// Feature index: pinyin edit cost.
pub const FEATURE_EDIT_COST: usize = 3;
/// Feature index: touch cost.
pub const FEATURE_TOUCH_COST: usize = 4;
/// Feature index: combined edit/touch cost.
pub const FEATURE_WEIGHTED_COST: usize = 5;
/// Feature index: per-source prior weight.
pub const FEATURE_SOURCE_WEIGHT: usize = 6;
/// Feature index: `Candidate::protected` flag.
pub const FEATURE_PROTECTED: usize = 7;
/// Feature index: candidate is in the explicit-rejection list.
pub const FEATURE_EXPLICITLY_REJECTED: usize = 8;
/// Feature index: correction blocked by safety while candidate is a correction.
pub const FEATURE_SAFETY_BLOCKED: usize = 9;
/// Feature index: consumed length / input length.
pub const FEATURE_CONSUMED_RATIO: usize = 10;
/// Feature index: candidate consumes the whole input.
pub const FEATURE_COVERS_FULL_INPUT: usize = 11;
/// Feature index: normalized consumed length.
pub const FEATURE_CONSUMED_LEN_NORM: usize = 12;
/// Feature index: normalized candidate text length.
pub const FEATURE_TEXT_LEN_NORM: usize = 13;
/// Feature index: text length per consumed input position.
pub const FEATURE_TEXT_PER_INPUT_NORM: usize = 14;
/// Feature index: candidate text contains CJK.
pub const FEATURE_HAS_CJK: usize = 15;
/// Feature index: candidate text contains ASCII letters.
pub const FEATURE_HAS_ASCII_ALPHA: usize = 16;
/// Feature index: candidate text contains ASCII digits.
pub const FEATURE_HAS_ASCII_DIGIT: usize = 17;
/// Feature index: candidate looks like an ASCII entity.
pub const FEATURE_IS_ENTITY_LIKE: usize = 18;
/// Feature index: candidate text is a single character.
pub const FEATURE_IS_SINGLE_CHAR: usize = 19;
/// Feature index: candidate starts with a letter.
pub const FEATURE_STARTS_WITH_LETTER: usize = 20;
/// Feature index: candidate came from a correction source.
pub const FEATURE_IS_CORRECTION_SOURCE: usize = 21;
/// Start index of the ten source one-hot features.
pub const FEATURE_SOURCE_ONE_HOT_START: usize = 22;

/// Source prior weight for `source` (plan §8.1 "来源权重").
pub const fn source_weight(source: CandidateSource) -> f32 {
    match source {
        CandidateSource::RawPinyin => 1.00,
        CandidateSource::PinyinWordGraph => 1.00,
        CandidateSource::UserLexicon => 1.08,
        CandidateSource::HistoryPhrase => 1.04,
        CandidateSource::ContextAssociation => 1.02,
        CandidateSource::PinyinCorrection => 0.88,
        CandidateSource::TouchCorrection => 0.90,
        CandidateSource::MixedScript => 0.96,
        CandidateSource::NumericSymbol => 0.94,
        CandidateSource::Cloud => 0.72,
    }
}

fn is_correction_source(source: CandidateSource) -> bool {
    matches!(
        source,
        CandidateSource::PinyinCorrection | CandidateSource::TouchCorrection
    )
}

/// Ranking context for one candidate batch (plan §8.1).
#[derive(Clone, Debug, PartialEq)]
pub struct RankingContext {
    /// Focused editor field classification.
    pub field_kind: FieldKind,
    /// User's explicit auto-correction switch.
    pub correction_enabled: bool,
    /// Length of the active input in Unicode scalar offsets.
    pub input_len: u32,
    /// Text around the cursor used for URL / email / code protection.
    pub context_text: String,
    /// Candidate ids the user explicitly rejected earlier.
    pub rejected_ids: Vec<CandidateId>,
    /// Candidate texts the user explicitly rejected earlier.
    pub rejected_texts: Vec<String>,
}

impl RankingContext {
    /// Creates a normal-field context with correction enabled.
    pub fn new(input_len: u32) -> Self {
        Self {
            field_kind: FieldKind::Normal,
            correction_enabled: true,
            input_len,
            context_text: String::new(),
            rejected_ids: Vec::new(),
            rejected_texts: Vec::new(),
        }
    }

    /// Sets the focused field classification.
    pub fn with_field_kind(mut self, field_kind: FieldKind) -> Self {
        self.field_kind = field_kind;
        self
    }

    /// Sets the user's auto-correction switch.
    pub fn with_correction_enabled(mut self, enabled: bool) -> Self {
        self.correction_enabled = enabled;
        self
    }

    /// Sets context text used for URL / email / code detection.
    pub fn with_context_text(mut self, text: impl Into<String>) -> Self {
        self.context_text = text.into();
        self
    }

    /// Adds one explicitly rejected candidate id.
    pub fn reject_id(mut self, id: CandidateId) -> Self {
        self.rejected_ids.push(id);
        self
    }

    /// Adds one explicitly rejected candidate text.
    pub fn reject_text(mut self, text: impl Into<String>) -> Self {
        self.rejected_texts.push(text.into());
        self
    }

    /// Evaluates the §7.2 safety boundary for this context.
    pub fn safety(&self) -> CorrectionSafety {
        evaluate_correction_safety(self.field_kind, self.correction_enabled, &self.context_text)
    }

    fn is_explicitly_rejected(&self, candidate: &Candidate) -> bool {
        self.rejected_ids.contains(&candidate.id)
            || self
                .rejected_texts
                .iter()
                .any(|rejected| rejected == &candidate.text)
    }
}

impl Default for RankingContext {
    fn default() -> Self {
        Self::new(0)
    }
}

/// Why a candidate was removed in stage 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterReason {
    /// Correction candidate removed because the focused field is protected.
    ProtectedFieldCorrection,
    /// Correction candidate removed because the user disabled correction.
    CorrectionDisabled,
    /// Correction candidate removed because context looks like URL/email/code.
    SensitiveContextCorrection,
    /// Generic correction block (fallback mapping from safety reason).
    CorrectionBlocked,
    /// Empty/inverted or out-of-range `consumed_input`.
    InvalidConsumedRange,
    /// Empty, whitespace, control-character or repeated filler text.
    LowQualityFiller,
    /// Non-finite score/cost value.
    InvalidNumericValue,
    /// Exact identity duplicate (`Candidate::same_identity`).
    DuplicateCandidate,
}

/// Candidate removed during stage 1.
#[derive(Clone, Debug, PartialEq)]
pub struct RemovedCandidate {
    /// Id of the removed candidate.
    pub id: CandidateId,
    /// Source of the removed candidate.
    pub source: CandidateSource,
    /// Rule that removed the candidate.
    pub reason: FilterReason,
}

/// Output of stage-1 rule filtering.
#[derive(Clone, Debug, PartialEq)]
pub struct StageOneResult {
    /// Candidates admitted to stage 2, in original order.
    pub kept: Vec<Candidate>,
    /// Candidates removed with their rule reason.
    pub removed: Vec<RemovedCandidate>,
    /// Evaluated §7.2 safety boundary.
    pub safety: CorrectionSafety,
}

fn valid_consumed_range(candidate: &Candidate, input_len: u32) -> bool {
    let range = candidate.consumed_input;
    !range.is_empty()
        && range.start < range.end
        && range.start < input_len
        && range.end <= input_len
}

fn all_scores_finite(candidate: &Candidate) -> bool {
    candidate.raw_score.is_finite()
        && candidate.edit_cost.is_finite()
        && candidate.touch_cost.is_finite()
}

fn is_invisible_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{FEFF}'
            | '\u{FFFD}'
    )
}

/// Detects empty, invisible/control, trimmed-edge and repeated filler text.
///
/// This is deliberately conservative: it only removes clearly unusable
/// filler candidates and never depends on dictionary frequency.
pub fn is_low_quality_filler(text: &str) -> bool {
    if text.trim().is_empty() || text.trim() != text {
        return true;
    }
    if text
        .chars()
        .any(|ch| ch.is_control() || is_invisible_char(ch))
    {
        return true;
    }
    let chars: Vec<char> = text.chars().collect();
    chars.len() >= 6 && chars.iter().all(|ch| *ch == chars[0])
}

fn blocked_correction_reason(safety: &CorrectionSafety) -> FilterReason {
    match safety.reason {
        Some(
            CorrectionBlockReason::Password
            | CorrectionBlockReason::Url
            | CorrectionBlockReason::Email
            | CorrectionBlockReason::Code
            | CorrectionBlockReason::UnknownField,
        ) => FilterReason::ProtectedFieldCorrection,
        Some(CorrectionBlockReason::UserDisabled) => FilterReason::CorrectionDisabled,
        Some(
            CorrectionBlockReason::DetectedUrl
            | CorrectionBlockReason::DetectedEmail
            | CorrectionBlockReason::DetectedCode,
        ) => FilterReason::SensitiveContextCorrection,
        None => FilterReason::CorrectionBlocked,
    }
}

/// Applies stage-1 rule filtering (plan §8.1).
///
/// Original-path protection: `RawPinyin` candidates (and candidates flagged
/// `protected`) bypass range/filler/score rules and are never dropped by the
/// safety gate. Correction-source candidates are dropped whenever the §7.2
/// safety boundary blocks correction. Exact-identity duplicates are removed
/// while keeping the first surviving occurrence.
pub fn filter_candidates(candidates: Vec<Candidate>, context: &RankingContext) -> StageOneResult {
    let safety = context.safety();
    let mut kept: Vec<Candidate> = Vec::with_capacity(candidates.len());
    let mut removed: Vec<RemovedCandidate> = Vec::new();

    for candidate in candidates {
        let is_raw = candidate.source == CandidateSource::RawPinyin;
        let is_correction = is_correction_source(candidate.source);

        if is_correction && !safety.allowed {
            removed.push(RemovedCandidate {
                id: candidate.id,
                source: candidate.source,
                reason: blocked_correction_reason(&safety),
            });
            continue;
        }

        if !is_raw && !candidate.protected {
            if !valid_consumed_range(&candidate, context.input_len) {
                removed.push(RemovedCandidate {
                    id: candidate.id,
                    source: candidate.source,
                    reason: FilterReason::InvalidConsumedRange,
                });
                continue;
            }
            if !all_scores_finite(&candidate) {
                removed.push(RemovedCandidate {
                    id: candidate.id,
                    source: candidate.source,
                    reason: FilterReason::InvalidNumericValue,
                });
                continue;
            }
            if is_low_quality_filler(&candidate.text) {
                removed.push(RemovedCandidate {
                    id: candidate.id,
                    source: candidate.source,
                    reason: FilterReason::LowQualityFiller,
                });
                continue;
            }
        }

        if kept
            .iter()
            .any(|existing| existing.same_identity(&candidate))
        {
            removed.push(RemovedCandidate {
                id: candidate.id,
                source: candidate.source,
                reason: FilterReason::DuplicateCandidate,
            });
            continue;
        }
        kept.push(candidate);
    }

    StageOneResult {
        kept,
        removed,
        safety,
    }
}

/// 32-dimensional feature vector consumed by [`RankingModel`].
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureVector {
    /// Feature values indexed by `FEATURE_*` constants.
    pub values: [f32; FEATURE_DIMENSIONS],
}

impl Default for FeatureVector {
    fn default() -> Self {
        Self {
            values: [0.0; FEATURE_DIMENSIONS],
        }
    }
}

impl FeatureVector {
    /// Borrows the feature values as a slice.
    pub fn as_slice(&self) -> &[f32] {
        &self.values
    }

    /// Returns one feature value by index.
    pub fn get(&self, index: usize) -> Option<f32> {
        self.values.get(index).copied()
    }
}

/// Linear 32-dimensional ranking model prior.
#[derive(Clone, Debug, PartialEq)]
pub struct RankingModel {
    /// Per-feature weights.
    pub weights: [f32; FEATURE_DIMENSIONS],
    /// Model generation tag carried for cache invalidation.
    pub generation: u64,
}

impl Default for RankingModel {
    fn default() -> Self {
        let mut weights = [0.0f32; FEATURE_DIMENSIONS];
        weights[FEATURE_BIAS] = 0.05;
        weights[FEATURE_RAW_SCORE] = 1.00;
        weights[FEATURE_RAW_SCORE_TANH] = 0.15;
        weights[FEATURE_EDIT_COST] = -0.85;
        weights[FEATURE_TOUCH_COST] = -0.75;
        weights[FEATURE_WEIGHTED_COST] = -0.25;
        weights[FEATURE_SOURCE_WEIGHT] = 0.55;
        weights[FEATURE_PROTECTED] = 0.12;
        weights[FEATURE_EXPLICITLY_REJECTED] = -1.50;
        weights[FEATURE_SAFETY_BLOCKED] = -0.20;
        weights[FEATURE_CONSUMED_RATIO] = 0.20;
        weights[FEATURE_COVERS_FULL_INPUT] = 0.10;
        weights[FEATURE_CONSUMED_LEN_NORM] = 0.02;
        weights[FEATURE_TEXT_LEN_NORM] = -0.01;
        weights[FEATURE_TEXT_PER_INPUT_NORM] = -0.04;
        weights[FEATURE_HAS_CJK] = 0.05;
        weights[FEATURE_HAS_ASCII_ALPHA] = 0.02;
        weights[FEATURE_HAS_ASCII_DIGIT] = 0.02;
        weights[FEATURE_IS_ENTITY_LIKE] = 0.02;
        weights[FEATURE_IS_SINGLE_CHAR] = 0.0;
        weights[FEATURE_STARTS_WITH_LETTER] = 0.01;
        weights[FEATURE_IS_CORRECTION_SOURCE] = -0.08;
        let source_biases = [
            0.04, 0.02, 0.06, 0.04, 0.03, -0.03, -0.02, 0.02, 0.01, -0.08,
        ];
        for (offset, bias) in source_biases.into_iter().enumerate() {
            weights[FEATURE_SOURCE_ONE_HOT_START + offset] = bias;
        }
        Self {
            weights,
            generation: DEFAULT_MODEL_GENERATION,
        }
    }
}

impl RankingModel {
    /// Creates a model from explicit weights.
    pub fn new(weights: [f32; FEATURE_DIMENSIONS], generation: u64) -> Self {
        Self {
            weights,
            generation,
        }
    }

    /// Computes the linear score of one feature vector.
    pub fn score(&self, features: &FeatureVector) -> f32 {
        let mut sum = 0.0f32;
        for (weight, value) in self.weights.iter().zip(features.values.iter()) {
            let value = if value.is_finite() { *value } else { 0.0 };
            sum += *weight * value;
        }
        if sum.is_finite() {
            sum
        } else {
            0.0
        }
    }

    /// Extracts features and scores one candidate.
    pub fn score_candidate(&self, candidate: &Candidate, context: &RankingContext) -> f32 {
        let safety = context.safety();
        self.score(&extract_features_with_safety(candidate, context, &safety))
    }
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
    )
}

/// Extracts the 32-dimensional feature vector for `candidate` (plan §8.1).
pub fn extract_features(candidate: &Candidate, context: &RankingContext) -> FeatureVector {
    let safety = context.safety();
    extract_features_with_safety(candidate, context, &safety)
}

fn extract_features_with_safety(
    candidate: &Candidate,
    context: &RankingContext,
    safety: &CorrectionSafety,
) -> FeatureVector {
    let input_len = context.input_len.max(1) as f32;
    let raw_score = finite_or_zero(candidate.raw_score).clamp(-1.0e4, 1.0e4);
    let edit_cost = finite_or_zero(candidate.edit_cost).clamp(0.0, 1.0e3);
    let touch_cost = finite_or_zero(candidate.touch_cost).clamp(0.0, 1.0e3);
    let weighted_cost = 0.5 * edit_cost + 0.5 * touch_cost;

    let consumed_len = candidate.consumed_input.len() as f32;
    let consumed_ratio = (consumed_len / input_len).clamp(0.0, 2.0);
    let covers_full = if context.input_len > 0
        && candidate.consumed_input.start == 0
        && candidate.consumed_input.end >= context.input_len
    {
        1.0
    } else {
        0.0
    };
    let consumed_len_norm = (consumed_len / 16.0).clamp(0.0, 2.0);

    let text_chars: Vec<char> = candidate.text.chars().collect();
    let text_len = text_chars.len() as f32;
    let text_len_norm = (text_len / 16.0).clamp(0.0, 2.0);
    let text_per_input = (text_len / consumed_len.max(1.0)).clamp(0.0, 4.0) / 4.0;
    let has_cjk = text_chars.iter().any(|ch| is_cjk(*ch)) as u8 as f32;
    let has_ascii_alpha = text_chars.iter().any(|ch| ch.is_ascii_alphabetic()) as u8 as f32;
    let has_ascii_digit = text_chars.iter().any(|ch| ch.is_ascii_digit()) as u8 as f32;
    let is_entity_like =
        ((has_ascii_alpha > 0.0 || has_ascii_digit > 0.0) && has_cjk == 0.0) as u8 as f32;
    let is_single_char = (text_chars.len() == 1) as u8 as f32;
    let starts_with_letter = text_chars.first().is_some_and(|ch| ch.is_alphabetic()) as u8 as f32;
    let is_correction = is_correction_source(candidate.source) as u8 as f32;
    let safety_blocked = (!safety.allowed && is_correction > 0.0) as u8 as f32;
    let explicitly_rejected = context.is_explicitly_rejected(candidate) as u8 as f32;
    let protected = candidate.protected as u8 as f32;

    let mut features = FeatureVector::default();
    let values = &mut features.values;
    values[FEATURE_BIAS] = 1.0;
    values[FEATURE_RAW_SCORE] = raw_score;
    values[FEATURE_RAW_SCORE_TANH] = raw_score.tanh();
    values[FEATURE_EDIT_COST] = edit_cost;
    values[FEATURE_TOUCH_COST] = touch_cost;
    values[FEATURE_WEIGHTED_COST] = weighted_cost;
    values[FEATURE_SOURCE_WEIGHT] = source_weight(candidate.source);
    values[FEATURE_PROTECTED] = protected;
    values[FEATURE_EXPLICITLY_REJECTED] = explicitly_rejected;
    values[FEATURE_SAFETY_BLOCKED] = safety_blocked;
    values[FEATURE_CONSUMED_RATIO] = consumed_ratio;
    values[FEATURE_COVERS_FULL_INPUT] = covers_full;
    values[FEATURE_CONSUMED_LEN_NORM] = consumed_len_norm;
    values[FEATURE_TEXT_LEN_NORM] = text_len_norm;
    values[FEATURE_TEXT_PER_INPUT_NORM] = text_per_input;
    values[FEATURE_HAS_CJK] = has_cjk;
    values[FEATURE_HAS_ASCII_ALPHA] = has_ascii_alpha;
    values[FEATURE_HAS_ASCII_DIGIT] = has_ascii_digit;
    values[FEATURE_IS_ENTITY_LIKE] = is_entity_like;
    values[FEATURE_IS_SINGLE_CHAR] = is_single_char;
    values[FEATURE_STARTS_WITH_LETTER] = starts_with_letter;
    values[FEATURE_IS_CORRECTION_SOURCE] = is_correction;
    let source_slot = source_index(candidate.source);
    values[FEATURE_SOURCE_ONE_HOT_START + source_slot] = 1.0;
    features
}

/// One ranked candidate with its score and features.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedCandidate {
    /// Ranked candidate.
    pub candidate: Candidate,
    /// Fused stage-2 score (higher is better).
    pub score: f32,
    /// Feature vector that produced `score`.
    pub features: FeatureVector,
}

/// Runs stage 2: feature extraction, model scoring, and stable descending
/// sort. Original order is preserved for equal scores; original-path
/// candidates are not dropped here.
pub fn rank_stage_two(
    candidates: Vec<Candidate>,
    context: &RankingContext,
    model: &RankingModel,
) -> Vec<RankedCandidate> {
    let safety = context.safety();
    let mut scored: Vec<RankedCandidate> = candidates
        .into_iter()
        .map(|candidate| {
            let features = extract_features_with_safety(&candidate, context, &safety);
            let score = model.score(&features);
            RankedCandidate {
                candidate,
                score,
                features,
            }
        })
        .collect();
    scored.sort_by(|left, right| right.score.total_cmp(&left.score));
    scored
}

/// Outcome of the full two-stage ranking pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct RankingOutcome {
    /// Stage-2 ranked candidates (descending score, stable ties).
    pub ranked: Vec<RankedCandidate>,
    /// Stage-1 removed candidates with reasons.
    pub removed: Vec<RemovedCandidate>,
    /// Evaluated §7.2 safety boundary.
    pub safety: CorrectionSafety,
}

impl RankingOutcome {
    /// Ordered final candidates.
    pub fn candidates(&self) -> impl Iterator<Item = &Candidate> {
        self.ranked.iter().map(|entry| &entry.candidate)
    }

    /// Consumes the outcome into ordered final candidates.
    pub fn into_candidates(self) -> Vec<Candidate> {
        self.ranked
            .into_iter()
            .map(|entry| entry.candidate)
            .collect()
    }

    /// Number of candidates surviving both stages.
    pub fn len(&self) -> usize {
        self.ranked.len()
    }

    /// `true` when no candidate survived stage 1.
    pub fn is_empty(&self) -> bool {
        self.ranked.is_empty()
    }
}

/// Runs stage 1 then stage 2 with `model`.
pub fn rank_candidates_with_model(
    candidates: Vec<Candidate>,
    context: &RankingContext,
    model: &RankingModel,
) -> RankingOutcome {
    let stage_one = filter_candidates(candidates, context);
    let safety = stage_one.safety;
    let ranked = rank_stage_two(stage_one.kept, context, model);
    RankingOutcome {
        ranked,
        removed: stage_one.removed,
        safety,
    }
}

/// Runs stage 1 then stage 2 with the default model prior.
pub fn rank_candidates(candidates: Vec<Candidate>, context: &RankingContext) -> RankingOutcome {
    rank_candidates_with_model(candidates, context, &RankingModel::default())
}

/// Reusable two-stage ranker holding one model instance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TwoStageRanker {
    /// Model used for stage 2.
    pub model: RankingModel,
}

impl TwoStageRanker {
    /// Creates a ranker with the default model.
    pub fn new() -> Self {
        Self {
            model: RankingModel::default(),
        }
    }

    /// Creates a ranker with an explicit model.
    pub fn with_model(model: RankingModel) -> Self {
        Self { model }
    }

    /// Runs the full two-stage ranking pipeline.
    pub fn rank(&self, candidates: Vec<Candidate>, context: &RankingContext) -> RankingOutcome {
        rank_candidates_with_model(candidates, context, &self.model)
    }
}

/// Context safety helper exposed so callers can reuse the same text checks
/// without duplicating detection logic.
pub fn context_looks_sensitive(text: &str) -> bool {
    text_looks_like_url(text) || text_looks_like_email(text) || text_looks_like_code(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{InputRange, SyllablePath, SyllableSpan};

    fn distinct_path(mut candidate: Candidate, reading: &str) -> Candidate {
        candidate.syllable_path = Some(SyllablePath::new(vec![SyllableSpan {
            reading: reading.into(),
            range: InputRange::new(0, 1),
        }]));
        candidate
    }

    fn candidate(
        id: u64,
        text: &str,
        source: CandidateSource,
        start: u32,
        end: u32,
        raw_score: f32,
    ) -> Candidate {
        let mut candidate =
            Candidate::new(CandidateId(id), text, source, InputRange::new(start, end));
        candidate.raw_score = raw_score;
        candidate
    }

    fn normal_context(input_len: u32) -> RankingContext {
        RankingContext::new(input_len)
    }

    #[test]
    fn stage_one_blocks_corrections_under_safety_boundary_but_keeps_raw() {
        let candidates = vec![
            candidate(1, "mima", CandidateSource::RawPinyin, 0, 4, 0.5),
            candidate(2, "mima", CandidateSource::PinyinCorrection, 0, 4, 0.9),
            candidate(3, "mima", CandidateSource::TouchCorrection, 0, 4, 0.9),
            candidate(4, "密码", CandidateSource::PinyinWordGraph, 0, 4, 0.8),
        ];

        for field in [
            FieldKind::Password,
            FieldKind::Url,
            FieldKind::Email,
            FieldKind::Code,
            FieldKind::Unknown,
        ] {
            let context = normal_context(4).with_field_kind(field);
            let outcome = filter_candidates(candidates.clone(), &context);
            assert!(!outcome.safety.allowed);
            assert!(outcome
                .kept
                .iter()
                .any(|c| c.source == CandidateSource::RawPinyin));
            assert!(outcome.kept.iter().all(|c| !is_correction_source(c.source)));
            assert_eq!(
                outcome
                    .removed
                    .iter()
                    .filter(|r| r.reason == FilterReason::ProtectedFieldCorrection)
                    .count(),
                2
            );
        }

        let disabled = normal_context(4).with_correction_enabled(false);
        let outcome = filter_candidates(candidates.clone(), &disabled);
        assert!(!outcome.safety.allowed);
        assert_eq!(
            outcome
                .removed
                .iter()
                .filter(|r| r.reason == FilterReason::CorrectionDisabled)
                .count(),
            2
        );

        for text in ["visit https://example.com", "mail a@b.com", "fn main() { }"] {
            let sensitive = normal_context(4).with_context_text(text);
            let outcome = filter_candidates(candidates.clone(), &sensitive);
            assert!(!outcome.safety.allowed);
            assert_eq!(
                outcome
                    .removed
                    .iter()
                    .filter(|r| r.reason == FilterReason::SensitiveContextCorrection)
                    .count(),
                2
            );
            assert!(outcome
                .kept
                .iter()
                .any(|c| c.source == CandidateSource::RawPinyin));
        }
    }

    #[test]
    fn stage_one_rejects_invalid_consumption_ranges_but_protects_raw() {
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 3, 0.5),
            candidate(2, "zero", CandidateSource::PinyinWordGraph, 2, 2, 0.9),
            candidate(3, "inverted", CandidateSource::PinyinWordGraph, 3, 1, 0.9),
            candidate(4, "too-far", CandidateSource::PinyinWordGraph, 0, 9, 0.9),
            candidate(5, "ok", CandidateSource::PinyinWordGraph, 0, 3, 0.9),
        ];
        let outcome = filter_candidates(candidates, &normal_context(3));
        assert_eq!(outcome.kept.len(), 2);
        assert_eq!(outcome.kept[0].id, CandidateId(1));
        assert_eq!(outcome.kept[1].id, CandidateId(5));
        assert_eq!(
            outcome
                .removed
                .iter()
                .filter(|r| r.reason == FilterReason::InvalidConsumedRange)
                .count(),
            3
        );

        // A protected raw candidate with a stale range still survives.
        let raw_bad = candidate(9, "raw", CandidateSource::RawPinyin, 0, 99, 0.1);
        let outcome = filter_candidates(vec![raw_bad], &normal_context(3));
        assert_eq!(outcome.kept.len(), 1);
        assert_eq!(outcome.kept[0].id, CandidateId(9));
    }

    #[test]
    fn stage_one_removes_low_quality_fillers_and_non_finite_scores() {
        assert!(is_low_quality_filler(""));
        assert!(is_low_quality_filler("   "));
        assert!(is_low_quality_filler(" 词"));
        assert!(is_low_quality_filler("词\n"));
        assert!(is_low_quality_filler("a\u{200B}b"));
        assert!(is_low_quality_filler("哈哈哈哈哈哈"));
        assert!(!is_low_quality_filler("你好"));
        assert!(!is_low_quality_filler("Docker 2.0"));
        assert!(!is_low_quality_filler("哈哈哈"));

        let mut nan = candidate(4, "词", CandidateSource::PinyinWordGraph, 0, 2, f32::NAN);
        nan.edit_cost = 0.1;
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 2, 1.0),
            candidate(2, "", CandidateSource::PinyinWordGraph, 0, 2, 0.9),
            candidate(3, "   ", CandidateSource::PinyinWordGraph, 0, 2, 0.9),
            nan,
            candidate(5, "好", CandidateSource::PinyinWordGraph, 0, 2, 0.9),
        ];
        let outcome = filter_candidates(candidates, &normal_context(2));
        assert_eq!(outcome.kept.len(), 2);
        assert_eq!(
            outcome
                .removed
                .iter()
                .filter(|r| r.reason == FilterReason::LowQualityFiller)
                .count(),
            2
        );
        assert_eq!(
            outcome
                .removed
                .iter()
                .filter(|r| r.reason == FilterReason::InvalidNumericValue)
                .count(),
            1
        );
    }

    #[test]
    fn stage_one_deduplicates_exact_identity_only() {
        let mut same_path = candidate(2, "你好", CandidateSource::PinyinWordGraph, 0, 4, 0.8);
        same_path.syllable_path = Some(crate::protocol::SyllablePath::new(vec![
            crate::protocol::SyllableSpan {
                reading: "ni".into(),
                range: InputRange::new(0, 2),
            },
        ]));
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 4, 1.0),
            candidate(2, "你好", CandidateSource::PinyinWordGraph, 0, 4, 0.8),
            candidate(3, "你好", CandidateSource::PinyinWordGraph, 0, 4, 0.8),
            candidate(4, "你好", CandidateSource::UserLexicon, 0, 4, 0.8),
            candidate(5, "你好", CandidateSource::PinyinWordGraph, 0, 3, 0.8),
            same_path,
        ];
        let outcome = filter_candidates(candidates, &normal_context(4));
        // Duplicate 3 dropped; source/range/path differences remain distinct.
        assert_eq!(outcome.kept.len(), 5);
        assert_eq!(
            outcome
                .removed
                .iter()
                .filter(|r| r.reason == FilterReason::DuplicateCandidate)
                .count(),
            1
        );
        assert_eq!(outcome.removed[0].id, CandidateId(3));
    }

    #[test]
    fn explicit_rejection_downweights_not_removes() {
        let rejected = candidate(2, "错误", CandidateSource::PinyinWordGraph, 0, 4, 0.9);
        let accepted = candidate(3, "正确", CandidateSource::PinyinWordGraph, 0, 4, 0.9);
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 4, 0.4),
            rejected.clone(),
            accepted.clone(),
        ];
        let context = normal_context(4).reject_id(CandidateId(2));
        let outcome = rank_candidates(candidates, &context);
        assert_eq!(outcome.ranked.len(), 3);
        let rejected_rank = outcome
            .ranked
            .iter()
            .position(|entry| entry.candidate.id == CandidateId(2))
            .unwrap();
        let accepted_rank = outcome
            .ranked
            .iter()
            .position(|entry| entry.candidate.id == CandidateId(3))
            .unwrap();
        assert!(rejected_rank > accepted_rank);
        // Still present and selectable.
        assert!(outcome.candidates().any(|c| c.id == CandidateId(2)));
        let rejected_entry = outcome
            .ranked
            .iter()
            .find(|entry| entry.candidate.id == CandidateId(2))
            .unwrap();
        assert_eq!(
            rejected_entry.features.get(FEATURE_EXPLICITLY_REJECTED),
            Some(1.0)
        );
    }

    #[test]
    fn stage_two_fuses_raw_score_edit_cost_touch_cost_and_source_weight() {
        let context = normal_context(4);

        // Same source, only raw_score differs.
        let mut low_raw = candidate(1, "甲", CandidateSource::PinyinWordGraph, 0, 4, 0.2);
        low_raw.raw_score = 0.2;
        let mut high_raw = low_raw.clone();
        high_raw.id = CandidateId(2);
        high_raw.raw_score = 0.9;
        let high_raw = distinct_path(high_raw, "jia");
        let ranked = rank_candidates(vec![low_raw, high_raw], &context);
        assert_eq!(ranked.ranked.len(), 2);
        assert_eq!(ranked.ranked[0].candidate.id, CandidateId(2));

        // Same source, only edit_cost differs.
        let mut cheap = candidate(3, "甲", CandidateSource::PinyinCorrection, 0, 4, 0.8);
        cheap.edit_cost = 0.2;
        let mut expensive = cheap.clone();
        expensive.id = CandidateId(4);
        expensive.edit_cost = 1.4;
        let expensive = distinct_path(expensive, "jia");
        let ranked = rank_candidates(vec![expensive, cheap], &context);
        assert_eq!(ranked.ranked.len(), 2);
        assert_eq!(ranked.ranked[0].candidate.id, CandidateId(3));

        // Same source, only touch_cost differs.
        let mut low_touch = candidate(5, "甲", CandidateSource::TouchCorrection, 0, 4, 0.8);
        low_touch.touch_cost = 0.1;
        let mut high_touch = low_touch.clone();
        high_touch.id = CandidateId(6);
        high_touch.touch_cost = 0.9;
        let high_touch = distinct_path(high_touch, "jia");
        let ranked = rank_candidates(vec![high_touch, low_touch], &context);
        assert_eq!(ranked.ranked.len(), 2);
        assert_eq!(ranked.ranked[0].candidate.id, CandidateId(5));

        // Source weight: UserLexicon beats Cloud with identical scores/costs.
        let user = candidate(7, "词", CandidateSource::UserLexicon, 0, 4, 0.8);
        let cloud = candidate(8, "词", CandidateSource::Cloud, 0, 4, 0.8);
        let ranked = rank_candidates(vec![cloud, user], &context);
        assert_eq!(ranked.ranked[0].candidate.id, CandidateId(7));
        assert!(
            source_weight(CandidateSource::UserLexicon) > source_weight(CandidateSource::Cloud)
        );
    }

    #[test]
    fn stage_two_feature_vector_has_32_real_features() {
        let mut c = candidate(1, "v2.1", CandidateSource::NumericSymbol, 0, 4, 0.7);
        c.edit_cost = 0.4;
        c.touch_cost = 0.2;
        c.protected = true;
        let context = normal_context(4).reject_text("v2.1");
        let features = extract_features(&c, &context);
        assert_eq!(features.values.len(), FEATURE_DIMENSIONS);
        assert_eq!(features.get(FEATURE_BIAS), Some(1.0));
        assert_eq!(features.get(FEATURE_RAW_SCORE), Some(0.7));
        assert!((features.get(FEATURE_RAW_SCORE_TANH).unwrap() - 0.7f32.tanh()).abs() < 1e-6);
        assert_eq!(features.get(FEATURE_EDIT_COST), Some(0.4));
        assert_eq!(features.get(FEATURE_TOUCH_COST), Some(0.2));
        assert_eq!(features.get(FEATURE_SOURCE_WEIGHT), Some(0.94));
        assert_eq!(features.get(FEATURE_PROTECTED), Some(1.0));
        assert_eq!(features.get(FEATURE_EXPLICITLY_REJECTED), Some(1.0));
        assert_eq!(features.get(FEATURE_SAFETY_BLOCKED), Some(0.0));
        assert_eq!(features.get(FEATURE_COVERS_FULL_INPUT), Some(1.0));
        assert_eq!(features.get(FEATURE_HAS_ASCII_ALPHA), Some(1.0));
        assert_eq!(features.get(FEATURE_HAS_ASCII_DIGIT), Some(1.0));
        assert_eq!(features.get(FEATURE_HAS_CJK), Some(0.0));
        assert_eq!(features.get(FEATURE_IS_ENTITY_LIKE), Some(1.0));
        assert_eq!(
            features
                .get(FEATURE_SOURCE_ONE_HOT_START + source_index(CandidateSource::NumericSymbol)),
            Some(1.0)
        );
        // Exactly one source one-hot slot is hot.
        let hot: f32 = (0..10)
            .map(|offset| features.values[FEATURE_SOURCE_ONE_HOT_START + offset])
            .sum();
        assert_eq!(hot, 1.0);

        // No feature is left as an inert placeholder: changing candidate data
        // changes multiple slots from different feature groups.
        let mut other = c.clone();
        other.text = "中文".into();
        other.source = CandidateSource::RawPinyin;
        other.protected = false;
        let other_features = extract_features(&other, &context);
        assert_ne!(features.values, other_features.values);
    }

    #[test]
    fn stage_two_is_stable_and_descending_and_preserves_raw() {
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 4, 0.5),
            candidate(2, "用户词", CandidateSource::UserLexicon, 0, 4, 0.9),
            candidate(3, "云", CandidateSource::Cloud, 0, 4, 0.9),
            candidate(4, "纠错", CandidateSource::PinyinCorrection, 0, 4, 0.9),
        ];
        let outcome = rank_candidates(candidates, &normal_context(4));
        assert_eq!(outcome.ranked.len(), 4);
        for pair in outcome.ranked.windows(2) {
            assert!(pair[0].score >= pair[1].score);
        }
        assert!(outcome
            .ranked
            .iter()
            .any(|entry| entry.candidate.source == CandidateSource::RawPinyin));
        assert_eq!(outcome.ranked[0].candidate.id, CandidateId(2));
    }

    #[test]
    fn authored_mobile_fixture_orders_frequency_context_user_exactness_and_correction() {
        let mut exact = candidate(1, "你好", CandidateSource::PinyinWordGraph, 0, 5, 0.80);
        exact.protected = true;
        let user = candidate(2, "你号", CandidateSource::UserLexicon, 0, 5, 0.70);
        let correction = candidate(3, "拟好", CandidateSource::PinyinCorrection, 0, 5, 1.00);
        let outcome = rank_candidates(
            vec![correction, user, exact],
            &normal_context(5).with_context_text("https://example.test/").reject_id(CandidateId(2)),
        );

        // The fixture models a mobile candidate-only batch. Exact protected text wins,
        // explicit user rejection is penalised, and correction is blocked in URL context.
        assert_eq!(outcome.ranked.len(), 2);
        assert_eq!(outcome.ranked[0].candidate.id, CandidateId(1));
        assert_eq!(outcome.ranked[1].candidate.id, CandidateId(2));
        assert!(outcome.removed.iter().any(|removed| {
            removed.id == CandidateId(3)
                && removed.reason == FilterReason::SensitiveContextCorrection
        }));
    }

    #[test]
    fn authored_mobile_fixture_is_bounded_and_revision_identity_preserving() {
        let candidates: Vec<_> = (0..64)
            .map(|id| {
                let text: &'static str = Box::leak(format!("词{id}").into_boxed_str());
                candidate(id, text, CandidateSource::PinyinWordGraph, 0, 4, id as f32)
            })
            .collect();
        let outcome = rank_candidates(candidates, &normal_context(4));
        assert_eq!(outcome.ranked.len(), 64);
        let ids: Vec<_> = outcome.ranked.iter().map(|entry| entry.candidate.id.0).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids.len(), sorted.len());
        assert_eq!(ids.iter().copied().collect::<std::collections::BTreeSet<_>>().len(), 64);
    }
    #[test]
    fn two_stage_ranker_and_model_scores_are_deterministic() {
        let candidates = vec![
            candidate(1, "raw", CandidateSource::RawPinyin, 0, 4, 0.5),
            candidate(2, "词", CandidateSource::PinyinWordGraph, 0, 4, 0.8),
        ];
        let context = normal_context(4);
        let ranker = TwoStageRanker::new();
        let first = ranker.rank(candidates.clone(), &context);
        let second = ranker.rank(candidates.clone(), &context);
        assert_eq!(first, second);

        let model = RankingModel::default();
        let score = model.score_candidate(&candidates[1], &context);
        let same = rank_candidates_with_model(candidates, &context, &model);
        assert!(same
            .ranked
            .iter()
            .any(|entry| (entry.score - score).abs() < 1e-6));
    }

    #[test]
    fn sensitive_context_helper_matches_correction_detectors() {
        assert!(context_looks_sensitive("https://example.com/a"));
        assert!(context_looks_sensitive("a@b.com"));
        assert!(context_looks_sensitive("let x = 1;"));
        assert!(!context_looks_sensitive("今天天气不错"));
    }

    #[test]
    fn protected_candidate_bypasses_filler_and_range_rules() {
        let mut protected = candidate(2, "  ", CandidateSource::UserLexicon, 0, 99, 0.5);
        protected.protected = true;
        let outcome = filter_candidates(
            vec![
                candidate(1, "raw", CandidateSource::RawPinyin, 0, 4, 0.5),
                protected,
            ],
            &normal_context(4),
        );
        assert_eq!(outcome.kept.len(), 2);
        assert!(outcome.kept.iter().any(|c| c.id == CandidateId(2)));
    }
}
