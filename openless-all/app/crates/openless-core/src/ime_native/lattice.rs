use super::{
    phonetic::{self, Edge},
    *,
};
use std::{cmp::Reverse, collections::HashSet};
const BEAM: usize = 64;
// A long composition keeps more candidates alive: the mid-sentence window must
// not lose a rare but syntactically correct reading like 照 once the left
// context has settled.
const LONG_BEAM: usize = 64;
const LONG_INPUT: usize = 14;
// Long input shows a few whole-sentence predictions, then short words and
// single characters so a wrong sentence does not force a long page walk.
// The default window scales from three to five with composition length.
// Near-tied exact Han readings can use all five slots. The final page is
// still bounded by `MAX_CHOICES`.
// Final candidate page budget, independent of the internal beam width: the
// decoder may search wide for accuracy but never publishes low-score filler
// pages. Whole-sentence/long rows stay few, three-character words bounded,
// two-character words plentiful, and single characters only fill the tail.
pub(super) const MAX_CHOICES: usize = 20;

// Preserve the existing order while reserving a few selectable leading words
// and characters outside the complete-reading budget on long compositions.
fn needs_short_choices(pool: &[Choice], n: usize) -> bool {
    n >= LONG_INPUT
        || (n >= 4
            && pool.iter().any(|c| {
                c.bytes.end == n && is_pure_han_choice(&c.text) && c.text.chars().count() >= 5
            }))
}

