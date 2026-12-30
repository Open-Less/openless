//! Offline replay and on-device benchmark framework (plan §8.2–8.4, §15,
//! Appendix D.3).
//!
//! The framework is deliberately host-agnostic and dependency-free:
//!
//! * [`ReplayCase`] describes one offline replay vector (typed input, accepted
//!   target texts, field kind and optional session snapshot); [`evaluate_replay`]
//!   scores precomputed ranked candidate lists and [`run_replay`] drives a
//!   decoder closure, measuring per-key latency.
//! * [`HitMetrics`] reports recall rate (`Recall@50` / `Recall@10`, plan §8.4),
//!   `Top-1` / `Top-3` / `Top-5` hit rates, MRR, `NDCG@6` and the target's
//!   first-appearance position; [`LatencyStats`] reports nearest-rank
//!   percentile latency (`p50`/`p90`/`p95`/`p99`) for both the per-key hot path
//!   and candidate refresh.
//! * [`PlatformObservation`] captures the plan Appendix D.3 semantics of one
//!   platform for one vector: input state, ranked candidate texts, candidate
//!   ids, consumed input ranges and commit result. [`compare_platform_observations`]
//!   checks all three platforms for identical semantics and
//!   [`compare_platform_matrix`] groups a multi-vector suite by case id.
//! * [`BenchmarkReport::evaluate_release`] compares the aggregate report with
//!   the plan §15 release thresholds.
//!
//! Text-bearing types redact their contents from `Debug` output.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Instant;

use crate::commit::{CommitRevision, WriteConfirmation};
use crate::protocol::{Candidate, CandidateId, FieldKind, InputRange, SessionId};

/// `Top-K` hit-rate cutoffs required by the plan (§8.4, §15).
pub const TOP_K_CUTOFFS: [usize; 3] = [1, 3, 5];
/// Recall cutoffs evaluated by the offline replay (plan §8.4).
pub const RECALL_CUTOFFS: [usize; 2] = [10, 50];
/// NDCG cutoff (plan §8.4: `NDCG@6`).
pub const NDCG_CUTOFF: usize = 6;

/// Release threshold for `Recall@50` (plan §15: ≥ 98%).
pub const RELEASE_RECALL_AT_50: f32 = 0.98;
/// Release threshold for per-key hot-state P95 latency in milliseconds (§15).
pub const RELEASE_KEY_P95_MS: f32 = 12.0;
/// Release threshold for candidate-refresh P95 latency in milliseconds (§15).
pub const RELEASE_CANDIDATE_REFRESH_P95_MS: f32 = 8.0;
/// Release threshold for three-platform consistency rate (§15: 100%).
pub const RELEASE_PLATFORM_CONSISTENCY: f32 = 1.0;

/// Platform whose semantics are compared (plan Appendix D.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    Android,
    HarmonyOS,
    Ios,
}

impl Platform {
    /// All three platforms in canonical comparison order.
    pub const ALL: [Self; 3] = [Self::Android, Self::HarmonyOS, Self::Ios];

    /// Stable platform name for reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::HarmonyOS => "harmonyos",
            Self::Ios => "ios",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Android => 0,
            Self::HarmonyOS => 1,
            Self::Ios => 2,
        }
    }
}

/// One offline replay vector (plan §8.3).
///
/// `accepted_targets` holds every spelling accepted as the target for this
/// vector (usually one word or sentence); a hit is an exact candidate text
/// match against any accepted target.
#[derive(Clone, PartialEq, Eq)]
pub struct ReplayCase {
    /// Stable vector identifier used to align platforms and reports.
    pub case_id: u64,
    /// Typed pinyin / raw input that produced the candidate list.
    pub input: String,
    /// Target texts accepted as a hit for this vector.
    pub accepted_targets: Vec<String>,
    /// Field classification the vector was produced under (plan §7.2).
    pub field_kind: FieldKind,
    /// Optional session snapshot the vector was produced under.
    pub session: Option<SessionId>,
}

impl ReplayCase {
    /// Creates a vector with a single accepted target.
    pub fn new(case_id: u64, input: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            case_id,
            input: input.into(),
            accepted_targets: vec![target.into()],
            field_kind: FieldKind::Normal,
            session: None,
        }
    }

    /// Replaces the accepted target list (for aliases / alternatives).
    pub fn with_targets<T: Into<String>>(mut self, targets: impl IntoIterator<Item = T>) -> Self {
        self.accepted_targets = targets.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the field classification of the vector.
    pub fn with_field_kind(mut self, field_kind: FieldKind) -> Self {
        self.field_kind = field_kind;
        self
    }

    /// Attaches the session snapshot the vector was produced under.
    pub fn with_session(mut self, session: SessionId) -> Self {
        self.session = Some(session);
        self
    }

    /// `true` when `text` is one of the accepted target texts.
    pub fn matches(&self, text: &str) -> bool {
        self.accepted_targets.iter().any(|target| target == text)
    }

    /// Zero-based rank of the first candidate hitting an accepted target.
    pub fn first_hit_index(&self, candidates: &[Candidate]) -> Option<usize> {
        candidates
            .iter()
            .position(|candidate| self.matches(&candidate.text))
    }
}

impl fmt::Debug for ReplayCase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplayCase")
            .field("case_id", &self.case_id)
            .field("input_len", &self.input.chars().count())
            .field("target_count", &self.accepted_targets.len())
            .field("field_kind", &self.field_kind)
            .field("session", &self.session)
            .finish()
    }
}

/// Ranked candidate list and measured latency for one replay vector.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayOutput {
    /// Ranked candidates in display order.
    pub candidates: Vec<Candidate>,
    /// Per-key decode latency in nanoseconds.
    pub latency_ns: u64,
}

/// Producer of ranked candidates for offline replay.
pub trait ReplayDecoder {
    /// Decodes one replay vector into ranked candidates.
    fn decode(&mut self, case: &ReplayCase) -> Vec<Candidate>;
}

impl<F> ReplayDecoder for F
where
    F: FnMut(&ReplayCase) -> Vec<Candidate>,
{
    fn decode(&mut self, case: &ReplayCase) -> Vec<Candidate> {
        self(case)
    }
}

/// Score of one replay vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaseScore {
    /// Vector identifier.
    pub case_id: u64,
    /// One-based rank of the first hit, or `None` when the target is absent.
    pub first_hit_position: Option<usize>,
    /// Target appeared at rank 1.
    pub top1: bool,
    /// Target appeared within the first 3 candidates.
    pub top3: bool,
    /// Target appeared within the first 5 candidates.
    pub top5: bool,
    /// Target appeared within the first 10 candidates.
    pub recall_at_10: bool,
    /// Target appeared within the first 50 candidates.
    pub recall_at_50: bool,
    /// Reciprocal rank (`0.0` on a miss).
    pub mrr: f32,
    /// `NDCG@6` with one relevant item (`0.0` on a miss or beyond rank 6).
    pub ndcg_at_6: f32,
}

