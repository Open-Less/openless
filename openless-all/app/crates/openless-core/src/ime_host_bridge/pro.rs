//! Ticketed Chinese queries and finite local expansions. No host edits outside commit().
use super::*;
use crate::ime_joint::{english, intent};
use crate::ime_pro::{self as features, Clock, Config, Query};
// Final page budget shared by the Chinese lanes. Twenty rows keeps the
// existing top-20 recall contract while cutting the old 32-row page walk.
const CANDIDATE_CAP: usize = 20;
// The reranker accepts at most 32 rows. Reserve one slot for raw so a saturated
// merge pool plus the raw escape remains within that validation limit.
const MERGE_POOL_CAP: usize = 31;
const MERGE_COLLECT_CAP: usize = 96;
// Length-tier quotas for final pure-Han rows: long sentence/whole-phrase rows
// stay rare, three-character words bounded, two-character words plentiful,
// and one-character rows only fill the tail as a fallback.
const LONG_QUOTA: usize = 3;
const THREE_QUOTA: usize = 4;
const TWO_QUOTA: usize = 10;
const ONE_QUOTA: usize = 6;
const TIER_QUOTA: [usize; 5] = [0, ONE_QUOTA, TWO_QUOTA, THREE_QUOTA, LONG_QUOTA];
const POOL_TWO_RESERVE: usize = 12;
const POOL_THREE_RESERVE: usize = 4;
const POOL_EXACT_RESERVE: usize = MERGE_POOL_CAP - POOL_TWO_RESERVE - POOL_THREE_RESERVE;
fn is_pure_han_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}
fn han_tier(text: &str) -> usize {
    text.chars().count().min(4)
}
/// Reserve up to fifteen exact decoder rows, plus ample two/three-character
/// Han words inside the bounded recall pool, preserving original lane order.
fn trim_merge_pool(texts: &mut Vec<(String, u16)>, exact: &[String]) {
    if texts.len() <= MERGE_POOL_CAP {
        return;
    }
    let mut keep = vec![false; texts.len()];
    let mut kept = 0usize;
    for (i, (text, _)) in texts.iter().enumerate() {
        if kept == POOL_EXACT_RESERVE {
            break;
        }
        if exact.iter().any(|e| e == text) {
            keep[i] = true;
            kept += 1;
        }
    }
    let (mut two, mut three) = (0usize, 0usize);
    for (i, (text, _)) in texts.iter().enumerate() {
        if kept == MERGE_POOL_CAP {
            break;
        }
        if keep[i] || !is_pure_han_text(text) {
            continue;
        }
        let n = text.chars().count();
        if n == 2 && two < POOL_TWO_RESERVE {
            keep[i] = true;
            kept += 1;
            two += 1;
        } else if n == 3 && three < POOL_THREE_RESERVE {
            keep[i] = true;
            kept += 1;
            three += 1;
        }
    }
    for (keep_slot, _) in keep.iter_mut().zip(texts.iter()) {
        if kept == MERGE_POOL_CAP {
            break;
        }
        if !*keep_slot {
            *keep_slot = true;
            kept += 1;
        }
    }
    let mut at = 0usize;
    texts.retain(|_| {
        let k = keep[at];
        at += 1;
        k
    });
}
/// Apply quotas without moving surviving rows across reranker positions.
fn trim_final_output(mut output: Vec<String>) -> Vec<String> {
    let mut counts = [0usize; 5];
    output.retain(|text| {
        if !is_pure_han_text(text) {
            return true;
        }
        let tier = han_tier(text);
        counts[tier] += 1;
        counts[tier] <= TIER_QUOTA[tier]
    });
    output.truncate(CANDIDATE_CAP);
    output
}
#[derive(Default)]
pub(super) struct ProState {
    pub config: Config,
    pub pending: Option<Pending>,
    pub t9_lock: Option<(String, String, Id)>,
    pub clipboard: crate::ime_fourteen::Clipboard,
    pub originals: BTreeMap<String, String>,
}
pub(super) struct Pending {
    id: Id,
    scope: tx::Scope,
    input: String,
    queries: Vec<Query>,
    initial_start: usize,
    lexicon_enabled: bool,
    special_mode: bool,
    lease: Option<u64>,
    reservation: tx::CandidateRequest,
}
// Keep lexicon hits in their original prefix (used by case-insensitive dedup below),
// but reserve eight exact-decoder slots before composition can consume the pool.
fn reserve_exact_and_composed(
    texts: &mut Vec<(String, u16)>,
    exact: &[String],
    composed: &[String],
    input: &str,
) {
    for text in exact
        .iter()
        .filter(|text| text.as_str() != input)
        .take(8)
        .chain(composed)
    {
        if texts.len() >= MERGE_COLLECT_CAP {
            break;
        }
        if !texts.iter().any(|(s, _)| s == text) {
            texts.push((text.clone(), 0));
        }
    }
}

