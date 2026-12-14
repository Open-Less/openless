//! OLX1: implicit compact trie. Children are contiguous subranges of the
//! sorted postings, not a heap allocation per node or a Cartesian T9 index.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Pinyin,
    English,
    Wubi86,
    Wubi98,
    Domain,
    Hot,
    Literal,
    Cjk,
}

pub struct Pack {
    bytes: Box<[u8]>,
    count: usize,
    pub(super) kind: Kind,
    pub(super) depth: usize,
}
fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}
impl Pack {
    pub fn load(bytes: Vec<u8>, digest: [u8; 32]) -> Result<Self, Reject> {
        let bad = Reject::Resource;
        if !(13..=128 << 20).contains(&bytes.len())
            || &bytes[..4] != b"OLX1"
            || Sha256::digest(&bytes)[..] != digest
        {
            return Err(bad);
        }
        let kind = *[
            Kind::Pinyin,
            Kind::English,
            Kind::Wubi86,
            Kind::Wubi98,
            Kind::Domain,
            Kind::Hot,
        ]
        .get(bytes[4] as usize)
        .ok_or(bad)?;
        let count = number(&bytes[5..]);
        if count == 0 || count > (bytes.len() - 13) / 4 {
            return Err(bad);
        }
        let mut pack = Self {
            bytes: bytes.into(),
            count,
            kind,
            depth: 0,
        };
        let pool = &pack.bytes[13 + count * 4..];
        if pack.offset(0) != 0 || pack.offset(count) != pool.len() {
            return Err(bad);
        }
        let mut previous = &[][..];
        for i in 0..count {
            let row = pool.get(pack.offset(i)..pack.offset(i + 1)).ok_or(bad)?;
            let n = row.iter().position(|b| *b == 0).ok_or(bad)?;
            let key = &row[..n];
            let word = std::str::from_utf8(row.get(n + 5..).ok_or(bad)?).map_err(|_| bad)?;
            let phonetic = matches!(kind, Kind::Pinyin | Kind::Domain | Kind::Hot);
            if !(1..=96).contains(&n)
                || key < previous
                || !key
                    .iter()
                    .all(|b| b.is_ascii_lowercase() || (phonetic && *b == b' '))
                || key.split(|b| *b == b' ').any(|s| s.is_empty())
                || (matches!(kind, Kind::Wubi86 | Kind::Wubi98) && n > 4)
                || !(1..=256).contains(&word.len())
                || word.chars().any(char::is_control)
                || number(&row[n + 1..]) == 0
            {
                return Err(bad);
            }
            previous = key;
            pack.depth = pack.depth.max(n);
        }
        Ok(pack)
    }
    fn offset(&self, i: usize) -> usize {
        number(&self.bytes[9 + 4 * i..])
    }
    fn row(&self, i: usize) -> &[u8] {
        let pool = &self.bytes[13 + 4 * self.count..];
        &pool[self.offset(i)..self.offset(i + 1)]
    }
    pub(super) fn root(&self) -> Node<'_> {
        Node {
            pack: self,
            lo: 0,
            hi: self.count,
            depth: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Node<'a> {
    pack: &'a Pack,
    lo: usize,
    hi: usize,
    depth: usize,
}
impl<'a> Node<'a> {
    fn bound(self, key: u8) -> usize {
        let (mut lo, mut hi) = (self.lo, self.hi);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.pack.row(mid)[self.depth] < key {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        lo
    }
    pub fn child(self, key: u8) -> Option<Self> {
        let lo = self.bound(key);
        if lo == self.hi || self.pack.row(lo)[self.depth] != key {
            return None;
        }
        Some(Self {
            lo,
            hi: self.bound(key + 1),
            depth: self.depth + 1,
            ..self
        })
    }
    pub fn postings(self, completion: bool) -> impl Iterator<Item = (&'a str, u32)> {
        let split = self.bound(1);
        let range = if completion {
            split..self.hi
        } else {
            self.lo..split
        };
        range.map(move |i| {
            let row = self.pack.row(i);
            let n = row.iter().position(|b| *b == 0).unwrap();
            (
                std::str::from_utf8(&row[n + 5..]).unwrap(),
                number(&row[n + 1..]) as u32,
            )
        })
    }
}

pub(super) trait Lexicon {
    fn packs(&self) -> impl Iterator<Item = &Pack>;
    fn generation(&self) -> u64;
    fn models(&self) -> &rank::Models;
}
// Distinct base dictionaries and replacements must never share cache keys.
fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
pub(super) struct Dictionary {
    base: Vec<Pack>,
    domains: BTreeMap<String, Pack>,
    hot: Option<Pack>,
    version: u64,
    models: rank::Models,
}
impl Dictionary {
    pub fn new(base: Vec<Pack>) -> Self {
        Self {
            base,
            domains: BTreeMap::new(),
            hot: None,
            version: next_generation(),
            models: Default::default(),
        }
    }
    pub fn set_models(&mut self, models: rank::Models) {
        self.models = models;
        self.invalidate();
    }
    pub(super) fn invalidate(&mut self) {
        self.version = next_generation();
    }
    pub fn mount(&mut self, slot: &str, pack: Option<Pack>) -> Result<(), Reject> {
        match (slot, pack) {
            ("hot", p) if p.as_ref().is_none_or(|p| p.kind == Kind::Hot) => self.hot = p,
            ("hot", _) | ("", _) => return Err(Reject::Resource),
            (_, Some(p)) if p.kind == Kind::Domain => {
                self.domains.insert(slot.into(), p);
            }
            (_, None) => {
                self.domains.remove(slot);
            }
            _ => return Err(Reject::Resource),
        }
        self.invalidate();
        Ok(())
    }
}
impl Lexicon for Dictionary {
    fn models(&self) -> &rank::Models {
        &self.models
    }
    fn packs(&self) -> impl Iterator<Item = &Pack> {
        self.base
            .iter()
            .chain(self.domains.values())
            .chain(&self.hot)
    }
    fn generation(&self) -> u64 {
        self.version
    }
}
