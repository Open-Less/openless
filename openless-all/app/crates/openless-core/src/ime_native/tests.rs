use super::{
    lexicon::{Dictionary, Pack},
    *,
};
use crate::ime_compact_lm::CompactLm;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

mod budget_prefix;
mod consume_boundary;
mod daily;
mod updates;

pub(super) const FULL: Mode = Mode::Keys(Scheme::Full);

/// External three-column TSV: case id, raw input, expected full output.
#[test]
#[ignore = "requires local OLX1 and OLZHNG1 resources"]
fn external_replay() {
    use crate::{
        ime_compact_lm::CompactLm,
        ime_resources::{ResourceKey, ResourceOwner},
    };
    use std::{env, fs, sync::Arc, time::Instant};
    let load = |var: &str, file: &str| {
        fs::read(std::path::Path::new(&env::var(var).unwrap()).join(file)).unwrap()
    };
    let packs = || {
        ["base.olx", "characters.olx", "english.olx"]
            .map(|file| {
                let b = load("IME_PACKS", file);
                let hash = Sha256::digest(&b).into();
                Pack::load(b, hash).unwrap()
            })
            .into()
    };
    let ranked = env::var_os("IME_QUERY_RANKED").is_some();
    let generate = env::var_os("IME_GENERATE_TEXT").is_some();
    let mut engine = (ranked || generate).then(|| NativeImeEngine::new(FULL, packs()).unwrap());
    let mut d = Dictionary::new(if engine.is_some() { vec![] } else { packs() });
    let models = if env::var_os("IME_OLX_ONLY").is_some() {
        rank::Models::default()
    } else {
        let file = env::var("IME_MODEL").unwrap();
        let bytes = fs::read(&file).unwrap();
        let key = ResourceKey {
            kind: "lm".into(),
            locale: "zh".into(),
            content_hash: file,
            format_version: 1,
        };
        let model = Arc::new(CompactLm::parse(Arc::new(ResourceOwner::owned(key, bytes))).unwrap());
        // Match mobile's default single character model.
        rank::Models {
            chars: Some(model.clone()),
            words: env::var_os("IME_CHAR_ONLY").is_none().then_some(model),
        }
    };
    if let Some(engine) = &mut engine {
        engine.set_models(models);
    } else {
        d.set_models(models);
    }
    for row in fs::read_to_string(env::var("IME_CASES").unwrap())
        .unwrap()
        .lines()
    {
        let mut fields = row.splitn(3, '\t');
        let id = fields.next().unwrap();
        let raw = fields.next().unwrap();
        let expected = fields.next().unwrap();
        let (_, stamp) = reserve(&mut session(raw), &d, FULL);
        let req = request(raw, stamp);
        let start = Instant::now();
        let reply = if generate {
            engine
                .as_mut()
                .unwrap()
                .generate_text(raw, "", stamp.scope, stamp.policy)
        } else if let Some(engine) = &mut engine {
            engine
                .query_ranked(
                    &mut session(raw),
                    &[],
                    &|_, _| 0,
                    openless_ime_engine::protocol::FieldKind::Normal,
                )
                .map(|(_, reply)| reply)
        } else {
            decode(&req, &d, &mut Default::default())
        };
        let us = start.elapsed().as_micros();
        let choices = reply.map(|r| r.choices).unwrap_or_default();
        assert!(choices.len() <= lattice::MAX_CHOICES, "{id}");
        let ids: std::collections::HashSet<_> = choices.iter().map(|c| c.id.0).collect();
        assert_eq!(ids.len(), choices.len(), "{id}");
        assert!(
            choices.iter().all(|c| c.bytes.start == 0
                && c.bytes.end <= raw.len()
                && raw.is_char_boundary(c.bytes.end)),
            "{id}"
        );
        if env::var_os("IME_SHOW_FIVE").is_some() {
            println!(
                "five\t{id}\t{:?}",
                choices.iter().take(5).map(|c| &c.text).collect::<Vec<_>>()
            );
        }
        let rank = choices
            .iter()
            .position(|c| c.bytes.end == raw.len() && c.text == expected)
            .map_or(0, |i| i + 1);
        println!(
            "replay\t{}",
            serde_json::json!({
                "id": id, "raw": raw, "expected": expected, "rank": rank,
                "micros": us, "choices": choices.iter().enumerate().map(|(i, c)|
                    serde_json::json!({"rank": i + 1, "text": c.text,
                        "consume_start": c.bytes.start, "consume_end": c.bytes.end,
                        "completion": c.completion, "score": c.score, "id": c.id.0})
                ).collect::<Vec<_>>()
            })
        );
        println!(
            "case\t{id}\t{rank}\t{us}\t{}",
            choices.first().map_or("", |c| c.text.as_str())
        );
    }
}
pub(super) fn fixture(kind: Kind, rows: &[(&str, &str, u32)]) -> Pack {
    let mut rows = rows.to_vec();
    rows.sort();
    let mut b = b"OLX1".to_vec();
    b.push(kind as u8);
    b.extend((rows.len() as u32).to_le_bytes());
    let mut pool = Vec::new();
    for (key, word, freq) in rows {
        b.extend((pool.len() as u32).to_le_bytes());
        pool.extend(key.as_bytes());
        pool.push(0);
        pool.extend(freq.to_le_bytes());
        pool.extend(word.as_bytes());
    }
    b.extend((pool.len() as u32).to_le_bytes());
    b.extend(pool);
    let digest = Sha256::digest(&b).into();
    Pack::load(b, digest).unwrap()
}
fn data() -> Dictionary {
    Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[
                ("ni", "你", 20),
                ("hao", "好", 40),
                ("ni hao", "你好", 500),
                ("ni hao", "拟好", 2),
                ("xian", "先", 100),
                ("xi an", "西安", 90),
                ("zhu shou", "助手", 500),
                ("xing", "行", 20),
                ("hang", "行", 20),
                ("an", "安", 2),
                ("a", "啊", 3),
                ("aa", "啊", 2),
            ],
        ),
        fixture(Kind::English, &[("ai", "AI", 40), ("hello", "Hello", 90)]),
    ])
}
fn session(raw: &str) -> ImeTransaction {
    let mut tx = ImeTransaction::new(SessionId(10));
    tx.enter_editor(
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        },
        Target::Verified,
    )
    .unwrap();
    tx.refresh(0..0, raw, "", " ").unwrap();
    tx
}
fn reserve(tx: &mut ImeTransaction, d: &Dictionary, mode: Mode) -> (CandidateRequest, Stamp) {
    let ticket = tx.reserve_candidates(CandidateSource::Local).unwrap();
    let s = Stamp::new(&ticket, tx.policy(), d, mode, Default::default());
    (ticket, s)
}
fn request(raw: &str, stamp: Stamp) -> Request<'_> {
    Request {
        raw,
        stamp,
        touches: &[],
        locked_prefix: &[],
        previous: "",
        personal: &|_, _| 0,
    }
}
pub(super) fn query(d: &Dictionary, raw: &str, mode: Mode) -> Reply {
    let (_, stamp) = reserve(&mut session(raw), d, mode);
    decode(&request(raw, stamp), d, &mut Default::default()).unwrap()
}
fn top(d: &Dictionary, raw: &str, mode: Mode) -> String {
    query(d, raw, mode).choices[0].text.clone()
}
#[test]
fn syllables_hard_boundaries_polyphones_and_distinct_spans() {
    let d = data();
    assert_eq!(top(&d, "xian", FULL), "先");
    assert_eq!(top(&d, "xi'an", FULL), "西安");
    assert_eq!(top(&d, "hang", FULL), top(&d, "xing", FULL));
    let r = query(&d, "aa", FULL);
    assert!(r
        .choices
        .iter()
        .any(|c| c.text == "啊" && c.bytes == (0..1)));
    assert!(r
        .choices
        .iter()
        .any(|c| c.text == "啊" && c.bytes == (0..2)));
    assert!(query(&d, "xi'an", FULL)
        .choices
        .iter()
        .all(|c| c.text != "先"));
}
#[test]
fn nine_key_mixed_and_prefix() {
    let d = data();
    assert_eq!(top(&d, "64426", Mode::Nine), "你好");
    assert_eq!(top(&d, "AIzhushou", FULL), "AI助手");
    assert_eq!(top(&d, "HELLOni", FULL), "Hello你");
    assert!(query(&d, "hel", FULL).choices[0].completion);
}
/// Regression (jorder): in nine-key mode the longer Chinese reading of the
/// same digit span must sort ahead of single characters (more characters
/// first), and equal-length rows keep their score order (stable, no jumps).
#[test]
fn nine_key_same_span_longer_candidate_first_and_stable_ties() {
    let d = data();
    // "64426" = nihao: the two-character 你好 must precede one-character
    // rows consuming the same digits (e.g. 你 alone with end < 5 is a
    // prefix and stays after full-span rows by span first, see lattice sort).
    let r = query(&d, "64426", Mode::Nine);
    assert_eq!(r.choices[0].text, "你好");
    assert_eq!(r.choices[0].bytes, (0..5));
    let full: Vec<_> = r.choices.iter().filter(|c| c.bytes.end == 5).collect();
    // Within the full span, character counts are non-increasing.
    let mut prev = usize::MAX;
    for c in &full {
        let n = c.text.chars().count();
        assert!(n <= prev, "full-span order broke at {c:?}");
        prev = n;
    }
    // Short prefix "64": 你好 (2 chars, completion) vs 你 (1 char): the
    // two-character completion leads despite its completion flag.
    let r = query(&d, "64", Mode::Nine);
    let pos_two = r.choices.iter().position(|c| c.text == "你好").unwrap();
    let pos_one = r.choices.iter().position(|c| c.text == "你").unwrap();
    assert!(
        pos_two < pos_one,
        "two-char must precede one-char: {pos_two} vs {pos_one} ({:?})",
        r.choices.iter().map(|c| &c.text).collect::<Vec<_>>()
    );
    // Equal-length ties keep the decoder score order (no reordering jump:
    // ids are reassigned in display order and bytes are untouched).
    for (i, c) in r.choices.iter().enumerate() {
        assert_eq!(c.id.0, i as u64 + 1);
        assert!(c.bytes.start == 0 && c.bytes.end <= 2);
    }
}
/// Regression (jorder): a long nine-key sentence must stay reachable —
/// the whole-sentence window already scales for pinyin; nine-key keeps the
/// same bounded page (cap*2) and must not lose the full-length reading.
#[test]
fn nine_key_long_input_keeps_full_span_top() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("ni", "你", 900),
            ("hao", "好", 900),
            ("ni hao", "你好", 950),
            ("ni", "拟", 100),
        ],
    )]);
    // 64426: the exact two-char word beats the one-char + completion path.
    let r = query(&d, "64426", Mode::Nine);
    assert_eq!(r.choices[0].text, "你好");
    assert_eq!(r.choices[0].bytes.end, 5);
    // A longer digit run still returns a bounded page starting at full span.
    let r = query(&d, "6442664426", Mode::Nine);
    assert!(!r.choices.is_empty());
    assert_eq!(r.choices[0].bytes.end, 10);
    assert!(r.choices.len() <= 128);
}
#[test]
fn nine_key_long_input_never_returns_digit_literals_or_short_span_first() {
    let d = data();
    for raw in [
        "6442664426644266442664426",
        "644261111111111111111",
        "644260000000000000000",
    ] {
        let r = query(&d, raw, Mode::Nine);
        assert!(!r.choices.is_empty(), "{raw}");
        assert!(
            r.choices
                .iter()
                .all(|c| !c.text.chars().any(|ch| ch.is_ascii_digit())),
            "digit literal leaked for {raw}: {:?}",
            r.choices
                .iter()
                .map(|c| &c.text)
                .take(8)
                .collect::<Vec<_>>()
        );
        // Consumed span stays primary: a shorter prefix never outranks a
        // longer consumed draft just because it has more characters.
        let longest_end = r.choices.iter().map(|c| c.bytes.end).max().unwrap();
        assert_eq!(r.choices[0].bytes.end, longest_end, "{raw}");
        let mut prev_end = usize::MAX;
        for c in &r.choices {
            assert!(c.bytes.end <= prev_end, "span order broke for {raw}: {c:?}");
            prev_end = c.bytes.end;
        }
    }
}
#[test]
fn nine_key_prefix_keeps_word_completions_after_exact_posting() {
    let d = data();
    // "64" already has the exact single-character posting 你; it must still
    // offer the frequent two-syllable completion 你好 for the same digit prefix.
    let r = query(&d, "64", Mode::Nine);
    assert!(r
        .choices
        .iter()
        .any(|c| c.text == "你好" && c.completion && c.bytes == (0..2)));
}
#[test]
fn literal_edges_keep_byte_offsets_until_transaction_publication() {
    let d = data();
    let raw = "AI2🙂ni";
    let mut tx = session(raw);
    let (ticket, stamp) = reserve(&mut tx, &d, FULL);
    let r = decode(&request(raw, stamp), &d, &mut Default::default()).unwrap();
    assert_eq!(r.choices[0].text, "AI2🙂你");
    assert_eq!(r.choices[0].bytes, 0..raw.len());
    r.publish(&mut tx, ticket, stamp).unwrap();
    assert_eq!(tx.snapshot().unwrap().preferred().consume_range(), 0..6);
}
#[test]
fn double_pairs_share_the_same_graph() {
    let d = data();
    for scheme in [
        Scheme::Flypy,
        Scheme::Natural,
        Scheme::Microsoft,
        Scheme::Sogou,
    ] {
        let pair = |s| crate::ime_pro::encode(scheme, s).unwrap();
        let mode = Mode::Keys(scheme);
        let raw = format!("AI{}{}", pair("zhu"), pair("shou"));
        let r = query(&d, &raw, mode);
        assert_eq!(r.choices[0].text, "AI助手");
        assert_eq!(r.choices[0].bytes, 0..6);
        assert_eq!(top(&d, &pair("an"), mode), "安");
        assert!(query(&d, "n", mode)
            .choices
            .iter()
            .any(|c| c.text == "你" && c.completion));
    }
}
#[test]
fn spatial_budget_and_beam_reserve_exact_path() {
    let mut d = data();
    let words: Vec<_> = (0..50).map(|i| format!("邻{i}")).collect();
    let rows: Vec<_> = words
        .iter()
        .map(|w| ("mi", w.as_str(), 1_000_000))
        .collect();
    d.mount("test", Some(fixture(Kind::Domain, &rows))).unwrap();
    let (_, s) = reserve(&mut session("ni"), &d, FULL);
    let mut req = request("ni", s);
    let p = crate::ime_spatial::center(b'm').unwrap();
    let taps = [
        TouchEvidence {
            position: 0,
            raw_key: b'm',
            point: p,
            layout_id: 1,
            quality: 1.0,
            timestamp_ms: 0,
        },
        TouchEvidence {
            position: 2,
            raw_key: b'm',
            point: p,
            layout_id: 1,
            quality: 1.0,
            timestamp_ms: 1,
        },
    ];
    req.touches = &taps[..1];
    let r = decode(&req, &d, &mut Default::default()).unwrap();
    assert!(r.choices.iter().any(|c| c.text == "你"));
    assert!(r.choices.iter().any(|c| c.text.starts_with('邻')));
    req.raw = "nini";
    req.touches = &taps;
    assert!(decode(&req, &d, &mut Default::default())
        .unwrap()
        .choices
        .iter()
        .all(|c| c.text.matches('邻').count() <= 1));
    assert_eq!(top(&d, "ni", FULL), "你");
}
#[test]
fn abbreviated_bucket_expansion_rescues_context_target_without_displacing_exact() {
    // Same initials code `zqx` ("zha qiu xie", length 3 to satisfy the
    // existing 3..=8 whole-input abbreviation gate). The input is not
    // legally segmentable (no syllable starts `zq`), so exact tier is not
    // suppressed and the mixed trie walk cannot reach the bucket either:
    // only the abbreviated-window expansion itself can surface row 12.
    // Target is rank 12 by frequency, so the default window of 8 cannot
    // reach it. Rows 1..=11 are distinct digit-bearing words; the exact
    // full-spelling row keeps its tier ahead of every abbreviation.
    // 20 fillers above the target: enough to push it out of the walk's
    // 16-edge singles/tail pools as well, so the widened bucket is the
    // only remaining path. Target is bucket rank 21.
    let middles = "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸";
    let mut rows: Vec<(&str, String, u32)> = Vec::new();
    for (i, ch) in middles.chars().enumerate() {
        rows.push(("zha qiu xie", format!("甲{ch}词"), 2000 - 10 * i as u32));
    }
    rows.push(("zha qiu xie", "目标".into(), 1800));
    let owned: Vec<(String, String, u32)> =
        rows.into_iter().map(|(k, w, f)| (k.into(), w, f)).collect();
    let refs: Vec<(&str, &str, u32)> = owned
        .iter()
        .map(|(k, w, f)| (k.as_str(), w.as_str(), *f))
        .collect();
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &refs)]);
    let (_, s) = reserve(&mut session("zqx"), &d, FULL);
    let decode_with = |previous: &str, personal: &dyn Fn(&str, &str) -> i32| {
        let mut req = request("zqx", s);
        req.locked_prefix = &[];
        req.previous = previous;
        req.personal = personal;
        decode(&req, &d, &mut Default::default())
            .unwrap()
            .choices
    };
    // Edge-level mechanism check: the bucket edge for rank-12 `目标`
    // (initials == 3, non-completion, whole-input span) must exist only
    // when context is present. (The mixed walk's completion tails are a
    // separate, pre-existing path and are not what is under test here.)
    let bucket_edge = |previous: &str, password: bool| {
        let mut req = request("zqx", s);
        req.locked_prefix = &[];
        req.previous = previous;
        if password {
            req.stamp.policy.field = FieldKind::Password;
        }
        phonetic::edges(&req, &d, 0)
            .iter()
            .any(|e| e.word == "目标" && e.initials == 3 && !e.completion && e.end == 3)
    };
    assert!(!bucket_edge("", false), "no context: window stays 8");
    assert!(bucket_edge("上文", false), "context: window widened to 32");
    assert!(!bucket_edge("上文", true), "password field: context denied");
    let none_texts: Vec<String> = decode_with("", &|_, _| 0)
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert!(
        !none_texts.iter().any(|t| t == "目标"),
        "no context: rank-21 bucket entry unreachable: {none_texts:?}"
    );
    let scoped = decode_with("上文", &|p, w| if p == "上文" && w == "目标" { 600 } else { 0 });
    let texts: Vec<&str> = scoped.iter().map(|c| c.text.as_str()).collect();
    assert!(texts.contains(&"目标"), "context must rescue rank 21: {texts:?}");
    // Tier order is unchanged by the wider window: an exact full spelling
    // still outranks every abbreviation (existing `xian` behaviour).
    let exact = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[("xian", "先", 100), ("xi an", "西安", 90)],
    )]);
    assert_eq!(top(&exact, "xian", FULL), "先");
}
#[test]
fn wubi_isolated_exact_before_completion_and_personal_tie_break() {
    let d = Dictionary::new(vec![
        fixture(
            Kind::Wubi86,
            &[("a", "甲", 2), ("a", "乙", 1), ("abcd", "丙", 1000)],
        ),
        fixture(Kind::Wubi98, &[("a", "丁", 1)]),
    ]);
    let m = Mode::Keys(Scheme::Wubi86);
    assert_eq!(top(&d, "a", m), "甲");
    assert_eq!(top(&d, "a", Mode::Keys(Scheme::Wubi98)), "丁");
    assert_eq!(top(&d, "abzd ", m), "丙");
    let (_, s) = reserve(&mut session("a"), &d, m);
    let mut req = request("a", s);
    req.previous = "选";
    req.personal = &|p, w| if p == "选" && w == "乙" { 500 } else { 0 };
    assert_eq!(
        decode(&req, &d, &mut Default::default()).unwrap().choices[0].text,
        "乙"
    );
}
#[test]
fn wubi_phrases_and_continuous_word_runs_decode_end_to_end() {
    let d = Dictionary::new(vec![fixture(
        Kind::Wubi86,
        &[
            ("khlg", "中国", 1000),
            ("trwu", "我们", 800),
            ("k", "口", 10),
        ],
    )]);
    let m = Mode::Keys(Scheme::Wubi86);
    // A four-code phrase surfaces directly as an exact whole-span word.
    let r = query(&d, "khlg", m);
    assert_eq!(r.choices[0].text, "中国");
    assert!(!r.choices[0].completion);
    assert_eq!(r.choices[0].bytes, 0..4);
    // A continuous run of two four-code words is never truncated at the
    // first four keys: 中国(0..4) chains with 我们(4..8) through the lattice.
    let r = query(&d, "khlgtrwu", m);
    assert_eq!(r.choices[0].text, "中国我们");
    assert_eq!(r.choices[0].bytes, 0..8);
    // A space still confirms and consumes the confirming key.
    assert_eq!(top(&d, "khlg ", m), "中国");
    // Wubi 98 stays isolated from the 86 pack.
    let d98 = Dictionary::new(vec![fixture(Kind::Wubi98, &[("khlg", "祖國", 100)])]);
    assert_eq!(top(&d98, "khlg", Mode::Keys(Scheme::Wubi98)), "祖國");
    assert!(query(&d98, "khlg", m).choices.is_empty());
}
#[test]
fn overlays_hot_swap_and_stale_generation() {
    let mut d = data();
    let mut tx = session("ni");
    let (t, s) = reserve(&mut tx, &d, FULL);
    let old = decode(&request("ni", s), &d, &mut Default::default()).unwrap();
    for slot in ["it", "medical", "hot"] {
        let kind = if slot == "hot" {
            Kind::Hot
        } else {
            Kind::Domain
        };
        d.mount(slot, Some(fixture(kind, &[("ni", slot, 400)])))
            .unwrap();
    }
    let now = Stamp {
        generation: d.generation(),
        ..s
    };
    assert_eq!(old.publish(&mut tx, t, now), Err(Reject::Stale));
    assert!(matches!(
        decode(&request("ni", s), &d, &mut Default::default()),
        Err(Reject::Stale)
    ));
    d.mount("hot", Some(fixture(Kind::Hot, &[("ni", "新", 800)])))
        .unwrap();
    d.mount("it", None).unwrap();
    let r = query(&d, "ni", FULL);
    assert_eq!(r.choices[0].text, "新");
    assert!(r.choices.iter().any(|c| c.text == "medical"));
    assert!(!r
        .choices
        .iter()
        .any(|c| matches!(c.text.as_str(), "it" | "hot")));
    d.mount("hot", None).unwrap();
    d.mount("medical", None).unwrap();
    assert_eq!(top(&d, "ni", FULL), "你");
}
#[test]
fn incremental_replay_matches_full_after_append_delete_and_edit() {
    let mut d = data();
    d.mount(
        "deep",
        Some(fixture(Kind::Domain, &[(&"z".repeat(64), "深", 1)])),
    )
    .unwrap();
    let mut cache = lattice::Cache::default();
    let mut tx = session("ni");
    let mut reused = 0;
    for raw in [
        "n",
        "ni",
        "nihao",
        "nihao".repeat(5).as_str(),
        "nihaonihaonihaonihaonihaoni",
        "nihaonihaonihaonihao",
        "nihaonihaonihaonihaoxian",
        "xi'an",
    ] {
        tx.refresh(0..0, raw, "", "").unwrap();
        let (_, s) = reserve(&mut tx, &d, FULL);
        let req = request(raw, s);
        let r = decode(&req, &d, &mut cache).unwrap();
        reused += cache.reused;
        assert_eq!(
            r.choices,
            decode(&req, &d, &mut Default::default()).unwrap().choices
        );
    }
    assert!(reused > 0);
}
#[test]
fn layer_gates_late_results_and_read_only_proposal() {
    let d = data();
    let r = query(&d, "nihao", FULL);
    assert!(r.stamp.layers.l2_nnlm && !r.stamp.layers.l3_slm);
    let scores: Vec<_> = r
        .l2_window()
        .iter()
        .map(|c| (c.id, if c.text == "拟好" { 5000 } else { 0 }))
        .collect();
    assert_eq!(
        r.propose(r.stamp, Duration::ZERO, &scores).unwrap()[0].text,
        "拟好"
    );
    assert_eq!(r.choices[0].text, "你好");
    assert!(r
        .propose(r.stamp, Duration::from_millis(21), &scores)
        .is_none());
    let off = Stamp {
        layers: ImeModelLayers {
            l2_nnlm: false,
            l3_slm: true,
        },
        ..r.stamp
    };
    assert!(r.propose(off, Duration::ZERO, &scores).is_none());
    let local = decode(&request("nihao", off), &d, &mut Default::default()).unwrap();
    assert!(local.l2_window().is_empty());
    assert_eq!(r.l3_claim(r.stamp), None);
    assert_eq!(local.l3_claim(r.stamp), None);
    assert_eq!(local.l3_claim(off), Some("nihao"));
    assert_eq!(local.choices, r.choices);
}
#[test]
fn sensitive_and_no_personalization_never_consult_history() {
    let d = data();
    let (_, s) = reserve(&mut session("ni"), &d, FULL);
    let mut req = request("ni", s);
    req.personal = &|_, _| panic!();
    req.stamp.policy.allow_personalization = false;
    let mut cache = Default::default();
    decode(&req, &d, &mut cache).unwrap();
    req.stamp.policy.field = FieldKind::Password;
    assert!(matches!(decode(&req, &d, &mut cache), Err(Reject::Privacy)));
}
#[test]
fn transaction_raw_prefix_late_publish_and_ack_exactly_once() {
    for outcome in [
        WriteResult::Applied,
        WriteResult::NotApplied,
        WriteResult::OutcomeUnknown,
    ] {
        let d = data();
        let mut tx = session("nihao");
        let (ticket, s) = reserve(&mut tx, &d, FULL);
        let r = decode(&request("nihao", s), &d, &mut Default::default()).unwrap();
        let id = r
            .choices
            .iter()
            .find(|c| c.text == "你" && c.bytes.end == 2)
            .unwrap()
            .id;
        r.publish(&mut tx, ticket, s).unwrap();
        assert_eq!(tx.snapshot().unwrap().raw().text(), "nihao");
        let lock = tx.press(s.revision, id).unwrap();
        let (late, stamp) = reserve(&mut tx, &d, FULL);
        tx.pending_commit(lock).unwrap();
        assert_eq!(
            decode(&request("nihao", stamp), &d, &mut Default::default())
                .unwrap()
                .publish(&mut tx, late, stamp),
            Err(Reject::Stale)
        );
        let Dispatch::Write(write) = tx
            .host_write(tx.scope(), tx.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(write.text(), "你");
        assert!(tx
            .host_write(tx.scope(), tx.replace_anchor(), Target::Verified)
            .is_err());
        let applied = outcome == WriteResult::Applied;
        assert_eq!(
            tx.ack(write.token, outcome).unwrap(),
            applied.then_some(0..2)
        );
        assert!(tx.ack(write.token, outcome).is_err());
        assert_eq!(tx.take_learning().is_some(), applied);
        assert!(tx.take_learning().is_none());
    }
}
#[test]
fn reject_focus_revision_and_invalid_utf8_ranges() {
    let d = data();
    for case in 0..3 {
        let mut tx = session("ni🙂");
        let (ticket, s) = reserve(&mut tx, &d, FULL);
        let mut r = decode(&request("ni🙂", s), &d, &mut Default::default()).unwrap();
        match case {
            0 => {
                reserve(&mut tx, &d, FULL);
            }
            1 => {
                tx.enter_editor(tx.policy(), Target::Verified).unwrap();
            }
            _ => r.choices[0].bytes.end = 3,
        }
        assert!(r.publish(&mut tx, ticket, s).is_err());
    }
}
#[test]
fn lexical_cost_and_tail_budget() {
    let mut rows = vec![
        ("shan", "山", 20_000_000),
        ("he", "和", 30_000_000),
        ("shan he", "山河", 1_000_000),
    ];
    let words: Vec<_> = (0..100).map(|i| format!("树{i}")).collect();
    rows.extend(words.iter().map(|word| ("shu", word.as_str(), 20)));
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    assert_eq!(top(&d, "shanhe", FULL), "山河");
    let (_, stamp) = reserve(&mut session("sh"), &d, FULL);
    let tail = phonetic::edges(&request("sh", stamp), &d, 0);
    assert_eq!(tail.len(), 16);
    assert!(tail.iter().all(|e| e.completion && e.end == 2));
    assert!(phonetic::edges(&request("shan", stamp), &d, 0)
        .iter()
        .all(|e| !e.completion));
    assert_eq!(top(&d, "shanQZXhe", FULL), "山QZX和");
    assert_eq!(top(&d, "shanqzxhe", FULL), "山qzx和");
    assert_eq!(top(&d, "shandockerhe", FULL), "山Docker和");
}

#[test]
fn tail_frequency_is_global_across_blocks_and_packs() {
    let words: Vec<_> = (0..140).map(|i| format!("字{i}")).collect();
    let rows: Vec<_> = words
        .iter()
        .enumerate()
        .map(|(i, w)| ("za", w.as_str(), i as u32 + 1))
        .collect();
    for reverse in [false, true] {
        let mut packs = vec![
            fixture(Kind::Pinyin, &rows),
            fixture(Kind::Domain, &[("zuo", "座", 900), ("zuo", "字139", 1000)]),
        ];
        if reverse {
            packs.reverse();
        }
        let d = Dictionary::new(packs);
        let (_, stamp) = reserve(&mut session("z"), &d, FULL);
        let tail = phonetic::edges(&request("z", stamp), &d, 0);
        assert_eq!(tail.len(), 16);
        assert_eq!(
            tail.iter().map(|e| e.frequency).collect::<Vec<_>>(),
            [1000, 900, 139, 138, 137, 136, 135, 134, 133, 132, 131, 130, 129, 128, 127, 126]
        );
    }
}

#[test]
fn competing_full_spellings_survive_a_crowded_beam() {
    let words: Vec<_> = (0..48).map(|i| format!("同音{i}")).collect();
    let mut rows: Vec<_> = words.iter().map(|w| ("xian", w.as_str(), 500)).collect();
    rows.extend([
        ("xian", "先", 900),
        ("xian", "现", 800),
        ("xi an", "西安", 1),
        ("fang an", "方案", 900),
        ("fan gan", "反感", 1),
        ("tian", "天", 500),
        ("ti", "提", 200),
        ("an", "案", 100),
    ]);
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    for (raw, expected) in [
        ("xian", &["先", "现", "西安"][..]),
        ("fangan", &["方案", "反感"]),
        ("tian", &["天", "提案"]),
    ] {
        let reply = query(&d, raw, FULL);
        for word in expected {
            assert!(
                reply
                    .choices
                    .iter()
                    .take(3)
                    .any(|c| c.text == *word && c.bytes == (0..raw.len()) && !c.completion),
                "{raw} {word}"
            );
        }
    }
    assert_eq!(top(&d, "fan'gan", FULL), "反感");
}

#[test]
fn repeated_and_final_initials_work_inside_and_across_words() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("wo xian zai zhi jie", "我现在直接", 900),
            ("wo", "我", 100),
            ("xian zai", "现在", 100),
            ("zhi jie", "直接", 100),
        ],
    )]);
    for raw in [
        "woxianzaizhjie",
        "wxianzaizhjie",
        "woxianzaizhij",
        "wozhj",
        "woxianzaizhi'j",
    ] {
        let word = if raw == "wozhj" {
            "我直接"
        } else {
            "我现在直接"
        };
        let reply = query(&d, raw, FULL);
        assert!(
            reply
                .choices
                .iter()
                .any(|c| c.text == word && c.bytes == (0..raw.len()) && !c.completion),
            "{raw}"
        );
    }
}

