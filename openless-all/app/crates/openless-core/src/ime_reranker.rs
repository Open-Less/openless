//! Explainable, bounded reranking plus explicit-rejection memory for Android/HarmonyOS.
//! No network, runtime, model loading, document writes or content logging. Personal signals are
//! never read for Password/Unknown fields or when the user has not allowed personalization.

pub mod fusion;
pub mod personal;
pub mod r6_same_len;
pub mod rank32;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::ime_learning::{Class, LearningStore};
use crate::ime_transaction::{
    CandidateId, DataUse, FieldKind, ImeTransaction, Phase, PrivacyPolicy, Scope,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Raw,
    Local,
    Initial,
    Fuzzy,
    Touch,
    Cloud,
    Learned,
}

/// Session/revision-bound, full-consumption native row facts, validated by host adapters.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeEvidence {
    pub rank: usize,
    pub consume_start: usize,
    pub consume_end: usize,
}

/// Generator-provided facts only. The reranker never reads surrounding text itself.
pub struct RerankCandidate {
    pub id: u64,
    pub text: String,
    pub origin: Origin,
    /// Generator says this exact raw form is a protected/clean token (proper noun, URL,
    /// version, mixed English). Not a reranker guess.
    pub raw_fidelity: bool,
    /// Privacy-approved generator signal that this candidate continues the current context.
    pub context_match: bool,
    pub lexicon_hit: bool,
    pub native: Option<NativeEvidence>,
    pub(crate) facts: rank32::Evidence,
}
impl RerankCandidate {
    pub fn new(id: u64, text: impl Into<String>, origin: Origin) -> Self {
        Self {
            id,
            text: text.into(),
            origin,
            raw_fidelity: false,
            context_match: false,
            lexicon_hit: false,
            native: None,
            facts: Default::default(),
        }
    }
    pub fn raw(text: impl Into<String>) -> Self {
        Self::new(0, text, Origin::Raw)
    }
    pub fn protected(mut self) -> Self {
        self.raw_fidelity = true;
        self
    }
    pub fn with_lexicon(mut self) -> Self {
        self.lexicon_hit = true;
        self
    }
    pub fn with_context(mut self) -> Self {
        self.context_match = true;
        self
    }
    /// Wire bridge constructor; validation still rejects raw_fidelity on non-Raw candidates.
    pub fn with_flags(
        mut self,
        raw_fidelity: bool,
        context_match: bool,
        lexicon_hit: bool,
    ) -> Self {
        self.raw_fidelity = raw_fidelity;
        self.context_match = context_match;
        self.lexicon_hit = lexicon_hit;
        self
    }
}

pub trait FrequencyLookup {
    /// Must be a bounded in-memory lookup. Implementations must not log the word.
    fn frequency(&self, class: Class, context: Option<&str>, word: &str) -> u32;
}
pub trait RejectionLookup {
    fn rejection_count(&self, input: &str, correction: &str) -> u32;
}

/// Constructing this type applies the privacy gate immediately: restricted fields drop every
/// personal/context lookup, so a later reranker cannot accidentally call them.
pub struct Signals<'a> {
    policy: PrivacyPolicy,
    context: Option<&'a str>,
    learning: Option<&'a dyn FrequencyLookup>,
    rejection: Option<&'a dyn RejectionLookup>,
    lexicon: &'a [crate::ime_context_lexicon::LexiconHit],
}
impl<'a> Signals<'a> {
    pub fn new(
        policy: PrivacyPolicy,
        context: Option<&'a str>,
        learning: Option<&'a dyn FrequencyLookup>,
        rejection: Option<&'a dyn RejectionLookup>,
    ) -> Self {
        Self {
            policy,
            context: policy.permits(DataUse::Context).then_some(()).and(context),
            learning: policy
                .permits(DataUse::Learning)
                .then_some(())
                .and(learning),
            rejection: policy
                .permits(DataUse::Learning)
                .then_some(())
                .and(rejection),
            lexicon: &[],
        }
    }
    pub fn restricted(policy: PrivacyPolicy) -> Self {
        Self::new(policy, None, None, None)
    }
    /// Supply bounded, local lexicon hits from the current candidate request.
    pub fn with_context_lexicon(
        mut self,
        hits: &'a [crate::ime_context_lexicon::LexiconHit],
    ) -> Self {
        if self.policy.permits(DataUse::LocalCandidates) {
            self.lexicon = hits;
        }
        self
    }
    pub fn allows_external_model(&self) -> bool {
        self.policy.field == FieldKind::Normal
    }
}

