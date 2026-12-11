//! Offline end-to-end engine callback benchmark. Corpus must be licensed/synthetic; warmup is
//! excluded, errors propagate, and latencies measure the callback (not physical frame presentation).
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Instant;

pub struct OfflineCase<'a> {
    pub input: &'a str,
    pub expected: &'a str,
    /// Explicit no-typo corpus annotation, NOT inferred from engine output. Pinyin input may
    /// differ from expected Chinese. A top-1 deviation is a clean-set ERROR, not evidence of
    /// a newly introduced automatic rewrite. Use evaluate_paired for that attribution.
    pub clean: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineReport {
    pub corpus_sha256: String,
    pub observations: usize,
    pub top1_hits: usize,
    pub top5_hits: usize,
    pub character_edits: usize,
    pub reference_characters: usize,
    pub clean_cases: usize,
    pub clean_errors: usize,
    pub warm_p50_us: u64,
    pub warm_p95_us: u64,
}
impl OfflineReport {
    pub fn top1_ppm(&self) -> u64 {
        super::ratio_ppm(self.top1_hits, self.observations)
    }
    pub fn top5_ppm(&self) -> u64 {
        super::ratio_ppm(self.top5_hits, self.observations)
    }
    /// Corpus-weighted Unicode scalar Levenshtein CER; insertions can make CER exceed 100%.
    pub fn cer_ppm(&self) -> u64 {
        super::ratio_ppm(self.character_edits, self.reference_characters)
    }
    pub fn clean_error_ppm(&self) -> u64 {
        super::ratio_ppm(self.clean_errors, self.clean_cases)
    }
    fn observe(&mut self, case: &OfflineCase<'_>, candidates: &[String]) {
        self.observations += 1;
        let top1 = candidates.first().map(String::as_str).unwrap_or("");
        self.top1_hits += usize::from(top1 == case.expected);
        self.top5_hits += usize::from(candidates.iter().take(5).any(|c| c == case.expected));
        self.character_edits += character_distance(top1, case.expected);
        self.reference_characters += case.expected.chars().count();
        if case.clean {
            self.clean_cases += 1;
            self.clean_errors += usize::from(top1 != case.expected);
        }
    }
}
pub fn character_distance(a: &str, b: &str) -> usize {
    let b: Vec<_> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ac) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, bc) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ac != *bc));
            diagonal = above;
        }
    }
    row[b.len()]
}
/// Nearest-rank quantile, including singleton and small samples. No interpolation/round-to-zero.
fn percentile(sorted: &[u64], percent: usize) -> u64 {
    sorted[(sorted.len() * percent).div_ceil(100).saturating_sub(1)]
}
pub fn benchmark_offline(
    cases: &[OfflineCase<'_>],
    warmup_rounds: usize,
    measured_rounds: usize,
    mut engine: impl FnMut(&str) -> Result<Vec<String>, String>,
) -> Result<OfflineReport, String> {
    if cases.is_empty()
        || measured_rounds == 0
        || warmup_rounds == 0
        || cases.iter().any(|c| c.expected.is_empty())
    {
        return Err("nonempty corpus/reference, warmup and measured rounds required".into());
    }
    let count = cases
        .len()
        .checked_mul(measured_rounds)
        .filter(|n| *n <= 1_000_000)
        .ok_or("benchmark observation limit")?;
    if warmup_rounds > 10_000 {
        return Err("warmup limit".into());
    }
    let mut hash = Sha256::new();
    for c in cases {
        for text in [c.input, c.expected] {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        }
        hash.update([u8::from(c.clean)]);
    }
    let mut report = OfflineReport {
        corpus_sha256: hex::encode(hash.finalize()),
        ..Default::default()
    };
    for _ in 0..warmup_rounds {
        for c in cases {
            engine(c.input)?;
        }
    }
    let mut latencies = Vec::with_capacity(count);
    for _ in 0..measured_rounds {
        for c in cases {
            let start = Instant::now();
            let candidates = engine(c.input)?;
            latencies.push(u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX));
            report.observe(c, &candidates);
        }
    }
    latencies.sort_unstable();
    report.warm_p50_us = percentile(&latencies, 50);
    report.warm_p95_us = percentile(&latencies, 95);
    Ok(report)
}
#[derive(Clone, Copy)]
pub struct RegressionBudget {
    pub quality_drop_ppm: u64,
    pub error_increase_ppm: u64,
    pub latency_increase_us: u64,
    pub max_warm_p95_us: u64,
}
/// Return ALL regressions. Never silently compare different corpora or empty reports.
pub fn assert_no_regression(
    current: &OfflineReport,
    baseline: &OfflineReport,
    budget: RegressionBudget,
) -> Result<(), Vec<&'static str>> {
    let mut errors = vec![];
    if current.observations == 0
        || baseline.observations == 0
        || current.corpus_sha256.is_empty()
        || current.corpus_sha256 != baseline.corpus_sha256
    {
        errors.push("incomparable corpus");
    }
    if current.top1_ppm().saturating_add(budget.quality_drop_ppm) < baseline.top1_ppm() {
        errors.push("top1");
    }
    if current.top5_ppm().saturating_add(budget.quality_drop_ppm) < baseline.top5_ppm() {
        errors.push("top5");
    }
    if current.cer_ppm() > baseline.cer_ppm().saturating_add(budget.error_increase_ppm) {
        errors.push("cer");
    }
    if current.clean_error_ppm()
        > baseline
            .clean_error_ppm()
            .saturating_add(budget.error_increase_ppm)
    {
        errors.push("clean_error");
    }
    if current.warm_p50_us
        > baseline
            .warm_p50_us
            .saturating_add(budget.latency_increase_us)
    {
        errors.push("warm_p50");
    }
    if current.warm_p95_us
        > baseline
            .warm_p95_us
            .saturating_add(budget.latency_increase_us)
        || current.warm_p95_us > budget.max_warm_p95_us
    {
        errors.push("warm_p95");
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// One independently annotated corpus case. Never treat repeated timing rounds as independent
/// quality observations (in particular when computing a future statistical release gate).
pub struct PairedCase<'a> {
    pub case: OfflineCase<'a>,
    pub proper_name: bool,
}
pub struct TreatmentOutput {
    pub candidates: Vec<String>,
    /// Actual automatic rewrite event, not inferred from a different top-1 ranking.
    pub automatic_rewrite: bool,
}
#[derive(Default, Debug, PartialEq, Eq, Serialize)]
pub struct PairedStratum {
    pub cases: usize,
    pub baseline_errors: usize,
    pub treatment_errors: usize,
    pub fixed_baseline_errors: usize,
    pub introduced_errors: usize,
    pub automatic_rewrites: usize,
    pub introduced_automatic_errors: usize,
    pub changed_existing_errors: usize,
}
impl PairedStratum {
    /// Clean-case denominator, NOT just the (selected) automatic rewrite events.
    pub fn introduced_automatic_error_ppm(&self) -> u64 {
        super::ratio_ppm(self.introduced_automatic_errors, self.cases)
    }
    fn observe(&mut self, baseline: &str, treatment: &str, gold: &str, automatic: bool) {
        self.cases += 1;
        self.baseline_errors += usize::from(baseline != gold);
        self.treatment_errors += usize::from(treatment != gold);
        self.fixed_baseline_errors += usize::from(baseline != gold && treatment == gold);
        let introduced = baseline == gold && treatment != gold;
        self.introduced_errors += usize::from(introduced);
        self.automatic_rewrites += usize::from(automatic);
        self.introduced_automatic_errors += usize::from(automatic && introduced);
        self.changed_existing_errors +=
            usize::from(baseline != gold && treatment != gold && baseline != treatment);
    }
}
#[derive(Default, Debug, PartialEq, Eq, Serialize)]
pub struct PairedReport {
    pub corpus_sha256: String,
    pub all: PairedStratum,
    pub clean: PairedStratum,
    pub clean_proper_names: PairedStratum,
}
/// Pair by case, before aggregating. Callbacks must use isolated/reset engine sessions, identical
/// resources and the same input. This measures attribution, not on-device latency or PSS.
/// No confidence-bound release claim is made from a synthetic or non-independent corpus.
pub fn evaluate_paired(
    cases: &[PairedCase<'_>],
    mut baseline: impl FnMut(&str) -> Result<Vec<String>, String>,
    mut treatment: impl FnMut(&str) -> Result<TreatmentOutput, String>,
) -> Result<PairedReport, String> {
    if cases.is_empty()
        || cases.len() > 1_000_000
        || cases.iter().any(|c| c.case.expected.is_empty())
    {
        return Err("invalid paired corpus".into());
    }
    let mut report = PairedReport::default();
    let mut hash = Sha256::new();
    for c in cases {
        let b = baseline(c.case.input)?;
        let t = treatment(c.case.input)?;
        let b = b.first().map(String::as_str).unwrap_or("");
        let top = t.candidates.first().map(String::as_str).unwrap_or("");
        report
            .all
            .observe(b, top, c.case.expected, t.automatic_rewrite);
        if c.case.clean {
            report
                .clean
                .observe(b, top, c.case.expected, t.automatic_rewrite);
            if c.proper_name {
                report
                    .clean_proper_names
                    .observe(b, top, c.case.expected, t.automatic_rewrite);
            }
        }
        for text in [c.case.input, c.case.expected] {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        }
        hash.update([u8::from(c.case.clean), u8::from(c.proper_name)]);
    }
    report.corpus_sha256 = hex::encode(hash.finalize());
    Ok(report)
}

/// Byte-length buckets for correction replay. The callback must report an actual search
/// fallback, not infer it from empty candidates. Timings are host elapsed time, NOT device CPU.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct CorrectionLengthBucket {
    pub max_bytes: usize,
    pub corpus_sha256: String,
    pub observations: usize,
    pub fallbacks: usize,
    pub warm_p99_ns: u64,
}
pub fn benchmark_correction_lengths(
    inputs: &[String],
    warmup_rounds: usize,
    measured_rounds: usize,
    mut search: impl FnMut(&str) -> Result<bool, String>,
) -> Result<Vec<CorrectionLengthBucket>, String> {
    const LIMITS: [usize; 5] = [4, 8, 16, 32, 64];
    if inputs.is_empty()
        || inputs.iter().any(|s| s.is_empty() || s.len() > 64)
        || warmup_rounds == 0
        || warmup_rounds > 10_000
        || measured_rounds == 0
        || inputs
            .len()
            .checked_mul(measured_rounds)
            .is_none_or(|n| n > 1_000_000)
    {
        return Err("invalid correction benchmark corpus/rounds".into());
    }
    let mut buckets: Vec<_> = LIMITS
        .into_iter()
        .map(|max_bytes| CorrectionLengthBucket {
            max_bytes,
            ..Default::default()
        })
        .collect();
    let mut hashes: [Sha256; 5] = Default::default();
    for raw in inputs {
        let index = LIMITS.iter().position(|limit| raw.len() <= *limit).unwrap();
        hashes[index].update((raw.len() as u64).to_le_bytes());
        hashes[index].update(raw.as_bytes());
    }
    for (bucket, hash) in buckets.iter_mut().zip(hashes) {
        bucket.corpus_sha256 = hex::encode(hash.finalize());
    }
    let mut times: [Vec<u64>; 5] = Default::default();
    for _ in 0..warmup_rounds {
        for raw in inputs {
            search(raw)?;
        }
    }
    for _ in 0..measured_rounds {
        for raw in inputs {
            let index = LIMITS.iter().position(|limit| raw.len() <= *limit).unwrap();
            let start = Instant::now();
            let fallback = search(raw)?;
            times[index].push(start.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            buckets[index].observations += 1;
            buckets[index].fallbacks += usize::from(fallback);
        }
    }
    for (bucket, times) in buckets.iter_mut().zip(&mut times) {
        times.sort_unstable();
        if !times.is_empty() {
            bucket.warm_p99_ns = percentile(times, 99);
        }
    }
    Ok(buckets)
}

/// Full five-bucket gate. Empty/mismatched buckets cannot silently pass. Compare only the
/// same host/profile: these elapsed timings cannot establish an ARM64 CPU P99 SLA.
pub fn assert_correction_length_regression(
    current: &[CorrectionLengthBucket],
    baseline: &[CorrectionLengthBucket],
    fallback_increase_ppm: u64,
    latency_increase_ns: u64,
    max_p99_ns: u64,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    if current.len() != 5 || baseline.len() != 5 {
        return Err(vec!["five correction byte buckets required".into()]);
    }
    for ((current, baseline), max_bytes) in current.iter().zip(baseline).zip([4, 8, 16, 32, 64]) {
        if current.max_bytes != max_bytes
            || baseline.max_bytes != max_bytes
            || current.observations == 0
            || baseline.observations == 0
            || current.fallbacks > current.observations
            || baseline.fallbacks > baseline.observations
            || current.corpus_sha256.is_empty()
            || current.corpus_sha256 != baseline.corpus_sha256
        {
            errors.push(format!("{max_bytes}: incomparable correction corpus"));
            continue;
        }
        if super::ratio_ppm(current.fallbacks, current.observations)
            > super::ratio_ppm(baseline.fallbacks, baseline.observations)
                .saturating_add(fallback_increase_ppm)
        {
            errors.push(format!("{max_bytes}: fallback"));
        }
        if current.warm_p99_ns > baseline.warm_p99_ns.saturating_add(latency_increase_ns)
            || current.warm_p99_ns > max_p99_ns
        {
            errors.push(format!("{max_bytes}: warm_p99"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
#[path = "correction_oracle.rs"]
mod correction_oracle;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paired_attributes_existing_errors_new_auto_errors_and_proper_names_separately() {
        let cases: Vec<_> = (0..5)
            .map(|i| PairedCase {
                case: OfflineCase {
                    input: ["old", "new", "fixed", "rank", "typo"][i],
                    expected: "gold",
                    clean: i != 4,
                },
                proper_name: i == 1,
            })
            .collect();
        let report = evaluate_paired(
            &cases,
            |input| {
                Ok(vec![if matches!(input, "old" | "fixed" | "typo") {
                    "bad"
                } else {
                    "gold"
                }
                .into()])
            },
            |input| {
                Ok(TreatmentOutput {
                    candidates: vec![if input == "fixed" { "gold" } else { "other" }.into()],
                    automatic_rewrite: input != "rank",
                })
            },
        )
        .unwrap();
        assert_eq!(report.all.baseline_errors, 3);
        assert_eq!(report.clean.baseline_errors, 2);
        assert_eq!(report.clean.introduced_errors, 2);
        assert_eq!(report.clean.introduced_automatic_errors, 1);
        assert_eq!(report.clean.fixed_baseline_errors, 1);
        assert_eq!(report.clean.changed_existing_errors, 1);
        assert_eq!(report.clean.introduced_automatic_error_ppm(), 250_000);
        assert_eq!(report.clean_proper_names.cases, 1);
        assert_eq!(report.clean_proper_names.introduced_automatic_errors, 1);
        assert_eq!(report.corpus_sha256.len(), 64);
    }
    #[test]
    fn paired_errors_propagate_and_empty_output_is_an_error_not_an_auto_event() {
        let c = [PairedCase {
            case: OfflineCase {
                input: "a",
                expected: "a",
                clean: true,
            },
            proper_name: false,
        }];
        assert!(evaluate_paired(&c, |_| Err("engine".into()), |_| unreachable!()).is_err());
        let r = evaluate_paired(
            &c,
            |_| Ok(vec!["a".into()]),
            |_| {
                Ok(TreatmentOutput {
                    candidates: vec![],
                    automatic_rewrite: false,
                })
            },
        )
        .unwrap();
        assert_eq!(r.clean.introduced_errors, 1);
        assert_eq!(r.clean.introduced_automatic_errors, 0);
    }
    #[test]
    fn unicode_cer_insertion_deletion_substitution_and_empty() {
        assert_eq!(character_distance("你好🙂", "你号🙂"), 1);
        assert_eq!(character_distance("好好", "好"), 1);
        assert_eq!(character_distance("", "你好"), 2);
        assert_eq!(character_distance("abc", ""), 3);
        assert_eq!(character_distance("é", "e\u{301}"), 2); // explicitly scalar, not normalized
    }
    #[test]
    fn exact_metrics_empty_output_top5_boundary_and_warmup_exclusion() {
        let cases = [
            OfflineCase {
                input: "你好",
                expected: "你好",
                clean: true,
            },
            OfflineCase {
                input: "hao",
                expected: "好",
                clean: false,
            },
        ];
        let mut calls = 0;
        let report = benchmark_offline(&cases, 2, 3, |input| {
            calls += 1;
            Ok(if input == "你好" {
                vec!["你号".into(), "你好".into()]
            } else {
                vec![]
            })
        })
        .unwrap();
        assert_eq!(calls, 10);
        assert_eq!(
            (report.observations, report.top1_hits, report.top5_hits),
            (6, 0, 3)
        );
        assert_eq!(
            (report.character_edits, report.reference_characters),
            (6, 9)
        );
        assert_eq!(report.cer_ppm(), 666_666);
        assert_eq!(report.clean_error_ppm(), 1_000_000);
        assert!(report.warm_p95_us >= report.warm_p50_us);
        let mut r = OfflineReport::default();
        r.observe(&cases[1], &["1", "2", "3", "4", "好"].map(String::from));
        assert_eq!(r.top5_hits, 1);
        r.observe(
            &cases[1],
            &["1", "2", "3", "4", "5", "好"].map(String::from),
        );
        assert_eq!(r.top5_hits, 1);
    }
    #[test]
    fn percentile_and_all_regression_gates() {
        assert_eq!(percentile(&[7], 95), 7);
        assert_eq!(percentile(&(1..=20).collect::<Vec<_>>(), 95), 19);
        assert_eq!(percentile(&[1, 2], 50), 1);
        let base = OfflineReport {
            corpus_sha256: "same".into(),
            observations: 1,
            top1_hits: 1,
            top5_hits: 1,
            reference_characters: 1,
            clean_cases: 1,
            warm_p50_us: 10,
            warm_p95_us: 20,
            ..Default::default()
        };
        let budget = RegressionBudget {
            quality_drop_ppm: 0,
            error_increase_ppm: 0,
            latency_increase_us: 0,
            max_warm_p95_us: 12_000,
        };
        assert_eq!(assert_no_regression(&base, &base, budget), Ok(()));
        let bad = OfflineReport {
            top1_hits: 0,
            top5_hits: 0,
            character_edits: 1,
            clean_errors: 1,
            warm_p50_us: 11,
            warm_p95_us: 21,
            ..base.clone()
        };
        assert_eq!(
            assert_no_regression(&bad, &base, budget).unwrap_err(),
            vec!["top1", "top5", "cer", "clean_error", "warm_p50", "warm_p95"]
        );
        assert!(assert_no_regression(&OfflineReport::default(), &base, budget).is_err());
    }
    #[test]
    fn invalid_corpora_and_engine_failures_do_not_pass() {
        let c = [OfflineCase {
            input: "好",
            expected: "好",
            clean: true,
        }];
        assert!(benchmark_offline(&c, 1, 1, |_| Err("engine failed".into())).is_err());
        assert!(benchmark_offline(&c, 0, 1, |_| Ok(vec![])).is_err());
        assert!(benchmark_offline(&c, 1, 0, |_| Ok(vec![])).is_err());
        assert!(benchmark_offline(&[], 1, 1, |_| Ok(vec![])).is_err());
    }
}