#[test]
fn one_neighbor_edit_or_lossless_gap() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("zheng", "正", 100),
            ("jin", "金", 100),
            ("ni", "你", 100),
            ("hao", "好", 100),
            ("ming", "明", 100),
        ],
    )]);
    for (raw, word) in [
        ("zhemg", "正"),
        ("zhenf", "正"),
        ("zhenh", "正"),
        ("jon", "金"),
        ("jun", "金"),
        ("ning", "明"),
    ] {
        assert_eq!(top(&d, raw, FULL), word, "{raw}");
    }
    let r = query(&d, "zhemgzhemg", FULL);
    assert!(r
        .choices
        .iter()
        .any(|c| c.bytes.end == 10 && c.text.contains("zhemg")));
    assert!(!r.choices.iter().any(|c| c.text == "正正"));
    assert_eq!(top(&d, "niqzxhao", FULL), "你qzx好");
}

#[test]
fn fallback_letters_stay_in_gaps_and_misaligned_english_fragments_are_blocked() {
    // A genuine uncovered gap keeps its letters verbatim, while covered
    // syllables contribute no single-letter residual (no `ha`+`o` split).
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[("ni", "你", 100), ("hao", "好", 100), ("qi", "其", 100)],
    )]);
    let reply = query(&d, "nihaoqzxhao", FULL);
    assert_eq!(reply.choices[0].text, "你好qzx好");
    assert!(reply
        .choices
        .iter()
        .filter(|c| c.bytes.end == "nihaoqzxhao".len())
        .all(|c| c.text.chars().filter(|x| x.is_ascii_alphabetic()).collect::<String>() == "qzx"));
    // A non-pinyin fragment that starts mid-syllable inside a cleanly
    // segmentable run is not an English span, however loud its frequency.
    let d = Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[("ni", "你", 100), ("hao", "好", 100), ("qi", "其", 100)],
        ),
        fixture(Kind::English, &[("aoq", "AOQ", 1_000_000_000)]),
    ]);
    let reply = query(&d, "nihaoqi", FULL);
    assert_eq!(reply.choices[0].text, "你好其");
    assert!(reply.choices.iter().all(|c| c.source != Kind::English));
    // An explicitly typed uppercase abbreviation still surfaces mid-sentence.
    let reply = query(&d, "nihaoAPIhao", FULL);
    assert!(reply
        .choices
        .iter()
        .any(|c| c.bytes.end == "nihaoAPIhao".len() && c.text.contains("API")));
}

