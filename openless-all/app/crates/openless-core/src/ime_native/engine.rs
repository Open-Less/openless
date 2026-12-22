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
impl Reply {
    pub fn choices(&self) -> &[Choice] {
        &self.choices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_only_generation_uses_dictionary_generation_and_preserves_editor_scope() {
        let pack = super::super::tests::fixture(Kind::Pinyin, &[("ni", "你", 100)]);
        let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![pack]).unwrap();
        engine.set_models(Models::default());
        let tx = ImeTransaction::new(SessionId(17));
        let mut scope = tx.scope();
        scope.editor_generation = engine.dictionary.generation() + 100;
        scope.context_revision = 42;
        let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: true };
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
