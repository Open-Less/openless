//! Ticketed Chinese queries and finite local expansions. No host edits outside commit().
use super::*;
use crate::ime_pro::{self as features, Clock, Config, Query};
#[derive(Default)]
pub(super) struct ProState {
    config: Config,
    pub pending: Option<Pending>,
}
pub(super) struct Pending {
    id: Id,
    scope: tx::Scope,
    input: String,
    queries: Vec<Query>,
    reservation: tx::CandidateRequest,
}
fn error(e: features::Error) -> Error {
    match e {
        features::Error::Privacy => Error::PrivacyDenied,
        features::Error::Limit => Error::Limit,
        _ => Error::InvalidInput,
    }
}
impl Controller {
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
        let queries = features::plan(policy, &self.pro.config, &input, english).map_err(error)?;
        let id = self.handle_id()?;
        let reservation = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        events.push(Event::ProPlanned {
            ticket: id,
            queries: queries.iter().map(|q| q.text.clone()).collect(),
        });
        self.pro.pending = Some(Pending {
            id,
            scope: self.transaction.scope(),
            input,
            queries,
            reservation,
        });
        Ok(())
    }
    pub(super) fn publish_pro(
        &mut self,
        ticket: Id,
        results: Vec<Vec<String>>,
        clock: Clock,
        host: &mut impl HostExecutor,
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
        let mut texts: Vec<(String, u16)> = vec![];
        for (query, rows) in p.queries.iter().zip(results) {
            for text in rows {
                if text == p.input || texts.iter().any(|(s, _)| s == &text) {
                    continue;
                }
                if texts.len() < 28 {
                    texts.push((text, query.cost));
                }
            }
        }
        let mut metadata = vec![rerank::RerankCandidate::new(
            0,
            p.input.clone(),
            rerank::Origin::Raw,
        )];
        for (i, (text, _)) in texts.iter().enumerate() {
            metadata.push(
                rerank::RerankCandidate::new((i + 1) as u64, text.clone(), rerank::Origin::Local)
                    .with_flags(false, false, true),
            );
        }
        let signals = rerank::Signals::new(
            policy,
            None,
            Some(&self.learning as &dyn rerank::FrequencyLookup),
            Some(&self.rejection as &dyn rerank::RejectionLookup),
        );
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
        let prefer_raw = result.ranked.first().is_some_and(|c| c.id == 0);
        let mut ranked: Vec<_> = result
            .ranked
            .into_iter()
            .filter(|c| c.id != 0)
            .filter_map(|c| {
                let cost = texts[c.id as usize - 1].1;
                let adjusted = c.score - i64::from(cost) / 100;
                if cost > 0 && adjusted <= raw_score {
                    return None;
                }
                Some((c.text, cost, adjusted))
            })
            .collect();
        ranked.sort_by(|a, b| (a.1 != 0).cmp(&(b.1 != 0)).then(b.2.cmp(&a.2)));
        let extra = features::extras(
            policy,
            &self.pro.config,
            &p.input,
            ranked.first().map(|r| r.0.as_str()),
            clock,
        )
        .map_err(error)?;
        let mut output: Vec<String> = extra
            .iter()
            .filter(|(_, snippet)| *snippet)
            .map(|(s, _)| s.clone())
            .collect();
        let snippet = !output.is_empty();
        output.extend(ranked.into_iter().map(|r| r.0));
        let no_words = output.is_empty();
        output.extend(
            extra
                .into_iter()
                .filter(|(_, snippet)| !*snippet)
                .map(|(s, _)| s),
        );
        let mut seen = std::collections::HashSet::new();
        output.retain(|s| s != &p.input && seen.insert(s.clone()));
        output.truncate(32);
        let converted = output
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                tx::Candidate::new(
                    tx::CandidateId(i as u64 + 1),
                    text,
                    0..p.input.chars().count(),
                )
            })
            .collect();
        if no_words || (prefer_raw && !snippet) {
            self.transaction
                .publish_raw_preferred(p.reservation, converted)?
        } else {
            self.transaction.publish(p.reservation, converted)?
        }
        if !self.daily.preferences.is_empty() {
            self.daily_reorder()?
        }
        Ok(())
    }
}
