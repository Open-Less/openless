//! Build-generated, attributed assets, shared by immutable content generation. No runtime downloads.
use super::*;
use std::{path::Path, sync::OnceLock};
struct Term {
    key: String,
    text: String,
    frequency: u64,
}
#[derive(Default)]
struct InitialIndex {
    syllables: BTreeMap<String, InitialIndex>,
    words: Vec<usize>,
}
type EndpointIndex = BTreeMap<(u8, u8), Vec<(String, u64)>>;
#[derive(Default)]
pub(super) struct Lexicon {
    zh: Vec<Term>,
    singles: BTreeMap<String, Vec<String>>,
    en: Vec<Term>,
    emoji: std::collections::BTreeMap<String, Vec<String>>,
    initials: OnceLock<InitialIndex>,
    endpoints: OnceLock<[EndpointIndex; 2]>,
    prefixes: OnceLock<BTreeMap<String, Vec<(usize, usize)>>>,
    t9: OnceLock<crate::ime_fourteen::T9Vocabulary>,
    words: OnceLock<std::collections::BTreeSet<String>>,
    english: OnceLock<std::collections::BTreeSet<String>>,
    composition: OnceLock<BTreeMap<String, Vec<usize>>>,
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
                let min_key = if !en && text.chars().count() == 1 {
                    1
                } else {
                    2
                };
                if !(min_key..=32).contains(&key.len())
                    || !key.bytes().all(|b| b.is_ascii_lowercase())
                    || frequency == 0
                    || (!en
                        && (!(1..=12).contains(&text.chars().count())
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
    pub(super) fn load(dir: &Path) -> std::io::Result<std::sync::Arc<Self>> {
        let read = |name: &str| {
            crate::ime_resources::installed_lexicon(&dir.join(name))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        };
        let manifest = match crate::fs_ops::metadata(dir.join("lexicon-v1.json")) {
            Ok(m) if m.len() <= 2048 => {
                let file = read("lexicon-v1.json")?;
                Some(serde_json::from_slice::<BTreeMap<String, String>>(
                    file.bytes(0, file.len()).unwrap(),
                )?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => return Err(std::io::Error::other("invalid IME manifest")),
        };
        let mut owners = vec![read("zh.tsv")?, read("en.tsv")?];
        for name in ["emoji_word.txt", "emoji_category.txt"] {
            if let Some(files) = &manifest {
                if files.contains_key(name) {
                    owners.push(read(name)?);
                }
            } else if let Ok(owner) = read(name) {
                owners.push(owner);
            }
        }
        if let Some(files) = manifest {
            if files.len() != owners.len()
                || owners
                    .iter()
                    .any(|o| files.get(&o.key().locale) != Some(&o.key().content_hash))
            {
                return Err(std::io::Error::other("incomplete IME asset generation"));
            }
        }
        let keys = owners.iter().map(|o| o.key().clone()).collect();
        crate::ime_resources::parsed_generation(keys, || {
            let source = |i: usize| {
                std::str::from_utf8(owners[i].bytes(0, owners[i].len()).unwrap())
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
            };
            let mut singles = BTreeMap::<String, Vec<String>>::new();
            let mut zh = Self::parse(source(0)?, false)?;
            // Generator orders rows by frequency. Keep a small per-syllable fallback;
            // single characters must not change the phrase/glide/prediction vocabularies.
            zh.retain(|term| {
                if term.text.chars().count() != 1 {
                    return true;
                }
                let rows = singles.entry(term.key.clone()).or_default();
                if rows.len() < 8 && !rows.contains(&term.text) {
                    rows.push(term.text.clone());
                }
                false
            });
            let mut data = Self {
                zh,
                singles,
                en: Self::parse(source(1)?, true)?,
                ..Self::default()
            };
            for i in 2..owners.len() {
                if let Ok(s) = source(i) {
                    data.add_emoji(s);
                }
            }
            data.owners = owners;
            // This closure runs once on the resource loader, not on the first actor key.
            let _ = data.initial_queries("zz");
            let _ = data.glide(&[center(b'a')], false);
            let _ = data.rank_hits("");
            let _ = data.composition_index();
            let _ = data.predictions("");
            Ok(data)
        })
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
        Self { zh: Self::parse("nihao\t你好\t100\nzhongguo\t中国\t90\njisuanji\t计算机\t80\nshurufa\t输入法\t70\ngongzuo\t工作\t60\nhongshaopaigu\t红烧排骨\t50\n", false).unwrap(),
            singles: BTreeMap::from([("ni".into(), vec!["你".into(), "尼".into()]), ("a".into(), vec!["啊".into()])]),
            en: Self::parse("hello\t100\ncomputer\t90\nkeyboard\t80\ntomorrow\t70\nmeeting\t60\n", true).unwrap(), ..Self::default() }
    }

    #[cfg(test)]
    pub(super) fn composition_fixture() -> Self {
        let mut data = Self::fixture();
        data.zh.extend(
            Self::parse(
                concat!(
                    "woxiang\t我想\t100\ndakai\t打开\t100\nyige\t一个\t100\n",
                    "mingtian\t明天\t100\nzaoshang\t早上\t100\nyiqi\t一起\t100\n",
                    "qugongyuan\t去公园\t100\nsanbu\t散步\t100\nranhou\t然后\t100\n",
                    "huijia\t回家\t100\nxiuxi\t休息\t100\n",
                ),
                false,
            )
            .unwrap(),
        );
        data.singles.insert("yong".into(), vec!["用".into()]);
        data.singles.insert("fa".into(), vec!["发".into()]);
        data.en
            .extend(Self::parse("python\t100\nemail\t100\n", true).unwrap());
        data
    }
    fn composition_index(&self) -> &BTreeMap<String, Vec<usize>> {
        self.composition.get_or_init(|| {
            let mut index = BTreeMap::<String, Vec<usize>>::new();
            for (i, term) in self.zh.iter().enumerate() {
                let rows = index.entry(term.key.clone()).or_default();
                rows.push(i);
                rows.sort_unstable_by_key(|&i| (std::cmp::Reverse(self.zh[i].frequency), i));
                rows.truncate(8);
            }
            index
        })
    }

    /// Full-cover paths only. Separate beams keep all-pinyin paths from starving
    /// mixed paths (and keep an initial English token alive until Chinese appears).
    pub(super) fn composed(&self, input: &str) -> Vec<String> {
        const WIDTH: usize = 32;
        if self.zh.is_empty()
            || !(5..=128).contains(&input.len())
            || !input.bytes().all(|b| b.is_ascii_lowercase())
        {
            return Vec::new();
        }
        let zh = self.composition_index();
        let en = self
            .english
            .get_or_init(|| self.en.iter().map(|t| t.key.clone()).collect());
        let long = input.len() >= 16 && !zh.contains_key(input);
        let lm = long.then(crate::ime_compact_lm::snapshot).flatten();
        // Technical terms can be shorter than four letters, absent from the
        // general dictionary, or ambiguous with pinyin (e.g. API).
        let technical = |key| match key {
            "api" => Some("API"),
            "cpu" => Some("CPU"),
            "docker" => Some("Docker"),
            "git" => Some("Git"),
            "github" => Some("GitHub"),
            "gpu" => Some("GPU"),
            "http" => Some("HTTP"),
            "https" => Some("HTTPS"),
            "ieee" => Some("IEEE"),
            "javascript" => Some("JavaScript"),
            "openai" => Some("OpenAI"),
            "python" => Some("Python"),
            "rust" => Some("Rust"),
            "sql" => Some("SQL"),
            "tcp" => Some("TCP"),
            "utf" => Some("UTF"),
            _ => None,
        };
        // Don't inject incidental English substrings into valid pinyin sentences.
        // This uses the syllable inventory, not the size of the local vocabulary.
        if technical(input).is_some() || en.contains(input) {
            return Vec::new();
        }
        static SYLLABLES: OnceLock<std::collections::BTreeSet<&'static str>> = OnceLock::new();
        let syllables =
            SYLLABLES.get_or_init(|| crate::ime_pro::syllables().iter().copied().collect());
        let mut pinyin = [false; 129];
        pinyin[0] = true;
        for end in 1..=input.len() {
            pinyin[end] = (end.saturating_sub(6)..end)
                .any(|start| pinyin[start] && syllables.contains(&input[start..end]));
        }
        let generic_english = !pinyin[input.len()];
        if !long
            && !generic_english
            && !(0..input.len().saturating_sub(2)).any(|i| {
                (i + 3..=input.len().min(i + 10)).any(|end| technical(&input[i..end]).is_some())
            })
        {
            return Vec::new();
        }
        type Path = (i64, String);
        let mut beams: Vec<[Vec<Path>; 4]> =
            (0..=input.len()).map(|_| Default::default()).collect();
        beams[0][0].push((0, String::new()));
        for start in 0..input.len() {
            let source = std::mem::take(&mut beams[start]);
            if source.iter().all(Vec::is_empty) {
                continue;
            }
            for end in start + 1..=input.len().min(start + 32) {
                let key = &input[start..end];
                let mut extend = |kind: usize, text: &str, weight: i64| {
                    for (state, paths) in source.iter().enumerate() {
                        // Allow one contiguous English dictionary word per path.
                        if kind == 2 && state & 2 != 0 {
                            continue;
                        }
                        let dest = &mut beams[end][state | kind];
                        for (score, prefix) in paths {
                            let score = score
                                + weight
                                + lm.as_ref()
                                    .filter(|_| (state | kind) == 1)
                                    .map_or(0, |lm| lm.composition_score(prefix, text));
                            if dest.len() >= WIDTH && score <= dest[WIDTH - 1].0 {
                                continue;
                            }
                            let candidate = format!("{prefix}{text}");
                            if let Some(i) = dest.iter().position(|row| row.1 == candidate) {
                                if dest[i].0 >= score {
                                    continue;
                                }
                                dest.remove(i);
                            }
                            let i = dest.partition_point(|row| row.0 >= score);
                            if i < WIDTH {
                                dest.insert(i, (score, candidate));
                                dest.truncate(WIDTH);
                            }
                        }
                    }
                };
                if let Some(rows) = zh.get(key) {
                    for &i in rows {
                        let term = &self.zh[i];
                        // Log-frequency prior with a per-edge cost: prefer real phrases
                        // over spelling a sentence with isolated high-frequency characters.
                        extend(
                            1,
                            &term.text,
                            i64::from(term.frequency.ilog2().min(24)) - 28,
                        );
                    }
                }
                if let Some(rows) = self.singles.get(key) {
                    for (rank, text) in rows.iter().take(4).enumerate() {
                        extend(1, text, -21 - rank as i64 * 2);
                    }
                }
                if let Some(word) = technical(key) {
                    extend(2, word, -12);
                    // Keep the typed spelling as an alternate, not a raw duplicate.
                    if en.contains(key) || key == "github" {
                        extend(2, key, -15);
                    }
                } else if generic_english
                    && key.len() >= 4
                    && en.contains(key)
                    && !zh.contains_key(key)
                    && !self.singles.contains_key(key)
                {
                    extend(2, key, -16);
                }
            }
        }
        let [_, chinese, _, mixed] = beams.pop().unwrap();
        mixed
            .into_iter()
            .take(8)
            .chain(chinese.into_iter().filter(|_| long))
            .take(20)
            .map(|(_, text)| text)
            .collect()
    }

    pub(super) fn single_fallback(&self, input: &str) -> (usize, &[String]) {
        if input.len() > 32 || !input.bytes().all(|b| b.is_ascii_lowercase()) {
            return (0, &[]);
        }
        (1..=6.min(input.len()))
            .rev()
            .find_map(|end| {
                self.singles
                    .get(&input[..end])
                    .map(|rows| (end, rows.as_slice()))
            })
            .unwrap_or((0, &[]))
    }

    // Match dictionary-backed syllables, not a Cartesian product of all possible finals.
    // A bounded segmentation is cached once; matching preserves a full-query first lane.
    pub(super) fn initial_queries(&self, input: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for term in self.initial_terms(input) {
            if !keys.contains(&term.key) {
                keys.push(term.key.clone());
                if keys.len() == 7 {
                    break;
                }
            }
        }
        keys
    }

    pub(super) fn initial_candidates(&self, input: &str) -> Vec<&str> {
        self.initial_terms(input)
            .into_iter()
            .take(8)
            .map(|term| term.text.as_str())
            .collect()
    }

    fn initial_terms(&self, input: &str) -> Vec<&Term> {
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
        fn lookup(node: &InitialIndex, input: &str, abbreviated: bool, out: &mut Vec<usize>) {
            if input.is_empty() {
                if abbreviated {
                    out.extend(&node.words);
                }
                return;
            }
            for (syllable, child) in &node.syllables {
                if let Some(tail) = input.strip_prefix(syllable.as_str()) {
                    lookup(child, tail, abbreviated, out);
                }
                if !"bpmfdtnlgkhjqxrzcsyw".contains(&syllable[..1]) {
                    continue;
                }
                if let Some(tail) = input.strip_prefix(&syllable[..1]) {
                    lookup(child, tail, true, out);
                }
                if syllable.starts_with("zh")
                    || syllable.starts_with("ch")
                    || syllable.starts_with("sh")
                {
                    if let Some(tail) = input.strip_prefix(&syllable[..2]) {
                        lookup(child, tail, true, out);
                    }
                }
            }
        }
        let index = self.initials.get_or_init(|| {
            let mut root = InitialIndex::default();
            for (index, t) in self.zh.iter().enumerate() {
                let count = t.text.chars().count();
                if !(2..=8).contains(&count) {
                    continue;
                }
                let mut variants = vec![];
                split_key(&t.key, count, &mut vec![], &mut variants, &mut 128);
                for parts in variants {
                    let mut node = &mut root;
                    for part in parts {
                        node = node.syllables.entry(part.to_owned()).or_default();
                    }
                    node.words.push(index);
                }
            }
            root
        });
        let mut matches = Vec::new();
        lookup(index, input, false, &mut matches);
        matches.sort_unstable_by_key(|&i| {
            let term = &self.zh[i];
            (std::cmp::Reverse(term.frequency), &term.key, i)
        });
        matches.dedup();
        matches.into_iter().map(|i| &self.zh[i]).collect()
    }
    pub(super) fn glide(&self, points: &[spatial::Point], en: bool) -> Vec<spatial::WordPrior> {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return Vec::new();
        };
        let indices = self.endpoints.get_or_init(|| {
            [&self.zh, &self.en].map(|terms| {
                let mut unique = BTreeMap::<String, u64>::new();
                for t in terms {
                    let n = unique.entry(t.key.clone()).or_default();
                    *n = n.saturating_add(t.frequency);
                }
                let mut buckets = EndpointIndex::new();
                for (word, n) in unique {
                    buckets
                        .entry((word.as_bytes()[0], *word.as_bytes().last().unwrap()))
                        .or_default()
                        .push((word, n));
                }
                for rows in buckets.values_mut() {
                    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                }
                buckets
            })
        });
        let cost = |(a, b): (u8, u8)| {
            let a = center(a);
            let b = center(b);
            (a.x - first.x).powi(2)
                + (a.y - first.y).powi(2)
                + (b.x - last.x).powi(2)
                + (b.y - last.y).powi(2)
        };
        // K-way merge endpoint buckets; identical ordering to the old full-vocabulary sort,
        // but touch at most 676 heads and 1024 result rows per query.
        use std::cmp::Reverse;
        let index = &indices[usize::from(en)];
        let mut heap = std::collections::BinaryHeap::new();
        for (endpoint, rows) in index {
            let (word, n) = &rows[0];
            heap.push((
                Reverse(cost(*endpoint).to_bits()),
                *n,
                Reverse(word.as_str()),
                *endpoint,
                0usize,
            ));
        }
        let mut ranked = Vec::new();
        while let Some((distance, _, _, endpoint, position)) = heap.pop() {
            let rows = &index[&endpoint];
            ranked.push(&rows[position]);
            if ranked.len() == 1024 {
                break;
            }
            if let Some((word, n)) = rows.get(position + 1) {
                heap.push((distance, *n, Reverse(word.as_str()), endpoint, position + 1));
            }
        }
        let total = ranked.iter().map(|(_, n)| *n as f64).sum::<f64>().max(1.0);
        ranked
            .into_iter()
            .map(|(word, n)| spatial::WordPrior {
                word: word.clone(),
                probability: *n as f64 / total,
            })
            .collect()
    }
    pub(super) fn rank_hits(&self, text: &str) -> (Option<bool>, Option<bool>) {
        let zh = (!self.zh.is_empty()).then(|| {
            self.words
                .get_or_init(|| self.zh.iter().map(|t| t.text.clone()).collect())
                .contains(text)
        });
        let en = (!self.en.is_empty()).then(|| {
            self.english
                .get_or_init(|| {
                    self.en
                        .iter()
                        .map(|t| t.text.to_ascii_lowercase())
                        .collect()
                })
                .contains(&text.to_ascii_lowercase())
        });
        (zh, en)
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
        let prefixes = self.prefixes.get_or_init(|| {
            let mut index = BTreeMap::<String, Vec<(usize, usize)>>::new();
            for (i, term) in self.zh.iter().enumerate() {
                for (offset, _) in term.text.char_indices().skip(1) {
                    index
                        .entry(term.text[..offset].to_owned())
                        .or_default()
                        .push((i, offset));
                }
            }
            index
        });
        // Preserve resource row order across all matching suffix lengths.
        let mut matches = Vec::new();
        for (offset, _) in before.char_indices().rev().take(12) {
            if let Some(found) = prefixes.get(&before[offset..]) {
                matches.extend(found.iter().copied());
            }
        }
        matches.sort_unstable();
        for (i, offset) in matches.into_iter().take(1024 - rows.len()) {
            let term = &self.zh[i];
            rows.push(prediction::NextWord {
                left: term.text[..offset].to_owned(),
                next: term.text[offset..].to_owned(),
                weight: (term.frequency.ilog2() + 1) as u16,
            });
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
    fn rank_hits_use_whole_terms_and_preserve_missing_assets() {
        let l = Lexicon::fixture();
        assert_eq!(l.rank_hits(&l.zh[0].text).0, Some(true));
        assert_eq!(
            l.rank_hits(&l.en[0].text.to_ascii_uppercase()).1,
            Some(true)
        );
        assert_eq!(Lexicon::default().rank_hits("hello"), (None, None));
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
    fn manifest_blocks_mixed_install_even_when_both_inputs_parse() {
        let dir = std::env::temp_dir().join(format!("ime-manifest-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir(&dir).unwrap();
        let mut files = BTreeMap::new();
        for (name, body) in [("zh.tsv", "ceshi\t测试\t42\n"), ("en.tsv", "test\t42\n")] {
            crate::fs_ops::write(dir.join(name), body).unwrap();
            let item = crate::ime_resources::installed_lexicon(&dir.join(name)).unwrap();
            files.insert(name, item.key().content_hash.clone());
        }
        crate::fs_ops::write(
            dir.join("lexicon-v1.json"),
            serde_json::to_vec(&files).unwrap(),
        )
        .unwrap();
        let old = Lexicon::load(&dir).unwrap();
        crate::fs_ops::write(dir.join("en.tsv"), "test\t43\n").unwrap();
        assert!(Lexicon::load(&dir).is_err());
        assert_eq!(old.en[0].frequency, 42);
        crate::fs_ops::remove_dir_all(dir).unwrap();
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
    fn ime_content_generations_share_terms_and_all_indices_across_paths() {
        let root = std::env::temp_dir().join(format!("ime-shared-{}", uuid::Uuid::new_v4()));
        for path in [root.join("one"), root.join("two")] {
            crate::fs_ops::create_dir_all(&path).unwrap();
            crate::fs_ops::write(
                path.join("zh.tsv"),
                "nihao\t你好\t100\nzhongguo\t中国\t90\n",
            )
            .unwrap();
            crate::fs_ops::write(path.join("en.tsv"), "hello\t100\ncomputer\t90\n").unwrap();
        }
        let first = Lexicon::load(&root.join("one")).unwrap();
        assert_eq!(first.initial_queries("nh"), ["nihao"]);
        assert_eq!(first.word_suffix("你好"), 2);
        assert_eq!(first.predictions("你")[0].next, "好");
        let expected = first.glide(&[center(b'n'), center(b'o')], false);
        let second = Lexicon::load(&root.join("two")).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert!(std::ptr::eq(&first.zh[0].key, &second.zh[0].key));
        assert!(std::ptr::eq(
            first.initials.get().unwrap(),
            second.initials.get().unwrap()
        ));
        assert!(std::ptr::eq(
            first.endpoints.get().unwrap(),
            second.endpoints.get().unwrap()
        ));
        assert!(std::ptr::eq(
            first.prefixes.get().unwrap(),
            second.prefixes.get().unwrap()
        ));
        assert!(std::ptr::eq(
            first.words.get().unwrap(),
            second.words.get().unwrap()
        ));
        assert_eq!(
            expected[0].word,
            second.glide(&[center(b'n'), center(b'o')], false)[0].word
        );
        crate::fs_ops::write(root.join("two/en.tsv"), "different\t1\n").unwrap();
        let third = Lexicon::load(&root.join("two")).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first, &third));
        assert_eq!(first.en[0].key, "hello");
        assert_eq!(third.en[0].key, "different");
        crate::fs_ops::remove_dir_all(root).unwrap();
    }
    #[test]
    fn ime_glide_endpoint_merge_matches_exhaustive_order() {
        let data = Lexicon::fixture();
        for points in [
            vec![center(b'n'), center(b'o')],
            vec![center(b'c'), center(b'r')],
        ] {
            for en in [true, false] {
                let terms = if en { &data.en } else { &data.zh };
                let mut expected: Vec<_> = terms.iter().collect();
                let cost = |t: &Term| {
                    let a = center(t.key.as_bytes()[0]);
                    let b = center(*t.key.as_bytes().last().unwrap());
                    (a.x - points[0].x).powi(2)
                        + (a.y - points[0].y).powi(2)
                        + (b.x - points[1].x).powi(2)
                        + (b.y - points[1].y).powi(2)
                };
                expected.sort_by(|a, b| {
                    cost(a)
                        .total_cmp(&cost(b))
                        .then(b.frequency.cmp(&a.frequency))
                        .then(a.key.cmp(&b.key))
                });
                assert_eq!(
                    data.glide(&points, en)
                        .iter()
                        .map(|w| w.word.as_str())
                        .collect::<Vec<_>>(),
                    expected.iter().map(|t| t.key.as_str()).collect::<Vec<_>>()
                );
            }
        }
    }
    #[test]
    fn generated_external_assets_when_requested() {
        let Some(dir) = std::env::var_os("OPENLESS_IME_TEST_ASSET_DIR") else {
            return;
        };
        let data = Lexicon::load(Path::new(&dir)).unwrap();
        assert_eq!((data.zh.len(), data.en.len()), (24001, 16000));
        assert!(data.initial_candidates("hspg").contains(&"红烧排骨"));
        let (end, singles) = data.single_fallback("nixxx");
        assert_eq!(end, 2);
        assert!(singles.iter().any(|text| text == "你"));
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
        assert_eq!((data.zh.len(), data.en.len()), (6, 5));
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
