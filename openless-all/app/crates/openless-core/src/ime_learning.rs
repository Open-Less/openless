//! Revocable personal IME learning, Android/HarmonyOS shared Core only.
//! Hosts persist event snapshots atomically and use a unique replica ID. Optional fusion
//! weights have a separate device-private file and are never included in snapshots.
use crate::ime_reranker::fusion;
use crate::ime_transaction::{DataUse, ImeTransaction, LearningSample, Phase};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Class {
    FrequentWord,
    PersonalCorrection,
    Association,
}
impl Class {
    fn index(self) -> usize {
        match self {
            Self::FrequentWord => 0,
            Self::PersonalCorrection => 1,
            Self::Association => 2,
        }
    }
}

/// Context is exact, not normalized. Correction.original and Association.previous are semantic
/// user data, not captured surrounding text. Caller must have permission to use this metadata.
pub enum Semantics {
    FrequentWord,
    PersonalCorrection { original: String },
    Association { previous: String },
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryKey {
    class: Class,
    context: Option<String>,
    word: String,
}
impl EntryKey {
    pub fn new(class: Class, context: Option<String>, word: String) -> Result<Self, Error> {
        let key = Self {
            class,
            context,
            word,
        };
        key.validate()?;
        Ok(key)
    }
    pub fn class(&self) -> Class {
        self.class
    }
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }
    pub fn word(&self) -> &str {
        &self.word
    }
    pub fn fingerprint(&self) -> KeyHash {
        let mut hash = Sha256::new();
        hash.update(b"openless-ime-learning-v1\0");
        hash.update([self.class.index() as u8]);
        for value in [self.context.as_deref().unwrap_or(""), &self.word] {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        }
        KeyHash(hash.finalize().into())
    }
    fn validate(&self) -> Result<(), Error> {
        if !valid_text(&self.word) {
            return Err(Error::InvalidEntry);
        }
        match (&self.class, &self.context) {
            (Class::FrequentWord, None) => Ok(()),
            (Class::PersonalCorrection, Some(context))
                if valid_text(context) && context != &self.word =>
            {
                Ok(())
            }
            (Class::Association, Some(context)) if valid_text(context) => Ok(()),
            _ => Err(Error::InvalidEntry),
        }
    }
}
pub(crate) fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}
fn valid_text(s: &str) -> bool {
    s.chars().take(129).count() <= 128 && !s.trim().is_empty()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EventId {
    pub replica: u128,
    pub sequence: u64,
}
impl EventId {
    fn valid(self) -> bool {
        self.replica != 0 && self.sequence != 0
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyHash([u8; 32]);
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningEvent {
    id: EventId,
    key: EntryKey,
    /// Unix seconds; legacy untimed events receive no recency bonus.
    #[serde(default)]
    used_at: u64,
}
impl LearningEvent {
    pub fn id(&self) -> EventId {
        self.id
    }
    pub fn key(&self) -> &EntryKey {
        &self.key
    }
    pub fn used_at(&self) -> u64 {
        self.used_at
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deletion {
    id: EventId,
    key_hash: KeyHash,
}
impl Deletion {
    pub fn id(&self) -> EventId {
        self.id
    }
    pub fn key_hash(&self) -> KeyHash {
        self.key_hash
    }
}

/// Versioned PERSONAL DATA only: no scopes, sessions, editor IDs, candidate IDs, PressLocks,
/// PCM, active permissions or pause flags. No Debug to avoid accidental content logging.
/// Deletions are permanent delete-wins blockers; late offline adds cannot resurrect a key.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    version: u32,
    dataset: u128,
    clock: u64,
    events: Vec<LearningEvent>,
    undone: Vec<EventId>,
    deletions: Vec<Deletion>,
    erased: bool,
}
impl Snapshot {
    pub const MAX_BYTES: usize = 8 * 1024 * 1024;
    pub fn events(&self) -> &[LearningEvent] {
        &self.events
    }
    pub fn undone(&self) -> &[EventId] {
        &self.undone
    }
    pub fn deletions(&self) -> &[Deletion] {
        &self.deletions
    }
    pub fn erased(&self) -> bool {
        self.erased
    }
    pub fn encode(&self) -> Result<String, Error> {
        let json = serde_json::to_string(self).map_err(|_| Error::InvalidSnapshot)?;
        if json.len() > Self::MAX_BYTES {
            return Err(Error::Limit);
        }
        Ok(json)
    }
    /// Bounded parse only; merge MUST still validate schema, IDs, text and record budgets.
    pub fn decode(json: &str) -> Result<Self, Error> {
        if json.len() > Self::MAX_BYTES {
            return Err(Error::Limit);
        }
        serde_json::from_str(json).map_err(|_| Error::InvalidSnapshot)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidIdentity,
    InvalidEntry,
    InvalidSnapshot,
    WrongDataset,
    Conflict,
    Limit,
    CounterExhausted,
    PrivacyDenied,
    StaleSample,
    Paused,
    Deleted,
    Erased,
    NotFound,
    FusionStorage,
}

/// In-memory bounded event set: frequency = number of live +1 events, undo removes exactly
/// one event and retains an idempotent inverse tombstone. Never compact away tombstones while
/// offline replicas can return. At budget exhaustion, reject rather than silently forget them.
pub struct LearningStore {
    dataset: u128,
    replica: u128,
    clock: u64,
    events: BTreeMap<EventId, LearningEvent>,
    undone: BTreeSet<EventId>,
    deletions: BTreeMap<KeyHash, EventId>,
    erased: bool,
    paused: [bool; 3],
    fusion: Option<fusion::Model>,
    fusion_paused: bool,
}
impl LearningStore {
    pub const MAX_RECORDS: usize = 4096;
    pub fn new(dataset: u128, replica: u128) -> Result<Self, Error> {
        if dataset == 0 || replica == 0 {
            return Err(Error::InvalidIdentity);
        }
        Ok(Self {
            dataset,
            replica,
            clock: 0,
            events: BTreeMap::new(),
            undone: BTreeSet::new(),
            deletions: BTreeMap::new(),
            erased: false,
            paused: [false; 3],
            fusion: None,
            fusion_paused: false,
        })
    }
    /// Attach one device-private weights file (parent directory must already exist).
    /// Configure once, outside sensitive editor flows; never place it under a sync root.
    pub fn enable_fusion(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        if self.fusion.is_some() || self.erased {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        self.fusion = Some(fusion::Model::open(path)?);
        Ok(())
    }
    pub fn pause_fusion(&mut self, paused: bool) {
        self.fusion_paused = paused;
    }
    pub fn fusion_weights(&self) -> fusion::Vector {
        self.fusion
            .as_ref()
            .map_or(fusion::DEFAULT_WEIGHTS, fusion::Model::weights)
    }
    pub(crate) fn fusion_active(&self) -> bool {
        !self.fusion_paused && self.fusion.is_some()
    }
    pub fn is_erased(&self) -> bool {
        self.erased
    }
    pub fn pause(&mut self, class: Class, paused: bool) {
        self.paused[class.index()] = paused;
    }
    pub fn is_paused(&self, class: Class) -> bool {
        self.paused[class.index()]
    }
    pub fn frequency(&self, key: &EntryKey) -> usize {
        self.events.values().filter(|e| &e.key == key).count()
    }
    /// Exponential per-event decay with a 30-day half-life. Clock skew up to
    /// 24 hours is clamped to age zero; larger future timestamps and legacy
    /// untimed events receive no recency weight. Stored events remain unchanged
    /// so replicas retain identical event IDs and payloads.
    pub fn decayed_frequency(&self, key: &EntryKey, now: u64) -> f64 {
        self.events
            .values()
            .filter(|e| &e.key == key)
            .map(|e| {
                if e.used_at == 0 || e.used_at > now.saturating_add(86400) {
                    return 0.0;
                }
                let age = now.saturating_sub(e.used_at) as f64;
                (-age / (30.0 * 86400.0)).exp2()
            })
            .sum()
    }
    pub fn last_used(&self, key: &EntryKey) -> Option<u64> {
        self.events
            .values()
            .filter(|e| &e.key == key)
            .map(|e| e.used_at)
            .max()
    }
    /// Undo only the latest live contribution made by this device, not a sync peer.
    pub fn undo_last(&mut self) -> Result<bool, Error> {
        let id = self
            .events
            .keys()
            .rev()
            .find(|id| id.replica == self.replica)
            .copied();
        match id {
            Some(id) => self.undo(id),
            None => Ok(false),
        }
    }
    pub(crate) fn voice_frequencies(
        &self,
        policy: crate::ime_transaction::PrivacyPolicy,
        output: &mut crate::ime_context_lexicon::LearnedTerms,
    ) {
        if !policy.permits(DataUse::Learning) || self.is_paused(Class::FrequentWord) {
            return;
        }
        let mut counts = BTreeMap::<&str, u32>::new();
        for event in self
            .events
            .values()
            .filter(|e| e.key.class() == Class::FrequentWord)
        {
            *counts.entry(event.key.word()).or_default() += 1;
        }
        for (word, count) in counts {
            if count >= 2 {
                output.add(word, count * 100);
            }
        }
    }
    pub fn record_count(&self) -> usize {
        self.events.len() + self.undone.len() + self.deletions.len()
    }

    /// Consume the NON-CLONE sample synchronously after Applied/take_learning, before the next
    /// editor event. Successful ack advances context revision once; any further event is stale.
    pub fn record(
        &mut self,
        sample: LearningSample,
        ime: &ImeTransaction,
        semantics: Semantics,
    ) -> Result<EventId, Error> {
        self.record_word(sample, ime, semantics, None)
    }
    /// Core-only display conversion must not alter the decoder's original learning key.
    pub(crate) fn record_word(
        &mut self,
        sample: LearningSample,
        ime: &ImeTransaction,
        semantics: Semantics,
        original: Option<&str>,
    ) -> Result<EventId, Error> {
        self.record_at(sample, ime, semantics, original, unix_seconds())
    }
    /// Explicit clock for deterministic hosts/tests; only acknowledged commits can learn.
    pub fn record_at(
        &mut self,
        sample: LearningSample,
        ime: &ImeTransaction,
        semantics: Semantics,
        original: Option<&str>,
        used_at: u64,
    ) -> Result<EventId, Error> {
        if !ime.policy().permits(DataUse::Learning) {
            return Err(Error::PrivacyDenied);
        }
        let before = sample.scope();
        let now = ime.scope();
        if before.session_id != now.session_id
            || before.editor_generation != now.editor_generation
            || before.context_revision.checked_add(1) != Some(now.context_revision)
            || ime.phase() != Phase::Acked
        {
            return Err(Error::StaleSample);
        }
        let (class, context) = match semantics {
            Semantics::FrequentWord => (Class::FrequentWord, None),
            Semantics::PersonalCorrection { original } => {
                (Class::PersonalCorrection, Some(original))
            }
            Semantics::Association { previous } => (Class::Association, Some(previous)),
        };
        if self.erased {
            return Err(Error::Erased);
        }
        if self.is_paused(class) {
            return Err(Error::Paused);
        }
        let key = EntryKey::new(class, context, original.unwrap_or(sample.text()).to_owned())?;
        if self.deletions.contains_key(&key.fingerprint()) {
            return Err(Error::Deleted);
        }
        if self.record_count() == Self::MAX_RECORDS {
            return Err(Error::Limit);
        }
        let id = self.next_id()?;
        if !self.fusion_paused {
            if let (Some(model), Some(difference)) = (&mut self.fusion, sample.fusion_difference) {
                model
                    .learn(id, difference)
                    .map_err(|_| Error::FusionStorage)?;
            }
        }
        self.events.insert(id, LearningEvent { id, key, used_at });
        Ok(id)
    }
    pub fn undo(&mut self, id: EventId) -> Result<bool, Error> {
        if self.undone.contains(&id) {
            return Ok(false);
        }
        if !self.events.contains_key(&id) {
            return Err(Error::NotFound);
        }
        if let Some(model) = &mut self.fusion {
            model.undo(id).map_err(|_| Error::FusionStorage)?;
        }
        self.events.remove(&id);
        self.undone.insert(id);
        Ok(true)
    }
    /// Delete all contributions to this semantic key and permanently block relearning it in
    /// this dataset. Tombstone has only a SHA-256 fingerprint, never the word/context payload.
    pub fn delete_key(&mut self, key: &EntryKey) -> Result<EventId, Error> {
        if self.erased {
            return Err(Error::Erased);
        }
        key.validate()?;
        let hash = key.fingerprint();
        if let Some(id) = self.deletions.get(&hash) {
            return Ok(*id);
        }
        if self.record_count() == Self::MAX_RECORDS && self.frequency(key) == 0 {
            return Err(Error::Limit);
        }
        let id = self.next_id()?;
        let events = &self.events;
        if let Some(model) = &mut self.fusion {
            model
                .retain(|event| {
                    events
                        .get(&event)
                        .is_some_and(|e| e.key.fingerprint() != hash)
                })
                .map_err(|_| Error::FusionStorage)?;
        }
        self.events.retain(|_, e| e.key.fingerprint() != hash);
        self.deletions.insert(hash, id);
        Ok(id)
    }
    /// Irreversible dataset-wide delete-wins tombstone. To relearn after an explicit account
    /// reset, create a NEW dataset ID and coordinate it with every sync peer; do not clear this.
    pub fn delete_all(&mut self) -> Result<(), Error> {
        if let Some(model) = &mut self.fusion {
            model.reset().map_err(|_| Error::FusionStorage)?;
        }
        self.events.clear();
        self.undone.clear();
        self.deletions.clear();
        self.erased = true;
        Ok(())
    }
    fn retain_fusion(&mut self, keep: impl Fn(EventId) -> bool) -> Result<(), Error> {
        if let Some(model) = &mut self.fusion {
            model.retain(keep).map_err(|_| Error::FusionStorage)?;
        }
        Ok(())
    }
    pub fn export(&self) -> Snapshot {
        Snapshot {
            version: 1,
            dataset: self.dataset,
            clock: self.clock,
            events: self.events.values().cloned().collect(),
            undone: self.undone.iter().copied().collect(),
            deletions: self
                .deletions
                .iter()
                .map(|(key_hash, id)| Deletion {
                    id: *id,
                    key_hash: *key_hash,
                })
                .collect(),
            erased: self.erased,
        }
    }
    /// Atomic, bounded, commutative/idempotent merge of TRUSTED authenticated personal data.
    /// Imported events are historical data, not new runtime LearningSamples or write authority.
    pub fn merge(&mut self, snapshot: Snapshot) -> Result<(), Error> {
        if snapshot.version != 1 {
            return Err(Error::InvalidSnapshot);
        }
        if snapshot.dataset != self.dataset {
            return Err(Error::WrongDataset);
        }
        if snapshot
            .events
            .len()
            .saturating_add(snapshot.undone.len())
            .saturating_add(snapshot.deletions.len())
            > Self::MAX_RECORDS
        {
            return Err(Error::Limit);
        }
        if snapshot.erased
            && (!snapshot.events.is_empty()
                || !snapshot.undone.is_empty()
                || !snapshot.deletions.is_empty())
        {
            return Err(Error::InvalidSnapshot);
        }
        let mut incoming = BTreeMap::new();
        for event in snapshot.events {
            if !event.id.valid() || event.id.sequence > snapshot.clock {
                return Err(Error::InvalidSnapshot);
            }
            event.key.validate()?;
            if let Some(old) = incoming.insert(event.id, event.clone()) {
                if old != event {
                    return Err(Error::Conflict);
                }
            }
        }
        for id in snapshot
            .undone
            .iter()
            .chain(snapshot.deletions.iter().map(|d| &d.id))
        {
            if !id.valid() || id.sequence > snapshot.clock {
                return Err(Error::InvalidSnapshot);
            }
        }
        // A durable ID cannot describe both an add and a delete, or delete two keys.
        let mut delete_ids: BTreeMap<EventId, KeyHash> = self
            .deletions
            .iter()
            .map(|(hash, id)| (*id, *hash))
            .collect();
        for deletion in &snapshot.deletions {
            if self.events.contains_key(&deletion.id)
                || incoming.contains_key(&deletion.id)
                || self.undone.contains(&deletion.id)
                || snapshot.undone.contains(&deletion.id)
            {
                return Err(Error::Conflict);
            }
            if let Some(hash) = delete_ids.insert(deletion.id, deletion.key_hash) {
                if hash != deletion.key_hash {
                    return Err(Error::Conflict);
                }
            }
        }
        if incoming.keys().any(|id| delete_ids.contains_key(id)) {
            return Err(Error::Conflict);
        }
        let mut next = self.staged_copy();
        next.clock = next.clock.max(snapshot.clock);
        if next.erased || snapshot.erased {
            self.delete_all()?;
            next.delete_all()?;
            next.fusion = self.fusion.take();
            *self = next;
            return Ok(());
        }
        next.undone.extend(snapshot.undone);
        for deletion in snapshot.deletions {
            next.deletions
                .entry(deletion.key_hash)
                .and_modify(|id| *id = (*id).min(deletion.id))
                .or_insert(deletion.id);
        }
        for (id, event) in incoming {
            if let Some(old) = next.events.get(&id) {
                if old != &event {
                    return Err(Error::Conflict);
                }
            }
            if !next.undone.contains(&id) && !next.deletions.contains_key(&event.key.fingerprint())
            {
                next.events.insert(id, event);
            }
        }
        next.events.retain(|id, e| {
            !next.undone.contains(id) && !next.deletions.contains_key(&e.key.fingerprint())
        });
        if next.record_count() > Self::MAX_RECORDS {
            return Err(Error::Limit);
        }
        self.retain_fusion(|id| next.events.contains_key(&id))?;
        next.fusion = self.fusion.take();
        *self = next;
        Ok(())
    }
    // Not a public Clone: cloning a writable replica would fork its durable ID allocator.
    fn staged_copy(&self) -> Self {
        Self {
            dataset: self.dataset,
            replica: self.replica,
            clock: self.clock,
            events: self.events.clone(),
            undone: self.undone.clone(),
            deletions: self.deletions.clone(),
            erased: self.erased,
            paused: self.paused,
            fusion: None,
            fusion_paused: self.fusion_paused,
        }
    }
    fn next_id(&mut self) -> Result<EventId, Error> {
        let next = self.clock.checked_add(1).ok_or(Error::CounterExhausted)?;
        self.clock = next;
        Ok(EventId {
            replica: self.replica,
            sequence: next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::{
        Candidate, CandidateId, CandidateSource, Dispatch, FieldKind, PrivacyPolicy, SessionId,
        Target, WriteResult,
    };
    fn editor() -> ImeTransaction {
        let mut ime = ImeTransaction::new(SessionId(42));
        ime.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: true,
            },
            Target::Verified,
        )
        .unwrap();
        ime
    }
    fn ack(ime: &mut ImeTransaction, result: WriteResult) -> Option<LearningSample> {
        ime.refresh(0..0, "nihao", "", "").unwrap();
        let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
        ime.publish(
            ticket,
            vec![Candidate::new(CandidateId(1), "你好".into(), 0..5)],
        )
        .unwrap();
        let lock = ime
            .preferred_press(ime.snapshot().unwrap().candidate_revision())
            .unwrap();
        ime.pending_commit(lock).unwrap();
        let Dispatch::Write(w) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        ime.ack(w.token, result).unwrap();
        ime.take_learning()
    }
    fn learn(store: &mut LearningStore, ime: &mut ImeTransaction, semantics: Semantics) -> EventId {
        let sample = ack(ime, WriteResult::Applied).unwrap();
        store.record(sample, ime, semantics).unwrap()
    }
    fn word() -> EntryKey {
        EntryKey::new(Class::FrequentWord, None, "你好".into()).unwrap()
    }

    #[test]
    fn personal_bigram_decay_undo_and_privacy_controls() {
        let mut ime = editor();
        let mut store = LearningStore::new(1, 10).unwrap();
        let key = EntryKey::new(Class::Association, Some("世界".into()), "你好".into()).unwrap();
        let start = 1_700_000_000;
        let half = 30 * 86400;
        assert_eq!(store.decayed_frequency(&key, start), 0.0);
        assert_eq!(store.last_used(&key), None);
        assert_eq!(store.undo_last(), Ok(false));
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        store
            .record_at(
                sample,
                &ime,
                Semantics::Association {
                    previous: "世界".into(),
                },
                None,
                start,
            )
            .unwrap();
        assert_eq!(store.frequency(&key), 1);
        assert_eq!(store.last_used(&key), Some(start));
        assert_eq!(store.decayed_frequency(&key, start - 1), 1.0);
        assert_eq!(store.decayed_frequency(&key, start + half), 0.5);
        assert_eq!(store.decayed_frequency(&key, start + 2 * half), 0.25);
        let snapshot = store.export();
        let mut peer = LearningStore::new(1, 20).unwrap();
        peer.merge(snapshot.clone()).unwrap();
        assert_eq!(peer.decayed_frequency(&key, start + half), 0.5);
        assert_eq!(peer.undo_last(), Ok(false));
        assert_eq!(store.undo_last(), Ok(true));
        store.merge(snapshot).unwrap();
        assert_eq!(store.decayed_frequency(&key, start), 0.0);
        store.pause(Class::Association, true);
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            store.record_at(
                sample,
                &ime,
                Semantics::Association {
                    previous: "世界".into()
                },
                None,
                start
            ),
            Err(Error::Paused)
        );
        store.pause(Class::Association, false);
        store.delete_key(&key).unwrap();
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            store.record_at(
                sample,
                &ime,
                Semantics::Association {
                    previous: "世界".into()
                },
                None,
                start
            ),
            Err(Error::Deleted)
        );
        peer.delete_all().unwrap();
        assert_eq!(peer.decayed_frequency(&key, start), 0.0);
    }

    #[test]
    fn years_in_future_receive_no_recency_and_sync_preserves_identity() {
        let mut ime = editor();
        let mut store = LearningStore::new(1, 10).unwrap();
        learn(&mut store, &mut ime, Semantics::FrequentWord);
        let now = 1_700_000_000;
        let future = now + 5 * 365 * 86400;
        let mut value = serde_json::to_value(store.export()).unwrap();
        value["events"][0]["used_at"] = serde_json::json!(future);
        let snapshot = Snapshot::decode(&value.to_string()).unwrap();
        let mut peer = LearningStore::new(1, 20).unwrap();
        peer.merge(snapshot.clone()).unwrap();
        peer.merge(snapshot.clone()).unwrap();
        assert_eq!(peer.frequency(&word()), 1);
        assert_eq!(peer.last_used(&word()), Some(future));
        assert_eq!(peer.decayed_frequency(&word(), now), 0.0);
        assert_eq!(peer.decayed_frequency(&word(), future - 86401), 0.0);
        assert_eq!(peer.decayed_frequency(&word(), future - 86400), 1.0);
        assert_eq!(peer.decayed_frequency(&word(), future), 1.0);
        assert_eq!(
            serde_json::to_value(peer.export()).unwrap()["events"],
            serde_json::to_value(snapshot).unwrap()["events"]
        );
    }

    #[test]
    fn legacy_untimed_events_do_not_gain_permanent_recency() {
        let mut ime = editor();
        let mut store = LearningStore::new(1, 10).unwrap();
        learn(&mut store, &mut ime, Semantics::FrequentWord);
        let mut value = serde_json::to_value(store.export()).unwrap();
        value["events"][0]
            .as_object_mut()
            .unwrap()
            .remove("used_at");
        let snapshot = Snapshot::decode(&value.to_string()).unwrap();
        let mut peer = LearningStore::new(1, 20).unwrap();
        peer.merge(snapshot).unwrap();
        assert_eq!(peer.frequency(&word()), 1);
        assert_eq!(peer.decayed_frequency(&word(), 1_700_000_000), 0.0);
    }

    #[test]
    fn confirmed_samples_count_once_per_event_and_undo_is_an_idempotent_inverse() {
        let mut ime = editor();
        let mut store = LearningStore::new(1, 10).unwrap();
        let first = learn(&mut store, &mut ime, Semantics::FrequentWord);
        let second = learn(&mut store, &mut ime, Semantics::FrequentWord);
        assert_ne!(first, second);
        assert_eq!(store.frequency(&word()), 2);
        assert_eq!(store.undo(first), Ok(true));
        assert_eq!(store.undo(first), Ok(false));
        assert_eq!(store.frequency(&word()), 1);
        let snapshot = store.export();
        store.merge(snapshot.clone()).unwrap();
        store.merge(snapshot).unwrap();
        assert_eq!(store.frequency(&word()), 1);
        assert_eq!(store.export().undone(), &[first]);
        assert!(ime.take_learning().is_none());
    }
    #[test]
    fn classes_are_independent_and_pause_does_not_destroy_existing_frequencies() {
        let mut ime = editor();
        let mut store = LearningStore::new(1, 10).unwrap();
        learn(&mut store, &mut ime, Semantics::FrequentWord);
        learn(
            &mut store,
            &mut ime,
            Semantics::PersonalCorrection {
                original: "拟好".into(),
            },
        );
        learn(
            &mut store,
            &mut ime,
            Semantics::Association {
                previous: "世界".into(),
            },
        );
        for (class, context) in [
            (Class::FrequentWord, None),
            (Class::PersonalCorrection, Some("拟好")),
            (Class::Association, Some("世界")),
        ] {
            assert_eq!(
                store.frequency(
                    &EntryKey::new(class, context.map(str::to_owned), "你好".into()).unwrap()
                ),
                1
            );
            store.pause(class, true);
            let sample = ack(&mut ime, WriteResult::Applied).unwrap();
            let semantics = match class {
                Class::FrequentWord => Semantics::FrequentWord,
                Class::PersonalCorrection => Semantics::PersonalCorrection {
                    original: "拟好".into(),
                },
                Class::Association => Semantics::Association {
                    previous: "世界".into(),
                },
            };
            assert_eq!(store.record(sample, &ime, semantics), Err(Error::Paused));
            store.pause(class, false);
        }
        assert_eq!(store.record_count(), 3);
    }
    #[test]
    fn unknown_cancelled_restricted_disabled_and_stale_authorizations_do_not_learn() {
        for result in [WriteResult::OutcomeUnknown, WriteResult::NotApplied] {
            assert!(ack(&mut editor(), result).is_none());
        }
        let mut store = LearningStore::new(1, 10).unwrap();
        for field in [FieldKind::Password, FieldKind::Unknown, FieldKind::Normal] {
            let mut ime = editor();
            let sample = ack(&mut ime, WriteResult::Applied).unwrap();
            ime.enter_editor(
                PrivacyPolicy {
                    field,
                    allow_personalization: false,
                },
                Target::Verified,
            )
            .unwrap();
            assert_eq!(
                store.record(sample, &ime, Semantics::FrequentWord),
                Err(Error::PrivacyDenied)
            );
            ime.refresh(0..0, "raw", "", "").unwrap();
            ime.cancel().unwrap();
            assert!(ime.take_learning().is_none());
        }
        let mut ime = editor();
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        ime.refresh(0..0, "manual", "", "").unwrap();
        assert_eq!(
            store.record(sample, &ime, Semantics::FrequentWord),
            Err(Error::StaleSample)
        );
        assert_eq!(store.record_count(), 0);
    }
    #[test]
    fn imported_undo_can_arrive_before_its_event_without_resurrection() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, 10).unwrap();
        let id = learn(&mut a, &mut ime, Semantics::FrequentWord);
        let before = a.export();
        a.undo(id).unwrap();
        let undone = a.export();
        let mut b = LearningStore::new(1, 20).unwrap();
        b.merge(undone).unwrap();
        b.merge(before.clone()).unwrap();
        b.merge(before).unwrap();
        assert_eq!(b.frequency(&word()), 0);
        assert_eq!(b.export().undone(), &[id]);
    }
    #[test]
    fn permanent_key_delete_purges_text_and_wins_over_late_offline_events() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, 10).unwrap();
        learn(&mut a, &mut ime, Semantics::FrequentWord);
        let before = a.export();
        let deletion = a.delete_key(&word()).unwrap();
        assert_eq!(a.delete_key(&word()), Ok(deletion));
        let encoded = a.export().encode().unwrap();
        assert!(!encoded.contains("你好"));
        let mut offline = LearningStore::new(1, 20).unwrap();
        offline.merge(before.clone()).unwrap();
        learn(&mut offline, &mut ime, Semantics::FrequentWord);
        a.merge(offline.export()).unwrap();
        assert_eq!(a.frequency(&word()), 0);
        offline.merge(a.export()).unwrap();
        offline.merge(before).unwrap();
        assert_eq!(offline.frequency(&word()), 0);
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            offline.record(sample, &ime, Semantics::FrequentWord),
            Err(Error::Deleted)
        );
        assert_eq!(
            a.export().encode().unwrap(),
            offline.export().encode().unwrap()
        );
    }
    #[test]
    fn delete_all_is_a_syncable_irreversible_dataset_tombstone() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, 10).unwrap();
        learn(&mut a, &mut ime, Semantics::FrequentWord);
        let old = a.export();
        a.delete_all().unwrap();
        a.merge(old.clone()).unwrap();
        assert!(a.export().erased());
        assert_eq!(a.record_count(), 0);
        assert!(!a.export().encode().unwrap().contains("你好"));
        let mut b = LearningStore::new(1, 20).unwrap();
        b.merge(old).unwrap();
        b.merge(a.export()).unwrap();
        assert!(b.export().erased());
        assert_eq!(b.record_count(), 0);
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            b.record(sample, &ime, Semantics::FrequentWord),
            Err(Error::Erased)
        );
    }
    #[test]
    fn snapshots_exclude_runtime_and_merge_does_not_import_pause_or_authority() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, u128::MAX).unwrap();
        let id = learn(&mut a, &mut ime, Semantics::FrequentWord);
        a.pause(Class::FrequentWord, true);
        let encoded = a.export().encode().unwrap();
        for runtime in [
            "session",
            "scope",
            "editor",
            "candidate",
            "paused",
            "audio",
            "token",
        ] {
            assert!(!encoded.contains(runtime));
        }
        let snapshot = Snapshot::decode(&encoded).unwrap();
        let mut b = LearningStore::new(1, 20).unwrap();
        b.merge(snapshot).unwrap();
        assert!(!b.is_paused(Class::FrequentWord));
        assert_eq!(b.frequency(&word()), 1);
        let new_id = learn(&mut b, &mut ime, Semantics::FrequentWord);
        assert!(new_id.sequence > id.sequence);
        let mut wrong = LearningStore::new(2, 20).unwrap();
        assert_eq!(wrong.merge(a.export()), Err(Error::WrongDataset));
    }
    #[test]
    fn invalid_snapshots_conflicts_and_budget_fail_atomically() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, 10).unwrap();
        learn(&mut a, &mut ime, Semantics::FrequentWord);
        let saved = a.export().encode().unwrap();
        let mut conflict = a.export();
        conflict.events[0].key.word = "冲突".into();
        assert_eq!(a.merge(conflict), Err(Error::Conflict));
        assert_eq!(a.export().encode().unwrap(), saved);
        let mut bad = a.export();
        bad.clock = 0;
        assert_eq!(a.merge(bad), Err(Error::InvalidSnapshot));
        let mut large = a.export();
        large.undone = vec![
            EventId {
                replica: 99,
                sequence: 1
            };
            LearningStore::MAX_RECORDS
        ];
        assert_eq!(a.merge(large), Err(Error::Limit));
        assert_eq!(a.export().encode().unwrap(), saved);
        let mut full = a.export();
        full.events.clear();
        full.clock = 4096;
        full.undone = (1..=4096)
            .map(|sequence| EventId {
                replica: 99,
                sequence,
            })
            .collect();
        let mut b = LearningStore::new(1, 20).unwrap();
        b.merge(full).unwrap();
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            b.record(sample, &ime, Semantics::FrequentWord),
            Err(Error::Limit)
        );
        assert_eq!(b.delete_key(&word()), Err(Error::Limit));
        a.clock = u64::MAX;
        let sample = ack(&mut ime, WriteResult::Applied).unwrap();
        assert_eq!(
            a.record(sample, &ime, Semantics::FrequentWord),
            Err(Error::CounterExhausted)
        );
        assert!(matches!(
            Snapshot::decode(&" ".repeat(Snapshot::MAX_BYTES + 1)),
            Err(Error::Limit)
        ));
        assert!(EntryKey::new(
            Class::PersonalCorrection,
            Some("你好".into()),
            "你好".into()
        )
        .is_err());
        assert!(EntryKey::new(Class::FrequentWord, None, "a".repeat(129)).is_err());
    }
    #[test]
    fn schema_identity_collisions_and_delete_merge_orders_are_checked() {
        let mut ime = editor();
        let mut a = LearningStore::new(1, 10).unwrap();
        let id = learn(&mut a, &mut ime, Semantics::FrequentWord);
        let before = a.export();
        let saved = before.encode().unwrap();
        let mut bad = before.clone();
        bad.version = 2;
        assert_eq!(a.merge(bad), Err(Error::InvalidSnapshot));
        let mut bad = before.clone();
        bad.events[0].id.replica = 0;
        assert_eq!(a.merge(bad), Err(Error::InvalidSnapshot));
        let mut bad = before.clone();
        bad.deletions.push(Deletion {
            id,
            key_hash: word().fingerprint(),
        });
        assert_eq!(a.merge(bad), Err(Error::Conflict));
        assert_eq!(a.export().encode().unwrap(), saved);
        a.delete_key(&word()).unwrap();
        let mut b = LearningStore::new(1, 20).unwrap();
        b.merge(a.export()).unwrap();
        b.merge(before.clone()).unwrap();
        let mut c = LearningStore::new(1, 30).unwrap();
        c.merge(before).unwrap();
        c.merge(a.export()).unwrap();
        assert_eq!(b.export().encode().unwrap(), c.export().encode().unwrap());
        assert_eq!(b.frequency(&word()), 0);
        let mut bad = a.export();
        let mut another = bad.deletions[0].clone();
        another.key_hash = EntryKey::new(Class::FrequentWord, None, "其它".into())
            .unwrap()
            .fingerprint();
        bad.deletions.push(another);
        assert_eq!(a.merge(bad), Err(Error::Conflict));
        let mut bad = a.export();
        bad.erased = true;
        assert_eq!(a.merge(bad), Err(Error::InvalidSnapshot));
    }

    #[test]
    fn deterministic_1000_event_inverse_merge_baseline() {
        let mut a = LearningStore::new(1, 10).unwrap();
        let mut b = LearningStore::new(1, 20).unwrap();
        let mut ime = editor();
        for n in 0..1000 {
            let id = learn(&mut a, &mut ime, Semantics::FrequentWord);
            if n % 5 == 0 {
                a.undo(id).unwrap();
            }
            if n % 100 == 0 {
                let snapshot = a.export();
                b.merge(snapshot.clone()).unwrap();
                b.merge(snapshot).unwrap();
            }
        }
        b.merge(a.export()).unwrap();
        a.merge(b.export()).unwrap();
        assert_eq!(a.frequency(&word()), 800);
        assert_eq!(b.frequency(&word()), 800);
        assert_eq!(a.export().undone().len(), 200);
        assert_eq!(a.export().encode().unwrap(), b.export().encode().unwrap());
    }
}
