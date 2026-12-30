//! recall
//! multi-source candidate recall and bounded word-graph search (plan §4)
//!
//! This module implements the Phase 1 recall contract from plan §4:
//!
//! * §4.1 fixed per-source budgets for the ten recallers, with per-source
//!   exclusive-hit and duplicate-rate statistics;
//! * §4.3 candidate quota balancing so long-sentence candidates cannot crowd
//!   out short words, and English/digit/user-word/correction candidates keep
//!   their reserved slots in the candidate bar.
//!
//! The budgets are upper bounds, not fill targets: a source may return fewer
//! candidates than its budget.

use std::collections::HashMap;

use crate::protocol::{Candidate, CandidateSource, InputRange, SyllablePath};

/// Budget for the raw pinyin path (always preserved).
pub const RAW_PINYIN_BUDGET: usize = 32;
/// Budget for the pinyin word graph (full pinyin, initials, long phrases).
pub const PINYIN_WORD_GRAPH_BUDGET: usize = 64;
/// Budget for personal / user-authored words.
pub const USER_LEXICON_BUDGET: usize = 16;
/// Budget for recent / frequent history phrases.
pub const HISTORY_PHRASE_BUDGET: usize = 16;
/// Budget for context association (preceding text, previous word, scene words).
pub const CONTEXT_ASSOCIATION_BUDGET: usize = 16;
/// Budget for pinyin correction (missing char, transposition, fuzzy sounds).
pub const PINYIN_CORRECTION_BUDGET: usize = 16;
/// Budget for touch correction (neighbor keys, touch sequences).
pub const TOUCH_CORRECTION_BUDGET: usize = 12;
/// Budget for mixed Chinese-English entity recall.
pub const MIXED_SCRIPT_BUDGET: usize = 16;
/// Budget for numbers, dates, version strings, commands and symbols.
pub const NUMERIC_SYMBOL_BUDGET: usize = 8;
/// Budget for optional cancellable cloud candidates.
pub const CLOUD_BUDGET: usize = 16;

/// Canonical order of the ten recall sources (matches plan §4.1 table).
pub const ALL_SOURCES: [CandidateSource; 10] = [
    CandidateSource::RawPinyin,
    CandidateSource::PinyinWordGraph,
    CandidateSource::UserLexicon,
    CandidateSource::HistoryPhrase,
    CandidateSource::ContextAssociation,
    CandidateSource::PinyinCorrection,
    CandidateSource::TouchCorrection,
    CandidateSource::MixedScript,
    CandidateSource::NumericSymbol,
    CandidateSource::Cloud,
];

/// Fixed per-source recall budget table (plan §4.1).
pub const RECALL_BUDGET_TABLE: [(CandidateSource, usize); 10] = [
    (CandidateSource::RawPinyin, RAW_PINYIN_BUDGET),
    (CandidateSource::PinyinWordGraph, PINYIN_WORD_GRAPH_BUDGET),
    (CandidateSource::UserLexicon, USER_LEXICON_BUDGET),
    (CandidateSource::HistoryPhrase, HISTORY_PHRASE_BUDGET),
    (
        CandidateSource::ContextAssociation,
        CONTEXT_ASSOCIATION_BUDGET,
    ),
    (CandidateSource::PinyinCorrection, PINYIN_CORRECTION_BUDGET),
    (CandidateSource::TouchCorrection, TOUCH_CORRECTION_BUDGET),
    (CandidateSource::MixedScript, MIXED_SCRIPT_BUDGET),
    (CandidateSource::NumericSymbol, NUMERIC_SYMBOL_BUDGET),
    (CandidateSource::Cloud, CLOUD_BUDGET),
];

/// Returns the fixed recall budget for `source` (plan §4.1).
pub const fn budget_for(source: CandidateSource) -> usize {
    match source {
        CandidateSource::RawPinyin => RAW_PINYIN_BUDGET,
        CandidateSource::PinyinWordGraph => PINYIN_WORD_GRAPH_BUDGET,
        CandidateSource::UserLexicon => USER_LEXICON_BUDGET,
        CandidateSource::HistoryPhrase => HISTORY_PHRASE_BUDGET,
        CandidateSource::ContextAssociation => CONTEXT_ASSOCIATION_BUDGET,
        CandidateSource::PinyinCorrection => PINYIN_CORRECTION_BUDGET,
        CandidateSource::TouchCorrection => TOUCH_CORRECTION_BUDGET,
        CandidateSource::MixedScript => MIXED_SCRIPT_BUDGET,
        CandidateSource::NumericSymbol => NUMERIC_SYMBOL_BUDGET,
        CandidateSource::Cloud => CLOUD_BUDGET,
    }
}