pub struct RerankRequest<'a> {
    pub input: &'a str,
    pub candidates: &'a [RerankCandidate],
    pub signals: &'a Signals<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Origin,
    RawFidelity,
    Lexicon,
    Context,
    Frequency,
    Rejection,
    ExternalModel,
    Rank32Base,
    Rank32Personal,
    Rank32Rejection,
    MixedLiteral,
    ContextLexicon,
    FusionNative,
    TapProximity,
    AppScene,
    CursorBefore,
    CursorAfter,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureContribution {
    pub feature: Feature,
    /// Input magnitude before weighting (bounded and deterministic).
    pub value: i32,
    pub weight: i32,
    pub contribution: i64,
}
pub struct Explanation {
    pub features: Vec<FeatureContribution>,
    pub total: i64,
    pub rejected: bool,
}
pub struct RankedCandidate {
    pub id: u64,
    pub text: String,
    pub origin: Origin,
    pub original_index: usize,
    pub score: i64,
    pub explanation: Explanation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalStatus {
    NotConfigured,
    Applied,
    SkippedPrivacy,
    SkippedBudget,
    /// Model output violated its contract; the deterministic baseline is kept.
    ContractRejected,
}
pub struct RerankOutput {
    pub ranked: Vec<RankedCandidate>,
    pub external: ExternalStatus,
    /// Every input candidate appears exactly once; the single raw candidate is never dropped.
    pub raw_preserved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weights {
    pub raw_fidelity: i32,
    pub origin: i32,
    pub lexicon: i32,
    pub context: i32,
    pub frequency: i32,
    pub rejection_penalty: i32,
    /// Multiplier for a bounded external score in -100..=100.
    pub external: i32,
}
impl Default for Weights {
    fn default() -> Self {
        Self {
            raw_fidelity: 60,
            origin: 20,
            lexicon: 10,
            context: 8,
            frequency: 15,
            rejection_penalty: 1000,
            external: 1,
        }
    }
}
impl Weights {
    fn validate(self) -> Result<Self, Error> {
        for weight in [
            self.raw_fidelity,
            self.origin,
            self.lexicon,
            self.context,
            self.frequency,
            self.rejection_penalty,
            self.external,
        ] {
            if !(-10_000..=10_000).contains(&weight) {
                return Err(Error::InvalidWeights);
            }
        }
        Ok(self)
    }
}

/// Future octagram / lightweight LM slot. Called ONLY for Normal fields, at most 32 candidates.
/// Must be offline/deterministic for M1 evaluation; it receives no personal learning data and
/// must not perform network/model-loading work on the actor thread (hosts run it externally).
pub trait ExternalScorer {
    fn name(&self) -> &'static str;
    fn score(&self, input: &str, candidates: &[ExternalCandidate<'_>]) -> Option<Vec<i32>>;
}
pub struct ExternalCandidate<'a> {
    pub id: u64,
    pub text: &'a str,
    pub origin: Origin,
}

pub trait CandidateReranker {
    fn name(&self) -> &'static str;
    fn rerank(&self, request: &RerankRequest<'_>) -> Result<RerankOutput, Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    MissingRaw,
    DuplicateId,
    InvalidCandidates,
    InvalidDataset,
    TooManyCandidates,
    InputTooLong,
    InvalidWeights,
    ExternalContract,
    PrivacyDenied,
    Limit,
    Busy,
    StaleScope,
    NotExplicit,
    CounterExhausted,
}

pub struct IdentityReranker;
impl CandidateReranker for IdentityReranker {
    fn name(&self) -> &'static str {
        "identity"
    }
    fn rerank(&self, request: &RerankRequest<'_>) -> Result<RerankOutput, Error> {
        validate(request)?;
        let ranked = request
            .candidates
            .iter()
            .enumerate()
            .map(|(original_index, c)| RankedCandidate {
                id: c.id,
                text: c.text.clone(),
                origin: c.origin,
                original_index,
                score: 0,
                explanation: Explanation {
                    features: Vec::new(),
                    total: 0,
                    rejected: false,
                },
            })
            .collect();
        Ok(RerankOutput {
            ranked,
            external: ExternalStatus::NotConfigured,
            raw_preserved: true,
        })
    }
}

pub struct WeightedReranker {
    weights: Weights,
    external: Option<Box<dyn ExternalScorer>>,
}
impl WeightedReranker {
    pub fn new(weights: Weights) -> Result<Self, Error> {
        Ok(Self {
            weights: weights.validate()?,
            external: None,
        })
    }
    pub fn with_external(
        weights: Weights,
        external: Box<dyn ExternalScorer>,
    ) -> Result<Self, Error> {
        let mut reranker = Self::new(weights)?;
        reranker.external = Some(external);
        Ok(reranker)
    }
    pub fn weights(&self) -> Weights {
        self.weights
    }
}
impl CandidateReranker for WeightedReranker {
    fn name(&self) -> &'static str {
        "weighted-v1"
    }
    fn rerank(&self, request: &RerankRequest<'_>) -> Result<RerankOutput, Error> {
        let mut status = ExternalStatus::NotConfigured;
        let mut external_scores = None;
        if let Some(scorer) = &self.external {
            if !request.signals.allows_external_model() {
                status = ExternalStatus::SkippedPrivacy;
            } else if request.candidates.len() > 32 {
                status = ExternalStatus::SkippedBudget;
            } else {
                let views: Vec<_> = request
                    .candidates
                    .iter()
                    .map(|c| ExternalCandidate {
                        id: c.id,
                        text: &c.text,
                        origin: c.origin,
                    })
                    .collect();
                match scorer.score(request.input, &views) {
                    Some(scores)
                        if scores.len() == request.candidates.len()
                            && scores.iter().all(|s| (-100..=100).contains(s)) =>
                    {
                        external_scores = Some(scores);
                        status = ExternalStatus::Applied;
                    }
                    _ => status = ExternalStatus::ContractRejected,
                }
            }
        }
        let mut output = self.rerank_inner(request, external_scores.as_deref())?;
        output.external = status;
        Ok(output)
    }
}
impl WeightedReranker {
    /// Ticket-return path for an async external scorer. The caller supplies a score for every
    /// candidate, or `None` for the deterministic baseline. Scores are never used for restricted
    /// fields; invalid length/range fails closed without a partial ranking.
    pub fn rerank_with_scores(
        &self,
        request: &RerankRequest<'_>,
        external_scores: Option<&[i32]>,
    ) -> Result<RerankOutput, Error> {
        if external_scores.is_some() && !request.signals.allows_external_model() {
            return Err(Error::PrivacyDenied);
        }
        if let Some(scores) = external_scores {
            if scores.len() != request.candidates.len()
                || !scores.iter().all(|s| (-100..=100).contains(s))
            {
                return Err(Error::ExternalContract);
            }
        }
        self.rerank_inner(request, external_scores)
    }
    fn rerank_inner(
        &self,
        request: &RerankRequest<'_>,
        external_scores: Option<&[i32]>,
    ) -> Result<RerankOutput, Error> {
        validate(request)?;
        let w = self.weights;
        let input_len = request.input.chars().take(4097).count();
        if input_len > 4096 {
            return Err(Error::InputTooLong);
        }
        if input_len == 0 {
            return Err(Error::InvalidCandidates);
        }
        let protected = crate::ime_mixed::protected_tokens(request.input);
        let mut ranked: Vec<RankedCandidate> = request
            .candidates
            .iter()
            .enumerate()
            .map(|(original_index, c)| {
                let mut features = Vec::with_capacity(6);
                let mut push = |feature, value: i32, weight: i32| {
                    features.push(FeatureContribution {
                        feature,
                        value,
                        weight,
                        contribution: i64::from(value) * i64::from(weight),
                    });
                };
                push(
                    Feature::Origin,
                    match c.origin {
                        Origin::Raw | Origin::Touch => 0,
                        Origin::Local | Origin::Fuzzy | Origin::Initial => w.origin,
                        Origin::Cloud => w.origin / 4,
                        Origin::Learned => w.origin * 3 / 2,
                    },
                    1,
                );
                if !protected.is_empty() {
                    push(
                        Feature::MixedLiteral,
                        i32::from(crate::ime_mixed::preserves_tokens(&protected, &c.text)),
                        w.raw_fidelity,
                    );
                }
                if c.raw_fidelity {
                    push(Feature::RawFidelity, 1, w.raw_fidelity);
                }
                if c.lexicon_hit {
                    push(Feature::Lexicon, 1, w.lexicon);
                }
                if c.origin != Origin::Raw {
                    use crate::ime_context_lexicon::Source;
                    if let Some(hit) = request.signals.lexicon.iter().find(|hit| {
                        hit.text.eq_ignore_ascii_case(&c.text)
                            && (hit.source == Source::Dictionary
                                || request.signals.policy.permits(DataUse::Learning))
                    }) {
                        let layer = match hit.source {
                            Source::Dictionary => 4,
                            Source::Learned => 3,
                            Source::Contacts => 2,
                            Source::Calendar | Source::Subscription => 1,
                        };
                        push(
                            Feature::ContextLexicon,
                            2048 * layer + hit.strength.min(255) as i32,
                            1,
                        );
                    }
                }
                if c.context_match && request.signals.context.is_some() {
                    push(Feature::Context, 1, w.context);
                }
                let frequency = request
                    .signals
                    .learning
                    .filter(|_| c.origin != Origin::Raw)
                    .map(|lookup| {
                        lookup
                            .frequency(Class::FrequentWord, None, &c.text)
                            .saturating_add(
                                request
                                    .signals
                                    .context
                                    .map(|context| {
                                        lookup.frequency(Class::Association, Some(context), &c.text)
                                    })
                                    .unwrap_or(0),
                            )
                            .min(64)
                    })
                    .unwrap_or(0);
                if frequency > 0 {
                    push(Feature::Frequency, frequency as i32, w.frequency);
                }
                let rejections = request
                    .signals
                    .rejection
                    .filter(|_| c.origin != Origin::Raw)
                    .map(|lookup| lookup.rejection_count(request.input, &c.text))
                    .unwrap_or(0);
                if rejections > 0 {
                    push(Feature::Rejection, -1, w.rejection_penalty);
                }
                if let Some(scores) = external_scores {
                    push(Feature::ExternalModel, scores[original_index], w.external);
                }
                let total = features
                    .iter()
                    .fold(0i64, |sum, f| sum.saturating_add(f.contribution));
                RankedCandidate {
                    id: c.id,
                    text: c.text.clone(),
                    origin: c.origin,
                    original_index,
                    score: total,
                    explanation: Explanation {
                        features,
                        total,
                        rejected: rejections > 0,
                    },
                }
            })
            .collect();
        // Literal preservation precedes all learned/external scores. Within that safety
        // class, rejected candidates rank below accepted candidates; ties remain stable.
        ranked.sort_by(|a, b| {
            let a_safe = crate::ime_mixed::preserves_tokens(&protected, &a.text);
            let b_safe = crate::ime_mixed::preserves_tokens(&protected, &b.text);
            b_safe
                .cmp(&a_safe)
                .then(a.explanation.rejected.cmp(&b.explanation.rejected))
                .then(b.score.cmp(&a.score))
                .then((a.origin != Origin::Raw).cmp(&(b.origin != Origin::Raw)))
                .then(a.original_index.cmp(&b.original_index))
        });
        Ok(RerankOutput {
            ranked,
            external: if external_scores.is_some() {
                ExternalStatus::Applied
            } else {
                ExternalStatus::NotConfigured
            },
            raw_preserved: true,
        })
    }
}

/// Native opt-in pipeline. Keeps original candidate IDs/commit tokens; no external recall.
/// Only the first twenty collected candidates are movable; the tail is copied unchanged.
pub fn rerank32(
    request: &RerankRequest<'_>,
    model: Option<&rank32::Model>,
    store: &personal::Store,
    schema: u64,
    age_days: f64,
) -> Result<RerankOutput, Error> {
    rerank32_with_mode(request, model, store, schema, 0, age_days)
}
pub fn rerank32_with_mode(
    request: &RerankRequest<'_>,
    model: Option<&rank32::Model>,
    store: &personal::Store,
    schema: u64,
    mode: u8,
    age_days: f64,
) -> Result<RerankOutput, Error> {
    validate(request)?;
    if request.input.is_empty() || request.input.len() > 4096 {
        return Err(Error::InputTooLong);
    }
    let allowed = request.signals.policy.permits(DataUse::Learning);
    let n = request.candidates.len().min(20);
    let lm = crate::ime_compact_lm::snapshot();
    let mut rows = [rank32::Row::default(); 20];
    let mut guards = [rank32::Guard::default(); 20];
    for (i, c) in request.candidates[..n].iter().enumerate() {
        let native = c.native.filter(|e| {
            c.origin == Origin::Local
                && e.rank < 16
                && e.consume_start == 0
                && e.consume_end == request.input.len()
        });
        let mut facts = c.facts;
        facts.origin_rank = native.map(|e| e.rank);
        facts.consumed_and_segment_bytes =
            native.map(|e| (e.consume_end as u32, request.input.len() as u32));
        facts.exact_full = match c.origin {
            Origin::Initial | Origin::Fuzzy | Origin::Touch => Some(false),
            _ => native.map(|_| true),
        };
        if let Some(lm) = &lm {
            let (sum, gain, backoff) = lm.features(request.signals.context.unwrap_or(""), &c.text);
            facts.char3_sum = Some(sum);
            facts.char3_context_gain_sum = Some(gain);
            facts.char3_backoff = Some(backoff);
        }
        rows[i] = rank32::Row::extract(&c.text, &facts, allowed);
        guards[i] = rank32::Guard {
            repair: matches!(c.origin, Origin::Touch | Origin::Fuzzy),
            literal: c.raw_fidelity,
            full: native.is_some(),
            ..Default::default()
        };
        if allowed && c.origin != Origin::Raw {
            if let Some(key) = personal::Key::new(
                personal::Namespace::Learned,
                schema,
                mode,
                request.input,
                &c.text,
                None,
            ) {
                store.apply_features(request.signals.policy, &key, age_days, &mut rows[i]);
            }
        }
    }
    let scores: [Option<rank32::Score>; 20] = std::array::from_fn(|i| {
        (i < n)
            .then(|| rank32::score(model, &rows[i], allowed))
            .flatten()
    });
    let mut values = [rank32::Score::default(); 20];
    let valid = scores[..n].iter().enumerate().all(|(i, s)| {
        if let Some(s) = s {
            values[i] = *s;
            true
        } else {
            false
        }
    });
    let order = valid
        .then(|| rank32::permutation_scored(&values[..n], &guards[..n]))
        .flatten()
        .unwrap_or_else(|| std::array::from_fn(|i| i));
    let mut ranked = Vec::with_capacity(request.candidates.len());
    for i in order[..n]
        .iter()
        .copied()
        .chain(n..request.candidates.len())
    {
        let c = &request.candidates[i];
        let s = if i < n { scores[i] } else { None };
        let mut features = Vec::new();
        if let Some(s) = s {
            for (feature, value) in [
                (Feature::Rank32Base, s.base),
                (Feature::Rank32Personal, s.personal),
                (Feature::Rank32Rejection, -s.rejection),
            ] {
                features.push(FeatureContribution {
                    feature,
                    value: 1,
                    weight: 1,
                    contribution: (value as f64 * 1_000_000.)
                        .clamp(i64::MIN as f64, i64::MAX as f64)
                        as i64,
                });
            }
        }
        let total = features
            .iter()
            .fold(0i64, |s, f| s.saturating_add(f.contribution));
        ranked.push(RankedCandidate {
            id: c.id,
            text: c.text.clone(),
            origin: c.origin,
            original_index: i,
            score: total,
            explanation: Explanation {
                features,
                total,
                rejected: s.is_some_and(|s| s.rejection > 0.),
            },
        });
    }
    // Stable partition only non-repair slots within the movable prefix. Repair positions
    // remain fixed so the existing exact Top-3 reserve cannot be bypassed by this guard.
    let protected = crate::ime_mixed::protected_tokens(request.input);
    if !protected.is_empty() {
        let movable: Vec<_> = (0..n)
            .filter(|&i| !matches!(ranked[i].origin, Origin::Touch | Origin::Fuzzy))
            .collect();
        for target in 0..movable.len() {
            let Some(offset) = movable[target..]
                .iter()
                .position(|&i| crate::ime_mixed::preserves_tokens(&protected, &ranked[i].text))
            else {
                break;
            };
            for from in (target + 1..=target + offset).rev() {
                ranked.swap(movable[from], movable[from - 1]);
            }
        }
    }
    Ok(RerankOutput {
        ranked,
        external: ExternalStatus::NotConfigured,
        raw_preserved: true,
    })
}

fn validate(request: &RerankRequest<'_>) -> Result<(), Error> {
    if request.candidates.len() > 32 {
        return Err(Error::TooManyCandidates);
    }
    let mut ids = std::collections::HashSet::new();
    let mut raw = 0usize;
    for candidate in request.candidates {
        if !ids.insert(candidate.id) {
            return Err(Error::DuplicateId);
        }
        if candidate.text.is_empty() || candidate.text.chars().take(4097).count() > 4096 {
            return Err(Error::InvalidCandidates);
        }
        // raw_fidelity is a generator fact about a protected RAW form, never a bonus a
        // conversion candidate can claim for itself.
        if candidate.raw_fidelity && candidate.origin != Origin::Raw {
            return Err(Error::InvalidCandidates);
        }
        if candidate.origin == Origin::Raw {
            raw += 1;
            if candidate.id != 0 {
                return Err(Error::MissingRaw);
            }
        }
    }
    if raw != 1 {
        return Err(Error::MissingRaw);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Explicit rejection memory

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct PairHash([u8; 32]);
#[derive(Clone, Copy)]
struct RejectionEntry {
    count: u16,
}
/// Bounded, non-synchronized local memory. Ranking uses domain-separated fingerprints.
/// A separate zeroized, ephemeral term view supports privacy-gated polish hints; neither
/// view is exported by LearningStore snapshots. Forget/clear removes both views.
pub struct RejectionMemory {
    dataset: u128,
    entries: BTreeMap<PairHash, RejectionEntry>,
    last_ack: Option<Scope>,
    // Ephemeral, bounded text view; never included in persistence or learning snapshots.
    polish_terms: BTreeMap<PairHash, Zeroizing<String>>,
}
impl RejectionMemory {
    pub const MAX_PAIRS: usize = 512;
    pub fn new(dataset: u128) -> Result<Self, Error> {
        if dataset == 0 {
            return Err(Error::InvalidDataset);
        }
        Ok(Self {
            dataset,
            entries: BTreeMap::new(),
            last_ack: None,
            polish_terms: BTreeMap::new(),
        })
    }
    pub fn pair_count(&self) -> usize {
        self.entries.len()
    }
    pub fn count(&self, input: &str, correction: &str) -> u32 {
        self.hash(input, correction)
            .and_then(|hash| self.entries.get(&hash))
            .map(|entry| u32::from(entry.count))
            .unwrap_or(0)
    }
    /// Capture only an explicit "selected raw while a correction was preferred" gesture.
    /// No snapshot/policy read happens for restricted fields; nothing is stored until commit.
    pub fn capture(
        &self,
        ime: &ImeTransaction,
        displayed_revision: u64,
        chosen: CandidateId,
    ) -> Result<RejectionCapture, Error> {
        if !ime.policy().permits(DataUse::Learning) {
            return Err(Error::PrivacyDenied);
        }
        if matches!(
            ime.phase(),
            Phase::PendingCommit | Phase::HostWrite | Phase::Retryable | Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        let snapshot = ime.snapshot().ok_or(Error::StaleScope)?;
        if snapshot.candidate_revision() != displayed_revision {
            return Err(Error::StaleScope);
        }
        if chosen != CandidateId(0) || snapshot.preferred().id() == CandidateId(0) {
            return Err(Error::NotExplicit);
        }
        let input = snapshot.raw().text();
        let correction = snapshot.preferred().text();
        if input.is_empty()
            || correction.is_empty()
            || input == correction
            || input.chars().take(4097).count() > 4096
            || correction.chars().take(4097).count() > 4096
        {
            return Err(Error::InvalidCandidates);
        }
        Ok(RejectionCapture {
            input: Zeroizing::new(input.to_owned()),
            correction: Zeroizing::new(correction.to_owned()),
            scope: ime.scope(),
        })
    }
    /// Call only after the raw candidate's Applied ack. Exactly one capture per ack scope.
    pub fn commit(
        &mut self,
        capture: RejectionCapture,
        ime: &ImeTransaction,
    ) -> Result<u32, Error> {
        if !ime.policy().permits(DataUse::Learning) {
            return Err(Error::PrivacyDenied);
        }
        if ime.phase() != Phase::Acked {
            return Err(Error::Busy);
        }
        let now = ime.scope();
        if now.session_id != capture.scope.session_id
            || now.editor_generation != capture.scope.editor_generation
            || capture.scope.context_revision.checked_add(1) != Some(now.context_revision)
            || self.last_ack == Some(now)
        {
            return Err(Error::StaleScope);
        }
        let hash = self
            .hash(&capture.input, &capture.correction)
            .ok_or(Error::InvalidCandidates)?;
        match self.entries.get_mut(&hash) {
            Some(entry) => entry.count = entry.count.saturating_add(1),
            None => {
                if self.entries.len() == Self::MAX_PAIRS {
                    return Err(Error::Limit);
                }
                self.entries.insert(hash, RejectionEntry { count: 1 });
            }
        }
        self.remember_polish_term(hash, &capture.correction);
        self.last_ack = Some(now);
        Ok(self.count(&capture.input, &capture.correction))
    }
    /// Explicit long-press rejection; no write/learning receipt is implied by this action.
    pub fn explicit_reject(
        &mut self,
        ime: &ImeTransaction,
        revision: u64,
        candidate: u64,
    ) -> Result<(), Error> {
        if !ime.policy().permits(DataUse::Learning) {
            return Err(Error::PrivacyDenied);
        }
        if matches!(
            ime.phase(),
            Phase::PendingCommit | Phase::HostWrite | Phase::Retryable | Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        let s = ime.snapshot().ok_or(Error::StaleScope)?;
        if s.candidate_revision() != revision || candidate == 0 {
            return Err(Error::StaleScope);
        }
        let c = s
            .candidates()
            .iter()
            .find(|c| c.id().0 == candidate)
            .ok_or(Error::StaleScope)?;
        let hash = self
            .hash(s.raw().text(), c.text())
            .ok_or(Error::InvalidCandidates)?;
        if !self.entries.contains_key(&hash) && self.entries.len() >= Self::MAX_PAIRS {
            return Err(Error::Limit);
        }
        let entry = self
            .entries
            .entry(hash)
            .or_insert(RejectionEntry { count: 0 });
        entry.count = entry.count.saturating_add(1);
        self.remember_polish_term(hash, c.text());
        Ok(())
    }
    /// Undo one remembered pair (e.g. a user "forget this correction" action).
    pub fn forget(&mut self, input: &str, correction: &str) -> bool {
        self.hash(input, correction)
            .and_then(|hash| {
                self.polish_terms.remove(&hash);
                self.entries.remove(&hash)
            })
            .is_some()
    }
    pub fn clear_all(&mut self) {
        self.entries.clear();
        self.polish_terms.clear();
    }
    fn remember_polish_term(&mut self, hash: PairHash, text: &str) {
        if text.len() <= 512 && !text.chars().any(char::is_control) {
            self.polish_terms
                .insert(hash, Zeroizing::new(text.to_owned()));
        }
    }
    pub(crate) fn polish_rejections(&self) -> impl Iterator<Item = &str> {
        self.polish_terms.values().map(|text| text.as_str())
    }
    fn hash(&self, input: &str, correction: &str) -> Option<PairHash> {
        if input.is_empty()
            || correction.is_empty()
            || input == correction
            || input.chars().take(4097).count() > 4096
            || correction.chars().take(4097).count() > 4096
        {
            return None;
        }
        let mut hash = Sha256::new();
        hash.update(b"openless-ime-rejection-v1\0");
        hash.update(self.dataset.to_le_bytes());
        for value in [input, correction] {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        }
        Some(PairHash(hash.finalize().into()))
    }
}
impl RejectionLookup for RejectionMemory {
    fn rejection_count(&self, input: &str, correction: &str) -> u32 {
        self.count(input, correction)
    }
}
/// Holds short-lived text until the raw ack; scrubbed on drop, never Clone/Debug.
pub struct RejectionCapture {
    input: Zeroizing<String>,
    correction: Zeroizing<String>,
    scope: Scope,
}
impl RejectionCapture {
    pub fn pair_len(&self) -> (usize, usize) {
        (self.input.chars().count(), self.correction.chars().count())
    }
}

impl FrequencyLookup for LearningStore {
    fn frequency(&self, class: Class, context: Option<&str>, word: &str) -> u32 {
        EntryKeyCompat::frequency(self, class, context, word)
    }
}
struct EntryKeyCompat;
impl EntryKeyCompat {
    fn frequency(store: &LearningStore, class: Class, context: Option<&str>, word: &str) -> u32 {
        let Ok(key) =
            crate::ime_learning::EntryKey::new(class, context.map(str::to_owned), word.to_owned())
        else {
            return 0;
        };
        // Preserve the existing scorer's count scale and bounded personalization weight.
        store
            .decayed_frequency(&key, crate::ime_learning::unix_seconds())
            .round()
            .min(u32::MAX as f64) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::{Candidate, CandidateSource, Dispatch, Target, WriteResult};
    use std::cell::Cell;

    #[test]
    fn ime_mixed_proper_names_survive_external_scores_and_rank32() {
        let candidates = vec![
            RerankCandidate::raw("wo用Rust写API"),
            RerankCandidate::new(1, "我用rust写api", Origin::Local),
            RerankCandidate::new(2, "我用Rust写API", Origin::Local),
        ];
        let signals = Signals::new(normal(), None, None, None);
        let request = RerankRequest {
            input: "wo用Rust写API",
            candidates: &candidates,
            signals: &signals,
        };
        let output = WeightedReranker::new(Weights::default())
            .unwrap()
            .rerank_with_scores(&request, Some(&[0, 100, -100]))
            .unwrap();
        assert_eq!(output.ranked.last().unwrap().id, 1);
        assert!(output.ranked.iter().any(|c| c.id == 2
            && c.explanation
                .features
                .iter()
                .any(|f| f.feature == Feature::MixedLiteral && f.value == 1)));
        let output = rerank32(&request, None, &personal::Store::default(), 1, 0.).unwrap();
        assert_eq!(output.ranked.last().unwrap().id, 1);
        let with_repair = vec![
            RerankCandidate::raw("Rust"),
            RerankCandidate::new(1, "rust", Origin::Local),
            RerankCandidate::new(2, "RUST", Origin::Local),
            RerankCandidate::new(3, "Rust", Origin::Touch),
            RerankCandidate::new(4, "Rust", Origin::Local),
        ];
        let request = RerankRequest {
            input: "Rust",
            candidates: &with_repair,
            signals: &signals,
        };
        let output = rerank32(&request, None, &personal::Store::default(), 1, 0.).unwrap();
        assert!(output.ranked.iter().position(|c| c.id == 3).unwrap() >= 3);
        for raw in [
            "iPhone16",
            "HTTP2",
            "User@example.com",
            "C:\\Users\\Alice",
            "/opt/Rust",
            "foo_bar",
        ] {
            let tokens = crate::ime_mixed::protected_tokens(raw);
            assert!(!tokens.is_empty());
            assert!(crate::ime_mixed::preserves_tokens(&tokens, raw));
            assert!(!crate::ime_mixed::preserves_tokens(&tokens, "替换"));
        }
        assert!(crate::ime_mixed::protected_tokens("nihao").is_empty());
        assert!(!crate::ime_mixed::preserves_tokens(&["Rust"], "Rusty"));
        assert!(!crate::ime_mixed::preserves_tokens(
            &["Rust", "API"],
            "API Rust"
        ));
    }
    fn normal() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    fn restricted(field: FieldKind) -> PrivacyPolicy {
        PrivacyPolicy {
            field,
            allow_personalization: true,
        }
    }
    struct StaticFrequency(BTreeMap<&'static str, u32>);
    impl FrequencyLookup for StaticFrequency {
        fn frequency(&self, class: Class, _: Option<&str>, word: &str) -> u32 {
            if class == Class::FrequentWord {
                *self.0.get(word).unwrap_or(&0)
            } else {
                0
            }
        }
    }
    struct CountedFrequency {
        calls: Cell<usize>,
    }
    impl FrequencyLookup for CountedFrequency {
        fn frequency(&self, _: Class, _: Option<&str>, _: &str) -> u32 {
            self.calls.set(self.calls.get() + 1);
            3
        }
    }
    struct CountedRejection {
        calls: Cell<usize>,
    }
    impl RejectionLookup for CountedRejection {
        fn rejection_count(&self, _: &str, _: &str) -> u32 {
            self.calls.set(self.calls.get() + 1);
            1
        }
    }
    struct StaticScorer {
        target: &'static str,
        value: i32,
        malformed: bool,
        calls: Cell<usize>,
    }
    impl ExternalScorer for StaticScorer {
        fn name(&self) -> &'static str {
            "octagram-stub"
        }
        fn score(&self, _: &str, candidates: &[ExternalCandidate<'_>]) -> Option<Vec<i32>> {
            self.calls.set(self.calls.get() + 1);
            if self.malformed {
                return Some(vec![0]);
            }
            Some(
                candidates
                    .iter()
                    .map(|c| if c.text == self.target { self.value } else { 0 })
                    .collect(),
            )
        }
    }
    fn candidates() -> Vec<RerankCandidate> {
        vec![
            RerankCandidate::new(1, "你好", Origin::Local).with_lexicon(),
            RerankCandidate::raw("nihao").protected(),
            RerankCandidate::new(2, "拟好", Origin::Local),
        ]
    }
    fn names(output: &RerankOutput) -> Vec<&str> {
        output.ranked.iter().map(|c| c.text.as_str()).collect()
    }
    #[test]
    fn weighting_is_explainable_deterministic_and_never_drops_raw() {
        let freq = StaticFrequency(BTreeMap::new());
        let signals = Signals::new(normal(), Some("你好"), Some(&freq), None);
        let list = candidates();
        let request = RerankRequest {
            input: "nihao",
            candidates: &list,
            signals: &signals,
        };
        let weighted = WeightedReranker::new(Weights::default()).unwrap();
        let a = weighted.rerank(&request).unwrap();
        let b = weighted.rerank(&request).unwrap();
        assert_eq!(names(&a), names(&b));
        assert!(a.raw_preserved);
        assert_eq!(a.ranked.len(), 3);
        assert!(a.ranked.iter().any(|c| c.id == 0 && c.text == "nihao"));
        assert_eq!(names(&a), vec!["nihao", "你好", "拟好"]);
        for c in &a.ranked {
            assert_eq!(
                c.explanation.total,
                c.explanation
                    .features
                    .iter()
                    .map(|f| f.contribution)
                    .sum::<i64>()
            );
            assert_eq!(c.score, c.explanation.total);
        }
        let identity = IdentityReranker.rerank(&request).unwrap();
        assert_eq!(names(&identity), vec!["你好", "nihao", "拟好"]);
        assert!(identity.ranked.iter().all(|c| c.score == 0));
    }
    #[test]
    fn restricted_fields_never_call_personal_lookups_or_external_models() {
        let freq = CountedFrequency {
            calls: Cell::new(0),
        };
        let reject = CountedRejection {
            calls: Cell::new(0),
        };
        for field in [FieldKind::Password, FieldKind::Unknown] {
            let signals = Signals::new(
                restricted(field),
                Some("secret"),
                Some(&freq),
                Some(&reject),
            );
            let list = candidates();
            let scorer = StaticScorer {
                target: "拟好",
                value: 100,
                malformed: false,
                calls: Cell::new(0),
            };
            let reranker =
                WeightedReranker::with_external(Weights::default(), Box::new(scorer)).unwrap();
            let output = reranker
                .rerank(&RerankRequest {
                    input: "nihao",
                    candidates: &list,
                    signals: &signals,
                })
                .unwrap();
            assert_eq!(output.external, ExternalStatus::SkippedPrivacy);
            assert_eq!((freq.calls.get(), reject.calls.get()), (0, 0));
            assert!(!output.ranked.iter().any(|c| c.explanation.rejected));
            assert!(!output.ranked.iter().any(|c| c
                .explanation
                .features
                .iter()
                .any(|f| f.feature == Feature::Context)));
        }
        let no_personalization = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        };
        let signals = Signals::new(no_personalization, Some("ctx"), Some(&freq), Some(&reject));
        let list = candidates();
        WeightedReranker::new(Weights::default())
            .unwrap()
            .rerank(&RerankRequest {
                input: "nihao",
                candidates: &list,
                signals: &signals,
            })
            .unwrap();
        assert_eq!((freq.calls.get(), reject.calls.get()), (0, 0));
    }
    #[test]
    fn external_scorer_is_budgeted_contract_checked_and_explainable() {
        let freq = StaticFrequency(BTreeMap::new());
        let signals = Signals::new(normal(), None, Some(&freq), None);
        let list = vec![
            RerankCandidate::raw("nihso"),
            RerankCandidate::new(1, "你好", Origin::Local),
        ];
        let scorer = StaticScorer {
            target: "你好",
            value: 100,
            malformed: false,
            calls: Cell::new(0),
        };
        let reranker =
            WeightedReranker::with_external(Weights::default(), Box::new(scorer)).unwrap();
        let output = reranker
            .rerank(&RerankRequest {
                input: "nihso",
                candidates: &list,
                signals: &signals,
            })
            .unwrap();
        assert_eq!(output.external, ExternalStatus::Applied);
        assert_eq!(output.ranked[0].text, "你好");
        assert!(output.ranked[0]
            .explanation
            .features
            .iter()
            .any(|f| f.feature == Feature::ExternalModel && f.contribution == 100));
        let malformed = StaticScorer {
            target: "你好",
            value: 100,
            malformed: true,
            calls: Cell::new(0),
        };
        let reranker =
            WeightedReranker::with_external(Weights::default(), Box::new(malformed)).unwrap();
        let output = reranker
            .rerank(&RerankRequest {
                input: "nihso",
                candidates: &list,
                signals: &signals,
            })
            .unwrap();
        assert_eq!(output.external, ExternalStatus::ContractRejected);
        // The deterministic baseline is retained; the local candidate outranks bare raw.
        assert_eq!(output.ranked[0].text, "你好");
        assert!(output.ranked.iter().any(|c| c.text == "nihso"));
    }
    #[test]
    fn invalid_requests_and_weights_fail_closed() {
        let signals = Signals::restricted(normal());
        let no_raw = vec![RerankCandidate::new(1, "a", Origin::Local)];
        assert_eq!(
            IdentityReranker
                .rerank(&RerankRequest {
                    input: "a",
                    candidates: &no_raw,
                    signals: &signals
                })
                .err(),
            Some(Error::MissingRaw)
        );
        let dup = vec![
            RerankCandidate::raw("a"),
            RerankCandidate::new(0, "b", Origin::Local),
        ];
        assert_eq!(
            IdentityReranker
                .rerank(&RerankRequest {
                    input: "a",
                    candidates: &dup,
                    signals: &signals
                })
                .err(),
            Some(Error::DuplicateId)
        );
        let claimed = vec![
            RerankCandidate::raw("a"),
            RerankCandidate::new(1, "b", Origin::Local).protected(),
        ];
        assert_eq!(
            IdentityReranker
                .rerank(&RerankRequest {
                    input: "a",
                    candidates: &claimed,
                    signals: &signals
                })
                .err(),
            Some(Error::InvalidCandidates)
        );
        let too_many: Vec<_> = (1..=32)
            .map(|i| RerankCandidate::new(i, "x", Origin::Local))
            .chain([RerankCandidate::raw("a")])
            .collect();
        assert_eq!(
            IdentityReranker
                .rerank(&RerankRequest {
                    input: "a",
                    candidates: &too_many,
                    signals: &signals
                })
                .err(),
            Some(Error::TooManyCandidates)
        );
        assert!(WeightedReranker::new(Weights {
            external: 10_001,
            ..Weights::default()
        })
        .is_err());
    }

    fn transaction() -> ImeTransaction {
        let mut ime = ImeTransaction::new(crate::ime_transaction::SessionId(42));
        ime.enter_editor(normal(), Target::Verified).unwrap();
        ime.refresh(0..0, "nihao", "", "").unwrap();
        ime
    }
    fn publish_correction(ime: &mut ImeTransaction) {
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        ime.publish(
            ticket,
            vec![Candidate::new(CandidateId(1), "拟好".into(), 0..5)],
        )
        .unwrap();
    }
    fn commit_raw(ime: &mut ImeTransaction, displayed: u64) {
        let lock = ime.press(displayed, CandidateId(0)).unwrap();
        ime.pending_commit(lock).unwrap();
        let Dispatch::Write(write) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        ime.ack(write.token, WriteResult::Applied).unwrap();
    }
    #[test]
    fn rejection_memory_requires_explicit_raw_choice_and_confirmed_ack() {
        let mut ime = transaction();
        publish_correction(&mut ime);
        let revision = ime.snapshot().unwrap().candidate_revision();
        let memory = RejectionMemory::new(1).unwrap();
        assert_eq!(
            memory.capture(&ime, revision, CandidateId(1)).err(),
            Some(Error::NotExplicit)
        );
        assert_eq!(
            memory.capture(&ime, revision + 1, CandidateId(0)).err(),
            Some(Error::StaleScope)
        );
        let first = memory.capture(&ime, revision, CandidateId(0)).unwrap();
        let second = memory.capture(&ime, revision, CandidateId(0)).unwrap();
        assert_eq!(first.pair_len(), (5, 2));
        let mut memory = memory;
        assert_eq!(memory.commit(first, &ime).err(), Some(Error::Busy));
        commit_raw(&mut ime, revision);
        assert_eq!(memory.commit(second, &ime).unwrap(), 1);
        assert_eq!(memory.count("nihao", "拟好"), 1);
        assert_eq!(memory.pair_count(), 1);
        assert_eq!(memory.count("nihao", "你好"), 0);
        assert!(memory.forget("nihao", "拟好"));
        assert!(!memory.forget("nihao", "拟好"));
        assert_eq!(memory.count("nihao", "拟好"), 0);
    }
    #[test]
    fn unknown_or_cancelled_raw_write_never_commits_rejection_memory() {
        for outcome in [WriteResult::OutcomeUnknown, WriteResult::NotApplied] {
            let mut ime = transaction();
            publish_correction(&mut ime);
            let revision = ime.snapshot().unwrap().candidate_revision();
            let mut memory = RejectionMemory::new(1).unwrap();
            let capture = memory.capture(&ime, revision, CandidateId(0)).unwrap();
            let lock = ime.press(revision, CandidateId(0)).unwrap();
            ime.pending_commit(lock).unwrap();
            let Dispatch::Write(write) = ime
                .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
                .unwrap()
            else {
                panic!()
            };
            ime.ack(write.token, outcome).unwrap();
            assert_eq!(memory.commit(capture, &ime).err(), Some(Error::Busy));
            assert_eq!(memory.pair_count(), 0);
            assert!(ime.take_learning().is_none());
        }
    }
    #[test]
    fn rejection_memory_is_denied_for_private_fields_and_clears_in_bulk() {
        let mut ime = ImeTransaction::new(crate::ime_transaction::SessionId(7));
        ime.enter_editor(restricted(FieldKind::Password), Target::Verified)
            .unwrap();
        ime.refresh(0..0, "secret", "", "").unwrap();
        let memory = RejectionMemory::new(1).unwrap();
        assert_eq!(
            memory.capture(&ime, 1, CandidateId(0)).err(),
            Some(Error::PrivacyDenied)
        );
        let mut memory = memory;
        assert_eq!(memory.count("secret", "泄露"), 0);
        assert!(!memory.forget("secret", "泄露"));
        memory.clear_all();
        assert_eq!(memory.pair_count(), 0);
        assert_eq!(RejectionMemory::new(0).err(), Some(Error::InvalidDataset));
    }
    #[test]
    fn rejected_correction_is_never_promoted_above_accepted_raw_path() {
        let freq = StaticFrequency(BTreeMap::from([("拟好", 3)]));
        let memory = RejectionMemory::new(1).unwrap();
        // Seed a fingerprint through the same domain-separated helper without a transaction.
        let mut memory = memory;
        let mut seed = RejectionMemory::new(1).unwrap();
        let mut ime = transaction();
        publish_correction(&mut ime);
        let revision = ime.snapshot().unwrap().candidate_revision();
        let capture = seed.capture(&ime, revision, CandidateId(0)).unwrap();
        commit_raw(&mut ime, revision);
        seed.commit(capture, &ime).unwrap();
        for (hash, entry) in seed.entries {
            memory.entries.insert(hash, entry);
        }
        let signals = Signals::new(normal(), None, Some(&freq), Some(&memory));
        let list = vec![
            RerankCandidate::new(1, "拟好", Origin::Learned),
            RerankCandidate::raw("nihao").protected(),
        ];
        let output = WeightedReranker::new(Weights::default())
            .unwrap()
            .rerank(&RerankRequest {
                input: "nihao",
                candidates: &list,
                signals: &signals,
            })
            .unwrap();
        assert_eq!(names(&output), vec!["nihao", "拟好"]);
        assert!(output.ranked[1].explanation.rejected);
        assert_eq!(
            output.ranked[1]
                .explanation
                .features
                .iter()
                .find(|f| f.feature == Feature::Rejection)
                .unwrap()
                .contribution,
            -1000
        );
        let identity = IdentityReranker
            .rerank(&RerankRequest {
                input: "nihao",
                candidates: &list,
                signals: &signals,
            })
            .unwrap();
        assert_eq!(names(&identity), vec!["拟好", "nihao"]);
    }
}
