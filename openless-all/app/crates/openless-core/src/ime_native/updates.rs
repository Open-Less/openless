//! Opt-in resource managers. Use one writer per directory and engine. Reserve
//! `hot` and `domain:<uuid>` for these managers. No work runs on a keystroke.
//! UTF-8 rows: word TAB pinyin TAB optional positive frequency. TXT also accepts
//! space-separated readings. Bare words require a Readings table (first reading).
//! JSON feeds are arrays of {word,pinyin,weight}; omitted weight defaults to 100.
use super::{Kind, NativeImeEngine, Pack};
use crate::fs_ops as fs;
use crate::ime_handwriting::Readings;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};
use uuid::Uuid;
mod hot;
pub use hot::Hotwords;

pub(crate) const INPUT_LIMIT: usize = 8 << 20;
pub(crate) const STORE_LIMIT: usize = 64 << 20;
const ROW_LIMIT: usize = 150_000;
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) word: String,
    #[serde(default, alias = "code")]
    pub(crate) pinyin: String,
    #[serde(default = "default_weight", alias = "frequency", alias = "freq")]
    pub(crate) weight: u32,
}
fn default_weight() -> u32 {
    100
}

type Rows = BTreeMap<(String, String), u32>;
fn insert(rows: &mut Rows, entry: Entry, readings: Option<&Readings>) -> Result<()> {
    let word = entry.word.trim();
    ensure!(
        (1..=256).contains(&word.len()) && !word.chars().any(char::is_control) && entry.weight > 0,
        "invalid word or weight"
    );
    let code = if entry.pinyin.trim().is_empty()
        && readings.is_none()
        && !word.is_empty()
        && word.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
    {
        word.to_ascii_lowercase()
    } else if entry.pinyin.trim().is_empty() {
        let table = readings.context("missing pinyin")?;
        word.chars()
            .map(|c| {
                table
                    .get(c)
                    .and_then(|(s, _)| s.split(',').next())
                    .context("unknown reading")
            })
            .collect::<Result<Vec<_>>>()?
            .join(" ")
    } else {
        entry
            .pinyin
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    ensure!(
        (1..=96).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b == b' '),
        "invalid pinyin"
    );
    let w = rows.entry((code, word.into())).or_default();
    *w = (*w).max(entry.weight);
    ensure!(rows.len() <= ROW_LIMIT, "too many entries");
    Ok(())
}
fn entries(rows: Rows) -> Vec<Entry> {
    rows.into_iter()
        .map(|((pinyin, word), weight)| Entry {
            word,
            pinyin,
            weight,
        })
        .collect()
}

pub(crate) fn parse(text: &str, txt: bool, readings: Option<&Readings>) -> Result<Rows> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let mut rows = Rows::new();
    if text.starts_with('[') {
        for entry in serde_json::from_str::<Vec<Entry>>(text)? {
            insert(&mut rows, entry, readings)?;
        }
    } else {
        // Rime's YAML document is metadata, not dictionary rows. Only the
        // standard word/code/weight body is supported, not recursive imports.
        let mut header = false;
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if header {
                if line == "..." {
                    header = false;
                }
                continue;
            }
            if rows.is_empty() && line == "---" {
                header = true;
                continue;
            }
            let (word, pinyin, weight) = if txt && !line.contains('\t') {
                let mut parts = line.split_whitespace();
                let word = parts.next().unwrap();
                let mut code: Vec<_> = parts.collect();
                let weight = if code
                    .last()
                    .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
                {
                    code.pop()
                } else {
                    None
                };
                (word, code.join(" "), weight)
            } else {
                let mut fields = line.split('\t');
                let word = fields.next().unwrap();
                let code = fields.next().unwrap_or_default();
                let weight = fields.next();
                ensure!(fields.next().is_none(), "extra column at line {}", i + 1);
                (word, code.into(), weight)
            };
            let weight = weight
                .map(|s| s.trim().parse())
                .transpose()?
                .unwrap_or_else(default_weight);
            insert(
                &mut rows,
                Entry {
                    word: word.into(),
                    pinyin,
                    weight,
                },
                readings,
            )
            .with_context(|| format!("line {}", i + 1))?;
        }
    }
    ensure!(!rows.is_empty(), "empty dictionary");
    Ok(rows)
}