pub(crate) fn source_index(source: CandidateSource) -> usize {
    match source {
        CandidateSource::RawPinyin => 0,
        CandidateSource::PinyinWordGraph => 1,
        CandidateSource::UserLexicon => 2,
        CandidateSource::HistoryPhrase => 3,
        CandidateSource::ContextAssociation => 4,
        CandidateSource::PinyinCorrection => 5,
        CandidateSource::TouchCorrection => 6,
        CandidateSource::MixedScript => 7,
        CandidateSource::NumericSymbol => 8,
        CandidateSource::Cloud => 9,
    }
}

/// Truncates one source's candidates to its fixed budget, preserving order.
pub fn apply_source_budget(
    source: CandidateSource,
    mut candidates: Vec<Candidate>,
) -> Vec<Candidate> {
    candidates.truncate(budget_for(source));
    candidates
}

/// Per-source recall quality statistics (plan §4.1).
///
/// All rates use `emitted` (the number of candidates admitted under the
/// source's budget) as the denominator, so an empty source reports `0.0`
/// rather than NaN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRecallStat {
    /// Recall source described by this record.
    pub source: CandidateSource,
    /// Fixed budget from [`RECALL_BUDGET_TABLE`].
    pub budget: usize,
    /// Candidates admitted within budget before within-source dedup.
    pub emitted: usize,
    /// Candidates kept after exact-identity dedup within the source.
    pub retained: usize,
    /// Retained candidates whose content appears in no other source.
    pub exclusive_hits: usize,
    /// Retained candidates whose content also appears in another source.
    pub duplicate_hits: usize,
    /// Exact-identity duplicates dropped inside the source.
    pub internal_duplicates: usize,
}

impl SourceRecallStat {
    /// Fraction of emitted candidates unique to this source.
    pub fn exclusive_hit_rate(&self) -> f32 {
        if self.emitted == 0 {
            0.0
        } else {
            self.exclusive_hits as f32 / self.emitted as f32
        }
    }

    /// Fraction of emitted candidates that duplicate another candidate
    /// (cross-source overlap plus within-source exact duplicates).
    pub fn duplicate_rate(&self) -> f32 {
        if self.emitted == 0 {
            0.0
        } else {
            (self.duplicate_hits + self.internal_duplicates) as f32 / self.emitted as f32
        }
    }

    /// Fraction of the source's budget that was used.
    pub fn budget_utilization(&self) -> f32 {
        if self.budget == 0 {
            0.0
        } else {
            self.emitted as f32 / self.budget as f32
        }
    }
}

/// Aggregated recall statistics across all sources (canonical source order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecallStats {
    /// Per-source statistics for all ten sources, including empty ones.
    pub per_source: Vec<SourceRecallStat>,
    /// Total candidates admitted within budgets before dedup.
    pub total_emitted: usize,
    /// Total candidates in the merged pool after within-source dedup.
    pub total_retained: usize,
}

impl RecallStats {
    /// Statistics for one source.
    pub fn source(&self, source: CandidateSource) -> Option<&SourceRecallStat> {
        self.per_source.iter().find(|stat| stat.source == source)
    }

    /// Aggregate exclusive-hit rate over all emitted candidates.
    pub fn exclusive_hit_rate(&self) -> f32 {
        if self.total_emitted == 0 {
            return 0.0;
        }
        let exclusive: usize = self.per_source.iter().map(|stat| stat.exclusive_hits).sum();
        exclusive as f32 / self.total_emitted as f32
    }

    /// Aggregate duplicate rate over all emitted candidates.
    pub fn duplicate_rate(&self) -> f32 {
        if self.total_emitted == 0 {
            return 0.0;
        }
        let duplicates: usize = self
            .per_source
            .iter()
            .map(|stat| stat.duplicate_hits + stat.internal_duplicates)
            .sum();
        duplicates as f32 / self.total_emitted as f32
    }
}

