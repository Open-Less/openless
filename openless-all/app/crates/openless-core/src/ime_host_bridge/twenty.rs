//! Generation authority never constitutes editor-write authority.
use super::*;
use crate::ime_twenty::{self as f, AiApply, AiOperation, AiRequest, ClipboardRecommendation};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
#[derive(Default)]
pub(super) struct TwentyState {
    pub ai: Option<Ai>,
    offered: std::collections::BTreeSet<[u8; 32]>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AiWorker {
    Provider,
    LocalSlm,
}
pub(super) struct Ai {
    id: Id,
    scope: tx::Scope,
    host: HostState,
    document: String,
    draft: String,
    request: AiRequest,
    created: Instant,
    pub(super) worker: Option<AiWorker>,
    preview: Option<String>,
    selection: bool,
}
impl Controller {
    fn ai_gate(&self, host: &mut impl HostExecutor) -> Result<(HostState, String), Error> {
        self.advanced(self.transaction.scope().into())?;
        if !self.pro.config.ai_panel {
            return Err(Error::PrivacyDenied);
        }
        let current = self.inspect(host)?;
        self.undo_host_state(current)?;
        let doc = host.daily_document(current)?;
        if !short_text(&doc, 4096) || current.selection.end as usize > doc.chars().count() {
            return Err(Error::Limit);
        }
        Ok((current, doc))
    }
    pub(super) fn plan_ai(
        &mut self,
        scope: Scope,
        operation: AiOperation,
        cursor_before: Option<&str>,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.advanced(scope)?;
        let (current, doc) = self.ai_gate(host)?;
        let selection = current.selection.start != current.selection.end;
        if selection && !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        let text = if selection {
            doc.chars()
                .skip(current.selection.start as usize)
                .take((current.selection.end - current.selection.start) as usize)
                .collect()
        } else if let Some(before) = cursor_before {
            if !short_text(before, tx::ImeTransaction::MAX_CONTEXT_CHARS) {
                return Err(Error::Limit);
            }
            before.to_owned()
        } else {
            self.composition.clone()
        };
        let request = AiRequest { operation, text };
        if !request.valid() {
            return Err(Error::InvalidInput);
        }
        let id = self.handle_id()?;
        events.push(Event::AiQueued {
            ticket: id,
            source: request.text.clone(),
            selection,
        });
        self.twenty.ai = Some(Ai {
            id,
            scope: self.transaction.scope(),
            host: current,
            document: doc,
            draft: self.composition.clone(),
            request,
            created: Instant::now(),
            worker: None,
            preview: None,
            selection,
        });
        Ok(())
    }
    fn ai_current(&self, id: Id, current: HostState, doc: &str) -> Result<&Ai, Error> {
        let p = self
            .twenty
            .ai
            .as_ref()
            .filter(|p| p.id == id)
            .ok_or(Error::StaleHandle)?;
        if p.scope != self.transaction.scope()
            || p.host != current
            || p.document != doc
            || p.draft != self.composition
            || p.created.elapsed() > Duration::from_secs(60)
        {
            return Err(Error::StaleScope);
        }
        Ok(p)
    }
    pub(super) fn claim_ai(
        &mut self,
        id: Id,
        worker: AiWorker,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.ai_gate(host)?;
        let p = self.ai_current(id, current, &doc)?;
        if p.worker.is_some() {
            return Err(Error::StaleHandle);
        }
        let request = p.request.clone();
        self.twenty.ai.as_mut().unwrap().worker = Some(worker);
        events.push(Event::AiWork {
            ticket: id,
            request,
        });
        Ok(())
    }
    pub(super) fn publish_ai(
        &mut self,
        id: Id,
        text: Option<String>,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.ai_gate(host)?;
        let p = self.ai_current(id, current, &doc)?;
        if p.worker.is_none() || p.preview.is_some() {
            return Err(Error::StaleHandle);
        }
        if text.as_ref().is_some_and(|s| !f::valid_text(s, 2048)) {
            self.twenty.ai = None;
            return Err(Error::Limit);
        }
        self.twenty.ai.as_mut().unwrap().preview = text.clone();
        if text.is_none() {
            self.twenty.ai = None;
        }
        events.push(Event::AiPreview { ticket: id, text });
        Ok(())
    }
    pub(super) fn apply_ai(
        &mut self,
        id: Id,
        action: AiApply,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.ai_gate(host)?;
        let p = self.ai_current(id, current, &doc)?;
        let result = p.preview.clone().ok_or(Error::InvalidState)?;
        let selection = p.selection;
        // Drafts have no host replacement target. Insert explicitly confirms/consumes the draft.
        if !selection && matches!(action, AiApply::Replace) {
            return Err(Error::InvalidInput);
        }
        let text = if selection && matches!(action, AiApply::Insert) {
            format!("{}{}", p.request.text, result)
        } else {
            result
        };
        if !f::valid_text(&text, 4096) {
            return Err(Error::Limit);
        }
        self.twenty.ai = None; // One write attempt; Unknown/NotApplied cannot replay a preview.
        if selection {
            let caret = current.selection.start as usize + text.chars().count();
            return self.daily_write(
                current,
                &doc,
                tx::WriteKind::Suggestion,
                text,
                caret,
                host,
                events,
            );
        }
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
    pub(super) fn recommend_clipboard(
        &mut self,
        persistent: Vec<ClipboardRecommendation>,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.advanced(self.transaction.scope().into())?;
        self.clipboard_gate(host)?;
        if !self.pro.config.clipboard_auto {
            return Err(Error::PrivacyDenied);
        }
        if !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        if persistent.len() > 20 {
            return Err(Error::Limit);
        }
        let mut rows: Vec<_> = self
            .pro
            .clipboard
            .recommendations()
            .into_iter()
            .map(|(r, age_ms)| ClipboardRecommendation {
                text: r.text,
                age_ms,
                pinned: r.pinned,
            })
            .collect();
        rows.extend(
            persistent
                .into_iter()
                .filter(|r| r.pinned || r.age_ms < 3_600_000),
        );
        rows.sort_by_key(|r| (!r.pinned, r.age_ms));
        let policy = self.transaction.policy();
        let mut suggestions = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for row in rows {
            if !f::valid_text(&row.text, 2048) {
                continue;
            }
            // Apply the actor history's same conservative eligibility to persisted legacy rows.
            let mut eligibility = crate::ime_fourteen::Clipboard::default();
            if eligibility.add(row.text.clone(), false).is_err() {
                continue;
            }
            let mut parsed = crate::ime_ux::parse_suggestions(policy, &row.text)
                .map_err(|_| Error::InvalidInput)?;
            if parsed.is_empty() {
                parsed.push(crate::ime_ux::ParsedSuggestion {
                    kind: crate::ime_ux::SuggestionKind::Clipboard,
                    label: format!("粘贴 · {}", row.text.chars().take(32).collect::<String>()),
                    text: row.text,
                });
            }
            for value in parsed {
                let hash: [u8; 32] = Sha256::digest(value.text.as_bytes()).into();
                if self.twenty.offered.contains(&hash) || !seen.insert(hash) {
                    continue;
                }
                if self.twenty.offered.len() >= 64 {
                    break;
                }
                self.twenty.offered.insert(hash);
                suggestions.push(value);
                if suggestions.len() == 4 {
                    break;
                }
            }
            if suggestions.len() == 4 {
                break;
            }
        }
        let id = self.handle_id()?;
        self.daily.offer = Some((
            id,
            self.transaction.scope(),
            self.document_revision,
            Instant::now(),
            suggestions.clone(),
        ));
        events.push(Event::Suggestions {
            offer: id,
            suggestions,
        });
        Ok(())
    }
}
