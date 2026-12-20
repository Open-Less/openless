//! Revocable personal word, correction and association learning (plan §9).
//!
//! The personal learning store has three independent namespaces:
//!
//! * `frequent_word` — personal word frequency;
//! * `personal_correction` — correction `original -> replacement` pairs;
//! * `association` — context association `previous -> next word` pairs.
//!
//! Only a reliable confirmed commit counts as positive feedback; exposure is
//! never usage. Explicit rejections and deletions are written into a separate
//! rejection ledger so a wrong candidate is downweighted instead of being
//! surfaced over and over. Decay is lazy: scoring applies exponential time
//! decay on read and never rewrites stored records during startup.
//!
//! Privacy boundary: protected editor fields (`Password`, `Url`, `Email`,
//! `Code` and conservatively `Unknown`) never learn or record rejections, and
//! text-bearing types redact their contents from `Debug` output.

use std::collections::BTreeSet;
use std::fmt;

use crate::protocol::FieldKind;

/// Half-life of the lazy personal frequency decay (30 days).
pub const DECAY_HALF_LIFE_SECS: u64 = 30 * 86_400;
/// Clock skew within this tolerance is clamped to zero age.
pub const CLOCK_SKEW_TOLERANCE_SECS: u64 = 86_400;
/// Window in which an explicit rejection counts as "recent" for downweighting.
pub const REJECTION_RECENCY_WINDOW_SECS: u64 = 7 * 86_400;
/// Maximum Unicode scalars in one learned word or context key.
pub const MAX_ENTRY_SCALARS: usize = 128;
/// Upper bound of stored events, tombstones and rejection entries.
pub const MAX_RECORDS: usize = 4096;
/// Penalty contributed by one recent rejection.
pub const REJECTION_PENALTY_BASE: f32 = 0.25;
/// Maximum rejection penalty before score multiplication.
pub const REJECTION_PENALTY_CAP: f32 = 1.0;
/// Floor of the rejection score multiplier (never fully erases a candidate).
pub const MIN_SCORE_MULTIPLIER: f32 = 0.05;

/// Independent learning namespaces (plan §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LearningClass {
    /// `frequent_word`
    FrequentWord,
    /// `personal_correction`
    PersonalCorrection,
    /// `association`
    Association,
}

impl LearningClass {
    /// All namespaces in canonical order.
    pub const ALL: [Self; 3] = [
        Self::FrequentWord,
        Self::PersonalCorrection,
        Self::Association,
    ];

    /// Stable namespace name used by the plan and persistence hosts.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FrequentWord => "frequent_word",
            Self::PersonalCorrection => "personal_correction",
            Self::Association => "association",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::FrequentWord => 0,
            Self::PersonalCorrection => 1,
            Self::Association => 2,
        }
    }
}

/// Bit set of scenes a learned record is scoped to (plan §9 "场景范围").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SceneScope(u16);

impl SceneScope {
    pub const NONE: Self = Self(0);
    pub const GENERAL: Self = Self(1 << 0);
    pub const CHAT: Self = Self(1 << 1);
    pub const SEARCH: Self = Self(1 << 2);
    pub const ADDRESS: Self = Self(1 << 3);
    pub const CODE: Self = Self(1 << 4);
    pub const EMAIL: Self = Self(1 << 5);
    pub const NUMBER: Self = Self(1 << 6);
    pub const ALL: Self = Self(0x7f);

    /// Raw bit representation.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// `true` when no scene bit is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Union of two scene scopes.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `true` when every bit of `other` is also present in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

impl std::ops::BitOr for SceneScope {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

/// Why a learning write was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LearningError {
    /// Class/context combination is invalid for a namespace.
    InvalidEntry,
    /// Text is empty, contains control characters or exceeds the length cap.
    InvalidText,
    /// Learning is disabled or the focused field is privacy protected.
    PrivacyDenied,
    /// The namespace is paused by the user or scene policy.
    Paused,
    /// Exposure is not a usage signal (plan §9).
    ExposureNotCounted,
    /// The key was permanently deleted; delete wins over later learning.
    Deleted,
    /// The store was erased and must be reset before learning again.
    Erased,
    /// The record id is unknown.
    NotFound,
    /// The bounded store is full.
    Limit,
    /// The monotonic record counter is exhausted.
    CounterExhausted,
}

impl fmt::Display for LearningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEntry => f.write_str("invalid learning entry for namespace"),
            Self::InvalidText => f.write_str("invalid learning text"),
            Self::PrivacyDenied => f.write_str("learning denied by privacy policy"),
            Self::Paused => f.write_str("learning namespace is paused"),
            Self::ExposureNotCounted => f.write_str("exposure does not count as usage"),
            Self::Deleted => f.write_str("learning key was permanently deleted"),
            Self::Erased => f.write_str("learning store was erased"),
            Self::NotFound => f.write_str("learning record not found"),
            Self::Limit => f.write_str("learning record limit reached"),
            Self::CounterExhausted => f.write_str("learning record counter exhausted"),
        }
    }
}