impl CaseScore {
    fn from_hit(case_id: u64, first_hit_index: Option<usize>) -> Self {
        let Some(index) = first_hit_index else {
            return Self {
                case_id,
                first_hit_position: None,
                top1: false,
                top3: false,
                top5: false,
                recall_at_10: false,
                recall_at_50: false,
                mrr: 0.0,
                ndcg_at_6: 0.0,
            };
        };
        let position = index + 1;
        let ndcg_at_6 = if position <= NDCG_CUTOFF {
            1.0 / (position as f32 + 1.0).log2()
        } else {
            0.0
        };
        Self {
            case_id,
            first_hit_position: Some(position),
            top1: position <= TOP_K_CUTOFFS[0],
            top3: position <= TOP_K_CUTOFFS[1],
            top5: position <= TOP_K_CUTOFFS[2],
            recall_at_10: position <= RECALL_CUTOFFS[0],
            recall_at_50: position <= RECALL_CUTOFFS[1],
            mrr: 1.0 / position as f32,
            ndcg_at_6,
        }
    }
}

/// Aggregate replay hit metrics (plan §8.4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HitMetrics {
    /// Number of evaluated vectors.
    pub total_cases: usize,
    /// Vectors whose target appeared at rank 1.
    pub top1_hits: usize,
    /// Vectors whose target appeared within rank 3.
    pub top3_hits: usize,
    /// Vectors whose target appeared within rank 5.
    pub top5_hits: usize,
    /// Vectors whose target appeared within rank 10.
    pub recall_at_10_hits: usize,
    /// Vectors whose target appeared within rank 50.
    pub recall_at_50_hits: usize,
    /// Sum of reciprocal ranks over all vectors.
    pub mrr_sum: f32,
    /// Sum of `NDCG@6` over all vectors.
    pub ndcg_at_6_sum: f32,
    /// Sum of one-based first-hit ranks over hit vectors.
    pub first_hit_position_sum: u64,
    /// Number of vectors with a hit.
    pub first_hit_count: usize,
}

impl HitMetrics {
    /// Aggregates per-vector scores into replay metrics.
    pub fn from_scores(scores: &[CaseScore]) -> Self {
        let mut metrics = Self {
            total_cases: scores.len(),
            ..Self::default()
        };
        for score in scores {
            if score.top1 {
                metrics.top1_hits += 1;
            }
            if score.top3 {
                metrics.top3_hits += 1;
            }
            if score.top5 {
                metrics.top5_hits += 1;
            }
            if score.recall_at_10 {
                metrics.recall_at_10_hits += 1;
            }
            if score.recall_at_50 {
                metrics.recall_at_50_hits += 1;
            }
            metrics.mrr_sum += score.mrr;
            metrics.ndcg_at_6_sum += score.ndcg_at_6;
            if let Some(position) = score.first_hit_position {
                metrics.first_hit_count += 1;
                metrics.first_hit_position_sum += position as u64;
            }
        }
        metrics
    }

    /// `Top-1` hit rate.
    pub fn top1_rate(&self) -> f32 {
        rate(self.top1_hits, self.total_cases)
    }

    /// `Top-3` hit rate.
    pub fn top3_rate(&self) -> f32 {
        rate(self.top3_hits, self.total_cases)
    }

    /// `Top-5` hit rate.
    pub fn top5_rate(&self) -> f32 {
        rate(self.top5_hits, self.total_cases)
    }

    /// `Recall@10` rate.
    pub fn recall_at_10_rate(&self) -> f32 {
        rate(self.recall_at_10_hits, self.total_cases)
    }

    /// `Recall@50` rate — the headline recall rate used by plan §15.
    pub fn recall_at_50_rate(&self) -> f32 {
        rate(self.recall_at_50_hits, self.total_cases)
    }

    /// Overall recall rate (`Recall@50`).
    pub fn recall_rate(&self) -> f32 {
        self.recall_at_50_rate()
    }

    /// Mean reciprocal rank over all vectors.
    pub fn mrr(&self) -> f32 {
        if self.total_cases == 0 {
            0.0
        } else {
            self.mrr_sum / self.total_cases as f32
        }
    }

    /// Mean `NDCG@6` over all vectors.
    pub fn ndcg_at_6(&self) -> f32 {
        if self.total_cases == 0 {
            0.0
        } else {
            self.ndcg_at_6_sum / self.total_cases as f32
        }
    }

    /// Mean one-based first-hit rank, or `None` when nothing hit.
    pub fn mean_first_hit_position(&self) -> Option<f32> {
        if self.first_hit_count == 0 {
            None
        } else {
            Some(self.first_hit_position_sum as f32 / self.first_hit_count as f32)
        }
    }
}

fn rate(hits: usize, total: usize) -> f32 {
    if total == 0 {
        0.0
    } else {
        hits as f32 / total as f32
    }
}

/// Latency percentile summary (nanoseconds; plan §15 latency gates).
///
/// Percentiles use the nearest-rank method on ascending sorted samples:
/// `index = ceil(percentile * n / 100) - 1` clamped to the sample bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LatencyStats {
    /// Number of latency samples.
    pub samples: usize,
    /// Fastest sample.
    pub min_ns: Option<u64>,
    /// Slowest sample.
    pub max_ns: Option<u64>,
    /// Arithmetic mean in nanoseconds.
    pub mean_ns: f32,
    /// 50th percentile (nearest rank).
    pub p50_ns: Option<u64>,
    /// 90th percentile (nearest rank).
    pub p90_ns: Option<u64>,
    /// 95th percentile (nearest rank).
    pub p95_ns: Option<u64>,
    /// 99th percentile (nearest rank).
    pub p99_ns: Option<u64>,
}

impl LatencyStats {
    /// Computes latency statistics from unordered nanosecond samples.
    pub fn from_samples(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let sum: u128 = sorted.iter().map(|&sample| sample as u128).sum();
        let mean_ns = (sum as f64 / sorted.len() as f64) as f32;
        Self {
            samples: sorted.len(),
            min_ns: sorted.first().copied(),
            max_ns: sorted.last().copied(),
            mean_ns,
            p50_ns: percentile_sorted_ns(&sorted, 50.0),
            p90_ns: percentile_sorted_ns(&sorted, 90.0),
            p95_ns: percentile_sorted_ns(&sorted, 95.0),
            p99_ns: percentile_sorted_ns(&sorted, 99.0),
        }
    }

    /// `p50` in milliseconds.
    pub fn p50_ms(&self) -> Option<f32> {
        self.p50_ns.map(ns_to_ms)
    }

    /// `p95` in milliseconds.
    pub fn p95_ms(&self) -> Option<f32> {
        self.p95_ns.map(ns_to_ms)
    }

    /// `p99` in milliseconds.
    pub fn p99_ms(&self) -> Option<f32> {
        self.p99_ns.map(ns_to_ms)
    }
}

/// Converts nanoseconds to milliseconds.
pub fn ns_to_ms(ns: u64) -> f32 {
    (ns as f64 / 1_000_000.0) as f32
}

/// Nearest-rank percentile over unordered samples.
pub fn percentile_ns(samples: &[u64], percentile: f32) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    percentile_sorted_ns(&sorted, percentile)
}

fn percentile_sorted_ns(sorted: &[u64], percentile: f32) -> Option<u64> {
    let last = sorted.len().checked_sub(1)?;
    let clamped = f64::from(percentile.clamp(0.0, 100.0));
    let rank = (clamped * sorted.len() as f64 / 100.0).ceil() as usize;
    let index = rank.saturating_sub(1).min(last);
    sorted.get(index).copied()
}

