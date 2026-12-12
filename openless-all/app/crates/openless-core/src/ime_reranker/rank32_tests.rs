use super::*;

#[test]
fn exported_floor_f32_and_missing_golden() {
    // Shared with scripts/export-ime-olrt.py; independently authored, licensed test-only trees.
    let model = Model::load(include_bytes!("fixtures/boundary.olrt")).unwrap();
    assert_eq!(model.tree_counts(), (2, 0));
    let above_one = f32::from_bits(1f32.to_bits() + 1);
    let below_negative = f32::from_bits((-0.1f32).to_bits() + 1);
    let mut row = Row::default();
    assert_eq!(model.sum(&row, false), Some(1.)); // missing-left + missing-right
    for x in [0., 1., above_one] {
        row.set(1, x);
        let expected = if f64::from(x) <= 1.0000000596046448 {
            -1.
        } else {
            1.
        };
        assert_eq!(model.tree(&model.trees[0], &row), Some(expected));
    }
    for x in [
        below_negative,
        -0.1f32,
        f32::from_bits((-0.1f32).to_bits() - 1),
        0.,
    ] {
        row.set(9, x);
        let expected = if f64::from(x) <= -0.1f64 { -2. } else { 2. };
        assert_eq!(model.tree(&model.trees[1], &row), Some(expected));
    }
    row.set(9, f32::NAN);
    assert_eq!(model.tree(&model.trees[1], &row), Some(2.));
    row.set(1, f32::INFINITY);
    assert_eq!(model.sum(&row, false), Some(1.));
    row.set(1, 0.);
    row.set(9, 0.);
    assert_eq!(model.sum(&row, false), Some(1.));
    assert_ne!(
        model.tree(&model.trees[0], &row),
        model.tree(&model.trees[1], &row)
    );
}