impl std::error::Error for LearningError {}

/// Privacy and policy gate for learning writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LearningPolicy {
    /// Focused editor field classification.
    pub field_kind: FieldKind,
    /// User's personal learning switch.
    pub learning_enabled: bool,
}

impl LearningPolicy {
    /// Normal field with personalization enabled.
    pub const fn normal() -> Self {
        Self {
            field_kind: FieldKind::Normal,
            learning_enabled: true,
        }
    }

    /// Explicit field kind and switch.
    pub const fn new(field_kind: FieldKind, learning_enabled: bool) -> Self {
        Self {
            field_kind,
            learning_enabled,
        }
    }

    /// `true` only for a normal field with learning enabled.
    pub const fn allows_learning(&self) -> bool {
        self.learning_enabled && !self.field_kind.is_protected()
    }
}

impl Default for LearningPolicy {
    fn default() -> Self {
        Self::normal()
    }
}

/// Monotonic identifier of one learning or rejection record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId(pub u64);

/// Semantic key inside one learning namespace.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct EntryKey {
    class: LearningClass,
    context: Option<String>,
    word: String,
}

impl EntryKey {
    /// Builds a validated key for `class`.
    pub fn new(
        class: LearningClass,
        context: Option<&str>,
        word: &str,
    ) -> Result<Self, LearningError> {
        let key = Self {
            class,
            context: context.map(str::to_owned),
            word: word.to_owned(),
        };
        key.validate()?;
        Ok(key)
    }

    /// Personal word key (no context).
    pub fn frequent_word(word: &str) -> Result<Self, LearningError> {
        Self::new(LearningClass::FrequentWord, None, word)
    }

    /// Personal correction key (`original -> replacement`).
    pub fn personal_correction(original: &str, replacement: &str) -> Result<Self, LearningError> {
        Self::new(
            LearningClass::PersonalCorrection,
            Some(original),
            replacement,
        )
    }

    /// Association key (`previous -> next word`).
    pub fn association(previous: &str, word: &str) -> Result<Self, LearningError> {
        Self::new(LearningClass::Association, Some(previous), word)
    }

    fn validate(&self) -> Result<(), LearningError> {
        if !valid_text(&self.word) {
            return Err(LearningError::InvalidText);
        }
        if let Some(context) = &self.context {
            if !valid_text(context) {
                return Err(LearningError::InvalidText);
            }
        }
        match (self.class, &self.context) {
            (LearningClass::FrequentWord, None) => Ok(()),
            (LearningClass::PersonalCorrection, Some(original))
                if valid_text(original) && original != &self.word =>
            {
                Ok(())
            }
            (LearningClass::Association, Some(previous)) if valid_text(previous) => Ok(()),
            _ => Err(LearningError::InvalidEntry),
        }
    }

    /// Namespace of this key.
    pub fn class(&self) -> LearningClass {
        self.class
    }

    /// Semantic context: `original` for corrections, `previous` for associations.
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    /// Learned word / replacement / next word.
    pub fn word(&self) -> &str {
        &self.word
    }
}

impl fmt::Debug for EntryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntryKey")
            .field("class", &self.class)
            .field(
                "context_len",
                &self.context.as_ref().map(|c| c.chars().count()),
            )
            .field("word_len", &self.word.chars().count())
            .finish()
    }
}

fn valid_text(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let mut count = 0usize;
    for ch in text.chars() {
        if count >= MAX_ENTRY_SCALARS || ch.is_control() {
            return false;
        }
        count += 1;
    }
    count > 0
}

/// Evidence attached to one confirmed commit (plan §9).
///
/// `exact_match`, `context_match` and `scene` feed the required personal word
/// statistics. `at` is Unix seconds and is subject to lazy decay on read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LearningSample {
    /// Privacy / user-switch policy in effect at commit time.
    pub policy: LearningPolicy,
    /// Candidate matched the exact typed input spelling.
    pub exact_match: bool,
    /// Candidate matched the preceding context (association / correction).
    pub context_match: bool,
    /// Scene scope the confirmation is valid in.
    pub scene: SceneScope,
    /// Confirmation timestamp in Unix seconds.
    pub at: u64,
}

impl LearningSample {
    /// Reliable commit with default policy and flags.
    pub const fn confirmed(at: u64) -> Self {
        Self {
            policy: LearningPolicy::normal(),
            exact_match: true,
            context_match: false,
            scene: SceneScope::GENERAL,
            at,
        }
    }

