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
}

impl NativeImeEngine {
    pub fn new(mode: Mode, base: Vec<Pack>) -> Result<Self, Reject> {
        if base
            .iter()
            .any(|p| matches!(p.kind, Kind::Domain | Kind::Hot))
        {
            return Err(Reject::Resource);
        }
        Ok(Self {
            dictionary: lexicon::Dictionary::new(base),
            cache: Default::default(),
            fallback: Default::default(),
            mode,
            layers: Default::default(),
        })
    }

    pub fn set_models(&mut self, models: Models) {
        self.dictionary.set_models(models);
    }

    /// Reserved slot `hot` is replaced atomically, all other slots are domain tries.
    pub fn mount(&mut self, slot: &str, pack: Option<Pack>) -> Result<(), Reject> {
        self.dictionary.mount(slot, pack)
    }

    /// Separate exact-syllable tail: never competes for beam space or L2 scores.
    pub fn set_cjk(&mut self, readings: &Readings) -> Result<(), Reject> {
        let mut index = BTreeMap::<String, Vec<_>>::new();
        for c in '\u{4e00}'..='\u{9fff}' {
            let (codes, weight) = readings.get(c).ok_or(Reject::Resource)?;
            for code in codes.split(',') {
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

    pub fn query(
        &mut self,
        tx: &mut ImeTransaction,
        touches: &[(usize, Point)],
        personal: &dyn Fn(&str, &str) -> i32,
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
            previous: tx.context().map_or("", |c| c.0),
            personal,
        };
        let mut reply = decode(&req, &self.dictionary, &mut self.cache)?;
        if raw.len() <= 8 && !self.fallback.is_empty() {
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
