//! Daily UX stays inside the existing controller/transaction arbiter.
use super::*;
use crate::ime_ux::{self as ux, CandidateAction, InputLanguage};
use sha2::{Digest, Sha256};
#[derive(Default)]
pub(super) struct DailyState {
    pub symbols: symbols::State,
    pub auto_space_letters: bool,
    pub auto_space_digits: bool,
    pub preferences: BTreeMap<[u8; 32], CandidateAction>,
    pub(super) offer: Option<(
        Id,
        tx::Scope,
        Id,
        std::time::Instant,
        Vec<ux::ParsedSuggestion>,
    )>,
}
fn key(input: &str, text: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"ime-daily-v1\0");
    h.update((input.len() as u64).to_le_bytes());
    h.update(input.as_bytes());
    h.update(text.as_bytes());
    h.finalize().into()
}
fn ux_clip_error(e: crate::ime_pro::Error) -> Error {
    match e {
        crate::ime_pro::Error::Privacy => Error::PrivacyDenied,
        crate::ime_pro::Error::Limit => Error::Limit,
        _ => Error::InvalidInput,
    }
}
fn ux_error(e: ux::Error) -> Error {
    match e {
        ux::Error::PrivacyDenied => Error::PrivacyDenied,
        ux::Error::Limit => Error::Limit,
        _ => Error::InvalidInput,
    }
}
fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9fff | 0x20000..=0x3134f)
}
fn needs_space(a: char, b: char, letters: bool, digits: bool) -> bool {
    (cjk(a) && ((letters && b.is_ascii_alphabetic()) || (digits && b.is_ascii_digit())))
        || (cjk(b) && ((letters && a.is_ascii_alphabetic()) || (digits && a.is_ascii_digit())))
}
impl Controller {
    pub(super) fn daily_spacing_press(
        &mut self,
        revision: Id,
        candidate: Option<Id>,
    ) -> Result<tx::PressLock, Error> {
        if !self.daily.auto_space_letters && !self.daily.auto_space_digits {
            return self.press(revision, candidate);
        }
        let snapshot = self.transaction.snapshot().ok_or(Error::StaleScope)?;
        if snapshot.candidate_revision() != revision.0 {
            return Err(Error::StaleScope);
        }
        let chosen_id = candidate
            .map(|id| id.0)
            .unwrap_or(snapshot.preferred().id().0);
        let chosen = if chosen_id == 0 {
            snapshot.raw()
        } else {
            snapshot
                .candidates()
                .iter()
                .find(|c| c.id().0 == chosen_id)
                .ok_or(Error::StaleHandle)?
        };
        let source = chosen.text().to_owned();
        let end = chosen.consume_range().end;
        let external = chosen.is_external_context();
        let (before, after) = self.transaction.context().unwrap_or_default();
        // Never rewrite URL/mail tokens. This preference only adds at proven CJK/ASCII edges.
        if source.contains(['@', '/', ':']) {
            return self.press(revision, candidate);
        }
        let mut text = String::new();
        let mut previous = before.chars().last();
        for c in source.chars() {
            if previous.is_some_and(|p| {
                needs_space(
                    p,
                    c,
                    self.daily.auto_space_letters,
                    self.daily.auto_space_digits,
                )
            }) {
                text.push(' ');
            }
            text.push(c);
            previous = Some(c);
        }
        if previous.zip(after.chars().next()).is_some_and(|(a, b)| {
            needs_space(
                a,
                b,
                self.daily.auto_space_letters,
                self.daily.auto_space_digits,
            )
        }) {
            text.push(' ');
        }
        if text == source {
            return self.press(revision, candidate);
        }
        let ticket = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        self.transaction.publish(
            ticket,
            vec![
                tx::Candidate::new(tx::CandidateId(1), text, 0..end)
                    .with_external_context(external),
            ],
        )?;
        let updated = Id(self
            .transaction
            .snapshot()
            .ok_or(Error::StaleScope)?
            .candidate_revision());
        self.press(updated, Some(Id(1)))
    }
    pub(super) fn clipboard_gate(&mut self, host: &mut impl HostExecutor) -> Result<(), Error> {
        let result = self
            .advanced(self.transaction.scope().into())
            .and_then(|_| self.undo_host_state(self.inspect(host)?));
        if matches!(
            result,
            Err(Error::PrivacyDenied | Error::StaleScope | Error::Executor)
        ) {
            self.pro.clipboard.clear();
        }
        result?;
        if !self.pro.config.clipboard {
            return Err(Error::PrivacyDenied);
        }
        Ok(())
    }
    pub(super) fn clipboard_list(
        &mut self,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.clipboard_gate(host)?;
        events.push(Event::ClipboardHistory {
            rows: self.pro.clipboard.list(),
        });
        Ok(())
    }
    pub(super) fn clipboard_add(
        &mut self,
        text: String,
        sensitive: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.clipboard_gate(host)?;
        self.pro
            .clipboard
            .add(text, sensitive)
            .map_err(ux_clip_error)?;
        self.clipboard_list(host, events)
    }
    pub(super) fn clipboard_paste(
        &mut self,
        id: Id,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.clipboard_gate(host)?;
        let (current, doc) = self.daily_document(host)?;
        let text = self.pro.clipboard.get(id.0).map_err(ux_clip_error)?;
        let caret = current.selection.start as usize + text.chars().count();
        self.daily_write(
            current,
            &doc,
            tx::WriteKind::Suggestion,
            text,
            caret,
            host,
            events,
        )
    }
    pub(super) fn daily_page(
        &self,
        revision: Id,
        page: u8,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.advanced(self.transaction.scope().into())?;
        let s = self.transaction.snapshot().ok_or(Error::StaleScope)?;
        if revision.0 != s.candidate_revision() {
            return Err(Error::StaleScope);
        }
        let pages = s.candidates().len().max(1).div_ceil(6) as u8;
        if page >= pages {
            return Err(Error::InvalidInput);
        }
        events.push(Event::CandidatePage {
            revision,
            page,
            pages,
            preferred: Id(s.preferred().id().0),
            candidates: s
                .candidates()
                .iter()
                .skip(page as usize * 6)
                .take(6)
                .map(|c| Candidate {
                    id: Id(c.id().0),
                    text: c.text().into(),
                    consume_end: c.consume_range().end as u32,
                })
                .collect(),
        });
        Ok(())
    }
    pub(super) fn daily_candidate(
        &mut self,
        revision: Id,
        candidate: Id,
        action: CandidateAction,
        host: &mut impl HostExecutor,
    ) -> Result<(), Error> {
        let policy = self.advanced(self.transaction.scope().into())?;
        if !policy.permits(tx::DataUse::Learning) || self.learning.is_erased() {
            return Err(Error::PrivacyDenied);
        }
        self.undo_host_state(self.inspect(host)?)?;
        let s = self.transaction.snapshot().ok_or(Error::StaleScope)?;
        if s.candidate_revision() != revision.0 || candidate.0 == 0 {
            return Err(Error::StaleScope);
        }
        let c = s
            .candidates()
            .iter()
            .find(|c| c.id().0 == candidate.0)
            .ok_or(Error::StaleScope)?;
        if c.is_external_context() {
            return Err(Error::PrivacyDenied);
        }
        if self.daily.preferences.len() >= 512 {
            return Err(Error::Limit);
        }
        if matches!(action, CandidateAction::Block | CandidateAction::Lower) {
            self.rejection
                .explicit_reject(&self.transaction, revision.0, candidate.0)?;
        }
        let k = key(s.raw().text(), c.text());
        if matches!(action, CandidateAction::Unpin) {
            self.daily.preferences.remove(&k);
        } else {
            self.daily.preferences.insert(k, action);
        }
        self.presses.clear();
        self.tickets.clear();
        self.rerank_tickets.clear();
        self.pending_rejection = None;
        self.daily_reorder()
    }
    pub(super) fn daily_reorder(&mut self) -> Result<(), Error> {
        if !self.transaction.policy().permits(tx::DataUse::Learning) {
            return Ok(());
        }
        let s = self.transaction.snapshot().ok_or(Error::StaleScope)?;
        let input = s.raw().text();
        let raw_preferred = s.preferred().id().0 == 0;
        let mut list = s.candidates().to_vec();
        list.retain(|c| {
            !matches!(
                self.daily.preferences.get(&key(input, c.text())),
                Some(CandidateAction::Block)
            )
        });
        list.sort_by_key(
            |c| match self.daily.preferences.get(&key(input, c.text())) {
                Some(CandidateAction::Pin) => 0,
                Some(CandidateAction::Lower) => 2,
                _ => 1,
            },
        );
        let ticket = self
            .transaction
            .reserve_candidates(tx::CandidateSource::Local)?;
        if raw_preferred {
            self.transaction.publish_raw_preferred(ticket, list)?
        } else {
            self.transaction.publish(ticket, list)?
        }
        Ok(())
    }
    pub(super) fn daily_offer(
        &mut self,
        text: &str,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.daily_document(host)?;
        let policy = self.advanced(self.transaction.scope().into())?;
        self.daily.offer = None;
        if !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        let suggestions = ux::parse_suggestions(policy, text).map_err(ux_error)?;
        self.next_handle = self.next_handle.checked_add(1).ok_or(Error::Limit)?;
        let offer = Id(self.next_handle);
        // Return a separate parsed copy; retained offer is private and never reconstructed from UI.
        let ui = ux::parse_suggestions(policy, text).map_err(ux_error)?;
        self.daily.offer = Some((
            offer,
            self.transaction.scope(),
            self.document_revision,
            std::time::Instant::now(),
            suggestions,
        ));
        events.push(Event::Suggestions {
            offer,
            suggestions: ui,
        });
        Ok(())
    }
    fn daily_document(&self, host: &mut impl HostExecutor) -> Result<(HostState, String), Error> {
        self.advanced(self.transaction.scope().into())?;
        if !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        let current = self.inspect(host)?;
        self.undo_host_state(current)?;
        let doc = host.daily_document(current)?;
        if !short_text(&doc, 4096) || current.selection.end as usize > doc.chars().count() {
            return Err(Error::Limit);
        }
        Ok((current, doc))
    }
    // Keep the verified document snapshot, write intent and host/event sinks explicit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn daily_write(
        &mut self,
        current: HostState,
        doc: &str,
        kind: tx::WriteKind,
        text: String,
        caret: usize,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let anchor = self.transaction.replace_anchor();
        let expected: String = doc
            .chars()
            .skip(anchor.start)
            .take(anchor.end - anchor.start)
            .collect();
        self.transaction
            .prepare_daily(kind, text, expected, caret)?;
        self.expire(host);
        self.daily.offer = None;
        let tx::Dispatch::Write(write) = self.transaction.host_write(
            self.transaction.scope(),
            self.transaction.replace_anchor(),
            tx::Target::Verified,
        )?
        else {
            return Err(Error::InvalidState);
        };
        let token = write.token;
        if let Some((channel, symbol)) = self.daily.symbols.intent.take() {
            if write.kind != tx::WriteKind::Cursor {
                self.daily.symbols.pending = Some((token, channel, symbol));
            }
        }
        self.active_write = Some((write.scope, write.candidate_id, write.kind));
        host.bind_scope(Some(write.scope.into()));
        events.push(Event::WriteDispatched {
            token: token.into(),
        });
        if let HostOutcome::Immediate(result) = host.write_once(current, write) {
            self.ack(token, result, host, events)?
        }
        Ok(())
    }
    pub(super) fn daily_consume(
        &mut self,
        offer: Id,
        index: u8,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.daily_document(host)?;
        // Take BEFORE attempting an edit: NotApplied/Unknown can never replay a one-time value.
        let (id, scope, revision, created, mut values) =
            self.daily.offer.take().ok_or(Error::StaleScope)?;
        if created.elapsed() > std::time::Duration::from_secs(120)
            || id != offer
            || scope != self.transaction.scope()
            || revision != current.document_revision
            || index as usize >= values.len()
        {
            return Err(Error::StaleScope);
        }
        let value = values.remove(index as usize);
        let caret = current.selection.start as usize + value.text.chars().count();
        self.daily_write(
            current,
            &doc,
            tx::WriteKind::Suggestion,
            value.text,
            caret,
            host,
            events,
        )
    }
    pub(super) fn daily_cursor(
        &mut self,
        delta: i8,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.daily_document(host)?;
        let caret = ux::cursor_target(
            &doc,
            current.selection.start as usize,
            current.selection.end as usize,
            delta,
        )
        .map_err(ux_error)?;
        self.daily_write(
            current,
            &doc,
            tx::WriteKind::Cursor,
            String::new(),
            caret,
            host,
            events,
        )
    }
    pub(super) fn daily_double_space(
        &mut self,
        language: InputLanguage,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.daily_document(host)?;
        let caret = current.selection.start as usize;
        if current.selection.start != current.selection.end || caret < 1 {
            return Err(Error::InvalidInput);
        }
        let before: String = doc.chars().take(caret).collect();
        let has_space = before.ends_with(' ');
        let stem = before.strip_suffix(' ').unwrap_or(&before);
        let token = stem.split_whitespace().last().ok_or(Error::InvalidInput)?;
        if !stem.chars().last().is_some_and(char::is_alphabetic)
            || token.contains(['.', ':', '/', '@', '\\'])
        {
            return Err(Error::InvalidInput);
        }
        let text = if matches!(language, InputLanguage::Chinese) {
            "。"
        } else {
            ". "
        };
        let start = caret - usize::from(has_space);
        self.transaction.refresh(start..caret, "", "", "")?;
        self.daily_write(
            current,
            &doc,
            tx::WriteKind::Punctuation,
            text.into(),
            start + text.chars().count(),
            host,
            events,
        )
    }
    pub(super) fn daily_symbol_literal(
        &mut self,
        text: String,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.daily_document(host)?;
        let caret = current.selection.start as usize + text.chars().count();
        self.daily_write(
            current,
            &doc,
            tx::WriteKind::Suggestion,
            text,
            caret,
            host,
            events,
        )
    }
    pub(super) fn daily_punctuation(
        &mut self,
        symbol: &str,
        language: InputLanguage,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let (current, doc) = self.daily_document(host)?;
        let before: String = doc.chars().take(current.selection.start as usize).collect();
        let before: String = before
            .chars()
            .rev()
            .take(128)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let after: String = doc
            .chars()
            .skip(current.selection.end as usize)
            .take(128)
            .collect();
        let plan = if self.scene_policy.is_some_and(|p| !p.smart_punctuation) {
            if symbol.chars().count() != 1 {
                return Err(Error::InvalidInput);
            }
            ux::PunctuationPlan {
                text: symbol.to_owned(),
                caret_back: 0,
                skip: 0,
            }
        } else {
            ux::punctuation(
                self.transaction.policy(),
                &before,
                if current.selection.start == current.selection.end {
                    &after
                } else {
                    ""
                },
                symbol,
                language,
                true,
            )
            .map_err(ux_error)?
        };
        let skip = plan.skip;
        let caret =
            current.selection.start as usize + plan.text.chars().count() - plan.caret_back + skip;
        self.daily_write(
            current,
            &doc,
            if skip > 0 {
                tx::WriteKind::Cursor
            } else {
                tx::WriteKind::Punctuation
            },
            plan.text,
            caret,
            host,
            events,
        )
    }
}