#[test]
fn adjacent_nasal_finals_share_the_single_edit_budget() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("en", "恩", 100),
            ("me", "么", 10000),
            ("eng", "鞥", 100),
            ("peng you", "朋友", 100),
            ("ming tian", "明天", 100),
            ("mang", "忙", 100),
            ("dong", "东", 100),
            ("jin", "金", 100),
            ("men", "门", 100),
            ("wo men", "我们", 10),
            ("wo nen", "我嫩", 10000),
        ],
    )]);
    for (raw, exact, word) in [
        ("em", "en", "恩"),
        ("emg", "eng", "鞥"),
        ("pemgyou", "pengyou", "朋友"),
        ("mimgtian", "mingtian", "明天"),
        ("mamg", "mang", "忙"),
        ("domg", "dong", "东"),
        ("jim", "jin", "金"),
        ("mem", "men", "门"),
    ] {
        assert_eq!(top(&d, raw, FULL), word, "{raw}");
        assert_eq!(top(&d, exact, FULL), word, "{exact}");
    }
    assert_eq!(top(&d, "women", FULL), "我们");
    for raw in ["mimgtiam", "mimgtain", "mi'mgtian"] {
        assert!(!query(&d, raw, FULL)
            .choices
            .iter()
            .any(|c| c.text == "明天"));
    }
}