fn put16(b: &mut [u8], i: usize, x: u16) {
    b[i..i + 2].copy_from_slice(&x.to_le_bytes());
}
fn put32(b: &mut [u8], i: usize, x: u32) {
    b[i..i + 4].copy_from_slice(&x.to_le_bytes());
}
fn float(b: &mut [u8], i: usize, x: f32) {
    put32(b, i, x.to_bits());
}
fn seal(b: &mut [u8]) {
    put32(b, 48, crc32(&b[64..]));
    put32(b, 52, 0);
    put32(b, 52, crc32(&b[..64]));
}
/// Independently authored SYNTHETIC numeric fixture, not trained/shipped weights.
fn fixture(depth: u8) -> Vec<u8> {
    let per = (1usize << (depth + 1)) - 1;
    let count = 128;
    let off = 64 + count * 8;
    let mut b = vec![0; off + count * per * 16];
    b[..4].copy_from_slice(b"OLRT");
    put16(&mut b, 4, 1);
    put16(&mut b, 6, 64);
    let len = b.len();
    put32(&mut b, 8, len as u32);
    put32(&mut b, 12, SCHEMA_ID);
    put16(&mut b, 16, 32);
    put16(&mut b, 18, 96);
    put16(&mut b, 20, 32);
    b[22] = depth;
    put32(&mut b, 24, (count * per) as u32);
    put32(&mut b, 28, 64);
    put32(&mut b, 32, off as u32);
    float(&mut b, 44, 1.);
    for t in 0..128 {
        let d = 64 + t * 8;
        put32(&mut b, d, (t * per) as u32);
        put16(&mut b, d + 4, per as u16);
        b[d + 6] = u8::from(t >= 96);
        b[d + 7] = depth;
        for n in 0..per {
            let p = off + (t * per + n) * 16;
            if 2 * n + 1 >= per {
                b[p] = 255;
                b[p + 1] = 1;
                float(
                    &mut b,
                    p + 12,
                    if t < 96 {
                        if n % 2 == 0 {
                            0.01
                        } else {
                            -0.01
                        }
                    } else {
                        if n % 2 == 0 {
                            10.
                        } else {
                            -10.
                        }
                    },
                );
            } else {
                b[p] = if t < 96 { 0 } else { 18 };
                b[p + 1] = 2;
                put16(&mut b, p + 2, (2 * n + 1) as u16);
                put16(&mut b, p + 4, (2 * n + 2) as u16);
                float(&mut b, p + 8, 0.5);
            }
        }
    }
    seal(&mut b);
    b
}
pub(crate) fn reverse_rank_fixture() -> Vec<u8> {
    let mut bytes = fixture(1);
    let off = 64 + 128 * 8;
    for tree in 0..96 {
        for leaf in [1, 2] {
            let p = off + (tree * 3 + leaf) * 16 + 12;
            let value = f32::from_le_bytes(bytes[p..p + 4].try_into().unwrap());
            float(&mut bytes, p, -value);
        }
    }
    seal(&mut bytes);
    bytes
}
#[test]
fn rank32_pipeline_preserves_top20_tail_and_original_ids() {
    use crate::ime_reranker::{self as r, personal::Store};
    let mut candidates: Vec<_> = (0..28)
        .map(|i| {
            let mut c = r::RerankCandidate::new(i + 1, format!("候选{i}"), r::Origin::Local);
            if i < 16 {
                c.native = Some(r::NativeEvidence {
                    rank: i as usize,
                    consume_start: 0,
                    consume_end: 5,
                });
            }
            c
        })
        .collect();
    candidates.push(r::RerankCandidate::new(0, "nihao", r::Origin::Raw));
    let signals = r::Signals::restricted(crate::ime_transaction::PrivacyPolicy {
        field: crate::ime_transaction::FieldKind::Normal,
        allow_personalization: true,
    });
    let model = Model::load(&reverse_rank_fixture()).unwrap();
    let output = r::rerank32(
        &r::RerankRequest {
            input: "nihao",
            candidates: &candidates,
            signals: &signals,
        },
        Some(&model),
        &Store::default(),
        1,
        0.,
    )
    .unwrap();
    assert_ne!(output.ranked[0].id, candidates[0].id);
    for (before, after) in candidates[20..].iter().zip(&output.ranked[20..]) {
        assert_eq!(before.id, after.id);
        assert_eq!(before.text, after.text);
    }
    for after in &output.ranked {
        let before = candidates.iter().find(|c| c.id == after.id).unwrap();
        assert_eq!(before.text, after.text);
    }
}
#[test]
fn ime_pipeline_scores_once_and_external_rows_never_gain_native_rank() {
    use crate::ime_reranker::{self as r, personal::Store};
    let model = Model::load(&fixture(1)).unwrap();
    let mut native = r::RerankCandidate::new(1, "你好", r::Origin::Local);
    native.native = Some(r::NativeEvidence {
        rank: 7,
        consume_start: 0,
        consume_end: 5,
    });
    let candidates = [
        native,
        r::RerankCandidate::new(2, "联系人", r::Origin::Local),
        r::RerankCandidate::raw("nihao"),
    ];
    let signals = r::Signals::restricted(crate::ime_transaction::PrivacyPolicy {
        field: crate::ime_transaction::FieldKind::Normal,
        allow_personalization: false,
    });
    let request = r::RerankRequest {
        input: "nihao",
        candidates: &candidates,
        signals: &signals,
    };
    TREE_EVALUATIONS.with(|n| n.set(0));
    let output = r::rerank32(&request, Some(&model), &Store::default(), 1, 0.).unwrap();
    assert_eq!(
        TREE_EVALUATIONS.with(|n| n.get()),
        model.tree_counts().0 * candidates.len()
    );
    for c in &output.ranked {
        let index = c.original_index;
        let mut row = Row::candidate(&c.text, if index == 0 { Some(7) } else { None });
        if index == 0 {
            row.set(4, 1.);
        }
        let expected = score(Some(&model), &row, false).unwrap();
        assert_eq!(
            c.explanation.features[0].contribution,
            (expected.base as f64 * 1_000_000.) as i64
        );
    }
    let fallback = r::rerank32(&request, None, &Store::default(), 1, 0.).unwrap();
    assert!(fallback.ranked.iter().find(|c| c.id == 1).unwrap().score > 100_000);
    assert_eq!(fallback.ranked.iter().find(|c| c.id == 2).unwrap().score, 0);
    // Malformed coverage cannot manufacture rank, even with a claimed native fact.
    let mut bad = r::RerankCandidate::new(3, "坏证据", r::Origin::Local);
    bad.native = Some(r::NativeEvidence {
        rank: 0,
        consume_start: 1,
        consume_end: 5,
    });
    let candidates = [bad, r::RerankCandidate::raw("nihao")];
    let output = r::rerank32(
        &r::RerankRequest {
            input: "nihao",
            candidates: &candidates,
            signals: &signals,
        },
        None,
        &Store::default(),
        1,
        0.,
    )
    .unwrap();
    assert_eq!(output.ranked.iter().find(|c| c.id == 3).unwrap().score, 0);
}
#[test]
fn all_32_evidence_transforms_and_private_feature_strip() {
    let e = Evidence {
        origin_rank: Some(1),
        public_count_per_million: Some(3.),
        public_oov_ratio: Some(0.5),
        consumed_and_segment_bytes: Some((3, 6)),
        exact_full: Some(true),
        whole_phrase: Some(false),
        segment_parts: Some(2),
        char3_sum: Some(-6.),
        char3_context_gain_sum: Some(3.),
        char3_backoff: Some(0.5),
        edit_cost: Some(4.),
        physical_distance: Some(2.),
        repair_ops: Some(2),
        abbrev_ratio: Some(0.5),
        completion_ratio: Some(0.5),
        initial_hit_ratio: Some(0.5),
        valid_pinyin_path: Some(true),
        user_count30: Some(256.),
        user_exact30: Some(256.),
        user_context14: Some(64.),
        user_recency7: Some(0.5),
        reject_reading7: Some(8.),
        reject_context3: Some(8.),
        user_phrase_match: Some(true),
        contact_match: Some(false),
        english_word: Some(false),
        case_compatible: Some(true),
        literal_match: Some(false),
        field_compatible: Some(true),
        support_days30: Some(4),
    };
    let r = Row::extract("你好A", &e, true);
    assert_eq!(r.mask(), u32::MAX);
    for (i, expected) in [
        (0, 0.5),
        (1, 4f32.ln()),
        (3, 3. / 32.),
        (4, 0.5),
        (5, 1.),
        (6, 0.),
        (7, 0.25),
        (8, -2.),
        (9, 1.),
        (11, 0.5),
        (12, 0.5),
        (13, 0.5),
        (18, 1.),
        (19, 1.),
        (20, 1.),
        (22, 1.),
        (23, 1.),
        (27, 1.),
        (31, 1.),
    ] {
        assert!((r.get(i).unwrap() - expected).abs() < 1e-6, "{}", NAMES[i]);
    }
    assert_eq!(
        Row::extract("你好A", &e, false).mask() & (PERSONAL | POLICY),
        0
    );
    assert_eq!(
        Row::extract(
            "a",
            &Evidence {
                consumed_and_segment_bytes: Some((1, 0)),
                ..Default::default()
            },
            false
        )
        .get(4),
        None
    );
}
#[test]
fn absent_file_is_safe_and_cold_missing_personal_rows_are_neutral() {
    let mut models = Models::default();
    let path = std::env::temp_dir().join(format!(
        "openless-ime-intentionally-missing-{}-olrt",
        std::process::id()
    ));
    assert_eq!(models.load_file(&path), Ok(false));
    assert!(models.active().is_none());
    let m = Model::load(&fixture(1)).unwrap();
    let mut r = Row::default();
    for f in [18, 19, 21, 31] {
        r.set(f, 0.);
    }
    assert_eq!(score(Some(&m), &r, true).unwrap().personal, 0.);
}
#[test]
fn node16_layout_and_full_schema_contract() {
    assert_eq!(std::mem::size_of::<Node16>(), 16);
    assert_eq!(std::mem::align_of::<Node16>(), 4);
    assert_eq!(NAMES.len(), 32);
    assert_eq!(BASE & PERSONAL, 0);
    assert_eq!((BASE | PERSONAL) & POLICY, 0);
    let mut r = Row::default();
    for (i, range) in RANGES.iter().enumerate() {
        assert!(r.get(i).is_none());
        r.set(i, f32::MAX);
        assert_eq!(r.get(i), Some(range.1));
        r.set(i, 0.);
        assert_eq!(r.get(i), Some(0.));
        r.set(i, f32::NAN);
        assert!(r.get(i).is_none());
    }
    r.set(99, 1.);
    assert!(r.get(99).is_none());
}
#[test]
fn extractor_does_not_invent_path_or_lm_and_counts_scalars() {
    let r = Row::candidate("你好A", Some(1));
    assert_eq!(r.get(0), Some(0.5));
    assert_eq!(r.get(3), Some(3. / 32.));
    assert_eq!(r.get(27), Some(1.));
    for i in [
        1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 26, 28, 29, 30,
    ] {
        assert_eq!(r.get(i), None, "{}", NAMES[i]);
    }
}
#[test]
fn inference_96_plus_32_missing_and_zero_have_distinct_branches() {
    let m = Model::load(&fixture(5)).unwrap();
    assert_eq!(m.tree_counts(), (96, 32));
    let mut r = Row::neutral();
    let missing = score(Some(&m), &r, true).unwrap();
    assert_eq!(missing.personal, 0.);
    r.set(0, 0.);
    assert_eq!(score(Some(&m), &r, true).unwrap().base, missing.base);
    r.set(0, 1.);
    assert!(score(Some(&m), &r, true).unwrap().base > missing.base);
}
#[test]
fn threshold_neighbor_f32_and_default_right_are_exact() {
    let mut b = fixture(1);
    for t in 0..96 {
        b[1088 + t * 3 * 16 + 1] = 0;
    }
    seal(&mut b);
    let m = Model::load(&b).unwrap();
    let mut r = Row::default();
    let missing = score(Some(&m), &r, false).unwrap().base;
    let t = 0.5f32;
    let mut values = Vec::new();
    for v in [
        f32::from_bits(t.to_bits() - 1),
        t,
        f32::from_bits(t.to_bits() + 1),
    ] {
        r.set(0, v);
        values.push(score(Some(&m), &r, false).unwrap().base);
    }
    assert_eq!(values[0], values[1]);
    assert_ne!(values[1], values[2]);
    assert_eq!(missing, values[2]);
    r.set(0, 0.);
    assert_ne!(score(Some(&m), &r, false).unwrap().base, missing);
    assert!(r.get(0).is_some());
    r.set(0, f32::INFINITY);
    assert!(r.get(0).is_none());
    assert_eq!(score(Some(&m), &r, false).unwrap().base, missing);
}
#[test]
fn residual_rejection_and_privacy_are_bounded() {
    let m = Model::load(&fixture(1)).unwrap();
    let mut r = Row::neutral();
    r.set(18, 1.);
    r.set(22, 1.);
    r.set(23, 1.);
    let s = score(Some(&m), &r, true).unwrap();
    assert_eq!(s.personal, 0.1);
    assert_eq!(s.rejection, 0.5);
    r.set(31, 1.);
    assert_eq!(score(Some(&m), &r, true).unwrap().personal, 0.35);
    let private = score(Some(&m), &r, false).unwrap();
    assert_eq!(private.personal, 0.);
    assert_eq!(private.rejection, 0.);
}
#[test]
fn absent_model_fallback_is_finite_deterministic() {
    let r = Row::candidate("你好", Some(0));
    let a = score(None, &r, false).unwrap().total;
    assert!(a.is_finite());
    assert_eq!(a, score(None, &r, false).unwrap().total);
}
#[test]
fn all_truncations_and_appended_bytes_fail_closed() {
    let bytes = fixture(0);
    for n in 0..bytes.len() {
        assert!(Model::load(&bytes[..n]).is_err());
    }
    let mut b = bytes.clone();
    b.push(0);
    assert!(Model::load(&b).is_err());
}
#[test]
fn crc_header_schema_offsets_flags_reserved_and_nonfinite_rejected() {
    let original = fixture(1);
    for (offset, value) in [
        (0, 0),
        (4, 2),
        (6, 63),
        (12, 99),
        (16, 31),
        (22, 6),
        (23, 1),
        (28, 65),
        (32, 1),
        (56, 1),
        (64 + 6, 1),
    ] {
        let mut b = original.clone();
        b[offset] = value;
        seal(&mut b);
        assert!(Model::load(&b).is_err(), "offset {offset}");
    }
    let mut b = original.clone();
    b[100] ^= 1;
    assert_eq!(Model::load(&b).unwrap_err(), LoadError::Crc);
    for offset in [36, 40, 44, 1088 + 8, 1088 + 16 + 12] {
        let mut b = original.clone();
        float(&mut b, offset, f32::NAN);
        seal(&mut b);
        assert!(Model::load(&b).is_err());
    }
    for scale in [0., -1., f32::from_bits(1)] {
        let mut b = original.clone();
        float(&mut b, 44, scale);
        seal(&mut b);
        assert!(Model::load(&b).is_err());
    }
}
#[test]
fn graph_cycle_shared_child_unreachable_out_of_bounds_and_allowlists_rejected() {
    let original = fixture(1);
    let off = 1088;
    for child in [0, 2, 3, u16::MAX] {
        let mut b = original.clone();
        put16(&mut b, off + 2, child);
        seal(&mut b);
        assert!(Model::load(&b).is_err());
    }
    for (offset, feature) in [
        (off, 18),
        (off, 22),
        (off, 32),
        (off + 96 * 3 * 16, 0),
        (off + 96 * 3 * 16, 23),
    ] {
        let mut b = original.clone();
        b[offset] = feature;
        seal(&mut b);
        assert!(Model::load(&b).is_err());
    }
}
#[test]
fn individually_finite_leaves_cannot_overflow_accumulation() {
    let mut b = fixture(0);
    for t in 0..128 {
        float(&mut b, 1088 + t * 16 + 12, f32::MAX / 2.);
    }
    seal(&mut b);
    assert_eq!(Model::load(&b).unwrap_err(), LoadError::Overflow);
}
#[test]
fn clean_baseline_literal_coverage_and_top20_are_protected() {
    let mut rows = [Row::default(); 20];
    for (i, r) in rows.iter_mut().enumerate() {
        r.set(0, i as f32 / 20.);
    }
    let mut guards = [Guard::default(); 20];
    guards[19].repair = true;
    guards[0].exact_full = true;
    let order = permutation(&rows, &guards, None, true).unwrap();
    assert_eq!(&order[..3], &[0, 1, 2]);
    assert_eq!(order[19], 19);
    guards[3].literal = true;
    assert_eq!(permutation(&rows, &guards, None, true).unwrap()[3], 3);
    assert!(permutation(&[Row::default(); 21], &[Guard::default(); 21], None, false).is_none());
}
#[test]
fn rollback_keeps_arc_snapshot_and_bad_install_does_not_replace() {
    let mut models = Models::default();
    models.install(&fixture(0)).unwrap();
    let identity = models.artifact_sha256().unwrap().to_owned();
    assert_eq!(identity.len(), 64);
    let old = models.snapshot().unwrap();
    models.install(&fixture(1)).unwrap();
    assert_ne!(models.artifact_sha256(), Some(identity.as_str()));
    let second = models.artifact_sha256().unwrap().to_owned();
    assert!(models.install(b"bad").is_err());
    assert_eq!(models.artifact_sha256(), Some(second.as_str()));
    assert_eq!(models.generation, 2);
    assert!(models.rollback());
    assert_eq!(models.artifact_sha256(), Some(identity.as_str()));
    assert_eq!(old.tree_counts(), (96, 32));
    assert_eq!(models.active().unwrap().trees[0].depth, 0);
}
#[test]
fn deterministic_mutation_fuzz_never_panics() {
    let bytes = fixture(1);
    let mut seed = 7u32;
    for _ in 0..512 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut b = bytes.clone();
        let pos = seed as usize % b.len();
        b[pos] ^= (seed >> 16) as u8;
        seal(&mut b);
        let _ = Model::load(&b);
    }
}
#[test]
fn top20_worst_depth_benchmark() {
    let m = Model::load(&fixture(5)).unwrap();
    let rows = std::array::from_fn::<_, 20, _>(|i| {
        let mut r = Row::neutral();
        r.set(0, 1. / (i + 1) as f32);
        r.set(18, i as f32 / 20.);
        r
    });
    let guards = [Guard::default(); 20];
    for _ in 0..100 {
        std::hint::black_box(permutation(&rows, &guards, Some(&m), true));
    }
    let mut samples = Vec::with_capacity(2000);
    for _ in 0..2000 {
        let start = std::time::Instant::now();
        std::hint::black_box(
            permutation(std::hint::black_box(&rows), &guards, Some(&m), true).unwrap(),
        );
        samples.push(start.elapsed().as_nanos());
    }
    samples.sort_unstable();
    let p = crate::ime_transaction::PrivacyPolicy {
        field: crate::ime_transaction::FieldKind::Normal,
        allow_personalization: true,
    };
    let mut store = crate::ime_reranker::personal::Store::default();
    for i in 0..4096 {
        let word = format!("测试{i}");
        let key = crate::ime_reranker::personal::Key::new(
            crate::ime_reranker::personal::Namespace::Learned,
            1,
            0,
            "nihao",
            &word,
            None,
        )
        .unwrap();
        store.reject(p, key, 0., false).unwrap();
    }
    let mut candidates = vec![crate::ime_reranker::RerankCandidate::raw("nihao").protected()];
    candidates.extend((0..19).map(|i| {
        crate::ime_reranker::RerankCandidate::new(
            i + 1,
            format!("测试{i}"),
            crate::ime_reranker::Origin::Local,
        )
    }));
    let signals = crate::ime_reranker::Signals::restricted(p);
    let request = crate::ime_reranker::RerankRequest {
        input: "nihao",
        candidates: &candidates,
        signals: &signals,
    };
    let mut full = Vec::with_capacity(2000);
    for _ in 0..2000 {
        let t = std::time::Instant::now();
        std::hint::black_box(
            crate::ime_reranker::rerank32(&request, Some(&m), &store, 1, 1.).unwrap(),
        );
        full.push(t.elapsed().as_nanos());
    }
    full.sort_unstable();
    eprintln!("rank32 Top20 extract+4096-event indexed sidecar+infer+sort+materialize wall ns p50={} p95={} p99={}",full[1000],full[1900],full[1980]);
    eprintln!("rank32 Top20 B96/U32 depth5 synthetic model={} bytes n=2000 wall ns p50={} p95={} p99={} debug={}",fixture(5).len(),samples[1000],samples[1900],samples[1980],cfg!(debug_assertions));
}