    /// Replaces the policy gate.
    pub const fn with_policy(mut self, policy: LearningPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Replaces the field classification.
    pub const fn with_field_kind(mut self, field_kind: FieldKind) -> Self {
        self.policy.field_kind = field_kind;
        self
    }

    /// Enables or disables personalization.
    pub const fn with_learning_enabled(mut self, enabled: bool) -> Self {
        self.policy.learning_enabled = enabled;
        self
    }

    /// Sets exact/context match flags.
    pub const fn with_matches(mut self, exact_match: bool, context_match: bool) -> Self {
        self.exact_match = exact_match;
        self.context_match = context_match;
        self
    }

    /// Sets the scene scope.
    pub const fn with_scene(mut self, scene: SceneScope) -> Self {
        self.scene = scene;
        self
    }

    /// `true` when the policy allows learning.
    pub const fn privacy_allows(&self) -> bool {
        self.policy.allows_learning()
    }
}

impl Default for LearningSample {
    fn default() -> Self {
        Self::confirmed(0)
    }
}

/// Personal word frequency statistics required by plan §9.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonalWordStats {
    /// Namespace of the queried key.
    pub class: LearningClass,
    /// Total number of live confirmations.
    pub total_confirmations: u32,
    /// Most recent confirmation timestamp, if any.
    pub last_confirmed_at: Option<u64>,
    /// Confirmations with `exact_match == true`.
    pub exact_match_count: u32,
    /// Confirmations with `context_match == true`.
    pub context_match_count: u32,
    /// Rejections inside the recent rejection window.
    pub recent_rejections: u32,
    /// Union of scenes this key was confirmed in.
    pub scene_scope: SceneScope,
    /// Lazily decayed frequency at query time.
    pub decayed_frequency: f32,
    /// Recent rejection penalty in `[0, REJECTION_PENALTY_CAP]`.
    pub rejection_penalty: f32,
    /// Downweight multiplier for ranking (`1.0` with no recent rejection).
    pub score_multiplier: f32,
}

/// Kind of independent rejection ledger entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RejectionKind {
    /// User explicitly rejected a candidate.
    Explicit,
    /// User deleted a learned key (delete wins over re-learning).
    Deleted,
}

/// Request to record one rejection into the separate rejection ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RejectionRequest<'a> {
    /// Rejected candidate text.
    pub text: &'a str,
    /// Optional semantic context (correction original / association previous).
    pub context: Option<&'a str>,
    /// Optional namespace the rejection applies to.
    pub class: Option<LearningClass>,
    /// Explicit rejection or deletion.
    pub kind: RejectionKind,
    /// Rejection timestamp in Unix seconds.
    pub at: u64,
}

impl<'a> RejectionRequest<'a> {
    /// Explicit rejection of a candidate text.
    pub fn explicit(text: &'a str, context: Option<&'a str>, at: u64) -> Self {
        Self {
            text,
            context,
            class: None,
            kind: RejectionKind::Explicit,
            at,
        }
    }

