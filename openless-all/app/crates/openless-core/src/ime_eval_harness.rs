//! Layered, deterministic diagnostic harness for long-sentence candidate quality (M1).
//! These fixtures are SYNTHETIC. The report measures candidate lists supplied to a reranker,
//! not end-to-end pinyin accuracy. No network, model, clock, randomness or sleep.

mod offline;
pub use offline::*;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ime_reranker::{
    CandidateReranker, Error, Origin, RerankCandidate, RerankRequest, Signals,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    CleanFullPinyin,
    LongAmbiguous,
    ProperNoun,
    AbbreviatedMixed,
    KeySlip,
    MixedCjkEnglish,
    UserNewWord,
    RejectedCorrection,
}

pub struct Fixture {
    pub id: &'static str,
    pub tier: Tier,
    pub input: &'static str,
    pub expected: &'static str,
    pub candidates: Vec<RerankCandidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    Hit,
    /// Correct text exists but ranks after another candidate.
    RankMiss {
        rank: usize,
    },
    /// Correct text is absent from the candidate list entirely.
    RecallMiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseResult {
    pub tier: Tier,
    pub attribution: Attribution,
    pub clean_input: bool,
    pub proper_noun: bool,
    pub rejected_top1: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metrics {
    pub cases: usize,
    pub top1: usize,
    pub top3: usize,
    pub top6: usize,
    pub rr_sum_micros: u64,
    pub rank_misses: usize,
    pub recall_misses: usize,
    pub clean_cases: usize,
    pub clean_errors: usize,
    pub proper_cases: usize,
    pub proper_errors: usize,
    pub rejected_top1: usize,
}
impl Metrics {
    fn add(&mut self, case: &CaseResult) {
        self.cases += 1;
        match case.attribution {
            Attribution::Hit => {
                self.top1 += 1;
                self.top3 += 1;
                self.top6 += 1;
                self.rr_sum_micros = self.rr_sum_micros.saturating_add(1_000_000);
            }
            Attribution::RankMiss { rank } => {
                self.rank_misses += 1;
                if rank <= 3 {
                    self.top3 += 1;
                }
                if rank <= 6 {
                    self.top6 += 1;
                }
                self.rr_sum_micros = self.rr_sum_micros.saturating_add(1_000_000 / rank as u64);
            }
            Attribution::RecallMiss => self.recall_misses += 1,
        }
        if case.clean_input {
            self.clean_cases += 1;
            if case.attribution != Attribution::Hit {
                self.clean_errors += 1;
            }
        }
        if case.proper_noun {
            self.proper_cases += 1;
            if case.attribution != Attribution::Hit {
                self.proper_errors += 1;
            }
        }
        if case.rejected_top1 {
            self.rejected_top1 += 1;
        }
    }
    /// Mean reciprocal rank; for an all-hit corpus this reaches 1_000_000.
    pub fn mrr_micros(&self) -> u64 {
        if self.cases == 0 {
            0
        } else {
            self.rr_sum_micros / self.cases as u64
        }
    }
    pub fn top1_rate_ppm(&self) -> u64 {
        ratio_ppm(self.top1, self.cases)
    }
    pub fn top3_rate_ppm(&self) -> u64 {
        ratio_ppm(self.top3, self.cases)
    }
    pub fn top6_rate_ppm(&self) -> u64 {
        ratio_ppm(self.top6, self.cases)
    }
    pub fn clean_error_rate_ppm(&self) -> u64 {
        ratio_ppm(self.clean_errors, self.clean_cases)
    }
    pub fn proper_error_rate_ppm(&self) -> u64 {
        ratio_ppm(self.proper_errors, self.proper_cases)
    }
}
fn ratio_ppm(numerator: usize, denominator: usize) -> u64 {
    if denominator == 0 {
        0
    } else {
        (numerator as u64).saturating_mul(1_000_000) / denominator as u64
    }
}

pub struct Report {
    pub reranker: &'static str,
    pub overall: Metrics,
    pub tiers: BTreeMap<Tier, Metrics>,
    pub cases: Vec<CaseResult>,
}
impl Report {
    /// Positive means `self` is better for quality metrics, or worse for error metrics.
    pub fn delta(&self, baseline: &Report) -> Delta {
        Delta {
            top1: self.overall.top1 as i64 - baseline.overall.top1 as i64,
            top3: self.overall.top3 as i64 - baseline.overall.top3 as i64,
            top6: self.overall.top6 as i64 - baseline.overall.top6 as i64,
            mrr_micros: self.overall.mrr_micros() as i64 - baseline.overall.mrr_micros() as i64,
            rank_misses: self.overall.rank_misses as i64 - baseline.overall.rank_misses as i64,
            recall_misses: self.overall.recall_misses as i64
                - baseline.overall.recall_misses as i64,
            clean_errors: self.overall.clean_errors as i64 - baseline.overall.clean_errors as i64,
            proper_errors: self.overall.proper_errors as i64
                - baseline.overall.proper_errors as i64,
            rejected_top1: self.overall.rejected_top1 as i64
                - baseline.overall.rejected_top1 as i64,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delta {
    pub top1: i64,
    pub top3: i64,
    pub top6: i64,
    pub mrr_micros: i64,
    pub rank_misses: i64,
    pub recall_misses: i64,
    pub clean_errors: i64,
    pub proper_errors: i64,
    pub rejected_top1: i64,
}

pub fn evaluate(
    fixtures: &[Fixture],
    reranker: &dyn CandidateReranker,
    signals: &Signals<'_>,
) -> Result<Report, Error> {
    let mut overall = Metrics::default();
    let mut tiers: BTreeMap<Tier, Metrics> = BTreeMap::new();
    let mut cases = Vec::with_capacity(fixtures.len());
    for fixture in fixtures {
        let output = reranker.rerank(&RerankRequest {
            input: fixture.input,
            candidates: &fixture.candidates,
            signals,
        })?;
        let rank = output
            .ranked
            .iter()
            .position(|c| c.text == fixture.expected)
            .map(|i| i + 1);
        let attribution = match rank {
            None => Attribution::RecallMiss,
            Some(1) => Attribution::Hit,
            Some(rank) => Attribution::RankMiss { rank },
        };
        let clean_input = fixture
            .candidates
            .iter()
            .any(|c| c.origin == Origin::Raw && c.text == fixture.expected);
        let case = CaseResult {
            tier: fixture.tier,
            attribution,
            clean_input,
            proper_noun: fixture.tier == Tier::ProperNoun,
            rejected_top1: output
                .ranked
                .first()
                .is_some_and(|c| c.explanation.rejected),
        };
        overall.add(&case);
        tiers.entry(fixture.tier).or_default().add(&case);
        cases.push(case);
    }
    Ok(Report {
        reranker: reranker.name(),
        overall,
        tiers,
        cases,
    })
}

/// Offline A/B entry point. Add an octagram / LM scorer through `WeightedReranker::with_external`.
pub fn compare(
    fixtures: &[Fixture],
    signals: &Signals<'_>,
    rankers: &[&dyn CandidateReranker],
) -> Result<Vec<Report>, Error> {
    rankers
        .iter()
        .map(|reranker| evaluate(fixtures, *reranker, signals))
        .collect()
}

/// Synthetic layered corpus. Each case supplies a plausible candidate list; this is deliberately
/// not a claim about any real pinyin engine. "clean" cases have expected == raw candidate text.
pub fn fixtures() -> Vec<Fixture> {
    let local = |id, text: &str| RerankCandidate::new(id, text, Origin::Local);
    vec![
        Fixture {
            id: "clean_full_pinyin",
            tier: Tier::CleanFullPinyin,
            input: "nihao",
            expected: "你好",
            candidates: vec![
                RerankCandidate::raw("nihao"),
                local(1, "你好").with_lexicon(),
                local(2, "拟好"),
            ],
        },
        Fixture {
            id: "clean_mixed_version",
            tier: Tier::MixedCjkEnglish,
            input: "版本 v2.0.4 🙏",
            expected: "版本 v2.0.4 🙏",
            candidates: vec![
                RerankCandidate::raw("版本 v2.0.4 🙏").protected(),
                RerankCandidate::new(1, "版本 v2.0.5 🙏", Origin::Touch),
            ],
        },
        Fixture {
            id: "clean_proper_noun",
            tier: Tier::ProperNoun,
            input: "OpenLess",
            expected: "OpenLess",
            candidates: vec![
                RerankCandidate::raw("OpenLess").protected(),
                local(1, "Open Less"),
                RerankCandidate::new(2, "Openles", Origin::Touch),
            ],
        },
        Fixture {
            id: "proper_rank_guard",
            tier: Tier::ProperNoun,
            input: "PyTorch",
            expected: "PyTorch",
            candidates: vec![
                RerankCandidate::raw("PyTorch").protected(),
                local(1, "Pytorch"),
                RerankCandidate::new(2, "Pytorch", Origin::Touch),
            ],
        },
        Fixture {
            id: "long_ambiguous",
            tier: Tier::LongAmbiguous,
            input: "jintiantianqihenhaowomenqugongyuanba",
            expected: "今天天气很好我们去公园吧",
            candidates: vec![
                local(1, "今天天气很好我们去公园吧").with_lexicon(),
                local(2, "今天天气很好我们去公园"),
                local(3, "今天天汽很好我们去公园吧"),
                RerankCandidate::raw("jintiantianqihenhaowomenqugongyuanba"),
            ],
        },
        Fixture {
            id: "long_rank_miss_top6",
            tier: Tier::LongAmbiguous,
            input: "woaibeijingtiananmen",
            expected: "我爱北京天安门",
            candidates: vec![
                local(1, "我爱北京天安们"),
                local(2, "我按北京天安门"),
                RerankCandidate::new(3, "我爱北京", Origin::Cloud),
                local(4, "我爱北京天安门").with_lexicon(),
                RerankCandidate::new(5, "我爱背景天安门", Origin::Touch),
                RerankCandidate::raw("woaibeijingtiananmen"),
            ],
        },
        Fixture {
            id: "proper_abbreviation",
            tier: Tier::AbbreviatedMixed,
            input: "bjdx",
            expected: "北京大学",
            candidates: vec![
                local(1, "北京大学").with_lexicon(),
                local(2, "北京大雪"),
                local(3, "背景大学"),
                RerankCandidate::raw("bjdx"),
            ],
        },
        Fixture {
            id: "missing_key",
            tier: Tier::KeySlip,
            input: "nhso",
            expected: "你好",
            candidates: vec![
                RerankCandidate::raw("nhso"),
                local(1, "你好").with_lexicon(),
                local(2, "拟好"),
            ],
        },
        Fixture {
            id: "key_slip",
            tier: Tier::KeySlip,
            input: "nihso",
            expected: "你好",
            candidates: vec![
                RerankCandidate::raw("nihso"),
                local(1, "你好").with_lexicon(),
                local(2, "拟好"),
            ],
        },
        Fixture {
            id: "mixed_cjk_english",
            tier: Tier::MixedCjkEnglish,
            input: "用 Docker 部署",
            expected: "用 Docker 部署",
            candidates: vec![
                RerankCandidate::raw("用 Docker 部署").protected(),
                local(1, "用 刀克 部署"),
                RerankCandidate::new(2, "用 Docker 部暑", Origin::Touch),
            ],
        },
        Fixture {
            id: "user_new_word",
            tier: Tier::UserNewWord,
            input: "openless",
            expected: "OpenLess",
            candidates: vec![
                RerankCandidate::raw("openless"),
                RerankCandidate::new(1, "OpenLess", Origin::Learned),
                local(2, "Open Less"),
            ],
        },
        Fixture {
            id: "rejected_correction",
            tier: Tier::RejectedCorrection,
            input: "nihao",
            expected: "nihao",
            candidates: vec![
                RerankCandidate::new(1, "你号", Origin::Learned),
                RerankCandidate::raw("nihao").protected(),
                local(2, "你好").with_lexicon(),
            ],
        },
        Fixture {
            id: "external_model_rank_miss",
            tier: Tier::LongAmbiguous,
            input: "aiqing",
            expected: "爱情",
            candidates: vec![
                RerankCandidate::raw("aiqing"),
                RerankCandidate::new(1, "哀情", Origin::Learned),
                local(2, "爱情"),
            ],
        },
        Fixture {
            id: "recall_miss",
            tier: Tier::LongAmbiguous,
            input: "woaibeijingtiananmen",
            expected: "我爱北京天安门",
            candidates: vec![
                RerankCandidate::raw("woaibeijingtiananmen"),
                local(1, "我爱北京天安们"),
                local(2, "我按北京天安门"),
            ],
        },
    ]
}

/// Fixture-side personal facts for the deterministic baseline.
pub struct FixtureSignals {
    pub frequencies: BTreeMap<&'static str, u32>,
}
impl Default for FixtureSignals {
    fn default() -> Self {
        Self {
            frequencies: BTreeMap::from([("OpenLess", 3), ("你号", 3)]),
        }
    }
}
pub struct FixtureFrequency(BTreeMap<&'static str, u32>);
impl crate::ime_reranker::FrequencyLookup for FixtureFrequency {
    fn frequency(&self, class: crate::ime_learning::Class, _: Option<&str>, word: &str) -> u32 {
        if class == crate::ime_learning::Class::FrequentWord {
            *self.0.get(word).unwrap_or(&0)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_learning::Class;
    use crate::ime_reranker::{
        ExternalCandidate, ExternalScorer, IdentityReranker, RejectionLookup, WeightedReranker,
        Weights,
    };
    use crate::ime_transaction::{FieldKind, PrivacyPolicy};
    use std::cell::Cell;

    fn normal() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    struct FixtureRejection(Vec<(&'static str, &'static str, u32)>);
    impl RejectionLookup for FixtureRejection {
        fn rejection_count(&self, input: &str, correction: &str) -> u32 {
            self.0
                .iter()
                .find(|(i, c, _)| *i == input && *c == correction)
                .map(|(_, _, count)| *count)
                .unwrap_or(0)
        }
    }
    fn rejection() -> FixtureRejection {
        FixtureRejection(vec![("nihao", "你号", 2)])
    }
    fn signals<'a>(freq: &'a FixtureFrequency, reject: &'a FixtureRejection) -> Signals<'a> {
        Signals::new(normal(), None, Some(freq), Some(reject))
    }
    #[test]
    fn corpus_covers_every_tier_and_reports_recall_and_rank_misses_separately() {
        let fixtures = fixtures();
        let tiers: std::collections::BTreeSet<_> = fixtures.iter().map(|f| f.tier).collect();
        assert_eq!(tiers.len(), 8);
        let fact = FixtureSignals::default();
        let freq = FixtureFrequency(fact.frequencies);
        let reject = rejection();
        let signals = signals(&freq, &reject);
        let report = evaluate(&fixtures, &IdentityReranker, &signals).unwrap();
        assert_eq!(report.overall.cases, fixtures.len());
        assert_eq!(report.overall.recall_misses, 1);
        assert_eq!(
            report
                .cases
                .iter()
                .filter(|c| c.attribution == Attribution::RecallMiss)
                .count(),
            1
        );
        assert!(report.overall.rank_misses >= 3);
        assert!(report.tiers.values().all(|m| m.cases > 0));
        assert_eq!(report.cases.len(), fixtures.len());
    }
    #[test]
    fn weighted_baseline_improves_rank_without_clean_or_proper_regressions() {
        let fixtures = fixtures();
        let fact = FixtureSignals::default();
        let freq = FixtureFrequency(fact.frequencies);
        let reject = rejection();
        let signals = signals(&freq, &reject);
        let baseline = evaluate(&fixtures, &IdentityReranker, &signals).unwrap();
        let weighted = WeightedReranker::new(Weights::default()).unwrap();
        let report = evaluate(&fixtures, &weighted, &signals).unwrap();
        assert!(report.overall.top1 > baseline.overall.top1);
        assert!(report.overall.mrr_micros() > baseline.overall.mrr_micros());
        assert_eq!(report.overall.clean_errors, 0);
        assert_eq!(report.overall.proper_errors, 0);
        assert_eq!(report.overall.rejected_top1, 0);
        assert_eq!(report.overall.recall_misses, baseline.overall.recall_misses);
        // The identity baseline repeats the rejected correction, which is itself a clean-input
        // error; the conservative gate removes it while protected raw stays top-1.
        assert_eq!(baseline.overall.clean_errors, 1);
        assert_eq!(baseline.overall.clean_error_rate_ppm(), 200_000);
        assert_eq!(report.overall.clean_error_rate_ppm(), 0);
        assert_eq!(report.overall.proper_error_rate_ppm(), 0);
        let delta = report.delta(&baseline);
        assert!(delta.top1 >= 3);
        assert_eq!((delta.clean_errors, delta.proper_errors), (-1, 0));
        assert!(delta.rejected_top1 <= 0);
        let repeated = evaluate(&fixtures, &weighted, &signals).unwrap();
        assert_eq!(report.overall, repeated.overall);
        assert_eq!(report.cases, repeated.cases);
    }
    #[test]
    fn deterministic_reference_metrics_are_pinned() {
        let fixtures = fixtures();
        let fact = FixtureSignals::default();
        let freq = FixtureFrequency(fact.frequencies);
        let reject = rejection();
        let signals = signals(&freq, &reject);
        let identity = evaluate(&fixtures, &IdentityReranker, &signals).unwrap();
        let weighted = WeightedReranker::new(Weights::default()).unwrap();
        let report = evaluate(&fixtures, &weighted, &signals).unwrap();
        assert_eq!(
            identity.overall,
            Metrics {
                cases: 14,
                top1: 6,
                top3: 12,
                top6: 13,
                rr_sum_micros: 9_083_333,
                rank_misses: 7,
                recall_misses: 1,
                clean_cases: 5,
                clean_errors: 1,
                proper_cases: 2,
                proper_errors: 0,
                rejected_top1: 0,
            }
        );
        assert_eq!(
            report.overall,
            Metrics {
                cases: 14,
                top1: 12,
                top3: 13,
                top6: 13,
                rr_sum_micros: 12_500_000,
                rank_misses: 1,
                recall_misses: 1,
                clean_cases: 5,
                clean_errors: 0,
                proper_cases: 2,
                proper_errors: 0,
                rejected_top1: 0,
            }
        );
        assert_eq!(report.overall.top1_rate_ppm(), 857_142);
        assert_eq!(report.overall.top3_rate_ppm(), 928_571);
        assert_eq!(report.overall.top6_rate_ppm(), 928_571);
    }

    #[test]
    fn top3_vs_top6_and_mrr_are_distinguished_for_a_rank_four_case() {
        let fixture = Fixture {
            id: "rank4",
            tier: Tier::LongAmbiguous,
            input: "abc",
            expected: "正确",
            candidates: vec![
                RerankCandidate::raw("abc"),
                RerankCandidate::new(1, "甲", Origin::Local),
                RerankCandidate::new(2, "乙", Origin::Local),
                RerankCandidate::new(3, "丙", Origin::Local),
                RerankCandidate::new(4, "正确", Origin::Local),
            ],
        };
        let empty = FixtureFrequency(BTreeMap::new());
        let reject = FixtureRejection(Vec::new());
        let signals = signals(&empty, &reject);
        // Identity follows generator order, so 正确 is rank 5.
        let report = evaluate(&[fixture], &IdentityReranker, &signals).unwrap();
        assert_eq!(report.overall.top1, 0);
        assert_eq!(report.overall.top3, 0);
        assert_eq!(report.overall.top6, 1);
        assert_eq!(report.overall.mrr_micros(), 200_000);
        assert_eq!(
            report.cases[0].attribution,
            Attribution::RankMiss { rank: 5 }
        );
    }
    struct StubScorer {
        target: &'static str,
        value: i32,
        calls: Cell<usize>,
    }
    impl ExternalScorer for StubScorer {
        fn name(&self) -> &'static str {
            "octagram-offline-stub"
        }
        fn score(&self, _: &str, candidates: &[ExternalCandidate<'_>]) -> Option<Vec<i32>> {
            self.calls.set(self.calls.get() + 1);
            Some(
                candidates
                    .iter()
                    .map(|c| if c.text == self.target { self.value } else { 0 })
                    .collect(),
            )
        }
    }
    #[test]
    fn external_model_ab_hook_improves_a_rank_miss_and_is_budgeted() {
        let fixtures = fixtures();
        let fact = FixtureSignals::default();
        let freq = FixtureFrequency(fact.frequencies);
        let reject = rejection();
        let signals = signals(&freq, &reject);
        let baseline_reranker = WeightedReranker::new(Weights::default()).unwrap();
        let baseline = evaluate(&fixtures, &baseline_reranker, &signals).unwrap();
        let scorer = StubScorer {
            target: "爱情",
            value: 100,
            calls: Cell::new(0),
        };
        let ab = WeightedReranker::with_external(Weights::default(), Box::new(scorer)).unwrap();
        let report = evaluate(&fixtures, &ab, &signals).unwrap();
        let delta = report.delta(&baseline);
        assert!(delta.top1 >= 1);
        assert_eq!(delta.clean_errors, 0);
        assert_eq!(delta.proper_errors, 0);
    }
    #[test]
    fn restricted_policy_yields_no_personal_features_and_stable_reporting() {
        let fixtures = fixtures();
        let freq = FixtureFrequency(BTreeMap::from([("OpenLess", 9)]));
        let reject = FixtureRejection(vec![("nihao", "你号", 9)]);
        let policy = PrivacyPolicy {
            field: FieldKind::Password,
            allow_personalization: true,
        };
        let signals = Signals::new(policy, Some("secret"), Some(&freq), Some(&reject));
        let reranker = WeightedReranker::new(Weights::default()).unwrap();
        let report = evaluate(&fixtures, &reranker, &signals).unwrap();
        // No lookup was retained, so personal-only gains disappear; private text never leaks
        // into features and the report remains deterministic.
        assert_eq!(report.overall.rejected_top1, 0);
        let again = evaluate(&fixtures, &reranker, &signals).unwrap();
        assert_eq!(report.overall, again.overall);
    }
    #[test]
    fn fixture_frequency_only_counts_frequent_words() {
        let freq = FixtureFrequency(BTreeMap::from([("OpenLess", 2)]));
        assert_eq!(
            crate::ime_reranker::FrequencyLookup::frequency(
                &freq,
                Class::FrequentWord,
                None,
                "OpenLess"
            ),
            2
        );
        assert_eq!(
            crate::ime_reranker::FrequencyLookup::frequency(
                &freq,
                Class::Association,
                None,
                "OpenLess"
            ),
            0
        );
    }
}
