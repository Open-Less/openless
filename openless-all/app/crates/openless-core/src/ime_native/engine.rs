use super::*;
use crate::ime_handwriting::Readings;
use std::collections::{BTreeMap, HashSet};

/// One instance per keyboard actor. Replacing any resource invalidates worker replies.
pub struct NativeImeEngine {
    dictionary: lexicon::Dictionary,
    cache: lattice::Cache,
    fallback: BTreeMap<String, Vec<(u32, char)>>,
    pub mode: Mode,
    pub layers: ImeModelLayers,
    word_evidence_enabled: bool,
    configured_models: Models,
}

impl NativeImeEngine {
    pub fn new(mode: Mode, base: Vec<Pack>) -> Result<Self, Reject> {
        if base
            .iter()
            .any(|p| matches!(p.kind, Kind::Domain | Kind::Hot))
        {
            return Err(Reject::Resource);
        }
        use crate::ime_compact_lm::{snapshot_active, ActiveModels};
        let models = match snapshot_active() {
            Some(ActiveModels::Legacy(model)) => Models {
                chars: Some(model.clone()),
                words: Some(model),
            },
            Some(ActiveModels::Bundle(bundle)) => Models {
                chars: Some(bundle.chars.clone()),
                words: Some(bundle.words.clone()),
            },
            None => Models::default(),
        };
        let mut dictionary = lexicon::Dictionary::new(base);
        dictionary.set_models(Models {
            chars: models.chars.clone(),
            words: None,
        });
        Ok(Self {
            dictionary,
            cache: Default::default(),
            fallback: Default::default(),
            mode,
            layers: Default::default(),
            word_evidence_enabled: false,
            configured_models: models,
        })
    }

    pub fn set_models(&mut self, models: Models) {
        self.configured_models = models;
        let models = if self.word_evidence_enabled {
            Models {
                chars: self.configured_models.chars.clone(),
                words: self.configured_models.words.clone(),
            }
        } else {
            Models {
                chars: self.configured_models.chars.clone(),
                words: None,
            }
        };
        self.dictionary.set_models(models);
    }

    pub fn word_evidence_enabled(&self) -> bool {
        self.word_evidence_enabled
    }

    /// Controls word-level LM evidence independently. Disabled by default because
    /// OLZHNG1 segmentation is not guaranteed to match native lexicon edges.
    pub fn set_word_evidence_enabled(&mut self, enabled: bool) {
        if self.word_evidence_enabled != enabled {
            self.word_evidence_enabled = enabled;
            let models = Models {
                chars: self.configured_models.chars.clone(),
                words: self.configured_models.words.clone(),
            };
            self.set_models(models);
        }
    }

    /// Reserved slot `hot` is replaced atomically, all other slots are domain tries.
    pub fn mount(&mut self, slot: &str, pack: Option<Pack>) -> Result<(), Reject> {
        self.dictionary.mount(slot, pack)
    }

