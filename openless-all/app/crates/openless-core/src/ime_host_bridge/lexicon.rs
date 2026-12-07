//! Versioned, attributed native resources. Parsed once, never sent through JNI/N-API.
use super::*;
use std::sync::OnceLock;
struct Term {
    key: &'static str,
    text: &'static str,
    frequency: u64,
}
fn chinese() -> &'static [Term] {
    static DATA: OnceLock<Vec<Term>> = OnceLock::new();
    DATA.get_or_init(|| {
        include_str!("data/zh.tsv")
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                Term {
                    key: fields.next().unwrap(),
                    text: fields.next().unwrap(),
                    frequency: fields.next().unwrap().parse().unwrap(),
                }
            })
            .collect()
    })
}
fn english() -> &'static [Term] {
    static DATA: OnceLock<Vec<Term>> = OnceLock::new();
    DATA.get_or_init(|| {
        include_str!("data/en.tsv")
            .lines()
            .map(|line| {
                let (word, count) = line.split_once('\t').unwrap();
                Term {
                    key: word,
                    text: word,
                    frequency: count.parse().unwrap(),
                }
            })
            .collect()
    })
}
// Match dictionary-backed syllables, not a Cartesian product of all possible finals.
// A bounded segmentation is cached once; matching preserves a full-query first lane.
pub(super) fn initial_queries(input: &str) -> Vec<String> {
    if input.len() < 2 || input.len() > 32 || !input.bytes().all(|b| b.is_ascii_lowercase()) {
        return vec![];
    }
    static INDEX: OnceLock<Vec<(Vec<&'static str>, &'static str, u64)>> = OnceLock::new();
    fn split_key(
        key: &'static str,
        count: usize,
        parts: &mut Vec<&'static str>,
        out: &mut Vec<Vec<&'static str>>,
        budget: &mut usize,
    ) {
        if *budget == 0 || out.len() >= 4 {
            return;
        }
        *budget -= 1;
        if count == 0 {
            if key.is_empty() {
                out.push(parts.clone());
            }
            return;
        }
        if key.is_empty() || key.len() < count {
            return;
        }
        for n in (1..=6.min(key.len())).rev() {
            let s = &key[..n];
            static SYLLABLES: OnceLock<std::collections::BTreeSet<&'static str>> = OnceLock::new();
            if SYLLABLES
                .get_or_init(|| crate::ime_pro::syllables().iter().copied().collect())
                .contains(s)
            {
                parts.push(s);
                split_key(&key[n..], count - 1, parts, out, budget);
                parts.pop();
            }
        }
    }
    fn matches(parts: &[&str], input: &str, abbreviated: bool, budget: &mut usize) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Some((s, rest)) = parts.split_first() else {
            return input.is_empty() && abbreviated;
        };
        if let Some(tail) = input.strip_prefix(s) {
            if matches(rest, tail, abbreviated, budget) {
                return true;
            }
        }
        let first = &s[..1];
        if !"bpmfdtnlgkhjqxrzcsyw".contains(first) {
            return false;
        }
        if let Some(tail) = input.strip_prefix(first) {
            if matches(rest, tail, true, budget) {
                return true;
            }
        }
        if s.starts_with("zh") || s.starts_with("ch") || s.starts_with("sh") {
            if let Some(tail) = input.strip_prefix(&s[..2]) {
                if matches(rest, tail, true, budget) {
                    return true;
                }
            }
        }
        false
    }
    let index = INDEX.get_or_init(|| {
        let mut rows = vec![];
        for t in chinese() {
            let count = t.text.chars().count();
            if !(2..=8).contains(&count) {
                continue;
            }
            let mut variants = vec![];
            split_key(t.key, count, &mut vec![], &mut variants, &mut 128);
            for parts in variants {
                rows.push((parts, t.key, t.frequency));
            }
        }
        rows.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(b.1)));
        rows
    });
    let mut result = vec![];
    for (parts, key, _) in index {
        if key.starts_with(&input[..1])
            && matches(parts, input, false, &mut 128)
            && !result.iter().any(|s| s == key)
        {
            result.push((*key).to_owned());
            if result.len() == 7 {
                break;
            }
        }
    }
    result
}
fn center(c: u8) -> spatial::Point {
    spatial::center(c).expect("resource is validated by generator")
}
pub(super) fn glide(points: &[spatial::Point], en: bool) -> Vec<spatial::WordPrior> {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Vec::new();
    };
    let mut unique = BTreeMap::<&str, u64>::new();
    for term in if en { english() } else { chinese() } {
        *unique.entry(term.key).or_default() += term.frequency;
    }
    // Endpoint shortlist bounds template work without restricting vocabulary to the most
    // frequent 1024 words. All 40k entries remain reachable through their geometry.
    let mut ranked: Vec<_> = unique.into_iter().collect();
    let cost = |word: &str| {
        let a = center(word.as_bytes()[0]);
        let b = center(*word.as_bytes().last().unwrap());
        (a.x - first.x).powi(2)
            + (a.y - first.y).powi(2)
            + (b.x - last.x).powi(2)
            + (b.y - last.y).powi(2)
    };
    ranked.sort_by(|a, b| {
        cost(a.0)
            .total_cmp(&cost(b.0))
            .then(b.1.cmp(&a.1))
            .then(a.0.cmp(b.0))
    });
    ranked.truncate(1024);
    let total = ranked.iter().map(|(_, n)| *n as f64).sum::<f64>().max(1.0);
    ranked
        .into_iter()
        .map(|(word, n)| spatial::WordPrior {
            word: word.to_owned(),
            probability: n as f64 / total,
        })
        .collect()
}
pub(super) fn word_suffix(before: &str) -> usize {
    static WORDS: OnceLock<std::collections::BTreeSet<&'static str>> = OnceLock::new();
    let words = WORDS.get_or_init(|| chinese().iter().map(|term| term.text).collect());
    let mut longest = 0;
    // Generator bounds every Chinese term to 12 scalars; no full-dictionary scan per unit.
    for (index, (offset, _)) in before.char_indices().rev().take(12).enumerate() {
        if words.contains(&before[offset..]) {
            longest = index + 1;
        }
    }
    longest
}
pub(super) fn predictions(before: &str) -> Vec<prediction::NextWord> {
    let mut rows = Vec::new();
    // No fabricated English bigrams: when no Rime prediction is available, expose a
    // frequency-ranked unigram backoff only at an explicit word boundary.
    if before.ends_with(' ') && before.is_ascii() && !before.trim().is_empty() {
        for term in english().iter().take(32) {
            rows.push(prediction::NextWord {
                left: before.to_owned(),
                next: term.text.to_owned(),
                weight: (term.frequency.ilog2() + 1) as u16,
            });
        }
    }
    // Real Rime phrase frequencies provide conservative phrase continuations, not invented
    // bigram counts. The existing decoder remains the authority for pinyin -> Chinese.
    for term in chinese() {
        for (offset, _) in term.text.char_indices().skip(1) {
            let (left, next) = term.text.split_at(offset);
            if before.ends_with(left) {
                rows.push(prediction::NextWord {
                    left: left.to_owned(),
                    next: next.to_owned(),
                    weight: (term.frequency.ilog2() + 1).min(u16::MAX as u32) as u16,
                });
                if rows.len() == 1024 {
                    return rows;
                }
            }
        }
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initials_are_dictionary_backed_bounded_and_mix_full_syllables() {
        for (input, expected) in [
            ("zg", "zhongguo"),
            ("nh", "nihao"),
            ("zhg", "zhongguo"),
            ("zhongg", "zhongguo"),
            ("nhao", "nihao"),
            ("nih", "nihao"),
        ] {
            let queries = initial_queries(input);
            assert!(queries.len() <= 7);
            assert!(
                queries.iter().any(|q| q == expected),
                "{input}: {queries:?}"
            );
        }
        for input in ["HTTP", "https://x", "a", "", &"z".repeat(33)] {
            assert!(initial_queries(input).is_empty());
        }
    }
    #[test]
    fn frequency_resources_recall_daily_words_and_pinyin_in_native_top_six() {
        let policy = tx::PrivacyPolicy {
            field: tx::FieldKind::Normal,
            allow_personalization: false,
        };
        for (en, words) in [
            (
                true,
                vec!["hello", "computer", "keyboard", "tomorrow", "meeting"],
            ),
            (
                false,
                vec!["nihao", "jisuanji", "zhongguo", "shurufa", "gongzuo"],
            ),
        ] {
            for word in words {
                let points: Vec<_> = word.bytes().map(center).collect();
                let dictionary = glide(&points, en);
                assert!(
                    dictionary.iter().any(|t| t.word == word),
                    "shortlist: {word}"
                );
                let result = spatial::decode_glide(
                    policy,
                    &spatial::TouchCalibration::default(),
                    &points,
                    &dictionary,
                    6,
                )
                .unwrap();
                assert!(
                    result.candidates.iter().any(|c| c.word == word),
                    "top6: {word}"
                );
            }
        }
    }
    #[test]
    fn resources_are_large_frequency_weighted_and_not_demo_pairs() {
        assert_eq!(chinese().len(), 24000);
        assert_eq!(english().len(), 16000);
        assert!(chinese().iter().all(|t| t.frequency > 0));
        let words = glide(&[center(b'c'), center(b'r')], true);
        assert_eq!(words.len(), 1024);
        assert!(words.iter().any(|t| t.word == "computer"));
        assert_ne!(words[0].probability, words[1000].probability);
        assert!(!predictions("计算").is_empty());
        assert!(predictions("").is_empty());
    }
}
