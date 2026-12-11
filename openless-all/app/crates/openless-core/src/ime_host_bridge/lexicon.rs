//! Build-generated, attributed assets, owned by each actor. No runtime downloads.
use super::*;
use std::{path::Path, sync::OnceLock};
struct Term {
    key: String,
    text: String,
    frequency: u64,
}
type InitialIndex = Vec<(Vec<String>, String, u64)>;
#[derive(Default)]
pub(super) struct Lexicon {
    zh: Vec<Term>,
    en: Vec<Term>,
    emoji: std::collections::BTreeMap<String, Vec<String>>,
    initials: OnceLock<InitialIndex>,
    t9: OnceLock<crate::ime_fourteen::T9Vocabulary>,
    words: OnceLock<std::collections::BTreeSet<String>>,
    // Retain actual installed mappings for the actor lifetime. Registry pressure can evict its
    // own refs but never invalidates a live actor's dictionary views.
    owners: Vec<std::sync::Arc<crate::ime_resources::ResourceOwner>>,
}
impl Lexicon {
    pub(super) fn t9_vocabulary(&self) -> &crate::ime_fourteen::T9Vocabulary {
        self.t9.get_or_init(|| {
            crate::ime_fourteen::T9Vocabulary::new(
                self.zh
                    .iter()
                    .map(|term| (term.key.as_str(), term.frequency)),
            )
        })
    }
    fn parse(source: &str, en: bool) -> std::io::Result<Vec<Term>> {
        let invalid =
            || std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid IME lexicon");
        source
            .lines()
            .map(|line| {
                let fields: Vec<_> = line.split('\t').collect();
                if fields.len() != if en { 2 } else { 3 } {
                    return Err(invalid());
                }
                let key = fields[0];
                let text = if en { key } else { fields[1] };
                let frequency = fields[fields.len() - 1]
                    .parse::<u64>()
                    .map_err(|_| invalid())?;
                if !(2..=32).contains(&key.len())
                    || !key.bytes().all(|b| b.is_ascii_lowercase())
                    || frequency == 0
                    || (!en
                        && (!(2..=12).contains(&text.chars().count())
                            || !text.chars().all(|c| ('\u{3400}'..='\u{9fff}').contains(&c))))
                {
                    return Err(invalid());
                }
                Ok(Term {
                    key: key.to_owned(),
                    text: text.to_owned(),
                    frequency,
                })
            })
            .collect()
    }
    pub(super) fn load(dir: &Path) -> std::io::Result<Self> {
        fn read(
            path: &Path,
            owners: &mut Vec<std::sync::Arc<crate::ime_resources::ResourceOwner>>,
        ) -> std::io::Result<String> {
            let owner = crate::ime_resources::installed_lexicon(path)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            let source = std::str::from_utf8(owner.bytes(0, owner.len()).unwrap())
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?
                .to_owned();
            owners.push(owner);
            Ok(source)
        }
        let mut owners = Vec::new();
        let mut data = Self {
            zh: Self::parse(&read(&dir.join("zh.tsv"), &mut owners)?, false)?,
            en: Self::parse(&read(&dir.join("en.tsv"), &mut owners)?, true)?,
            ..Self::default()
        };
        // Reuse the upstream OpenCC tables, not a vendored reduced emoji dictionary.
        // Optional on old installations; malformed/oversized optional assets fail closed.
        for name in ["emoji_word.txt", "emoji_category.txt"] {
            if let Ok(source) = read(&dir.join(name), &mut owners) {
                data.add_emoji(&source);
            }
        }
        data.owners = owners;
        Ok(data)
    }
    fn add_emoji(&mut self, source: &str) {
        for line in source.lines().take(20_000) {
            let Some((key, values)) = line.split_once('\t') else {
                continue;
            };
            if key.is_empty() || key.chars().count() > 32 {
                continue;
            }
            for key in [key.to_owned(), crate::ime_fourteen::script(key, false)] {
                let entry = self.emoji.entry(key).or_default();
                for value in values.split_whitespace().skip(1).take(8) {
                    // OpenCC's first value is the unchanged keyword. Never inject it as
                    // an emoji; keep each ZWJ/variation-selector sequence intact.
                    if value.len() <= 128
                        && value.chars().any(|c| c as u32 >= 0x2000)
                        && !entry.iter().any(|v| v == value)
                        && entry.len() < 8
                    {
                        entry.push(value.to_owned());
                    }
                }
            }
        }
    }
    pub(super) fn emoji(&self, key: &str) -> Vec<String> {
        self.emoji.get(key).cloned().unwrap_or_default()
    }
    pub(super) fn without_assets() -> Self {
        #[cfg(test)]
        {
            Self::fixture()
        }
        #[cfg(not(test))]
        Self::default()
    }
    #[cfg(test)]
    fn fixture() -> Self {
        // Deliberately tiny synthetic test vocabulary, NOT a production fallback dictionary.
        Self { zh: Self::parse("nihao\t你好\t100\nzhongguo\t中国\t90\njisuanji\t计算机\t80\nshurufa\t输入法\t70\ngongzuo\t工作\t60\n", false).unwrap(),
            en: Self::parse("hello\t100\ncomputer\t90\nkeyboard\t80\ntomorrow\t70\nmeeting\t60\n", true).unwrap(), ..Self::default() }
    }
    // Match dictionary-backed syllables, not a Cartesian product of all possible finals.
    // A bounded segmentation is cached once; matching preserves a full-query first lane.
    pub(super) fn initial_queries(&self, input: &str) -> Vec<String> {
        if input.len() < 2 || input.len() > 32 || !input.bytes().all(|b| b.is_ascii_lowercase()) {
            return vec![];
        }
        fn split_key<'a>(
            key: &'a str,
            count: usize,
            parts: &mut Vec<&'a str>,
            out: &mut Vec<Vec<&'a str>>,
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
                static SYLLABLES: OnceLock<std::collections::BTreeSet<&'static str>> =
                    OnceLock::new();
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
        fn matches(parts: &[String], input: &str, abbreviated: bool, budget: &mut usize) -> bool {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            let Some((s, rest)) = parts.split_first() else {
                return input.is_empty() && abbreviated;
            };
            if let Some(tail) = input.strip_prefix(s.as_str()) {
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
        let index = self.initials.get_or_init(|| {
            let mut rows = vec![];
            for t in &self.zh {
                let count = t.text.chars().count();
                if !(2..=8).contains(&count) {
                    continue;
                }
                let mut variants = vec![];
                split_key(&t.key, count, &mut vec![], &mut variants, &mut 128);
                for parts in variants {
                    rows.push((
                        parts.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                        t.key.clone(),
                        t.frequency,
                    ));
                }
            }
            rows.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)));
            rows
        });
        let mut result = vec![];
        for (parts, key, _) in index {
            if key.starts_with(&input[..1])
                && matches(parts, input, false, &mut 128)
                && !result.iter().any(|s| s == key)
            {
                result.push(key.clone());
                if result.len() == 7 {
                    break;
                }
            }
        }
        result
    }
    pub(super) fn glide(&self, points: &[spatial::Point], en: bool) -> Vec<spatial::WordPrior> {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return Vec::new();
        };
        let mut unique = BTreeMap::<&str, u64>::new();
        for term in if en { &self.en } else { &self.zh } {
            let count = unique.entry(&term.key).or_default();
            *count = count.saturating_add(term.frequency);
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
    pub(super) fn word_suffix(&self, before: &str) -> usize {
        let words = self
            .words
            .get_or_init(|| self.zh.iter().map(|term| term.text.clone()).collect());
        let mut longest = 0;
        // Generator bounds every Chinese term to 12 scalars; no full-dictionary scan per unit.
        for (index, (offset, _)) in before.char_indices().rev().take(12).enumerate() {
            if words.contains(&before[offset..]) {
                longest = index + 1;
            }
        }
        longest
    }
    pub(super) fn predictions(&self, before: &str) -> Vec<prediction::NextWord> {
        let mut rows = Vec::new();
        // No fabricated English bigrams: when no Rime prediction is available, expose a
        // frequency-ranked unigram backoff only at an explicit word boundary.
        if before.ends_with(' ') && before.is_ascii() && !before.trim().is_empty() {
            for term in self.en.iter().take(32) {
                rows.push(prediction::NextWord {
                    left: before.to_owned(),
                    next: term.text.to_owned(),
                    weight: (term.frequency.ilog2() + 1) as u16,
                });
            }
        }
        // Real Rime phrase frequencies provide conservative phrase continuations, not invented
        // bigram counts. The existing decoder remains the authority for pinyin -> Chinese.
        for term in &self.zh {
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
}
fn center(c: u8) -> spatial::Point {
    spatial::center(c).expect("resource is validated by loader")
}
#[cfg(test)]
mod tests {
    use super::*;
    fn initial_queries(input: &str) -> Vec<String> {
        Lexicon::fixture().initial_queries(input)
    }
    fn glide(points: &[spatial::Point], en: bool) -> Vec<spatial::WordPrior> {
        Lexicon::fixture().glide(points, en)
    }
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
    fn opencc_emoji_tables_keep_sequences_and_simplified_keywords() {
        let mut data = Lexicon::default();
        data.add_emoji("恐龍\t恐龍 🦕 🦖\n家庭\t家庭 👨‍👩‍👧‍👦\nmalformed\n");
        assert_eq!(data.emoji("恐龙"), ["🦕", "🦖"]);
        assert_eq!(data.emoji("恐龍"), ["🦕", "🦖"]);
        assert_eq!(data.emoji("家庭"), ["👨‍👩‍👧‍👦"]);
        assert!(data.emoji("unknown").is_empty());
        data.add_emoji("恐龍\t恐龍 🦕 🦖\n");
        assert_eq!(data.emoji("恐龙").len(), 2);
    }
    #[test]
    fn local_assets_are_owned_and_malformed_data_is_rejected() {
        let dir = std::env::temp_dir().join(format!("ime-assets-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir(&dir).unwrap();
        crate::fs_ops::write(dir.join("zh.tsv"), "ceshi\t测试\t42\n").unwrap();
        crate::fs_ops::write(dir.join("en.tsv"), "test\t42\n").unwrap();
        let data = Lexicon::load(&dir).unwrap();
        assert_eq!(data.zh[0].text, "测试");
        assert_eq!(data.en[0].key, "test");
        crate::fs_ops::write(dir.join("en.tsv"), "BAD\t0\n").unwrap();
        assert!(Lexicon::load(&dir).is_err());
        crate::fs_ops::remove_dir_all(dir).unwrap();
        assert_eq!(data.en[0].frequency, 42); // No borrowed source, runtime I/O or global mutation.
    }
    #[test]
    fn generated_external_assets_when_requested() {
        let Some(dir) = std::env::var_os("OPENLESS_IME_TEST_ASSET_DIR") else {
            return;
        };
        let data = Lexicon::load(Path::new(&dir)).unwrap();
        assert_eq!((data.zh.len(), data.en.len()), (24000, 16000));
        if Path::new(&dir).join("emoji_word.txt").is_file() {
            assert!(data.emoji.len() > 3000);
            assert!(!data.emoji("恐龙").is_empty());
        }
        assert_eq!(data.glide(&[center(b'c'), center(b'r')], true).len(), 1024);
        assert!(data.initial_queries("zg").iter().any(|s| s == "zhongguo"));
        assert!(!data.predictions("计算").is_empty());
        let config = serde_json::json!({"dataset":"1", "replica":"2", "asset_dir":Path::new(&dir)});
        let actors = crate::ime_actor_registry::NativeImeActors::new(1).unwrap();
        let response: serde_json::Value =
            serde_json::from_str(&actors.create(&config.to_string())).unwrap();
        assert_eq!(response["ok"], true);
        assert!(actors
            .destroy(response["handle"].as_str().unwrap())
            .contains("true"));
        let live = crate::ime_live_host::LiveActors::new();
        let response: serde_json::Value =
            serde_json::from_str(&live.call("create", "", &config.to_string())).unwrap();
        assert_eq!(response["ok"], true);
        assert!(live
            .call("destroy", response["handle"].as_str().unwrap(), "")
            .contains("true"));
    }
    #[test]
    fn small_fixture_is_frequency_weighted_and_assets_are_validated() {
        let data = Lexicon::fixture();
        assert_eq!((data.zh.len(), data.en.len()), (5, 5));
        let words = data.glide(&[center(b'c'), center(b'r')], true);
        assert_eq!(words.len(), 5);
        assert!(words.iter().any(|t| t.word == "computer"));
        assert_ne!(words[0].probability, words[4].probability);
        assert!(!data.predictions("计算").is_empty());
        assert!(data.predictions("").is_empty());
        for source in [
            "bad",
            "A\t1",
            "a\t0",
            "hello\t0",
            "hello\tNaN",
            "hello\t1\textra",
        ] {
            assert!(Lexicon::parse(source, true).is_err());
        }
        assert!(Lexicon::load(Path::new("/nonexistent/ime-assets")).is_err());
        assert!(Lexicon::default().glide(&[center(b'a')], true).is_empty());
    }
}
