//! Phase fifteen stays inside the transaction arbiter; previews are never editor writes.
use super::*;
use crate::ime_fifteen::{self as f, HandwritingEngine};
use std::time::{Duration, Instant};
#[derive(Default)]
pub(super) struct FifteenState {
    pub translation: Option<Translation>,
    pub ink_pending: Option<PendingInk>,
    hw_raw: String,
}
pub(super) struct Translation {
    id: Id,
    scope: tx::Scope,
    request: f::TranslationRequest,
    created: Instant,
    claimed: bool,
    preview: Option<String>,
}
pub(super) struct PendingInk {
    id: Id,
    scope: tx::Scope,
    created: Instant,
}
impl Controller {
    fn fifteen_gate(&self, host: &mut impl HostExecutor) -> Result<(), Error> {
        self.advanced(self.transaction.scope().into())?;
        self.undo_host_state(self.inspect(host)?)
    }
    pub(super) fn plan_translation(
        &mut self,
        scope: Scope,
        source: f::Language,
        target: f::Language,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.advanced(scope)?;
        self.fifteen_gate(host)?;
        if !self.pro.config.translation {
            return Err(Error::PrivacyDenied);
        }
        let request = f::TranslationRequest {
            text: self.composition.clone(),
            source,
            target,
            cloud: self.pro.config.translation_cloud,
        };
        if !request.valid() {
            return Err(Error::InvalidInput);
        }
        let id = self.handle_id()?;
        self.fifteen.translation = Some(Translation {
            id,
            scope: self.transaction.scope(),
            request,
            created: Instant::now(),
            claimed: false,
            preview: None,
        });
        events.push(Event::TranslationQueued {
            ticket: id,
            delay_ms: 350,
        });
        Ok(())
    }
    fn translation(&self, id: Id) -> Result<&Translation, Error> {
        let p = self
            .fifteen
            .translation
            .as_ref()
            .filter(|p| p.id == id)
            .ok_or(Error::StaleHandle)?;
        if p.scope != self.transaction.scope()
            || p.request.text != self.composition
            || p.created.elapsed() > Duration::from_secs(30)
        {
            return Err(Error::StaleScope);
        }
        Ok(p)
    }
    pub(super) fn claim_translation(
        &mut self,
        id: Id,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.fifteen_gate(host)?;
        let p = self.translation(id)?;
        if p.claimed {
            return Err(Error::StaleHandle);
        }
        if p.created.elapsed() < Duration::from_millis(350) {
            return Err(Error::Busy);
        }
        let request = p.request.clone();
        self.fifteen.translation.as_mut().unwrap().claimed = true;
        events.push(Event::TranslationWork {
            ticket: id,
            request,
        });
        Ok(())
    }
    pub(super) fn publish_translation(
        &mut self,
        id: Id,
        text: Option<String>,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.fifteen_gate(host)?;
        let p = self.translation(id)?;
        if !p.claimed || p.preview.is_some() {
            return Err(Error::StaleHandle);
        }
        if text.as_ref().is_some_and(|s| {
            s.trim().is_empty()
                || !short_text(s, 2048)
                || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
        }) {
            return Err(Error::Limit);
        }
        self.fifteen.translation.as_mut().unwrap().preview = text.clone();
        if text.is_none() {
            self.fifteen.translation = None;
        }
        events.push(Event::TranslationPreview { ticket: id, text });
        Ok(())
    }
    pub(super) fn commit_translation(
        &mut self,
        id: Id,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.fifteen_gate(host)?;
        let p = self.translation(id)?;
        let text = p.preview.clone().ok_or(Error::InvalidState)?;
        let end = self.composition.chars().count();
        let request = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        self.transaction.publish(
            request,
            vec![tx::Candidate::new(tx::CandidateId(1), text, 0..end)],
        )?;
        let s = self.transaction.snapshot().ok_or(Error::InvalidState)?;
        let lock = self
            .transaction
            .press(s.candidate_revision(), tx::CandidateId(1))?;
        self.commit(lock, None, host, events)
    }
    pub(super) fn recognize_handwriting(
        &mut self,
        scope: Scope,
        ink: f::Ink,
        external: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.advanced(scope)?;
        self.fifteen_gate(host)?;
        if !self.pro.config.handwriting {
            return Err(Error::PrivacyDenied);
        }
        if !self.composition.is_empty() && self.composition != self.fifteen.hw_raw {
            return Err(Error::Busy);
        }
        let request = f::normalize(&ink).ok_or(Error::InvalidInput)?;
        // A new trace revokes every prior recognition/translation. No unbounded model jobs.
        self.expire(host);
        let anchor = self.transaction.replace_anchor();
        let (before, after) = self
            .transaction
            .context()
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .unwrap_or_default();
        self.transaction
            .refresh(anchor.start..anchor.end, "", &before, &after)?;
        self.composition.clear();
        self.fifteen.hw_raw.clear();
        let id = self.handle_id()?;
        self.fifteen.ink_pending = Some(PendingInk {
            id,
            scope: self.transaction.scope(),
            created: Instant::now(),
        });
        if external {
            events.push(Event::HandwritingPlanned {
                ticket: id,
                request,
            });
            Ok(())
        } else {
            let candidates = f::GeometryEngine.recognize(&request);
            self.publish_handwriting(id, candidates, host)
        }
    }
    pub(super) fn publish_handwriting(
        &mut self,
        id: Id,
        candidates: Vec<f::InkCandidate>,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        self.fifteen_gate(host)?;
        let p = self
            .fifteen
            .ink_pending
            .as_ref()
            .filter(|p| p.id == id)
            .ok_or(Error::StaleHandle)?;
        if p.scope != self.transaction.scope() || p.created.elapsed() > Duration::from_secs(5) {
            return Err(Error::StaleScope);
        }
        if candidates.len() > 8
            || candidates.iter().any(|c| {
                c.text.is_empty()
                    || !short_text(&c.text, 8)
                    || c.text.chars().any(char::is_control)
                    || !c.confidence.is_finite()
                    || !(0.0..=1.0).contains(&c.confidence)
            })
        {
            return Err(Error::Limit);
        }
        self.fifteen.ink_pending = None;
        let mut candidates = candidates;
        candidates.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        let mut seen = std::collections::HashSet::new();
        candidates.retain(|c| seen.insert(c.text.clone()));
        let raw = candidates
            .first()
            .map(|c| c.text.clone())
            .unwrap_or_default();
        let anchor = self.transaction.replace_anchor();
        let (before, after) = self
            .transaction
            .context()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .unwrap_or_default();
        self.transaction
            .refresh(anchor.start..anchor.end, &raw, &before, &after)?;
        self.composition = raw.clone();
        self.fifteen.hw_raw = raw.clone();
        self.pro.originals.clear();
        if !raw.is_empty() {
            let request = self
                .transaction
                .reserve_candidates(tx::CandidateSource::Local)?;
            let mut out = vec![];
            let mut converted_seen = std::collections::HashSet::new();
            for (i, c) in candidates.into_iter().enumerate() {
                let text = crate::ime_fourteen::script(&c.text, self.pro.config.traditional);
                if !converted_seen.insert(text.clone()) {
                    continue;
                }
                self.pro.originals.entry(text.clone()).or_insert(c.text);
                out.push(tx::Candidate::new(
                    tx::CandidateId(i as u64 + 1),
                    text,
                    0..raw.chars().count(),
                ));
            }
            self.transaction.publish(request, out)?;
        }
        Ok(())
    }
    pub(super) fn clear_handwriting(&mut self, host: &mut impl HostExecutor) -> Result<(), Error> {
        self.fifteen_gate(host)?;
        if !self.composition.is_empty() && self.composition != self.fifteen.hw_raw {
            return Err(Error::Busy);
        }
        self.expire(host);
        let a = self.transaction.replace_anchor();
        let (before, after) = self
            .transaction
            .context()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .unwrap_or_default();
        self.transaction
            .refresh(a.start..a.end, "", &before, &after)?;
        self.composition.clear();
        self.fifteen.hw_raw.clear();
        Ok(())
    }
}
