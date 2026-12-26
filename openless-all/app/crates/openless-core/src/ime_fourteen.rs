//! Phase fourteen local-only bounded services. No OS clipboard access or persistence.
use crate::ime_pro::Error;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
pub struct T9Plan {
    pub queries: Vec<String>,
    pub syllables: Vec<String>,
}
fn digits(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'c' => '2',
            b'd'..=b'f' => '3',
            b'g'..=b'i' => '4',
            b'j'..=b'l' => '5',
            b'm'..=b'o' => '6',
            b'p'..=b's' => '7',
            b't'..=b'v' => '8',
            _ => '9',
        })
        .collect()
}
#[derive(Default)]
struct DigitNode {
    edges: std::collections::BTreeMap<u8, usize>,
    terms: Vec<&'static str>,
}
fn digit_trie() -> &'static Vec<DigitNode> {
    static TRIE: std::sync::OnceLock<Vec<DigitNode>> = std::sync::OnceLock::new();
    TRIE.get_or_init(|| {
        let mut nodes = vec![DigitNode::default()];
        for &term in crate::ime_pro::syllables() {
            let mut node = 0;
            for digit in digits(term).bytes() {
                node = if let Some(&next) = nodes[node].edges.get(&digit) {
                    next
                } else {
                    let next = nodes.len();
                    nodes.push(DigitNode::default());
                    nodes[node].edges.insert(digit, next);
                    next
                };
            }
            nodes[node].terms.push(term);
        }
        nodes
    })
}
fn syllable_set() -> &'static std::collections::HashSet<&'static str> {
    static SET: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| crate::ime_pro::syllables().iter().copied().collect())
}

// Segment one approved pinyin key into the fewest legal syllables (the spelling used in
// decoder queries). Bounded to six byte slices per position, never 3^N letter expansion.
fn segment_word(key: &str) -> Option<Vec<&'static str>> {
    let set = syllable_set();
    let mut best: Vec<Option<Vec<&'static str>>> = vec![None; key.len() + 1];
    best[key.len()] = Some(Vec::new());
    for pos in (0..key.len()).rev() {
        for len in 1..=6.min(key.len() - pos) {
            let slice = &key[pos..pos + len];
            let Some(&syllable) = set.get(slice) else {
                continue;
            };
            if let Some(tail) = &best[pos + len] {
                let total = tail.len() + 1;
                if best[pos].as_ref().is_none_or(|old| total < old.len()) {
                    let mut path = Vec::with_capacity(total);
                    path.push(syllable);
                    path.extend(tail);
                    best[pos] = Some(path);
                }
            }
        }
    }
    best[0].take()
}

