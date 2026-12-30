//! Case-preserving hotwords and user-learned lexicon.
//!
//! Keys are case-insensitive: an ASCII entry is stored under its lowercase
//! key while the surface keeps the canonical casing (`chatgpt` ->
//! `ChatGPT`, `openai` -> `OpenAI`).  Non-ASCII surface words are stored
//! verbatim; their pinyin/reading code is already lowercase by construction.
//! The OLX1 pack format already stores the surface verbatim and lowercases
//! keys, so no new on-disk format is needed -- this module only owns the
//! parsing, deduplication, ranking boost and persistence policy.  Large
//! vocabularies are never hard-coded here: feeds are parsed from JSON, TSV
//! or Rime YAML text supplied by the caller (see `updates::hot`).

use super::updates::{compile_pack, parse_entries, read_limited, Entry, STORE_LIMIT};
use super::{Kind, NativeImeEngine};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Only plain ASCII alphabetic words (optionally multi-token) get a derived
/// literal key; CJK words keep their reading code.
pub(crate) fn literal_key(word: &str) -> Option<String> {
    let w = word.trim();
    if w.is_empty()
        || w.len() > 96
        || !w.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
        || w.bytes().next().is_none_or(|b| !b.is_ascii_alphabetic())
        || w.split(' ').any(|s| s.is_empty())
    {
        return None;
    }
    Some(w.to_ascii_lowercase())
}

fn is_case_preserving(word: &str) -> bool {
    word.bytes().any(|b| b.is_ascii_uppercase())
}

/// Normalise parsed rows for a hot pack: lowercase keys, derive a literal
/// key for bare mixed-case words, and give case-preserved surfaces a boost
/// so `chatgpt` ranks `ChatGPT` ahead of an equal-frequency pinyin reading.
pub(crate) fn hot_rows(rows: &[Entry]) -> Result<Vec<Entry>> {
    let mut out: BTreeMap<(String, String), u32> = BTreeMap::new();
    for e in rows {
        let code = if e.pinyin.trim().is_empty() {
            literal_key(&e.word)
                .ok_or_else(|| anyhow::anyhow!("hotword without code: {}", e.word))?
        } else {
            e.pinyin
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase()
        };
        ensure!(
            (1..=96).contains(&code.len())
                && code.bytes().all(|b| b.is_ascii_lowercase() || b == b' '),
            "invalid hotword code"
        );
        let weight = if is_case_preserving(&e.word) {
            e.weight.saturating_mul(4)
        } else {
            e.weight
        };
        let w = out.entry((code, e.word.clone())).or_default();
        *w = (*w).max(weight);
    }
    Ok(out
        .into_iter()
        .map(|((pinyin, word), weight)| Entry {
            word,
            pinyin,
            weight,
        })
        .collect())
}

pub(crate) fn compile_hot(rows: &[Entry]) -> Result<super::Pack> {
    compile_pack(&hot_rows(rows)?, Kind::Hot)
}