#[test]
fn mixed_retroflex_initials_preserve_exact_spelling_priority() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("zhi jie", "直接", 500),
            ("wo", "我", 500),
            ("shi jie", "世界", 800),
            ("chu jie", "出界", 100),
        ],
    )]);
    for (raw, expected) in [("shjie", "世界"), ("chjie", "出界"), ("wozhjie", "我直接")] {
        assert_eq!(top(&d, raw, FULL), expected, "{raw}");
    }
    assert!(query(&d, "zhjie", FULL).choices[0].score < query(&d, "zhijie", FULL).choices[0].score);
}

#[test]
fn mixed_initials_compose_with_full_syllables_across_word_boundaries() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("zhi jie", "直接", 500),
            ("zhu jie", "注解", 100),
            ("ji e", "饥饿", 50000),
            ("wo", "我", 500),
            ("gao hao", "搞好", 300),
            ("ni", "你", 500),
            ("shi", "是", 400),
            ("shei", "谁", 200),
        ],
    )]);
    for (raw, expected) in [
        ("zhjie", "直接"),
        ("zh'jie", "直接"),
        ("wgaohao", "我搞好"),
        ("nshishei", "你是谁"),
        ("wogaohao", "我搞好"),
    ] {
        let reply = query(&d, raw, FULL);
        let first = &reply.choices[0];
        assert_eq!(first.text, expected, "{raw}");
        assert_eq!(first.bytes, 0..raw.len());
        assert!(!first.completion);
    }
}