/// Immutable reachability index compiled from approved local lexicon rows. Each digit-prefix
/// and first-syllable constraint stores only its best eight frequency-scored paths. Runtime
/// syllable traversal is <=32 trie edges; word-prefix lookup never expands 3^N/4^N letters.
/// Syllable and whole-word priors order generic segmentation by real word frequencies.
#[derive(Default)]
pub struct T9Vocabulary {
    rows:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<(u64, String)>>>,
    syllables: std::collections::BTreeMap<String, u64>,
    pieces: std::collections::BTreeMap<String, Vec<(u64, String)>>,
}
impl T9Vocabulary {
    pub fn new<'a>(terms: impl IntoIterator<Item = (&'a str, u64)>) -> Self {
        Self::new_with_long(terms, std::iter::empty::<(&'a str, u64)>())
    }
    /// Terms in `terms` also build prefix-prediction rows; `long_terms` (for example the
    /// long-sentence tier) contribute word pieces and syllable priors without prefix rows.
    pub fn new_with_long<'a, 'b>(
        terms: impl IntoIterator<Item = (&'a str, u64)>,
        long_terms: impl IntoIterator<Item = (&'b str, u64)>,
    ) -> Self {
        let mut result = Self::default();
        for (key, frequency) in terms {
            result.insert(key, frequency, true);
        }
        for (key, frequency) in long_terms {
            result.insert(key, frequency, false);
        }
        result
    }
    fn insert(&mut self, key: &str, frequency: u64, prefixes: bool) {
        if key.is_empty()
            || key.len() > 32
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || frequency == 0
        {
            return;
        }
        // Segment an actual approved word, not a guessed digit-to-letter Cartesian product.
        let Some(path) = segment_word(key) else {
            return;
        };
        for syllable in &path {
            let prior = self.syllables.entry((*syllable).to_owned()).or_default();
            *prior = prior.saturating_add(frequency);
        }
        let code = digits(key);
        let query = path.join("'");
        let pieces = self.pieces.entry(code.clone()).or_default();
        if let Some(old) = pieces.iter_mut().find(|(_, q)| *q == query) {
            old.0 = old.0.max(frequency);
        } else {
            pieces.push((frequency, query));
        }
        pieces.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        pieces.truncate(8);
        if !prefixes {
            return;
        }
        for len in 1..=code.len() {
            // Future word reachability scores only the entered prefix, not an arbitrary
            // completion of every untyped syllable in that word.
            let mut covered = 0;
            let query = path
                .iter()
                .take_while(|s| {
                    if covered >= len {
                        false
                    } else {
                        covered += s.len();
                        true
                    }
                })
                .copied()
                .collect::<Vec<_>>()
                .join("'");
            let by_lock = self.rows.entry(code[..len].into()).or_default();
            for lock in ["", path[0]] {
                let rows = by_lock.entry(lock.into()).or_default();
                if let Some(old) = rows.iter_mut().find(|(_, q)| *q == query) {
                    old.0 = old.0.max(frequency);
                } else {
                    rows.push((frequency, query.clone()));
                }
                rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                rows.truncate(8);
            }
        }
    }
}
fn seed_vocabulary() -> &'static T9Vocabulary {
    // Self-authored local smoke vocabulary, not closed-source weights or a release corpus.
    static SEED: std::sync::OnceLock<T9Vocabulary> = std::sync::OnceLock::new();
    SEED.get_or_init(|| {
        T9Vocabulary::new([
            ("nihao", 100),
            ("zhongguo", 90),
            ("jisuanji", 80),
            ("shurufa", 70),
            ("gongzuo", 60),
        ])
    })
}
fn log_frequency(frequency: u64) -> i64 {
    (100.0 * ((frequency.min(1_000_000_000_000) as f64) + 1.0).ln()) as i64
}

const T9_WORD_BONUS: i64 = 600;

fn syllable_path_score(query: &str, vocabulary: &T9Vocabulary) -> i64 {
    query
        .split('\'')
        .map(|syllable| log_frequency(vocabulary.syllables.get(syllable).copied().unwrap_or(0)))
        .sum()
}

fn piece_score(query: &str, frequency: u64, vocabulary: &T9Vocabulary) -> i64 {
    syllable_path_score(query, vocabulary).max(log_frequency(frequency)) + T9_WORD_BONUS
}

// Short partial input may rely on bare syllables while the user is still
// typing an unknown word; longer runs must stay word-backed so unbacked
// syllable unions cannot fabricate an arbitrarily long meaningless query.
const T9_SHORT_INPUT: usize = 8;
const T9_SHORT_FREE_SYLLABLES: usize = 4;
const T9_LONG_FREE_SYLLABLES: usize = 2;

#[derive(Clone)]
struct RankedPath {
    score: i64,
    text: String,
    free: usize,
    pieces: usize,
}

fn prune_paths(paths: &mut Vec<RankedPath>, cap: usize) {
    paths.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(
                a.text
                    .matches('\'')
                    .count()
                    .cmp(&b.text.matches('\'').count()),
            )
            .then(a.text.cmp(&b.text))
    });
    let mut seen = std::collections::BTreeSet::new();
    paths.retain(|path| seen.insert(path.text.clone()));
    paths.truncate(cap);
}

