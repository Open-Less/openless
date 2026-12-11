//! Synthetic smoke benchmark ONLY, not real pinyin/ASR accuracy or a device latency claim.
//! Replace the callback with the licensed local engine under evaluation for release baselines.
use openless_core::ime_eval_harness::{
    assert_no_regression, benchmark_offline, OfflineCase, OfflineReport, RegressionBudget,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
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
        println!("{}", serde_json::to_string_pretty(&report)?);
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
        let baseline: OfflineReport = serde_json::from_slice(&std::fs::read(&args[1])?)?;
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
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