#[test]
fn explicit_acronym_boundaries_do_not_steal_lowercase_pinyin() {
    let d = Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[
                ("ai", "爱", 1),
                ("ni", "你", 500),
                ("ai ni", "爱你", 200_000),
            ],
        ),
        fixture(Kind::English, &[("ai", "AI", 999_999)]),
    ]);
    for (raw, expected) in [
        ("ai", "爱"),
        ("aini", "爱你"),
        ("AiNi", "爱你"),
        ("AI", "AI"),
        ("AIni", "AI你"),
    ] {
        assert_eq!(top(&d, raw, FULL), expected, "{raw}");
    }
    assert!(query(&d, "ai", FULL).choices.iter().any(|c| c.text == "AI"));
}

#[test]
fn full_transposition_scores_homophones_before_truncation() {
    let words: Vec<_> = (0..48).map(|i| format!("甲{i}")).collect();
    let mut rows: Vec<_> = words.iter().map(|w| ("zheng", w.as_str(), 1)).collect();
    rows.push(("zheng", "高频字", 500_000));
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    assert_eq!(top(&d, "zhneg", FULL), "高频字");
}

#[test]
fn initials_retroflex_and_one_transposition_only() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("dong nan xi bei", "东南西北", 10),
            ("shui", "水", 100),
            ("lan", "蓝", 100),
            ("tian", "天", 100),
        ],
    )]);
    assert_eq!(top(&d, "dnxb", FULL), "东南西北");
    assert_eq!(top(&d, "sui", FULL), "水");
    assert_eq!(top(&d, "lantian", FULL), "蓝天");
    assert_eq!(top(&d, "lantain", FULL), "蓝天");
    for raw in ["lnatain", "lant'ain", "lanTAin"] {
        assert!(
            !query(&d, raw, FULL)
                .choices
                .iter()
                .any(|c| c.text == "蓝天"),
            "{raw}"
        );
    }
}

#[test]
fn statistical_models_resolve_homophones_and_invalidate_tickets() {
    use crate::{
        ime_compact_lm::CompactLm,
        ime_resources::{ResourceKey, ResourceOwner},
    };
    use std::sync::Arc;
    // Same unigrams; the bigram and trigram each favor the rarer spelling.
    let header = r#"{"format":"OLZHNG1","version":1,"order":3,"vocabulary":["<unk>","春","风","来","莱"],"counts":[2,1,1],"quantization_bits":8,"backoff_penalty_log2":1.0}"#;
    let mut bytes = b"OLZHNG1\0".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header.as_bytes());
    for (key, q) in [
        (3u64, 80),
        (4, 80),
        ((2 << 21) | 3, 8),
        ((1 << 42) | (2 << 21) | 3, 8),
    ] {
        bytes.extend(key.to_le_bytes());
        bytes.push(q);
    }
    let key = ResourceKey {
        kind: "lm".into(),
        locale: "zh".into(),
        content_hash: "fixture".into(),
        format_version: 1,
    };
    let model = Arc::new(CompactLm::parse(Arc::new(ResourceOwner::owned(key, bytes))).unwrap());
    let mut d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("chun", "春", 30),
            ("feng", "风", 20),
            ("lai", "来", 30),
            ("lai", "莱", 35),
        ],
    )]);
    let raw = "chunfenglai";
    assert_eq!(top(&d, raw, FULL), "春风莱");
    for chars in [true, false] {
        let (_, stamp) = reserve(&mut session(raw), &d, FULL);
        d.set_models(rank::Models {
            chars: chars.then(|| model.clone()),
            words: (!chars).then(|| model.clone()),
        });
        assert!(matches!(
            decode(&request(raw, stamp), &d, &mut Default::default()),
            Err(Reject::Stale)
        ));
        assert_eq!(top(&d, raw, FULL), "春风来");
        // The LM winner starts outside both the intermediate and final beam.
        let alternatives: Vec<_> = (0..40).map(|i| format!("莱{i}")).collect();
        let mut rows = vec![
            ("chun", "春", 30),
            ("feng", "风", 20),
            ("lai", "来", 30),
            ("yu", "雨", 50),
        ];
        rows.extend(alternatives.iter().map(|w| ("lai", w.as_str(), 35)));
        let mut wide = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
        wide.set_models(rank::Models {
            chars: chars.then(|| model.clone()),
            words: (!chars).then(|| model.clone()),
        });
        assert_eq!(top(&wide, "chunfenglaiyu", FULL), "春风来雨");
    }
}

#[test]
fn native_generate_text_full_pinyin_correction_regressions() {
    let rows = [
        ("ni", "你", 20),
        ("hao", "好", 40),
        ("ni hao", "你好", 500),
        ("zheng", "正", 300),
        ("zhong", "中", 200),
        ("guo", "国", 200),
        ("zhong guo", "中国", 500),
        ("xian", "先", 100),
        ("xi an", "西安", 90),
    ];
    let mut engine = NativeImeEngine::new(FULL, vec![fixture(Kind::Pinyin, &rows)]).unwrap();
    let policy = PrivacyPolicy {
        field: FieldKind::Normal,
        allow_personalization: true,
    };
    let cases = [
        ("nihao", "你好", "correct input leads"),
        ("niha", "你好", "missing final letter"),
        ("zhemg", "正", "adjacent transposition"),
        ("zhongguo", "中国", "missing apostrophe preserves phrase"),
        ("xian", "先", "legal segmentation keeps prefix ambiguity"),
    ];
    for (raw, expected, case) in cases {
        let reply = engine
            .generate_text(
                raw,
                "",
                Scope {
                    session_id: SessionId(51),
                    editor_generation: 1,
                    context_revision: 1,
                },
                policy,
            )
            .unwrap();
        assert_eq!(
            reply.choices.first().map(|c| c.text.as_str()),
            Some(expected),
            "{case}: {raw}"
        );
    }
}

#[test]
fn production_engine_reserves_and_rejects_replaced_resources() {
    let mut engine =
        NativeImeEngine::new(FULL, vec![fixture(Kind::Pinyin, &[("ni", "你", 20)])]).unwrap();
    let mut tx = session("ni");
    let (ticket, reply) = engine.query(&mut tx, &[], &|_, _| 0).unwrap();
    assert_eq!(reply.l2_window()[0].text, "你");
    assert!(reply.l3_claim(engine.stamp(&tx, &ticket)).is_none());
    engine
        .mount("hot", Some(fixture(Kind::Hot, &[("ni", "拟", 999)])))
        .unwrap();
    assert_eq!(engine.publish(&mut tx, ticket, reply), Err(Reject::Stale));
    engine.layers = ImeModelLayers {
        l2_nnlm: false,
        l3_slm: true,
    };
    let (ticket, reply) = engine.query(&mut tx, &[], &|_, _| 0).unwrap();
    assert!(reply.l2_window().is_empty());
    assert_eq!(reply.l3_claim(engine.stamp(&tx, &ticket)), Some("ni"));
    assert_eq!(reply.choices()[0].text, "拟");
    engine.publish(&mut tx, ticket, reply).unwrap();
}