/// Rank complete syllable paths by lexicon word frequencies. Common words receive a word
/// bonus, so a whole-sentence path built from approved words outranks an arbitrary homophone
/// spelling; rare syllable combinations fall below frequent ones.
fn ranked_paths(raw: &str, lock: &str, vocabulary: &T9Vocabulary) -> Vec<(i64, String)> {
    const KEEP: usize = 16;
    let trie = digit_trie();
    let n = raw.len();
    let short_input = n <= T9_SHORT_INPUT;
    let max_free = if short_input {
        T9_SHORT_FREE_SYLLABLES
    } else {
        T9_LONG_FREE_SYLLABLES
    };
    let lock_prefix = (!lock.is_empty()).then(|| format!("{lock}'"));
    let mut states: Vec<Vec<RankedPath>> = vec![Vec::new(); n + 1];
    states[0].push(RankedPath {
        score: 0,
        text: String::new(),
        free: 0,
        pieces: 0,
    });
    let syllable_score = |s: &str| log_frequency(vocabulary.syllables.get(s).copied().unwrap_or(0));
    for pos in 0..n {
        prune_paths(&mut states[pos], KEEP);
        let source = std::mem::take(&mut states[pos]);
        if source.is_empty() {
            continue;
        }
        let mut edges = Vec::new();
        let mut node = 0usize;
        for (step, digit) in raw[pos..].bytes().enumerate() {
            let Some(&next) = trie[node].edges.get(&digit) else {
                break;
            };
            node = next;
            for &syllable in &trie[node].terms {
                edges.push((step + 1, syllable));
            }
        }
        for (len, syllable) in edges {
            if pos == 0 && !lock.is_empty() && syllable != lock {
                continue;
            }
            let end = pos + len;
            let add = syllable_score(syllable);
            for path in &source {
                if path.free >= max_free {
                    continue;
                }
                let candidate = if path.text.is_empty() {
                    syllable.to_owned()
                } else {
                    let mut next = String::with_capacity(path.text.len() + 1 + syllable.len());
                    next.push_str(&path.text);
                    next.push('\'');
                    next.push_str(syllable);
                    next
                };
                states[end].push(RankedPath {
                    score: path.score + add,
                    text: candidate,
                    free: path.free + 1,
                    pieces: path.pieces,
                });
            }
        }
        for end in pos + 1..=n {
            let code = &raw[pos..end];
            let Some(pieces) = vocabulary.pieces.get(code) else {
                continue;
            };
            for (frequency, query) in pieces {
                if pos == 0 {
                    if let Some(prefix) = &lock_prefix {
                        if !(query.as_str() == lock || query.starts_with(prefix.as_str())) {
                            continue;
                        }
                    }
                }
                let add = piece_score(query, *frequency, vocabulary);
                for path in &source {
                    let candidate = if path.text.is_empty() {
                        query.clone()
                    } else {
                        let mut next = String::with_capacity(path.text.len() + 1 + query.len());
                        next.push_str(&path.text);
                        next.push('\'');
                        next.push_str(query);
                        next
                    };
                    states[end].push(RankedPath {
                        score: path.score + add,
                        text: candidate,
                        free: path.free,
                        pieces: path.pieces + 1,
                    });
                }
            }
        }
    }
    prune_paths(&mut states[n], 8);
    states[n]
        .iter()
        .filter(|path| short_input || path.pieces > 0)
        .map(|path| (path.score, path.text.clone()))
        .collect()
}

