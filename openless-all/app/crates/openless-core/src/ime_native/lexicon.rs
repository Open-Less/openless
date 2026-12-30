//! OLX1: implicit compact trie. Children are contiguous subranges of the
//! sorted postings, not a heap allocation per node or a Cartesian T9 index.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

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

#[derive(Clone)]
pub struct Pack {
    bytes: Arc<Vec<u8>>,
    count: usize,
    pub(super) kind: Kind,
    maxima: Arc<Vec<u32>>,
    // Bounded backoff for the all-ones character pack on hosts without a character LM.
    han_counts: Arc<HashMap<(u32, char), u32>>,
    // Eight base-32 initials and a 24-bit row id. Each validated row
    // occupies >=11 bytes with its offset in a <=128 MiB pack.
    initials: Arc<Vec<u64>>,
    // Only large initials buckets need full-syllable postings. Built once at
    // load time, in frequency order, so deep matches avoid a per-key bucket scan.
    mixed_index: Arc<HashMap<(u64, usize, u32), Vec<u32>>>,
    mixed_cache: Arc<Mutex<HashMap<String, Vec<u32>>>>,
}
const BLOCK: usize = 64;
const ROW_MASK: u64 = (1 << 24) - 1;
fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}
impl Pack {
    /// Cache just the packaged base index, never a user's overlay or actor state.
    /// A changed file (even same path, length and manifest) must be revalidated.
    pub(crate) fn load_base(bytes: Vec<u8>, digest: [u8; 32]) -> Result<Self, Reject> {
        static BASE: Mutex<Option<([u8; 32], Pack)>> = Mutex::new(None);
        let mut cached = BASE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((expected, pack)) = cached.as_ref() {
            if *expected == digest && pack.bytes.as_slice() == bytes.as_slice() {
                return Ok(pack.clone());
            }
        }
        let pack = Self::load(bytes, digest)?;
        if pack.kind != Kind::Pinyin {
            return Err(Reject::Resource);
        }
        *cached = Some((digest, pack.clone()));
        Ok(pack)
    }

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
            maxima: Arc::default(),
            han_counts: Arc::default(),
            initials: Arc::default(),
            mixed_index: Arc::default(),
            mixed_cache: Arc::default(),
        };
        let mut maxima = vec![0; count.div_ceil(BLOCK)];
        let mut han_counts = HashMap::<(u32, char), u32>::new();
        let mut index = Vec::new();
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
            let freq = number(&row[n + 1..]) as u32;
            if kind == Kind::Pinyin && freq > 1 && key.contains(&b' ') {
                // Never transfer the common reading's frequency to a rare
                // pronunciation. Only aligned phrases provide sound evidence.
                let parts = key.split(|b| *b == b' ');
                if parts.clone().count() == word.chars().count() {
                    for (part, ch) in parts.zip(word.chars()) {
                        if part.len() > 6 {
                            continue;
                        }
                        let k = (Self::sound(part), ch);
                        if han_counts.len() < 32_768 || han_counts.contains_key(&k) {
                            let total = han_counts.entry(k).or_default();
                            *total = total.saturating_add(freq);
                        }
                    }
                }
            }
            maxima[i / BLOCK] = maxima[i / BLOCK].max(freq);
            if phonetic {
                let mut parts = key.split(|b| *b == b' ');
                let code = parts
                    .by_ref()
                    .take(8)
                    .fold(0u64, |v, s| v * 32 + u64::from(s[0] - b'a' + 1));
                if code >= 32 && parts.next().is_none() {
                    index.push((code << 24) | i as u64);
                }
            }
        }
        pack.maxima = Arc::new(maxima);
        pack.han_counts = Arc::new(han_counts);
        index.sort_unstable_by_key(|&item| {
            let row = (item & ROW_MASK) as usize;
            (item >> 24, std::cmp::Reverse(pack.entry(row).1), row)
        });
        let mut mixed_index = HashMap::<(u64, usize, u32), Vec<u32>>::new();
        let mut lo = 0;
        while lo < index.len() {
            let code = index[lo] >> 24;
            let hi = lo + index[lo..].partition_point(|x| x >> 24 == code);
            if hi - lo > 512 {
                for &item in &index[lo..hi] {
                    let row = (item & ROW_MASK) as usize;
                    let key = pack.row(row).split(|b| *b == 0).next().unwrap();
                    for (position, syllable) in key.split(|b| *b == b' ').enumerate() {
                        if syllable.len() <= 6 {
                            mixed_index
                                .entry((code, position, Self::sound(syllable)))
                                .or_default()
                                .push(row as u32);
                        }
                    }
                }
            }
            lo = hi;
        }
        pack.mixed_index = Arc::new(mixed_index);
        pack.initials = Arc::new(index);
        Ok(pack)
    }
    fn sound(code: &[u8]) -> u32 {
        code.iter()
            .fold(0, |acc, &b| (acc << 5) | u32::from(b & 31))
    }
    pub(super) fn han_count(&self, code: &str, ch: char) -> u32 {
        self.han_counts
            .get(&(Self::sound(code.as_bytes()), ch))
            .copied()
            .unwrap_or(0)
    }
    fn entry(&self, i: usize) -> (&str, u32) {
        let row = self.row(i);
        let n = row.iter().position(|b| *b == 0).unwrap();
        (
            std::str::from_utf8(&row[n + 5..]).unwrap(),
            number(&row[n + 1..]) as u32,
        )
    }
    /// Match an initials bucket against the full syllables the user supplied.
    /// Filter before taking the page: the top entries for `zg` need not start
    /// with `zhong`, nor be the best entries for `zguo`.
    pub(super) fn mixed<'a, 'b: 'a>(
        &'b self,
        parts: &'a [&str],
    ) -> impl Iterator<Item = (&'b str, u32)> + 'a {
        let code = parts.iter().fold(0u64, |v, part| {
            v * 32 + u64::from(part.as_bytes()[0] - b'a' + 1)
        });
        let key = parts.join(" ");
        let mut cache = self.mixed_cache.lock().unwrap_or_else(|e| e.into_inner());
        let rows = if let Some(rows) = cache.get(&key) {
            rows.clone()
        } else {
            let lo = self.initials.partition_point(|&x| x >> 24 < code);
            let hi = self.initials.partition_point(|&x| x >> 24 <= code);
            let constrained = parts.iter().enumerate().filter(|(_, p)| p.len() > 1);
            let mut posting: Option<&Vec<u32>> = None;
            let mut missing = false;
            if hi - lo > 512 {
                for (position, part) in constrained {
                    match self
                        .mixed_index
                        .get(&(code, position, Self::sound(part.as_bytes())))
                    {
                        Some(rows) if posting.is_none_or(|old| rows.len() < old.len()) => {
                            posting = Some(rows)
                        }
                        None => {
                            missing = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            let candidates: Vec<_> = if missing {
                Vec::new()
            } else if let Some(rows) = posting {
                rows.iter().take(512).copied().collect()
            } else {
                self.initials[lo..hi]
                    .iter()
                    .take(512)
                    .map(|x| (x & ROW_MASK) as u32)
                    .collect()
            };
            let rows: Vec<_> = candidates
                .into_iter()
                .filter(|&i| {
                    let mut syllables = self
                        .row(i as usize)
                        .split(|b| *b == 0)
                        .next()
                        .unwrap()
                        .split(|b| *b == b' ');
                    parts.iter().all(|part| {
                        syllables
                            .next()
                            .is_some_and(|s| part.len() == 1 || part.as_bytes() == s)
                    }) && self.entry(i as usize).0.chars().count() == parts.len()
                })
                .take(64)
                .collect();
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(key, rows.clone());
            rows
        };
        drop(cache);
        rows.into_iter().map(move |i| self.entry(i as usize))
    }
    /// Like `mixed`, but the final supplied part need only be a strict
    /// prefix of the entry's syllable at that position: the user stopped
    /// mid-syllable (`zhida` aiming at `zhi dao`, `nha` at `ni hao`).
    /// Earlier parts keep the usual rule (initial or exact syllable).
    /// Bounded exactly like `mixed`: the shared index posting (or the
    /// initials bucket head) supplies at most 512 candidates, filtered
    /// before the page is taken; never a whole-pack scan.
    pub(super) fn mixed_tail<'a, 'b: 'a>(
        &'b self,
        parts: &'a [&str],
    ) -> impl Iterator<Item = (&'b str, u32)> + 'a {
        let code = parts.iter().fold(0u64, |v, part| {
            v * 32 + u64::from(part.as_bytes()[0] - b'a' + 1)
        });
        let key = format!("tail:{}", parts.join(" "));
        let mut cache = self.mixed_cache.lock().unwrap_or_else(|e| e.into_inner());
        let rows = if let Some(rows) = cache.get(&key) {
            rows.clone()
        } else {
            let lo = self.initials.partition_point(|&x| x >> 24 < code);
            let hi = self.initials.partition_point(|&x| x >> 24 <= code);
            // Constrain on the exact earlier parts only; the tail part is
            // a prefix, so its posting cannot narrow the bucket.
            let constrained = parts[..parts.len().saturating_sub(1)]
                .iter()
                .enumerate()
                .filter(|(_, p)| p.len() > 1);
            let mut posting: Option<&Vec<u32>> = None;
            let mut missing = false;
            if hi - lo > 512 {
                for (position, part) in constrained {
                    match self
                        .mixed_index
                        .get(&(code, position, Self::sound(part.as_bytes())))
                    {
                        Some(rows) if posting.is_none_or(|old| rows.len() < old.len()) => {
                            posting = Some(rows)
                        }
                        None => {
                            missing = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            let candidates: Vec<_> = if missing {
                Vec::new()
            } else if let Some(rows) = posting {
                rows.iter().take(512).copied().collect()
            } else {
                self.initials[lo..hi]
                    .iter()
                    .take(512)
                    .map(|x| (x & ROW_MASK) as u32)
                    .collect()
            };
            let last = parts.len() - 1;
            let rows: Vec<_> = candidates
                .into_iter()
                .filter(|&i| {
                    let mut syllables = self
                        .row(i as usize)
                        .split(|b| *b == 0)
                        .next()
                        .unwrap()
                        .split(|b| *b == b' ');
                    parts.iter().enumerate().all(|(pos, part)| {
                        let Some(s) = syllables.next() else { return false };
                        if pos == last {
                            s.len() > part.len() && s.starts_with(part.as_bytes())
                        } else {
                            part.len() == 1 || part.as_bytes() == s
                        }
                    }) && self.entry(i as usize).0.chars().count() == parts.len()
                })
                .take(64)
                .collect();
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(key, rows.clone());
            rows
        };
        drop(cache);
        rows.into_iter().map(move |i| self.entry(i as usize))
    }
    // Number of rows in the same-code initials bucket. Callers compare it
    // against the default window before paying for any expansion.
    pub(super) fn abbreviated_bucket(&self, code: u64) -> usize {
        let lo = self.initials.partition_point(|&x| x >> 24 < code);
        let hi = self.initials.partition_point(|&x| x >> 24 <= code);
        hi - lo
    }
    /// Exact-query path (librime `ExpandSearch` analogue): the caller passes
    /// an explicit bounded `limit`. The default window is 8; a context-aware
    /// caller may widen to at most 32, and only into a bucket that still has
    /// rows. No bucket is ever scanned beyond `limit`, so the cost stays
    /// proportional to the published window rather than the bucket size.
    pub(super) fn abbreviated_capped(
        &self,
        code: u64,
        limit: usize,
    ) -> impl Iterator<Item = (&str, u32)> {
        let lo = self.initials.partition_point(|&x| x >> 24 < code);
        self.initials[lo..]
            .iter()
            .take_while(move |&&x| x >> 24 == code)
            .take(limit)
            .map(|&x| self.entry((x & ROW_MASK) as usize))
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
    pub fn ends_in_n(self) -> bool {
        self.depth > 0 && self.pack.row(self.lo)[self.depth - 1] == b'n'
    }
    pub fn syllable_start(self) -> bool {
        self.depth == 0 || self.pack.row(self.lo)[self.depth - 1] == b' '
    }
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
    // Skip a whole block only when even its maximum cannot tie the current kth row.
    pub fn tails(self, mut floor: u32, mut offer: impl FnMut(&'a str, u32) -> u32) {
        let mut i = self.bound(1);
        while i < self.hi {
            let end = ((i / BLOCK + 1) * BLOCK).min(self.hi);
            if self.pack.maxima[i / BLOCK] >= floor {
                for j in i..end {
                    let (word, f) = self.pack.entry(j);
                    if f >= floor {
                        floor = offer(word, f);
                    }
                }
            }
            i = end;
        }
    }
    pub fn postings(self) -> impl Iterator<Item = (&'a str, u32)> {
        (self.lo..self.bound(1)).map(move |i| self.pack.entry(i))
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
    user: Option<Pack>,
    version: u64,
    models: rank::Models,
}
impl Dictionary {
    pub fn new(base: Vec<Pack>) -> Self {
        Self {
            base,
            domains: BTreeMap::new(),
            hot: None,
            user: None,
            version: next_generation(),
            models: Default::default(),
        }
    }
    /// Query-local resource snapshot with explicit scoring models. Pack storage
    /// and model-independent posting caches stay shared. Resource identity is
    /// unchanged, so this snapshot must only be used with a private lattice cache.
    pub(super) fn query_model_view(&self, models: rank::Models) -> Self {
        Self {
            base: self.base.clone(),
            domains: self.domains.clone(),
            hot: self.hot.clone(),
            user: self.user.clone(),
            version: self.version,
            models,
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
            ("user", p) if p.as_ref().is_none_or(|p| p.kind == Kind::Hot) => self.user = p,
            ("hot", _) | ("user", _) | ("", _) => return Err(Reject::Resource),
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
            .chain(&self.user)
    }
    fn generation(&self) -> u64 {
        self.version
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    #[test]
    fn deep_buckets_use_full_syllable_postings_and_share_bounded_memo() {
        let mut rows = Vec::new();
        for i in 0..1200 {
            rows.push((
                "zha guang",
                format!("{}光", char::from_u32(0x4e00 + i).unwrap()),
                10000 - i,
            ));
        }
        rows.push(("zhong guo", "中国".into(), 10));
        let pack = super::super::tests::fixture(
            Kind::Pinyin,
            &rows
                .iter()
                .map(|(k, w, f)| (*k, w.as_str(), *f))
                .collect::<Vec<_>>(),
        );
        for parts in [["zhong", "g"], ["z", "guo"], ["zhong", "guo"]] {
            assert_eq!(pack.mixed(&parts).collect::<Vec<_>>(), [("中国", 10)]);
        }
        assert!(!pack.mixed_index.is_empty());
        assert_eq!(pack.mixed_cache.lock().unwrap().len(), 3);
        let clone = pack.clone();
        assert!(Arc::ptr_eq(&clone.mixed_cache, &pack.mixed_cache));
        assert_eq!(clone.mixed(&["zhong", "g"]).count(), 1);
        assert_eq!(pack.mixed_cache.lock().unwrap().len(), 3);
        for a in crate::ime_pro::syllables() {
            clone.mixed(&[a, "g"]).count();
        }
        assert!(pack.mixed_cache.lock().unwrap().len() <= 512);
        assert_eq!(pack.mixed(&["z", "g"]).count(), 64);
    }
}