// Emit sorted OLX1 postings, then use the same validator/index as base packs.
fn compile(rows: &[Entry], kind: Kind) -> Result<Pack> {
    ensure!(
        (1..=ROW_LIMIT).contains(&rows.len()),
        "invalid dictionary size"
    );
    let mut bytes = b"OLX1".to_vec();
    bytes.push(kind as u8);
    bytes.extend((rows.len() as u32).to_le_bytes());
    let start = 13 + 4 * rows.len();
    bytes.resize(start, 0);
    for (i, e) in rows.iter().enumerate() {
        ensure!(
            e.pinyin.len() <= 96 && !e.pinyin.contains('\0') && e.word.len() <= 256 && e.weight > 0,
            "invalid row"
        );
        bytes.extend(e.pinyin.as_bytes());
        bytes.push(0);
        let score = if kind == Kind::Hot {
            e.weight.saturating_mul(4)
        } else {
            e.weight
        };
        bytes.extend(score.to_le_bytes());
        bytes.extend(e.word.as_bytes());
        let end = (bytes.len() - start) as u32;
        bytes[13 + 4 * i..17 + 4 * i].copy_from_slice(&end.to_le_bytes());
    }
    let digest = Sha256::digest(&bytes).into();
    Pack::load(bytes, digest).map_err(|_| anyhow::anyhow!("invalid OLX1 dictionary"))
}
pub(crate) fn parse_entries(
    text: &str,
    txt: bool,
    readings: Option<&Readings>,
) -> Result<Vec<Entry>> {
    Ok(entries(parse(text, txt, readings)?))
}
pub(crate) fn compile_pack(rows: &[Entry], kind: Kind) -> Result<Pack> {
    compile(rows, kind)
}
pub(crate) fn read_limited(path: &Path, limit: usize) -> Result<String> {
    let mut text = String::new();
    fs::open_file(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut text)?;
    ensure!(text.len() <= limit, "dictionary too large");
    Ok(text)
}
fn save(path: &Path, state: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(state)?;
    ensure!(
        bytes.len() <= STORE_LIMIT,
        "dictionary storage limit exceeded"
    );
    crate::persistence::atomic_write(path, &bytes)
        .map_err(|e| anyhow::anyhow!("save dictionary: {e:?}"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DomainInfo {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub count: usize,
}
#[derive(Serialize, Deserialize)]
struct Domain {
    info: DomainInfo,
    rows: Vec<Entry>,
}

/// Each import has a private snapshot; disabled domains retain only metadata in memory.
pub struct Domains {
    dir: PathBuf,
    index: BTreeMap<Uuid, DomainInfo>,
}
impl Domains {
    /// Restore enabled domains into a fresh engine after validating all snapshots.
    pub fn open(root: &Path, engine: &mut NativeImeEngine) -> Result<Self> {
        let dir = root.join("domains");
        fs::create_dir_all(&dir)?;
        let mut manager = Self {
            dir,
            index: BTreeMap::new(),
        };
        let mut packs = Vec::new();
        for file in fs::read_dir(&manager.dir)? {
            let path = file?.path();
            if !path.extension().is_some_and(|s| s == "json") {
                continue;
            }
            let domain: Domain = serde_json::from_str(&read_limited(&path, STORE_LIMIT)?)?;
            let id = domain.info.id;
            ensure!(
                manager.path(id) == path && domain.info.count == domain.rows.len(),
                "invalid domain metadata"
            );
            if domain.info.enabled {
                packs.push((id, compile(&domain.rows, Kind::Domain)?));
            }
            manager.index.insert(id, domain.info);
        }
        for (id, pack) in packs {
            Self::mount(engine, id, Some(pack));
        }
        Ok(manager)
    }
    fn mount(engine: &mut NativeImeEngine, id: Uuid, pack: Option<Pack>) {
        engine
            .mount(&format!("domain:{id}"), pack)
            .expect("domain slot and kind");
    }
    fn path(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }
    pub fn list(&self) -> impl Iterator<Item = &DomainInfo> {
        self.index.values()
    }
    /// New imports are disabled until explicitly enabled.
    pub fn import(&mut self, path: &Path, readings: Option<&Readings>) -> Result<Uuid> {
        let name = path
            .file_name()
            .context("missing filename")?
            .to_string_lossy()
            .into_owned();
        let ext = name.to_ascii_lowercase();
        ensure!(
            [".dict.yaml", ".tsv", ".txt"]
                .iter()
                .any(|s| ext.ends_with(s)),
            "unsupported dictionary type"
        );
        let rows = entries(parse(
            &read_limited(path, INPUT_LIMIT)?,
            ext.ends_with(".txt"),
            readings,
        )?);
        let id = Uuid::new_v4();
        let info = DomainInfo {
            id,
            name,
            enabled: false,
            count: rows.len(),
        };
        save(
            &self.path(id),
            &Domain {
                info: info.clone(),
                rows,
            },
        )?;
        self.index.insert(id, info);
        Ok(id)
    }
    pub fn set_enabled(
        &mut self,
        id: Uuid,
        enabled: bool,
        engine: &mut NativeImeEngine,
    ) -> Result<()> {
        let path = self.path(id);
        let info = self.index.get_mut(&id).context("unknown domain")?;
        if info.enabled == enabled {
            return Ok(());
        }
        let mut domain: Domain = serde_json::from_str(&read_limited(&path, STORE_LIMIT)?)?;
        ensure!(domain.info.id == id, "domain ID mismatch");
        let pack = enabled
            .then(|| compile(&domain.rows, Kind::Domain))
            .transpose()?;
        domain.info.enabled = enabled;
        save(&path, &domain)?;
        Self::mount(engine, id, pack);
        info.enabled = enabled;
        Ok(())
    }
    pub fn delete(&mut self, id: Uuid, engine: &mut NativeImeEngine) -> Result<()> {
        let info = self.index.get(&id).context("unknown domain")?;
        fs::remove_file(self.path(id))?;
        if info.enabled {
            Self::mount(engine, id, None);
        }
        self.index.remove(&id);
        Ok(())
    }
}