pub fn t9(raw: &str, lock: &str) -> Result<T9Plan, Error> {
    t9_with_vocabulary(raw, lock, seed_vocabulary())
}
pub fn t9_with_vocabulary(
    raw: &str,
    lock: &str,
    vocabulary: &T9Vocabulary,
) -> Result<T9Plan, Error> {
    if raw.is_empty() || raw.len() > 32 || !raw.bytes().all(|b| (b'2'..=b'9').contains(&b)) {
        return Err(Error::Invalid);
    }
    let trie = digit_trie();
    let mut suffix: Vec<Vec<String>> = vec![vec![]; raw.len() + 1];
    suffix[raw.len()].push(String::new());
    for pos in (0..raw.len()).rev() {
        let remaining = &raw[pos..];
        let mut rows = vec![];
        let mut partial = vec![];
        let mut node = 0;
        for (step, digit) in remaining.bytes().enumerate() {
            let Some(&next) = trie[node].edges.get(&digit) else {
                break;
            };
            node = next;
            for s in &trie[node].terms {
                for tail in &suffix[pos + step + 1] {
                    rows.push(if tail.is_empty() {
                        s.to_string()
                    } else {
                        format!("{s}'{tail}")
                    });
                }
            }
            if step + 1 == remaining.len() {
                let mut stack = vec![node];
                while let Some(n) = stack.pop() {
                    partial.extend(trie[n].terms.iter().map(|s| s.to_string()));
                    stack.extend(trie[n].edges.values().copied());
                }
            }
        }
        if rows.is_empty() {
            rows = partial;
        }
        rows.sort_by(|a, b| {
            a.matches('\'')
                .count()
                .cmp(&b.matches('\'').count())
                .then(a.cmp(b))
        });
        rows.dedup();
        rows.truncate(8);
        suffix[pos] = rows;
    }
    let syllables: Vec<String> = crate::ime_pro::syllables()
        .iter()
        .filter(|s| {
            let code = digits(s);
            raw.starts_with(&code) && !suffix[code.len()].is_empty() || code.starts_with(raw)
        })
        .map(|s| s.to_string())
        .collect();
    if !lock.is_empty() && !syllables.iter().any(|s| s == lock) {
        return Err(Error::Invalid);
    }
    let fallback = if raw.len() > T9_SHORT_INPUT {
        Vec::new()
    } else if lock.is_empty() {
        suffix[0].clone()
    } else {
        let code = digits(lock);
        if raw.len() <= code.len() {
            vec![lock.into()]
        } else {
            suffix[code.len()]
                .iter()
                .map(|tail| {
                    if tail.is_empty() {
                        lock.into()
                    } else {
                        format!("{lock}'{tail}")
                    }
                })
                .collect()
        }
    };
    // Frequency-ranked complete paths replace the lexicographic fallback whenever a complete
    // segmentation exists; partial-only prefixes keep the bounded suffix fallback above.
    let ranked = ranked_paths(raw, lock, vocabulary);
    let mut scored: Vec<(i64, String)> = if ranked.is_empty() {
        fallback
            .into_iter()
            .map(|path| (syllable_path_score(&path, vocabulary), path))
            .collect()
    } else {
        ranked
    };
    // Reachable approved words are scored on the same frequency scale. Lock selects a separate
    // bounded index; a popular incompatible first syllable cannot win.
    let mut reachable: Vec<(u64, String)> = vocabulary
        .rows
        .get(raw)
        .and_then(|rows| rows.get(lock))
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    // Full-input word and whole-sentence matches are exact regardless of their tier length,
    // and must compete with prefix predictions on the same frequency scale.
    let lock_prefix = (!lock.is_empty()).then(|| format!("{lock}'"));
    let mut exact: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    if let Some(pieces) = vocabulary.pieces.get(raw) {
        for (frequency, query) in pieces {
            if let Some(prefix) = &lock_prefix {
                if !(query.as_str() == lock || query.starts_with(prefix.as_str())) {
                    continue;
                }
            }
            exact.insert(query.clone());
            if let Some((old, _)) = reachable
                .iter_mut()
                .find(|(_, q)| q.as_str() == query.as_str())
            {
                *old = (*old).max(*frequency);
            } else {
                reachable.push((*frequency, query.clone()));
            }
        }
    }
    scored.extend(
        reachable
            .into_iter()
            .map(|(frequency, query)| (piece_score(&query, frequency, vocabulary), query)),
    );
    // A complete approved word/sentence for the whole digit string leads the query list:
    // per-piece bonuses on multi-word segmentations must not bury the exact whole match.
    scored.sort_by(|a, b| {
        exact
            .contains(&b.1)
            .cmp(&exact.contains(&a.1))
            .then(b.0.cmp(&a.0))
            .then(a.1.matches('\'').count().cmp(&b.1.matches('\'').count()))
            .then(a.1.cmp(&b.1))
    });
    let mut queries = Vec::with_capacity(8);
    for (_, query) in scored {
        if queries.contains(&query) {
            continue;
        }
        queries.push(query);
        if queries.len() == 8 {
            break;
        }
    }
    if let Some(prefix) = &lock_prefix {
        queries
            .retain(|query: &String| query.as_str() == lock || query.starts_with(prefix.as_str()));
    }
    queries.truncate(8);
    Ok(T9Plan { queries, syllables })
}
/// Reuse the Core's existing offline OpenCC common character/phrase dictionaries.
/// Cache immutable converters; no extra dependency, network, index or decoder mutation.
pub fn script(text: &str, traditional: bool) -> String {
    use ferrous_opencc::{config::BuiltinConfig, OpenCC};
    static S2T: std::sync::OnceLock<Option<OpenCC>> = std::sync::OnceLock::new();
    static T2S: std::sync::OnceLock<Option<OpenCC>> = std::sync::OnceLock::new();
    let (cache, config) = if traditional {
        (&S2T, BuiltinConfig::S2t)
    } else {
        (&T2S, BuiltinConfig::T2s)
    };
    cache
        .get_or_init(|| OpenCC::from_config(config).ok())
        .as_ref()
        .map_or_else(|| text.to_owned(), |c| c.convert(text))
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipRow {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
}
struct Clip {
    row: ClipRow,
    created: Instant,
}
#[derive(Default)]
pub struct Clipboard {
    rows: Vec<Clip>,
    next: u64,
}
impl Clipboard {
    pub const MAX: usize = 20;
    pub fn clear(&mut self) {
        self.rows.clear();
    }
    fn prune(&mut self) {
        self.rows
            .retain(|c| c.row.pinned || c.created.elapsed() < Duration::from_secs(3600));
    }
    /// Monotonic ages for the unified recommendation policy; never re-import/refresh timestamps.
    pub fn recommendations(&mut self) -> Vec<(ClipRow, u64)> {
        self.prune();
        self.rows
            .iter()
            .map(|c| {
                (
                    c.row.clone(),
                    u64::try_from(c.created.elapsed().as_millis()).unwrap_or(u64::MAX),
                )
            })
            .collect()
    }
    pub fn list(&mut self) -> Vec<ClipRow> {
        self.prune();
        let mut rows: Vec<_> = self.rows.iter().map(|c| c.row.clone()).collect();
        rows.sort_by_key(|r| !r.pinned);
        rows
    }
    pub fn add(&mut self, text: String, sensitive: bool) -> Result<(), Error> {
        self.prune();
        if text.is_empty() || text.chars().count() > 4096 {
            return Err(Error::Limit);
        }
        // Explicit sensitive metadata is mandatory at the wire boundary. Conservatively reject
        // OTP-like all-digit values and credentials, even in an otherwise normal field.
        let lower = text.to_lowercase();
        if sensitive
            || text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
            || lower.contains("password")
            || lower.contains("密码")
            || lower.contains("验证码")
            || lower.contains("otp")
            || lower.contains("bearer ")
            || lower.contains("private key")
            || [
                "passwd",
                "secret=",
                "secret:",
                "token=",
                "token:",
                "api_key",
                "authorization:",
                "sk-",
                "pin:",
                "pin=",
                "code:",
                "code=",
            ]
            .iter()
            .any(|s| lower.contains(s))
            || text.chars().filter(|c| c.is_ascii_digit()).count() >= 13
            || text
                .chars()
                .filter(|c| !c.is_whitespace())
                .all(|c| c.is_ascii_digit())
        {
            return Err(Error::Privacy);
        }
        if let Some(pos) = self.rows.iter().position(|c| c.row.text == text) {
            let mut c = self.rows.remove(pos);
            c.created = Instant::now();
            self.rows.insert(0, c);
            return Ok(());
        }
        if self.rows.len() == Self::MAX {
            let pos = self
                .rows
                .iter()
                .rposition(|c| !c.row.pinned)
                .ok_or(Error::Limit)?;
            self.rows.remove(pos);
        }
        self.next = self
            .next
            .checked_add(1)
            .filter(|n| *n <= 9_007_199_254_740_991)
            .ok_or(Error::Limit)?;
        self.rows.insert(
            0,
            Clip {
                row: ClipRow {
                    id: self.next,
                    text,
                    pinned: false,
                },
                created: Instant::now(),
            },
        );
        Ok(())
    }
    pub fn pin(&mut self, id: u64, pinned: bool) -> Result<(), Error> {
        self.prune();
        self.rows
            .iter_mut()
            .find(|c| c.row.id == id)
            .ok_or(Error::Invalid)?
            .row
            .pinned = pinned;
        Ok(())
    }
    pub fn delete(&mut self, id: u64) -> Result<(), Error> {
        self.prune();
        let pos = self
            .rows
            .iter()
            .position(|c| c.row.id == id)
            .ok_or(Error::Invalid)?;
        self.rows.remove(pos);
        Ok(())
    }
    pub fn get(&mut self, id: u64) -> Result<String, Error> {
        self.prune();
        self.rows
            .iter()
            .find(|c| c.row.id == id)
            .map(|c| c.row.text.clone())
            .ok_or(Error::Invalid)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn t9_prefix() {
        let p = t9("64426", "").unwrap();
        assert!(p.syllables.contains(&"ni".into()));
        assert!(p.queries.contains(&"ni'hao".into()));
        assert!(t9("64426", "ni")
            .unwrap()
            .queries
            .contains(&"ni'hao".into()));
        assert!(t9("64426", "hao").is_err());
        assert!(t9("10", "").is_err());
        assert!(t9(&"9".repeat(33), "").is_err());
        assert!(t9(&"2".repeat(32), "").unwrap().queries.len() <= 8);
    }
    #[test]
    fn t9_long_unbacked_digits_do_not_fabricate_overlong_garbage() {
        let vocab = T9Vocabulary::new([("nihao", 500), ("zhongguo", 400)]);
        // Long unbacked digit runs must not concatenate arbitrary syllables
        // into a meaningless full-length pinyin query.
        let unbacked = "2".repeat(32);
        let plan = t9_with_vocabulary(&unbacked, "", &vocab).unwrap();
        assert!(
            plan.queries.is_empty(),
            "unbacked long digits fabricated queries: {:?}",
            plan.queries
        );
        // Word-backed long digit strings still decode as bounded word paths.
        let segmented = t9_with_vocabulary("6442664426", "", &vocab).unwrap();
        assert_eq!(segmented.queries[0], "ni'hao'ni'hao");
        for query in &segmented.queries {
            assert!(query.matches('\'').count() <= 4, "runaway query: {query}");
        }
        let mixed = "94269249426924942692";
        let plan = t9_with_vocabulary(mixed, "", &vocab).unwrap();
        assert!(
            plan.queries.is_empty(),
            "unbacked mixed long digits fabricated queries: {:?}",
            plan.queries
        );
    }
    #[test]
    fn t9_reachable_frequency_before_lexical_pruning_and_lock() {
        assert!(t9("7487832", "")
            .unwrap()
            .queries
            .contains(&"shu'ru'fa".into()));
        assert!(t9("7487832", "shu")
            .unwrap()
            .queries
            .contains(&"shu'ru'fa".into()));
        assert!(!t9("64", "").unwrap().queries.contains(&"ni'hao".into()));
        let vocab = T9Vocabulary::new([("shurufa", 900), ("qiurufa", 1)]);
        assert_eq!(
            t9_with_vocabulary("7487832", "", &vocab).unwrap().queries[0],
            "shu'ru'fa"
        );
        for n in 2..=32 {
            for digit in ['2', '7', '9'] {
                let plan = t9(&digit.to_string().repeat(n), "").unwrap();
                assert!(plan.queries.len() <= 8);
            }
        }
        let locked = t9("7487832", "qiu").unwrap();
        assert!(locked
            .queries
            .iter()
            .all(|q| q == "qiu" || q.starts_with("qiu'")));
    }
    #[test]
    fn t9_exact_whole_sentence_precedes_split_words() {
        // 9426924 matches both the approved whole word xianzai (xian'zai) and the
        // much more frequent split xi'an'zai; the whole-match query must lead.
        let vocab = T9Vocabulary::new_with_long(
            [("xi", 1_000_000), ("an", 1_000_000), ("zai", 1_000_000)],
            [("xianzai", 10)],
        );
        let plan = t9_with_vocabulary("9426924", "", &vocab).unwrap();
        assert_eq!(plan.queries[0], "xian'zai");
        assert!(plan.queries.contains(&"xi'an'zai".into()));
    }
    #[test]
    fn scripts() {
        assert_eq!(
            script("汉语头发干净皇后🙂ABC", true),
            "漢語頭髮乾淨皇后🙂ABC"
        );
        assert_eq!(
            script("漢語頭髮乾淨皇后🙂ABC", false),
            "汉语头发干净皇后🙂ABC"
        );
    }
    #[test]
    fn recommendation_ages_remain_monotonic_without_refreshing_ttl() {
        let mut c = Clipboard::default();
        c.add("older item".into(), false).unwrap();
        c.add("expired item".into(), false).unwrap();
        for row in &mut c.rows {
            row.created = Instant::now()
                - Duration::from_secs(if row.row.text == "expired item" {
                    3601
                } else {
                    5
                });
        }
        let created = c
            .rows
            .iter()
            .find(|r| r.row.text == "older item")
            .unwrap()
            .created;
        let rows = c.recommendations();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.text, "older item");
        assert!(rows[0].1 >= 5000);
        assert_eq!(c.rows[0].created, created);
        c.rows[0].row.pinned = true;
        c.rows[0].created = Instant::now() - Duration::from_secs(3601);
        assert!(c.recommendations()[0].1 >= 3_601_000);
    }
    #[test]
    fn history() {
        let mut c = Clipboard::default();
        for i in 0..25 {
            c.add(format!("text {i}"), false).unwrap();
        }
        assert_eq!(c.list().len(), 20);
        let id = c.list()[0].id;
        c.pin(id, true).unwrap();
        for i in 25..50 {
            c.add(format!("text {i}"), false).unwrap();
        }
        assert!(c.get(id).is_ok());
        c.add("text 49".into(), false).unwrap();
        assert_eq!(c.list().len(), 20);
        assert!(c.add("secret".into(), true).is_err());
        assert!(c.add("123456".into(), false).is_err());
        assert!(c.add("password=foo".into(), false).is_err());
        for row in &mut c.rows {
            row.created = Instant::now() - Duration::from_secs(3601);
        }
        assert_eq!(c.list().len(), 1);
        c.delete(id).unwrap();
        c.clear();
        assert!(c.list().is_empty());
    }
}
