use super::*;
#[test]
fn unique_top_four_refills_after_duplicate_derivations_and_keeps_cheapest() {
    let make = |text: &str, cost| Reading {
        spelling: text.into(),
        boundaries: vec![1],
        alignment: vec![],
        cost,
        channel_cost: cost,
        edits: 1,
        complete: true,
    };
    let mut best = Vec::new();
    for (text, cost) in [
        ("a", 1.),
        ("a", 2.),
        ("a", 3.),
        ("a", 4.),
        ("b", 5.),
        ("c", 6.),
        ("d", 7.),
        ("e", 8.),
        ("d", 0.5),
    ] {
        retain_unique_repair(&mut best, make(text, cost));
    }
    assert_eq!(
        best.iter().map(|r| r.spelling.as_str()).collect::<Vec<_>>(),
        ["d", "a", "b", "c"]
    );
    assert_eq!(best[0].cost, 0.5);
}

#[test]
fn tap_final_append_then_rotation_cancel_multitouch_and_edit_revoke_evidence() {
    let mut c = TouchCollector::default();
    let mut s = stamp();
    let o = Observation {
        layout_gen: 1,
        point: [1., 1.],
        quality: 1.,
    };
    c.synchronize(s, "n");
    assert!(c.tap_final(s, 1, 0, b'n', o, 1, false));
    s.input_rev += 1;
    c.synchronize(s, "ni");
    assert!(c.observations()[0].is_some());
    assert!(c.tap_final(s, 2, 1, b'i', o, 1, false));
    assert!(!c.tap_final(s, 2, 1, b'i', o, 1, false)); // duplicate terminal clears
    assert!(c.observations().iter().all(Option::is_none));
    assert!(!c.tap_final(s, 3, 1, b'i', o, 2, false));
    assert!(!c.tap_final(s, 4, 1, b'i', o, 1, true));
    assert!(c.tap_final(s, 5, 1, b'i', o, 1, false));
    s.layout_gen += 1;
    c.synchronize(s, "ni");
    assert!(c.observations().iter().all(Option::is_none));
    assert!(!c.tap_final(s, 6, 1, b'i', o, 1, false)); // old rotation
    s.input_rev += 1;
    c.synchronize(s, "n"); // backspace
    assert!(c.observations().iter().all(Option::is_none));
    s.input_rev += 1;
    c.synchronize(s, "a"); // middle replacement
    assert!(c.observations().iter().all(Option::is_none));
    s.editor_epoch += 1;
    c.synchronize(s, "a");
    assert!(c.observations().iter().all(Option::is_none));
}
#[test]
fn bad_offset_nonfinite_and_wrong_letter_never_acquire_evidence() {
    let s = stamp();
    let mut c = TouchCollector::default();
    c.synchronize(s, "ni");
    let mut o = Observation {
        layout_gen: 1,
        point: [0., 0.],
        quality: 1.,
    };
    assert!(!c.tap_final(s, 1, 0, b'n', o, 1, false));
    assert!(!c.tap_final(s, 2, 1, b'x', o, 1, false));
    o.point[0] = f32::NAN;
    assert!(!c.tap_final(s, 3, 1, b'i', o, 1, false));
    assert_eq!(c.raw, "ni");
}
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
fn trie() -> Syllables {
    Syllables::new(&[
        "ni", "hao", "xi", "an", "xian", "fang", "fan", "gan", "zhong", "a", "ha", "o",
    ])
    .unwrap()
}
fn run(raw: &str) -> ShadowResult {
    Workspace::default().search(
        raw,
        stamp(),
        stamp(),
        &trie(),
        None,
        &[],
        true,
        Duration::from_secs(1),
    )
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
            KeyGeometry {
                letter: b'o',
                center: [3., 0.],
                hit: Rect {
                    min: [2.5, -0.5],
                    max: [3.5, 0.5],
                },
                cluster: 1,
            },
        ],
        vec![
            Rect {
                min: [-0.5, -0.5],
                max: [1.5, 0.5],
            },
            Rect {
                min: [2.5, -0.5],
                max: [3.5, 0.5],
            },
        ],
        1,
    )
    .unwrap()
}
#[test]
fn gaussian_matches_independent_f64_reference_and_rejects_invalid() {
    let g = Gaussian2::new([0.2, -0.1], 0.28, 0.30, 0.3).unwrap();
    let p = [0.31, -0.22];
    let (ll, d2) = g.log_likelihood(p).unwrap();
    let dx = 0.31f64 - 0.2;
    let dy = -0.22f64 + 0.1;
    let a = 0.28f64.powi(2);
    let c = 0.30f64.powi(2);
    let b = 0.3 * 0.28 * 0.30;
    let det = a * c - b * b;
    let reference_d = (c * dx * dx - 2. * b * dx * dy + a * dy * dy) / det;
    let reference = -(2. * std::f64::consts::PI).ln() - 0.5 * det.ln() - 0.5 * reference_d;
    assert!((ll as f64 - reference).abs() < 1e-5);
    assert!((d2 as f64 - reference_d).abs() < 1e-5);
    assert!(Gaussian2::new([0.; 2], 0., 0.3, 0.).is_none());
    assert!(Gaussian2::new([0.; 2], 0.28, 0.30, 0.76).is_none());
    assert!(g.log_likelihood([f32::NAN, 0.]).is_none());
}
#[test]
fn geometry_gates_and_channel_do_not_double_count_language_or_touch() {
    let g = geometry();
    let t = Some(Observation {
        layout_gen: 1,
        point: [0., 0.],
        quality: 1.,
    });
    assert_eq!(g.substitution(b's', b's', t), Some(0.));
    assert!(g.substitution(b's', b'a', t).unwrap() < 0.);
    assert!(g.substitution(b'a', b'o', t).is_none());
    assert!(g
        .substitution(
            b's',
            b'a',
            Some(Observation {
                layout_gen: 1,
                point: [10., 10.],
                quality: 1.
            })
        )
        .is_none());
    let zero = Some(Observation {
        layout_gen: 1,
        point: [0., 0.],
        quality: 0.,
    });
    assert_eq!(g.substitution(b's', b'a', zero), Some(1.9));
}
#[test]
fn all_exact_segmentations_and_explicit_boundaries_survive() {
    let x = run("xian");
    assert_eq!(x.fallback, None);
    assert!(x.exact.iter().any(|r| r.boundaries == [4]));
    assert!(x.exact.iter().any(|r| r.boundaries == [2, 4]));
    let f = run("fangan");
    assert!(f.exact.iter().any(|r| r.boundaries == [4, 6]));
    assert!(f.exact.iter().any(|r| r.boundaries == [3, 6]));
    let x = run("xi'an");
    assert!(x.exact.iter().any(|r| r.boundaries == [2, 4]));
    assert!(x.repairs.iter().all(|r| r.spelling.contains('\'')));
}
#[test]
fn clean_raw_prefix_and_short_input_are_never_force_completed() {
    let n = run("nihao");
    assert!(!n.exact.is_empty());
    assert!(n.exact.iter().all(|r| r.spelling == "nihao"));
    let z = run("zhon");
    assert!(z.exact.iter().any(|r| !r.complete && r.spelling == "zhon"));
    for raw in ["a", "zh", "ng"] {
        assert!(run(raw).repairs.is_empty());
    }
}
#[test]
fn substitution_uses_nearby_touch_and_keeps_raw_unchanged() {
    let mut w = Workspace::default();
    let mut obs = [None; 64];
    obs[3] = Some(Observation {
        layout_gen: 1,
        point: [0., 0.],
        quality: 1.,
    });
    let r = w.search(
        "nihso",
        stamp(),
        stamp(),
        &trie(),
        Some(&geometry()),
        &obs,
        true,
        Duration::from_secs(1),
    );
    assert_eq!(r.fallback, None);
    assert!(
        r.repairs
            .iter()
            .any(|r| r.spelling == "nihao" && r.edits == 1),
        "{r:?}"
    );
}
#[test]
fn insert_delete_transpose_alignments_have_single_consumption() {
    for (raw, op) in [
        ("niho", EditOp::Insert),
        ("nnihao", EditOp::Delete),
        ("nihoa", EditOp::Transpose),
    ] {
        let r = run(raw);
        assert_eq!(r.fallback, None, "{r:?}");
        let fixed = r
            .repairs
            .iter()
            .find(|r| r.spelling == "nihao")
            .unwrap_or_else(|| panic!("{raw}: {r:?}"));
        assert_eq!(fixed.edits, 1);
        assert!(fixed.alignment.iter().any(|a| a.op == op));
        let mut consumed = [0u8; 64];
        for a in &fixed.alignment {
            for i in a.raw.0..a.raw.1 {
                consumed[i as usize] += 1;
            }
        }
        assert!(consumed[..raw.len()].iter().all(|n| *n == 1));
        if op == EditOp::Transpose {
            assert!((fixed.channel_cost - 2.2).abs() < 1e-6);
        }
    }
}
#[test]
fn stale_privacy_non_ascii_65_bytes_and_budget_fail_closed() {
    let mut w = Workspace::default();
    let mut stale = stamp();
    stale.input_rev += 1;
    assert_eq!(
        w.search(
            "nihao",
            stamp(),
            stale,
            &trie(),
            None,
            &[],
            true,
            Duration::from_secs(1)
        )
        .fallback,
        Some(Fallback::Stale)
    );
    for raw in ["https://a", "你好", &"n".repeat(65)] {
        assert_eq!(run(raw).fallback, Some(Fallback::Ineligible));
    }
    assert_eq!(
        w.search(
            "nihao",
            stamp(),
            stamp(),
            &trie(),
            None,
            &[],
            false,
            Duration::from_secs(1)
        )
        .fallback,
        Some(Fallback::Ineligible)
    );
    assert_eq!(
        w.search(
            "nihao",
            stamp(),
            stamp(),
            &trie(),
            None,
            &[],
            true,
            Duration::ZERO
        )
        .fallback,
        Some(Fallback::Budget)
    );
}
#[test]
fn fixed_arena_no_growth_and_under_512k() {
    let mut w = Workspace::default();
    let bytes = w.allocated_bytes();
    assert!(bytes <= 512 * 1024, "{bytes}");
    for raw in [
        "nihao".repeat(12),
        "xian".repeat(16),
        "fangan".repeat(10),
        "n".repeat(64),
    ] {
        let _ = w.search(
            &raw,
            stamp(),
            stamp(),
            &trie(),
            None,
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(w.allocated_bytes(), bytes);
        assert!(w.states.len() <= MAX_STATES);
    }
}
#[test]
fn invalid_schema_and_split_clusters_are_rejected() {
    for s in [vec![""], vec!["a", "a"], vec!["abcdefg"], vec!["A"]] {
        assert!(Syllables::new(&s).is_none());
    }
    assert!(geometry().distance(b's', b'o').is_none());
}
#[test]
fn zero_edit_small_oracle_enumerates_every_segmentation() {
    let t = Syllables::new(&["a", "aa", "b", "ab"]).unwrap();
    fn oracle(raw: &[u8], at: usize, boundaries: &mut Vec<u8>, out: &mut Vec<Vec<u8>>) {
        if at == raw.len() {
            out.push(boundaries.clone());
            return;
        }
        for s in [b"a".as_slice(), b"aa", b"b", b"ab"] {
            if raw[at..].starts_with(s) {
                boundaries.push((at + s.len()) as u8);
                oracle(raw, at + s.len(), boundaries, out);
                boundaries.pop();
            }
        }
    }
    for raw in ["a", "aa", "ab", "aaa", "aab", "aba"] {
        let mut expected = Vec::new();
        oracle(raw.as_bytes(), 0, &mut Vec::new(), &mut expected);
        expected.sort();
        let r = Workspace::default().search(
            raw,
            stamp(),
            stamp(),
            &t,
            None,
            &[],
            true,
            Duration::from_secs(1),
        );
        let mut actual: Vec<_> = r
            .exact
            .iter()
            .filter(|r| r.complete)
            .map(|r| r.boundaries.clone())
            .collect();
        actual.sort();
        assert_eq!(actual, expected);
    }
}
