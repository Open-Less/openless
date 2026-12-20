//! lexicon
//! in-memory dictionary index, prefix / pinyin / user-word query entry points
//! and safe missing-resource fallback (plan §4.1, §9, Appendix A.1.2).
//!
//! The index is deliberately dependency-free and safe-only. It models the
//! read-only public dictionary described in Appendix A.1.2 (compact word
//! entries with frequency, domain and flags, supporting exact full pinyin,
//! pinyin prefixes, initials, polyphone readings, mixed Chinese-English
//! entries and word length limits) together with the separate user lexicon
//! from plan §9.
//!
//! Public dictionary resources may be missing or fail to load. A missing
//! public resource never panics: queries degrade to whatever user words are
//! available and still return the normalized raw input as `raw_fallback` so
//! the caller can always surface the original pinyin path (plan §4.1 "原始拼音
//! 永远保留").
//!
//! Text-bearing types redact their contents from `Debug` output, following
//! the crate-wide host logging rule.

use std::collections::HashMap;
use std::fmt;

/// Default result cap for lookup helpers.
pub const DEFAULT_QUERY_LIMIT: usize = 32;
/// Hard upper bound applied to every query limit.
pub const MAX_QUERY_LIMIT: usize = 64;
/// Maximum Unicode scalars in one word entry (word length limit).
pub const MAX_WORD_SCALARS: usize = 64;
/// Maximum ASCII letters in one pinyin syllable.
pub const MAX_SYLLABLE_SCALARS: usize = 6;
/// Maximum syllables in one word reading.
pub const MAX_SYLLABLES_PER_WORD: usize = 16;
/// Maximum alternative readings stored for one polyphone entry.
pub const MAX_READINGS_PER_ENTRY: usize = 4;
/// Maximum prefix length materialized in the in-memory prefix index.
pub const MAX_INDEX_PREFIX_SCALARS: usize = 128;
/// Upper bound of entries held by the public in-memory index.
pub const MAX_LEXICON_ENTRIES: usize = 250_000;
/// Upper bound of personal user words (independent of the public resource).
pub const MAX_USER_ENTRIES: usize = 4096;
/// Ranking boost applied to user-authored words (plan §9 personal weight).
pub const USER_WORD_BOOST: f32 = 1.08;

/// Normalizes pinyin input: lowercases ASCII letters, maps `ü` to `v` and
/// strips tone digits, separators and punctuation.
///
/// Returns an empty string when the input contains no pinyin letters.
pub fn normalize_pinyin(input: &str) -> String {
    let mut normalized = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            'ü' | 'Ü' => normalized.push('v'),
            ch if ch.is_ascii_alphabetic() => normalized.push(ch.to_ascii_lowercase()),
            _ => {}
        }
    }
    normalized
}

/// Monotonic natural-log frequency weight used as a recall score.
///
/// `0` frequency maps to `0.0`; higher frequencies grow logarithmically so
/// very common words do not completely drown out medium-frequency entries.
pub fn frequency_score(frequency: u32) -> f32 {
    if frequency == 0 {
        0.0
    } else {
        (1.0 + frequency as f32).ln()
    }
}

/// Lexicon domain bit mask used for domain filtering (Appendix A.1.2
/// `WordEntry::domain`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LexiconDomain(u16);

impl LexiconDomain {
    /// No domain bits (unspecified; matches any filter in [`matches`]).
    pub const NONE: Self = Self(0);
    /// General-purpose vocabulary.
    pub const GENERAL: Self = Self(1 << 0);
    /// Chat / messaging vocabulary.
    pub const CHAT: Self = Self(1 << 1);
    /// Search query vocabulary.
    pub const SEARCH: Self = Self(1 << 2);
    /// Technology and engineering vocabulary.
    pub const TECH: Self = Self(1 << 3);
    /// Programming / command-line vocabulary.
    pub const CODE: Self = Self(1 << 4);
    /// Address and location vocabulary.
    pub const ADDRESS: Self = Self(1 << 5);
    /// All known domains.
    pub const ALL: Self = Self(0x3f);

    /// Raw bit representation.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// `true` when no domain bit is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Union of two domain masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `true` when every bit of `other` is present in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// `true` when the two masks share at least one bit.
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Domain filter matching: an empty entry domain (unspecified) or an
    /// empty query filter matches everything; otherwise the masks must
    /// intersect.
    pub const fn matches(self, entry_domain: Self) -> bool {
        self.0 == 0 || entry_domain.0 == 0 || self.intersects(entry_domain)
    }
}

impl std::ops::BitOr for LexiconDomain {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// Entry flags (Appendix A.1.2 `WordEntry::flags`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LexiconFlags(u16);

impl LexiconFlags {
    /// No flags.
    pub const NONE: Self = Self(0);
    /// Entry has more than one distinct reading (polyphone).
    pub const POLYPHONE: Self = Self(1 << 0);
    /// Latin / mixed-script entry.
    pub const ENGLISH: Self = Self(1 << 1);
    /// Proper noun or brand.
    pub const PROPER_NOUN: Self = Self(1 << 2);
    /// Abbreviation / acronym.
    pub const ABBREVIATION: Self = Self(1 << 3);

    /// Raw bit representation.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// `true` when every bit of `flag` is set.
    pub const fn has(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Union of two flag masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `self` with `flag` added.
    pub const fn with(self, flag: Self) -> Self {
        self.union(flag)
    }
}

impl std::ops::BitOr for LexiconFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// Why a lexicon write was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LexiconError {
    /// Word is empty, contains whitespace-only text, control characters or
    /// exceeds [`MAX_WORD_SCALARS`].
    InvalidWord,
    /// Reading is empty, has invalid syllables, too many syllables or too
    /// many/duplicate readings.
    InvalidReading,
    /// The bounded store is full.
    Limit,
    /// Entry or word was not found.
    NotFound,
}

impl fmt::Display for LexiconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWord => f.write_str("invalid lexicon word"),
            Self::InvalidReading => f.write_str("invalid lexicon reading"),
            Self::Limit => f.write_str("lexicon entry limit reached"),
            Self::NotFound => f.write_str("lexicon entry not found"),
        }
    }
}