/// Merged recall output with per-source statistics.
#[derive(Clone, Debug, PartialEq)]
pub struct RecallOutcome {
    /// Merged candidate pool in canonical source order, within-source order
    /// preserved. Candidates from different sources are never collapsed even
    /// when their text is identical (protocol §3.3).
    pub candidates: Vec<Candidate>,
    /// Budget / exclusivity / duplicate statistics.
    pub stats: RecallStats,
}

/// Content key used only for cross-source redundancy statistics.
///
/// It intentionally excludes `source`: two sources producing identical text
/// for the same consumed range and segmentation are counted as duplicates for
/// reporting, while both candidates remain in the merged pool because
/// `Candidate::same_identity` includes the source.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ContentKey {
    text: String,
    consumed_input: InputRange,
    syllable_path: Option<SyllablePath>,
}

fn content_key(candidate: &Candidate) -> ContentKey {
    ContentKey {
        text: candidate.text.clone(),
        consumed_input: candidate.consumed_input,
        syllable_path: candidate.syllable_path.clone(),
    }
}

/// Collects per-source recall batches under the §4.1 budgets and computes
/// exclusive-hit / duplicate statistics.
///
/// Repeated entries for the same source share that source's budget. Exact
/// identity duplicates within a source (`Candidate::same_identity`) are
/// dropped from the merged pool but counted in `internal_duplicates`; the
/// same text from different sources is kept as distinct candidates.
pub fn collect_recall_batch(entries: Vec<(CandidateSource, Vec<Candidate>)>) -> RecallOutcome {
    let mut lanes: Vec<Vec<Candidate>> = vec![Vec::new(); ALL_SOURCES.len()];

    for (source, candidates) in entries {
        let index = source_index(source);
        let budget = budget_for(source);
        for candidate in candidates {
            if lanes[index].len() >= budget {
                break;
            }
            lanes[index].push(candidate);
        }
    }

    let mut retained_lanes: Vec<Vec<Candidate>> = Vec::with_capacity(ALL_SOURCES.len());
    let mut emitted = [0usize; ALL_SOURCES.len()];
    let mut internal_duplicates = [0usize; ALL_SOURCES.len()];

    for (index, lane) in lanes.into_iter().enumerate() {
        emitted[index] = lane.len();
        let mut kept: Vec<Candidate> = Vec::with_capacity(lane.len());
        for candidate in lane {
            if kept
                .iter()
                .any(|existing| existing.same_identity(&candidate))
            {
                internal_duplicates[index] += 1;
            } else {
                kept.push(candidate);
            }
        }
        retained_lanes.push(kept);
    }

    // Count distinct sources per content key among retained candidates.
    let mut content_source_counts: HashMap<ContentKey, usize> = HashMap::new();
    for lane in &retained_lanes {
        for candidate in lane {
            *content_source_counts
                .entry(content_key(candidate))
                .or_insert(0) += 1;
        }
    }

    let mut per_source = Vec::with_capacity(ALL_SOURCES.len());
    let mut merged = Vec::new();
    for (index, lane) in retained_lanes.iter().enumerate() {
        let source = ALL_SOURCES[index];
        let mut exclusive_hits = 0usize;
        let mut duplicate_hits = 0usize;
        for candidate in lane {
            let count = content_source_counts
                .get(&content_key(candidate))
                .copied()
                .unwrap_or(1);
            if count > 1 {
                duplicate_hits += 1;
            } else {
                exclusive_hits += 1;
            }
        }
        per_source.push(SourceRecallStat {
            source,
            budget: budget_for(source),
            emitted: emitted[index],
            retained: lane.len(),
            exclusive_hits,
            duplicate_hits,
            internal_duplicates: internal_duplicates[index],
        });
        merged.extend(lane.iter().cloned());
    }

    let total_emitted = emitted.iter().sum();
    let total_retained = merged.len();
    RecallOutcome {
        candidates: merged,
        stats: RecallStats {
            per_source,
            total_emitted,
            total_retained,
        },
    }
}

/// Number of visible candidate-bar slots (plan §4.3).
pub const CANDIDATE_BAR_SIZE: usize = 10;
/// Top 1–3: whole-sentence / full-consumption candidates.
pub const FULL_SENTENCE_QUOTA: usize = 3;
/// Top 4–6: short words, phrases and locally consuming candidates.
pub const SHORT_LOCAL_QUOTA: usize = 3;
/// Top 7–10: English, digits, user words and correction candidates.
pub const ENTITY_CORRECTION_QUOTA: usize = 4;