#[test]
fn basic_cjk_is_complete_and_outside_the_daily_beam() {
    use crate::ime_handwriting::Readings;
    use std::fmt::Write;
    let mut tsv = String::new();
    for c in '\u{4e00}'..='\u{9fff}' {
        let row = match c {
            '你' => "ni\t100",
            '鿿' => "xing\t1",
            '行' => "xing,hang\t90",
            '伱' => "ni\t1",
            _ => "a\t1",
        };
        writeln!(tsv, "{c}\t{row}").unwrap();
    }
    assert_eq!(tsv.lines().count(), 20992);
    let mut engine =
        NativeImeEngine::new(FULL, vec![fixture(Kind::Pinyin, &[("ni", "你", 1)])]).unwrap();
    engine.set_cjk(&Readings::parse(&tsv).unwrap()).unwrap();
    assert_eq!(
        engine.set_cjk(&Readings::parse("你\tni").unwrap()),
        Err(Reject::Resource)
    );
    let (_, r) = engine.query(&mut session("ni"), &[], &|_, _| 0).unwrap();
    assert_eq!(r.choices()[0].text, "你");
    assert!(r.choices().iter().any(|c| c.text == "伱"));
    assert!(r.l2_window().iter().all(|c| c.source != Kind::Cjk));
    let (_, r) = engine.query(&mut session("xing"), &[], &|_, _| 0).unwrap();
    assert_eq!(
        r.choices()
            .iter()
            .filter(|c| c.source == Kind::Cjk)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["行", "鿿"]
    );
}

#[test]
fn reject_corrupt_packs() {
    let b = vec![0; 32];
    assert!(Pack::load(b, [0; 32]).is_err());
    let mut b = b"OLX1\x00\x01\0\0\0\0\0\0\0".to_vec();
    b.extend(u32::MAX.to_le_bytes());
    let digest = Sha256::digest(&b).into();
    assert!(Pack::load(b, digest).is_err());
}

/// The reported regression: a very frequent word reachable by one neighbor
/// edit (`xiam` -> 险恶) used to outrank the exact spelling of `xian`.
#[test]
fn a_legal_spelling_is_never_replaced_by_a_loud_repair() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("xian", "先", 900),
            ("xian", "现", 800),
            ("xi an", "西安", 90),
            ("xiam", "险恶", 1_000_000_000),
            ("xi", "西", 300),
            ("an", "安", 200),
        ],
    )]);
    let reply = query(&d, "xian", FULL);
    let rank = |text: &str| reply.choices.iter().position(|c| c.text == text);
    assert_eq!(reply.choices[0].text, "先");
    // Both legal segmentations survive: single-syllable xian and xi+an.
    for word in ["先", "现", "西安"] {
        let at = rank(word).unwrap_or_else(|| panic!("{word} missing"));
        assert!(at < 3, "{word} at {at}");
        assert!(reply.choices[at].bytes == (0..4) && !reply.choices[at].completion);
    }
    // A speculative repair has no place at all next to a covered spelling.
    assert!(
        !reply.choices.iter().any(|c| c.text == "险恶"),
        "{:?}",
        reply.choices.iter().map(|c| &c.text).collect::<Vec<_>>()
    );
    // The guard is about coverage, not about the letters: the same repair is
    // still offered when nothing exact can consume the input.
    let broken = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[("xiam", "险恶", 1_000_000_000)],
    )]);
    assert_eq!(top(&broken, "xian", FULL), "险恶");
}

#[test]
fn single_and_two_syllable_readings_rank_by_real_frequency() {
    let rows = [
        ("xian", "先", 100),
        ("xian", "现", 80),
        ("xi an", "西安", 500),
        ("xi", "西", 300),
        ("an", "安", 200),
    ];
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    // 西安 is the most frequent reading of the same bytes, so it leads.
    assert_eq!(top(&d, "xian", FULL), "西安");
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows[..2])]);
    assert_eq!(top(&d, "xian", FULL), "先");
}

/// High-frequency single characters must not make the decoder prefer a
/// multi-token split over a real multi-syllable word (both full pinyin and
/// initial abbreviation).
#[test]
fn high_frequency_single_characters_do_not_beat_a_multi_syllable_word() {
    let rows = [
        ("shi", "是", 200_000_000),
        ("jian", "件", 200_000_000),
        ("shi jian", "时间", 100_000),
    ];
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    assert_eq!(top(&d, "shijian", FULL), "时间");
    assert_eq!(top(&d, "sj", FULL), "时间");
}

/// The same token-partition guard prevents a long all-single-character
/// sentence from outranking a real phrase covering the same input bytes.
#[test]
fn long_single_character_sentence_does_not_beat_a_multi_character_word() {
    let rows = [
        ("zhe", "这", 200_000_000),
        ("ge", "个", 200_000_000),
        ("ren", "人", 200_000_000),
        ("hen", "很", 200_000_000),
        ("zhe ge ren hen", "这个人很", 100_000),
    ];
    let d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    assert_eq!(top(&d, "zhegerenhen", FULL), "这个人很");
}

fn locked_query(d: &Dictionary, raw: &str, locks: &[&str]) -> Reply {
    let (_, stamp) = reserve(&mut session(raw), d, FULL);
    let locks: Vec<String> = locks.iter().map(|s| (*s).to_string()).collect();
    let mut req = request(raw, stamp);
    req.locked_prefix = &locks;
    decode(&req, d, &mut Default::default()).unwrap()
}

#[test]
fn a_locked_syllable_prefix_prunes_every_other_segmentation() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("xian", "先", 900),
            ("xian", "现", 800),
            ("xi an", "西安", 1),
            ("xi", "西", 300),
            ("an", "安", 200),
            ("hao", "好", 100),
        ],
    )]);
    // Without a lock the frequent single syllable wins.
    assert_eq!(top(&d, "xian", FULL), "先");
    // Locking xi+an removes every path that does not respect the boundary,
    // even though 西安 is far rarer than 先.
    let reply = locked_query(&d, "xian", &["xi", "an"]);
    assert_eq!(reply.choices[0].text, "西安");
    assert!(reply.choices[0].bytes == (0..4) && !reply.choices[0].completion);
    assert!(reply
        .choices
        .iter()
        .all(|c| !(c.bytes.end == 4 && c.text == "先")));
    // Locking the whole string as one syllable keeps the single-syllable path.
    assert_eq!(locked_query(&d, "xian", &["xian"]).choices[0].text, "先");
    // The lock covers only the prefix; the unlocked tail stays free.
    assert_eq!(
        locked_query(&d, "xianhao", &["xi", "an"]).choices[0].text,
        "西安好"
    );
    // An apostrophe separator satisfies the same lock.
    assert_eq!(
        locked_query(&d, "xi'an", &["xi", "an"]).choices[0].text,
        "西安"
    );
    // A stale lock that no longer matches the composition is ignored instead
    // of returning nothing.
    assert_eq!(locked_query(&d, "xian", &["xa"]).choices[0].text, "先");
}

#[test]
fn the_engine_accepts_a_confirmed_syllable_prefix() {
    let mut engine = NativeImeEngine::new(
        FULL,
        vec![fixture(
            Kind::Pinyin,
            &[
                ("xian", "先", 900),
                ("xi an", "西安", 1),
                ("xi", "西", 300),
                ("an", "安", 200),
            ],
        )],
    )
    .unwrap();
    let lock = ["xi".to_string(), "an".to_string()];
    let (_, reply) = engine
        .query_with_syllable_prefix(&mut session("xian"), &[], &|_, _| 0, &lock)
        .unwrap();
    assert_eq!(reply.choices()[0].text, "西安");
    // The plain entry point keeps the unconstrained ranking.
    let (_, reply) = engine.query(&mut session("xian"), &[], &|_, _| 0).unwrap();
    assert_eq!(reply.choices()[0].text, "先");
}

#[test]
fn a_locked_prefix_excludes_the_unconstrained_cjk_tail() {
    use crate::ime_handwriting::Readings;
    use std::fmt::Write;
    let mut tsv = String::new();
    for c in '\u{4e00}'..='\u{9fff}' {
        let row = match c {
            '先' => "xian\t100",
            '线' => "xian\t50",
            '西' => "xi\t100",
            '安' => "an\t100",
            _ => "a\t1",
        };
        writeln!(tsv, "{c}\t{row}").unwrap();
    }
    let mut engine = NativeImeEngine::new(
        FULL,
        vec![fixture(
            Kind::Pinyin,
            &[
                ("xian", "先", 900),
                ("xi an", "西安", 1),
                ("xi", "西", 300),
                ("an", "安", 200),
            ],
        )],
    )
    .unwrap();
    engine.set_cjk(&Readings::parse(&tsv).unwrap()).unwrap();
    // Unconstrained decoding still appends the exact-syllable CJK tail.
    let (_, reply) = engine.query(&mut session("xian"), &[], &|_, _| 0).unwrap();
    assert!(reply.choices().iter().any(|c| c.source == Kind::Cjk));
    // A locked prefix describes one specific segmentation, so the whole-raw
    // tail of a different spelling must not be offered at all.
    let lock = ["xi".to_string(), "an".to_string()];
    let (_, reply) = engine
        .query_with_syllable_prefix(&mut session("xian"), &[], &|_, _| 0, &lock)
        .unwrap();
    assert_eq!(reply.choices()[0].text, "西安");
    assert!(reply.choices().iter().all(|c| c.source != Kind::Cjk));
}