impl std::error::Error for LexiconError {}

/// Which query matched an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LexiconMatchKind {
    /// Exact full-pinyin match (all syllables concatenated).
    ExactPinyin,
    /// Full-pinyin prefix match.
    PrefixPinyin,
    /// Syllable-initials match / prefix.
    Initials,
    /// Text prefix match.
    PrefixText,
    /// Exact word match.
    ExactWord,
}

impl LexiconMatchKind {
    /// Stable label used by telemetry.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExactPinyin => "exact_pinyin",
            Self::PrefixPinyin => "prefix_pinyin",
            Self::Initials => "initials",
            Self::PrefixText => "prefix_text",
            Self::ExactWord => "exact_word",
        }
    }
}

/// Which store produced a hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LexiconOrigin {
    /// Read-only public dictionary resource.
    Public,
    /// Personal user lexicon (independent of the public resource).
    User,
}

impl LexiconOrigin {
    /// Stable label used by telemetry.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::User => "user",
        }
    }
}

/// One dictionary word with its readings and frequency metadata.
///
/// Readings are normalized on construction: each syllable is lowercased and
/// stripped of tone digits/separators through [`normalize_pinyin`]. Multiple
/// distinct readings model polyphone words (for example 重庆:
/// `[["chong", "qing"], ["zhong", "qing"]]`).
#[derive(Clone, PartialEq, Eq)]
pub struct LexiconEntry {
    /// Display word text.
    pub word: String,
    /// One or more syllable readings; the first is canonical.
    pub readings: Vec<Vec<String>>,
    /// Public frequency or user confirmation count.
    pub frequency: u32,
    /// Domain mask for filtering.
    pub domain: LexiconDomain,
    /// Entry flags.
    pub flags: LexiconFlags,
}

impl LexiconEntry {
    /// Builds a single-reading entry.
    pub fn new(word: impl Into<String>, syllables: Vec<String>, frequency: u32) -> Self {
        Self::with_readings(word, vec![syllables], frequency)
    }

    /// Builds an entry with one or more readings.
    pub fn with_readings(
        word: impl Into<String>,
        readings: Vec<Vec<String>>,
        frequency: u32,
    ) -> Self {
        let mut normalized: Vec<Vec<String>> = Vec::new();
        for reading in readings {
            let normalized_reading: Vec<String> = reading
                .into_iter()
                .map(|syllable| normalize_pinyin(&syllable))
                .collect();
            if !normalized.contains(&normalized_reading) {
                normalized.push(normalized_reading);
            }
        }
        let mut entry = Self {
            word: word.into(),
            readings: normalized,
            frequency,
            domain: LexiconDomain::GENERAL,
            flags: LexiconFlags::NONE,
        };
        entry.refresh_flags();
        entry
    }

    /// Sets the domain mask.
    pub fn with_domain(mut self, domain: LexiconDomain) -> Self {
        self.domain = domain;
        self
    }

    /// Adds flags to the entry and refreshes the polyphone flag.
    pub fn with_flags(mut self, flags: LexiconFlags) -> Self {
        self.flags = self.flags.union(flags);
        self.refresh_flags();
        self
    }

    /// Recomputes the derived [`LexiconFlags::POLYPHONE`] flag.
    pub fn refresh_flags(&mut self) {
        if self.readings.len() > 1 {
            self.flags = self.flags.with(LexiconFlags::POLYPHONE);
        }
    }

    /// Canonical reading (first reading), or an empty slice if invalid.
    pub fn primary_reading(&self) -> &[String] {
        self.readings.first().map(Vec::as_slice).unwrap_or(&[])
    }

    /// Number of syllables in the canonical reading.
    pub fn syllable_count(&self) -> usize {
        self.primary_reading().len()
    }

    /// Number of stored readings.
    pub fn reading_count(&self) -> usize {
        self.readings.len()
    }

    /// `true` when the entry has multiple distinct readings.
    pub fn is_polyphone(&self) -> bool {
        self.flags.has(LexiconFlags::POLYPHONE)
    }

    /// Canonical full pinyin (concatenated normalized syllables).
    pub fn full_pinyin(&self) -> String {
        self.primary_reading().concat()
    }

    /// Canonical syllable initials (first ASCII letter of each syllable).
    pub fn initials(&self) -> String {
        self.primary_reading()
            .iter()
            .filter_map(|syllable| syllable.chars().next())
            .collect()
    }

    /// All distinct full-pinyin forms across all readings.
    pub fn all_full_pinyins(&self) -> Vec<String> {
        let mut out = Vec::new();
        for reading in &self.readings {
            let full: String = reading.concat();
            if !full.is_empty() && !out.contains(&full) {
                out.push(full);
            }
        }
        out
    }

    /// All distinct initials forms across all readings.
    pub fn all_initials(&self) -> Vec<String> {
        let mut out = Vec::new();
        for reading in &self.readings {
            let initials: String = reading
                .iter()
                .filter_map(|syllable| syllable.chars().next())
                .collect();
            if !initials.is_empty() && !out.contains(&initials) {
                out.push(initials);
            }
        }
        out
    }

    /// Validates word length, readings and syllable shape.
    pub fn validate(&self) -> Result<(), LexiconError> {
        if self.word.is_empty()
            || self.word.chars().all(|ch| ch.is_whitespace())
            || self.word.chars().count() > MAX_WORD_SCALARS
            || self.word.chars().any(|ch| ch.is_control())
        {
            return Err(LexiconError::InvalidWord);
        }
        if self.readings.is_empty() || self.readings.len() > MAX_READINGS_PER_ENTRY {
            return Err(LexiconError::InvalidReading);
        }
        for (index, reading) in self.readings.iter().enumerate() {
            if reading.is_empty() || reading.len() > MAX_SYLLABLES_PER_WORD {
                return Err(LexiconError::InvalidReading);
            }
            for syllable in reading {
                let count = syllable.chars().count();
                if count == 0
                    || count > MAX_SYLLABLE_SCALARS
                    || !syllable.chars().all(|ch| ch.is_ascii_lowercase())
                {
                    return Err(LexiconError::InvalidReading);
                }
            }
            if self.readings[..index].contains(reading) {
                return Err(LexiconError::InvalidReading);
            }
        }
        Ok(())
    }
}