// Fuzzy/initial lanes carry the configured edit penalty. Dividing by 50 keeps
// a default 800-point penalty material (~16 score units) yet small enough to
// leave the corrected row selectable above the raw escape.
fn edit_cost_penalty(cost: u16) -> i64 {
    -i64::from(cost) / 50
}
fn error(e: features::Error) -> Error {
    match e {
        features::Error::Privacy => Error::PrivacyDenied,
        features::Error::Limit => Error::Limit,
        _ => Error::InvalidInput,
    }
}
impl Controller {
    pub(super) fn set_script(
        &mut self,
        traditional: bool,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        let s = self.transaction.snapshot().ok_or(Error::StaleScope)?;
        let raw_preferred = s.preferred().id().0 == 0;
        let mut originals = BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        let candidates = s
            .candidates()
            .iter()
            .filter_map(|c| {
                let original = self
                    .pro
                    .originals
                    .get(c.text())
                    .map(String::as_str)
                    .unwrap_or(c.text());
                let text = crate::ime_fourteen::script(original, traditional);
                if !seen.insert(text.clone()) {
                    return None;
                }
                originals.insert(text.clone(), original.to_string());
                Some(
                    tx::Candidate::new(c.id(), text, c.consume_range())
                        .with_external_context(c.is_external_context()),
                )
            })
            .collect();
        self.expire(host);
        self.pro.config.traditional = traditional;
        self.pro.originals = originals;
        let request = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        if raw_preferred {
            self.transaction
                .publish_raw_preferred(request, candidates)?;
        } else {
            self.transaction.publish(request, candidates)?;
        }
        Ok(())
    }
    pub(super) fn configure_pro(
        &mut self,
        config: Config,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        self.advanced(self.transaction.scope().into())?;
        self.undo_host_state(self.inspect(host)?)?;
        if !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        config.validate().map_err(error)?;
        self.expire(host);
        self.pro.t9_lock = None;
        self.pro.originals.clear();
        if !config.clipboard {
            self.pro.clipboard.clear();
        }
        // Stable OL normalization-v1 semantic IDs, never resource/model generations.
        self.rank32_schema_id = match config.scheme {
            features::Scheme::Full => 1,
            features::Scheme::Flypy => 2,
            features::Scheme::Natural => 3,
            features::Scheme::Microsoft => 4,
            features::Scheme::Sogou => 5,
            features::Scheme::Abc => 6,
            features::Scheme::Pyjj => 7,
            features::Scheme::Ziguang => 8,
            features::Scheme::Wubi86 => 9,
            features::Scheme::Wubi98 => 10,
            features::Scheme::WubiNewCentury => 11,
        };
        self.rank32_mode = u8::from(config.t9);
        self.pro.config = config;
        Ok(())
    }
    pub(super) fn plan_pro(
        &mut self,
        scope: Scope,
        input: String,
        english: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let _policy = self.advanced(scope)?;
        self.undo_host_state(self.inspect(host)?)?;
        if input.is_empty()
            || self
                .transaction
                .snapshot()
                .is_none_or(|s| s.raw().text() != input)
        {
            return Err(Error::StaleScope);
        }
        let special_mode = !english
            && !self.pro.config.snippets.iter().any(|s| s.trigger == input)
            && super::input_modes::candidates(&self.pro.config, &input).is_some();
        let unsupported = english
            || self.pro.config.scheme != features::Scheme::Full
            || self.pro.config.t9
            || self.pro.t9_lock.is_some()
            || special_mode
            || self.pro.config.snippets.iter().any(|s| s.trigger == input)
            || input.len() > 128;
        if self.candidate_route == CandidateRoute::Rime || !self.native_resources_ready {
            return Err(Error::NativeUnavailable);
        }
        if unsupported {
            return Err(Error::NativeUnsupported);
        }
        self.pro.pending = None;
        match self.query_native_candidates() {
            Ok(()) => {
                events.push(Event::CandidateRouteSelected {
                    backend: CandidateBackend::Native,
                    reason: "verified_resources".into(),
                });
                Ok(())
            }
            Err(_) => Err(Error::NativeUnavailable),
        }
    }
    /// Explicit host-mode request only; native failures never dispatch here.
    pub(super) fn plan_host_candidates(
        &mut self,
        scope: Scope,
        input: String,
        english: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let policy = self.advanced(scope)?;
        self.undo_host_state(self.inspect(host)?)?;
        if input.is_empty()
            || self
                .transaction
                .snapshot()
                .is_none_or(|s| s.raw().text() != input)
        {
            return Err(Error::StaleScope);
        }
        let special_mode = !english
            && !self.pro.config.snippets.iter().any(|s| s.trigger == input)
            && super::input_modes::candidates(&self.pro.config, &input).is_some();
        let prefix = self
            .pro
            .t9_lock
            .as_ref()
            .filter(|(raw, _, revision)| {
                input.starts_with(raw) && *revision == self.document_revision
            })
            .map(|(_, s, _)| s.as_str())
            .unwrap_or("");
        let mut queries = features::plan_prefix_vocabulary(
            policy,
            &self.pro.config,
            &input,
            english,
            prefix,
            self.pro.config.t9.then(|| self.lexicon.t9_vocabulary()),
        )
        .map_err(error)?;
        let full =
            !english && self.pro.config.scheme == features::Scheme::Full && !self.pro.config.t9;
        // Double-pinyin expands to full-pinyin readings (e.g. `nihc` -> `ni'hao`);
        // those readings use the same local lexicon composition/recall as full pinyin.
        let dual = !english
            && !self.pro.config.t9
            && self.pro.config.scheme != features::Scheme::Full
            && !self.pro.config.scheme.is_wubi();
        if full && queries.len() < 8 {
            for text in features::neighbor_queries(policy, &input) {
                if queries.len() == 8 || queries.iter().any(|q| q.text == text) {
                    continue;
                }
                queries.push(Query {
                    text,
                    cost: self.pro.config.penalty,
                });
            }
        }
        let initial_start = queries.len();
        let dual_seed = if dual {
            queries
                .iter()
                .find(|q| q.cost == 0)
                .map(|q| q.text.replace('\'', ""))
        } else {
            None
        };
        if full || dual_seed.is_some() {
            let seed = dual_seed.as_deref().unwrap_or(input.as_str());
            for text in self.lexicon.initial_queries(seed) {
                if queries.len() == 8 {
                    break;
                }
                if !queries.iter().any(|q| q.text == text) {
                    queries.push(Query {
                        text,
                        cost: self.pro.config.penalty,
                    });
                }
            }
        }
        let syllables = if self.pro.config.t9
            && !self.pro.config.scheme.is_wubi()
            && input.len() <= 32
            && !english
            && input.bytes().all(|b| (b'2'..=b'9').contains(&b))
        {
            crate::ime_fourteen::t9_with_vocabulary(&input, prefix, self.lexicon.t9_vocabulary())
                .map_err(error)?
                .syllables
        } else {
            vec![]
        };
        if special_mode {
            queries.clear();
        }
        let id = self.handle_id()?;
        let reservation = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        events.push(Event::ProPlanned {
            ticket: id,
            queries: queries.iter().map(|q| q.text.clone()).collect(),
            host_tail_allowed: self.daily.preferences.is_empty() && !special_mode,
            syllables,
        });
        // Separate English / T9 / ordinary composition namespaces.
        self.rank32_mode = if english {
            2
        } else {
            u8::from(self.pro.config.t9)
        };
        self.pro.pending = Some(Pending {
            id,
            scope: self.transaction.scope(),
            input,
            queries,
            initial_start,
            lexicon_enabled: (full || dual) && !special_mode,
            special_mode,
            lease: None,
            reservation,
        });
        Ok(())
    }
    pub(super) fn publish_primary(
        &mut self,
        ticket: Id,
        mut results: Vec<Vec<String>>,
        mut evidence: Vec<Vec<Option<rerank::NativeEvidence>>>,
        clock: Clock,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let p = self
            .pro
            .pending
            .as_ref()
            .filter(|p| p.id == ticket && p.lease.is_none())
            .ok_or(Error::StaleHandle)?;
        if p.queries.is_empty() || results.len() != 1 || evidence.len() > 1 {
            return Err(Error::InvalidInput);
        }
        let (queries, initial_start, input, scope, lexicon_enabled) = (
            p.queries.clone(),
            p.initial_start,
            p.input.clone(),
            p.scope,
            p.lexicon_enabled,
        );
        results.resize_with(queries.len(), Vec::new);
        if !evidence.is_empty() {
            evidence.resize_with(queries.len(), Vec::new);
        }
        self.publish_pro(ticket, results, evidence, clock, host, events)?;
        let lease = self.transaction.snapshot().map(|s| s.candidate_revision());
        let reservation = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        self.pro.pending = Some(Pending {
            id: ticket,
            scope,
            input,
            queries,
            initial_start,
            lexicon_enabled,
            special_mode: false,
            lease,
            reservation,
        });
        Ok(())
    }
    pub(super) fn publish_pro(
        &mut self,
        ticket: Id,
        results: Vec<Vec<String>>,
        evidence: Vec<Vec<Option<rerank::NativeEvidence>>>,
        clock: Clock,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let policy = self.advanced(self.transaction.scope().into())?;
        self.undo_host_state(self.inspect(host)?)?;
        if self.pro.pending.as_ref().is_none_or(|p| p.id != ticket) {
            return Err(Error::StaleHandle);
        }
        let p = self.pro.pending.take().ok_or(Error::StaleHandle)?;
        if p.scope != self.transaction.scope()
            || self
                .transaction
                .snapshot()
                .is_none_or(|s| s.raw().text() != p.input)
        {
            return Err(Error::StaleScope);
        }
        if results.len() != p.queries.len()
            || results
                .iter()
                .any(|v| v.len() > 16 || v.iter().any(|s| s.is_empty() || !short_text(s, 4096)))
        {
            return Err(Error::Limit);
        }
        if !evidence.is_empty()
            && (evidence.len() != results.len()
                || evidence
                    .iter()
                    .zip(&results)
                    .any(|(e, r)| e.len() != r.len()))
        {
            return Err(Error::InvalidInput);
        }
        // Modes reserve no decoder queries and publish through the same transaction fence.
        if p.special_mode {
            if let Some(rows) = super::input_modes::candidates(&self.pro.config, &p.input) {
                let mut seen = std::collections::HashSet::new();
                let candidates = rows
                    .into_iter()
                    .map(|text| crate::ime_fourteen::script(&text, self.pro.config.traditional))
                    .filter(|text| seen.insert(text.clone()))
                    .enumerate()
                    .map(|(i, text)| {
                        tx::Candidate::new(
                            tx::CandidateId(i as u64 + 1),
                            text,
                            0..p.input.chars().count(),
                        )
                    })
                    .collect();
                self.pro.originals.clear();
                self.transaction.publish(p.reservation, candidates)?;
                return Ok(());
            }
        }
        let mut native_rows = BTreeMap::new();
        let lexicon = self.lexicon.clone();
        let full_scheme = self.pro.config.scheme == features::Scheme::Full;
        // Double-pinyin decoder lanes carry expanded full-pinyin readings. Use them for the
        // same lexicon recall/composition/lookup that full pinyin applies to its raw input.
        let dual_readings: Vec<(usize, String)> = if p.lexicon_enabled
            && !full_scheme
            && !self.pro.config.scheme.is_wubi()
            && !self.pro.config.t9
        {
            let mut readings: Vec<(usize, String)> = Vec::new();
            for (i, query) in p.queries.iter().enumerate() {
                if query.cost != 0 {
                    continue;
                }
                let reading = query.text.replace('\'', "");
                if reading.is_empty()
                    || reading.len() > 128
                    || !reading.bytes().all(|b| b.is_ascii_lowercase())
                    || readings.iter().any(|(_, existing)| existing == &reading)
                {
                    continue;
                }
                readings.push((i, reading));
            }
            readings
        } else {
            Vec::new()
        };
        let lexicon_enabled = p.lexicon_enabled && (full_scheme || !dual_readings.is_empty());
        let exact_lane = p
            .queries
            .iter()
            .position(|query| query.cost == 0 && query.text == p.input);
        let initial_candidates = if lexicon_enabled {
            if dual_readings.is_empty() {
                lexicon.initial_candidates(&p.input)
            } else {
                let mut rows: Vec<&str> = Vec::new();
                for (_, reading) in &dual_readings {
                    for text in lexicon.initial_candidates(reading) {
                        if !rows.contains(&text) {
                            rows.push(text);
                        }
                    }
                }
                rows
            }
        } else {
            Vec::new()
        };
        let initial_penalty = self.pro.config.penalty;
        let lane = |text: &str| {
            p.queries
                .iter()
                .zip(&results)
                .enumerate()
                .filter(|(_, (_, rows))| rows.iter().any(|s| s == text))
                .min_by_key(|(_, (q, _))| q.cost)
                .map(|(i, (q, _))| {
                    (
                        if i >= p.initial_start {
                            rerank::Origin::Initial
                        } else if q.cost > 0 {
                            rerank::Origin::Fuzzy
                        } else {
                            rerank::Origin::Local
                        },
                        q.cost,
                    )
                })
                .or_else(|| {
                    initial_candidates
                        .contains(&text)
                        .then_some((rerank::Origin::Initial, initial_penalty))
                })
        };
        // Only the unchanged, zero-cost full-pinyin lane carries raw coverage. Never lend
        // evidence from a repair/initial/T9/Wubi/English lane or an externally added row.
        if self.pro.config.scheme == features::Scheme::Full && self.rank32_mode == 0 {
            for (lane, query) in p.queries.iter().enumerate() {
                if query.cost != 0 || query.text != p.input {
                    continue;
                }
                for (text, fact) in results[lane]
                    .iter()
                    .zip(evidence.get(lane).into_iter().flatten())
                {
                    if let Some(fact) = fact.filter(|e| {
                        e.rank < 16 && e.consume_start == 0 && e.consume_end == p.input.len()
                    }) {
                        native_rows.entry(text.clone()).or_insert(fact);
                    }
                }
            }
        }
        let hits: Vec<_> = if lexicon_enabled {
            let mut merged: Vec<context_lexicon::LexiconHit> = Vec::new();
            if dual_readings.is_empty() {
                let decoded: Vec<_> = p
                    .queries
                    .iter()
                    .zip(&results)
                    .filter(|(query, _)| query.cost == 0 && query.text == p.input)
                    .flat_map(|(_, rows)| rows.iter().map(String::as_str))
                    .collect();
                merged = self.recall_lexicon(&p.input, &decoded);
            } else {
                for (lane, reading) in &dual_readings {
                    let decoded: Vec<_> = results
                        .get(*lane)
                        .into_iter()
                        .flatten()
                        .map(String::as_str)
                        .collect();
                    for hit in self.recall_lexicon(reading, &decoded) {
                        if !merged.iter().any(|prev| prev.text == hit.text) {
                            merged.push(hit);
                        }
                    }
                }
            }
            merged
                .into_iter()
                .filter(|hit| {
                    !hit.text.eq_ignore_ascii_case(&p.input)
                        && (!policy.permits(tx::DataUse::Learning)
                            || rerank::RejectionLookup::rejection_count(
                                &self.rejection,
                                &p.input,
                                &hit.text,
                            ) == 0)
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut texts: Vec<(String, u16)> = hits.iter().map(|hit| (hit.text.clone(), 0)).collect();
        let native_full = native_rows.keys().any(|text| !text.is_ascii());
        // The primary publication has already exposed these rows. Supplemental
        // queries may extend the lease, but must not decode the same beam again.
        let mut composed = if lexicon_enabled && p.lease.is_none() {
            if dual_readings.is_empty() {
                let native = exact_lane.map_or(&[][..], |i| results[i].as_slice());
                lexicon.composed(&p.input, native, self.pro.config.emoji)
            } else {
                let mut rows: Vec<super::lexicon::Decoded> = Vec::new();
                for (lane, reading) in &dual_readings {
                    let native: &[String] = results.get(*lane).map_or(&[][..], Vec::as_slice);
                    for row in lexicon.composed(reading, native, self.pro.config.emoji) {
                        if let Some(existing) = rows.iter_mut().find(|prev| prev.text == row.text) {
                            if row.score > existing.score {
                                *existing = row;
                            }
                        } else {
                            rows.push(row);
                        }
                    }
                }
                rows
            }
        } else {
            Vec::new()
        };
        let exact: Vec<String> = if dual_readings.is_empty() {
            exact_lane.map_or_else(Vec::new, |i| results[i].clone())
        } else {
            dual_readings
                .iter()
                .filter_map(|(lane, _)| results.get(*lane))
                .flatten()
                .cloned()
                .collect()
        };
        if self.daily.auto_space_letters {
            for row in composed.iter_mut().filter(|r| r.mixed) {
                row.text = crate::ime_joint::spaced(&row.text);
            }
        }
        let folded = p.input.to_ascii_lowercase();
        let direct = lexicon_enabled
            && full_scheme
            && p.lease.is_none()
            && folded.bytes().all(|c| c.is_ascii_alphabetic());
        let canonical = direct.then(|| english::canonical(&folded)).flatten();
        let ambiguous = english::ambiguous(&folded);
        let typed = folded != p.input;
        let raw_word = direct
            && ((typed && canonical.is_some())
                || matches!(folded.as_str(), "hello" | "email" | "bug"));
        let mut joint: Vec<String> = canonical
            .filter(|&s| s != p.input)
            .map(str::to_owned)
            .into_iter()
            .collect();
        joint.extend(composed.iter().map(|r| r.text.clone()));
        reserve_exact_and_composed(&mut texts, &exact, &joint, &p.input);
        // The sentence lattice only completes English after a Chinese span.
        // Give a standalone prefix a bounded lane in the same rerank/rejection pass.
        if direct
            && (3..=16).contains(&folded.len())
            && !features::syllables().contains(&folded.as_str())
        {
            for word in english::completions(&folded, self.lexicon.english_index())
                .into_iter()
                .take(3)
            {
                if texts.len() < MERGE_COLLECT_CAP
                    && !texts.iter().any(|(s, _)| s.eq_ignore_ascii_case(word))
                {
                    texts.push((word.to_owned(), self.pro.config.penalty));
                }
            }
        }
        // Fair round-robin: an ambiguous T9 path must not consume the entire merge budget
        // before later paths (e.g. ni'hao) contribute even their first candidate.
        for row in 0..16 {
            for (query, rows) in p.queries.iter().zip(&results) {
                let Some(text) = rows.get(row) else {
                    continue;
                };
                if text == &p.input {
                    continue;
                }
                if let Some((_, (_, cost))) = texts.iter_mut().enumerate().find(|(i, (s, _))| {
                    s == text || (*i < hits.len() && s.eq_ignore_ascii_case(text))
                }) {
                    *cost = (*cost).min(query.cost);
                } else if texts.len() < MERGE_COLLECT_CAP {
                    texts.push((text.clone(), query.cost));
                }
            }
        }
        for &text in &initial_candidates {
            if texts.len() < MERGE_COLLECT_CAP && !texts.iter().any(|(s, _)| s == text) {
                texts.push((text.to_owned(), initial_penalty));
            }
        }
        trim_merge_pool(&mut texts, &exact);
        let mut metadata = vec![rerank::RerankCandidate::new(
            0,
            p.input.clone(),
            rerank::Origin::Raw,
        )];
        for (i, (text, _)) in texts.iter().enumerate() {
            metadata.push(
                rerank::RerankCandidate::new(
                    (i + 1) as u64,
                    text.clone(),
                    lane(text).map_or(rerank::Origin::Local, |l| l.0),
                )
                .with_flags(false, false, true),
            );
        }
        let signals = rerank::Signals::new(
            policy,
            None,
            Some(&self.learning as &dyn rerank::FrequencyLookup),
            Some(self as &dyn rerank::RejectionLookup),
        )
        .with_context_lexicon(&hits);
        let result = rerank::WeightedReranker::new(self.rerank_weights)?.rerank_with_scores(
            &rerank::RerankRequest {
                input: &p.input,
                candidates: &metadata,
                signals: &signals,
            },
            None,
        )?;
        let raw_score = result
            .ranked
            .iter()
            .find(|c| c.id == 0)
            .map(|c| c.score)
            .unwrap_or(0);
        // Common technical abbreviations remain a raw-first escape in Chinese mode unless
        // the exact decoder already provides an ASCII spelling (e.g. CPU). Full pinyin's
        // zero-cost candidates still outrank every initial-recall lane below.
        let abbreviation = [
            "cpu", "gpu", "http", "https", "url", "sdk", "usb", "pdf", "tcp", "udp", "dns", "sql",
            "html", "css", "xml", "json",
        ]
        .contains(&p.input.as_str())
            && !texts
                .iter()
                .any(|(text, cost)| *cost == 0 && text.is_ascii());
        let prefer_raw = raw_word
            || abbreviation
            || ((canonical.is_none() || ambiguous)
                && (composed.is_empty() || native_full)
                && result.ranked.first().is_some_and(|c| c.id == 0));
        let best = composed.iter().map(|r| r.score).max().unwrap_or_default();
        let strong_graph = composed.iter().any(|r| !r.pinyin_competitor);
        let mut ranked: Vec<_> = result
            .ranked
            .into_iter()
            .filter(|c| c.id != 0)
            .filter_map(|c| {
                let cost = texts[c.id as usize - 1].1;
                // Calibrate relative to this input's best path, not absolute sentence length.
                // Keep this signal below a rejection, and don't add a second frequency prior.
                let joint_gain = if canonical == Some(c.text.as_str()) {
                    if ambiguous {
                        -12
                    } else {
                        75
                    }
                } else if let Some(row) = composed.iter().find(|r| r.text == c.text) {
                    let base = if row.completion > 0 {
                        22
                    } else if row.mixed {
                        24
                    } else {
                        25
                    };
                    let weak = row.pinyin_competitor
                        && row.completion == 0
                        && (row.mixed || !exact.is_empty());
                    let context = if row.mixed {
                        english::context_gain(&row.text)
                    } else {
                        0
                    };
                    let gain = base - (best - row.score).min(48) - i64::from(weak) * 40 + context;
                    // Overlapping evidence must not demote a real native conversion.
                    if exact.contains(&c.text) {
                        gain.max(0)
                    } else {
                        gain
                    }
                } else {
                    0
                };
                let adjusted = c.score + joint_gain + edit_cost_penalty(cost);
                if cost > 0 && adjusted <= raw_score {
                    return None;
                }
                Some((c.text, cost, adjusted))
            })
            .collect();
        ranked.sort_by(|a, b| {
            let tier = |row: &(String, u16, i64)| {
                if row.1 != 0 {
                    2
                } else if !native_full
                    && strong_graph
                    && !joint.contains(&row.0)
                    && !hits.iter().any(|hit| hit.text == row.0)
                {
                    1
                } else {
                    0
                }
            };
            tier(a).cmp(&tier(b)).then(b.2.cmp(&a.2))
        });
        let mut extra = features::extras(
            policy,
            &self.pro.config,
            &p.input,
            ranked.first().map(|r| r.0.as_str()),
            clock,
        )
        .map_err(error)?;
        // advanced() above enforces normal/verified fields before any asset lookup.
        // Append only: emoji must never displace the raw or first ordinary candidate.
        if self.pro.config.emoji {
            let key = ranked.first().map_or(p.input.as_str(), |r| r.0.as_str());
            for text in self.lexicon.emoji(key) {
                if !extra.iter().any(|(s, _)| s == &text) {
                    extra.push((text, false));
                }
            }
        }
        let shortcut_text = self
            .pro
            .config
            .snippets
            .iter()
            .any(|s| s.trigger == p.input)
            .then(|| {
                extra
                    .iter()
                    .find(|(_, exact)| *exact)
                    .map(|(s, _)| crate::ime_fourteen::script(s, self.pro.config.traditional))
            })
            .flatten();
        let mut output: Vec<String> = extra
            .iter()
            .filter(|(_, snippet)| *snippet)
            .map(|(s, _)| s.clone())
            .collect();
        let snippet = !output.is_empty();
        let has_conversion = ranked
            .iter()
            .any(|r| r.0.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)));
        output.extend(ranked.into_iter().map(|r| r.0));
        let (single_end, singles) = if lexicon_enabled && !abbreviation && !has_conversion {
            if let Some((lane, reading)) = dual_readings.first() {
                let (end, singles) = self.lexicon.single_fallback(reading);
                let mut covered = 0usize;
                let mut consumed = 0usize;
                for segment in p.queries[*lane].text.split('\'') {
                    if covered + segment.len() <= end {
                        covered += segment.len();
                        consumed += 2;
                    } else {
                        break;
                    }
                }
                (consumed.min(p.input.len()), singles)
            } else {
                self.lexicon.single_fallback(&p.input)
            }
        } else {
            (0, &[][..])
        };
        let prefer_single = single_end == p.input.len() && !singles.is_empty();
        // Without a native row, an ambiguous canonical form (AI) must not hide
        // a whole-syllable fallback (爱). Keep the raw escape separate.
        if ambiguous && prefer_single && !typed && !snippet {
            output.insert(0, singles[0].clone());
        }
        let no_words = output.is_empty() && !prefer_single;
        let mut consumption = BTreeMap::new();
        for single in singles {
            consumption.insert(
                crate::ime_fourteen::script(single, self.pro.config.traditional),
                single_end,
            );
            output.push(single.clone());
        }
        output.extend(
            extra
                .into_iter()
                .filter(|(_, snippet)| !*snippet)
                .map(|(s, _)| s),
        );
        let intent = (self.pro.config.emoji && direct && !snippet)
            .then(|| intent::suggestion(&p.input, output.first().map(String::as_str)))
            .flatten();
        if let Some(text) = &intent {
            output.insert(1.min(output.len()), text.clone());
        }
        if p.lease.is_none() {
            self.pro.originals.clear();
        }
        for text in &mut output {
            let original = text.clone();
            *text = crate::ime_fourteen::script(&original, self.pro.config.traditional);
            self.pro.originals.entry(text.clone()).or_insert(original);
        }
        let mut seen = std::collections::HashSet::new();
        output.retain(|s| s != &p.input && seen.insert(s.clone()));
        // T9 never returns raw digits as a candidate; the digit composition
        // stays in the host raw text and any digit-bearing row is a literal
        // fallback, not a Chinese reading.
        if self.pro.config.t9 {
            output.retain(|s| {
                !s.chars().any(|c| c.is_ascii_digit()) || shortcut_text.as_ref() == Some(s)
            });
        }
        output = trim_final_output(output);
        // Exact user shortcuts always occupy index 1, including digit-only input.
        // Keep an ordinary candidate first, using the literal input if none exists.
        if let Some(text) = &shortcut_text {
            if self.pro.config.templates {
                output.insert(0, text.clone());
            } else {
                super::input_modes::place_shortcut(&mut output, &p.input, text, CANDIDATE_CAP);
            }
        }
        let display_hits: BTreeMap<_, _> = hits
            .into_iter()
            .rev()
            .map(|mut hit| {
                hit.text = crate::ime_fourteen::script(&hit.text, self.pro.config.traditional);
                (hit.text.clone(), hit)
            })
            .collect();
        let consume_end = |text: &str| {
            consumption
                .get(text)
                .copied()
                .unwrap_or_else(|| p.input.chars().count())
        };
        let external = |text: &str| {
            display_hits
                .get(text)
                .is_some_and(context_lexicon::LexiconHit::external_only)
        };
        let mut supplemental = None;
        if let Some(revision) = p.lease {
            let snapshot = self
                .transaction
                .snapshot()
                .filter(|s| s.candidate_revision() == revision)
                .ok_or(Error::StaleScope)?;
            let mut leased = snapshot.candidates().to_vec();
            let frozen = leased.len();
            let mut id = leased.iter().map(|c| c.id().0).max().unwrap_or(0);
            for text in output {
                if leased.len() == CANDIDATE_CAP {
                    break;
                }
                let end = consume_end(&text);
                if !leased
                    .iter()
                    .any(|c| c.text() == text && c.consume_range().end == end)
                {
                    id = id.checked_add(1).ok_or(Error::CounterExhausted)?;
                    let is_external = external(&text);
                    leased.push(
                        tx::Candidate::new(tx::CandidateId(id), text, 0..end)
                            .with_external_context(is_external),
                    );
                }
            }
            if leased.len() == snapshot.candidates().len() || !self.daily.preferences.is_empty() {
                return Ok(());
            }
            supplemental = Some((p.reservation, frozen, leased));
        } else {
            let converted: Vec<tx::Candidate> = output
                .into_iter()
                .enumerate()
                .map(|(i, text)| {
                    let is_external = external(&text);
                    let end = consume_end(&text);
                    tx::Candidate::new(tx::CandidateId(i as u64 + 1), text, 0..end)
                        .with_external_context(is_external)
                })
                .collect();
            if no_words || (prefer_raw && !snippet && !prefer_single) {
                self.transaction
                    .publish_raw_preferred(p.reservation, converted)?
            } else {
                self.transaction.publish(p.reservation, converted)?
            }
            self.lexicon_exposed |= !display_hits.is_empty();
            // Apply explicit blocks/pins before ranking, never bypass them in treatment.
            if !self.daily.preferences.is_empty() && shortcut_text.is_none() {
                self.daily_reorder()?;
            }
        }
        if self.rank32_models.active().is_none() {
            if self.rank32_enabled {
                events.push(Event::Rank32Telemetry {
                    feature_version: rerank::rank32::SCHEMA_ID,
                    model_gen: Id(self.rank32_models.generation),
                    elapsed_us: 0,
                    fallback: true,
                    shadow: self.rank32_shadow,
                });
            }
            if let Some((reservation, _, leased)) = supplemental {
                self.transaction.extend_exposure(reservation, leased)?;
            }
            self.emit_lexicon_matches(display_hits, events);
            return Ok(());
        }
        if self.rank32_enabled || self.rank32_shadow {
            let snapshot = self.transaction.snapshot().ok_or(Error::StaleScope)?;
            let raw_preferred = snapshot.preferred().id().0 == 0;
            let (reservation, frozen, mut converted) = match supplemental.take() {
                Some((reservation, frozen, leased)) => (Some(reservation), frozen, leased),
                None => (None, 0, snapshot.candidates().to_vec()),
            };
            let start = std::time::Instant::now();
            // Assign commit identities BEFORE ranking; only permute the first 20 objects.
            // The raw escape stays outside the movable prefix; unknown coverage is not guessed.
            // On a second publication only the unexposed suffix is eligible for scoring.
            let n = converted.len().min(frozen + 20);
            let mut metadata: Vec<_> = converted[frozen..n]
                .iter()
                .map(|c| {
                    let mut candidate = rerank::RerankCandidate::new(
                        c.id().0,
                        c.text().to_owned(),
                        rerank::Origin::Local,
                    );
                    // Script conversion preserves the original row identity, not text guesses.
                    let original = self
                        .pro
                        .originals
                        .get(c.text())
                        .map_or(c.text(), String::as_str);
                    // A same-text prefix fallback cannot inherit a later full-span
                    // native row's evidence when its frozen identity consumes less.
                    if c.consume_range().end == p.input.chars().count() {
                        candidate.native = native_rows.get(original).copied();
                    }
                    (candidate.facts.whole_phrase, candidate.facts.english_word) =
                        self.lexicon.rank_hits(original);
                    if let Some((origin, cost)) = lane(original) {
                        candidate.origin = origin;
                        candidate.facts.edit_cost = Some(f32::from(cost) / 1000.);
                    }
                    candidate
                })
                .collect();
            metadata.push(rerank::RerankCandidate::new(
                0,
                p.input.clone(),
                rerank::Origin::Raw,
            ));
            let signals = rerank::Signals::restricted(policy);
            let result = rerank::rerank32_with_mode(
                &rerank::RerankRequest {
                    input: &p.input,
                    candidates: &metadata,
                    signals: &signals,
                },
                self.rank32_models.active(),
                &self.rank32_stats,
                self.rank32_schema_id,
                self.rank32_mode,
                self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
            );
            // Preserve layer priority from the deterministic score when lexicon rows are
            // present; Rank32 has no contextual-lexicon features and cannot rescore them.
            let fallback = snippet
                || intent.is_some()
                || !display_hits.is_empty()
                || !self.daily.preferences.is_empty()
                || self.rank32_models.active().is_none()
                || result.is_err();
            let mut applied = false;
            if self.rank32_enabled && !self.rank32_shadow && !fallback {
                if let Ok(result) = result {
                    applied = true;
                    let original = converted[frozen..n].to_vec();
                    for (slot, ranked) in converted[frozen..n]
                        .iter_mut()
                        .zip(result.ranked.iter().filter(|r| r.id != 0))
                    {
                        *slot = original
                            .iter()
                            .find(|c| c.id().0 == ranked.id)
                            .expect("validated rank identity")
                            .clone();
                    }
                }
            }
            if let Some(reservation) = reservation {
                self.transaction.extend_exposure(reservation, converted)?;
            } else if applied {
                let ticket = self
                    .transaction
                    .reserve_candidates(tx::CandidateSource::Local)?;
                if raw_preferred {
                    self.transaction.publish_raw_preferred(ticket, converted)?;
                } else {
                    self.transaction.publish(ticket, converted)?;
                }
            }
            events.push(Event::Rank32Telemetry {
                feature_version: rerank::rank32::SCHEMA_ID,
                model_gen: Id(self.rank32_models.generation),
                elapsed_us: start.elapsed().as_micros().min(u64::MAX as u128) as u64,
                fallback,
                shadow: self.rank32_shadow || !self.rank32_enabled,
            });
        } else if let Some((reservation, _, leased)) = supplemental {
            self.transaction.extend_exposure(reservation, leased)?;
        }
        self.emit_lexicon_matches(display_hits, events);
        Ok(())
    }
}

#[cfg(test)]
mod merge_budget_tests {
    use super::*;