/// Result of an offline replay run.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayReport {
    /// Aggregate hit metrics.
    pub metrics: HitMetrics,
    /// Per-key decode latency percentiles.
    pub latency: LatencyStats,
    /// Per-vector scores in input order.
    pub cases: Vec<CaseScore>,
}

impl ReplayReport {
    /// Number of vectors evaluated.
    pub fn evaluated_cases(&self) -> usize {
        self.metrics.total_cases
    }
}

/// Scores precomputed ranked candidate lists against replay vectors.
///
/// Missing outputs are treated as empty candidate lists (a miss) while extra
/// outputs are ignored; latency statistics use the paired outputs only.
pub fn evaluate_replay(cases: &[ReplayCase], outputs: &[ReplayOutput]) -> ReplayReport {
    let mut scores = Vec::with_capacity(cases.len());
    let mut latencies = Vec::with_capacity(cases.len());
    for (index, case) in cases.iter().enumerate() {
        let candidates = outputs
            .get(index)
            .map(|output| output.candidates.as_slice())
            .unwrap_or(&[]);
        let hit = case.first_hit_index(candidates);
        scores.push(CaseScore::from_hit(case.case_id, hit));
        if let Some(output) = outputs.get(index) {
            latencies.push(output.latency_ns);
        }
    }
    let metrics = HitMetrics::from_scores(&scores);
    let latency = LatencyStats::from_samples(&latencies);
    ReplayReport {
        metrics,
        latency,
        cases: scores,
    }
}

/// Runs a decoder over replay vectors, measuring per-key latency.
pub fn run_replay<D: ReplayDecoder>(cases: &[ReplayCase], decoder: &mut D) -> ReplayReport {
    let mut outputs = Vec::with_capacity(cases.len());
    for case in cases {
        let start = Instant::now();
        let candidates = decoder.decode(case);
        let elapsed = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        outputs.push(ReplayOutput {
            candidates,
            latency_ns: elapsed,
        });
    }
    evaluate_replay(cases, &outputs)
}

/// Candidate projection used for cross-platform semantic comparison.
#[derive(Clone, PartialEq, Eq)]
pub struct PlatformCandidate {
    /// Stable candidate id.
    pub id: CandidateId,
    /// Candidate display text.
    pub text: String,
    /// Input range consumed by the candidate.
    pub consumed_input: InputRange,
}

impl PlatformCandidate {
    /// Projects a backend candidate into the comparison form.
    pub fn from_candidate(candidate: &Candidate) -> Self {
        Self {
            id: candidate.id,
            text: candidate.text.clone(),
            consumed_input: candidate.consumed_input,
        }
    }
}

impl fmt::Debug for PlatformCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformCandidate")
            .field("id", &self.id)
            .field("text_len", &self.text.chars().count())
            .field("consumed_input", &self.consumed_input)
            .finish()
    }
}

/// Canonical commit result captured for cross-platform comparison.
#[derive(Clone, PartialEq, Eq)]
pub enum CommitOutcomeSignature {
    /// No commit was requested for the vector.
    None,
    /// A candidate commit was confirmed as applied.
    Confirmed {
        revision: CommitRevision,
        text: String,
        replaced: String,
    },
    /// An undo write was confirmed as applied.
    Undone {
        revision: CommitRevision,
        target: CommitRevision,
        restored_text: String,
    },
    /// The editor reported the write was not applied.
    NotApplied { revision: CommitRevision },
    /// The editor reported an unknown outcome.
    OutcomeUnknown { revision: CommitRevision },
}

impl CommitOutcomeSignature {
    /// Projects a confirmed write from the commit layer into a signature.
    pub fn from_confirmation(confirmation: &WriteConfirmation) -> Self {
        match confirmation {
            WriteConfirmation::Commit(commit) => Self::Confirmed {
                revision: commit.revision,
                text: commit.text.clone(),
                replaced: commit.replaced.clone(),
            },
            WriteConfirmation::Undo(undo) => Self::Undone {
                revision: undo.undo_revision,
                target: undo.target_revision,
                restored_text: undo.restored_text.clone(),
            },
        }
    }
}

impl fmt::Debug for CommitOutcomeSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Confirmed {
                revision,
                text,
                replaced,
            } => f
                .debug_struct("Confirmed")
                .field("revision", revision)
                .field("text_len", &text.chars().count())
                .field("replaced_len", &replaced.chars().count())
                .finish(),
            Self::Undone {
                revision,
                target,
                restored_text,
            } => f
                .debug_struct("Undone")
                .field("revision", revision)
                .field("target", target)
                .field("restored_len", &restored_text.chars().count())
                .finish(),
            Self::NotApplied { revision } => f
                .debug_struct("NotApplied")
                .field("revision", revision)
                .finish(),
            Self::OutcomeUnknown { revision } => f
                .debug_struct("OutcomeUnknown")
                .field("revision", revision)
                .finish(),
        }
    }
}

/// One platform's captured semantics for one vector (plan Appendix D.3).
#[derive(Clone, PartialEq, Eq)]
pub struct PlatformObservation {
    /// Platform that produced the observation.
    pub platform: Platform,
    /// Replay vector identifier.
    pub case_id: u64,
    /// Canonical input state (session + composition + raw input) digest.
    pub input_state: String,
    /// Ranked candidates in display order.
    pub candidates: Vec<PlatformCandidate>,
    /// Commit result produced for the vector.
    pub commit_result: CommitOutcomeSignature,
}

impl PlatformObservation {
    /// Builds an observation from pre-projected parts.
    pub fn new(
        platform: Platform,
        case_id: u64,
        input_state: impl Into<String>,
        candidates: Vec<PlatformCandidate>,
        commit_result: CommitOutcomeSignature,
    ) -> Self {
        Self {
            platform,
            case_id,
            input_state: input_state.into(),
            candidates,
            commit_result,
        }
    }

    /// Builds an observation from backend candidates.
    pub fn from_candidates(
        platform: Platform,
        case_id: u64,
        input_state: impl Into<String>,
        candidates: &[Candidate],
        commit_result: CommitOutcomeSignature,
    ) -> Self {
        let projected = candidates
            .iter()
            .map(PlatformCandidate::from_candidate)
            .collect();
        Self::new(platform, case_id, input_state, projected, commit_result)
    }
}

impl fmt::Debug for PlatformObservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformObservation")
            .field("platform", &self.platform)
            .field("case_id", &self.case_id)
            .field("input_state_len", &self.input_state.chars().count())
            .field("candidates", &self.candidates)
            .field("commit_result", &self.commit_result)
            .finish()
    }
}

/// Semantic dimension compared across platforms (plan Appendix D.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsistencyField {
    /// The vector identifier differs between platforms.
    CaseId,
    /// Input state differs.
    InputState,
    /// The candidate text multiset differs.
    CandidateTextSet,
    /// The candidate id set differs.
    CandidateIds,
    /// The ranked `(id, text)` order differs.
    RankingOrder,
    /// The consumed input range bound to a candidate id differs.
    ConsumedRanges,
    /// The commit result differs.
    CommitResult,
    /// A required platform produced no observation.
    MissingPlatform,
    /// A platform produced more than one observation for the same vector.
    DuplicatePlatform,
}