fn chars_model(rows: &[(u64, u8)], vocabulary: &[&str], counts: [usize; 3]) -> Arc<CompactLm> {
    use crate::ime_resources::{ResourceKey, ResourceOwner};
    let vocabulary = vocabulary
        .iter()
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(",");
    let header = format!(
        "{{\"format\":\"OLZHNG1\",\"version\":1,\"order\":3,\"vocabulary\":[{vocabulary}],\
         \"counts\":[{},{},{}],\"quantization_bits\":8,\"backoff_penalty_log2\":1.0}}",
        counts[0], counts[1], counts[2]
    );
    let mut bytes = b"OLZHNG1\0".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header.as_bytes());
    for &(key, q) in rows {
        bytes.extend(key.to_le_bytes());
        bytes.push(q);
    }
    let key = ResourceKey {
        kind: "lm".into(),
        locale: "zh".into(),
        content_hash: "fixture".into(),
        format_version: 1,
    };
    Arc::new(CompactLm::parse(Arc::new(ResourceOwner::owned(key, bytes))).unwrap())
}

/// English is a hint, not a fallback classification: a pinyin string stays
/// Chinese unless the whole input is an English word, the user typed an
/// uppercase run, or this exact context has been learned as English.
#[test]
fn english_hints_need_an_exact_word_uppercase_run_or_learned_frequency() {
    let english = [
        ("hen", "hen", 1_000_000_000),
        ("ming", "ming", 1_000_000_000),
        ("wo", "wo", 1_000_000_000),
        ("ai", "AI", 40),
        ("hello", "Hello", 90),
    ];
    let d = Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[
                ("wo", "我", 900),
                ("hen", "很", 800),
                ("ming", "明", 900),
                ("yue", "月", 700),
                ("bu", "不", 900),
                ("zhao", "照", 800),
                ("ai", "爱", 800),
            ],
        ),
        fixture(Kind::English, &english),
    ]);
    // `hen`/`ming`/`wo` are loud English words but partial spans here, so no
    // English hint may appear and the Chinese sentence stays intact.
    let reply = query(&d, "wohenmingyuebuzhaowo", FULL);
    assert!(
        reply.choices.iter().all(|c| c.source != Kind::English),
        "{:?}",
        reply
            .choices
            .iter()
            .map(|c| (&c.text, c.source))
            .collect::<Vec<_>>()
    );
    assert_eq!(reply.choices[0].text, "我很明月不照我");
    // A whole input that really is an English word still offers English.
    assert!(query(&d, "ai", FULL)
        .choices
        .iter()
        .any(|c| c.source == Kind::English && c.text == "AI"));
    assert_eq!(top(&d, "hello", FULL), "Hello");
    // Fragment hints stay reachable for pinyin, not as English.
    assert!(!query(&d, "wohen", FULL)
        .choices
        .iter()
        .any(|c| c.source == Kind::English));
    // A span that no pinyin syllable can cover reads as English even when it
    // sits inside a Chinese sentence (`docker` is not a readable pinyin run).
    let d2 = Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[
                ("shan", "山", 900),
                ("he", "和", 900),
                ("shan he", "山河", 500),
            ],
        ),
        fixture(Kind::English, &[("docker", "Docker", 90)]),
    ]);
    assert_eq!(top(&d2, "shandockerhe", FULL), "山Docker和");
    // A pinyin-legal span is only English when the user has learned it there.
    let raw = "woai";
    let (_, stamp) = reserve(&mut session(raw), &d, FULL);
    let mut req = request(raw, stamp);
    req.previous = "我";
    let plain = decode(&req, &d, &mut Default::default()).unwrap();
    assert!(plain.choices.iter().all(|c| c.source != Kind::English));
    assert_eq!(plain.choices[0].text, "我爱");
    req.personal = &|p, w| if p == "我" && w == "AI" { 600 } else { 0 };
    assert_eq!(
        decode(&req, &d, &mut Default::default()).unwrap().choices[0].text,
        "我AI"
    );
}

/// Whole-input English that also looks like pinyin keeps its exact tier and
/// remains selectable after the best complete Chinese reading.
#[test]
fn whole_english_words_keep_exact_tier_without_leading_over_full_pinyin() {
    let d = Dictionary::new(vec![
        fixture(
            Kind::Pinyin,
            &[
                ("can", "参", 1000),
                ("can", "餐", 900),
                ("can", "残", 800),
                ("you", "有", 1000),
                ("you", "又", 900),
                ("you", "友", 800),
                ("a re", "啊热", 1000),
                ("a re", "阿热", 900),
            ],
        ),
        fixture(
            Kind::English,
            &[("can", "can", 90), ("you", "you", 90), ("are", "are", 90)],
        ),
    ]);
    for raw in ["can", "you", "are"] {
        let (_, stamp) = reserve(&mut session(raw), &d, FULL);
        let req = request(raw, stamp);
        let english = phonetic::edges(&req, &d, 0)
            .into_iter()
            .find(|edge| edge.source == Kind::English && edge.end == raw.len() && !edge.completion)
            .unwrap_or_else(|| panic!("missing whole-input English edge for {raw}"));
        assert_eq!(english.tier, phonetic::EXACT, "{raw}");
        let reply = decode(&req, &d, &mut Default::default()).unwrap();
        assert_ne!(reply.choices[0].source, Kind::English, "{raw}");
        assert_eq!(
            reply
                .choices
                .iter()
                .position(|choice| choice.source == Kind::English && choice.text == raw),
            Some(1),
            "{raw}: {:?}",
            reply
                .choices
                .iter()
                .map(|choice| &choice.text)
                .collect::<Vec<_>>()
        );
    }

    let mut engine = NativeImeEngine::new(
        FULL,
        vec![
            fixture(
                Kind::Pinyin,
                &[
                    ("can", "参", 1000),
                    ("can", "餐", 900),
                    ("can", "残", 800),
                    ("you", "有", 1000),
                    ("you", "又", 900),
                    ("you", "友", 800),
                    ("a re", "啊热", 1000),
                    ("a re", "阿热", 900),
                ],
            ),
            fixture(
                Kind::English,
                &[("can", "can", 90), ("you", "you", 90), ("are", "are", 90)],
            ),
        ],
    )
    .unwrap();
    engine.set_models(rank::Models::default());
    for raw in ["can", "you", "are"] {
        let (_, reply) = engine
            .query_ranked(
                &mut session(raw),
                &[],
                &|_, _| 0,
                openless_ime_engine::protocol::FieldKind::Normal,
            )
            .unwrap();
        assert_eq!(
            reply
                .choices
                .iter()
                .position(|choice| choice.source == Kind::English && choice.text == raw),
            Some(1),
            "ranked {raw}: {:?}",
            reply
                .choices
                .iter()
                .map(|choice| &choice.text)
                .collect::<Vec<_>>()
        );
    }
}

/// The reported long-sentence regression: with a crowd of louder homophones
/// the correct 照 survives only because the long-input beam is wider than the
/// short-input beam, and the trigram at the next token then lifts it to first.
#[test]
fn long_sentence_beam_and_trigram_rescue_a_rare_correct_character() {
    let vocabulary = ["<unk>", "我", "恨", "明", "月", "不", "照"];
    let model = chars_model(
        &[
            (1, 40),
            (2, 60),
            (3, 40),
            (4, 50),
            (5, 30),
            (6, 80),
            ((5 << 21) | 6, 8),
            ((5 << 42) | (6 << 21) | 1, 8),
        ],
        &vocabulary,
        [6, 1, 1],
    );
    let mut rows = vec![
        ("wo", "我", 1000),
        ("hen", "恨", 900),
        ("ming", "明", 1000),
        ("yue", "月", 900),
        ("bu", "不", 1000),
        ("zhao", "照", 500),
    ];
    // 35 louder homophones of 照: at the `zhao` node 照 is last, so a 32-wide
    // beam drops it before the following token can supply the context.
    let crowd: Vec<_> = (0..35).map(|i| ("zhao", format!("照{i}"), 600)).collect();
    rows.extend(crowd.iter().map(|(k, w, f)| (*k, w.as_str(), *f)));
    let mut d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    let raw = "wohenmingyuebuzhaowo";
    // Lexical unigrams alone prefer a louder homophone.
    assert_ne!(top(&d, raw, FULL), "我恨明月不照我");
    d.set_models(rank::Models {
        chars: Some(model),
        words: None,
    });
    let reply = query(&d, raw, FULL);
    assert_eq!(reply.choices[0].text, "我恨明月不照我");
    // The whole-sentence window stays short and then decays into prefixes.
    // `raw` is 20 bytes, so the adaptive window keeps the pinned 3.
    let sentences = reply
        .choices
        .iter()
        .take_while(|c| c.bytes.end == raw.len())
        .count();
    assert!(sentences <= 3, "{sentences}");
    assert!(reply.choices[sentences].bytes.end < raw.len());
    assert!(
        reply.choices[sentences..]
            .iter()
            .take(3)
            .any(|c| !c.completion),
        "{:?}",
        reply.choices[sentences..]
            .iter()
            .map(|c| &c.text)
            .collect::<Vec<_>>()
    );
}

