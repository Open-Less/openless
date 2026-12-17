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
/// Dynamic prefix pruning against the finite legal syllable lexicon. At most 32*408 edges,
/// eight suffix paths per position. Never enumerate the 3^N/4^N letter combinations.
pub fn t9(raw: &str, lock: &str) -> Result<T9Plan, Error> {
    if raw.is_empty() || raw.len() > 32 || !raw.bytes().all(|b| (b'2'..=b'9').contains(&b)) {
        return Err(Error::Invalid);
    }
    let terms: Vec<_> = crate::ime_pro::syllables()
        .iter()
        .map(|s| (*s, digits(s)))
        .collect();
    let mut suffix: Vec<Vec<String>> = vec![vec![]; raw.len() + 1];
    suffix[raw.len()].push(String::new());
    for pos in (0..raw.len()).rev() {
        let remaining = &raw[pos..];
        let mut rows = vec![];
        let mut partial = vec![];
        for (s, code) in &terms {
            if remaining.starts_with(code) {
                for tail in &suffix[pos + code.len()] {
                    rows.push(if tail.is_empty() {
                        s.to_string()
                    } else {
                        format!("{s}'{tail}")
                    });
                }
            } else if code.starts_with(remaining) {
                partial.push(s.to_string());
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
    let syllables: Vec<String> = terms
        .iter()
        .filter(|(_, code)| {
            raw.starts_with(code) && !suffix[code.len()].is_empty() || code.starts_with(raw)
        })
        .map(|(s, _)| s.to_string())
        .collect();
    if !lock.is_empty() && !syllables.iter().any(|s| s == lock) {
        return Err(Error::Invalid);
    }
    let queries = if lock.is_empty() {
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