    /// Explicit rejection scoped to a learned key.
    pub fn for_key(key: &'a EntryKey, at: u64) -> Self {
        Self {
            text: key.word(),
            context: key.context(),
            class: Some(key.class()),
            kind: RejectionKind::Explicit,
            at,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct LearningEvent {
    id: RecordId,
    key: EntryKey,
    exact_match: bool,
    context_match: bool,
    scene: SceneScope,
    at: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct RejectionEntry {
    #[allow(dead_code)]
    id: RecordId,
    text: String,
    context: Option<String>,
    class: Option<LearningClass>,
    #[allow(dead_code)]
    kind: RejectionKind,
    at: u64,
}

/// Revocable, bounded in-memory personal learning store.
pub struct LearningStore {
    clock: u64,
    events: Vec<LearningEvent>,
    undone: BTreeSet<RecordId>,
    deletions: Vec<(EntryKey, RecordId)>,
    rejections: Vec<RejectionEntry>,
    paused: [bool; 3],
    erased: bool,
}

impl LearningStore {
    /// Creates an empty learning store.
    pub fn new() -> Self {
        Self {
            clock: 0,
            events: Vec::new(),
            undone: BTreeSet::new(),
            deletions: Vec::new(),
            rejections: Vec::new(),
            paused: [false; 3],
            erased: false,
        }
    }

    /// `true` after [`LearningStore::erase_all`].
    pub fn is_erased(&self) -> bool {
        self.erased
    }

    /// Pauses or resumes one learning namespace.
    pub fn pause(&mut self, class: LearningClass, paused: bool) {
        self.paused[class.index()] = paused;
    }

    /// `true` when the namespace is paused.
    pub fn is_paused(&self, class: LearningClass) -> bool {
        self.paused[class.index()]
    }

    /// Number of live confirmations for `key` (undone events do not count).
    pub fn frequency(&self, key: &EntryKey) -> u32 {
        self.events
            .iter()
            .filter(|event| &event.key == key)
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    /// Count of stored records, tombstones and rejection entries.
    pub fn record_count(&self) -> usize {
        self.events.len() + self.undone.len() + self.deletions.len() + self.rejections.len()
    }

    /// Records one reliable confirmed commit as positive feedback.
    ///
    /// Exposure never reaches this method; see [`LearningStore::record_exposure`].
    pub fn record(
        &mut self,
        key: &EntryKey,
        sample: &LearningSample,
    ) -> Result<RecordId, LearningError> {
        if !sample.privacy_allows() {
            return Err(LearningError::PrivacyDenied);
        }
        if self.erased {
            return Err(LearningError::Erased);
        }
        if self.is_paused(key.class()) {
            return Err(LearningError::Paused);
        }
        if self.deletions.iter().any(|(deleted, _)| deleted == key) {
            return Err(LearningError::Deleted);
        }
        if self.record_count() >= MAX_RECORDS {
            return Err(LearningError::Limit);
        }
        let id = self.next_id()?;
        self.events.push(LearningEvent {
            id,
            key: key.clone(),
            exact_match: sample.exact_match,
            context_match: sample.context_match,
            scene: sample.scene,
            at: sample.at,
        });
        Ok(id)
    }

    /// Exposure is not usage (plan §9); this never mutates the store.
    pub fn record_exposure(&mut self, _key: &EntryKey) -> Result<RecordId, LearningError> {
        Err(LearningError::ExposureNotCounted)
    }

    /// Undoes one confirmation. Returns `Ok(false)` for an idempotent repeat.
    pub fn undo(&mut self, id: RecordId) -> Result<bool, LearningError> {
        if self.undone.contains(&id) {
            return Ok(false);
        }
        let Some(index) = self.events.iter().position(|event| event.id == id) else {
            return Err(LearningError::NotFound);
        };
        self.events.remove(index);
        self.undone.insert(id);
        Ok(true)
    }

    /// Undoes the latest live confirmation, if any.
    pub fn undo_last(&mut self) -> Result<Option<RecordId>, LearningError> {
        let Some(id) = self.events.iter().map(|event| event.id).max() else {
            return Ok(None);
        };
        match self.undo(id)? {
            true => Ok(Some(id)),
            false => Ok(None),
        }
    }

    /// Writes an explicit rejection into the separate rejection ledger.
    pub fn reject(
        &mut self,
        request: RejectionRequest<'_>,
        policy: LearningPolicy,
    ) -> Result<RecordId, LearningError> {
        if !policy.allows_learning() {
            return Err(LearningError::PrivacyDenied);
        }
        if self.erased {
            return Err(LearningError::Erased);
        }
        if !valid_text(request.text) {
            return Err(LearningError::InvalidText);
        }
        if let Some(context) = request.context {
            if !valid_text(context) {
                return Err(LearningError::InvalidText);
            }
        }
        if self.record_count() >= MAX_RECORDS {
            return Err(LearningError::Limit);
        }
        let id = self.next_id()?;
        self.rejections.push(RejectionEntry {
            id,
            text: request.text.to_owned(),
            context: request.context.map(str::to_owned),
            class: request.class,
            kind: request.kind,
            at: request.at,
        });
        Ok(id)
    }

    /// Deletes all confirmations for `key` and blocks re-learning it.
    ///
    /// The deletion is also recorded in the rejection ledger (plan §9).
    pub fn delete_key(&mut self, key: &EntryKey, at: u64) -> Result<RecordId, LearningError> {
        if self.erased {
            return Err(LearningError::Erased);
        }
        if let Some((_, id)) = self.deletions.iter().find(|(deleted, _)| deleted == key) {
            return Ok(*id);
        }
        if self.record_count() >= MAX_RECORDS {
            return Err(LearningError::Limit);
        }
        let id = self.next_id()?;
        self.events.retain(|event| &event.key != key);
        self.deletions.push((key.clone(), id));
        self.rejections.push(RejectionEntry {
            id,
            text: key.word().to_owned(),
            context: key.context().map(str::to_owned),
            class: Some(key.class()),
            kind: RejectionKind::Deleted,
            at,
        });
        Ok(id)
    }

    /// Clears every record and leaves the store permanently erased.
    pub fn erase_all(&mut self) {
        self.events.clear();
        self.undone.clear();
        self.deletions.clear();
        self.rejections.clear();
        self.erased = true;
    }

    /// Lazily decayed frequency of `key` at `now` (no stored state is rewritten).
    pub fn decayed_frequency(&self, key: &EntryKey, now: u64) -> f32 {
        self.events
            .iter()
            .filter(|event| &event.key == key)
            .map(|event| event_decay(event.at, now))
            .sum()
    }

    /// Recent rejection count for `key` at `now`.
    pub fn recent_rejection_count(&self, key: &EntryKey, now: u64) -> u32 {
        self.rejections
            .iter()
            .filter(|entry| is_recent(entry.at, now) && rejection_applies(entry, key))
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    /// Recent rejection penalty in `[0, REJECTION_PENALTY_CAP]`.
    pub fn rejection_penalty(&self, key: &EntryKey, now: u64) -> f32 {
        (self.recent_rejection_count(key, now) as f32 * REJECTION_PENALTY_BASE)
            .min(REJECTION_PENALTY_CAP)
    }

    /// Ranking downweight multiplier for `key` at `now`.
    pub fn score_multiplier(&self, key: &EntryKey, now: u64) -> f32 {
        (1.0 - self.rejection_penalty(key, now)).clamp(MIN_SCORE_MULTIPLIER, 1.0)
    }

    /// Complete personal frequency statistics required by plan §9.
    pub fn stats(&self, key: &EntryKey, now: u64) -> PersonalWordStats {
        let mut total_confirmations = 0u32;
        let mut exact_match_count = 0u32;
        let mut context_match_count = 0u32;
        let mut last_confirmed_at: Option<u64> = None;
        let mut scene_scope = SceneScope::NONE;
        let mut decayed_frequency = 0.0f32;
        for event in self.events.iter().filter(|event| &event.key == key) {
            total_confirmations = total_confirmations.saturating_add(1);
            if event.exact_match {
                exact_match_count = exact_match_count.saturating_add(1);
            }
            if event.context_match {
                context_match_count = context_match_count.saturating_add(1);
            }
            last_confirmed_at =
                Some(last_confirmed_at.map_or(event.at, |current: u64| current.max(event.at)));
            scene_scope = scene_scope.union(event.scene);
            decayed_frequency += event_decay(event.at, now);
        }
        let recent_rejections = self.recent_rejection_count(key, now);
        let rejection_penalty =
            (recent_rejections as f32 * REJECTION_PENALTY_BASE).min(REJECTION_PENALTY_CAP);
        let score_multiplier = (1.0 - rejection_penalty).clamp(MIN_SCORE_MULTIPLIER, 1.0);
        PersonalWordStats {
            class: key.class(),
            total_confirmations,
            last_confirmed_at,
            exact_match_count,
            context_match_count,
            recent_rejections,
            scene_scope,
            decayed_frequency,
            rejection_penalty,
            score_multiplier,
        }
    }

    fn next_id(&mut self) -> Result<RecordId, LearningError> {
        let next = self
            .clock
            .checked_add(1)
            .ok_or(LearningError::CounterExhausted)?;
        self.clock = next;
        Ok(RecordId(next))
    }
}

impl Default for LearningStore {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for LearningStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LearningStore")
            .field("confirmations", &self.events.len())
            .field("undone", &self.undone.len())
            .field("deletions", &self.deletions.len())
            .field("rejections", &self.rejections.len())
            .field("erased", &self.erased)
            .finish()
    }
}

fn event_decay(at: u64, now: u64) -> f32 {
    if at == 0 || at > now.saturating_add(CLOCK_SKEW_TOLERANCE_SECS) {
        return 0.0;
    }
    let age = now.saturating_sub(at) as f64;
    (-age / DECAY_HALF_LIFE_SECS as f64).exp2() as f32
}

fn is_recent(at: u64, now: u64) -> bool {
    at != 0
        && at <= now.saturating_add(CLOCK_SKEW_TOLERANCE_SECS)
        && now.saturating_sub(at) <= REJECTION_RECENCY_WINDOW_SECS
}

fn rejection_applies(entry: &RejectionEntry, key: &EntryKey) -> bool {
    entry.text == key.word()
        && match &entry.context {
            Some(context) => Some(context.as_str()) == key.context(),
            None => true,
        }
        && match entry.class {
            Some(class) => class == key.class(),
            None => true,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frequent(word: &str) -> EntryKey {
        EntryKey::frequent_word(word).unwrap()
    }

    fn assert_close(left: f32, right: f32) {
        assert!((left - right).abs() < 1e-6, "expected {right}, got {left}");
    }

    #[test]
    fn namespaces_are_independent() {
        assert_eq!(LearningClass::FrequentWord.as_str(), "frequent_word");
        assert_eq!(
            LearningClass::PersonalCorrection.as_str(),
            "personal_correction"
        );
        assert_eq!(LearningClass::Association.as_str(), "association");

        let word = EntryKey::frequent_word("你好").unwrap();
        let correction = EntryKey::personal_correction("nihao", "你好").unwrap();
        let association = EntryKey::association("世界", "你好").unwrap();
        assert_ne!(word, correction);
        assert_ne!(word, association);
        assert_ne!(correction, association);
        assert_eq!(word.context(), None);
        assert_eq!(correction.context(), Some("nihao"));
        assert_eq!(association.context(), Some("世界"));

        let mut store = LearningStore::new();
        let sample = LearningSample::confirmed(100);
        store.record(&word, &sample).unwrap();
        store.record(&correction, &sample).unwrap();
        let now = 100;
        assert_eq!(store.stats(&word, now).total_confirmations, 1);
        assert_eq!(store.stats(&correction, now).total_confirmations, 1);
        assert_eq!(store.stats(&association, now).total_confirmations, 0);
        assert_eq!(
            store.stats(&correction, now).class,
            LearningClass::PersonalCorrection
        );
    }

    #[test]
    fn entry_validation_rejects_invalid_keys() {
        assert_eq!(EntryKey::frequent_word(""), Err(LearningError::InvalidText));
        assert_eq!(
            EntryKey::frequent_word("   "),
            Err(LearningError::InvalidText)
        );
        assert_eq!(
            EntryKey::frequent_word("line\nbreak"),
            Err(LearningError::InvalidText)
        );
        assert_eq!(
            EntryKey::frequent_word(&"a".repeat(MAX_ENTRY_SCALARS + 1)),
            Err(LearningError::InvalidText)
        );
        assert_eq!(
            EntryKey::personal_correction("same", "same"),
            Err(LearningError::InvalidEntry)
        );
        assert_eq!(
            EntryKey::personal_correction("", "word"),
            Err(LearningError::InvalidText)
        );
        assert_eq!(
            EntryKey::association("", "word"),
            Err(LearningError::InvalidText)
        );
        assert_eq!(
            EntryKey::new(LearningClass::FrequentWord, Some("ctx"), "word"),
            Err(LearningError::InvalidEntry)
        );
    }

    #[test]
    fn confirmed_commit_counts_and_exposure_does_not() {
        let mut store = LearningStore::new();
        let key = frequent("你好");
        let first = LearningSample::confirmed(1_700_000_000)
            .with_matches(true, false)
            .with_scene(SceneScope::CHAT);
        let second = LearningSample::confirmed(1_700_000_100)
            .with_matches(false, true)
            .with_scene(SceneScope::SEARCH);
        store.record(&key, &first).unwrap();
        store.record(&key, &second).unwrap();

        let stats = store.stats(&key, 1_700_000_100);
        assert_eq!(stats.total_confirmations, 2);
        assert_eq!(stats.last_confirmed_at, Some(1_700_000_100));
        assert_eq!(stats.exact_match_count, 1);
        assert_eq!(stats.context_match_count, 1);
        assert_eq!(stats.recent_rejections, 0);
        assert_eq!(stats.scene_scope, SceneScope::CHAT | SceneScope::SEARCH);
        assert!(stats.scene_scope.contains(SceneScope::CHAT));
        assert!(stats.scene_scope.contains(SceneScope::SEARCH));
        assert!(!stats.scene_scope.contains(SceneScope::CODE));

        assert_eq!(
            store.record_exposure(&key),
            Err(LearningError::ExposureNotCounted)
        );
        let after = store.stats(&key, 1_700_000_100);
        assert_eq!(after.total_confirmations, 2);
        assert_eq!(after.last_confirmed_at, Some(1_700_000_100));
    }

    #[test]
    fn undo_rolls_back_exactly_one_confirmation() {
        let mut store = LearningStore::new();
        let key = frequent("词");
        let first = store.record(&key, &LearningSample::confirmed(100)).unwrap();
        let second = store.record(&key, &LearningSample::confirmed(200)).unwrap();
        assert_eq!(store.stats(&key, 200).total_confirmations, 2);

        assert_eq!(store.undo_last().unwrap(), Some(second));
        let stats = store.stats(&key, 200);
        assert_eq!(stats.total_confirmations, 1);
        assert_eq!(stats.last_confirmed_at, Some(100));
        assert_eq!(store.undo(second), Ok(false));
        assert_eq!(store.undo(RecordId(999)), Err(LearningError::NotFound));

        assert_eq!(store.undo(first).unwrap(), true);
        assert_eq!(store.stats(&key, 200).total_confirmations, 0);
        assert_eq!(store.stats(&key, 200).last_confirmed_at, None);
        assert_eq!(store.undo_last().unwrap(), None);
    }

    #[test]
    fn decay_is_lazy_and_does_not_rewrite_records() {
        let mut store = LearningStore::new();
        let key = frequent("你好");
        let start = 1_700_000_000;
        store
            .record(&key, &LearningSample::confirmed(start))
            .unwrap();

        assert_close(store.decayed_frequency(&key, start), 1.0);
        assert_close(
            store.decayed_frequency(&key, start + DECAY_HALF_LIFE_SECS),
            0.5,
        );
        assert_close(
            store.decayed_frequency(&key, start + 2 * DECAY_HALF_LIFE_SECS),
            0.25,
        );
        // Small clock skew is clamped to zero age; far-future timestamps get no recency.
        assert_close(store.decayed_frequency(&key, start - 1), 1.0);
        assert_close(
            store.decayed_frequency(&key, start.saturating_sub(CLOCK_SKEW_TOLERANCE_SECS)),
            1.0,
        );
        assert_close(
            store.decayed_frequency(
                &key,
                start
                    .saturating_sub(CLOCK_SKEW_TOLERANCE_SECS)
                    .saturating_sub(1),
            ),
            0.0,
        );
        assert_close(
            store.decayed_frequency(&key, start - 3 * DECAY_HALF_LIFE_SECS),
            0.0,
        );

        // Stored confirmation timestamp/statistics are untouched by reads.
        let stats = store.stats(&key, start + 5 * DECAY_HALF_LIFE_SECS);
        assert_eq!(stats.total_confirmations, 1);
        assert_eq!(stats.last_confirmed_at, Some(start));
        assert!(stats.decayed_frequency > 0.0 && stats.decayed_frequency < 0.25);
        assert_eq!(store.frequency(&key), 1);
    }

    #[test]
    fn explicit_rejection_downweights_then_expires_lazily() {
        let mut store = LearningStore::new();
        let key = EntryKey::frequent_word("错误").unwrap();
        let start = 1_700_000_000;
        store
            .record(&key, &LearningSample::confirmed(start))
            .unwrap();
        let policy = LearningPolicy::normal();
        assert_close(store.score_multiplier(&key, start), 1.0);
        assert_eq!(store.recent_rejection_count(&key, start), 0);

        store
            .reject(RejectionRequest::for_key(&key, start + 10), policy)
            .unwrap();
        let stats = store.stats(&key, start + 10);
        assert_eq!(stats.recent_rejections, 1);
        assert_eq!(stats.rejection_penalty, REJECTION_PENALTY_BASE);
        assert_close(stats.score_multiplier, 0.75);
        assert!(store.score_multiplier(&key, start + 10) < 1.0);

        // Three more rejections cap the penalty and never erase the candidate completely.
        for offset in 0..3 {
            store
                .reject(
                    RejectionRequest::explicit("错误", None, start + 20 + offset),
                    policy,
                )
                .unwrap();
        }
        let capped = store.stats(&key, start + 30);
        assert_eq!(capped.recent_rejections, 4);
        assert_eq!(capped.rejection_penalty, REJECTION_PENALTY_CAP);
        assert_close(capped.score_multiplier, MIN_SCORE_MULTIPLIER);

        // Lazy expiry: rejections outside the window no longer penalize.
        let later = start + REJECTION_RECENCY_WINDOW_SECS + 100;
        let expired = store.stats(&key, later);
        assert_eq!(expired.recent_rejections, 0);
        assert_close(expired.score_multiplier, 1.0);
    }

    #[test]
    fn rejection_is_scoped_to_context_and_class() {
        let mut store = LearningStore::new();
        let general = frequent("错误");
        let scoped = EntryKey::association("世界", "错误").unwrap();
        let start = 1_700_000_000;
        store
            .reject(
                RejectionRequest::explicit("错误", None, start),
                LearningPolicy::normal(),
            )
            .unwrap();
        assert_eq!(store.recent_rejection_count(&general, start), 1);
        assert_eq!(store.recent_rejection_count(&scoped, start), 1);

        store
            .reject(
                RejectionRequest::for_key(&scoped, start),
                LearningPolicy::normal(),
            )
            .unwrap();
        // The key-scoped rejection does not leak into the other namespace.
        assert_eq!(store.recent_rejection_count(&general, start), 1);
        assert_eq!(store.recent_rejection_count(&scoped, start), 2);

        let other_context = EntryKey::association("其他", "错误").unwrap();
        // Global rejection (no context) applies, scoped rejections do not.
        assert_eq!(store.recent_rejection_count(&other_context, start), 1);
    }

    #[test]
    fn privacy_protected_fields_never_learn_or_remember_rejections() {
        let mut store = LearningStore::new();
        let key = frequent("密码");
        let protected = [
            FieldKind::Password,
            FieldKind::Url,
            FieldKind::Email,
            FieldKind::Code,
            FieldKind::Unknown,
        ];
        for field_kind in protected {
            let sample = LearningSample::confirmed(100).with_field_kind(field_kind);
            assert_eq!(
                store.record(&key, &sample),
                Err(LearningError::PrivacyDenied),
                "{field_kind:?} must not learn"
            );
            assert_eq!(
                store.reject(RejectionRequest::explicit("密码", None, 100), sample.policy),
                Err(LearningError::PrivacyDenied),
                "{field_kind:?} must not record rejections"
            );
        }
        assert_eq!(store.stats(&key, 100).total_confirmations, 0);
        assert_eq!(store.record_count(), 0);

        let disabled = LearningSample::confirmed(100).with_learning_enabled(false);
        assert_eq!(
            store.record(&key, &disabled),
            Err(LearningError::PrivacyDenied)
        );
        assert_eq!(store.stats(&key, 100).total_confirmations, 0);
    }

    #[test]
    fn paused_namespace_blocks_only_itself() {
        let mut store = LearningStore::new();
        store.pause(LearningClass::Association, true);
        assert!(store.is_paused(LearningClass::Association));
        let association = EntryKey::association("世界", "你好").unwrap();
        let word = frequent("你好");
        let sample = LearningSample::confirmed(100);
        assert_eq!(
            store.record(&association, &sample),
            Err(LearningError::Paused)
        );
        store.record(&word, &sample).unwrap();
        assert_eq!(store.stats(&word, 100).total_confirmations, 1);
        assert_eq!(store.stats(&association, 100).total_confirmations, 0);

        store.pause(LearningClass::Association, false);
        store.record(&association, &sample).unwrap();
        assert_eq!(store.stats(&association, 100).total_confirmations, 1);
    }

    #[test]
    fn delete_key_purges_records_and_blocks_relearning() {
        let mut store = LearningStore::new();
        let key = frequent("错词");
        let start = 1_700_000_000;
        store
            .record(&key, &LearningSample::confirmed(start))
            .unwrap();
        let deletion = store.delete_key(&key, start + 10).unwrap();
        assert_eq!(store.stats(&key, start + 10).total_confirmations, 0);
        assert_eq!(store.record_count() > 0, true);
        assert_eq!(store.stats(&key, start + 10).recent_rejections, 1);
        assert!(store.score_multiplier(&key, start + 10) < 1.0);
        // Idempotent deletion returns the same tombstone id.
        assert_eq!(store.delete_key(&key, start + 20), Ok(deletion));
        // Delete wins over later learning.
        assert_eq!(
            store.record(&key, &LearningSample::confirmed(start + 30)),
            Err(LearningError::Deleted)
        );
        assert_eq!(store.stats(&key, start + 30).total_confirmations, 0);
    }

    #[test]
    fn erase_all_blocks_further_learning() {
        let mut store = LearningStore::new();
        let key = frequent("你好");
        let sample = LearningSample::confirmed(100);
        store.record(&key, &sample).unwrap();
        store.erase_all();
        assert!(store.is_erased());
        assert_eq!(store.stats(&key, 100).total_confirmations, 0);
        assert_eq!(store.record(&key, &sample), Err(LearningError::Erased));
        assert_eq!(
            store.reject(
                RejectionRequest::explicit("你好", None, 100),
                LearningPolicy::normal()
            ),
            Err(LearningError::Erased)
        );
    }

    #[test]
    fn record_limit_is_enforced() {
        let mut store = LearningStore::new();
        let sample = LearningSample::confirmed(1);
        for index in 0..MAX_RECORDS {
            let key = frequent(&format!("w{index}"));
            store.record(&key, &sample).unwrap();
        }
        let extra = frequent("overflow");
        assert_eq!(store.record(&extra, &sample), Err(LearningError::Limit));
    }

    #[test]
    fn debug_output_redacts_personal_text() {
        let key = EntryKey::association("秘密上下文", "私密词").unwrap();
        let debug = format!("{key:?}");
        assert!(debug.contains("context_len"));
        assert!(debug.contains("word_len"));
        assert!(!debug.contains("秘密上下文"));
        assert!(!debug.contains("私密词"));

        let mut store = LearningStore::new();
        store.record(&key, &LearningSample::confirmed(1)).unwrap();
        store
            .reject(
                RejectionRequest::explicit("私密词", Some("秘密上下文"), 2),
                LearningPolicy::normal(),
            )
            .unwrap();
        let debug = format!("{store:?}");
        assert!(debug.contains("LearningStore"));
        assert!(!debug.contains("秘密上下文"));
        assert!(!debug.contains("私密词"));
    }
}