/// Candidate quota tier from plan §4.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuotaTier {
    /// Top 1–3: whole-sentence / full-consumption candidates.
    FullSentence,
    /// Top 4–6: short words, phrases and local-consumption candidates.
    ShortLocal,
    /// Top 7–10: English, digits, user words and correction candidates.
    EntityOrCorrection,
}

fn looks_like_entity_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut has_alphanumeric = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            has_alphanumeric = true;
        } else if matches!(ch, ' ' | '.' | '_' | '-' | '/' | '@' | ':' | '+') {
            // Common entity / version / path / email punctuation.
        } else {
            return false;
        }
    }
    has_alphanumeric
}

/// Classifies a candidate into its §4.3 quota tier.
///
/// Order of precedence:
/// 1. English/digit/user-word/correction sources (and non-raw text that looks
///    like an ASCII entity) go to [`QuotaTier::EntityOrCorrection`];
/// 2. candidates consuming the whole composition (`start == 0` and
///    `end >= input_len`) go to [`QuotaTier::FullSentence`];
/// 3. everything else is a short word / local-consumption candidate
///    ([`QuotaTier::ShortLocal`]).
pub fn classify_candidate(candidate: &Candidate, input_len: u32) -> QuotaTier {
    if matches!(
        candidate.source,
        CandidateSource::MixedScript
            | CandidateSource::NumericSymbol
            | CandidateSource::UserLexicon
            | CandidateSource::PinyinCorrection
            | CandidateSource::TouchCorrection
    ) {
        return QuotaTier::EntityOrCorrection;
    }
    if candidate.source != CandidateSource::RawPinyin && looks_like_entity_text(&candidate.text) {
        return QuotaTier::EntityOrCorrection;
    }
    if input_len > 0
        && candidate.consumed_input.start == 0
        && candidate.consumed_input.end >= input_len
    {
        return QuotaTier::FullSentence;
    }
    QuotaTier::ShortLocal
}