    /// Separate exact-syllable tail: never competes for beam space or L2 scores.
    pub fn set_cjk(&mut self, readings: &Readings) -> Result<(), Reject> {
        if readings.iter().count() < 1024 {
            return Err(Reject::Resource);
        }
        let mut index = BTreeMap::<String, Vec<_>>::new();
        // A reading table is intentionally sparse. Requiring every code point in
        // the CJK block made a valid table fail because uncommon characters are
        // commonly absent. Missing readings are handled by the main lexicon or
        // remain unavailable, rather than invalidating the entire resource.
        for (c, (codes, weight)) in readings.iter() {
            if !matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x323af) {
                continue;
            }
            for code in codes.split(',') {
                if code.is_empty() {
                    continue;
                }
                index.entry(code.into()).or_default().push((weight, c));
            }
        }
        self.fallback = index;
        self.dictionary.invalidate();
        Ok(())
    }

    pub fn stamp(&self, tx: &ImeTransaction, ticket: &CandidateRequest) -> Stamp {
        // A delayed worker may still hold a ticket from a previous editor.
        Stamp {
            scope: tx.scope(),
            ..Stamp::new(
                ticket,
                tx.policy(),
                &self.dictionary,
                self.mode,
                self.layers,
            )
        }
    }

    /// Generate candidates from bounded raw text without creating an editor reservation.
    pub fn generate_text(
        &mut self,
        raw: &str,
        context: &str,
        scope: Scope,
        policy: PrivacyPolicy,
    ) -> Result<Reply, Reject> {
        self.generate_text_with_personal(raw, context, scope, policy, &|_, _| 0)
    }

    pub(crate) fn generate_text_with_personal(
        &mut self,
        raw: &str,
        context: &str,
        scope: Scope,
        policy: PrivacyPolicy,
        personal: &dyn Fn(&str, &str) -> i32,
    ) -> Result<Reply, Reject> {
        let req = Request {
            stamp: Stamp {
                scope,
                revision: scope.context_revision,
                generation: self.dictionary.generation(),
                mode: self.mode,
                policy,
                layers: self.layers,
            },
            raw,
            touches: &[],
            locked_prefix: &[],
            previous: context,
            personal,
        };
        let mut reply = decode_inner(&req, &self.dictionary, &mut self.cache, true)?;
        if policy.field == FieldKind::Normal {
            let (_, leader, _) = self.recover_readings(&mut reply);
            if let Some(id) = leader {
                let finished = self.finished_readings(&reply, leader);
                // Keep the original order outside the promoted readings.
                reply.choices.sort_by_key(|c| (c.id.0 != id, !finished.contains(&Some(c.id.0))));
            }
        }
        Ok(reply)
    }

    pub fn query(
        &mut self,
        tx: &mut ImeTransaction,
        touches: &[TouchEvidence],
        personal: &dyn Fn(&str, &str) -> i32,
    ) -> Result<(CandidateRequest, Reply), Reject> {
        self.query_with_syllable_prefix(tx, touches, personal, &[])
    }

    /// A phrase completion and a single reading must not compete for the same
    /// frequency floor. Look up only complete syllable nodes, never all words
    /// below an initial. This is also needed when the phrase beam is already full.
    fn short_readings(&self, reply: &mut Reply) -> HashSet<u64> {
        let raw = reply.raw.as_str();
        let preferred = HashSet::new();
        if self.mode != Mode::Keys(Scheme::Full)
            || raw.is_empty()
            || raw.len() > 6
            || !raw.bytes().all(|b| b.is_ascii_lowercase())
        {
            return preferred;
        }
        let syllables = crate::ime_pro::syllables();
        // A dictionary-attested exact single-character reading may be absent
        // from the standard syllable list. Probe it literally, without adding
        // a prefix edge that would perturb abbreviated multi-key input.
        let exact = syllables.contains(&raw)
            || !syllables.iter().any(|syllable| syllable.starts_with(raw));
        let mut singles = Vec::new();
        let chars = self.dictionary.models().chars.as_ref();
        let codes = if exact {
            std::slice::from_ref(&raw)
        } else {
            syllables
        };
        for &code in codes.iter().filter(|s| s.starts_with(raw)) {
            for pack in self.dictionary.packs().filter(|p| p.kind == Kind::Pinyin) {
                let Some(node) = code.bytes().try_fold(pack.root(), |node, b| node.child(b)) else {
                    continue;
                };
                for (text, count) in node.postings() {
                    let mut it = text.chars();
                    let Some(ch @ ('\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}')) =
                        it.next()
                    else {
                        continue;
                    };
                    if it.next().is_some() {
                        continue;
                    }
                    let weight = self
                        .dictionary
                        .packs()
                        .map(|p| p.han_count(code, ch))
                        .max()
                        .unwrap_or(0);
                    let evidence = if count > 1 {
                        f64::from(count).ln()
                    } else if let Some(model) = chars {
                        let (p, _) = model.score_token(&[], text);
                        let prior = (f64::from(p) + 22.0).clamp(0.0, 18.0) * std::f64::consts::LN_2;
                        // Smooth homographs without letting a common character's
                        // rare reading displace words attested for this sound.
                        prior + 0.25 * (f64::from(weight) + 100.0).ln()
                    } else {
                        f64::from(weight).ln_1p()
                    };
                    singles.push(((evidence * 100.0) as i64, text));
                }
            }
        }
        if singles.is_empty() {
            return preferred;
        }
        singles.sort_unstable_by_key(|&(weight, text)| (std::cmp::Reverse(weight), text));
        let preferred = Self::reserve_readings(
            reply,
            singles.iter().map(|&(w, text)| (w - 2000, text)),
            !exact,
            8,
        );
        // Eight is the preferred band, not the size of the expanded menu.
        // Fill unused slots only: never evict a phrase or a short-span pick.
        if exact && reply.choices.len() < lattice::MAX_CHOICES {
            let mut next = reply.choices.iter().map(|c| c.id.0).max().unwrap_or(0);
            for (weight, text) in singles {
                if reply.choices.iter().any(|c| c.text == text) {
                    continue;
                }
                next += 1;
                reply.choices.push(Choice {
                    id: CandidateId(next),
                    text: text.into(),
                    bytes: 0..reply.raw.len(),
                    source: Kind::Pinyin,
                    score: weight - 2000,
                    completion: false,
                });
                if reply.choices.len() == lattice::MAX_CHOICES {
                    break;
                }
            }
        }
        preferred
    }

    fn reserve_readings<'a>(
        reply: &mut Reply,
        hits: impl Iterator<Item = (i64, &'a str)>,
        completion: bool,
        limit: usize,
    ) -> HashSet<u64> {
        let raw = &reply.raw;
        let short_pool = reply.choices.clone();
        let mut preferred = HashSet::new();
        let mut next = reply.choices.iter().map(|c| c.id.0).max().unwrap_or(0);
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for (score, text) in hits {
            if !seen.insert(text) {
                continue;
            }
            let mut row = if let Some(i) = reply
                .choices
                .iter()
                .position(|c| c.bytes.end == raw.len() && c.text == text)
            {
                reply.choices.remove(i)
            } else {
                next += 1;
                Choice {
                    id: CandidateId(next),
                    text: text.into(),
                    bytes: 0..raw.len(),
                    source: Kind::Pinyin,
                    score,
                    completion,
                }
            };
            row.score = row.score.max(score);
            preferred.insert(row.id.0);
            rows.push(row);
            if rows.len() == limit {
                break;
            }
        }
        // A lone key is not evidence for a multi-character expansion. For
        // ambiguous spellings like xian keep 西安 accessible after the singles.
        if raw.len() > 1 || rows.is_empty() {
            rows.append(&mut reply.choices);
        }
        lattice::keep_short_choices(&mut rows, &short_pool, raw.len());
        reply.choices = rows;
        preferred
    }

    // Generic trailing-syllable completion. Enumerate segmentations of
    // the raw input whose earlier parts are initials or complete
    // syllables and whose final part is a strict prefix of some legal
    // syllable; look those whole-word shapes up through the bounded
    // mixed index (final part prefix-matched). This recovers words the
    // user is still spelling (`zhida` -> 知道, `nha` -> 你好) without
    // touching completed full spellings, whose final syllable has no
    // longer continuation. No word-specific handling anywhere.
    fn tail_syllable_words(
        &self,
        reply: &mut Reply,
        entry_leader: Option<String>,
    ) -> (HashSet<u64>, Option<u64>) {
        let raw = reply.raw.as_str();
        if self.mode != Mode::Keys(Scheme::Full)
            || !(2..=16).contains(&raw.len())
            || !raw.bytes().all(|b| b.is_ascii_lowercase())
        {
            return (HashSet::new(), None);
        }
        // If the page already completes through the mixed channel, the
        // intended word is being offered under its true claim; adding
        // unconstrained-initial tail shapes would only demote it.
        if entry_leader.is_none()
            && reply.choices.first().is_some_and(|c| c.completion && c.bytes.end == raw.len())
        {
            return (HashSet::new(), None);
        }
        let syllables = crate::ime_pro::syllables();
        let mut stack = vec![(raw, Vec::<&str>::new())];
        let mut hits = Vec::new();
        let mut probes = 0;
        let mut visits = 0;
        while let Some((tail, parts)) = stack.pop() {
            visits += 1;
            if visits > 128 || probes >= 24 {
                break;
            }
            if tail.is_empty() {
                continue;
            }
            // Every segmentation ending here has this non-empty tail as
            // its final part; it qualifies only as a strict syllable
            // prefix (a completed final syllable needs no completion).
            if tail.len() > 1
                && syllables
                    .iter()
                    .any(|s| s.len() > tail.len() && s.starts_with(tail))
            {
                let mut shape = parts.clone();
                shape.push(tail);
                probes += 1;
                for pack in self.dictionary.packs().filter(|p| p.kind == Kind::Pinyin) {
                    for (text, count) in pack.mixed_tail(&shape) {
                        let score = (100.0 * f64::from(count).ln()) as i64 - 2000;
                        hits.push((shape.len(), std::cmp::Reverse(score), text));
                    }
                }
            }
            if parts.len() < 8 {
                for n in 1..=tail.len().min(6) {
                    let part = &tail[..n];
                    if n > 1 && !syllables.contains(&part) {
                        continue;
                    }
                    // A one-letter part consumed here is complete only as
                    // an initial; that is exactly the mixed shape.
                    let mut next = parts.clone();
                    next.push(part);
                    stack.push((&tail[n..], next));
                }
            }
        }
        if hits.is_empty() {
            return (HashSet::new(), None);
        }
        hits.sort_unstable();
        // A completed spelling keeps its lead: when an exact full-span
        // reading already heads the page, tail completions join behind
        // it instead of displacing it. This keeps finished inputs like
        // `xuexi`/`shijian` exact while still recovering `zhida`/`nha`
        // onto the first page behind the shorter-syllable reading.
        let leader = entry_leader;
        let raw_len = raw.len();
        // Validate the actual reading, not just its length: corrected paths
        // can consume the same bytes as an exact first syllable.
        let first = reply.choices.iter().find(|c| {
            let end = c.bytes.end;
            if c.source != Kind::Pinyin || c.completion || c.bytes.start != 0
                || end <= raw_len / 2 || end >= raw_len || end > 6
                || c.text.chars().count() != 1
            {
                return false;
            }
            let (head, tail) = raw.split_at(end);
            syllables.contains(&head) && phonetic::legally_segmented(tail.as_bytes())
                && self.dictionary.packs().filter(|p| p.kind == Kind::Pinyin).any(|p| {
                    head.bytes().try_fold(p.root(), |node, b| node.child(b))
                        .is_some_and(|node| node.postings().any(|(word, _)| word == c.text))
                })
        }).cloned();
        let mut preferred = Self::reserve_readings(
            reply,
            hits.into_iter()
                .map(|(_, std::cmp::Reverse(score), text)| (score, text)),
            true,
            10,
        );
        // Yield only a reserved completion, never a finished word or literal.
        if let Some(single) = first.filter(|s| !reply.choices.iter().any(|c| c.id == s.id)) {
            if let Some(i) = reply.choices.iter().rposition(|c| {
                c.completion && preferred.contains(&c.id.0)
            }) {
                preferred.remove(&reply.choices.remove(i).id.0);
                reply.choices.push(single);
            }
        }
        let mut leader_id = None;
        if let Some(text) = leader {
            if let Some(at) = reply.choices.iter().position(|c| {
                c.text == text && c.bytes.end == raw_len && !c.completion
            }) {
                leader_id = Some(reply.choices[at].id.0);
                if at > 0 {
                    let row = reply.choices.remove(at);
                    reply.choices.insert(0, row);
                }
            }
        }
        (preferred, leader_id)
    }

    fn finished_readings(&self, reply: &Reply, tail_leader: Option<u64>) -> [Option<u64>; 2] {
        // Abbreviations can also claim every byte. Reserve two slots
        // only for dictionary-confirmed two-syllable readings.
        let mut finished = [None; 2];
        if let Some(leader) = tail_leader {
            let raw = reply.raw.as_str();
            let syllables = crate::ime_pro::syllables();
            let mut exact = HashSet::new();
            // Tail recovery accepts only lowercase ASCII, at most 16 bytes.
            for split in 1..raw.len() {
                let (a, b) = raw.split_at(split);
                if !syllables.contains(&a) || !syllables.contains(&b) {
                    continue;
                }
                for pack in self.dictionary.packs().filter(|p| p.kind == Kind::Pinyin) {
                    let key = a.bytes().chain(std::iter::once(b' ')).chain(b.bytes());
                    if let Some(node) = key.into_iter().try_fold(pack.root(), |n, k| n.child(k)) {
                        exact.extend(node.postings().take(64).map(|(word, _)| word));
                    }
                }
            }
            let full = reply.choices.iter().filter(|c| {
                c.id.0 != leader && c.source == Kind::Pinyin && !c.completion
                    && c.bytes == (0..raw.len()) && c.text.chars().count() == 2
                    && exact.contains(c.text.as_str())
            });
            for (slot, c) in finished.iter_mut().zip(full) {
                *slot = Some(c.id.0);
            }
        }
        finished
    }

    fn recover_readings(
        &self,
        reply: &mut Reply,
    ) -> (HashSet<u64>, Option<u64>, HashSet<u64>) {
        // Capture the decoder's exact full-span leader before any
        // recovery pass reorders the page; tail recovery must keep it.
        let entry_leader = reply.choices.first().and_then(|c| {
            (!c.completion
                && c.bytes.end == reply.raw.len()
                && c.source == Kind::Pinyin)
            .then(|| c.text.clone())
        });
        let singles = self.short_readings(reply);
        let mut words = self.abbreviated_words(reply);
        if words.is_empty()
            && singles.is_empty()
            && self.mode == Mode::Keys(Scheme::Full)
            && reply.raw.bytes().all(|b| b.is_ascii_lowercase())
            && !phonetic::legally_segmented(reply.raw.as_bytes())
            && reading_budget(&reply.raw) != Some(1)
        {
            // Complete clean native paths precede partial words in the decoder.
            // Keep that coverage preference through the generic score ranker.
            if let Some(first) = reply.choices.first().filter(|c| {
                !c.completion && c.bytes == (0..reply.raw.len()) && c.source == Kind::Pinyin
            }) {
                words.insert(first.id.0);
            }
        }
        if singles.is_empty() {
            // Words still being spelled (trailing partial syllable) are
            // reserved after abbreviation recovery. Both preferred sets
            // survive: mixed-input terminals keep their abbreviation
            // leader through the shared preferred partition, while
            // legally segmentable finished spellings additionally keep
            // their exact leader ahead of the tail completions.
            let (tail, leader) = self.tail_syllable_words(reply, entry_leader.clone());
            if tail.is_empty() {
                (words, None, HashSet::new())
            } else {
                let mut merged = words;
                merged.extend(tail.iter().copied());
                let leader = if phonetic::legally_segmented(reply.raw.as_bytes()) {
                    leader
                } else {
                    None
                };
                (merged, leader, tail)
            }
        } else {
            (singles, None, HashSet::new())
        }
    }

    // Reserve whole dictionary matches before the generic ranker compares
    // their scores to cheaper partial paths. Preserve full-spelling leaders.
    fn abbreviated_words(&self, reply: &mut Reply) -> HashSet<u64> {
        let raw = reply.raw.as_str();
        if self.mode != Mode::Keys(Scheme::Full)
            || !(2..=16).contains(&raw.len())
            || !raw.bytes().all(|b| b.is_ascii_lowercase())
        {
            return HashSet::new();
        }
        let mut stack = vec![(raw, Vec::<&str>::new())];
        let mut hits = Vec::new();
        let mut probes = 0;
        let mut visits = 0;
        while let Some((tail, parts)) = stack.pop() {
            visits += 1;
            if visits > 128 || probes >= 24 {
                break;
            }
            if tail.is_empty() {
                if parts
                    .iter()
                    .all(|p| crate::ime_pro::syllables().contains(p))
                {
                    continue;
                }
                probes += 1;
                for pack in self.dictionary.packs().filter(|p| p.kind == Kind::Pinyin) {
                    for (text, count) in pack.mixed(&parts) {
                        let score = (100.0 * f64::from(count).ln()) as i64 - 2000;
                        hits.push((parts.len(), std::cmp::Reverse(score), text));
                    }
                }
            } else if parts.len() < 8 {
                for n in 1..=tail.len().min(6) {
                    let part = &tail[..n];
                    if n > 1 && !crate::ime_pro::syllables().contains(&part) {
                        continue;
                    }
                    let mut next = parts.clone();
                    next.push(part);
                    stack.push((&tail[n..], next));
                }
            }
        }
        hits.sort_unstable();
        // The character model is strongest on short, ambiguous greetings.
        // Don't replace an already recalled two-syllable phrase with the
        // highest-frequency homophone. Longer codes still need whole-word
        // retrieval; a short prefix there is not a complete answer.
        let preserve = reading_budget(raw) == Some(1)
            || phonetic::legally_segmented(raw.as_bytes())
            || (raw.len() == 2 && self.dictionary.models().chars.is_some())
            || (self.dictionary.models().chars.is_some()
                && hits.first().is_some_and(|h| h.0 == 2)
                && reply.choices.iter().take(5).any(|c| {
                    c.bytes.end == raw.len() && hits.iter().any(|h| h.0 == 2 && h.2 == c.text)
                }));
        let leaders: Vec<_> = if preserve {
            reply.choices.iter().take(8).map(|c| c.id).collect()
        } else {
            Vec::new()
        };
        let preferred = Self::reserve_readings(
            reply,
            hits.into_iter()
                .map(|(_, std::cmp::Reverse(score), text)| (score, text)),
            false,
            10,
        );
        if preserve {
            reply.choices.sort_by_key(|c| {
                leaders
                    .iter()
                    .position(|id| *id == c.id)
                    .unwrap_or(leaders.len())
            });
            HashSet::new()
        } else {
            preferred
        }
    }

    /// New pipeline: score the native lattice, then apply engine safety and ranking.
    /// Keep the original choices (including transaction IDs and byte ranges) for publish.
    pub fn query_ranked(
        &mut self,
        tx: &mut ImeTransaction,
        touches: &[TouchEvidence],
        personal: &dyn Fn(&str, &str) -> i32,
        field: openless_ime_engine::protocol::FieldKind,
    ) -> Result<(CandidateRequest, Reply), Reject> {
        let bounded = self.mode == Mode::Keys(Scheme::Full)
            && field == openless_ime_engine::protocol::FieldKind::Normal
            && touches.is_empty()
            && tx.context().is_none_or(|c| c.0.is_empty())
            && tx.snapshot().is_some_and(|s| {
                let raw = s.raw().text();
                !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_lowercase())
            })
            && self.dictionary.models().chars.is_some()
            && self.dictionary.models().words.is_none();
        if !bounded {
            return self.query_ranked_inner(tx, touches, personal, field);
        }
        // Query through an explicit dictionary-only resource view. The live
        // dictionary, its models and generation remain unchanged throughout.
        // The view owns a private lattice cache because pruning uses model priors.
        let models = self.dictionary.models().clone();
        let mut query = Self {
            dictionary: self.dictionary.query_model_view(Models::default()),
            cache: Default::default(),
            fallback: self.fallback.clone(),
            mode: self.mode,
            layers: self.layers,
            word_evidence_enabled: self.word_evidence_enabled,
            configured_models: self.configured_models.clone(),
        };
        let result = query.query_ranked_inner(tx, touches, personal, field);
        if matches!(&result, Err(Reject::Privacy)) {
            self.cache = Default::default();
        }
        let (ticket, mut reply) = result?;
        let window = reply.choices.len().min(5);
        let mut used = [false; 5];
        for first in 0..window {
            if used[first] {
                continue;
            }
            let anchor = &reply.choices[first];
            if anchor.source != Kind::Pinyin
                || anchor.bytes != (0..reply.raw.len())
            {
                continue;
            }
            let mut slots = Vec::new();
            let mut low = anchor.score;
            let mut high = anchor.score;
            for (next, occupied) in used.iter_mut().enumerate().take(window).skip(first) {
                let c = &reply.choices[next];
                if !*occupied && c.source == Kind::Pinyin
                    && c.bytes == anchor.bytes && c.completion == anchor.completion
                {
                    let lo = low.min(c.score);
                    let hi = high.max(c.score);
                    if hi.saturating_sub(lo) <= 272 {
                        slots.push(next);
                        *occupied = true;
                        low = lo;
                        high = hi;
                    }
                }
            }
            let mut rows: Vec<_> = slots.iter().map(|&i| reply.choices[i].clone()).collect();
            rows.sort_by_cached_key(|c| {
                std::cmp::Reverse(c.score.saturating_add(models.bounded_char_score(&c.text)))
            });
            for (slot, row) in slots.into_iter().zip(rows) {
                reply.choices[slot] = row;
            }
        }
        Ok((ticket, reply))
    }

    fn query_ranked_inner(
        &mut self,
        tx: &mut ImeTransaction,
        touches: &[TouchEvidence],
        personal: &dyn Fn(&str, &str) -> i32,
        field: openless_ime_engine::protocol::FieldKind,
    ) -> Result<(CandidateRequest, Reply), Reject> {
        use openless_ime_engine::{
            protocol::{Candidate, CandidateId, CandidateSource, InputRange},
            ranking::{rank_candidates, RankingContext},
        };
        let (ticket, mut reply) = self.query(tx, touches, personal)?;
        let (preferred, tail_leader, tail) =
            if touches.is_empty() && field == openless_ime_engine::protocol::FieldKind::Normal {
                self.recover_readings(&mut reply)
            } else {
                (HashSet::new(), None, HashSet::new())
            };
        // Preserve a small native full-consumption block before generic
        // ranking. It is used only by the guarded long-input rescue below.
        let native_full: Vec<u64> = reply
            .choices
            .iter()
            .filter(|c| c.source == Kind::Pinyin && !c.completion
                && c.bytes.start == 0 && c.bytes.end == reply.raw.len())
            .map(|c| c.id.0)
            .take(5)
            .collect();
        let native_first = reply.choices.first().map(|c| c.id);
        let offset = |i| reply.raw[..i].chars().count() as u32;
        let context = RankingContext::new(offset(reply.raw.len())).with_field_kind(field);
        let pool = reply
            .choices
            .iter()
            .map(|choice| {
                let source = match choice.source {
                    Kind::Literal => CandidateSource::RawPinyin,
                    Kind::English => CandidateSource::MixedScript,
                    _ => CandidateSource::PinyinWordGraph,
                };
                let mut candidate = Candidate::new(
                    CandidateId(choice.id.0),
                    &choice.text,
                    source,
                    InputRange::new(offset(choice.bytes.start), offset(choice.bytes.end)),
                );
                candidate.raw_score = choice.score as f32;
                candidate
            })
            .collect();
        let mut choices: BTreeMap<_, _> = reply.choices.into_iter().map(|c| (c.id.0, c)).collect();
        reply.choices = rank_candidates(pool, &context)
            .candidates()
            .filter_map(|c| choices.remove(&c.id.0))
            .collect();
        // The generic ranker sees a sum of negative per-token log scores,
        // but not whether the path was a prediction or covered every key.
        // Only restore an already safety-filtered winner; never synthesize
        // candidates or replace the original transaction IDs / byte ranges.
        if self.mode == Mode::Keys(Scheme::Full)
            && field == openless_ime_engine::protocol::FieldKind::Normal
            && touches.is_empty()
        {
            if !preferred.is_empty() {
                let finished = self.finished_readings(&reply, tail_leader);
                reply.choices.sort_by_key(|c| {
                    (
                        tail_leader.is_some_and(|id| c.id.0 != id),
                        !finished.contains(&Some(c.id.0)),
                        !preferred.contains(&c.id.0),
                    )
                });
            } else if let Some(pos) = reply
                .choices
                .iter()
                .position(|c| Some(c.id) == native_first)
            {
                if pos > 0
                    && prefer_complete(
                        &self.dictionary,
                        &reply.raw,
                        &reply.choices[pos],
                        &reply.choices[0],
                    )
                {
                    let policy = tx.policy();
                    let learned = policy.permits(DataUse::Learning)
                        && policy.permits(DataUse::Context)
                        && personal(tx.context().map_or("", |c| c.0), &reply.choices[0].text) > 0;
                    if !learned {
                        reply.choices[..=pos].rotate_right(1);
                    }
                }
                // Keep the original native first choice fixed. Only for
                // sufficiently long input with a fully consumed Pinyin leader,
                // lift at most two already-generated alternatives into slots
                // 2-3. No candidate, authorization, or byte claim is invented.
                if reply.raw.len() >= 20
                    && native_first.is_some_and(|id| reply.choices.first().is_some_and(|c| c.id == id))
                    && reply.choices.first().is_some_and(|c| c.source == Kind::Pinyin
                        && !c.completion && c.bytes.end == reply.raw.len())
                {
                    let mut protected = Vec::new();
                    for id in native_full.iter().copied().skip(1).take(2) {
                        if let Some(i) = reply.choices.iter().position(|c| c.id.0 == id) {
                            protected.push(reply.choices.remove(i));
                        }
                    }
                    for (i, c) in protected.into_iter().enumerate() {
                        reply.choices.insert(1 + i, c);
                    }
                }
            }
            // Protect the ranker's original top-five set: any bounded
            // rescue promotion may only reorder positions 2..5 within
            // that set, never pull a row from below position 5 up into
            // it and never displace the first choice. Stable grouping
            // keeps complete readings / fully consumed syllable paths
            // ahead inside the window; the rest of the page is untouched.
            {
                let window = reply.choices.len().min(5);
                if window > 1 {
                    let end = reply.raw.len();
                    let segmented = phonetic::legally_segmented(reply.raw.as_bytes());
                    let tail_recovery = !segmented
                        && reading_budget(&reply.raw) != Some(1)
                        && reply.raw.bytes().all(|b| b.is_ascii_lowercase())
                        && !tail.is_empty();
                    if tail_recovery || segmented {
                        reply.choices[1..window].sort_by_key(|c| {
                            if tail_recovery {
                                (!tail.contains(&c.id.0), !preferred.contains(&c.id.0))
                            } else {
                                (
                                    !(c.source == Kind::Pinyin
                                        && !c.completion
                                        && c.bytes.start == 0
                                        && c.bytes.end == end),
                                    // Preferred (rescued) rows keep their
                                    // rescue priority inside the window.
                                    !preferred.contains(&c.id.0),
                                )
                            }
                        });
                    }
                }
            }
            // A pending initial can complete one syllable, not an entire
            // predicted sentence. Keep longer suggestions reachable after
            // readings that fit the keys, without changing their claims.
            if let Some(limit) = reading_budget(&reply.raw) {
                reply.choices.sort_by_key(|c| {
                    c.text
                        .chars()
                        .all(|ch| matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}'))
                        && c.text.chars().count() > limit
                });
            }
            if crate::ime_joint::english::ambiguous(&reply.raw) {
                let english = reply.choices.iter().position(|c| {
                    c.source == Kind::English
                        && c.bytes == (0..reply.raw.len())
                        && !c.completion
                        && !c.text.is_empty()
                        && c.text.bytes().all(|b| b.is_ascii_alphabetic())
                });
                let han = reply.choices.iter().position(|c| {
                    c.bytes == (0..reply.raw.len())
                        && !c.completion
                        && c.text.chars().all(|ch| {
                            ('\u{3400}'..='\u{9fff}').contains(&ch)
                                || ('\u{20000}'..='\u{323af}').contains(&ch)
                        })
                });
                if let Some(english) = english {
                    let after_han = han.map_or(0, |han| han + 1);
                    if english != after_han {
                        let candidate = reply.choices.remove(english);
                        let target = if english < after_han {
                            after_han.saturating_sub(1)
                        } else {
                            after_han
                        };
                        reply
                            .choices
                            .insert(target.min(reply.choices.len()), candidate);
                    }
                }
            }
        }
        Ok((ticket, reply))
    }

    /// Decode with a user-confirmed syllable prefix (for example `xi`, `an`).
    /// The prefix is a hard segmentation constraint, never a fuzzy preference:
    /// only candidates that respect those syllable boundaries survive. A prefix
    /// that no longer matches the live composition is ignored instead of failing.
    pub fn query_with_syllable_prefix(
        &mut self,
        tx: &mut ImeTransaction,
        touches: &[TouchEvidence],
        personal: &dyn Fn(&str, &str) -> i32,
        locked_prefix: &[String],
    ) -> Result<(CandidateRequest, Reply), Reject> {
        if !tx.policy().permits(DataUse::LocalCandidates) {
            self.cache = Default::default();
            return Err(Reject::Privacy);
        }
        let ticket = tx
            .reserve_candidates(CandidateSource::Local)
            .map_err(|_| Reject::Stale)?;
        let raw = tx.snapshot().ok_or(Reject::Stale)?.raw().text();
        let req = Request {
            stamp: self.stamp(tx, &ticket),
            raw,
            touches,
            locked_prefix,
            previous: tx.context().map_or("", |c| c.0),
            personal,
        };
        let mut reply = decode(&req, &self.dictionary, &mut self.cache)?;
        // The whole-raw CJK tail is an exact-syllable lookup for the unconstrained
        // spelling, so it cannot describe a user-locked segmentation at all.
        if raw.len() <= 8 && locked_prefix.is_empty() && !self.fallback.is_empty() {
            let key = raw.to_ascii_lowercase();
            let mut tail = Vec::new();
            match self.mode {
                Mode::Keys(Scheme::Full) => {
                    if let Some(rows) = self.fallback.get(&key) {
                        tail.extend_from_slice(rows);
                    }
                }
                Mode::Keys(s) if s.is_wubi() => (),
                mode => {
                    for (code, rows) in &self.fallback {
                        let matched = match mode {
                            Mode::Nine => code
                                .bytes()
                                .map(|b| b"22233344455566677778889999"[(b - b'a') as usize])
                                .eq(key.bytes()),
                            Mode::Keys(s) => crate::ime_pro::encode(s, code).as_ref() == Some(&key),
                        };
                        if matched {
                            tail.extend_from_slice(rows);
                        }
                    }
                }
            }
            tail.sort_unstable_by_key(|&(w, c)| (std::cmp::Reverse(w), c));
            let mut seen: HashSet<_> = reply
                .choices
                .iter()
                .filter(|c| c.bytes.end == raw.len())
                .map(|c| c.text.clone())
                .collect();
            for (weight, c) in tail {
                if reply.choices.len() >= lattice::MAX_CHOICES {
                    break;
                }
                let text = c.to_string();
                if seen.insert(text.clone()) {
                    reply.choices.push(Choice {
                        id: CandidateId(reply.choices.len() as u64 + 1),
                        text,
                        bytes: 0..raw.len(),
                        source: Kind::Cjk,
                        score: i64::MIN + i64::from(weight),
                        completion: false,
                    });
                }
            }
        }
        Ok((ticket, reply))
    }

    pub fn publish(
        &self,
        tx: &mut ImeTransaction,
        ticket: CandidateRequest,
        reply: Reply,
    ) -> Result<(), Reject> {
        let current = self.stamp(tx, &ticket);
        reply.publish(tx, ticket, current)
    }
}
fn reading_budget(raw: &str) -> Option<usize> {
    if raw.is_empty() || raw.len() > 16 || !raw.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let mut counts = [usize::MAX; 17];
    counts[0] = 0;
    for i in 0..raw.len() {
        if counts[i] == usize::MAX {
            continue;
        }
        let tail = &raw[i..];
        for &code in crate::ime_pro::syllables() {
            let end = if tail.starts_with(code) {
                i + code.len()
            } else if code.starts_with(tail) {
                raw.len()
            } else {
                continue;
            };
            counts[end] = counts[end].min(counts[i] + 1);
        }
    }
    // No full spelling: leave initials like nh and mixed abbreviations intact.
    (counts[raw.len()] != usize::MAX).then_some(counts[raw.len()])
}