/// One detected cross-platform inconsistency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformMismatch {
    /// Vector the mismatch occurred on.
    pub case_id: u64,
    /// Compared semantic dimension.
    pub field: ConsistencyField,
    /// Reference platform (baseline observation).
    pub reference: Platform,
    /// Platform that differed from the reference.
    pub other: Platform,
    /// Text-free diagnostic detail.
    pub detail: String,
}

/// Result of comparing all provided platform observations for one vector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsistencyReport {
    /// Vector identifier.
    pub case_id: u64,
    /// Platforms that provided an observation, in canonical order.
    pub platforms_present: Vec<Platform>,
    /// Platforms missing for a complete three-platform comparison.
    pub missing_platforms: Vec<Platform>,
    /// `true` only when all three platforms agree on every dimension.
    pub consistent: bool,
    /// Detected mismatches.
    pub mismatches: Vec<PlatformMismatch>,
}

/// Compares platform observations of one vector for identical semantics.
///
/// The first available platform in canonical order is the reference; every
/// other platform is compared against it on input state, candidate text set,
/// candidate id set, ranked order, consumed ranges and commit result. A
/// missing or duplicated platform is reported and makes the vector
/// inconsistent.
pub fn compare_platform_observations(observations: &[PlatformObservation]) -> ConsistencyReport {
    let refs: Vec<&PlatformObservation> = observations.iter().collect();
    compare_platform_refs(&refs)
}

/// Compares a multi-vector suite grouped by `case_id`.
pub fn compare_platform_matrix(observations: &[PlatformObservation]) -> Vec<ConsistencyReport> {
    let mut groups: BTreeMap<u64, Vec<&PlatformObservation>> = BTreeMap::new();
    for observation in observations {
        groups
            .entry(observation.case_id)
            .or_default()
            .push(observation);
    }
    groups
        .values()
        .map(|group| compare_platform_refs(group))
        .collect()
}

fn compare_platform_refs(observations: &[&PlatformObservation]) -> ConsistencyReport {
    let case_id = observations.first().map(|obs| obs.case_id).unwrap_or(0);
    let mut mismatches = Vec::new();
    let mut slots: [Option<&PlatformObservation>; 3] = [None; 3];
    for observation in observations {
        let index = observation.platform.index();
        if let Some(existing) = slots[index] {
            mismatches.push(PlatformMismatch {
                case_id,
                field: ConsistencyField::DuplicatePlatform,
                reference: existing.platform,
                other: observation.platform,
                detail: "duplicate platform observation ignored".into(),
            });
        } else {
            slots[index] = Some(observation);
        }
    }
    let present: Vec<&PlatformObservation> = slots.iter().filter_map(|slot| *slot).collect();
    let platforms_present: Vec<Platform> = present.iter().map(|obs| obs.platform).collect();
    let missing_platforms: Vec<Platform> = Platform::ALL
        .iter()
        .copied()
        .filter(|platform| !platforms_present.contains(platform))
        .collect();

    if let Some(reference) = present.first() {
        for other in present.iter().skip(1) {
            compare_platform_pair(reference, other, case_id, &mut mismatches);
        }
        for missing in &missing_platforms {
            mismatches.push(PlatformMismatch {
                case_id,
                field: ConsistencyField::MissingPlatform,
                reference: reference.platform,
                other: *missing,
                detail: "platform observation is missing".into(),
            });
        }
    }

    let consistent = present.len() == Platform::ALL.len()
        && missing_platforms.is_empty()
        && mismatches.is_empty();
    ConsistencyReport {
        case_id,
        platforms_present,
        missing_platforms,
        consistent,
        mismatches,
    }
}

fn compare_platform_pair(
    reference: &PlatformObservation,
    other: &PlatformObservation,
    case_id: u64,
    mismatches: &mut Vec<PlatformMismatch>,
) {
    let mut push = |field: ConsistencyField, detail: String| {
        mismatches.push(PlatformMismatch {
            case_id,
            field,
            reference: reference.platform,
            other: other.platform,
            detail,
        });
    };

    if reference.case_id != other.case_id {
        push(
            ConsistencyField::CaseId,
            format!("case id {} vs {}", reference.case_id, other.case_id),
        );
    }
    if reference.input_state != other.input_state {
        push(ConsistencyField::InputState, "input state differs".into());
    }

    let ref_texts = sorted_texts(&reference.candidates);
    let other_texts = sorted_texts(&other.candidates);
    if ref_texts != other_texts {
        push(
            ConsistencyField::CandidateTextSet,
            format!(
                "candidate text multiset differs ({} vs {} entries)",
                ref_texts.len(),
                other_texts.len()
            ),
        );
    }

    let ref_ids = sorted_ids(&reference.candidates);
    let other_ids = sorted_ids(&other.candidates);
    if ref_ids != other_ids {
        push(
            ConsistencyField::CandidateIds,
            format!(
                "candidate id set differs ({} vs {} entries)",
                ref_ids.len(),
                other_ids.len()
            ),
        );
    }

    let ref_order: Vec<(u64, &str)> = reference
        .candidates
        .iter()
        .map(|candidate| (candidate.id.0, candidate.text.as_str()))
        .collect();
    let other_order: Vec<(u64, &str)> = other
        .candidates
        .iter()
        .map(|candidate| (candidate.id.0, candidate.text.as_str()))
        .collect();
    if ref_order != other_order {
        let rank = ref_order
            .iter()
            .zip(other_order.iter())
            .position(|(left, right)| left != right)
            .unwrap_or_else(|| ref_order.len().min(other_order.len()));
        push(
            ConsistencyField::RankingOrder,
            format!("ranked (id, text) order differs at rank {}", rank + 1),
        );
    }

    let ref_ranges = sorted_ranges(&reference.candidates);
    let other_ranges = sorted_ranges(&other.candidates);
    if ref_ranges != other_ranges {
        push(
            ConsistencyField::ConsumedRanges,
            "consumed input ranges differ".into(),
        );
    }

    if reference.commit_result != other.commit_result {
        push(
            ConsistencyField::CommitResult,
            describe_commit_difference(&reference.commit_result, &other.commit_result),
        );
    }
}

fn sorted_texts(candidates: &[PlatformCandidate]) -> Vec<&str> {
    let mut texts: Vec<&str> = candidates
        .iter()
        .map(|candidate| candidate.text.as_str())
        .collect();
    texts.sort_unstable();
    texts
}

fn sorted_ids(candidates: &[PlatformCandidate]) -> Vec<u64> {
    let mut ids: Vec<u64> = candidates.iter().map(|candidate| candidate.id.0).collect();
    ids.sort_unstable();
    ids
}

fn sorted_ranges(candidates: &[PlatformCandidate]) -> Vec<(u64, u32, u32)> {
    let mut ranges: Vec<(u64, u32, u32)> = candidates
        .iter()
        .map(|candidate| {
            (
                candidate.id.0,
                candidate.consumed_input.start,
                candidate.consumed_input.end,
            )
        })
        .collect();
    ranges.sort_unstable();
    ranges
}

fn describe_commit_difference(
    reference: &CommitOutcomeSignature,
    other: &CommitOutcomeSignature,
) -> String {
    if commit_kind_tag(reference) != commit_kind_tag(other) {
        "commit outcome kind differs".into()
    } else {
        "commit outcome details differ".into()
    }
}