impl fmt::Debug for LexiconEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LexiconEntry")
            .field("word_len", &self.word.chars().count())
            .field("reading_count", &self.reading_count())
            .field("syllable_count", &self.syllable_count())
            .field("frequency", &self.frequency)
            .field("domain", &self.domain)
            .field("flags", &self.flags)
            .finish()
    }
}

/// One ranked lexicon hit returned by a lookup.
#[derive(Clone, Debug, PartialEq)]
pub struct LexiconHit {
    /// Matched entry.
    pub entry: LexiconEntry,
    /// Which query produced the match.
    pub kind: LexiconMatchKind,
    /// Which store produced the match.
    pub origin: LexiconOrigin,
    /// Recall score derived from frequency (and the user-word boost).
    pub score: f32,
}

impl LexiconHit {
    /// Matched word text.
    pub fn word(&self) -> &str {
        &self.entry.word
    }

    /// Entry frequency.
    pub const fn frequency(&self) -> u32 {
        self.entry.frequency
    }
}

fn hit_score(frequency: u32, origin: LexiconOrigin) -> f32 {
    let base = frequency_score(frequency);
    match origin {
        LexiconOrigin::Public => base,
        LexiconOrigin::User => base * USER_WORD_BOOST,
    }
}

fn clamp_limit(limit: usize) -> usize {
    limit.min(MAX_QUERY_LIMIT)
}

fn kind_rank(kind: LexiconMatchKind) -> u8 {
    match kind {
        LexiconMatchKind::ExactPinyin => 0,
        LexiconMatchKind::ExactWord => 0,
        LexiconMatchKind::PrefixPinyin => 1,
        LexiconMatchKind::Initials => 2,
        LexiconMatchKind::PrefixText => 3,
    }
}

fn origin_rank(origin: LexiconOrigin) -> u8 {
    match origin {
        LexiconOrigin::Public => 0,
        LexiconOrigin::User => 1,
    }
}

fn finalize_hits(mut hits: Vec<LexiconHit>, limit: usize) -> Vec<LexiconHit> {
    let limit = clamp_limit(limit);
    if limit == 0 || hits.is_empty() {
        return Vec::new();
    }
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.entry.frequency.cmp(&a.entry.frequency))
            .then_with(|| kind_rank(a.kind).cmp(&kind_rank(b.kind)))
            .then_with(|| a.entry.word.cmp(&b.entry.word))
            .then_with(|| a.entry.readings.cmp(&b.entry.readings))
            .then_with(|| origin_rank(a.origin).cmp(&origin_rank(b.origin)))
    });
    let mut deduped: Vec<LexiconHit> = Vec::with_capacity(hits.len());
    for hit in hits {
        let duplicate = deduped.iter().any(|existing| {
            existing.origin == hit.origin
                && existing.entry.word == hit.entry.word
                && existing.entry.primary_reading() == hit.entry.primary_reading()
        });
        if !duplicate {
            deduped.push(hit);
        }
        if deduped.len() >= limit {
            break;
        }
    }
    deduped
}

/// Query surface of a lexicon index (Appendix A.1.2).
///
/// All lookups are bounded by `limit` (clamped to [`MAX_QUERY_LIMIT`]) and
/// ranked by score, frequency, match kind and text so results are
/// deterministic across platforms.
pub trait LexiconIndex {
    /// Number of indexed entries.
    fn entry_count(&self) -> usize;

    /// `true` when the index holds no entries.
    fn is_empty(&self) -> bool {
        self.entry_count() == 0
    }