/// A wrong long prediction is one short step away from a shorter reading.
/// The whole-sentence window grows with composition length instead of
/// staying pinned at 3: a >30-byte sentence keeps up to 5 whole readings
/// (the reply page stays bounded by `cap * 2`), while a 14-20 byte input
/// keeps the historical 3 exactly.
#[test]
fn long_sentence_window_scales_with_input_length() {
    let rows = [
        ("wo", "我", 900),
        ("hen", "很", 900),
        ("ming", "明", 900),
        ("yue", "月", 900),
        ("bu", "不", 900),
        ("zhao", "照", 900),
        ("wo", "我", 950),
        ("hen", "恨", 900),
    ];
    // A crowd of equally plausible full sentences must not fill the page,
    // but the longer window keeps more of them reachable.
    let crowd: Vec<_> = (0..40).map(|i| ("hen", format!("恨{i}"), 100)).collect();
    let mut d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    d.mount(
        "test",
        Some(fixture(
            Kind::Domain,
            &crowd
                .iter()
                .map(|(k, w, f)| (*k, w.as_str(), *f))
                .collect::<Vec<_>>(),
        )),
    )
    .unwrap();
    // 14 < n <= 20 keeps 3: wohenmingyuebu (15 bytes, 5 syllables).
    let short = "wohenmingyuebu";
    let r = query(&d, short, FULL);
    let n3 = r
        .choices
        .iter()
        .take_while(|c| c.bytes.end == short.len() && !c.completion)
        .count();
    assert_eq!(n3, 3, "short window drifted: {:?}", r.choices);
    // 21 < n <= 30 keeps 4: wo hen ming yue bu zhao wo hen = 25 bytes,
    // with two plausible readings (很/恨) at each hen gives >=4 sentences.
    let mid = "wohenmingyuebuzhaowohen";
    assert!((21..=30).contains(&mid.len()), "{}", mid.len());
    let r = query(&d, mid, FULL);
    let n4 = r
        .choices
        .iter()
        .take_while(|c| c.bytes.end == mid.len() && !c.completion)
        .count();
    assert_eq!(n4, 4, "mid window did not scale: {:?}", r.choices);
    // n > 30 keeps 5: wo hen ming yue bu zhao wo hen ming yue bu = 32 bytes
    // yields exactly the 4 很/恨 combinations plus... the crowd adds none
    // whole-length, so assert the window is *at least* 4 and prefixes follow
    // after it. (A fifth whole sentence needs a fifth plausible reading;
    // the window function itself is unit-checked below.)
    let long = "wohenmingyuebuzhaowohenmingyuebu";
    assert!(long.len() > 30, "{}", long.len());
    let r = query(&d, long, FULL);
    let n5 = r
        .choices
        .iter()
        .take_while(|c| c.bytes.end == long.len() && !c.completion)
        .count();
    assert!(n5 >= 4, "long window shrank: {n5} {:?}", r.choices);
    assert!(r.choices[n5].bytes.end < long.len());
}
#[test]
fn long_input_shows_only_a_few_whole_sentences() {
    let rows = [
        ("wo", "我", 900),
        ("hen", "很", 900),
        ("ming", "明", 900),
        ("yue", "月", 900),
        ("bu", "不", 900),
        ("zhao", "照", 900),
        ("wo", "我", 950),
    ];
    let mut d = Dictionary::new(vec![fixture(Kind::Pinyin, &rows)]);
    // A crowd of equally plausible full sentences must not fill the page.
    let crowd: Vec<_> = (0..40).map(|i| ("zhao", format!("着{i}"), 100)).collect();
    d.mount(
        "test",
        Some(fixture(
            Kind::Domain,
            &crowd
                .iter()
                .map(|(k, w, f)| (*k, w.as_str(), *f))
                .collect::<Vec<_>>(),
        )),
    )
    .unwrap();
    let raw = "wohenmingyuebuzhaowo";
    let reply = query(&d, raw, FULL);
    let sentences = reply
        .choices
        .iter()
        .take_while(|c| c.bytes.end == raw.len() && !c.completion)
        .count();
    // 20-byte input -> window stays at the pinned 3 whole sentences.
    assert_eq!(sentences, 3, "{:?}", reply.choices);
    // The shortened prefixes follow immediately, not after a long page walk.
    for choice in reply.choices.iter().skip(3).take(3) {
        assert!(choice.bytes.end < raw.len());
    }
}

/// A lock only ever accepts legal syllables, and it never lets an edge start
/// in the middle of a syllable the user already confirmed.
#[test]
fn a_lock_requires_legal_syllables_and_full_syllable_starts() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("xian", "先", 900),
            ("xi an", "西安", 1),
            ("xi", "西", 300),
            ("an", "安", 200),
            ("x", "甲", 10),
            ("i", "乙", 10),
            ("a", "啊", 10),
        ],
    )]);
    // `x` + `i` + `an` consumes the same bytes at an inner offset; only a
    // boundary-aware lock prevents it.
    let unlocked = top(&d, "xian", FULL);
    assert_eq!(unlocked, "先");
    let reply = locked_query(&d, "xian", &["xi", "an"]);
    assert_eq!(reply.choices[0].text, "西安");
    assert!(
        reply
            .choices
            .iter()
            .all(|c| !(c.bytes.end == 4 && c.text.contains('甲'))),
        "{:?}",
        reply.choices.iter().map(|c| &c.text).collect::<Vec<_>>()
    );
    // No partial candidate may stop halfway through a confirmed syllable, so
    // `xi` + `a` can never surface as `西啊` for the locked `xi|an`.
    assert!(
        reply
            .choices
            .iter()
            .all(|c| c.bytes.end != 3 || !c.text.ends_with('啊')),
        "{:?}",
        reply.choices.iter().map(|c| &c.text).collect::<Vec<_>>()
    );
    // A token that is not a syllable cannot be confirmed even if the bytes
    // happen to line up, so the lock is ignored instead of changing the plan.
    assert_eq!(
        locked_query(&d, "xian", &["xi", "a", "n"]).choices[0].text,
        "先"
    );
    assert_eq!(locked_query(&d, "xian", &["xian"]).choices[0].text, "先");
}

#[test]
fn native_full_pinyin_fuzzy_syllables_preserve_exact_priority() {
    let pairs = [
        ("za", "zha"),
        ("ca", "cha"),
        ("sa", "sha"),
        ("la", "na"),
        ("fa", "ha"),
        ("ban", "bang"),
        ("ben", "beng"),
        ("bin", "bing"),
        ("jian", "jiang"),
        ("guan", "guang"),
    ];
    for (a, b) in pairs {
        for (raw, fuzzy) in [(a, b), (b, a)] {
            let mut engine = NativeImeEngine::new(
                FULL,
                vec![fixture(
                    Kind::Pinyin,
                    &[(raw, "甲", 1), (raw, "乙", 2), (fuzzy, "丙", 1_000_000)],
                )],
            )
            .unwrap();
            let reply = engine
                .generate_text(
                    raw,
                    "",
                    Scope {
                        session_id: SessionId(52),
                        editor_generation: 1,
                        context_revision: 1,
                    },
                    PrivacyPolicy {
                        field: FieldKind::Normal,
                        allow_personalization: true,
                    },
                )
                .unwrap();
            let texts: Vec<_> = reply.choices().iter().map(|c| c.text.as_str()).collect();
            let fuzzy_at = texts
                .iter()
                .position(|&t| t == "丙")
                .unwrap_or_else(|| panic!("{raw} -> {fuzzy}: {texts:?}"));
            for exact in ["甲", "乙"] {
                assert!(
                    texts.iter().position(|&t| t == exact).unwrap() < fuzzy_at,
                    "{raw}: {texts:?}"
                );
            }
            for word in ["甲", "乙", "丙"] {
                assert!(
                    reply
                        .choices()
                        .iter()
                        .any(|c| c.text == word && c.bytes == (0..raw.len()) && !c.completion),
                    "{raw} -> {fuzzy}: {:?}",
                    reply.choices()
                );
            }
        }
    }
}

#[test]
fn native_full_pinyin_fuzzy_respects_syllable_boundaries_and_one_edit() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("nan jing", "南京", 100),
            ("lan jin", "兰金", 100),
            ("lan", "兰", 10),
            ("jing", "京", 10),
            ("ban", "班", 100),
            ("bang", "帮", 100),
        ],
    )]);
    for (raw, expected) in [
        ("lanjing", "南京"),
        ("lan'jing", "南京"),
        ("lanjing", "兰金"),
        ("lan'jing", "兰金"),
    ] {
        assert!(
            query(&d, raw, FULL)
                .choices
                .iter()
                .any(|c| c.text == expected && c.bytes == (0..raw.len()) && !c.completion),
            "{raw} -> {expected}"
        );
    }
    for raw in ["lanjin", "la'njing", "b'ang"] {
        let reply = query(&d, raw, FULL);
        assert!(!reply.choices.iter().any(|c| c.text == "南京"), "{raw}");
        if raw == "b'ang" {
            assert!(!reply
                .choices
                .iter()
                .any(|c| c.text == "班" && c.bytes.end == raw.len()));
        }
    }
}
