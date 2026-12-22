//! Independent local sidecar: no Rime DB access, network or content logging.
pub mod persistence;
use serde::{Deserialize, Serialize};
// A bounded event ledger makes undo subtract the ORIGINAL decayed contribution exactly.
use super::rank32::{Row, PERSONAL};
use crate::ime_transaction::{
    DataUse, ImeTransaction, LearningSample, Phase, PrivacyPolicy, Scope,
};
use std::collections::{hash_map::RandomState, BTreeMap};
use std::hash::BuildHasher;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Namespace {
    Learned,
    Correction,
    Phrase,
    Contact,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    namespace: Namespace,
    schema: u64,
    mode: u8,
    reading: String,
    word: String,
    context: Option<String>,
}
impl Key {
    pub fn new(
        namespace: Namespace,
        schema: u64,
        mode: u8,
        reading: &str,
        word: &str,
        context: Option<&str>,
    ) -> Option<Self> {
        if reading.is_empty()
            || reading.len() > 64
            || !reading
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'\'')
            || word.is_empty()
            || word.len() > 512
            || word.chars().count() > 128
            || context.is_some_and(|c| c.chars().count() > 2)
        {
            return None;
        }
        Some(Self {
            namespace,
            schema,
            mode,
            reading: reading.into(),
            word: word.into(),
            context: context.map(Into::into),
        })
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Select { exact: bool },
    Reject { context: bool },
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Event {
    key: Key,
    day: f64,
    kind: Kind,
}
#[derive(Clone)]
pub struct Checkpoint {
    epoch: u64,
    events: BTreeMap<u64, Event>,
}
#[derive(Default, Clone)]
pub struct Store {
    // Effective age and the corresponding UTC day. Never persist an Instant.
    anchor: Option<(f64, f64)>,
    version: u64,
    events: BTreeMap<u64, Event>,
    index: BTreeMap<u64, Vec<u64>>,
    hash_builder: RandomState,
    next: u64,
    epoch: u64,
    last_sample: Option<Scope>, // actor-scoped one-shot ack proof; not a caller-provided success bool
}
/// Immutable, bounded evidence for one candidate request. Callers must supply the
/// current ledger revision and editor scope, so deletion and editor changes revoke it.
pub(crate) struct NativeSnapshot {
    version: u64,
    scope: Scope,
    scores: BTreeMap<String, i32>,
}
impl NativeSnapshot {
    pub(crate) fn score(
        &self,
        policy: PrivacyPolicy,
        scope: Scope,
        version: u64,
        word: &str,
    ) -> i32 {
        if !policy.permits(DataUse::Learning)
            || !policy.permits(DataUse::Context)
            || self.scope != scope
            || self.version != version
        {
            return 0;
        }
        self.scores.get(word).copied().unwrap_or(0)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Privacy,
    Stale,
    Limit,
    Invalid,
    Missing,
}
pub fn decayed(value: f64, then: f64, now: f64, half_life: f64, cap: f64) -> f64 {
    if !value.is_finite()
        || !then.is_finite()
        || !now.is_finite()
        || !half_life.is_finite()
        || half_life <= 0.
        || !cap.is_finite()
        || cap < 0.
    {
        return 0.;
    }
    (value.max(0.) * (-(now - then).max(0.) / half_life).exp2()).min(cap)
}
/// Use monotonic time within a process. Hosts may seed from a validated persisted age, never
/// untrusted wall timestamps. Large jumps are held until explicitly reconciled by the host.
#[derive(Default)]
pub struct AgeClock {
    day: f64,
    previous: Option<f64>,
    pub anomalous: bool,
}
impl AgeClock {
    pub fn observe(&mut self, wall_day: f64, trusted: bool) -> f64 {
        if !wall_day.is_finite() || !trusted {
            self.anomalous = true;
            return self.day;
        }
        if let Some(p) = self.previous {
            let delta = wall_day - p;
            if !(0. ..=366.).contains(&delta) {
                self.anomalous = true;
                return self.day;
            }
            self.day += delta;
        }
        self.previous = Some(wall_day);
        self.day
    }
    pub fn reconcile(&mut self, trusted_elapsed_days: f64, wall_day: f64) -> bool {
        if !trusted_elapsed_days.is_finite()
            || trusted_elapsed_days < 0.
            || !wall_day.is_finite()
            || !(self.day + trusted_elapsed_days).is_finite()
        {
            return false;
        }
        self.day += trusted_elapsed_days;
        self.previous = Some(wall_day);
        self.anomalous = false;
        true
    }
}
#[derive(Default)]
struct Counter {
    value: f64,
    day: f64,
}
impl Counter {
    fn increment(&mut self, day: f64, half_life: f64, cap: f64) {
        self.value = (decayed(self.value, self.day, day, half_life, cap) + 1.).min(cap);
        self.day = day;
    }
    fn at(&self, day: f64, half_life: f64, cap: f64) -> f64 {
        decayed(self.value, self.day, day, half_life, cap)
    }
}
impl Store {
    /// Only acknowledged learned selections participate. Phrase/contact adapters
    /// keep their own authorization and cannot enter this snapshot implicitly.
    pub(crate) fn native_snapshot(
        &self,
        policy: PrivacyPolicy,
        scope: Scope,
        schema: u64,
        mode: u8,
        reading: &str,
        day: f64,
    ) -> NativeSnapshot {
        let mut snapshot = NativeSnapshot {
            version: self.version,
            scope,
            scores: BTreeMap::new(),
        };
        if !policy.permits(DataUse::Learning)
            || !policy.permits(DataUse::Context)
            || !day.is_finite()
        {
            return snapshot;
        }
        for event in self.events.values() {
            let key = &event.key;
            if key.namespace != Namespace::Learned
                || key.schema != schema
                || key.mode != mode
                || key.reading != reading
                || snapshot.scores.contains_key(&key.word)
            {
                continue;
            }
            let Some(key) = Key::new(Namespace::Learned, schema, mode, reading, &key.word, None) else {
                continue;
            };
            let row = self.features(policy, &key, day);
            let score = (600. * row.get(18).unwrap_or(0.)
                + 100. * row.get(21).unwrap_or(0.)
                - 2000. * row.get(22).unwrap_or(0.)) as i32;
            snapshot.scores.insert(key.word, score.clamp(-2000, 600));
        }
        snapshot
    }
    /// Process-local persistent-state revision, including ack and deletion barriers.
    pub fn dirty_version(&self) -> u64 {
        self.version
    }
    fn changed(&mut self) {
        self.version = self
            .version
            .checked_add(1)
            .expect("personal version exhausted");
    }
    // Randomized hash is only an in-memory index, never identity/anonymization/telemetry.
    // Full semantic keys are still compared in every collision bucket.
    fn fingerprint(&self, key: &Key) -> u64 {
        self.hash_builder
            .hash_one((key.namespace, key.schema, key.mode, &key.reading, &key.word))
    }
    fn rebuild_index(&mut self) {
        self.index.clear();
        for (id, e) in &self.events {
            let hash = self.fingerprint(&e.key);
            self.index.entry(hash).or_default().push(*id);
        }
    }
    pub const MAX_EVENTS: usize = 4096;
    /// Read-only, explicit-selection evidence for a user-confirmed dictionary adapter.
    /// Never harvest paste/context or guess pronunciation. Three independent monotonic
    /// days are required; rejection after selection suppresses promotion. No userdb writes.
    pub fn confirmed_words(
        &self,
        policy: PrivacyPolicy,
        schema: u64,
        mode: u8,
        day: f64,
    ) -> Vec<(String, String)> {
        if Self::gate(policy).is_err() || !day.is_finite() || day < self.latest_day() {
            return Vec::new();
        }
        let mut groups: BTreeMap<&Key, (std::collections::BTreeSet<u64>, f64, bool)> =
            BTreeMap::new();
        for event in self.events.values().filter(|e| {
            e.key.namespace == Namespace::Learned
                && e.key.schema == schema
                && e.key.mode == mode
                && e.key.context.is_none()
                && day >= e.day
                && day - e.day <= 30.
        }) {
            let entry = groups
                .entry(&event.key)
                .or_insert_with(|| (Default::default(), event.day, false));
            match event.kind {
                Kind::Select { .. } => {
                    entry.0.insert(event.day.floor() as u64);
                    entry.1 = event.day;
                    entry.2 = false;
                }
                Kind::Reject { .. } => entry.2 = true,
            }
        }
        groups
            .into_iter()
            .filter(|(_, (days, last, rejected))| days.len() >= 3 && !rejected && day - last <= 7.)
            .take(64)
            .map(|(key, _)| (key.reading.clone(), key.word.clone()))
            .collect()
    }
    /// Read-only L2 view. Keyboard recall uses the active full-pinyin namespace; voice
    /// needs no pronunciation and requires repeated recent selections. A latest rejection
    /// suppresses that semantic key until the user explicitly selects it again.
    pub(crate) fn lexicon_terms(
        &self,
        policy: PrivacyPolicy,
        day: f64,
        reading: Option<(&str, u64)>,
        output: &mut crate::ime_context_lexicon::LearnedTerms,
    ) {
        if Self::gate(policy).is_err() || !day.is_finite() {
            return;
        }
        let mut groups = BTreeMap::<&Key, (u32, f64, bool)>::new();
        for event in self.events.values().filter(|e| {
            e.key.namespace == Namespace::Learned
                && e.key.context.is_none()
                && (0. ..=30.).contains(&(day - e.day))
                && reading.is_none_or(|(reading, schema)| {
                    e.key.schema == schema
                        && e.key.mode == 0
                        && e.key
                            .reading
                            .bytes()
                            .filter(|b| *b != b'\'')
                            .eq(reading.bytes())
                })
        }) {
            let row = groups.entry(&event.key).or_default();
            match event.kind {
                Kind::Select { .. } => {
                    row.0 += 1;
                    row.1 += decayed(1., event.day, day, 7., 1.);
                    row.2 = false;
                }
                Kind::Reject { .. } => row.2 = true,
            }
        }
        if reading.is_none() {
            for (key, (_, _, rejected)) in &groups {
                if *rejected {
                    output.remove(&key.word);
                }
            }
        }
        for (key, (count, weight, rejected)) in groups {
            if !rejected && (reading.is_some() || count >= 2) {
                output.add(&key.word, (weight * 100.).ceil() as u32);
            }
        }
    }

