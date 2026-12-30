//! One bounded immediate undo journal; no replay, persistence or compensating rollback.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndoEvidence {
    pub document_revision: u64,
    pub selection_start: usize,
    pub selection_end: usize,
}
pub(super) struct UndoSnapshot {
    pub scope: Scope,
    token: WriteToken,
    original_anchor: ReplaceAnchor,
    pub written: String,
    replaced: String,
    snapshot: CandidateSnapshot,
    armed: Option<UndoEvidence>,
}
impl UndoSnapshot {
    pub(super) fn new(
        token: WriteToken,
        scope: Scope,
        anchor: ReplaceAnchor,
        written: String,
        snapshot: CandidateSnapshot,
    ) -> Self {
        Self {
            scope,
            token,
            original_anchor: anchor,
            written,
            replaced: String::new(),
            snapshot,
            armed: None,
        }
    }
    fn range(&self) -> Range<usize> {
        self.original_anchor.start..self.original_anchor.start + self.written.chars().count()
    }
}
impl ImeTransaction {
    pub(super) fn bounded_undo_snapshot(&self) -> Option<CandidateSnapshot> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return None;
        }
        let s = self.snapshot.as_ref()?;
        if self.anchor.start.checked_add(4096).is_none()
            || s.raw.text.chars().take(4097).count() > 4096
            || s.candidates.len() > 32
            || self.anchor.end - self.anchor.start > 4096
            || s.candidates
                .iter()
                .any(|c| c.text.chars().take(4097).count() > 4096)
        {
            return None;
        }
        Some(s.clone())
    }
    pub fn armed_undo_evidence(&self) -> Option<UndoEvidence> {
        let undo = self.undo.as_ref()?;
        if self.phase == Phase::Acked && undo.scope == self.scope {
            undo.armed
        } else {
            None
        }
    }
    pub fn discard_undo(&mut self) {
        self.undo = None;
        self.undo_restore = None;
    }
    /// Native adapter must prove current document region equals written text AND retain the
    /// original replaced selection from BEFORE the successful write. Never infer it from UI.
    pub fn undo_expectation(&self, token: WriteToken) -> Result<(Range<usize>, &str), Error> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        let u = self.undo.as_ref().ok_or(Error::InvalidState)?;
        if self.phase != Phase::Acked || u.scope != self.scope || u.token != token {
            return Err(Error::StaleScope);
        }
        Ok((u.range(), &u.written))
    }
    pub fn arm_undo(
        &mut self,
        token: WriteToken,
        evidence: UndoEvidence,
        replaced: &str,
    ) -> Result<(), Error> {
        self.undo_expectation(token)?;
        let u = self.undo.as_mut().ok_or(Error::InvalidState)?;
        let range = u.range();
        if u.armed.is_some()
            || evidence.document_revision == 0
            || evidence.selection_start != range.end
            || evidence.selection_end != range.end
            || replaced.chars().take(4097).count()
                != u.original_anchor.end - u.original_anchor.start
        {
            self.undo = None;
            return Err(Error::StaleScope);
        }
        u.replaced = replaced.to_owned();
        u.armed = Some(evidence);
        Ok(())
    }
    /// Explicit backspace creates a NEW transaction in the same sole arbiter. Empty replacement
    /// is valid only for Undo, never for ordinary candidates. Exact version+caret is mandatory.
    pub fn prepare_undo(&mut self, evidence: UndoEvidence) -> Result<(), Error> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        if self.phase != Phase::Acked {
            return Err(Error::InvalidState);
        }
        let u = self.undo.take().ok_or(Error::InvalidState)?;
        if u.scope != self.scope || u.armed != Some(evidence) {
            return Err(Error::StaleScope);
        }
        let id = self
            .next_transaction
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        let range = u.range();
        self.next_transaction = id;
        self.learning = None;
        self.undo_restore = None;
        self.anchor = ReplaceAnchor {
            scope: self.scope,
            start: range.start,
            end: range.end,
        };
        self.transaction = Some(Transaction {
            id,
            scope: self.scope,
            candidate_revision: u.snapshot.candidate_revision,
            candidate: Candidate::new(CandidateId(0), u.replaced.clone(), 0..0),
            anchor: self.anchor,
            attempt: 0,
            kind: WriteKind::Undo,
            prior_snapshot: None,
            fusion_feedback: FusionFeedback::None,
            undo_snapshot: Some(u),
            auxiliary_expected: None,
            selection_after: None,
        });
        self.undo_authorized = true;
        self.phase = Phase::PendingCommit;
        Ok(())
    }
    /// Ordinary backspace is also an explicit sole-arbiter edit, not a legacy fallback.
    /// Native owner proves the exact selected/previous grapheme text under the current version.
    pub fn prepare_delete(&mut self, range: Range<usize>, expected: String) -> Result<(), Error> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        if matches!(
            self.phase,
            Phase::PendingCommit | Phase::HostWrite | Phase::Retryable | Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        let snapshot = self.snapshot.as_ref().ok_or(Error::InvalidState)?;
        if !snapshot.raw.text.is_empty()
            || range.start >= range.end
            || expected.is_empty()
            || expected.chars().take(4097).count() != range.end - range.start
            || range.end > u32::MAX as usize
        {
            return Err(Error::InvalidRange);
        }
        let revision = snapshot.candidate_revision;
        let id = self
            .next_transaction
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.next_transaction = id;
        self.undo = None;
        self.undo_restore = None;
        self.learning = None;
        self.anchor = ReplaceAnchor {
            scope: self.scope,
            start: range.start,
            end: range.end,
        };
        self.transaction = Some(Transaction {
            id,
            scope: self.scope,
            candidate_revision: revision,
            candidate: Candidate::new(CandidateId(0), String::new(), 0..0),
            anchor: self.anchor,
            attempt: 0,
            kind: WriteKind::Delete,
            prior_snapshot: None,
            fusion_feedback: FusionFeedback::None,
            undo_snapshot: None,
            auxiliary_expected: Some(expected),
            selection_after: None,
        });
        self.undo_authorized = true;
        self.phase = Phase::PendingCommit;
        Ok(())
    }
    /// A native-proven daily edit uses the same sole arbiter and never authorizes learning.
    pub fn prepare_daily(
        &mut self,
        kind: WriteKind,
        text: String,
        expected: String,
        caret: usize,
    ) -> Result<(), Error> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        if matches!(
            self.phase,
            Phase::PendingCommit | Phase::HostWrite | Phase::Retryable | Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        let snapshot = self.snapshot.as_ref().ok_or(Error::InvalidState)?;
        if !snapshot.raw.text.is_empty()
            || !matches!(
                kind,
                WriteKind::Punctuation | WriteKind::Cursor | WriteKind::Suggestion
            )
            || expected.chars().count() != self.anchor.end - self.anchor.start
            || text.chars().take(4097).count() > 4096
            || caret > 4096
        {
            return Err(Error::InvalidRange);
        }
        let id = self
            .next_transaction
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.next_transaction = id;
        self.undo = None;
        self.undo_restore = None;
        self.learning = None;
        self.transaction = Some(Transaction {
            id,
            scope: self.scope,
            candidate_revision: snapshot.candidate_revision,
            candidate: Candidate::new(CandidateId(0), text, 0..0),
            anchor: self.anchor,
            attempt: 0,
            kind,
            prior_snapshot: None,
            fusion_feedback: FusionFeedback::None,
            undo_snapshot: None,
            auxiliary_expected: Some(expected),
            selection_after: Some(caret..caret),
        });
        self.undo_authorized = true;
        self.phase = Phase::PendingCommit;
        Ok(())
    }
    /// Restore a verified native selection along with a daily edit, never a second host write.
    pub fn prepare_daily_selection(
        &mut self,
        text: String,
        expected: String,
        selection: Range<usize>,
    ) -> Result<(), Error> {
        if selection.start > selection.end || selection.end > 4096 {
            return Err(Error::InvalidRange);
        }
        self.prepare_daily(WriteKind::Suggestion, text, expected, selection.start)?;
        self.transaction
            .as_mut()
            .ok_or(Error::InvalidState)?
            .selection_after = Some(selection);
        Ok(())
    }
    /// After Undo Applied, perform a fresh native readback. Restore local composition/list only
    /// if it is STILL the same scope and exact restored caret. Any intervening event cancels it.
    pub fn restore_undo(
        &mut self,
        evidence: UndoEvidence,
        before: &str,
        after: &str,
    ) -> Result<Scope, Error> {
        if !self.policy.permits(DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        let u = self.undo_restore.take().ok_or(Error::InvalidState)?;
        let caret = u.original_anchor.start + u.replaced.chars().count();
        if self.phase != Phase::Acked
            || u.scope != self.scope
            || u.armed
                .is_none_or(|old| old.document_revision >= evidence.document_revision)
            || evidence.selection_start != caret
            || evidence.selection_end != caret
        {
            return Err(Error::StaleScope);
        }
        let scope = self.refresh(caret..caret, u.snapshot.raw.text(), before, after)?;
        let snapshot = self.snapshot.as_mut().ok_or(Error::InvalidState)?;
        snapshot.candidates = u.snapshot.candidates;
        snapshot.raw_preferred = u.snapshot.raw_preferred;
        Ok(scope)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (ImeTransaction, WriteToken) {
        let mut t = ImeTransaction::new(SessionId(1));
        t.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: true,
            },
            Target::Verified,
        )
        .unwrap();
        t.refresh(2..2, "nihao", "", "").unwrap();
        let r = t.snapshot().unwrap().candidate_revision();
        let lock = t.press(r, CandidateId(0)).unwrap();
        t.pending_commit(lock).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        let token = w.token;
        t.ack(token, WriteResult::Applied).unwrap();
        (t, token)
    }
    fn proof() -> UndoEvidence {
        UndoEvidence {
            document_revision: 2,
            selection_start: 7,
            selection_end: 7,
        }
    }
    #[test]
    fn undo_insert_empty_replacement_and_restore_editing() {
        let (mut t, token) = fixture();
        t.arm_undo(token, proof(), "").unwrap();
        t.prepare_undo(proof()).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(w.kind, WriteKind::Undo);
        assert_eq!(w.text(), "");
        assert_eq!(w.undo_expected_text(), Some("nihao"));
        assert_eq!(w.replace_anchor.start..w.replace_anchor.end, 2..7);
        assert_ne!(w.token.transaction_id, token.transaction_id);
        assert_eq!(t.ack(w.token, WriteResult::Applied).unwrap(), None);
        assert!(t.take_learning().is_none());
        t.restore_undo(
            UndoEvidence {
                document_revision: 3,
                selection_start: 2,
                selection_end: 2,
            },
            "",
            "",
        )
        .unwrap();
        assert_eq!(t.snapshot().unwrap().raw().text(), "nihao");
        assert!(t.prepare_undo(proof()).is_err());
    }
    #[test]
    fn undo_restores_pointer_down_list_not_later_async_reorder() {
        let mut t = ImeTransaction::new(SessionId(9));
        t.enter_editor(
            PrivacyPolicy {
                field: FieldKind::Normal,
                allow_personalization: true,
            },
            Target::Verified,
        )
        .unwrap();
        t.refresh(0..0, "nihao", "", "").unwrap();
        let request = t.reserve_candidates(CandidateSource::Local).unwrap();
        t.publish(
            request,
            vec![Candidate::new(CandidateId(1), "你好".into(), 0..5)],
        )
        .unwrap();
        let lock = t
            .preferred_press(t.snapshot().unwrap().candidate_revision())
            .unwrap();
        let request = t.reserve_candidates(CandidateSource::Cloud).unwrap();
        t.publish(
            request,
            vec![Candidate::new(CandidateId(1), "拟好".into(), 0..5)],
        )
        .unwrap();
        t.pending_commit(lock).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        let token = w.token;
        assert_eq!(w.text(), "你好");
        t.ack(token, WriteResult::Applied).unwrap();
        let evidence = UndoEvidence {
            document_revision: 2,
            selection_start: 2,
            selection_end: 2,
        };
        t.arm_undo(token, evidence, "").unwrap();
        t.prepare_undo(evidence).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        t.ack(w.token, WriteResult::Applied).unwrap();
        t.restore_undo(
            UndoEvidence {
                document_revision: 3,
                selection_start: 0,
                selection_end: 0,
            },
            "",
            "",
        )
        .unwrap();
        assert_eq!(t.snapshot().unwrap().preferred().text(), "你好");
    }
    #[test]
    fn movement_edit_focus_unknown_and_version_mismatch_revoke_undo() {
        for event in 0..4 {
            let (mut t, token) = fixture();
            t.arm_undo(token, proof(), "").unwrap();
            match event {
                0 => {
                    t.refresh(8..8, "new", "", "").unwrap();
                }
                1 => {
                    t.enter_editor(t.policy(), Target::Verified).unwrap();
                }
                2 => {
                    t.cancel().unwrap();
                }
                _ => {}
            }
            let e = if event == 3 {
                UndoEvidence {
                    document_revision: 99,
                    ..proof()
                }
            } else {
                proof()
            };
            assert!(t.prepare_undo(e).is_err());
        }
        let (mut t, token) = fixture();
        t.arm_undo(token, proof(), "").unwrap();
        t.prepare_undo(proof()).unwrap();
        let Dispatch::Write(w) = t
            .host_write(t.scope(), t.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        t.ack(w.token, WriteResult::OutcomeUnknown).unwrap();
        assert!(t
            .restore_undo(
                UndoEvidence {
                    document_revision: 3,
                    selection_start: 2,
                    selection_end: 2
                },
                "",
                ""
            )
            .is_err());
        assert_eq!(t.cancel(), Err(Error::Busy));
    }
}