fn commit_kind_tag(signature: &CommitOutcomeSignature) -> u8 {
    match signature {
        CommitOutcomeSignature::None => 0,
        CommitOutcomeSignature::Confirmed { .. } => 1,
        CommitOutcomeSignature::Undone { .. } => 2,
        CommitOutcomeSignature::NotApplied { .. } => 3,
        CommitOutcomeSignature::OutcomeUnknown { .. } => 4,
    }
}

/// Aggregate three-platform consistency across a vector suite (plan §15).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ConsistencySummary {
    /// Number of compared vectors.
    pub vectors: usize,
    /// Vectors where all three platforms matched on every dimension.
    pub consistent_vectors: usize,
    /// Total mismatches across all vectors.
    pub total_mismatches: usize,
    /// `consistent_vectors / vectors` (`0.0` when no vectors).
    pub consistency_rate: f32,
}

/// Summarizes per-vector consistency reports into the release metric.
pub fn summarize_consistency(reports: &[ConsistencyReport]) -> ConsistencySummary {
    let vectors = reports.len();
    let consistent_vectors = reports.iter().filter(|report| report.consistent).count();
    let total_mismatches = reports.iter().map(|report| report.mismatches.len()).sum();
    let consistency_rate = rate(consistent_vectors, vectors);
    ConsistencySummary {
        vectors,
        consistent_vectors,
        total_mismatches,
        consistency_rate,
    }
}

/// Combined replay, latency and consistency benchmark result.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchmarkReport {
    /// Offline replay metrics and per-key latency.
    pub replay: ReplayReport,
    /// Per-key hot-state latency samples (plan §15).
    pub key_latency: LatencyStats,
    /// Candidate-refresh latency samples (plan §15).
    pub candidate_refresh_latency: LatencyStats,
    /// Three-platform consistency summary.
    pub consistency: ConsistencySummary,
}

impl BenchmarkReport {
    /// Builds a benchmark report from precomputed parts.
    pub fn new(
        replay: ReplayReport,
        key_latency: LatencyStats,
        candidate_refresh_latency: LatencyStats,
        consistency: ConsistencySummary,
    ) -> Self {
        Self {
            replay,
            key_latency,
            candidate_refresh_latency,
            consistency,
        }
    }

    /// Builds a benchmark report from raw latency samples and reports.
    pub fn from_samples(
        replay: ReplayReport,
        key_samples_ns: &[u64],
        refresh_samples_ns: &[u64],
        consistency_reports: &[ConsistencyReport],
    ) -> Self {
        Self::new(
            replay,
            LatencyStats::from_samples(key_samples_ns),
            LatencyStats::from_samples(refresh_samples_ns),
            summarize_consistency(consistency_reports),
        )
    }

    /// Checks the report against release thresholds (plan §15).
    ///
    /// Missing latency samples fail the corresponding latency gate because a
    /// release cannot claim a latency budget without measurements.
    pub fn evaluate_release(&self, thresholds: &ReleaseThresholds) -> ReleaseGateResult {
        let mut failures = Vec::new();
        let metrics = &self.replay.metrics;

        if let Some(required) = thresholds.min_recall_at_10 {
            check_min(
                &mut failures,
                GateMetric::RecallAt10,
                metrics.recall_at_10_rate(),
                required,
            );
        }
        check_min(
            &mut failures,
            GateMetric::RecallAt50,
            metrics.recall_at_50_rate(),
            thresholds.min_recall_at_50,
        );
        if let Some(required) = thresholds.min_top1 {
            check_min(
                &mut failures,
                GateMetric::Top1,
                metrics.top1_rate(),
                required,
            );
        }
        if let Some(required) = thresholds.min_top3 {
            check_min(
                &mut failures,
                GateMetric::Top3,
                metrics.top3_rate(),
                required,
            );
        }
        if let Some(required) = thresholds.min_top5 {
            check_min(
                &mut failures,
                GateMetric::Top5,
                metrics.top5_rate(),
                required,
            );
        }
        check_max(
            &mut failures,
            GateMetric::KeyP95Ms,
            self.key_latency.p95_ms(),
            thresholds.max_key_p95_ms,
        );
        check_max(
            &mut failures,
            GateMetric::CandidateRefreshP95Ms,
            self.candidate_refresh_latency.p95_ms(),
            thresholds.max_candidate_refresh_p95_ms,
        );
        check_min(
            &mut failures,
            GateMetric::PlatformConsistency,
            self.consistency.consistency_rate,
            thresholds.min_platform_consistency,
        );

        ReleaseGateResult {
            passed: failures.is_empty(),
            failures,
        }
    }
}

fn check_min(failures: &mut Vec<GateFailure>, metric: GateMetric, actual: f32, required: f32) {
    if actual < required {
        failures.push(GateFailure {
            metric,
            actual,
            required,
            at_least: true,
        });
    }
}

fn check_max(failures: &mut Vec<GateFailure>, metric: GateMetric, actual: Option<f32>, limit: f32) {
    let actual = actual.unwrap_or(f32::INFINITY);
    if actual >= limit {
        failures.push(GateFailure {
            metric,
            actual,
            required: limit,
            at_least: false,
        });
    }
}

/// Release thresholds derived from plan §15.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReleaseThresholds {
    /// Optional minimum `Recall@10`.
    pub min_recall_at_10: Option<f32>,
    /// Minimum `Recall@50` (default `0.98`).
    pub min_recall_at_50: f32,
    /// Optional minimum `Top-1` hit rate (baseline comparison).
    pub min_top1: Option<f32>,
    /// Optional minimum `Top-3` hit rate.
    pub min_top3: Option<f32>,
    /// Optional minimum `Top-5` hit rate.
    pub min_top5: Option<f32>,
    /// Maximum per-key hot-state P95 latency in ms (strictly below; default `12.0`).
    pub max_key_p95_ms: f32,
    /// Maximum candidate-refresh P95 latency in ms (default `8.0`).
    pub max_candidate_refresh_p95_ms: f32,
    /// Minimum three-platform consistency rate (default `1.0`).
    pub min_platform_consistency: f32,
}

impl Default for ReleaseThresholds {
    fn default() -> Self {
        Self {
            min_recall_at_10: None,
            min_recall_at_50: RELEASE_RECALL_AT_50,
            min_top1: None,
            min_top3: None,
            min_top5: None,
            max_key_p95_ms: RELEASE_KEY_P95_MS,
            max_candidate_refresh_p95_ms: RELEASE_CANDIDATE_REFRESH_P95_MS,
            min_platform_consistency: RELEASE_PLATFORM_CONSISTENCY,
        }
    }
}

/// Metric evaluated by the release gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GateMetric {
    RecallAt10,
    RecallAt50,
    Top1,
    Top3,
    Top5,
    KeyP95Ms,
    CandidateRefreshP95Ms,
    PlatformConsistency,
}

/// One failed release threshold.
#[derive(Clone, Debug, PartialEq)]
pub struct GateFailure {
    /// Metric that failed.
    pub metric: GateMetric,
    /// Measured value.
    pub actual: f32,
    /// Required threshold.
    pub required: f32,
    /// `true` when the metric must be `>= required`; `false` when `< required`.
    pub at_least: bool,
}