    pub(crate) fn resume_day(&mut self) -> f64 {
        let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
            return self.latest_day();
        };
        self.resume_at(now.as_secs_f64() / 86400.)
    }
    fn resume_at(&mut self, wall: f64) -> f64 {
        let floor = self.latest_day();
        let (day, previous) = self.anchor.unwrap_or((floor.floor() + wall.fract(), wall));
        let mut clock = AgeClock {
            day,
            previous: Some(previous),
            anomalous: false,
        };
        let effective = clock.observe(wall, true).max(floor);
        // Keep the last good anchor on rollback or an implausible leap. A corrected
        // system clock can catch up without counting the same interval twice.
        if !clock.anomalous {
            self.anchor = Some((effective, wall));
        }
        effective
    }
    pub(crate) fn checkpoint_age(&mut self, day: f64) {
        if let Some((age, wall)) = self.anchor {
            let elapsed = (day - age).max(0.);
            self.anchor = Some((age + elapsed, wall + elapsed));
        }
    }
    pub fn latest_day(&self) -> f64 {
        self.events.values().map(|e| e.day).fold(0., f64::max)
    }
    fn gate(policy: PrivacyPolicy) -> Result<(), Error> {
        if policy.permits(DataUse::Learning) {
            Ok(())
        } else {
            Err(Error::Privacy)
        }
    }
    fn add(&mut self, key: Key, day: f64, kind: Kind) -> Result<u64, Error> {
        if !day.is_finite()
            || day < 0.
            || self
                .events
                .last_key_value()
                .is_some_and(|(_, e)| day < e.day)
        {
            return Err(Error::Invalid);
        }
        if self.next == u64::MAX {
            return Err(Error::Limit);
        }
        // Repeated same-day tapping is not independent support and cannot inflate the count.
        if self
            .events
            .values()
            .filter(|e| {
                e.key == key
                    && e.day.floor() == day.floor()
                    && match (e.kind, kind) {
                        (Kind::Select { .. }, Kind::Select { .. }) => true,
                        (Kind::Reject { context: a }, Kind::Reject { context: b }) => a == b,
                        _ => false,
                    }
            })
            .count()
            >= 8
        {
            return Err(Error::Limit);
        }
        // Bounded sliding undo window. Expired IDs never alias newly admitted events.
        if self.events.len() >= Self::MAX_EVENTS {
            self.events.pop_first();
            self.rebuild_index();
        }
        self.next += 1;
        let hash = self.fingerprint(&key);
        self.index.entry(hash).or_default().push(self.next);
        self.events.insert(self.next, Event { key, day, kind });
        self.changed();
        Ok(self.next)
    }
    /// Only called synchronously beside the existing LearningStore consume, after Applied.
    /// Automatic default-top1 acceptance must pass explicit=false (weight zero).
    pub fn record(
        &mut self,
        sample: &LearningSample,
        ime: &ImeTransaction,
        key: Key,
        day: f64,
        explicit: bool,
        exact: bool,
    ) -> Result<Option<u64>, Error> {
        Self::gate(ime.policy())?;
        let before = sample.scope();
        let now = ime.scope();
        if ime.phase() != Phase::Acked
            || before.session_id != now.session_id
            || before.editor_generation != now.editor_generation
            || before.context_revision.checked_add(1) != Some(now.context_revision)
            || self.last_sample == Some(before)
            || sample.text() != key.word
        {
            return Err(Error::Stale);
        }
        if !explicit {
            self.last_sample = Some(before);
            self.changed();
            return Ok(None);
        }
        let id = self.add(key.clone(), day, Kind::Select { exact })?;
        self.last_sample = Some(before);
        // A later selection masks matching soft rejections at query time. Keep their bounded
        // events so undoing THIS selection restores prior rejection memory without subtracting
        // an undecayed unit or resurrecting a globally blocked word.
        Ok(Some(id))
    }
    /// Explicit local user command only. Exposure/refresh/backspace have NO entry point here.
    pub fn reject(
        &mut self,
        policy: PrivacyPolicy,
        key: Key,
        day: f64,
        context_scope: bool,
    ) -> Result<u64, Error> {
        Self::gate(policy)?;
        if context_scope && key.context.is_none() {
            return Err(Error::Invalid);
        }
        self.add(
            key,
            day,
            Kind::Reject {
                context: context_scope,
            },
        )
    }
    pub fn features(&self, policy: PrivacyPolicy, key: &Key, day: f64) -> Row {
        let mut row = Row::default();
        if Self::gate(policy).is_err() || !day.is_finite() {
            return row;
        } // BEFORE any lookup
        let mut freq = Counter::default();
        let mut exact = Counter::default();
        let mut ctx = Counter::default();
        let mut rr = Counter::default();
        let mut rc = Counter::default();
        let mut recent: Option<f64> = None;
        let mut days = [f64::NEG_INFINITY; 4];
        let ids = self
            .index
            .get(&self.fingerprint(key))
            .map_or(&[][..], Vec::as_slice);
        for id in ids {
            let Some(e) = self.events.get(id) else {
                continue;
            };
            if e.key.namespace != key.namespace
                || e.key.schema != key.schema
                || e.key.mode != key.mode
                || e.key.reading != key.reading
                || e.key.word != key.word
            {
                continue;
            }
            match e.kind {
                Kind::Select { exact: is_exact } => {
                    freq.increment(e.day, 30., 256.);
                    rr = Counter::default();
                    if is_exact {
                        exact.increment(e.day, 30., 256.);
                    }
                    if key.context.is_some() && e.key.context == key.context {
                        ctx.increment(e.day, 14., 64.);
                        rc = Counter::default();
                    }
                    recent = Some(recent.map_or(e.day, |r| r.max(e.day)));
                    if day - e.day <= 30. && !days.contains(&e.day.floor()) {
                        let min = (0..4)
                            .min_by(|a, b| days[*a].total_cmp(&days[*b]))
                            .unwrap_or(0);
                        days[min] = days[min].max(e.day.floor());
                    }
                }
                Kind::Reject { context: false } => rr.increment(e.day, 7., 8.),
                Kind::Reject { context: true }
                    if key.context.is_some() && e.key.context == key.context =>
                {
                    rc.increment(e.day, 3., 8.)
                }
                _ => (),
            }
        }
        let log = |v: f64, cap: f64| (v.min(cap).ln_1p() / cap.ln_1p()) as f32;
        row.set(18, log(freq.at(day, 30., 256.), 256.));
        row.set(19, log(exact.at(day, 30., 256.), 256.));
        if key.context.is_some() {
            row.set(20, log(ctx.at(day, 14., 64.), 64.));
            row.set(23, log(rc.at(day, 3., 8.), 8.));
        }
        row.set(
            21,
            recent.map_or(0., |r| decayed(1., r, day, 7., 1.)) as f32,
        );
        row.set(22, log(rr.at(day, 7., 8.), 8.));
        // Match flags require separate explicit phrase/contact authorization adapters.
        // Without those adapters they remain MISSING, not a fabricated observed false.
        row.set(
            31,
            days.iter().filter(|d| d.is_finite()).count() as f32 / 4.,
        );
        row
    }
    pub fn apply_features(&self, policy: PrivacyPolicy, key: &Key, day: f64, row: &mut Row) {
        row.clear_personal();
        let f = self.features(policy, key, day);
        for i in 0..32 {
            if (PERSONAL | (1 << 22) | (1 << 23)) & (1 << i) != 0 {
                if let Some(v) = f.get(i) {
                    row.set(i, v);
                }
            }
        }
    }
    pub fn undo(&mut self, policy: PrivacyPolicy, id: u64) -> Result<bool, Error> {
        Self::gate(policy)?;
        let Some(e) = self.events.remove(&id) else {
            return Ok(false);
        };
        let hash = self.fingerprint(&e.key);
        if let Some(ids) = self.index.get_mut(&hash) {
            ids.retain(|x| *x != id);
            if ids.is_empty() {
                self.index.remove(&hash);
            }
        }
        self.changed();
        Ok(true)
    }
    pub fn checkpoint(&self, policy: PrivacyPolicy) -> Result<Checkpoint, Error> {
        Self::gate(policy)?;
        Ok(Checkpoint {
            epoch: self.epoch,
            events: self.events.clone(),
        })
    }
    pub fn restore(&mut self, policy: PrivacyPolicy, checkpoint: Checkpoint) -> Result<(), Error> {
        Self::gate(policy)?;
        if checkpoint.epoch != self.epoch {
            return Err(Error::Stale);
        }
        if self.events != checkpoint.events {
            self.events = checkpoint.events;
            self.rebuild_index();
            self.changed();
        }
        Ok(())
    }
    pub fn forget_word(&mut self, word: &str) {
        self.events.retain(|_, e| {
            e.key.word != word || matches!(e.key.namespace, Namespace::Contact | Namespace::Phrase)
        });
        self.changed();
        self.epoch = self.epoch.saturating_add(1);
        self.rebuild_index();
    }
    pub fn revoke_namespace(&mut self, namespace: Namespace) {
        self.events.retain(|_, e| e.key.namespace != namespace);
        self.changed();
        self.epoch = self.epoch.saturating_add(1);
        self.rebuild_index();
    }
    pub fn clear(&mut self) {
        self.events.clear();
        self.index.clear();
        self.epoch = self.epoch.saturating_add(1); /* keep replay barrier */
        self.changed();
    }
    pub fn len(&self, policy: PrivacyPolicy) -> Result<usize, Error> {
        Self::gate(policy)?;
        Ok(self.events.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::FieldKind;
    fn p() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    fn key(reading: &str) -> Key {
        Key::new(Namespace::Learned, 1, 0, reading, "你好", None).unwrap()
    }
    #[test]
    fn native_snapshot_rejects_stale_revision_scope_privacy_and_namespace() {
        let mut s = Store::default();
        let scope = ImeTransaction::new(crate::ime_transaction::SessionId(7)).scope();
        let k = key("nihao");
        let id = s.add(k, 0., Kind::Select { exact: false }).unwrap();
        let snapshot = s.native_snapshot(p(), scope, 1, 0, "nihao", 0.);
        let version = s.dirty_version();
        assert!(snapshot.score(p(), scope, version, "你好") > 0);
        let mut stale = scope;
        stale.editor_generation += 1;
        assert_eq!(snapshot.score(p(), stale, version, "你好"), 0);
        stale = scope;
        stale.context_revision += 1;
        assert_eq!(snapshot.score(p(), stale, version, "你好"), 0);
        stale = scope;
        stale.session_id = crate::ime_transaction::SessionId(8);
        assert_eq!(snapshot.score(p(), stale, version, "你好"), 0);
        let sensitive = PrivacyPolicy { field: FieldKind::Password, ..p() };
        assert_eq!(snapshot.score(sensitive, scope, version, "你好"), 0);
        let denied = PrivacyPolicy { allow_personalization: false, ..p() };
        assert_eq!(snapshot.score(denied, scope, version, "你好"), 0);
        assert_eq!(s.native_snapshot(denied, scope, 1, 0, "nihao", 0.).score(p(), scope, version, "你好"), 0);
        assert_eq!(s.native_snapshot(p(), scope, 2, 0, "nihao", 0.).score(p(), scope, version, "你好"), 0);
        s.undo(p(), id).unwrap();
        assert_eq!(snapshot.score(p(), scope, s.dirty_version(), "你好"), 0);
        s.add(key("nihao"), 0., Kind::Select { exact: false }).unwrap();
        let snapshot = s.native_snapshot(p(), scope, 1, 0, "nihao", 0.);
        s.forget_word("你好");
        assert_eq!(snapshot.score(p(), scope, s.dirty_version(), "你好"), 0);
        let other = Key::new(Namespace::Contact, 1, 0, "nihao", "你好", None).unwrap();
        s.add(other, 0., Kind::Select { exact: false }).unwrap();
        assert_eq!(s.native_snapshot(p(), scope, 1, 0, "nihao", 0.).score(p(), scope, s.dirty_version(), "你好"), 0);
        s.clear();
        assert_eq!(snapshot.score(p(), scope, s.dirty_version(), "你好"), 0);
    }
    #[test]
    fn ime_new_word_confirmation_requires_independent_days_and_forgets_pollution() {
        let mut s = Store::default();
        let k = Key::new(Namespace::Learned, 9, 2, "rust", "Rust", None).unwrap();
        for _ in 0..3 {
            s.add(k.clone(), 0., Kind::Select { exact: false }).unwrap();
        }
        assert!(s.confirmed_words(p(), 9, 2, 0.).is_empty());
        s.add(k.clone(), 1., Kind::Select { exact: false }).unwrap();
        s.add(k.clone(), 2., Kind::Select { exact: false }).unwrap();
        assert_eq!(
            s.confirmed_words(p(), 9, 2, 2.),
            vec![("rust".into(), "Rust".into())]
        );
        assert!(s.confirmed_words(p(), 8, 2, 2.).is_empty());
        assert!(s.confirmed_words(p(), 9, 0, 2.).is_empty());
        assert!(s.confirmed_words(p(), 9, 2, 10.).is_empty());
        let rejection = s.reject(p(), k, 3., false).unwrap();
        assert!(s.confirmed_words(p(), 9, 2, 3.).is_empty());
        s.undo(p(), rejection).unwrap();
        assert_eq!(s.confirmed_words(p(), 9, 2, 3.).len(), 1);
        let private = PrivacyPolicy {
            field: crate::ime_transaction::FieldKind::Password,
            allow_personalization: true,
        };
        assert!(s.confirmed_words(private, 9, 2, 3.).is_empty());
        s.forget_word("Rust");
        assert!(s.confirmed_words(p(), 9, 2, 3.).is_empty());
    }
    #[test]
    fn lazy_decay_undo_and_reselection_restore_rejection_exactly() {
        let mut s = Store::default();
        let k = key("nihao");
        s.reject(p(), k.clone(), 0., false).unwrap();
        let id = s.add(k.clone(), 1., Kind::Select { exact: false }).unwrap();
        assert_eq!(s.features(p(), &k, 31.).get(22), Some(0.));
        let expected = (0.5f64.ln_1p() / 256f64.ln_1p()) as f32;
        assert!((s.features(p(), &k, 31.).get(18).unwrap() - expected).abs() < 1e-6);
        s.undo(p(), id).unwrap();
        assert_eq!(s.features(p(), &k, 31.).get(18), Some(0.));
        assert!(s.features(p(), &k, 31.).get(22).unwrap() > 0.);
    }
    #[test]
    fn personal_correction_and_contact_namespaces_never_mix() {
        let mut s = Store::default();
        let learned = key("nihao");
        let correction = Key::new(Namespace::Correction, 1, 0, "nihao", "你好", None).unwrap();
        s.add(correction.clone(), 0., Kind::Select { exact: false })
            .unwrap();
        assert!(s.features(p(), &correction, 0.).get(18).unwrap() > 0.);
        assert_eq!(s.features(p(), &learned, 0.).get(18), Some(0.));
    }
    #[test]
    fn saturation_happens_at_each_event_not_only_at_query_and_collisions_check_keys() {
        let mut s = Store::default();
        let k = key("nihao");
        for day in [0., 1.] {
            for _ in 0..8 {
                s.reject(p(), k.clone(), day, false).unwrap();
            }
        }
        let expected = (4f64.ln_1p() / 8f64.ln_1p()) as f32;
        assert!((s.features(p(), &k, 8.).get(22).unwrap() - expected).abs() < 1e-6);
        let other = key("niha");
        let other_hash = s.fingerprint(&other);
        s.index.insert(other_hash, (1..=16).collect());
        assert_eq!(s.features(p(), &other, 8.).get(22), Some(0.));
    }
    #[test]
    fn full_ledger_slides_and_continues_learning_without_reusing_undo_ids() {
        let mut s = Store::default();
        let first = s.add(key("ni"), 0., Kind::Select { exact: false }).unwrap();
        for day in 1..=(Store::MAX_EVENTS + 100) {
            s.add(key("hao"), day as f64, Kind::Select { exact: true })
                .unwrap();
        }
        assert_eq!(s.len(p()), Ok(Store::MAX_EVENTS));
        assert!(!s.undo(p(), first).unwrap());
        assert_eq!(
            s.index.values().map(Vec::len).sum::<usize>(),
            Store::MAX_EVENTS
        );
        assert!(
            s.features(p(), &key("hao"), s.latest_day())
                .get(18)
                .unwrap()
                > 0.
        );
        let newest = s
            .add(key("xin"), s.latest_day(), Kind::Select { exact: false })
            .unwrap();
        assert!(newest > first);
        assert!(
            s.features(p(), &key("xin"), s.latest_day())
                .get(18)
                .unwrap()
                > 0.
        );
        assert!(s.undo(p(), newest).unwrap());
    }
    #[test]
    fn half_life_not_time_constant() {
        for h in [3., 7., 14., 30.] {
            assert_eq!(decayed(8., 0., h, h, 256.), 4.);
        }
        assert_eq!(decayed(8., 10., 0., 7., 8.), 8.);
    }
    #[test]
    fn restart_accounts_for_offline_days_and_utc_midnight() {
        let mut s = Store::default();
        assert_eq!(s.resume_at(100.75), 0.75);
        s.checkpoint_age(1.);
        assert_eq!(s.resume_at(104.25), 4.25);
        assert_eq!(s.resume_at(99.), 4.25);
        assert_eq!(s.resume_at(999.), 4.25);
        assert_eq!(s.resume_at(105.), 5.);
    }
    #[test]
    fn nonfinite_and_clock_anomalies_freeze() {
        assert_eq!(decayed(f64::NAN, 0., 1., 30., 256.), 0.);
        let mut c = AgeClock::default();
        assert_eq!(c.observe(100., true), 0.);
        assert_eq!(c.observe(99., true), 0.);
        assert_eq!(c.observe(1000., true), 0.);
        assert!(c.reconcile(900., 1000.));
        assert_eq!(c.observe(1001., true), 901.);
    }
    #[test]
    fn reading_rejection_is_separate_bounded_and_undoable() {
        let mut s = Store::default();
        let id = s.reject(p(), key("nihao"), 0., false).unwrap();
        assert!(s.features(p(), &key("nihao"), 0.).get(22).unwrap() > 0.);
        assert_eq!(s.features(p(), &key("niha"), 0.).get(22), Some(0.));
        assert_eq!(s.features(p(), &key("nihao"), 0.).get(18), Some(0.));
        assert!(s.undo(p(), id).unwrap());
        assert!(!s.undo(p(), id).unwrap());
    }
    #[test]
    fn privacy_no_read_no_write() {
        let mut s = Store::default();
        s.reject(p(), key("nihao"), 0., false).unwrap();
        for field in [FieldKind::Password, FieldKind::Unknown, FieldKind::Normal] {
            let policy = PrivacyPolicy {
                field,
                allow_personalization: false,
            };
            assert_eq!(s.features(policy, &key("nihao"), 0.).mask(), 0);
            assert_eq!(
                s.reject(policy, key("nihao"), 0., false),
                Err(Error::Privacy)
            );
            assert_eq!(s.len(policy), Err(Error::Privacy));
        }
    }
    #[test]
    fn clear_and_contact_revocation_prevent_checkpoint_resurrection() {
        let mut s = Store::default();
        s.reject(p(), key("nihao"), 0., false).unwrap();
        let checkpoint = s.checkpoint(p()).unwrap();
        s.clear();
        assert_eq!(s.restore(p(), checkpoint), Err(Error::Stale));
        assert_eq!(s.len(p()), Ok(0));
        let k = Key::new(Namespace::Contact, 1, 0, "nihao", "你好", None).unwrap();
        s.reject(p(), k, 0., false).unwrap();
        s.revoke_namespace(Namespace::Contact);
        assert_eq!(s.len(p()), Ok(0));
    }
    #[test]
    fn daily_limit_and_snapshot_rollback_are_independent() {
        let mut s = Store::default();
        let cp = s.checkpoint(p()).unwrap();
        for _ in 0..8 {
            s.reject(p(), key("nihao"), 0., false).unwrap();
        }
        assert_eq!(s.reject(p(), key("nihao"), 0., false), Err(Error::Limit));
        s.restore(p(), cp).unwrap();
        assert_eq!(s.len(p()), Ok(0));
    }
}