    /// Exact full-pinyin lookup.
    fn lookup_exact_pinyin(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit>;

    /// Full-pinyin prefix lookup.
    fn lookup_prefix_pinyin(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit>;

    /// Syllable-initials lookup / prefix.
    fn lookup_initials(
        &self,
        initials: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit>;

    /// Word text prefix lookup.
    fn lookup_text_prefix(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit>;

    /// Exact word lookup.
    fn lookup_exact_word(&self, word: &str, domain: LexiconDomain, limit: usize)
        -> Vec<LexiconHit>;
}

/// In-memory dictionary index implementing the Appendix A.1.2 query surface.
///
/// The index is built once from validated entries and supports incremental
/// insertion plus word removal (which rebuilds the index). It never performs
/// runtime SQLite queries.
#[derive(Clone, Debug, Default)]
pub struct InMemoryLexicon {
    entries: Vec<LexiconEntry>,
    exact_pinyin: HashMap<String, Vec<usize>>,
    prefix_pinyin: HashMap<String, Vec<usize>>,
    initials: HashMap<String, Vec<usize>>,
    exact_text: HashMap<String, Vec<usize>>,
    text_prefix: HashMap<String, Vec<usize>>,
}

impl InMemoryLexicon {
    /// Creates an empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds an index from entries, failing on the first invalid entry.
    pub fn from_entries<I>(entries: I) -> Result<Self, LexiconError>
    where
        I: IntoIterator<Item = LexiconEntry>,
    {
        let mut lexicon = Self::new();
        for entry in entries {
            lexicon.insert(entry)?;
        }
        Ok(lexicon)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when no entries are indexed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read-only view of all entries in insertion order.
    pub fn entries(&self) -> &[LexiconEntry] {
        &self.entries
    }

    /// `true` when an entry with exactly `word` is present.
    pub fn contains_word(&self, word: &str) -> bool {
        self.exact_text.contains_key(word)
    }

    /// Inserts or merges an entry.
    ///
    /// Re-inserting the same word with the same readings merges metadata
    /// (maximum frequency, union of domain and flags) instead of creating a
    /// duplicate. Different readings for the same word are kept as distinct
    /// polyphone entries.
    pub fn insert(&mut self, entry: LexiconEntry) -> Result<(), LexiconError> {
        entry.validate()?;
        let same_indices: Vec<usize> = self
            .exact_text
            .get(&entry.word)
            .cloned()
            .unwrap_or_default();
        for idx in same_indices {
            let existing = &mut self.entries[idx];
            if existing.readings == entry.readings {
                existing.frequency = existing.frequency.max(entry.frequency);
                existing.domain = existing.domain.union(entry.domain);
                existing.flags = existing.flags.union(entry.flags);
                existing.refresh_flags();
                return Ok(());
            }
        }
        if self.entries.len() >= MAX_LEXICON_ENTRIES {
            return Err(LexiconError::Limit);
        }
        let idx = self.entries.len();
        self.index_entry(idx, &entry);
        self.entries.push(entry);
        Ok(())
    }

    /// Removes every entry whose word equals `word` and returns the count.
    pub fn remove_word(&mut self, word: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.word != word);
        let removed = before - self.entries.len();
        if removed > 0 {
            self.rebuild_index();
        }
        removed
    }

    /// Removes all entries and clears every index map.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.clear_index();
    }

    fn clear_index(&mut self) {
        self.exact_pinyin.clear();
        self.prefix_pinyin.clear();
        self.initials.clear();
        self.exact_text.clear();
        self.text_prefix.clear();
    }

    fn rebuild_index(&mut self) {
        let entries = std::mem::take(&mut self.entries);
        self.clear_index();
        for (idx, entry) in entries.iter().enumerate() {
            self.index_entry(idx, entry);
        }
        self.entries = entries;
    }

    fn push_index(map: &mut HashMap<String, Vec<usize>>, key: String, idx: usize) {
        let bucket = map.entry(key).or_default();
        if !bucket.contains(&idx) {
            bucket.push(idx);
        }
    }

    fn index_prefixes(
        map: &mut HashMap<String, Vec<usize>>,
        value: &str,
        max_chars: usize,
        idx: usize,
    ) {
        let mut char_count = 0usize;
        for (byte_index, ch) in value.char_indices() {
            char_count += 1;
            if char_count > max_chars {
                break;
            }
            let end = byte_index + ch.len_utf8();
            Self::push_index(map, value[..end].to_owned(), idx);
        }
    }

    fn index_entry(&mut self, idx: usize, entry: &LexiconEntry) {
        for full in entry.all_full_pinyins() {
            Self::push_index(&mut self.exact_pinyin, full.clone(), idx);
            Self::index_prefixes(
                &mut self.prefix_pinyin,
                &full,
                MAX_INDEX_PREFIX_SCALARS,
                idx,
            );
        }
        for initials in entry.all_initials() {
            Self::index_prefixes(&mut self.initials, &initials, MAX_INDEX_PREFIX_SCALARS, idx);
        }
        Self::push_index(&mut self.exact_text, entry.word.clone(), idx);
        Self::index_prefixes(&mut self.text_prefix, &entry.word, MAX_WORD_SCALARS, idx);
    }

    fn hits_for(
        &self,
        indices: Option<&Vec<usize>>,
        kind: LexiconMatchKind,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        let Some(indices) = indices else {
            return Vec::new();
        };
        let mut hits = Vec::with_capacity(indices.len());
        for &idx in indices {
            let entry = &self.entries[idx];
            if !domain.matches(entry.domain) {
                continue;
            }
            hits.push(LexiconHit {
                entry: entry.clone(),
                kind,
                origin,
                score: hit_score(entry.frequency, origin),
            });
        }
        finalize_hits(hits, limit)
    }

    fn lookup_exact_pinyin_as(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        let key = normalize_pinyin(pinyin);
        if key.is_empty() {
            return Vec::new();
        }
        self.hits_for(
            self.exact_pinyin.get(&key),
            LexiconMatchKind::ExactPinyin,
            domain,
            limit,
            origin,
        )
    }

    fn lookup_prefix_pinyin_as(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        let key = normalize_pinyin(prefix);
        if key.is_empty() {
            return Vec::new();
        }
        self.hits_for(
            self.prefix_pinyin.get(&key),
            LexiconMatchKind::PrefixPinyin,
            domain,
            limit,
            origin,
        )
    }

    fn lookup_initials_as(
        &self,
        initials: &str,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        let key = normalize_pinyin(initials);
        if key.is_empty() {
            return Vec::new();
        }
        self.hits_for(
            self.initials.get(&key),
            LexiconMatchKind::Initials,
            domain,
            limit,
            origin,
        )
    }

    fn lookup_text_prefix_as(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        if prefix.is_empty() {
            return Vec::new();
        }
        self.hits_for(
            self.text_prefix.get(prefix),
            LexiconMatchKind::PrefixText,
            domain,
            limit,
            origin,
        )
    }

    fn lookup_exact_word_as(
        &self,
        word: &str,
        domain: LexiconDomain,
        limit: usize,
        origin: LexiconOrigin,
    ) -> Vec<LexiconHit> {
        if word.is_empty() {
            return Vec::new();
        }
        self.hits_for(
            self.exact_text.get(word),
            LexiconMatchKind::ExactWord,
            domain,
            limit,
            origin,
        )
    }
}

impl LexiconIndex for InMemoryLexicon {
    fn entry_count(&self) -> usize {
        self.entries.len()
    }

    fn lookup_exact_pinyin(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.lookup_exact_pinyin_as(pinyin, domain, limit, LexiconOrigin::Public)
    }

    fn lookup_prefix_pinyin(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.lookup_prefix_pinyin_as(prefix, domain, limit, LexiconOrigin::Public)
    }

    fn lookup_initials(
        &self,
        initials: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.lookup_initials_as(initials, domain, limit, LexiconOrigin::Public)
    }

    fn lookup_text_prefix(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.lookup_text_prefix_as(prefix, domain, limit, LexiconOrigin::Public)
    }

    fn lookup_exact_word(
        &self,
        word: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.lookup_exact_word_as(word, domain, limit, LexiconOrigin::Public)
    }
}

/// Bounded user lexicon kept separate from the read-only public dictionary
/// (plan §9; personal words never modify the public resource).
#[derive(Clone, Debug, Default)]
pub struct UserLexicon {
    index: InMemoryLexicon,
}

impl UserLexicon {
    /// Creates an empty user lexicon.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored user words.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// `true` when no user words are stored.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Read-only view of user entries.
    pub fn entries(&self) -> &[LexiconEntry] {
        self.index.entries()
    }

    /// Inserts a user word (merging identical word + readings).
    pub fn insert(&mut self, entry: LexiconEntry) -> Result<(), LexiconError> {
        entry.validate()?;
        let exists = self
            .index
            .entries
            .iter()
            .any(|existing| existing.word == entry.word && existing.readings == entry.readings);
        if !exists && self.index.entries.len() >= MAX_USER_ENTRIES {
            return Err(LexiconError::Limit);
        }
        self.index.insert(entry)
    }

    /// Records one reliable user confirmation of `word` with `syllables`.
    ///
    /// Increments the confirmation frequency for an existing word or inserts
    /// it with frequency `1`, returning the new frequency.
    pub fn confirm(&mut self, word: &str, syllables: Vec<String>) -> Result<u32, LexiconError> {
        let candidate = LexiconEntry::new(word, syllables, 1);
        candidate.validate()?;
        if let Some(existing) = self
            .index
            .entries
            .iter_mut()
            .find(|entry| entry.word == candidate.word && entry.readings == candidate.readings)
        {
            existing.frequency = existing.frequency.saturating_add(1);
            return Ok(existing.frequency);
        }
        if self.index.entries.len() >= MAX_USER_ENTRIES {
            return Err(LexiconError::Limit);
        }
        let frequency = candidate.frequency;
        self.index.insert(candidate)?;
        Ok(frequency)
    }

    /// Removes every entry for `word`, returning how many were removed.
    pub fn remove_word(&mut self, word: &str) -> usize {
        self.index.remove_word(word)
    }

    /// Removes all user words.
    pub fn clear(&mut self) {
        self.index.clear();
    }

    /// Exact user-word lookup.
    pub fn lookup_exact_word(
        &self,
        word: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_exact_word_as(word, domain, limit, LexiconOrigin::User)
    }
}

impl LexiconIndex for UserLexicon {
    fn entry_count(&self) -> usize {
        self.index.entry_count()
    }

    fn lookup_exact_pinyin(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_exact_pinyin_as(pinyin, domain, limit, LexiconOrigin::User)
    }

    fn lookup_prefix_pinyin(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_prefix_pinyin_as(prefix, domain, limit, LexiconOrigin::User)
    }

    fn lookup_initials(
        &self,
        initials: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_initials_as(initials, domain, limit, LexiconOrigin::User)
    }

    fn lookup_text_prefix(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_text_prefix_as(prefix, domain, limit, LexiconOrigin::User)
    }

    fn lookup_exact_word(
        &self,
        word: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> Vec<LexiconHit> {
        self.index
            .lookup_exact_word_as(word, domain, limit, LexiconOrigin::User)
    }
}

/// Result of a combined public + user lexicon query.
#[derive(Clone, Debug, PartialEq)]
pub struct LexiconQueryResult {
    /// Ranked hits after merging and deduplication.
    pub hits: Vec<LexiconHit>,
    /// `true` when the public dictionary resource was loaded.
    pub public_resource_available: bool,
    /// `true` when the query ran while the public resource was missing.
    pub degraded: bool,
    /// Normalized original input, always safe to surface as the raw candidate
    /// (plan §4.1 raw-pinyin preservation, §6 missing-resource fallback).
    pub raw_fallback: String,
}

impl LexiconQueryResult {
    /// Number of returned hits.
    pub fn len(&self) -> usize {
        self.hits.len()
    }

    /// `true` when no hits were found.
    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// `true` when the public resource is missing and no hits were found, so
    /// the caller must fall back to [`raw_fallback`](Self::raw_fallback).
    pub fn fallback_used(&self) -> bool {
        self.degraded && self.hits.is_empty()
    }
}

/// Public + user lexicon facade with safe missing-resource fallback.
///
/// A [`Lexicon`] created without a public dictionary (`None`) is the
/// "resource missing" state: every query still succeeds, user words remain
/// searchable and `raw_fallback` always carries the normalized input.
#[derive(Clone, Debug, Default)]
pub struct Lexicon {
    public: Option<InMemoryLexicon>,
    user: UserLexicon,
}

impl Lexicon {
    /// Creates a lexicon with no public resource loaded (safe degraded state).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a lexicon with a loaded public dictionary.
    pub fn with_public(public: InMemoryLexicon) -> Self {
        Self {
            public: Some(public),
            user: UserLexicon::new(),
        }
    }

    /// Creates a lexicon from explicit public and user parts.
    pub fn with_parts(public: Option<InMemoryLexicon>, user: UserLexicon) -> Self {
        Self { public, user }
    }

    /// `true` when the public dictionary resource is loaded.
    pub fn public_loaded(&self) -> bool {
        self.public.is_some()
    }

    /// Read-only view of the public dictionary, if loaded.
    pub fn public(&self) -> Option<&InMemoryLexicon> {
        self.public.as_ref()
    }

    /// Loads (or replaces) the public dictionary resource.
    pub fn set_public(&mut self, public: InMemoryLexicon) {
        self.public = Some(public);
    }

    /// Drops the public dictionary resource (missing-resource simulation).
    pub fn clear_public(&mut self) {
        self.public = None;
    }

    /// Read-only view of the user lexicon.
    pub fn user(&self) -> &UserLexicon {
        &self.user
    }

    /// Mutable view of the user lexicon.
    pub fn user_mut(&mut self) -> &mut UserLexicon {
        &mut self.user
    }

    /// Inserts a public entry, initializing the public store eagerly.
    pub fn insert_public(&mut self, entry: LexiconEntry) -> Result<(), LexiconError> {
        let public = self.public.get_or_insert_with(InMemoryLexicon::new);
        public.insert(entry)
    }

    fn finalize_query(
        &self,
        hits: Vec<LexiconHit>,
        limit: usize,
        raw_fallback: String,
    ) -> LexiconQueryResult {
        let public_resource_available = self.public.is_some();
        LexiconQueryResult {
            hits: finalize_hits(hits, limit),
            public_resource_available,
            degraded: !public_resource_available,
            raw_fallback,
        }
    }

    fn collect_pinyin_hits(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
        exact: bool,
        prefix: bool,
    ) -> Vec<LexiconHit> {
        let key = normalize_pinyin(pinyin);
        if key.is_empty() || (!exact && !prefix) {
            return Vec::new();
        }
        let mut hits = Vec::new();
        if let Some(public) = &self.public {
            if exact {
                hits.extend(public.lookup_exact_pinyin_as(
                    &key,
                    domain,
                    limit,
                    LexiconOrigin::Public,
                ));
            }
            if prefix {
                hits.extend(public.lookup_prefix_pinyin_as(
                    &key,
                    domain,
                    limit,
                    LexiconOrigin::Public,
                ));
            }
        }
        if exact {
            hits.extend(self.user.index.lookup_exact_pinyin_as(
                &key,
                domain,
                limit,
                LexiconOrigin::User,
            ));
        }
        if prefix {
            hits.extend(self.user.index.lookup_prefix_pinyin_as(
                &key,
                domain,
                limit,
                LexiconOrigin::User,
            ));
        }
        hits
    }

    /// Exact full-pinyin query across public and user lexicons.
    pub fn query_exact_pinyin(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = normalize_pinyin(pinyin);
        let hits = self.collect_pinyin_hits(&raw, domain, limit, true, false);
        self.finalize_query(hits, limit, raw)
    }

    /// Full-pinyin prefix query across public and user lexicons.
    pub fn query_prefix_pinyin(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = normalize_pinyin(prefix);
        let hits = self.collect_pinyin_hits(&raw, domain, limit, false, true);
        self.finalize_query(hits, limit, raw)
    }

    /// Main pinyin entry point: exact and prefix matches merged and ranked.
    pub fn query_pinyin(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = normalize_pinyin(pinyin);
        let hits = self.collect_pinyin_hits(&raw, domain, limit, true, true);
        self.finalize_query(hits, limit, raw)
    }

    /// Syllable-initials query across public and user lexicons.
    pub fn query_initials(
        &self,
        initials: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = normalize_pinyin(initials);
        let mut hits = Vec::new();
        if let Some(public) = &self.public {
            hits.extend(public.lookup_initials_as(&raw, domain, limit, LexiconOrigin::Public));
        }
        hits.extend(
            self.user
                .index
                .lookup_initials_as(&raw, domain, limit, LexiconOrigin::User),
        );
        self.finalize_query(hits, limit, raw)
    }

    /// Word text prefix query across public and user lexicons.
    pub fn query_text_prefix(
        &self,
        prefix: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = prefix.to_owned();
        if prefix.is_empty() {
            return self.finalize_query(Vec::new(), limit, raw);
        }
        let mut hits = Vec::new();
        if let Some(public) = &self.public {
            hits.extend(public.lookup_text_prefix_as(prefix, domain, limit, LexiconOrigin::Public));
        }
        hits.extend(self.user.index.lookup_text_prefix_as(
            prefix,
            domain,
            limit,
            LexiconOrigin::User,
        ));
        self.finalize_query(hits, limit, raw)
    }

    /// Exact word query across public and user lexicons.
    pub fn query_exact_word(
        &self,
        word: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = word.to_owned();
        if word.is_empty() {
            return self.finalize_query(Vec::new(), limit, raw);
        }
        let mut hits = Vec::new();
        if let Some(public) = &self.public {
            hits.extend(public.lookup_exact_word_as(word, domain, limit, LexiconOrigin::Public));
        }
        hits.extend(
            self.user
                .index
                .lookup_exact_word_as(word, domain, limit, LexiconOrigin::User),
        );
        self.finalize_query(hits, limit, raw)
    }

    /// User-word query entry point: exact and prefix pinyin matches from the
    /// user lexicon only (works even when the public resource is missing).
    pub fn query_user_words(
        &self,
        pinyin: &str,
        domain: LexiconDomain,
        limit: usize,
    ) -> LexiconQueryResult {
        let raw = normalize_pinyin(pinyin);
        if raw.is_empty() {
            return self.finalize_query(Vec::new(), limit, raw);
        }
        let mut hits =
            self.user
                .index
                .lookup_exact_pinyin_as(&raw, domain, limit, LexiconOrigin::User);
        hits.extend(self.user.index.lookup_prefix_pinyin_as(
            &raw,
            domain,
            limit,
            LexiconOrigin::User,
        ));
        self.finalize_query(hits, limit, raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(word: &str, syllables: &[&str], frequency: u32) -> LexiconEntry {
        LexiconEntry::new(
            word,
            syllables.iter().map(|s| (*s).to_owned()).collect(),
            frequency,
        )
    }

    fn sample_lexicon() -> InMemoryLexicon {
        InMemoryLexicon::from_entries(vec![
            entry("中文", &["zhong", "wen"], 900)
                .with_domain(LexiconDomain::GENERAL)
                .with_flags(LexiconFlags::ENGLISH),
            entry("中国", &["zhong", "guo"], 1200).with_domain(LexiconDomain::GENERAL),
            entry("中", &["zhong"], 5000).with_domain(LexiconDomain::GENERAL),
            entry("Docker", &["docker"], 300)
                .with_domain(LexiconDomain::TECH)
                .with_flags(LexiconFlags::ENGLISH | LexiconFlags::PROPER_NOUN),
        ])
        .expect("sample lexicon entries are valid")
    }

    #[test]
    fn normalize_pinyin_strips_digits_separators_and_maps_umlaut() {
        assert_eq!(normalize_pinyin("  Zhong-Wen1 "), "zhongwen");
        assert_eq!(normalize_pinyin("lü4'se4"), "lvse");
        assert_eq!(normalize_pinyin("123-'. "), "");
    }

    #[test]
    fn frequency_score_is_monotonic_and_zero_for_zero() {
        assert_eq!(frequency_score(0), 0.0);
        assert!(frequency_score(1) > 0.0);
        assert!(frequency_score(100) > frequency_score(10));
        assert!(frequency_score(u32::MAX) > frequency_score(1_000));
    }

    #[test]
    fn entry_normalizes_readings_and_validates_shape() {
        let entry = LexiconEntry::new("中文", vec!["Zhong1".into(), " Wen ".into()], 10);
        assert_eq!(
            entry.primary_reading(),
            &["zhong".to_owned(), "wen".to_owned()]
        );
        assert_eq!(entry.full_pinyin(), "zhongwen");
        assert_eq!(entry.initials(), "zw");
        assert_eq!(entry.syllable_count(), 2);
        assert!(entry.validate().is_ok());

        assert_eq!(
            LexiconEntry::new("", vec!["zhong".into()], 1).validate(),
            Err(LexiconError::InvalidWord)
        );
        assert_eq!(
            LexiconEntry::new("word", vec!["zhongtoolong".into()], 1).validate(),
            Err(LexiconError::InvalidReading)
        );
        assert_eq!(
            LexiconEntry::new("word", vec!["123".into()], 1).validate(),
            Err(LexiconError::InvalidReading)
        );
        assert_eq!(
            LexiconEntry::new("word", Vec::new(), 1).validate(),
            Err(LexiconError::InvalidReading)
        );
        let too_long = "a".repeat(MAX_WORD_SCALARS + 1);
        assert_eq!(
            LexiconEntry::new(too_long, vec!["a".into()], 1).validate(),
            Err(LexiconError::InvalidWord)
        );
    }

    #[test]
    fn polyphone_entries_index_all_readings() {
        let entry = LexiconEntry::with_readings(
            "重庆",
            vec![
                vec!["chong".into(), "qing".into()],
                vec!["zhong".into(), "qing".into()],
            ],
            800,
        );
        assert!(entry.is_polyphone());
        assert_eq!(entry.reading_count(), 2);
        assert_eq!(entry.full_pinyin(), "chongqing");

        let lexicon = InMemoryLexicon::from_entries(vec![entry]).unwrap();
        let chong = lexicon.lookup_exact_pinyin("chongqing", LexiconDomain::ALL, 8);
        assert_eq!(chong.len(), 1);
        assert_eq!(chong[0].word(), "重庆");
        let zhong = lexicon.lookup_exact_pinyin("zhongqing", LexiconDomain::ALL, 8);
        assert_eq!(zhong.len(), 1);
        assert_eq!(zhong[0].word(), "重庆");
    }

    #[test]
    fn exact_and_prefix_pinyin_queries_are_ranked_by_frequency() {
        let lexicon = sample_lexicon();
        let exact = lexicon.lookup_exact_pinyin("zhong", LexiconDomain::ALL, 8);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].word(), "中");
        assert_eq!(exact[0].kind, LexiconMatchKind::ExactPinyin);

        let prefix = lexicon.lookup_prefix_pinyin("zhong", LexiconDomain::ALL, 8);
        let words: Vec<&str> = prefix.iter().map(LexiconHit::word).collect();
        assert_eq!(words, vec!["中", "中国", "中文"]);

        let full = lexicon.lookup_exact_pinyin("zhongwen", LexiconDomain::ALL, 8);
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].word(), "中文");
    }

    #[test]
    fn initials_and_text_prefix_queries_work() {
        let lexicon = sample_lexicon();
        let initials = lexicon.lookup_initials("zw", LexiconDomain::ALL, 8);
        let words: Vec<&str> = initials.iter().map(LexiconHit::word).collect();
        assert_eq!(words, vec!["中文"]);
        assert_eq!(initials[0].kind, LexiconMatchKind::Initials);

        let text = lexicon.lookup_text_prefix("中", LexiconDomain::ALL, 8);
        assert_eq!(text.len(), 3);
        assert!(text.iter().all(|hit| hit.word().starts_with('中')));

        assert!(lexicon
            .lookup_text_prefix("", LexiconDomain::ALL, 8)
            .is_empty());
        assert!(lexicon
            .lookup_prefix_pinyin("", LexiconDomain::ALL, 8)
            .is_empty());
    }

    #[test]
    fn domain_filter_and_mixed_script_entry() {
        let lexicon = sample_lexicon();
        let docker = lexicon.lookup_exact_pinyin("docker", LexiconDomain::ALL, 8);
        assert_eq!(docker.len(), 1);
        assert_eq!(docker[0].word(), "Docker");
        assert!(docker[0].entry.flags.has(LexiconFlags::PROPER_NOUN));

        let chat = lexicon.lookup_exact_pinyin("docker", LexiconDomain::CHAT, 8);
        assert!(chat.is_empty(), "TECH entry must not match CHAT filter");
        let tech = lexicon.lookup_exact_pinyin("docker", LexiconDomain::TECH, 8);
        assert_eq!(tech.len(), 1);

        let general = lexicon.lookup_exact_pinyin("zhongwen", LexiconDomain::TECH, 8);
        assert!(
            general.is_empty(),
            "GENERAL entry must not match an unrelated TECH filter"
        );
        let unspecified = lexicon.lookup_exact_pinyin("zhongwen", LexiconDomain::NONE, 8);
        assert_eq!(unspecified.len(), 1);
    }

    #[test]
    fn insert_merges_metadata_and_remove_rebuilds_index() {
        let mut lexicon = InMemoryLexicon::new();
        lexicon
            .insert(entry("词", &["ci"], 10).with_domain(LexiconDomain::GENERAL))
            .unwrap();
        lexicon
            .insert(entry("词", &["ci"], 50).with_domain(LexiconDomain::TECH))
            .unwrap();
        assert_eq!(lexicon.len(), 1);
        let entry = &lexicon.entries()[0];
        assert_eq!(entry.frequency, 50);
        assert_eq!(
            entry.domain,
            LexiconDomain::GENERAL.union(LexiconDomain::TECH)
        );

        assert_eq!(lexicon.remove_word("词"), 1);
        assert!(lexicon.is_empty());
        assert!(lexicon
            .lookup_exact_pinyin("ci", LexiconDomain::ALL, 8)
            .is_empty());
        assert!(!lexicon.contains_word("词"));
    }

    #[test]
    fn limit_is_clamped_and_zero_limit_returns_nothing() {
        let lexicon = sample_lexicon();
        let hits = lexicon.lookup_prefix_pinyin("zhong", LexiconDomain::ALL, 1);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].word(), "中");
        assert!(lexicon
            .lookup_prefix_pinyin("zhong", LexiconDomain::ALL, 0)
            .is_empty());

        let mut big = InMemoryLexicon::new();
        for index in 0..(MAX_QUERY_LIMIT + 10) {
            big.insert(entry(
                &format!("词{index}"),
                &["ci"],
                (MAX_QUERY_LIMIT - index.min(MAX_QUERY_LIMIT)) as u32,
            ))
            .unwrap();
        }
        let hits = big.lookup_exact_pinyin("ci", LexiconDomain::ALL, usize::MAX);
        assert_eq!(hits.len(), MAX_QUERY_LIMIT);
    }