/// Parse a hotword feed (JSON array, TSV, or Rime YAML body).
pub(crate) fn parse_hotwords(text: &str) -> Result<Vec<Entry>> {
    hot_rows(&parse_entries(text, false, None)?)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LearnedRow {
    key: String,
    word: String,
    count: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct LearnedFile {
    rows: Vec<LearnedRow>,
}

/// Cap on distinct learned surfaces, kept compatible with the hot feed cap.
pub const LEARNED_LIMIT: usize = 50_000;
const LEARNED_BASE: u32 = 100;
const LEARNED_PER_USE: u32 = 150;
const LEARNED_MAX: u32 = 1_000_000;

/// Persisted user lexicon learned from committed (上屏) text.
///
/// Only surfaces the caller observed being committed are recorded, and only
/// when the caller passes a policy that permits learning.  A surface is
/// skipped when it is already a hotword/active-pack word for the same key
/// (compared case-insensitively for ASCII), so the user lexicon never
/// duplicates the built-in or upstream vocabulary.
pub struct LearnedLexicon {
    path: Option<PathBuf>,
    rows: BTreeMap<String, LearnedRow>,
}

impl LearnedLexicon {
    pub fn memory() -> Self {
        Self {
            path: None,
            rows: BTreeMap::new(),
        }
    }

    /// Load from `root/user-lexicon.json` if present; otherwise empty.
    /// `root` is created when persistence is enabled via [`Self::open`].
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("user-lexicon.json");
        if !crate::fs_ops::exists(&path)? {
            return Ok(Self {
                path: Some(path),
                rows: BTreeMap::new(),
            });
        }
        let text = read_limited(&path, STORE_LIMIT)?;
        let file: LearnedFile = serde_json::from_str(&text)?;
        ensure!(file.rows.len() <= LEARNED_LIMIT, "user lexicon too large");
        let mut rows = BTreeMap::new();
        for r in file.rows {
            ensure!(
                !r.key.is_empty()
                    && r.key.len() <= 96
                    && r.key.bytes().all(|b| b.is_ascii_lowercase() || b == b' ')
                    && !r.word.trim().is_empty()
                    && r.word.len() <= 256
                    && !r.word.chars().any(char::is_control)
                    && r.count > 0,
                "invalid learned row"
            );
            rows.insert(r.key.clone(), r);
        }
        Ok(Self {
            path: Some(path),
            rows,
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn count_for(&self, committed: &str) -> Option<u32> {
        let key = learned_key(committed)?;
        self.rows
            .get(&key)
            .filter(|r| r.word == committed)
            .map(|r| r.count)
    }

    pub fn contains_case_insensitive(&self, key_lower: &str) -> bool {
        self.rows.contains_key(key_lower)
    }

    /// Record one committed surface. Returns `true` when the stored row
    /// changed (new surface, frequency bump, or a casing correction).
    ///
    /// `known_case_insensitive` reports whether any active pack already has
    /// this surface under the same lowercase key; such surfaces are not
    /// duplicated into the user lexicon.
    pub fn observe_commit(
        &mut self,
        committed: &str,
        known_case_insensitive: impl Fn(&str) -> bool,
    ) -> bool {
        let Some(key) = learned_key(committed) else {
            return false;
        };
        if learned_rows_skip(committed) {
            return false;
        }
        if known_case_insensitive(&key) {
            return false;
        }
        let entry = self.rows.entry(key.clone()).or_insert(LearnedRow {
            key: key.clone(),
            word: committed.to_owned(),
            count: 0,
        });
        let changed = entry.word != committed || entry.count == 0;
        entry.word = committed.to_owned();
        entry.count = entry.count.saturating_add(1);
        changed || self.rows.len() <= LEARNED_LIMIT
    }

    fn entries(&self) -> Vec<Entry> {
        self.rows
            .values()
            .map(|r| Entry {
                word: r.word.clone(),
                pinyin: r.key.clone(),
                weight: LEARNED_BASE
                    .saturating_add(r.count.saturating_mul(LEARNED_PER_USE))
                    .min(LEARNED_MAX),
            })
            .collect()
    }

    /// Compile the rows as a `Kind::Hot` pack and mount/update the passed
    /// engine.  Returns `false` when there is nothing to mount.
    pub fn mount(&self, engine: &mut NativeImeEngine) -> Result<bool> {
        if self.rows.is_empty() {
            engine
                .mount("user", None)
                .map_err(|_| anyhow::anyhow!("invalid user slot"))?;
            return Ok(false);
        }
        let pack = compile_hot(&self.entries())?;
        engine
            .mount("user", Some(pack))
            .map_err(|_| anyhow::anyhow!("invalid user slot"))?;
        Ok(true)
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            crate::fs_ops::create_dir_all(parent)?;
        }
        let file = LearnedFile {
            rows: self.rows.values().cloned().collect(),
        };
        let bytes = serde_json::to_vec(&file)?;
        ensure!(bytes.len() <= STORE_LIMIT, "user lexicon storage limit");
        crate::persistence::atomic_write(path, &bytes)
            .map_err(|e| anyhow::anyhow!("save user lexicon: {e:?}"))?;
        Ok(())
    }
}

pub(crate) fn learned_key(committed: &str) -> Option<String> {
    let w = committed.trim();
    if w.is_empty() || w.len() > 256 || w.chars().any(char::is_control) {
        return None;
    }
    literal_key(w)
}

fn learned_rows_skip(committed: &str) -> bool {
    // Single lowercase ASCII letters are keystrokes, not words.
    committed.len() < 2
}

/// Observe a batch of committed surfaces, dropping duplicates and already
/// known surfaces, then persist once.
pub fn learn_commits(
    lex: &mut LearnedLexicon,
    committed: &[&str],
    known_case_insensitive: impl Fn(&str) -> bool,
) -> Result<bool> {
    let mut changed = false;
    for c in committed {
        changed |= lex.observe_commit(c, &known_case_insensitive);
    }
    if changed {
        lex.save()?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_key_preserves_surface() {
        let rows =
            parse_hotwords("ChatGPT\tchatgpt\t100\nOpenAI\tOPENAI\t90\n深度学习\tshendu\t50")
                .unwrap();
        assert_eq!(rows.len(), 3);
        let chat = rows.iter().find(|r| r.word == "ChatGPT").unwrap();
        assert_eq!(chat.pinyin, "chatgpt");
        assert!(chat.weight >= 100);
        let ai = rows.iter().find(|r| r.word == "OpenAI").unwrap();
        assert_eq!(ai.pinyin, "openai");
    }

    #[test]
    fn bare_mixed_case_words_derive_literal_keys() {
        let rows = parse_hotwords("[{\"word\":\"DeepSeek\"},{\"word\":\"iPhone\"}]").unwrap();
        assert!(rows
            .iter()
            .any(|r| r.pinyin == "deepseek" && r.word == "DeepSeek"));
        assert!(rows
            .iter()
            .any(|r| r.pinyin == "iphone" && r.word == "iPhone"));
    }

    #[test]
    fn learned_lexicon_counts_and_persists() {
        let dir = std::env::temp_dir().join(format!("ol-learned-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut lex = LearnedLexicon::open(&dir).unwrap();
        assert!(lex.observe_commit("MyNewTool", |_| false));
        assert!(lex.observe_commit("MyNewTool", |_| false));
        assert!(lex.observe_commit("mYnewtool", |_| false));
        assert_eq!(lex.len(), 1);
        assert_eq!(lex.count_for("mYnewtool"), Some(3));
        assert_eq!(lex.count_for("MyNewTool"), None);
        // Already-known surfaces are not duplicated.
        assert!(!lex.observe_commit("ChatGPT", |k| k == "chatgpt"));
        lex.save().unwrap();
        let re = LearnedLexicon::open(&dir).unwrap();
        assert_eq!(re.count_for("mYnewtool"), Some(3));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn learned_lexicon_mounts_as_hot_pack() {
        use crate::ime_native::{Mode, Scheme};
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![]).unwrap();
        let mut lex = LearnedLexicon::memory();
        assert!(lex.observe_commit("MyNewTool", |_| false));
        assert!(lex.mount(&mut engine).unwrap());
        let mut tx =
            crate::ime_transaction::ImeTransaction::new(crate::ime_transaction::SessionId(7));
        tx.enter_editor(
            crate::ime_transaction::PrivacyPolicy {
                field: crate::ime_transaction::FieldKind::Normal,
                allow_personalization: true,
            },
            crate::ime_transaction::Target::Verified,
        )
        .unwrap();
        tx.refresh(0..0, "mynewtool", "", "").unwrap();
        let (_, reply) = engine.query(&mut tx, &[], &|_, _| 0).unwrap();
        assert!(
            reply.choices().iter().any(|c| c.text == "MyNewTool"),
            "{:?}",
            reply.choices().iter().map(|c| &c.text).collect::<Vec<_>>()
        );
    }
}