/// Aggregate release gate result.
#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseGateResult {
    /// `true` when every threshold passed.
    pub passed: bool,
    /// All failed thresholds.
    pub failures: Vec<GateFailure>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit::{CommitTrigger, ConfirmedCommit};

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn candidate(id: u64, text: &str, start: u32, end: u32) -> Candidate {
        Candidate::new(
            CandidateId(id),
            text,
            crate::protocol::CandidateSource::PinyinWordGraph,
            InputRange::new(start, end),
        )
    }

    fn output(candidates: Vec<Candidate>, latency_ns: u64) -> ReplayOutput {
        ReplayOutput {
            candidates,
            latency_ns,
        }
    }

    fn observation(
        platform: Platform,
        case_id: u64,
        input_state: &str,
        candidates: &[Candidate],
    ) -> PlatformObservation {
        PlatformObservation::from_candidates(
            platform,
            case_id,
            input_state,
            candidates,
            CommitOutcomeSignature::Confirmed {
                revision: CommitRevision::new(1),
                text: "中".into(),
                replaced: "zhong".into(),
            },
        )
    }

    #[test]
    fn hit_metrics_report_top_k_recall_mrr_ndcg_and_position() {
        let cases = vec![
            ReplayCase::new(1, "yi", "一"),
            ReplayCase::new(2, "er", "二"),
            ReplayCase::new(3, "san", "三"),
        ];
        let mut third = Vec::new();
        for index in 0..10 {
            third.push(candidate(index + 100, &format!("x{index}"), 0, 3));
        }
        third.push(candidate(200, "三", 0, 3));
        let outputs = vec![
            output(
                vec![candidate(1, "一", 0, 2), candidate(2, "二", 0, 2)],
                1_000_000,
            ),
            output(
                vec![candidate(3, "错", 0, 2), candidate(4, "二", 0, 2)],
                2_000_000,
            ),
            output(third, 3_000_000),
        ];

        let report = evaluate_replay(&cases, &outputs);
        assert_eq!(report.evaluated_cases(), 3);
        assert_eq!(
            report
                .cases
                .iter()
                .map(|score| score.first_hit_position)
                .collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(11)]
        );
        let metrics = report.metrics;
        assert_eq!(metrics.top1_hits, 1);
        assert_eq!(metrics.top3_hits, 2);
        assert_eq!(metrics.top5_hits, 2);
        assert_eq!(metrics.recall_at_10_hits, 2);
        assert_eq!(metrics.recall_at_50_hits, 3);
        approx(metrics.top1_rate(), 1.0 / 3.0);
        approx(metrics.top3_rate(), 2.0 / 3.0);
        approx(metrics.top5_rate(), 2.0 / 3.0);
        approx(metrics.recall_at_10_rate(), 2.0 / 3.0);
        approx(metrics.recall_at_50_rate(), 1.0);
        approx(metrics.recall_rate(), 1.0);
        let expected_mrr = (1.0 + 0.5 + 1.0 / 11.0) / 3.0;
        approx(metrics.mrr(), expected_mrr);
        let expected_ndcg = (1.0 + 1.0 / 3.0_f32.log2()) / 3.0;
        approx(metrics.ndcg_at_6(), expected_ndcg);
        approx(metrics.mean_first_hit_position().unwrap(), 14.0 / 3.0);
        assert_eq!(metrics.first_hit_count, 3);
    }

    #[test]
    fn target_at_rank_51_is_a_miss_for_recall_50() {
        let case = ReplayCase::new(1, "chang", "长");
        let mut candidates = Vec::new();
        for index in 0..50 {
            candidates.push(candidate(index + 1, &format!("f{index}"), 0, 4));
        }
        candidates.push(candidate(99, "长", 0, 4));
        let report = evaluate_replay(&[case], &[output(candidates, 0)]);
        let score = report.cases[0];
        assert_eq!(score.first_hit_position, Some(51));
        assert!(!score.top1 && !score.top3 && !score.top5);
        assert!(!score.recall_at_10 && !score.recall_at_50);
        approx(score.mrr, 1.0 / 51.0);
        assert_eq!(score.ndcg_at_6, 0.0);
        assert_eq!(report.metrics.recall_at_50_hits, 0);
    }

    #[test]
    fn misses_and_empty_replays_have_zero_rates() {
        let case = ReplayCase::new(1, "mi", "密");
        let report = evaluate_replay(std::slice::from_ref(&case), &[output(Vec::new(), 10)]);
        assert_eq!(report.metrics.top1_hits, 0);
        assert_eq!(report.metrics.recall_at_50_hits, 0);
        approx(report.metrics.recall_at_50_rate(), 0.0);
        approx(report.metrics.mrr(), 0.0);
        assert_eq!(report.metrics.mean_first_hit_position(), None);

        let empty = evaluate_replay(&[], &[]);
        assert_eq!(empty.evaluated_cases(), 0);
        assert_eq!(empty.cases.len(), 0);
        assert_eq!(empty.metrics, HitMetrics::default());
        assert_eq!(empty.latency, LatencyStats::default());
        approx(empty.metrics.top1_rate(), 0.0);
    }

    #[test]
    fn latency_stats_use_nearest_rank_percentiles() {
        let samples: Vec<u64> = (1..=100).collect();
        let stats = LatencyStats::from_samples(&samples);
        assert_eq!(stats.samples, 100);
        assert_eq!(stats.min_ns, Some(1));
        assert_eq!(stats.max_ns, Some(100));
        approx(stats.mean_ns, 50.5);
        assert_eq!(stats.p50_ns, Some(50));
        assert_eq!(stats.p90_ns, Some(90));
        assert_eq!(stats.p95_ns, Some(95));
        assert_eq!(stats.p99_ns, Some(99));
        approx(stats.p95_ms().unwrap(), 95e-6);

        let single = LatencyStats::from_samples(&[12_500_000]);
        assert_eq!(single.p50_ns, Some(12_500_000));
        assert_eq!(single.p95_ns, Some(12_500_000));
        assert_eq!(single.p99_ns, Some(12_500_000));
        approx(single.p95_ms().unwrap(), 12.5);

        assert_eq!(LatencyStats::from_samples(&[]), LatencyStats::default());

        let unsorted = LatencyStats::from_samples(&[40, 10, 30, 20]);
        assert_eq!(unsorted.min_ns, Some(10));
        assert_eq!(unsorted.max_ns, Some(40));
        assert_eq!(unsorted.p50_ns, Some(20));
        approx(unsorted.mean_ns, 25.0);
    }

    #[test]
    fn percentile_helper_handles_bounds_and_empty() {
        let samples = [10, 20, 30, 40];
        assert_eq!(percentile_ns(&[], 50.0), None);
        assert_eq!(percentile_ns(&samples, 0.0), Some(10));
        assert_eq!(percentile_ns(&samples, 25.0), Some(10));
        assert_eq!(percentile_ns(&samples, 50.0), Some(20));
        assert_eq!(percentile_ns(&samples, 51.0), Some(30));
        assert_eq!(percentile_ns(&samples, 100.0), Some(40));
        assert_eq!(percentile_ns(&samples, 150.0), Some(40));
    }

    #[test]
    fn run_replay_drives_decoder_and_records_latency() {
        let cases = vec![
            ReplayCase::new(1, "zhong", "中"),
            ReplayCase::new(2, "wen", "文"),
        ];
        let mut seen = Vec::new();
        let mut decoder = |case: &ReplayCase| {
            seen.push(case.case_id);
            let text = case.accepted_targets[0].clone();
            vec![candidate(case.case_id, &text, 0, 1)]
        };
        let report = run_replay(&cases, &mut decoder);
        assert_eq!(seen, vec![1, 2]);
        assert_eq!(report.cases.len(), 2);
        assert_eq!(report.metrics.top1_hits, 2);
        assert_eq!(report.latency.samples, 2);
        approx(report.metrics.top1_rate(), 1.0);
    }

    #[test]
    fn missing_outputs_count_as_misses_and_extra_outputs_are_ignored() {
        let cases = vec![
            ReplayCase::new(1, "yi", "一"),
            ReplayCase::new(2, "er", "二"),
        ];
        let outputs = [
            output(vec![candidate(1, "一", 0, 2)], 500),
            output(vec![candidate(2, "二", 0, 2)], 600),
            output(vec![], 700),
        ];
        let report = evaluate_replay(&cases, &outputs[..1]);
        assert_eq!(report.metrics.total_cases, 2);
        assert_eq!(report.metrics.top1_hits, 1);
        assert_eq!(report.cases[1].first_hit_position, None);
        assert_eq!(report.latency.samples, 1);
        assert_eq!(report.latency.p50_ns, Some(500));
    }

    #[test]
    fn accepted_target_aliases_all_count_as_hits() {
        let case = ReplayCase::new(1, "ta", "他").with_targets(["他", "她"]);
        assert!(case.matches("她"));
        let report = evaluate_replay(&[case], &[output(vec![candidate(1, "她", 0, 2)], 0)]);
        assert_eq!(report.cases[0].first_hit_position, Some(1));
    }

    #[test]
    fn identical_platform_observations_are_consistent() {
        let candidates = vec![candidate(1, "中文", 0, 6), candidate(2, "中", 0, 2)];
        let observations: Vec<PlatformObservation> = Platform::ALL
            .iter()
            .map(|platform| observation(*platform, 7, "state=zhong", &candidates))
            .collect();
        let report = compare_platform_observations(&observations);
        assert!(report.consistent);
        assert_eq!(report.case_id, 7);
        assert_eq!(report.platforms_present, Platform::ALL.to_vec());
        assert!(report.missing_platforms.is_empty());
        assert!(report.mismatches.is_empty());

        let summary = summarize_consistency(&[report]);
        assert_eq!(summary.vectors, 1);
        assert_eq!(summary.consistent_vectors, 1);
        assert_eq!(summary.total_mismatches, 0);
        approx(summary.consistency_rate, 1.0);
    }

    #[test]
    fn missing_and_duplicate_platforms_are_reported() {
        let candidates = vec![candidate(1, "中", 0, 2)];
        let partial = vec![
            observation(Platform::Android, 1, "state", &candidates),
            observation(Platform::Ios, 1, "state", &candidates),
        ];
        let report = compare_platform_observations(&partial);
        assert!(!report.consistent);
        assert_eq!(report.missing_platforms, vec![Platform::HarmonyOS]);
        assert!(report.mismatches.iter().any(|mismatch| mismatch.field
            == ConsistencyField::MissingPlatform
            && mismatch.other == Platform::HarmonyOS));

        let duplicate = vec![
            observation(Platform::Android, 1, "state", &candidates),
            observation(Platform::Android, 1, "state", &candidates),
            observation(Platform::HarmonyOS, 1, "state", &candidates),
            observation(Platform::Ios, 1, "state", &candidates),
        ];
        let report = compare_platform_observations(&duplicate);
        assert!(!report.consistent);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::DuplicatePlatform));
    }

    #[test]
    fn detects_input_state_and_case_id_mismatches() {
        let candidates = vec![candidate(1, "中", 0, 2)];
        let base = observation(Platform::Android, 1, "input=zhong", &candidates);
        let other_state = observation(Platform::HarmonyOS, 1, "input=zhng", &candidates);
        let report = compare_platform_observations(&[base.clone(), other_state]);
        assert!(!report.consistent);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::InputState));
        assert!(!report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CaseId));

        let other_case = observation(Platform::HarmonyOS, 2, "input=zhong", &candidates);
        let report = compare_platform_observations(&[base, other_case]);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CaseId));
    }

    #[test]
    fn detects_ranking_order_while_text_set_and_ids_match() {
        let first = vec![candidate(1, "甲", 0, 2), candidate(2, "乙", 0, 2)];
        let swapped = vec![candidate(2, "乙", 0, 2), candidate(1, "甲", 0, 2)];
        let observations = vec![
            observation(Platform::Android, 1, "s", &first),
            observation(Platform::HarmonyOS, 1, "s", &first),
            observation(Platform::Ios, 1, "s", &swapped),
        ];
        let report = compare_platform_observations(&observations);
        assert!(!report.consistent);
        let fields: Vec<ConsistencyField> = report
            .mismatches
            .iter()
            .map(|mismatch| mismatch.field)
            .collect();
        assert!(fields.contains(&ConsistencyField::RankingOrder));
        assert!(!fields.contains(&ConsistencyField::CandidateTextSet));
        assert!(!fields.contains(&ConsistencyField::CandidateIds));
        assert!(!fields.contains(&ConsistencyField::ConsumedRanges));
    }

    #[test]
    fn detects_candidate_text_and_id_mismatches() {
        let base = vec![candidate(1, "甲", 0, 2), candidate(2, "乙", 0, 2)];
        let different_text = vec![candidate(1, "甲", 0, 2), candidate(2, "丙", 0, 2)];
        let observations = vec![
            observation(Platform::Android, 1, "s", &base),
            observation(Platform::HarmonyOS, 1, "s", &base),
            observation(Platform::Ios, 1, "s", &different_text),
        ];
        let report = compare_platform_observations(&observations);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CandidateTextSet));

        let different_id = vec![candidate(1, "甲", 0, 2), candidate(3, "乙", 0, 2)];
        let observations = vec![
            observation(Platform::Android, 1, "s", &base),
            observation(Platform::HarmonyOS, 1, "s", &base),
            observation(Platform::Ios, 1, "s", &different_id),
        ];
        let report = compare_platform_observations(&observations);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CandidateIds));
    }

    #[test]
    fn detects_consumed_range_and_commit_result_mismatches() {
        let base = vec![candidate(1, "甲", 0, 2)];
        let shifted = vec![candidate(1, "甲", 0, 3)];
        let observations = vec![
            observation(Platform::Android, 1, "s", &base),
            observation(Platform::HarmonyOS, 1, "s", &base),
            observation(Platform::Ios, 1, "s", &shifted),
        ];
        let report = compare_platform_observations(&observations);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::ConsumedRanges));

        let mut changed_commit = observation(Platform::Ios, 1, "s", &base);
        changed_commit.commit_result = CommitOutcomeSignature::NotApplied {
            revision: CommitRevision::new(1),
        };
        let observations = vec![
            observation(Platform::Android, 1, "s", &base),
            observation(Platform::HarmonyOS, 1, "s", &base),
            changed_commit,
        ];
        let report = compare_platform_observations(&observations);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CommitResult
                && mismatch.detail == "commit outcome kind differs"));

        let mut changed_text = observation(Platform::Ios, 1, "s", &base);
        changed_text.commit_result = CommitOutcomeSignature::Confirmed {
            revision: CommitRevision::new(1),
            text: "重".into(),
            replaced: "zhong".into(),
        };
        let observations = vec![
            observation(Platform::Android, 1, "s", &base),
            observation(Platform::HarmonyOS, 1, "s", &base),
            changed_text,
        ];
        let report = compare_platform_observations(&observations);
        assert!(report
            .mismatches
            .iter()
            .any(|mismatch| mismatch.field == ConsistencyField::CommitResult
                && mismatch.detail == "commit outcome details differ"));
    }

    #[test]
    fn compare_platform_matrix_groups_vectors_and_summarizes() {
        let candidates = vec![candidate(1, "中", 0, 2)];
        let mut observations = Vec::new();
        for platform in Platform::ALL {
            observations.push(observation(platform, 2, "ok", &candidates));
        }
        for platform in Platform::ALL {
            let state = if platform == Platform::Ios {
                "bad"
            } else {
                "ok"
            };
            observations.push(observation(platform, 1, state, &candidates));
        }
        let reports = compare_platform_matrix(&observations);
        assert_eq!(
            reports
                .iter()
                .map(|report| report.case_id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(!reports[0].consistent);
        assert!(reports[1].consistent);

        let summary = summarize_consistency(&reports);
        assert_eq!(summary.vectors, 2);
        assert_eq!(summary.consistent_vectors, 1);
        assert_eq!(summary.total_mismatches, 1);
        approx(summary.consistency_rate, 0.5);

        let empty = summarize_consistency(&[]);
        assert_eq!(empty.vectors, 0);
        approx(empty.consistency_rate, 0.0);
    }

    #[test]
    fn commit_outcome_signature_maps_confirmations() {
        let confirmed = WriteConfirmation::Commit(ConfirmedCommit {
            revision: CommitRevision::new(2),
            session: SessionId::INITIAL,
            candidate_id: Some(CandidateId(3)),
            trigger: CommitTrigger::SpaceConfirm,
            text: "秘密".into(),
            replaced: "mimi".into(),
            replace_range: InputRange::new(0, 4),
        });
        let signature = CommitOutcomeSignature::from_confirmation(&confirmed);
        assert_eq!(
            signature,
            CommitOutcomeSignature::Confirmed {
                revision: CommitRevision::new(2),
                text: "秘密".into(),
                replaced: "mimi".into(),
            }
        );
        let debug = format!("{signature:?}");
        assert!(!debug.contains("秘密"));
        assert!(!debug.contains("mimi"));

        let undone = WriteConfirmation::Undo(crate::commit::UndoneCommit {
            undo_revision: CommitRevision::new(3),
            target_revision: CommitRevision::new(2),
            session: SessionId::INITIAL,
            restored_text: "mimi".into(),
            removed_text: "秘密".into(),
            replace_range: InputRange::new(0, 4),
        });
        let signature = CommitOutcomeSignature::from_confirmation(&undone);
        assert_eq!(
            signature,
            CommitOutcomeSignature::Undone {
                revision: CommitRevision::new(3),
                target: CommitRevision::new(2),
                restored_text: "mimi".into(),
            }
        );
        assert!(!format!("{signature:?}").contains("mimi"));
    }

    #[test]
    fn debug_outputs_redact_vector_and_platform_text() {
        let case = ReplayCase::new(1, "secret-input", "秘密目标")
            .with_field_kind(FieldKind::Normal)
            .with_session(SessionId::INITIAL);
        let debug = format!("{case:?}");
        assert!(!debug.contains("secret-input"));
        assert!(!debug.contains("秘密目标"));

        let candidates = vec![candidate(1, "秘密候选", 0, 2)];
        let obs = PlatformObservation::from_candidates(
            Platform::Android,
            1,
            "state=secret-input",
            &candidates,
            CommitOutcomeSignature::Confirmed {
                revision: CommitRevision::new(1),
                text: "秘密提交".into(),
                replaced: "secret-input".into(),
            },
        );
        let debug = format!("{obs:?}");
        assert!(!debug.contains("秘密候选"));
        assert!(!debug.contains("secret-input"));
        assert!(!debug.contains("秘密提交"));
    }

    #[test]
    fn release_gate_passes_complete_report_and_reports_failures() {
        let cases: Vec<ReplayCase> = (0..100u64)
            .map(|index| ReplayCase::new(index, "pin", format!("词{index}")))
            .collect();
        let outputs: Vec<ReplayOutput> = cases
            .iter()
            .map(|case| {
                output(
                    vec![candidate(case.case_id + 1, &case.accepted_targets[0], 0, 3)],
                    1_000_000,
                )
            })
            .collect();
        let replay = evaluate_replay(&cases, &outputs);
        let mut observations = Vec::new();
        let consistent_candidates = vec![candidate(1, "中", 0, 2)];
        for platform in Platform::ALL {
            observations.push(observation(platform, 1, "s", &consistent_candidates));
        }
        let consistency_reports = vec![compare_platform_observations(&observations)];
        let report = BenchmarkReport::from_samples(
            replay.clone(),
            &[10_000_000],
            &[5_000_000],
            &consistency_reports,
        );
        let thresholds = ReleaseThresholds {
            min_top1: Some(0.9),
            ..ReleaseThresholds::default()
        };
        let gate = report.evaluate_release(&thresholds);
        assert!(gate.passed);
        assert!(gate.failures.is_empty());

        let mut failing_report = report;
        failing_report.replay = evaluate_replay(&cases[..1], &outputs[..1]);
        failing_report.replay.metrics.total_cases = 100;
        failing_report.key_latency = LatencyStats::from_samples(&[15_000_000]);
        failing_report.candidate_refresh_latency = LatencyStats::from_samples(&[9_000_000]);
        failing_report.consistency = ConsistencySummary {
            vectors: 2,
            consistent_vectors: 1,
            total_mismatches: 1,
            consistency_rate: 0.5,
        };
        let gate = failing_report.evaluate_release(&thresholds);
        assert!(!gate.passed);
        let metrics: Vec<GateMetric> = gate.failures.iter().map(|failure| failure.metric).collect();
        assert!(metrics.contains(&GateMetric::RecallAt50));
        assert!(metrics.contains(&GateMetric::KeyP95Ms));
        assert!(metrics.contains(&GateMetric::CandidateRefreshP95Ms));
        assert!(metrics.contains(&GateMetric::PlatformConsistency));

        let missing_latency = BenchmarkReport::new(
            replay,
            LatencyStats::default(),
            LatencyStats::default(),
            ConsistencySummary {
                vectors: 1,
                consistent_vectors: 1,
                total_mismatches: 0,
                consistency_rate: 1.0,
            },
        );
        let gate = missing_latency.evaluate_release(&ReleaseThresholds::default());
        assert!(!gate.passed);
        assert!(gate.failures.iter().any(
            |failure| failure.metric == GateMetric::KeyP95Ms && failure.actual == f32::INFINITY
        ));
    }
}