    #[test]
    fn user_lexicon_confirms_and_boosts_user_words() {
        let mut user = UserLexicon::new();
        assert_eq!(
            user.confirm("自定义", vec!["zi".into(), "ding".into(), "yi".into()])
                .unwrap(),
            1
        );
        assert_eq!(
            user.confirm("自定义", vec!["zi".into(), "ding".into(), "yi".into()])
                .unwrap(),
            2
        );
        assert_eq!(user.len(), 1);
        let hits = user.lookup_exact_pinyin("zidingyi", LexiconDomain::ALL, 8);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].origin, LexiconOrigin::User);
        assert_eq!(hits[0].frequency(), 2);

        assert_eq!(user.remove_word("自定义"), 1);
        assert!(user.is_empty());
    }

    #[test]
    fn user_lexicon_enforces_entry_limit() {
        let mut user = UserLexicon::new();
        for index in 0..MAX_USER_ENTRIES {
            user.insert(entry(&format!("w{index}"), &["a"], 1)).unwrap();
        }
        assert_eq!(
            user.insert(entry("overflow", &["a"], 1)),
            Err(LexiconError::Limit)
        );
        assert_eq!(user.len(), MAX_USER_ENTRIES);
    }

    #[test]
    fn combined_query_merges_public_and_user_hits() {
        let public =
            InMemoryLexicon::from_entries(vec![entry("中文", &["zhong", "wen"], 1)]).unwrap();
        let mut lexicon = Lexicon::with_public(public);
        lexicon
            .user_mut()
            .confirm("中文", vec!["zhong".into(), "wen".into()])
            .unwrap();

        let result = lexicon.query_pinyin("zhongwen", LexiconDomain::ALL, 8);
        assert!(result.public_resource_available);
        assert!(!result.degraded);
        assert_eq!(result.raw_fallback, "zhongwen");
        assert_eq!(result.len(), 2);
        assert_eq!(result.hits[0].origin, LexiconOrigin::User);
        assert_eq!(result.hits[0].word(), "中文");
        assert!(result.hits[0].score > result.hits[1].score);
        assert_eq!(result.hits[1].origin, LexiconOrigin::Public);
        assert_eq!(result.hits[1].word(), "中文");
    }

    #[test]
    fn user_word_query_entry_works_without_public_resource() {
        let mut lexicon = Lexicon::new();
        assert!(!lexicon.public_loaded());
        lexicon
            .user_mut()
            .confirm("自定义", vec!["zi".into()])
            .unwrap();

        let user = lexicon.query_user_words("zi", LexiconDomain::ALL, 8);
        assert!(user.degraded);
        assert_eq!(user.hits.len(), 1);
        assert_eq!(user.hits[0].origin, LexiconOrigin::User);
        assert_eq!(user.raw_fallback, "zi");

        let public_plus_user = lexicon.query_pinyin("zi", LexiconDomain::ALL, 8);
        assert_eq!(public_plus_user.hits.len(), 1);
        assert!(public_plus_user.degraded);
        assert!(!public_plus_user.fallback_used());
    }

    #[test]
    fn missing_public_resource_falls_back_safely() {
        let mut lexicon = Lexicon::new();
        let result = lexicon.query_pinyin(" Zhong Wen1 ", LexiconDomain::ALL, 8);
        assert!(result.hits.is_empty());
        assert!(!result.public_resource_available);
        assert!(result.degraded);
        assert!(result.fallback_used());
        assert_eq!(result.raw_fallback, "zhongwen");

        // Empty queries never panic either.
        assert!(lexicon.query_pinyin("", LexiconDomain::ALL, 8).is_empty());

        // Once a public resource is loaded the same query is healthy again.
        lexicon.set_public(sample_lexicon());
        let healthy = lexicon.query_exact_pinyin("zhongwen", LexiconDomain::ALL, 8);
        assert!(healthy.public_resource_available);
        assert!(!healthy.degraded);
        assert_eq!(healthy.hits.len(), 1);

        lexicon.clear_public();
        assert!(
            lexicon
                .query_exact_word("中文", LexiconDomain::ALL, 8)
                .degraded
        );
    }

    #[test]
    fn trait_object_lookup_is_object_safe() {
        let lexicon = sample_lexicon();
        let index: &dyn LexiconIndex = &lexicon;
        assert_eq!(index.entry_count(), 4);
        assert!(!index.is_empty());
        assert_eq!(
            index.lookup_exact_word("中国", LexiconDomain::ALL, 8).len(),
            1
        );
    }

    #[test]
    fn debug_output_redacts_words_and_readings() {
        let entry = entry("秘密词", &["mi", "mi"], 1);
        let debug = format!("{entry:?}");
        assert!(!debug.contains("秘密词"));
        assert!(!debug.contains("mi"));
        assert!(debug.contains("word_len"));
        let hit = LexiconHit {
            entry: entry.clone(),
            kind: LexiconMatchKind::ExactPinyin,
            origin: LexiconOrigin::Public,
            score: 1.0,
        };
        assert!(!format!("{hit:?}").contains("秘密词"));
    }
}
