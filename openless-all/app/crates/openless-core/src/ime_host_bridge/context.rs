use super::*;
use context_lexicon::{LearnedTerms, LexiconHit, VoiceBudget};

pub(super) fn lexicon_now() -> Result<u64, Error> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Error::InvalidState)
}

pub(super) fn lexicon_error(error: context_lexicon::Error) -> Error {
    match error {
        context_lexicon::Error::Limit => Error::Limit,
        context_lexicon::Error::InvalidTerm => Error::InvalidInput,
    }
}

impl rerank::RejectionLookup for Controller {
    fn rejection_count(&self, input: &str, correction: &str) -> u32 {
        self.rejection
            .count(input, correction)
            .saturating_add(u32::from(
                self.context_lexicon.rejects_candidate(correction),
            ))
    }
}

impl Controller {
    pub(super) fn lexicon_age(&self) -> f64 {
        self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.
    }

    pub(super) fn expire_calendar_context(
        &mut self,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        if self.context_lexicon.has_calendar()
            && self
                .context_lexicon
                .expire_calendar(lexicon_now().unwrap_or(u64::MAX))
        {
            self.revoke_lexicon_exposure(host)?;
        }
        Ok(())
    }

    pub(super) fn revoke_lexicon_exposure(
        &mut self,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        if !std::mem::take(&mut self.lexicon_exposed) {
            return Ok(());
        }
        self.expire(host);
        self.pro.originals.clear();
        self.delete_journal = None;
        self.clear_journal = None;
        if self.transaction.snapshot().is_none() {
            // This also invalidates undo/redo, which can hold a prior candidate snapshot.
            self.malformed(host);
            return Ok(());
        }
        let anchor = self.transaction.replace_anchor();
        let (before, after) = self
            .transaction
            .context()
            .map(|(before, after)| (before.to_owned(), after.to_owned()))
            .unwrap_or_default();
        self.transaction
            .refresh(anchor.start..anchor.end, &self.composition, &before, &after)?;
        Ok(())
    }

    pub(super) fn recall_lexicon(&self, input: &str, decoded: &[&str]) -> Vec<LexiconHit> {
        let policy = self.transaction.policy();
        if !policy.permits(tx::DataUse::LocalCandidates) || !self.transaction.verified_target() {
            return Vec::new();
        }
        let Some(reading) = context_lexicon::reading_key(input) else {
            return Vec::new();
        };
        let mut learned = LearnedTerms::default();
        if policy.permits(tx::DataUse::Learning)
            && !self.learning.is_paused(learning::Class::FrequentWord)
        {
            self.rank32_stats.lexicon_terms(
                policy,
                self.lexicon_age(),
                Some((&reading, self.rank32_schema_id)),
                &mut learned,
            );
        }
        let Ok(now) = lexicon_now() else {
            return Vec::new();
        };
        self.context_lexicon
            .recall_with_dictionary_matches(policy, input, &learned, now, decoded)
    }

    pub(super) fn voice_hotwords(
        &self,
        host: &mut impl HostExecutor,
        budget: VoiceBudget,
    ) -> Result<Vec<LexiconHit>, Error> {
        let policy = self.transaction.policy();
        if !policy.permits(tx::DataUse::LocalCandidates)
            || budget.max_words == 0
            || budget.max_bytes == 0
        {
            return Ok(Vec::new());
        }
        if self.transaction.snapshot().is_none() || !self.transaction.verified_target() {
            return Err(Error::StaleScope);
        }
        self.undo_host_state(self.inspect(host)?)?;
        let mut learned = LearnedTerms::default();
        if policy.permits(tx::DataUse::Learning)
            && !self.learning.is_paused(learning::Class::FrequentWord)
        {
            self.learning.voice_frequencies(policy, &mut learned);
            self.rank32_stats
                .lexicon_terms(policy, self.lexicon_age(), None, &mut learned);
        }
        Ok(self
            .context_lexicon
            .export_voice_hotwords(policy, &learned, lexicon_now()?, budget))
    }

    pub(super) fn emit_lexicon_matches(
        &mut self,
        mut hits: BTreeMap<String, LexiconHit>,
        events: &mut Vec<Event>,
    ) {
        if let Some(snapshot) = self.transaction.snapshot() {
            let matches: Vec<_> = snapshot
                .candidates()
                .iter()
                .filter_map(|c| hits.remove(c.text()))
                .collect();
            if !matches.is_empty() {
                self.lexicon_exposed = true;
                events.push(Event::LexiconMatches {
                    revision: Id(snapshot.candidate_revision()),
                    matches,
                });
            }
        }
    }
}