/// Applies the §4.3 candidate bar quotas.
///
/// Slots 1–3 select up to three whole-sentence / full-consumption candidates,
/// slots 4–6 up to three short-word / local candidates, and slots 7–10 up to
/// four English / digit / user-word / correction candidates. Within each tier
/// the input order is preserved. If a tier has fewer candidates than its
/// quota, remaining bar slots are backfilled from unselected candidates in
/// original input order, so the result contains at most
/// [`CANDIDATE_BAR_SIZE`] candidates and never leaves a reserved short-word
/// slot empty when short candidates exist.
pub fn balance_candidate_quotas(candidates: Vec<Candidate>, input_len: u32) -> Vec<Candidate> {
    let tiers: Vec<QuotaTier> = candidates
        .iter()
        .map(|candidate| classify_candidate(candidate, input_len))
        .collect();

    let mut full_indices = Vec::new();
    let mut short_indices = Vec::new();
    let mut entity_indices = Vec::new();
    for (index, tier) in tiers.iter().enumerate() {
        match tier {
            QuotaTier::FullSentence => full_indices.push(index),
            QuotaTier::ShortLocal => short_indices.push(index),
            QuotaTier::EntityOrCorrection => entity_indices.push(index),
        }
    }

    let mut selected = vec![false; candidates.len()];
    let mut order: Vec<usize> = Vec::with_capacity(CANDIDATE_BAR_SIZE);
    for (bucket, quota) in [
        (full_indices, FULL_SENTENCE_QUOTA),
        (short_indices, SHORT_LOCAL_QUOTA),
        (entity_indices, ENTITY_CORRECTION_QUOTA),
    ] {
        for &index in bucket.iter().take(quota) {
            if !selected[index] {
                selected[index] = true;
                order.push(index);
            }
        }
    }

    if order.len() < CANDIDATE_BAR_SIZE {
        for (index, is_selected) in selected.iter_mut().enumerate() {
            if order.len() >= CANDIDATE_BAR_SIZE {
                break;
            }
            if !*is_selected {
                *is_selected = true;
                order.push(index);
            }
        }
    }

    let mut slots: Vec<Option<Candidate>> = candidates.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|index| slots[index].take())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{CandidateId, SyllablePath, SyllableSpan};

    fn candidate(id: u64, text: &str, source: CandidateSource, start: u32, end: u32) -> Candidate {
        Candidate::new(CandidateId(id), text, source, InputRange::new(start, end))
    }

    #[test]
    fn budget_table_matches_plan_values() {
        let expected = [
            (CandidateSource::RawPinyin, 32),
            (CandidateSource::PinyinWordGraph, 64),
            (CandidateSource::UserLexicon, 16),
            (CandidateSource::HistoryPhrase, 16),
            (CandidateSource::ContextAssociation, 16),
            (CandidateSource::PinyinCorrection, 16),
            (CandidateSource::TouchCorrection, 12),
            (CandidateSource::MixedScript, 16),
            (CandidateSource::NumericSymbol, 8),
            (CandidateSource::Cloud, 16),
        ];
        assert_eq!(RECALL_BUDGET_TABLE, expected);
        assert_eq!(ALL_SOURCES.len(), expected.len());
        for (source, budget) in expected {
            assert_eq!(budget_for(source), budget);
        }
    }

    #[test]
    fn source_budget_is_upper_bound_not_fill_target() {
        // Fewer candidates than budget are kept unchanged.
        let few = vec![candidate(1, "ni", CandidateSource::Cloud, 100, 102)];
        assert_eq!(apply_source_budget(CandidateSource::Cloud, few).len(), 1);

        // Over-budget output is truncated to the exact budget.
        let many: Vec<Candidate> = (0..40)
            .map(|index| {
                candidate(
                    index,
                    &format!("raw{index}"),
                    CandidateSource::RawPinyin,
                    0,
                    3,
                )
            })
            .collect();
        assert_eq!(
            apply_source_budget(CandidateSource::RawPinyin, many).len(),
            RAW_PINYIN_BUDGET
        );
    }

    #[test]
    fn collect_recall_enforces_budgets_and_reports_empty_sources() {
        let raw: Vec<Candidate> = (0..50)
            .map(|index| {
                candidate(
                    index,
                    &format!("r{index}"),
                    CandidateSource::RawPinyin,
                    0,
                    2,
                )
            })
            .collect();
        let graph: Vec<Candidate> = (0..80)
            .map(|index| {
                candidate(
                    index + 100,
                    &format!("g{index}"),
                    CandidateSource::PinyinWordGraph,
                    0,
                    2,
                )
            })
            .collect();
        let outcome = collect_recall_batch(vec![
            (CandidateSource::RawPinyin, raw),
            (CandidateSource::PinyinWordGraph, graph),
        ]);

        assert_eq!(
            outcome
                .stats
                .source(CandidateSource::RawPinyin)
                .unwrap()
                .emitted,
            32
        );
        assert_eq!(
            outcome
                .stats
                .source(CandidateSource::PinyinWordGraph)
                .unwrap()
                .emitted,
            64
        );
        assert_eq!(outcome.candidates.len(), 96);
        assert_eq!(outcome.stats.total_emitted, 96);
        assert_eq!(outcome.stats.total_retained, 96);

        // Sources that did not run still appear with zeroed stats (no NaN).
        let cloud = outcome.stats.source(CandidateSource::Cloud).unwrap();
        assert_eq!(cloud.emitted, 0);
        assert_eq!(cloud.retained, 0);
        assert_eq!(cloud.exclusive_hit_rate(), 0.0);
        assert_eq!(cloud.duplicate_rate(), 0.0);
        assert_eq!(cloud.budget_utilization(), 0.0);
        assert_eq!(outcome.stats.per_source.len(), 10);
    }

    #[test]
    fn exclusive_hit_rate_and_duplicate_rate_are_reported_per_source() {
        // RawPinyin produces "wo" (0..2) and "wo" again; UserLexicon also
        // produces "wo" for the same consumed range. HistoryPhrase produces a
        // unique candidate.
        let raw = vec![
            candidate(1, "wo", CandidateSource::RawPinyin, 0, 2),
            candidate(2, "wo", CandidateSource::RawPinyin, 0, 2),
            candidate(3, "women", CandidateSource::RawPinyin, 0, 5),
        ];
        let user = vec![candidate(4, "wo", CandidateSource::UserLexicon, 0, 2)];
        let history = vec![candidate(5, "wo", CandidateSource::HistoryPhrase, 0, 2)];
        let outcome = collect_recall_batch(vec![
            (CandidateSource::RawPinyin, raw),
            (CandidateSource::UserLexicon, user),
            (CandidateSource::HistoryPhrase, history),
        ]);

        let raw_stat = outcome.stats.source(CandidateSource::RawPinyin).unwrap();
        // 3 emitted: one internal exact duplicate, "women" is exclusive, and
        // the retained "wo" overlaps UserLexicon/HistoryPhrase.
        assert_eq!(raw_stat.emitted, 3);
        assert_eq!(raw_stat.retained, 2);
        assert_eq!(raw_stat.internal_duplicates, 1);
        assert_eq!(raw_stat.exclusive_hits, 1);
        assert_eq!(raw_stat.duplicate_hits, 1);
        assert!((raw_stat.exclusive_hit_rate() - 1.0 / 3.0).abs() < 1e-6);
        assert!((raw_stat.duplicate_rate() - 2.0 / 3.0).abs() < 1e-6);

        let user_stat = outcome.stats.source(CandidateSource::UserLexicon).unwrap();
        assert_eq!(user_stat.exclusive_hits, 0);
        assert_eq!(user_stat.duplicate_hits, 1);
        assert_eq!(user_stat.duplicate_rate(), 1.0);
        assert_eq!(user_stat.exclusive_hit_rate(), 0.0);

        // All three sources keep their own "wo" candidate; different sources
        // are never collapsed into one candidate.
        let wo_count = outcome
            .candidates
            .iter()
            .filter(|candidate| candidate.text == "wo")
            .count();
        assert_eq!(wo_count, 3);
    }

    #[test]
    fn same_text_with_different_consumed_range_is_not_a_cross_source_duplicate() {
        let raw = vec![candidate(1, "ni", CandidateSource::RawPinyin, 0, 2)];
        let user = vec![candidate(2, "ni", CandidateSource::UserLexicon, 0, 1)];
        let outcome = collect_recall_batch(vec![
            (CandidateSource::RawPinyin, raw),
            (CandidateSource::UserLexicon, user),
        ]);
        let raw_stat = outcome.stats.source(CandidateSource::RawPinyin).unwrap();
        let user_stat = outcome.stats.source(CandidateSource::UserLexicon).unwrap();
        assert_eq!(raw_stat.exclusive_hits, 1);
        assert_eq!(raw_stat.duplicate_hits, 0);
        assert_eq!(user_stat.exclusive_hits, 1);
        assert_eq!(user_stat.duplicate_hits, 0);
        assert_eq!(outcome.candidates.len(), 2);
    }

    #[test]
    fn different_syllable_paths_are_kept_and_not_counted_as_duplicates() {
        let mut first = candidate(1, "xian", CandidateSource::RawPinyin, 0, 4);
        first.syllable_path = Some(SyllablePath::new(vec![SyllableSpan {
            reading: "xian".into(),
            range: InputRange::new(0, 4),
        }]));
        let mut second = candidate(2, "xian", CandidateSource::RawPinyin, 0, 4);
        second.syllable_path = Some(SyllablePath::new(vec![
            SyllableSpan {
                reading: "xi".into(),
                range: InputRange::new(0, 2),
            },
            SyllableSpan {
                reading: "an".into(),
                range: InputRange::new(2, 4),
            },
        ]));
        let outcome = collect_recall_batch(vec![(CandidateSource::RawPinyin, vec![first, second])]);
        let stat = outcome.stats.source(CandidateSource::RawPinyin).unwrap();
        assert_eq!(stat.emitted, 2);
        assert_eq!(stat.retained, 2);
        assert_eq!(stat.exclusive_hits, 2);
        assert_eq!(stat.duplicate_hits, 0);
        assert_eq!(outcome.candidates.len(), 2);
    }

    #[test]
    fn quota_tiers_classify_full_short_and_entity_candidates() {
        // Full consumption of a 6-char input.
        let full = candidate(1, "中文", CandidateSource::PinyinWordGraph, 0, 6);
        assert_eq!(classify_candidate(&full, 6), QuotaTier::FullSentence);

        // Local consumption: short word.
        let short = candidate(2, "中", CandidateSource::PinyinWordGraph, 0, 2);
        assert_eq!(classify_candidate(&short, 6), QuotaTier::ShortLocal);

        // User words and correction sources always belong to tier 3 even when
        // they consume the full input.
        let user = candidate(3, "自定义", CandidateSource::UserLexicon, 0, 6);
        assert_eq!(classify_candidate(&user, 6), QuotaTier::EntityOrCorrection);
        let mixed = candidate(4, "Docker", CandidateSource::MixedScript, 0, 6);
        assert_eq!(classify_candidate(&mixed, 6), QuotaTier::EntityOrCorrection);
        let numeric = candidate(5, "v2.1.0", CandidateSource::NumericSymbol, 0, 6);
        assert_eq!(
            classify_candidate(&numeric, 6),
            QuotaTier::EntityOrCorrection
        );
    }

    #[test]
    fn quota_balance_reserves_slots_for_short_words_and_entities() {
        let mut input = Vec::new();
        // 5 full-sentence candidates.
        for index in 0..5 {
            input.push(candidate(
                index,
                &format!("全句{index}"),
                CandidateSource::PinyinWordGraph,
                0,
                6,
            ));
        }
        // 5 short words.
        for index in 0..5 {
            input.push(candidate(
                100 + index,
                &format!("短{index}"),
                CandidateSource::PinyinWordGraph,
                0,
                2,
            ));
        }
        // 6 entity / user / correction candidates.
        for index in 0..6 {
            let source = if index % 2 == 0 {
                CandidateSource::MixedScript
            } else {
                CandidateSource::UserLexicon
            };
            input.push(candidate(
                200 + index,
                &format!("entity{index}"),
                source,
                0,
                6,
            ));
        }

        let balanced = balance_candidate_quotas(input, 6);
        assert_eq!(balanced.len(), CANDIDATE_BAR_SIZE);

        for candidate in &balanced[0..3] {
            assert_eq!(classify_candidate(candidate, 6), QuotaTier::FullSentence);
        }
        for candidate in &balanced[3..6] {
            assert_eq!(classify_candidate(candidate, 6), QuotaTier::ShortLocal);
        }
        for candidate in &balanced[6..10] {
            assert_eq!(
                classify_candidate(candidate, 6),
                QuotaTier::EntityOrCorrection
            );
        }

        // Relative order inside each tier is preserved.
        assert_eq!(balanced[0].id.0, 0);
        assert_eq!(balanced[1].id.0, 1);
        assert_eq!(balanced[2].id.0, 2);
        assert_eq!(balanced[3].id.0, 100);
        assert_eq!(balanced[4].id.0, 101);
        assert_eq!(balanced[5].id.0, 102);
        assert_eq!(balanced[6].id.0, 200);
        assert_eq!(balanced[9].id.0, 203);
    }

    #[test]
    fn quota_balance_backfills_unused_slots_in_original_order() {
        let input = vec![
            candidate(1, "全句", CandidateSource::PinyinWordGraph, 0, 4),
            candidate(2, "短", CandidateSource::PinyinWordGraph, 0, 2),
            candidate(3, "OpenAI", CandidateSource::MixedScript, 0, 4),
            candidate(4, "全句二", CandidateSource::PinyinWordGraph, 0, 4),
        ];
        let balanced = balance_candidate_quotas(input, 4);
        assert_eq!(balanced.len(), 4);
        // Both full-consumption candidates take the top-tier slots in input
        // order, then the short word and the entity candidate.
        let ids: Vec<u64> = balanced.iter().map(|candidate| candidate.id.0).collect();
        assert_eq!(ids, vec![1, 4, 2, 3]);
    }

    #[test]
    fn quota_balance_truncates_to_ten_and_handles_empty_input() {
        let input: Vec<Candidate> = (0..20)
            .map(|index| {
                candidate(
                    index,
                    &format!("c{index}"),
                    CandidateSource::PinyinWordGraph,
                    0,
                    2,
                )
            })
            .collect();
        let balanced = balance_candidate_quotas(input, 4);
        assert_eq!(balanced.len(), CANDIDATE_BAR_SIZE);
        assert!(balance_candidate_quotas(Vec::new(), 0).is_empty());
    }
}
