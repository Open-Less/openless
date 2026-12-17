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
/// Immutable reachability index compiled from approved local lexicon rows. Each digit-prefix
/// and first-syllable constraint stores only its best eight frequency-scored paths. Runtime
/// syllable traversal is <=32 trie edges; word-prefix lookup never expands 3^N/4^N letters.
#[derive(Default)]
pub struct T9Vocabulary {
    rows:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<(u64, String)>>>,
}
impl T9Vocabulary {
    pub fn new<'a>(terms: impl IntoIterator<Item = (&'a str, u64)>) -> Self {
        let mut result = Self::default();
        for (key, frequency) in terms {
            if key.is_empty()
                || key.len() > 32
                || !key.bytes().all(|b| b.is_ascii_lowercase())
                || frequency == 0
            {
                continue;
            }
            // Segment an actual approved word, not a guessed digit-to-letter Cartesian product.
            let mut best: Vec<Option<Vec<&str>>> = vec![None; key.len() + 1];
            best[key.len()] = Some(vec![]);
            for pos in (0..key.len()).rev() {
                for &syllable in crate::ime_pro::syllables() {
                    if key[pos..].starts_with(syllable) {
                        if let Some(tail) = &best[pos + syllable.len()] {
                            let mut path = vec![syllable];
                            path.extend(tail);
                            if best[pos].as_ref().is_none_or(|old| path.len() < old.len()) {
                                best[pos] = Some(path);
                            }
                        }
                    }
                }
            }
            let Some(path) = &best[0] else {
                continue;
            };
            let code = digits(key);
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
                let by_lock = result.rows.entry(code[..len].into()).or_default();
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
        result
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
    let fallback = if lock.is_empty() {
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
    // Reachable approved words are scored BEFORE generic segmentation is truncated. Lock
    // selects a separate bounded index; a popular incompatible first syllable cannot win.
    let mut queries: Vec<String> = vocabulary
        .rows
        .get(raw)
        .and_then(|rows| rows.get(lock))
        .into_iter()
        .flatten()
        .map(|(_, query)| query.clone())
        .collect();
    for path in fallback {
        if !queries.contains(&path) {
            queries.push(path);
        }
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
