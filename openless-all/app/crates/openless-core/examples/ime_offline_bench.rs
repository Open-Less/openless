//! --real-rime LIB DATA [--baseline REPORT] runs actual native replay and paired gates.
//! --synthetic is an explicitly labelled smoke test, never a real-engine release pass.
use openless_core::ime_eval_harness::{
    assert_no_regression, benchmark_offline, OfflineCase, OfflineReport, RegressionBudget,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--real-rime") {
        return real_replay(&args[1..]);
    }
    if args
        .first()
        .is_none_or(|a| a != "--synthetic" && a != "--correction-lengths")
    {
        return Err("usage: ime_offline_bench --real-rime LIB DATA [--baseline REPORT] | --synthetic [--baseline REPORT] | --correction-lengths (search-only smoke)".into());
    }
    if args.first().is_some_and(|a| a == "--synthetic") {
        args.remove(0);
    }
    if args.as_slice() == ["--correction-lengths"] {
        use openless_core::ime_correction::{Stamp, Syllables, Workspace};
        use openless_core::ime_eval_harness::benchmark_correction_lengths;
        use std::time::Duration;
        let inputs: Vec<_> = [4, 8, 16, 32, 64]
            .into_iter()
            .map(|n| "nihao".repeat(13)[..n].to_string())
            .collect();
        let trie = Syllables::new(&["ni", "hao", "ha", "o"]).ok_or("invalid fixture")?;
        let stamp = Stamp {
            editor_epoch: 1,
            composition_id: 1,
            input_rev: 1,
            layout_gen: 1,
            schema_gen: 1,
            model_gen: 1,
        };
        let mut workspace = Workspace::default();
        let report = benchmark_correction_lengths(&inputs, 100, 1000, |raw| {
            Ok(workspace
                .search(
                    raw,
                    stamp,
                    stamp,
                    &trie,
                    None,
                    &[],
                    true,
                    Duration::from_millis(2),
                )
                .fallback
                .is_some())
        })?;
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "mode":"correction_search_only_smoke_not_release", "length_buckets":report
            }))?
        );
        return Ok(());
    }
    let cases = [
        OfflineCase {
            input: "nihao",
            expected: "你好",
            clean: true,
        },
        OfflineCase {
            input: "haohao",
            expected: "好好",
            clean: true,
        },
        OfflineCase {
            input: "OpenLess",
            expected: "OpenLess",
            clean: true,
        },
        OfflineCase {
            input: "nihso",
            expected: "你好",
            clean: false,
        },
    ];
    let report = benchmark_offline(&cases, 100, 1000, |input| {
        Ok(match input {
            "nihao" | "nihso" => vec!["你好".into(), "拟好".into()],
            "haohao" => vec!["好好".into(), "好号".into()],
            _ => vec![input.into()],
        })
    })?;
    if !args.is_empty() {
        if args.len() != 2 || args[0] != "--baseline" {
            return Err(
                "usage: ime_offline_bench [--baseline report.json | --correction-lengths]".into(),
            );
        }
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&args[1])?)?;
        if saved["mode"] != "synthetic_smoke_not_release" {
            return Err("synthetic baseline must be explicitly labelled synthetic".into());
        }
        let baseline: OfflineReport = serde_json::from_value(saved["report"].clone())?;
        assert_no_regression(
            &report,
            &baseline,
            RegressionBudget {
                quality_drop_ppm: 0,
                error_increase_ppm: 0,
                latency_increase_us: 100,
                max_warm_p95_us: 12_000,
            },
        )
        .map_err(|errors| format!("regressions: {}", errors.join(", ")))?;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"mode":"synthetic_smoke_not_release", "report":report})
        )?
    );
    Ok(())
}
fn real_replay(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use openless_core::ime_eval_harness::*;
    use std::cell::RefCell;
    if args.len() != 2 && !(args.len() == 4 && args[2] == "--baseline") {
        return Err("--real-rime LIB DATA [--baseline REPORT]".into());
    }
    let replay = RefCell::new(NativeReplay::start(&args[0], &args[1])?);
    let cases = real_replay_cases();
    let summary = RefCell::new(ReplayPolicySummary::default());
    let paired = evaluate_paired(
        &cases,
        |raw| replay.borrow_mut().decode("baseline", raw),
        |raw| replay_treatment(&mut replay.borrow_mut(), raw, &mut summary.borrow_mut()),
    )?;
    let corpus: Vec<_> = cases
        .iter()
        .map(|c| OfflineCase {
            input: c.case.input,
            expected: c.case.expected,
            clean: c.case.clean,
        })
        .collect();
    let baseline = benchmark_offline(&corpus, 1, 3, |raw| {
        replay.borrow_mut().decode("baseline", raw)
    })?;
    let treatment = benchmark_offline(&corpus, 1, 3, |raw| {
        Ok(replay_treatment(&mut replay.borrow_mut(), raw, &mut summary.borrow_mut())?.candidates)
    })?;
    let inputs: Vec<_> = cases.iter().map(|c| c.case.input.to_owned()).collect();
    let buckets = benchmark_correction_lengths(&inputs, 1, 3, |raw| {
        let before = summary.borrow().search_fallbacks;
        replay_treatment(&mut replay.borrow_mut(), raw, &mut summary.borrow_mut())?;
        Ok(summary.borrow().search_fallbacks > before)
    })?;
    // Real native timing includes IPC; compare only on the same host/transport, never ARM SLA.
    if args.len() == 4 {
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&args[3])?)?;
        if saved["engine"] != replay.borrow().identity
            || saved["policy"] != "production_correction_shadow_exact_first_v1"
        {
            return Err("incomparable real engine/resources/policy".into());
        }
        let previous: OfflineReport = serde_json::from_value(saved["treatment"].clone())?;
        assert_no_regression(
            &treatment,
            &previous,
            RegressionBudget {
                quality_drop_ppm: 0,
                error_increase_ppm: 0,
                latency_increase_us: 10_000,
                max_warm_p95_us: 1_000_000,
            },
        )
        .map_err(|e| format!("real replay regression: {e:?}"))?;
        let previous_buckets: Vec<CorrectionLengthBucket> =
            serde_json::from_value(saved["length_buckets"].clone())?;
        assert_correction_length_regression(
            &buckets,
            &previous_buckets,
            0,
            20_000_000,
            1_000_000_000,
        )
        .map_err(|e| format!("real byte-bucket regression: {e:?}"))?;
    }
    let passed = paired.clean.introduced_errors == 0;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "mode":"real_native_replay", "small_authored_smoke_not_release_accuracy":true,
            "engine":replay.borrow().identity, "policy":"production_correction_shadow_exact_first_v1",
            "baseline":baseline,"treatment":treatment,"paired":paired,"length_buckets":buckets,
            "fallback_and_policy_summary":*summary.borrow(),"gate_passed":passed
        }))?
    );
    if !passed {
        return Err("real paired clean-set regression".into());
    }
    Ok(())
}
