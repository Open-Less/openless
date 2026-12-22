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
        decode(&req, &self.dictionary, &mut self.cache)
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
        let exact = syllables.contains(&raw);
        let mut singles = Vec::new();
        let chars = self.dictionary.models().chars.as_ref();
        for &code in syllables.iter().filter(|s| {
            if exact {
                **s == raw
            } else {
                s.starts_with(raw)
            }
        }) {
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
        Self::reserve_readings(
            reply,
            singles.into_iter().map(|(w, text)| (w - 2000, text)),
            !exact,
            8,
        )
    }

    fn reserve_readings<'a>(
        reply: &mut Reply,
        hits: impl Iterator<Item = (i64, &'a str)>,
        completion: bool,
        limit: usize,
    ) -> HashSet<u64> {
        let raw = &reply.raw;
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
        rows.truncate(lattice::MAX_CHOICES);
        reply.choices = rows;
        preferred
    }

    // Reserve whole dictionary matches before the generic ranker compares
    // their scores to cheaper partial paths. Never override a full spelling.
    fn abbreviated_words(&self, reply: &mut Reply) -> HashSet<u64> {
        let raw = reply.raw.as_str();
        if self.mode != Mode::Keys(Scheme::Full)
            || !(2..=16).contains(&raw.len())
            // Two bare initials have no spelling evidence to disambiguate
            // their bucket: let the existing character LM decide that case.
            || (raw.len() == 2 && self.dictionary.models().chars.is_some())
            || !raw.bytes().all(|b| b.is_ascii_lowercase())
            || reading_budget(raw) == Some(1)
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
                    return HashSet::new();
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
        if self.dictionary.models().chars.is_some()
            && hits.first().is_some_and(|h| h.0 == 2)
            && reply
                .choices
                .iter()
                .take(5)
                .any(|c| c.bytes.end == raw.len() && hits.iter().any(|h| h.0 == 2 && h.2 == c.text))
        {
            return HashSet::new();
        }
        Self::reserve_readings(
            reply,
            hits.into_iter()
                .map(|(_, std::cmp::Reverse(score), text)| (score, text)),
            false,
            10,
        )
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
        use openless_ime_engine::{
            protocol::{Candidate, CandidateId, CandidateSource, InputRange},
            ranking::{rank_candidates, RankingContext},
        };
        let (ticket, mut reply) = self.query(tx, touches, personal)?;
        let preferred =
            if touches.is_empty() && field == openless_ime_engine::protocol::FieldKind::Normal {
                let singles = self.short_readings(&mut reply);
                if singles.is_empty() {
                    self.abbreviated_words(&mut reply)
                } else {
                    singles
                }
            } else {
                HashSet::new()
            };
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
                reply.choices.sort_by_key(|c| !preferred.contains(&c.id.0));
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
            .all(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
    {
        return false;
    }
    if phonetic::legally_segmented(raw.as_bytes()) {
        // Limit the allowance to one ordinary missing token per two Han
        // characters. Weak concatenations still lose to strong prefixes.
        let len = full.text.chars().count() as i64;
        return gap <= 1_400 * ((len + 1) / 2).min(3) && full.score >= -1_400 * len;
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
    fn initial_has_its_own_single_character_pool_and_preserves_transaction_ranges() {
        use super::super::tests::fixture;
        let phrases = fixture(
            Kind::Pinyin,
            &[
                ("le ba", "了吧", 999_999),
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