fn prefer_complete(lex: &impl Lexicon, raw: &str, full: &Choice, leader: &Choice) -> bool {
    if full.completion
        || full.bytes.end != raw.len()
        || (!leader.completion && leader.bytes.end == raw.len())
        || matches!(full.source, Kind::Cjk | Kind::Literal)
    {
        return false;
    }
    // One trailing key repeat can accidentally spell an extra vowel. Keep
    // the stronger prefix instead of forcing a spurious final syllable.
    if leader.bytes.end + 1 == raw.len()
        && raw.len() >= 2
        && raw.as_bytes()[raw.len() - 1] == raw.as_bytes()[raw.len() - 2]
        && !leader.completion
    {
        return false;
    }
    // An explicitly cased name is strong evidence only if preserved verbatim.
    let explicit = raw.bytes().any(|b| b.is_ascii_uppercase())
        && raw
            .split(|c: char| !c.is_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .all(|s| full.text.contains(s));
    let gap = leader.score.saturating_sub(full.score);
    if explicit {
        return gap <= 1_600;
    }
    if !raw.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
        || !full
            .text
            .chars()
            .all(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}'))
    {
        return false;
    }
    if phonetic::legally_segmented(raw.as_bytes()) {
        // Short words keep the original bound. For long segmented input
        // the missing-token cost grows with characters, so the allowance
        // scales with length instead of the capped three-token bound.
        // The score floor is unchanged, and this branch is reached only
        // for a non-completion full Pinyin choice against a prefix leader
        // (guards above); the caller retains its learned-prefix veto.
        let len = full.text.chars().count() as i64;
        let allowance = if len < 12 {
            1_400 * ((len + 1) / 2).min(3)
        } else {
            (400 * len + 800).max(4_200)
        };
        return gap <= allowance && full.score >= -1_400 * len;
    }
    // A short, otherwise illegal run must have a one-swap syllable repair,
    // not merely an initials path, before it can displace a prefix.
    if !(4..=6).contains(&raw.len()) || full.text.chars().count() != 1 || gap > 1_200 {
        return false;
    }
    let mut letters = raw.as_bytes().to_vec();
    (1..letters.len()).any(|i| {
        letters.swap(i - 1, i);
        let matches = lex.packs().filter(|p| p.kind == Kind::Pinyin).any(|pack| {
            letters
                .iter()
                .try_fold(pack.root(), |node, &b| node.child(b))
                .is_some_and(|node| node.postings().any(|(word, _)| word == full.text))
        });
        letters.swap(i - 1, i);
        matches
    })
}

impl Reply {
    pub fn choices(&self) -> &[Choice] {
        &self.choices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_tail_credit_is_read_only_even_with_shared_cache() {
        use super::super::tests::fixture;
        let pack = fixture(Kind::Pinyin, &[
            ("he liu de", "河流的", 500_000),
            ("xian", "线", 500_000),
            ("xi an", "西岸", 1_000),
        ]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        engine.set_models(Models::default());
        let mut tx = ImeTransaction::new(SessionId(17));
        let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: false };
        tx.enter_editor(policy, Target::Verified).unwrap();
        let raw = "heliudexian";
        tx.refresh(0..0, raw, "", "").unwrap();
        let score = |r: &Reply| r.choices.iter().find(|c| {
            c.text == "河流的西岸" && c.bytes == (0..raw.len()) && !c.completion
        }).unwrap().score;
        let read = engine.generate_text(raw, "", tx.scope(), policy).unwrap();
        let (_, ordinary) = engine.query(&mut tx, &[], &|_, _| 0).unwrap();
        assert_eq!(read.choices[0].text, ordinary.choices[0].text);
        assert_eq!(score(&read), score(&ordinary) + 250);
        let again = engine.generate_text(raw, "", tx.scope(), policy).unwrap();
        assert_eq!(score(&read), score(&again));

        for allow_personalization in [false, true] {
            let policy = PrivacyPolicy { allow_personalization, ..policy };
            tx.enter_editor(policy, Target::Verified).unwrap();
            tx.refresh(2..2, raw, "今天", "").unwrap();
            let seen = std::cell::Cell::new(false);
            let personal = |previous: &str, text: &str| {
                assert!(allow_personalization);
                if previous == "今天" && text == "河流的" {
                    seen.set(true);
                    return 30;
                }
                0
            };
            let contextual = engine.generate_text_with_personal(
                raw, "今天", tx.scope(), policy, &personal,
            ).unwrap();
            assert_eq!(seen.replace(false), allow_personalization);
            let (_, transaction) = engine.query(&mut tx, &[], &personal).unwrap();
            assert_eq!(seen.get(), allow_personalization);
            assert_eq!(score(&transaction), score(&ordinary) + if allow_personalization { 30 } else { 0 });
            assert_eq!(score(&contextual), score(&transaction) + 250);
            assert_eq!(contextual.choices[0].text, transaction.choices[0].text);
        }
    }

    #[test]
    fn crowded_tail_keeps_three_finished_readings() {
        use super::super::tests::fixture;
        let pack = fixture(Kind::Pinyin, &[
            ("quan li", "权利", 4_000_000), ("quan li", "权力", 500_000),
            ("quan li", "全力", 280_000), ("quan lian", "全脸", 5500),
            ("quan liang", "全量", 3300), ("quan liu", "泉流", 2400),
            ("quan lian", "全连", 1100), ("quan ling", "犬羚", 900),
        ]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        engine.set_models(Models::default());
        let mut tx = ImeTransaction::new(SessionId(8));
        tx.enter_editor(PrivacyPolicy {
            field: FieldKind::Normal, allow_personalization: false,
        }, Target::Verified).unwrap();
        tx.refresh(0..0, "quanli", "", "").unwrap();
        let readonly = engine.generate_text("quanli", "", tx.scope(), tx.policy()).unwrap();
        assert_eq!(readonly.choices.iter().take(3).map(|c| c.text.as_str()).collect::<Vec<_>>(),
                   ["权利", "权力", "全力"]);
        assert!(readonly.choices.iter().filter(|c| c.completion).count() >= 4);
        let (_, reply) = engine.query_ranked(&mut tx, &[], &|_, _| 0,
            openless_ime_engine::protocol::FieldKind::Normal).unwrap();
        let rows = &reply.choices;
        assert_eq!(rows.iter().take(3).map(|c| c.text.as_str()).collect::<Vec<_>>(),
                   ["权利", "权力", "全力"]);
        assert!(rows[..3].iter().all(|c| !c.completion && c.bytes == (0..6)));
        assert!(rows[3..].iter().filter(|c| c.completion).count() >= 4);
    }

    #[test]
    fn tail_completion_yields_only_to_a_verified_first_reading() {
        use super::super::tests::fixture;
        let pack = fixture(Kind::Pinyin, &[
            ("shang dian", "商店", 900), ("shang diao", "上调", 800),
            ("shang", "上", 100), ("di", "地", 100),
        ]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        for (text, keep) in [("上", true), ("山", false)] {
            let scope = ImeTransaction::new(SessionId(448)).scope();
            let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: false };
            let mut reply = engine.generate_text("shangdi", "", scope, policy).unwrap();
            reply.choices = (1..=20).map(|i| Choice {
                id: CandidateId(i),
                text: if i == 20 { text.into() } else { format!("词{i}") },
                bytes: 0..if i == 20 { 5 } else { 7 },
                source: Kind::Pinyin,
                score: -100,
                completion: false,
            }).collect();
            let (preferred, _) = engine.tail_syllable_words(&mut reply, None);
            assert!(!preferred.is_empty());
            assert_eq!(reply.choices.len(), lattice::MAX_CHOICES);
            assert_eq!(reply.choices.iter().any(|c| c.id == CandidateId(20)
                && c.bytes == (0..5) && c.text == text && !c.completion), keep);
            let ids: HashSet<_> = reply.choices.iter().map(|c| c.id.0).collect();
            assert_eq!(ids.len(), reply.choices.len());
            assert!(preferred.is_subset(&ids));
        }
    }

    #[test]
    fn phrase_evidence_is_specific_to_the_reading() {
        let pack = super::super::tests::fixture(
            Kind::Pinyin,
            &[
                ("bu shi", "不是", 999_999),
                ("fa le", "发了", 80),
                ("bu dui", "不", 10),
            ],
        );
        assert_eq!(pack.han_count("bu", '不'), 999_999);
        assert_eq!(pack.han_count("fou", '不'), 0);
        assert_eq!(pack.han_count("fa", '发'), 80);
    }

    #[test]
    fn unfinished_syllables_are_not_multiple_initials() {
        for raw in ["l", "lin", "zh", "zhon", "shi", "xian"] {
            assert_eq!(reading_budget(raw), Some(1));
        }
        for raw in ["nih", "niha", "nihao", "xianz", "xianzai", "zhongs"] {
            assert_eq!(reading_budget(raw), Some(2));
        }
        for raw in ["nh", "xi'an", "ABC"] {
            assert_eq!(reading_budget(raw), None);
        }
    }

    #[test]
    fn exact_reading_fills_menu_beyond_the_preferred_eight() {
        let pack = super::super::tests::fixture(Kind::Pinyin, &[
            ("shi", "是", 100), ("shi", "时", 90), ("shi", "市", 80), ("shi", "事", 70),
            ("shi", "十", 60), ("shi", "使", 50), ("shi", "式", 40), ("shi", "试", 30),
            ("shi", "师", 20), ("shi", "诗", 10),
        ]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        let mut tx = ImeTransaction::new(SessionId(18));
        let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: false };
        tx.enter_editor(policy, Target::Verified).unwrap();
        tx.refresh(0..0, "shi", "", "").unwrap();
        let mut reply = engine.generate_text("shi", "", tx.scope(), policy).unwrap();
        reply.choices.clear();
        let preferred = engine.short_readings(&mut reply);
        assert_eq!(preferred.len(), 8);
        assert_eq!(reply.choices.len(), 10);
        assert_eq!(reply.choices[8].text, "师");
        assert!(reply.choices.iter().all(|c| c.bytes == (0..3) && !c.completion));
    }

    #[test]
    fn initial_has_its_own_single_character_pool_and_preserves_transaction_ranges() {
        use super::super::tests::fixture;
        let phrases = fixture(
            Kind::Pinyin,
            &[
                ("le ba", "了吧", 999_999),
                ("bian ge", "变革", 500_000),
                ("bian geng cheng", "变更成", 500_000),
                ("li jie", "理解", 500_000),
                ("li an", "立案", 999_999),
                ("ni hao", "你好", 500_000),
                ("chong dian shi", "充电时", 6000),
                ("chong dian shi", "充电式", 5805),
                ("cheng du shi", "成都市", 30000),
            ],
        );
        let readings = fixture(
            Kind::Pinyin,
            &[
                ("le", "乐", 1),
                ("biang", "𰻝", 1),
                ("le", "了", 1),
                ("li", "㰀", 1),
                ("li", "理", 1),
                ("lian", "连", 1),
                ("ni", "你", 1),
                ("hao", "好", 1),
            ],
        );
        let mut engine =
            NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![phrases, readings]).unwrap();
        engine.set_models(Models::default());
        for (raw, expected) in [
            ("l", "了"),
            ("biang", "𰻝"),
            ("biangc", "变更成"),
            ("biange", "变革"),
            ("li", "理"),
            ("lian", "连"),
            ("li'an", "立案"),
            ("nihao", "你好"),
            ("nh", "你好"),
            ("nhao", "你好"),
            ("nih", "你好"),
            ("chongdianshi", "充电时"),
            ("chongdians", "充电时"),
            ("cdshi", "成都市"),
            ("cds", "成都市"),
        ] {
            let mut tx = ImeTransaction::new(SessionId(8));
            tx.enter_editor(
                PrivacyPolicy {
                    field: FieldKind::Normal,
                    allow_personalization: false,
                },
                Target::Verified,
            )
            .unwrap();
            tx.refresh(0..0, raw, "", "").unwrap();
            let (ticket, reply) = engine
                .query_ranked(
                    &mut tx,
                    &[],
                    &|_, _| 0,
                    openless_ime_engine::protocol::FieldKind::Normal,
                )
                .unwrap();
            assert_eq!(reply.choices[0].text, expected, "{raw}");
            assert_eq!(reply.choices[0].bytes, 0..raw.len());
            if matches!(raw, "cdshi" | "cds") {
                assert!(reply
                    .choices
                    .iter()
                    .any(|c| c.text == "充电时" && c.bytes == (0..raw.len())));
            }
            if raw == "l" {
                assert!(reply.choices.iter().all(|c| c.text.chars().count() == 1));
            }
            if raw == "lian" {
                assert!(reply.choices.iter().any(|c| c.text == "立案"));
            }
            engine.publish(&mut tx, ticket, reply).unwrap();
        }
    }

    #[test]
    fn text_generation_recovers_abbreviations_outside_the_prefix_page() {
        use super::super::tests::fixture;
        let distractors: Vec<_> = (0..520)
            .map(|i| format!("干子{}", char::from_u32(0x4e00 + i).unwrap()))
            .collect();
        let mut rows = vec![
            ("guang zi neng liang", "光子能量", 100),
            ("cha nan", "茶楠", 100),
            ("chan", "产", 1000),
        ];
        rows.extend(
            distractors
                .iter()
                .map(|text| ("gan zi ni", text.as_str(), 1000)),
        );
        let mut engine =
            NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![fixture(Kind::Pinyin, &rows)])
                .unwrap();
        engine.set_models(Models::default());
        let scope = ImeTransaction::new(SessionId(93)).scope();
        let policy = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        };
        for (raw, expected) in [
            ("gznl", "光子能量"),
            ("guangznl", "光子能量"),
            ("guangzinl", "光子能量"),
            ("guangzinengliang", "光子能量"),
            ("chan", "产"),
        ] {
            let reply = engine.generate_text(raw, "", scope, policy).unwrap();
            assert_eq!(reply.choices[0].text, expected, "{raw}");
            assert_eq!(reply.choices[0].bytes, 0..raw.len(), "{raw}");
            assert!(!reply.choices[0].completion, "{raw}");
        }
        let reply = engine.generate_text("chan", "", scope, policy).unwrap();
        assert!(reply
            .choices
            .iter()
            .any(|c| c.text == "茶楠" && c.bytes == (0..4) && !c.completion));
        let pack = fixture(Kind::Pinyin, &rows);
        let parts = ["guang", "z", "n", "l"];
        assert_eq!(pack.mixed(&parts).collect::<Vec<_>>(), [("光子能量", 100)]);
        // A separate three-syllable bucket exercises the old 512-row cutoff.
        rows.push(("guang zi neng", "光子能", 100));
        let pack = fixture(Kind::Pinyin, &rows);
        assert_eq!(
            pack.mixed(&["guang", "z", "n"]).collect::<Vec<_>>(),
            [("光子能", 100)]
        );
    }

    #[test]
    fn indexed_abbreviations_compose_words_and_keep_prefix_consumption() {
        use super::super::tests::fixture;
        let words = fixture(
            Kind::Pinyin,
            &[
                ("bo li", "玻璃", 500_000),
                ("guang zi", "光子", 400_000),
                ("neng liang", "能量", 300_000),
                ("chan", "产", 100),
            ],
        );
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![words]).unwrap();
        engine.set_models(Models::default());
        for raw in ["blnl", "bolnl", "gznl", "guangznl", "guangzinl"] {
            let expected = if raw.starts_with('b') {
                "玻璃能量"
            } else {
                "光子能量"
            };
            let prefix = if raw.starts_with('b') {
                "玻璃"
            } else {
                "光子"
            };
            let prefix_end = raw.len() - 2;
            let mut tx = ImeTransaction::new(SessionId(94));
            tx.enter_editor(
                PrivacyPolicy {
                    field: FieldKind::Normal,
                    allow_personalization: false,
                },
                Target::Verified,
            )
            .unwrap();
            tx.refresh(0..0, raw, "", "").unwrap();
            let direct = engine
                .generate_text(raw, "", tx.scope(), tx.policy())
                .unwrap();
            assert!(
                direct
                    .choices
                    .iter()
                    .any(|c| c.text == expected && c.bytes == (0..raw.len()) && !c.completion),
                "{raw}: {:?}",
                direct.choices
            );
            assert!(
                direct
                    .choices
                    .iter()
                    .any(|c| c.text == prefix && c.bytes == (0..prefix_end)),
                "{raw}"
            );
            let ids: HashSet<_> = direct.choices.iter().map(|c| c.id.0).collect();
            assert_eq!(ids.len(), direct.choices.len());
            let (ticket, reply) = engine
                .query_ranked(
                    &mut tx,
                    &[],
                    &|_, _| 0,
                    openless_ime_engine::protocol::FieldKind::Normal,
                )
                .unwrap();
            assert!(
                reply
                    .choices
                    .iter()
                    .any(|c| c.text == expected && c.bytes == (0..raw.len())),
                "{raw}"
            );
            engine.publish(&mut tx, ticket, reply).unwrap();
        }
    }

    #[test]
    fn full_span_requires_evidence_and_retains_identity() {
        use super::super::tests::fixture;
        let d = lexicon::Dictionary::new(vec![fixture(Kind::Pinyin, &[("zheng", "正", 10)])]);
        let mut full = Choice {
            id: CandidateId(19),
            text: "正".into(),
            bytes: 0..5,
            source: Kind::Pinyin,
            score: -1500,
            completion: false,
        };
        let prefix = Choice {
            id: CandidateId(3),
            text: "着呢".into(),
            bytes: 0..4,
            score: -800,
            ..full.clone()
        };
        assert!(prefer_complete(&d, "zhneg", &full, &prefix));
        full.text = "真".into();
        assert!(!prefer_complete(&d, "zhneg", &full, &prefix));
        full.text = "你好".into();
        assert!(prefer_complete(&d, "nihao", &full, &prefix));
        assert!(!prefer_complete(&d, "nihoo", &full, &prefix));
        for word in ["𠮷好", "𰻝𰻝"] {
            full.text = word.into();
            assert!(prefer_complete(&d, "nihao", &full, &prefix));
            assert!(!prefer_complete(&d, "nihoo", &full, &prefix));
            assert!(!prefer_complete(&d, "nihao", &full, &full));
        }
        full.text = "🙂好".into();
        assert!(!prefer_complete(&d, "nihao", &full, &prefix));
        full.text = "你好".into();
        full.score = -4000;
        assert!(!prefer_complete(&d, "nihao", &full, &prefix));
        assert_eq!(prefix.bytes, 0..4);
        assert_eq!(full.id, CandidateId(19));
    }

    #[test]
    fn transaction_keeps_learned_prefix_and_original_consume_ranges() {
        let pack = super::super::tests::fixture(
            Kind::Pinyin,
            &[("ni", "你", 1_000_000), ("ni hao", "你好", 10_000)],
        );
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        engine.set_models(Models::default());
        for (boost, expected) in [(0, "你好"), (600, "你")] {
            let mut tx = ImeTransaction::new(SessionId(17));
            tx.enter_editor(
                PrivacyPolicy {
                    field: FieldKind::Normal,
                    allow_personalization: true,
                },
                Target::Verified,
            )
            .unwrap();
            tx.refresh(0..0, "nihao", "", " ").unwrap();
            let (ticket, reply) = engine
                .query_ranked(
                    &mut tx,
                    &[],
                    &|_, word| if word == "你" { boost } else { 0 },
                    openless_ime_engine::protocol::FieldKind::Normal,
                )
                .unwrap();
            assert_eq!(reply.choices[0].text, expected);
            let partial = reply.choices.iter().find(|c| c.text == "你").unwrap();
            assert_eq!(partial.bytes, 0..2);
            assert_eq!(partial.id, CandidateId(2));
            engine.publish(&mut tx, ticket, reply).unwrap();
        }
    }

    #[test]
    fn candidate_only_generation_uses_dictionary_generation_and_preserves_editor_scope() {
        let pack = super::super::tests::fixture(Kind::Pinyin, &[("ni", "你", 100)]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        engine.set_models(Models::default());
        let tx = ImeTransaction::new(SessionId(17));
        let mut scope = tx.scope();
        scope.editor_generation = engine.dictionary.generation() + 100;
        scope.context_revision = 42;
        let policy = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        };
        let reply = engine.generate_text("ni", "", scope, policy).unwrap();
        assert_eq!(reply.stamp.scope, scope);
        assert_eq!(reply.stamp.revision, 42);
        assert_eq!(reply.stamp.generation, engine.dictionary.generation());
        assert_eq!(reply.choices()[0].text, "你");
        let generation = reply.stamp.generation;
        engine.mount("hot", None).unwrap();
        assert_ne!(engine.dictionary.generation(), generation);
        let reply = engine.generate_text("ni", "", scope, policy).unwrap();
        assert_eq!(reply.stamp.generation, engine.dictionary.generation());
        assert_eq!(reply.stamp.scope, scope);
    }

    #[test]
    fn bundle_snapshot_keeps_distinct_model_roles_and_words_disabled() {
        use super::super::lexicon::Lexicon;
        use crate::ime_compact_lm::{self, ActiveModels, CompactLmBundle};
        use std::sync::Arc;
        let _test_lock = ime_compact_lm::tests::ACTIVE_TEST_LOCK.lock().unwrap();
        let _restore = ime_compact_lm::tests::ActiveRestore(ime_compact_lm::snapshot_active());
        *ime_compact_lm::active_guard() = Some(ActiveModels::Legacy(Arc::new(
            ime_compact_lm::tests::composition_model(),
        )));
        let chars = Arc::new(ime_compact_lm::tests::composition_model());
        let words = Arc::new(ime_compact_lm::tests::word_model());
        let mut active = ime_compact_lm::active_guard();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            NativeImeEngine::new(Mode::Nine, vec![]).unwrap()
        });
        started_rx.recv().unwrap();
        *active = Some(ActiveModels::Bundle(Arc::new(CompactLmBundle {
            chars: chars.clone(),
            words: words.clone(),
            manifest_id: "engine-pairing".into(),
            generation: 1,
        })));
        drop(active);
        let mut engine = reader.join().unwrap();
        assert!(Arc::ptr_eq(
            engine.configured_models.chars.as_ref().unwrap(),
            &chars
        ));
        assert!(Arc::ptr_eq(
            engine.configured_models.words.as_ref().unwrap(),
            &words
        ));
        assert_eq!(
            engine
                .configured_models
                .chars
                .as_ref()
                .unwrap()
                .score_token(&[], "丙"),
            (-4., 0)
        );
        assert_eq!(
            engine
                .configured_models
                .words
                .as_ref()
                .unwrap()
                .score_token(&[], "丙"),
            (-8., 0)
        );
        assert!(!engine.word_evidence_enabled());
        assert!(engine.dictionary.models().words.is_none());
        engine.set_word_evidence_enabled(true);
        assert!(Arc::ptr_eq(
            engine.dictionary.models().words.as_ref().unwrap(),
            &words
        ));
        assert_eq!(
            engine
                .dictionary
                .models()
                .words
                .as_ref()
                .unwrap()
                .score_token(&[], "丙"),
            (-8., 0)
        );
        engine.set_word_evidence_enabled(false);
        assert!(engine.dictionary.models().words.is_none());
    }

    #[test]
    fn word_evidence_is_disabled_by_default_and_can_be_enabled_explicitly() {
        let mut engine = NativeImeEngine::new(Mode::Nine, vec![]).unwrap();
        assert!(!engine.word_evidence_enabled());
        engine.set_word_evidence_enabled(true);
        assert!(engine.word_evidence_enabled());
        engine.set_word_evidence_enabled(false);
        assert!(!engine.word_evidence_enabled());
    }
}
