//! Independent small-graph oracle: enumerate edited strings, THEN segment them. Does not
//! reuse the production trie, beam, state expansion, final selection, or deduplication.
use super::*;
use crate::ime_correction::*;
use std::{collections::BTreeMap, time::Duration};

fn stamp() -> Stamp {
    Stamp {
        editor_epoch: 1,
        composition_id: 1,
        input_rev: 1,
        layout_gen: 1,
        schema_gen: 1,
        model_gen: 1,
    }
}
type Identity = (String, Vec<u8>, bool);
fn segment(
    words: &[&str],
    text: &str,
    at: usize,
    boundaries: &mut Vec<u8>,
    crossed: Option<usize>,
    edit_cost: f32,
    out: &mut BTreeMap<Identity, f32>,
) {
    let lm = 0.35 * ((words.len() + 1) as f32).ln() + 0.15;
    if at == text.len() {
        let key = (text.into(), boundaries.clone(), true);
        let cost = edit_cost + lm * boundaries.len() as f32;
        out.entry(key)
            .and_modify(|c| *c = c.min(cost))
            .or_insert(cost);
        return;
    }
    let rest = &text[at..];
    if words.iter().any(|w| w.starts_with(rest)) && !words.contains(&rest) {
        let key = (text.into(), boundaries.clone(), false);
        let cost = edit_cost + lm * boundaries.len() as f32;
        out.entry(key)
            .and_modify(|c| *c = c.min(cost))
            .or_insert(cost);
    }
    for word in words {
        let end = at + word.len();
        // A transpose is a single trie arc pair and cannot cross a syllable close.
        if rest.starts_with(word) && crossed != Some(end) {
            boundaries.push(end as u8);
            segment(words, text, end, boundaries, crossed, edit_cost, out);
            boundaries.pop();
        }
    }
}
fn oracle(words: &[&str], raw: &str) -> BTreeMap<Identity, f32> {
    let mut out = BTreeMap::new();
    let mut add = |text: String, cost, crossed| {
        segment(words, &text, 0, &mut Vec::new(), crossed, cost, &mut out);
    };
    // Full one-edit I/D/S/T graph; all test inputs are 4..15 bytes, so max_edits=1.
    for i in 0..=raw.len() {
        for c in b'a'..=b'z' {
            let mut t = raw.to_string();
            t.insert(i, c as char);
            add(t, 2.6, None);
        }
    }
    for i in 0..raw.len() {
        let mut t = raw.to_string();
        t.remove(i);
        add(t, 2.8, None);
        // The small physical layout below admits only a <-> s substitutions.
        if matches!(raw.as_bytes()[i], b'a' | b's') {
            let mut t = raw.as_bytes().to_vec();
            t[i] = if t[i] == b'a' { b's' } else { b'a' };
            add(String::from_utf8(t).unwrap(), 1.9, None);
        }
        if i + 1 < raw.len() && raw.as_bytes()[i] != raw.as_bytes()[i + 1] {
            let mut t = raw.as_bytes().to_vec();
            t.swap(i, i + 1);
            add(String::from_utf8(t).unwrap(), 2.2, Some(i + 1));
        }
    }
    out
}
fn geometry() -> Geometry {
    Geometry::new(
        vec![
            KeyGeometry {
                letter: b'a',
                center: [0., 0.],
                hit: Rect {
                    min: [-0.5, -0.5],
                    max: [0.5, 0.5],
                },
                cluster: 0,
            },
            KeyGeometry {
                letter: b's',
                center: [1., 0.],
                hit: Rect {
                    min: [0.5, -0.5],
                    max: [1.5, 0.5],
                },
                cluster: 0,
            },
        ],
        vec![Rect {
            min: [-0.5, -0.5],
            max: [1.5, 0.5],
        }],
        1,
    )
    .unwrap()
}
#[test]
fn full_ids_t_small_graph_matches_independent_oracle() {
    let words = ["ni", "hao", "ha", "o", "sa", "an"];
    let trie = Syllables::new(&words).unwrap();
    let mut seen = [false; 4];
    for raw in [
        "niho", "nnihao", "nihso", "nihoa", "nihao", "nisa", "nian", "niha",
    ] {
        let expected = oracle(&words, raw);
        let actual = Workspace::default().search(
            raw,
            stamp(),
            stamp(),
            &trie,
            Some(&geometry()),
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(actual.fallback, None, "{raw}");
        assert_eq!(
            actual.repairs.len(),
            expected.len().min(4),
            "{raw}: {actual:?}"
        );
        let mut costs: Vec<_> = expected.values().copied().collect();
        costs.sort_by(f32::total_cmp);
        let cutoff = costs.get(3).copied().unwrap_or(f32::INFINITY);
        let mut unique = std::collections::BTreeSet::new();
        for r in &actual.repairs {
            let key = (r.spelling.clone(), r.boundaries.clone(), r.complete);
            assert!(unique.insert(key.clone()));
            let cost = expected
                .get(&key)
                .unwrap_or_else(|| panic!("{raw}: unexpected {r:?}"));
            assert!((r.cost - cost).abs() < 1e-5, "{raw}: {r:?} != {cost}");
            assert!(r.cost <= cutoff + 1e-5);
            for a in &r.alignment {
                match a.op {
                    EditOp::Insert => seen[0] = true,
                    EditOp::Delete => seen[1] = true,
                    EditOp::Substitute => seen[2] = true,
                    EditOp::Transpose => seen[3] = true,
                    _ => {}
                }
            }
        }
    }
    assert!(
        seen.into_iter().all(|v| v),
        "all four edit operations must be exercised"
    );
}
#[test]
fn correction_byte_buckets_warmup_fallback_and_bounded_workspace_regression() {
    let inputs: Vec<_> = [4, 8, 16, 32, 64]
        .into_iter()
        .map(|n| "n".repeat(n))
        .collect();
    let trie = Syllables::new(&["ni", "hao"]).unwrap();
    let mut workspace = Workspace::default();
    let allocated = workspace.allocated_bytes();
    let mut calls = 0;
    let report = benchmark_correction_lengths(&inputs, 1, 3, |raw| {
        calls += 1;
        let r = workspace.search(
            raw,
            stamp(),
            stamp(),
            &trie,
            None,
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(workspace.allocated_bytes(), allocated);
        Ok(r.fallback.is_some())
    })
    .unwrap();
    assert_eq!(calls, 20);
    assert_correction_length_regression(&report, &report, 0, 0, u64::MAX).unwrap();
    let mut regressed = report.clone();
    regressed[0].fallbacks = 1;
    regressed[1].warm_p99_ns = report[1].warm_p99_ns + 1;
    regressed[2].corpus_sha256 = "different corpus".into();
    assert_eq!(
        assert_correction_length_regression(&regressed, &report, 0, 0, u64::MAX).unwrap_err(),
        [
            "4: fallback",
            "8: warm_p99",
            "16: incomparable correction corpus"
        ]
    );
    assert!(assert_correction_length_regression(&[], &report, 0, 0, u64::MAX).is_err());
    assert_eq!(
        report.iter().map(|b| b.max_bytes).collect::<Vec<_>>(),
        [4, 8, 16, 32, 64]
    );
    assert!(report
        .iter()
        .all(|b| b.observations == 3 && b.fallbacks == 0));
    let r = benchmark_correction_lengths(&inputs, 1, 2, |_| Ok(true)).unwrap();
    assert!(r.iter().all(|b| b.observations == 2 && b.fallbacks == 2));
    assert!(benchmark_correction_lengths(&["x".repeat(65)], 1, 1, |_| unreachable!()).is_err());
    assert!(benchmark_correction_lengths(&inputs, 1, 1, |_| Err("engine".into())).is_err());
}