    #[test]
    fn exact_rows_cannot_crowd_out_short_han_reserves() {
        let exact: Vec<String> = (0..40)
            .map(|i| char::from_u32(0x4e00 + i).unwrap().to_string())
            .collect();
        let mut texts: Vec<_> = exact.iter().cloned().map(|s| (s, 0)).collect();
        texts.extend((0..20).map(|i| (format!("甲{}", char::from_u32(0x5000 + i).unwrap()), 0)));
        texts.extend((0..20).map(|i| (format!("乙{}丙", char::from_u32(0x5100 + i).unwrap()), 0)));

        trim_merge_pool(&mut texts, &exact);

        assert_eq!(texts.len(), MERGE_POOL_CAP);
        assert_eq!(
            texts.iter().filter(|(s, _)| exact.contains(s)).count(),
            POOL_EXACT_RESERVE
        );
        assert_eq!(
            texts
                .iter()
                .filter(|(s, _)| is_pure_han_text(s) && s.chars().count() == 2)
                .count(),
            POOL_TWO_RESERVE
        );
        assert_eq!(
            texts
                .iter()
                .filter(|(s, _)| is_pure_han_text(s) && s.chars().count() == 3)
                .count(),
            POOL_THREE_RESERVE
        );
    }

    #[test]
    fn saturated_merge_pool_reserves_raw_and_preserves_reranker_order() {
        let exact: Vec<_> = (0..40)
            .map(|i| char::from_u32(0x4e00 + i).unwrap().to_string())
            .collect();
        let mut texts: Vec<_> = exact.iter().cloned().map(|s| (s, 0)).collect();
        texts.extend((0..20).map(|i| (format!("甲{}", char::from_u32(0x5000 + i).unwrap()), 0)));
        texts.extend((0..20).map(|i| (format!("乙{}丙", char::from_u32(0x5100 + i).unwrap()), 0)));

        trim_merge_pool(&mut texts, &exact);

        assert_eq!(texts.len(), MERGE_POOL_CAP);
        let expected: Vec<_> = exact
            .iter()
            .take(POOL_EXACT_RESERVE)
            .cloned()
            .chain(
                (0..POOL_TWO_RESERVE)
                    .map(|i| format!("甲{}", char::from_u32(0x5000 + i as u32).unwrap())),
            )
            .chain(
                (0..POOL_THREE_RESERVE)
                    .map(|i| format!("乙{}丙", char::from_u32(0x5100 + i as u32).unwrap())),
            )
            .collect();
        assert_eq!(
            texts.iter().map(|(s, _)| s).collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );

        assert_eq!(
            texts
                .iter()
                .filter(|(s, _)| is_pure_han_text(s) && s.chars().count() == 2)
                .count(),
            POOL_TWO_RESERVE
        );
        assert_eq!(
            texts
                .iter()
                .filter(|(s, _)| is_pure_han_text(s) && s.chars().count() == 3)
                .count(),
            POOL_THREE_RESERVE
        );

        let mut candidates = vec![rerank::RerankCandidate::raw("nihao")];
        candidates.extend(texts.into_iter().enumerate().map(|(i, (text, _))| {
            rerank::RerankCandidate::new((i + 1) as u64, text, rerank::Origin::Local)
                .with_flags(false, false, true)
        }));
        assert_eq!(candidates.len(), 32);
        let signals = rerank::Signals::restricted(tx::PrivacyPolicy {
            field: tx::FieldKind::Normal,
            allow_personalization: false,
        });
        let ranked = rerank::WeightedReranker::new(rerank::Weights::default())
            .unwrap()
            .rerank_with_scores(
                &rerank::RerankRequest {
                    input: "nihao",
                    candidates: &candidates,
                    signals: &signals,
                },
                None,
            )
            .unwrap();

        assert_eq!(ranked.ranked.len(), 32);
        assert!(ranked.raw_preserved);
        assert_eq!(ranked.ranked.last().unwrap().id, 0);
        assert_eq!(
            ranked
                .ranked
                .iter()
                .map(|candidate| candidate.id)
                .collect::<Vec<_>>(),
            (1..=MERGE_POOL_CAP as u64)
                .chain(std::iter::once(0))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn final_output_preserves_semantic_order() {
        let rows = ["常用", "AI", "低置信长串候选"].map(String::from).to_vec();
        assert_eq!(trim_final_output(rows.clone()), rows);
    }

    #[test]
    fn exact_native_survives_full_lexicon_and_composition() {
        let mut texts: Vec<_> = (0..8).map(|i| (format!("hit{i}"), 0)).collect();
        let composed: Vec<_> = (0..20).map(|i| format!("composed{i}")).collect();
        reserve_exact_and_composed(&mut texts, &["原生正确候选".into()], &composed, "input");
        assert_eq!(texts.len(), 29);
        assert_eq!(texts[8].0, "原生正确候选");
    }

    #[test]
    fn final_page_caps_whole_sentences_before_common_words() {
        let long: Vec<String> = [
            "长句子候选甲",
            "长句子候选乙",
            "长句子候选丙",
            "长句子候选丁",
            "长句子候选戊",
        ]
        .into_iter()
        .map(String::from)
        .chain(
            ["三字词甲", "三字词乙", "三字词丙", "三字词丁"]
                .into_iter()
                .map(String::from),
        )
        .chain(["常用".to_string(), "词表".to_string()])
        .collect();
        let out = trim_final_output(long);
        let sentences = out
            .iter()
            .filter(|s| is_pure_han_text(s) && s.chars().count() >= 5)
            .count();
        assert!(sentences <= LONG_QUOTA, "{out:?}");
        assert!(out.iter().take(8).any(|s| s == "常用"), "{out:?}");
    }

    #[test]
    fn fuzzy_edit_penalty_is_material_and_keeps_rows_above_raw() {
        assert!(edit_cost_penalty(800) <= -12);
        assert!(edit_cost_penalty(800) > -30);
    }
}