pub(super) fn keep_short_choices(choices: &mut Vec<Choice>, pool: &[Choice], n: usize) {
    if !needs_short_choices(pool, n) {
        choices.truncate(MAX_CHOICES);
        return;
    }
    let mut words = 0;
    let mut singles = 0;
    let protected: Vec<_> = pool
        .iter()
        .filter(|c| {
            if c.source == Kind::Literal && c.bytes == (0..n) {
                return true;
            }
            if (c.completion && c.text.chars().count() != 1)
                || c.bytes.start != 0
                || c.bytes.end > n / 2
                || !is_pure_han_choice(&c.text)
            {
                return false;
            }
            match c.text.chars().count() {
                1 if singles < 2 => {
                    singles += 1;
                    true
                }
                2 if words < 3 => {
                    words += 1;
                    true
                }
                _ => false,
            }
        })
        .cloned()
        .collect();
    let same = |a: &Choice, b: &Choice| a.text == b.text && a.bytes == b.bytes;
    for c in &protected {
        if !choices.iter().any(|old| same(old, c)) {
            choices.push(c.clone());
        }
    }
    while choices.len() > MAX_CHOICES {
        let at = choices
            .iter()
            .rposition(|c| !protected.iter().any(|p| same(p, c)))
            .unwrap_or(choices.len() - 1);
        choices.remove(at);
    }
}
fn is_pure_han_choice(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}
fn limit_choices(
    choices: &mut Vec<Choice>,
    full_pinyin_end: Option<usize>,
    abbreviated_end: Option<usize>,
) {
    // Quotas are by semantic display class, not merely text length. This keeps
    // short words and English entities visible when long sentence candidates
    // are abundant.
    let mut counts = [0usize; 14];
    choices.retain(|c| {
        let class = if c.source == Kind::English || c.text.chars().any(|x| x.is_ascii_alphabetic())
        {
            4
        } else if c.source == Kind::Literal || c.text.chars().any(|x| x.is_ascii_digit()) {
            5
        } else if c.completion {
            0
        } else if is_pure_han_choice(&c.text) {
            match c.text.chars().count() {
                0..=1 => 3,
                2 => 2,
                3..=4 => 1,
                _ => 0,
            }
        } else {
            6
        };
        // Keep the adaptive whole-sentence window (3/4/5) reachable while the
        // other classes stay bounded; long sentences still use only the top slots.
        // A four-row cap can hide the fifth homophone of an entire phrase
        // even when the rest of the page only contains partial spellings.
        let phrase_slots = if Some(c.bytes.end) == abbreviated_end {
            12
        } else if Some(c.bytes.end) == full_pinyin_end {
            6
        } else {
            4
        };
        let quota = [
            if Some(c.bytes.end) == abbreviated_end {
                12
            } else {
                5
            },
            phrase_slots,
            10,
            6,
            4,
            3,
            2,
        ][class];
        let bucket = class
            + if Some(c.bytes.end) == abbreviated_end {
                7
            } else {
                0
            };
        if counts[bucket] >= quota {
            return false;
        }
        counts[bucket] += 1;
        true
    });
    choices.truncate(MAX_CHOICES);
}
// Tier is the primary quality key everywhere: exact spellings, intentional
// initials, then guessed corrections. Completion only orders rows within a tier.
fn rank_span(
    mut rows: Vec<(u8, Choice)>,
    at: usize,
    n: usize,
    nine: bool,
    prefer_ambiguous_english: bool,
) -> Vec<Choice> {
    let rank = |(tier, c): &(u8, Choice)| (*tier, c.completion, Reverse(c.score));
    // A final initial (e.g. the j in woxianzaizhij) can also produce the
    // same text as a prefix prediction. Preserve its complete reading when
    // deduplicating, without promoting guessed corrections over clean input.
    let duplicate_rank =
        |row: &(u8, Choice)| (row.0 > phonetic::INITIAL || row.1.completion, rank(row));
    rows.sort_by(|a, b| {
        a.1.text
            .cmp(&b.1.text)
            .then_with(|| duplicate_rank(a).cmp(&duplicate_rank(b)))
    });
    rows.dedup_by(|a, b| a.1.text == b.1.text);
    rows.sort_by_key(rank);
    let whole_english = |tier: u8, c: &Choice| {
        prefer_ambiguous_english
            && tier == phonetic::EXACT
            && at == n
            && c.bytes.start == 0
            && c.bytes.end == n
            && c.source == Kind::English
            && !c.completion
            && !c.text.is_empty()
            && c.text.bytes().all(|b| b.is_ascii_alphabetic())
    };
    if at == n && n >= LONG_INPUT {
        let mut sentences = 0;
        let mut kept_english = false;
        // Don't discard a near-tied exact homophone merely because the
        // composition is just below a window threshold. Keep at most five
        // full readings, plus one exact English word for an ambiguous spelling.
        let floor = rows.first().and_then(|(tier, c)| {
            (!nine && *tier == phonetic::EXACT && !c.completion && is_pure_han_choice(&c.text))
                .then_some(c.score.saturating_sub(200))
        });
        rows.retain(|(tier, c)| {
            c.completion || {
                if !kept_english && whole_english(*tier, c) {
                    kept_english = true;
                    return true;
                }
                sentences += 1;
                sentences <= long_sentences(n)
                    || (sentences <= 5
                        && *tier == phonetic::EXACT
                        && floor.is_some_and(|min| c.score >= min)
                        && is_pure_han_choice(&c.text))
            }
        });
    }
    if nine && n <= 8 {
        // A single syllable can predict a word, but a completed word
        // must not be displaced by its longer dictionary completions.
        rows.sort_by_key(|(tier, c)| {
            (
                *tier,
                c.completion && !c.text.is_empty() && n > 3,
                Reverse(c.text.chars().count()),
            )
        });
    }
    if let Some(english_at) = rows.iter().position(|(tier, c)| whole_english(*tier, c)) {
        let after_han = rows
            .iter()
            .position(|(tier, c)| *tier == phonetic::EXACT && is_pure_han_choice(&c.text))
            .map_or(0, |han_at| han_at + 1);
        if english_at != after_han {
            let english = rows.remove(english_at);
            let target = if english_at < after_han {
                after_han.saturating_sub(1)
            } else {
                after_han
            };
            rows.insert(target.min(rows.len()), english);
        }
    }
    rows.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod span_tests {
    use super::super::{
        lexicon::Dictionary,
        tests::{fixture, query, FULL},
    };
    use super::*;
    fn row(end: usize, text: &str, tier: u8, score: i64) -> (u8, Choice) {
        (
            tier,
            Choice {
                id: CandidateId(0),
                text: text.into(),
                bytes: 0..end,
                source: Kind::Pinyin,
                score,
                completion: false,
            },
        )
    }

    #[test]
    fn exact_tier_precedes_initial_and_correction_even_with_lower_score() {
        let rows = vec![
            row(8, "纠错", phonetic::CORRECTED, 900),
            row(8, "简拼", phonetic::INITIAL, 800),
            row(8, "全拼", phonetic::EXACT, 1),
        ];
        let out = rank_span(rows, 8, 8, false, false);
        assert_eq!(
            out.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["全拼", "简拼", "纠错"]
        );
    }

    #[test]
    fn exact_whole_english_is_kept_behind_the_best_full_pinyin_reading() {
        let english = |end, score| {
            (
                phonetic::EXACT,
                Choice {
                    id: CandidateId(0),
                    text: "can".into(),
                    bytes: 0..end,
                    source: Kind::English,
                    score,
                    completion: false,
                },
            )
        };
        let short = rank_span(
            vec![
                row(3, "参", phonetic::EXACT, 900),
                row(3, "餐", phonetic::EXACT, 800),
                english(3, 100),
            ],
            3,
            3,
            false,
            true,
        );
        assert_eq!(
            short
                .iter()
                .take(2)
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["参", "can"]
        );

        let mut long_rows: Vec<_> = ["甲", "乙", "丙", "丁", "戊"]
            .into_iter()
            .enumerate()
            .map(|(i, text)| row(14, text, phonetic::EXACT, 900 - i as i64 * 100))
            .collect();
        long_rows.push(english(14, 1));
        let long = rank_span(long_rows, 14, 14, false, true);
        assert_eq!(long.get(1).map(|c| c.text.as_str()), Some("can"));
    }

    #[test]
    fn full_phrase_homophones_get_two_extra_slots_but_prefixes_stay_bounded() {
        for (end, expected) in [(9, 6), (8, 4)] {
            let mut choices = vec![row(end, "同音词", 0, 1).1; 12];
            limit_choices(&mut choices, Some(9), None);
            assert_eq!(choices.len(), expected);
        }
    }

    #[test]
    fn abbreviated_page_keeps_more_complete_readings_and_bounded_prefixes() {
        let mut rows: Vec<_> = (0..20).map(|_| row(5, "完整简拼", 1, 0).1).collect();
        rows.extend((0..10).map(|_| row(3, "前缀词", 0, 0).1));
        limit_choices(&mut rows, Some(5), Some(5));
        assert_eq!(rows.iter().filter(|c| c.bytes.end == 5).count(), 12);
        assert_eq!(rows.iter().filter(|c| c.bytes.end == 3).count(), 4);
        assert!(rows.len() <= MAX_CHOICES);
        let mut exact: Vec<_> = (0..20).map(|_| row(5, "完整全拼", 0, 0).1).collect();
        limit_choices(&mut exact, Some(5), None);
        assert_eq!(exact.len(), 6);
    }

    #[test]
    fn sentence_quota_counts_unique_best_readings() {
        let rows = vec![
            row(14, "甲", 1, 100),
            row(14, "甲", 0, 1),
            row(14, "甲", 0, 4),
            row(14, "乙", 1, 90),
            row(14, "丙", 0, 3),
            row(14, "丁", 0, 2),
        ];
        let out = rank_span(rows, 14, 14, false, false);
        assert_eq!(out.iter().map(|c| c.score).collect::<Vec<_>>(), [4, 3, 2]);
    }

    #[test]
    fn close_exact_readings_can_fill_five_slots_but_not_guesses() {
        let rows: Vec<_> = ["甲", "乙", "丙", "丁", "戊", "己"]
            .into_iter()
            .map(|text| row(15, text, phonetic::EXACT, 100))
            .collect();
        assert_eq!(rank_span(rows.clone(), 15, 15, false, false).len(), 5);
        assert_eq!(rank_span(rows.clone(), 15, 15, true, false).len(), 3);
        let mut weak = rows;
        weak[3].1.score = -200;
        weak[4].0 = phonetic::INITIAL;
        weak[5].0 = phonetic::CORRECTED;
        assert_eq!(rank_span(weak, 15, 15, false, false).len(), 3);
    }

    #[test]
    fn explicit_separator_is_consumed_once_even_after_multiple_words() {
        let d = Dictionary::new(vec![fixture(Kind::Pinyin, &[
            ("wo", "我", 10000), ("zhu", "住", 10000), ("xi", "西", 10000),
        ])]);
        for raw in ["wo'zhu'", "wo'zhu'xi"] {
            let result = query(&d, raw, FULL);
            let ends: Vec<_> = result.choices.iter().filter(|c| c.text == "我住")
                .map(|c| c.bytes.end).collect();
            assert_eq!(ends, [7], "{raw}");
        }
    }

    #[test]
    fn implicit_split_yields_to_unsplit_but_apostrophe_is_respected() {
        let d = Dictionary::new(vec![fixture(
            Kind::Pinyin,
            &[
                ("lian", "连", 10000),
                ("li an", "立案", 100000),
                ("le", "了", 10000),
            ],
        )]);
        let plain = query(&d, "lianle", FULL);
        assert_eq!(plain.choices[0].text, "连了");
        assert!(plain.choices.iter().any(|c| c.text == "立案了"));
        assert_eq!(query(&d, "li'anle", FULL).choices[0].text, "立案了");
        assert_eq!(query(&d, "lian", FULL).choices[0].text, "立案");
    }

    #[test]
    fn daily_full_pinyin_top1_top5_and_no_single_character_splitting() {
        let d = Dictionary::new(vec![fixture(
            Kind::Pinyin,
            &[
                ("ni hao", "你好", 900_000),
                ("ni", "你", 10),
                ("hao", "好", 10),
                ("wo de", "我的", 800_000),
                ("wo", "我", 10),
                ("de", "的", 10),
                ("xi an", "西安", 700_000),
                ("xian", "先", 600_000),
                ("xian", "县", 20),
                ("chang an", "长安", 700_000),
                ("chang an", "常安", 10),
                ("fang an", "方案", 700_000),
                ("fan gan", "反感", 400_000),
                ("yin hang", "银行", 700_000),
                ("xing", "行", 500_000),
                ("chong qing", "重庆", 700_000),
                ("zhong yao", "重要", 700_000),
                ("yin yue", "音乐", 700_000),
                ("kuai le", "快乐", 700_000),
                ("xie xie", "谢谢", 700_000),
                ("zai jian", "再见", 700_000),
                ("jin tian", "今天", 700_000),
                ("tian qi", "天气", 700_000),
                ("zhen hao", "真好", 700_000),
                ("jin tian tian qi", "今天天气", 800_000),
                ("jin tian tian qi zhen hao", "今天天气真好", 900_000),
                ("ming tian", "明天", 700_000),
                ("jian", "见", 500_000),
                ("bei jing", "北京", 700_000),
                ("da xue", "大学", 700_000),
                ("bei jing da xue", "北京大学", 800_000),
            ],
        )]);
        let cases = [
            ("nihao", "你好"),
            ("wode", "我的"),
            ("xian", "先"),
            ("xi'an", "西安"),
            ("changan", "长安"),
            ("fangan", "方案"),
            ("fangan", "方案"),
            ("yinhang", "银行"),
            ("xing", "行"),
            ("chongqing", "重庆"),
            ("zhongyao", "重要"),
            ("yinyue", "音乐"),
            ("kuaile", "快乐"),
            ("xiexie", "谢谢"),
            ("zaijian", "再见"),
            ("jintian", "今天"),
            ("jintiantianqizhenhao", "今天天气真好"),
            ("mingtianjian", "明天见"),
            ("beijingdaxue", "北京大学"),
            ("nh", "你好"),
            ("wd", "我的"),
            ("bj", "北京"),
            ("64426", "你好"),
            ("9633", "我的"),
        ];
        let mut top1 = 0;
        let mut top5 = 0;
        for (raw, expected) in cases {
            let mode = if raw.as_bytes()[0].is_ascii_digit() {
                Mode::Nine
            } else {
                FULL
            };
            let choices = query(&d, raw, mode).choices;
            let hit = choices
                .iter()
                .position(|c| c.bytes.end == raw.len() && c.text == expected);
            top1 += usize::from(hit == Some(0));
            top5 += usize::from(hit.is_some_and(|i| i < 5));
            if ["jintiantianqizhenhao", "beijingdaxue", "nihao"].contains(&raw) {
                assert!(
                    choices
                        .iter()
                        .take(5)
                        .any(|c| c.bytes.end == raw.len() && c.text == expected),
                    "{raw}: {:?}",
                    choices
                        .iter()
                        .map(|c| (&c.text, c.bytes.end))
                        .collect::<Vec<_>>()
                );
            }
        }
        assert_eq!((top1, top5), (cases.len(), cases.len()));
    }

    #[test]
    fn first_syllable_bonus_does_not_reward_extra_word_splits() {
        // The phrase narrowly beats the two singletons on their lexical priors.
        // Both begin with zhong, so a boundary preference must not reverse it.
        let d = Dictionary::new(vec![fixture(
            Kind::Pinyin,
            &[
                ("zhong guo", "中国", 2_300),
                ("zhong", "种", 1_000_000),
                ("guo", "过", 1_000_000),
            ],
        )]);
        assert_eq!(query(&d, "zhongguo", FULL).choices[0].text, "中国");
    }

    #[test]
    fn long_full_pinyin_keeps_predicted_tail_behind_exact_word() {
        let d = Dictionary::new(vec![fixture(
            Kind::Pinyin,
            &[
                ("jing ying quan", "经营权", 1),
                ("jing ying", "经营", 100_000_000),
                ("quan guo ren da", "全国人大", 100_000_000),
            ],
        )]);
        let choices = query(&d, "jingyingquan", FULL).choices;
        assert_eq!(choices[0].text, "经营权");
        assert!(!choices[0].completion);
        let predicted = choices.iter().find(|c| c.text == "经营全国人大").unwrap();
        assert!(predicted.completion);
        assert!(predicted.score > choices[0].score);
    }

    #[test]
    fn long_nine_keeps_tier_then_score() {
        let rows = vec![
            row(9, "甲乙丙", 1, 99),
            row(9, "甲乙", 0, 1),
            row(9, "甲", 0, 2),
        ];
        let out = rank_span(rows, 9, 9, true, false);
        assert_eq!(out.iter().map(|c| c.score).collect::<Vec<_>>(), [2, 1, 99]);
    }
}

const LONG_SENTENCES: usize = 3;
fn long_sentences(n: usize) -> usize {
    if n > 30 {
        5
    } else if n > 20 {
        4
    } else {
        LONG_SENTENCES
    }
}
const MAX_BEAM: usize = LONG_BEAM;
// 5.2 natural-log units behind the best path within the same channel.
const RELATIVE_BEAM: i64 = 520;
const RELATIVE_LONG: i64 = 200;

fn beam_width(n: usize) -> usize {
    if n >= LONG_INPUT {
        LONG_BEAM
    } else {
        BEAM
    }
}
fn relative_beam(n: usize) -> i64 {
    RELATIVE_BEAM + if n >= LONG_INPUT { RELATIVE_LONG } else { 0 }
}

fn channel(languages: u8, edited: bool, completion: bool, first_end: usize) -> usize {
    if languages == 2 && !edited && !completion && (1..=6).contains(&first_end) {
        return 15 + first_end;
    }
    languages as usize | (usize::from(edited) << 2) | (usize::from(completion) << 3)
}

// Only lexical edges are reusable. L1 must run again after a context change.
#[derive(Default)]
pub(super) struct Cache {
    stamp: Option<Stamp>,
    raw: String,
    previous: String,
    edges: Vec<Vec<Edge>>,
    read: Vec<usize>,
    pub reused: usize,
}
impl Cache {
    fn update(&mut self, req: &Request<'_>, lex: &impl Lexicon) {
        let s = req.stamp;
        let compatible = self.stamp.is_some_and(|old| {
            old.scope.session_id == s.scope.session_id
                && old.scope.editor_generation == s.scope.editor_generation
                && old.generation == s.generation
                && old.mode == s.mode
                && old.policy == s.policy
                // Initials expansion depends on whether context exists, so a
                // context change must not reuse a narrower edge set.
                && self.previous == req.previous
        });
        let common = self
            .raw
            .bytes()
            .zip(req.raw.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let reuse =
            compatible && req.touches.is_empty() && !matches!(s.mode,Mode::Keys(k) if k.is_wubi());
        let identical =
            self.raw == req.raw && self.previous == req.previous && self.stamp == Some(s);
        self.reused = 0;
        self.edges.resize_with(req.raw.len(), Vec::new);
        self.read.resize(req.raw.len(), usize::MAX);
        for at in 0..req.raw.len() {
            if reuse && (identical || self.read[at] <= common) {
                self.reused += 1;
                continue;
            }
            (self.edges[at], self.read[at]) = if req.raw.is_char_boundary(at) {
                phonetic::scan(req, lex, at)
            } else {
                (vec![], usize::MAX)
            };
        }
        self.raw = req.raw.into();
        self.previous = req.previous.into();
        self.stamp = req.touches.is_empty().then_some(s);
    }
}

#[derive(Clone, Default)]
struct Path<'a> {
    text: String,
    last: Option<(&'a str, Kind)>,
    history: [&'a str; 2],
    words: [&'a str; 2],
    score: i64,
    first_end: usize,
    edited: bool,
    languages: u8,
    completion: bool,
    tier: u8,
    spatial: bool,
    split_tail: bool,
    state: usize,
}

/// The byte boundaries implied by a user-confirmed syllable prefix.
/// `boundaries` holds the *internal* syllable ends only: an edge may start on
/// one of them, but no edge may span across one. `starts` are the only legal
/// edge starts inside the locked region, so no edge can begin in the middle of
/// a syllable the user already confirmed.
struct Lock {
    end: usize,
    boundaries: Vec<usize>,
    starts: Vec<usize>,
}

// A stale lock that no longer matches the live composition is dropped instead
// of failing the decode: an earlier choice cannot be enforced on new input.
fn locked(mode: Mode, raw: &str, prefix: &[String]) -> Option<Lock> {
    // The same explicit bound the segment planner documents for lock counts.
    if prefix.is_empty() || prefix.len() > 128 {
        return None;
    }
    let full = mode == Mode::Keys(Scheme::Full);
    let bytes = raw.as_bytes();
    let mut at = 0;
    let mut boundaries = Vec::with_capacity(prefix.len());
    let mut starts = vec![0];
    for (i, syllable) in prefix.iter().enumerate() {
        let len = syllable.len();
        if len == 0
            || at + len > bytes.len()
            || !bytes[at..at + len].eq_ignore_ascii_case(syllable.as_bytes())
            || (full && !crate::ime_pro::syllables().contains(&syllable.as_str()))
        {
            return None;
        }
        at += len;
        if i + 1 == prefix.len() {
            break;
        }
        boundaries.push(at);
        starts.push(at);
        // One explicit apostrophe is the separator for this boundary.
        if bytes.get(at) == Some(&b'\'') {
            at += 1;
            starts.push(at);
        }
    }
    Some(Lock {
        end: at,
        boundaries,
        starts,
    })
}
// A separator consumes its byte without emitting a candidate character.
// Apostrophes are explicit pinyin boundaries; in nine-key mode 0/1 digits
// are non-letter separators and must never surface as literal digits.
fn silent_boundary(mode: Mode, raw: &[u8], at: usize) -> bool {
    match raw[at] {
        b'\'' => at > 0 && raw[at - 1] != b'\'',
        b'0' | b'1' if mode == Mode::Nine => true,
        _ => false,
    }
}
fn prune(paths: &mut Vec<Path>, cap: usize) {
    paths.sort_by(|a, b| {
        (a.tier, a.completion, Reverse(a.score), &a.text, a.edited).cmp(&(
            b.tier,
            b.completion,
            Reverse(b.score),
            &b.text,
            b.edited,
        ))
    });
    paths.dedup_by(|a, b| {
        a.text == b.text
            && a.last == b.last
            && a.words == b.words
            && a.edited == b.edited
            && a.completion == b.completion
    });
    let mut classes = 0u128;
    let mut kept = Vec::new();
    let mut rest = Vec::new();
    for p in paths.drain(..) {
        let mask = 1u128
            << (22 * usize::from(p.tier)
                + channel(p.languages, p.edited, p.completion, p.first_end));
        if classes & mask == 0 {
            classes |= mask;
            kept.push(p)
        } else {
            rest.push(p)
        }
    }
    // The lexical prior spans about 2000 units, so a correct but rarer reading
    // can sit far below a frequent homophone. Keep one survivor per distinct
    // last-two-token context so the syntax layer still gets to see it; the cap
    // keeps the widened beam bounded.
    let mut contexts = HashSet::new();
    let mut diverse = Vec::new();
    let mut fill = Vec::new();
    for p in rest {
        let key = (p.history, p.words);
        if diverse.len() < cap && contexts.insert(key) {
            diverse.push(p);
        } else if fill.len() < cap {
            fill.push(p);
        }
    }
    kept.extend(diverse);
    kept.extend(fill);
    // Tier is a hard boundary: a high-scoring abbreviation or correction
    // cannot establish a pruning floor for a cleaner spelling path.
    kept.sort_by_key(|p| (p.tier, p.completion, Reverse(p.score)));
    kept.truncate(cap);
    paths.extend(kept);
}

// Restore part of the 400-point ambiguity cost only after pruning. Keep
// existing ties intact and never create a new tie with the leader.
fn promote_split_tail(paths: &mut [Path<'_>]) {
    let Some(top) = paths.first().map(|p| p.score) else { return };
    for path in paths.iter_mut().filter(|p| p.split_tail && p.score < top) {
        path.score = path.score.saturating_add(250).min(top.saturating_sub(1));
    }
}

#[test]
fn split_tail_preserves_tied_leaders() {
    let row = |score, split_tail| Path { score, split_tail, ..Default::default() };
    let mut paths = [row(-10, false), row(-10, true), row(-20, true), row(-30, false), row(-500, true)];
    promote_split_tail(&mut paths);
    assert_eq!(paths.map(|p| p.score), [-10, -10, -11, -30, -250]);
    promote_split_tail(&mut []);
}

pub(super) fn search(
    req: &Request<'_>,
    lex: &impl Lexicon,
    cache: &mut Cache,
    read_only: bool,
) -> Vec<Choice> {
    cache.update(req, lex);
    let n = req.raw.len();
    // Hard prefix locks are applied at the lattice boundary: candidates must
    // consume exactly the confirmed syllables without skipping an inner one.
    let lock = locked(req.stamp.mode, req.raw, req.locked_prefix);
    let cap = beam_width(n);
    let relative = relative_beam(n);
    // If lexical coverage fails, allow ASCII gaps at a high per-byte cost.
    // Keep fallback edges decode-local: a later edit can close the gap.
    let mut reachable = vec![u8::MAX; n + 1];
    reachable[0] = 0;
    for (i, edges) in cache.edges.iter().enumerate() {
        if reachable[i] > 1 {
            continue;
        }
        if silent_boundary(req.stamp.mode, req.raw.as_bytes(), i) {
            reachable[i + 1] = reachable[i + 1].min(reachable[i]);
        }
        for edge in edges {
            reachable[edge.end] =
                reachable[edge.end].min(reachable[i] + u8::from(edge.touch.is_some()));
        }
    }
    let fallback: Vec<_> = if reachable[n] > 1 && req.stamp.mode == Mode::Keys(Scheme::Full) {
        req.raw
            .bytes()
            .enumerate()
            .map(|(i, b)| {
                // A gap letter is only a fallback where no clean non-English
                // edge starts. Emitting one inside a covered syllable lets a
                // split inside that syllable (e.g. `ha` + `o`) rejoin the
                // sentence as meaningless residual English whenever some
                // other part of the input forced this fallback on.
                (b.is_ascii_alphabetic()
                    && !cache.edges.get(i).is_some_and(|edges| {
                        edges.iter().any(|e| {
                            e.touch.is_none() && !e.completion && e.source != Kind::English
                        })
                    }))
                    .then(|| Edge {
                        first_end: 0,
                        initials: 0,
                        end: i + 1,
                        word: char::from(b).into(),
                        source: Kind::English,
                        frequency: 1,
                        touch: None,
                        completion: false,
                        tier: phonetic::CORRECTED,
                        spatial: false,
                    })
            })
            .collect()
    } else {
        vec![]
    };
    let mut graph = vec![vec![]; n + 1];
    // Transactional callers rerank by score. Do not change their input or
    // override explicit boundaries, context or language-model evidence.
    let allow_tail = read_only
        && req.stamp.mode == Mode::Keys(Scheme::Full)
        && req.stamp.policy.field == FieldKind::Normal
        && req.touches.is_empty()
        && req.locked_prefix.is_empty()
        && req.raw.bytes().all(|b| b.is_ascii_lowercase())
        && lex.models().chars.is_none()
        && lex.models().words.is_none();
    // Score incoming edges together so a good multi-syllable word sets
    // the floor before the many low-frequency single-character splits.
    let mut incoming = vec![vec![]; n + 1];
    let lexical_prior = lex.models().lexical_prior_scored();
    for (at, edges) in cache.edges.iter().enumerate() {
        // An implicit vowel boundary inside one valid syllable (ji'an vs
        // jian) can turn a single character into a high-frequency phrase.
        // Only discount that reading when a complete unsplit edge competes;
        // explicit apostrophes and unambiguous phrases keep their prior.
        let mut unsplit = [false; 7];
        if req.stamp.mode == Mode::Keys(Scheme::Full) {
            for e in edges {
                if e.first_end == e.end
                    && e.source == Kind::Pinyin
                    && e.tier == phonetic::EXACT
                    && !e.completion
                {
                    if let Some(slot) = unsplit.get_mut(e.end - at) {
                        *slot = true;
                    }
                }
            }
        }
        for e in edges
            .iter()
            .chain(fallback.get(at).and_then(Option::as_ref))
        {
            let split = (at > 0 || e.end < n)
                && e.first_end > at
                && e.first_end < e.end
                && e.source == Kind::Pinyin
                && unsplit.get(e.end - at) == Some(&true)
                && matches!(req.raw.as_bytes()[e.first_end], b'a' | b'e' | b'o');
            let (mut prior, unigram) = lexical_prior(e);
            // The release character pack has unit weights. Recover a bounded
            // reading prior before the beam drops common internal syllables.
            if lex.models().chars.is_none()
                && req.stamp.mode == Mode::Keys(Scheme::Full)
                && e.frequency == 1
                && e.source == Kind::Pinyin
                && e.first_end == e.end
                && !e.completion
                && e.end - at <= 6
                && e.word.chars().count() == 1
            {
                let code = &req.raw[at..e.end];
                let ch = e.word.chars().next().unwrap();
                let freq = lex
                    .packs()
                    .map(|p| p.han_count(code, ch))
                    .max()
                    .unwrap_or(0);
                prior += (f64::from(freq).ln_1p() * 50.0).min(970.0) as i64;
            }
            incoming[e.end].push((at, e, prior - 400 * i64::from(split), unigram, split));
        }
    }
    graph[0].push(Path {
        history: rank::history(req),
        words: match (lex.models().words.as_ref(), rank::prefix(req)) {
            (Some(model), before) if before != "<s>" => model.word_history(before),
            (_, before) => ["", before],
        },
        ..Default::default()
    });
    for (end, edges) in incoming.iter_mut().enumerate().skip(1) {
        let (prefixes, rest) = graph.split_at_mut(end);
        let target = &mut rest[0];
        if end > 0 && silent_boundary(req.stamp.mode, req.raw.as_bytes(), end - 1) {
            target.extend(prefixes[end - 1].iter().filter(|p| !p.completion).cloned());
        }
        // A path may not stop halfway through a syllable the user confirmed:
        // only a confirmed boundary (or an apostrophe after it) can end a
        // partial candidate inside the locked region.
        if let Some(lock) = &lock {
            if end < lock.end && !lock.starts.contains(&end) {
                target.clear();
                continue;
            }
        }
        let mut beam_tail = None;
        let mut best = [[i64::MIN; 22]; phonetic::FUZZY as usize + 1];
        edges.retain(|(at, edge, _, _, _)| {
            if prefixes[*at].is_empty() {
                return false;
            }
            let Some(lock) = &lock else { return true };
            if *at >= lock.end {
                return true;
            }
            // Inside the confirmed prefix only exact spellings are allowed:
            // the user already chose these syllables, so a repair there would
            // be a different segmentation than the one they locked. The edge
            // must also begin on a confirmed boundary, never inside a syllable.
            edge.tier == phonetic::EXACT
                && edge.end <= lock.end
                && lock.starts.contains(at)
                && !lock.boundaries.iter().any(|&b| *at < b && b < edge.end)
        });
        edges.sort_unstable_by_key(|&(at, e, prior, _, _)| {
            (
                e.tier.max(prefixes[at][0].tier),
                e.completion,
                Reverse(prefixes[at][0].score + prior),
            )
        });
        let mut memo = [(0, [""; 2]); MAX_BEAM];
        for &(at, edge, prior, unigram, split) in edges.iter() {
            let mut valid = 0u64;
            // End-of-sentence evidence only applies to a complete composition,
            // not a single dictionary lookup or a partial tail.
            let eos = if end == n && at > 0 && !edge.completion {
                lex.models().end(&edge.word)
            } else {
                0
            };
            let upper = lex.models().upper(&edge.word);
            for path in &prefixes[at] {
                let last = path.last;
                if path.completion {
                    continue;
                }
                if path.edited && edge.touch.is_some() {
                    continue;
                }
                // A first-syllable boundary is evidence once per composition,
                // not once per token. Include it in the model's upper bound.
                let boundary_bonus = if at == 0 {
                    edge.first_end.saturating_sub(2) as i64 * 10
                } else {
                    0
                };
                let base = path.score + prior + eos + rank::l1(req, last, edge) + boundary_bonus;
                let edited = path.edited || edge.touch.is_some();
                let languages = path.languages | if edge.source == Kind::English { 1 } else { 2 };
                let first_end = if at == 0 {
                    edge.first_end
                } else if edge.initials > 0 {
                    0
                } else {
                    path.first_end
                };
                let class = channel(languages, edited, edge.completion, first_end);
                let tier = path.tier.max(edge.tier);
                let winner = &mut best[usize::from(tier)][class];
                // Consuming every typed byte does not mean the user typed the
                // predicted suffix. Keep that distinction even on long inputs.
                let completion = edge.completion;
                // A relative beam on intermediate states limits very unlikely
                // segmentations while retaining a winner per channel. The last
                // beam has no relative cutoff so rare direct hits stay pageable.
                let cutoff = if end < n {
                    winner.saturating_sub(relative)
                } else {
                    i64::MIN
                };
                // Match prune's primary key. Once a full beam survives dedup,
                // strictly worse paths cannot enter it. Keep ties for diversity.
                let outside_beam =
                    |score| beam_tail.is_some_and(|tail| (tier, completion, Reverse(score)) > tail);
                if base + upper < cutoff || (end == n && outside_beam(base + upper)) {
                    continue;
                }
                // Different surfaces with identical LM histories have the same
                // edge delta. Personal and switch costs remain path-specific.
                let bit = 1u64 << path.state;
                if valid & bit == 0 {
                    memo[path.state] =
                        lex.models().advance_edge_scored(path.words, path.history, edge, unigram);
                    valid |= bit;
                }
                let (delta, history) = memo[path.state];
                let score = base + delta;
                if score < cutoff {
                    continue;
                }
                *winner = (*winner).max(score);
                if outside_beam(score) {
                    continue;
                }
                let mut text = String::with_capacity(path.text.len() + edge.word.len());
                text.push_str(&path.text);
                text.push_str(&edge.word);
                target.push(Path {
                    state: 0,
                    history,
                    words: [path.words[1], &edge.word],
                    text,
                    last: Some((&edge.word, edge.source)),
                    score,
                    first_end,
                    edited,
                    languages,
                    completion,
                    tier,
                    split_tail: allow_tail && split && end == n
                        && tier == phonetic::EXACT && !completion
                        && edge.word.chars().count() == 2 && is_pure_han_choice(&edge.word)
                        && path.text.chars().count() >= 3 && is_pure_han_choice(&path.text),
                    spatial: path.spatial || edge.spatial,
                });
                if target.len() >= cap + 12 || (target.len() == cap && beam_tail.is_none()) {
                    prune(target, cap);
                    beam_tail = target
                        .get(cap - 1)
                        .map(|p| (p.tier, p.completion, Reverse(p.score)));
                }
            }
        }
        if end < n {
            target.retain(|p| {
                p.score
                    >= best[usize::from(p.tier)]
                        [channel(p.languages, p.edited, p.completion, p.first_end)]
                    .saturating_sub(relative)
            });
        }
        prune(target, cap);
        if allow_tail && end == n {
            promote_split_tail(target);
        }
        target.sort_unstable_by_key(|p| {
            (p.tier, p.completion, Reverse(p.first_end), Reverse(p.score))
        });
        if end < n {
            for i in 0..target.len() {
                let p = &target[i];
                target[i].state = target[..i]
                    .iter()
                    .position(|q| q.last == p.last && q.history == p.history && q.words == p.words)
                    .unwrap_or(i);
            }
        }
    }
    // Reserve the third slot for the best alternative exact syllable boundary.
    let mut exact = graph[n].iter().filter(|p| {
        p.tier == phonetic::EXACT && p.first_end > 0 && p.languages == 2 && !p.completion
    });
    let alternate = exact
        .next()
        .and_then(|top| exact.find(|p| p.first_end != top.first_end && p.text != top.text))
        .map(|p| p.text.clone());
    // A legal spelling the lexicon covers end-to-end is never repaired: a
    // correction may only surface when the exact channel cannot consume the
    // whole input. This keeps a loud corrected word off `xian` while still
    // allowing `sui` -> 水 when no exact reading exists at all.
    let covered = graph[n]
        .iter()
        .any(|p| !p.completion && p.tier == phonetic::EXACT);
    let abbreviated = !covered
        && req.stamp.mode == Mode::Keys(Scheme::Full)
        && graph[n]
            .iter()
            .any(|p| p.tier == phonetic::INITIAL && !p.completion)
        && req.raw.bytes().all(|b| b.is_ascii_lowercase())
        && !phonetic::legally_segmented(req.raw.as_bytes());
    let mut choices = Vec::new();
    let limit = cap * 2;
    let mut reserved = None;
    for (at, beam) in graph.into_iter().enumerate().rev() {
        let eligible = reserved.is_none()
            && at > n / 2 && at < n && at <= 6
            && req.stamp.mode == Mode::Keys(Scheme::Full)
            && req.locked_prefix.is_empty() && req.touches.is_empty()
            && req.raw.bytes().all(|b| b.is_ascii_lowercase());
        let mut first = None;
        let mut rows = Vec::new();
        // The silent transition copies exact paths to the next beam. Prefer
        // that span so selecting a prefix cannot leave a leading apostrophe.
        // Keep the shorter path if its longer counterpart did not survive.
        let before_separator = req.stamp.mode == Mode::Keys(Scheme::Full)
            && req.raw.as_bytes().get(at) == Some(&b'\'')
            && silent_boundary(req.stamp.mode, req.raw.as_bytes(), at);
        for path in beam {
            if before_separator && !path.completion && choices.iter().any(|c: &Choice| {
                c.bytes.end == at + 1 && c.text == path.text && !c.completion
                    && path.last.is_some_and(|(_, source)| source == c.source)
            }) {
                continue;
            }
            if eligible && first.is_none() && path.first_end == at
                && path.tier == phonetic::EXACT && !path.completion
                && matches!(path.last, Some((_, Kind::Pinyin)))
                && is_pure_han_choice(&path.text) && path.text.chars().count() == 1
            {
                first = path.text.chars().next();
            }
            if at == n
                && covered
                && path.tier == phonetic::CORRECTED
                && !path.spatial
                && !path.completion
            {
                continue;
            }
            if let Some((_, source)) = path.last {
                rows.push((
                    path.tier,
                    Choice {
                        id: CandidateId(0),
                        text: path.text,
                        bytes: 0..at,
                        source,
                        score: path.score,
                        completion: path.completion,
                    },
                ));
            }
        }
        // Beams already arrive in descending consumed-span order.
        let span_start = choices.len();
        choices.extend(rank_span(
            rows,
            at,
            n,
            req.stamp.mode == Mode::Nine,
            req.stamp.mode == Mode::Keys(Scheme::Full)
                && crate::ime_joint::english::ambiguous(req.raw),
        ));
        // Continue through the short spans even after the main pool fills.
        // The graph has already been decoded, so this adds no search probes.
        if choices.len() > limit && at > n / 2 {
            // Hold one exact first syllable outside successive cuts until
            // all longer spans are processed. Final quotas still apply.
            if let Some(ch) = first.filter(|_| phonetic::legally_segmented(&req.raw.as_bytes()[at..])) {
                reserved = choices[span_start.max(limit)..].iter().find(|c| {
                    c.source == Kind::Pinyin && !c.completion && c.text.chars().eq([ch])
                }).cloned();
            }
            choices.truncate(limit);
        }
    }
    if let Some(single) = reserved {
        choices.insert(limit, single);
    }
    if let Some(i) = alternate
        .and_then(|text| {
            choices
                .iter()
                .position(|c| c.bytes.end == n && c.text == text)
        })
        .filter(|&i| i > 2)
    {
        choices[2..=i].rotate_right(1);
    }
    let short_pool =
        if req.stamp.mode == Mode::Keys(Scheme::Full) && needs_short_choices(&choices, n) {
            let mut pool = choices.clone();
            pool.push(Choice {
                id: CandidateId(0),
                text: req.raw.into(),
                bytes: 0..n,
                source: Kind::Literal,
                score: i64::MIN / 2,
                completion: false,
            });
            pool
        } else {
            Vec::new()
        };
    limit_choices(
        &mut choices,
        (req.stamp.mode == Mode::Keys(Scheme::Full)).then_some(n),
        abbreviated.then_some(n),
    );
    if !short_pool.is_empty() {
        keep_short_choices(&mut choices, &short_pool, n);
    }
    for (i, c) in choices.iter_mut().enumerate() {
        c.id = CandidateId(i as u64 + 1);
    }
    choices
}
