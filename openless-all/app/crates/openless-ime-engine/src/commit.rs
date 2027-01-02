//! Editor write transactions, confirmation and undo (plan §3.2, §9, §10).
//!
//! Every editor write — a committed candidate, a raw commit, a voice draft or
//! an undo — is modelled as an explicit transaction:
//!
//! * a request is only accepted after the active [`SessionTracker`] verifies
//!   its [`SessionId`], so a stale candidate can never be written into a new
//!   composition or a new editor box;
//! * revisions are monotonic: one revision can be used at most once, and any
//!   retry must advance to a new revision;
//! * the editor acknowledges each write as applied, not applied, or outcome
//!   unknown. An unknown outcome blocks new writes and refuses a blind retry
//!   of the same revision; it must be reconciled against an [`EditorSnapshot`]
//!   or resolved explicitly before writing again;
//! * only an applied commit produces a [`ConfirmedCommit`] (reliable positive
//!   feedback, plan §9) and enters the bounded undo history. Undo itself is a
//!   new transaction that goes through the same acknowledgement and ambiguity
//!   protection.
//!
//! Text-bearing types redact their contents from `Debug` output.

use std::fmt;

use crate::protocol::{CandidateId, EditorSnapshot, InputRange, SessionId};
use crate::session::{SessionField, SessionTracker, StaleSession};

/// Maximum number of applied commits kept in the undo history.
pub const MAX_UNDO_HISTORY: usize = 64;

/// Monotonic revision of one editor write.
///
/// `0` is reserved as "no revision seen yet". Every new write, including an
/// undo write, must advance beyond the highest revision ever issued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitRevision(pub u64);

impl CommitRevision {
    /// First valid revision (`1`); revision `0` is never accepted.
    pub const FIRST: Self = Self(1);

    /// Builds a revision from its raw value.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Raw revision value.
    pub const fn value(self) -> u64 {
        self.0
    }

    /// The next revision, or `None` when `u64::MAX` is exhausted.
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Which user action confirmed the candidate (plan §8.2 label sources).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommitTrigger {
    /// Space bar confirmed the highlighted candidate.
    SpaceConfirm,
    /// Enter confirmed the highlighted candidate.
    EnterConfirm,
    /// Direct tap on a candidate.
    CandidateTap,
    /// Selection after paging the candidate bar.
    PageSelect,
    /// Raw input commit (no candidate selected).
    RawCommit,
    /// Voice draft confirmed.
    VoiceConfirm,
    /// Undo write generated from a previous confirmed commit.
    Undo,
    /// Programmatic / other confirmation source.
    Other,
}

/// Request to write one committed string into the editor.
#[derive(Clone, PartialEq, Eq)]
pub struct CommitRequest {
    /// Monotonic write revision; must advance beyond every previous write.
    pub revision: CommitRevision,
    /// Session snapshot the candidate was produced under.
    pub session: SessionId,
    /// Committed candidate id, when the write comes from a candidate.
    pub candidate_id: Option<CandidateId>,
    /// Confirmation source used for labels (plan §8.2).
    pub trigger: CommitTrigger,
    /// Text written into the editor.
    pub text: String,
    /// Original composition text replaced by this write (restored on undo).
    pub replaced: String,
    /// Editor range of the composition being replaced (Unicode scalars).
    pub replace_range: InputRange,
}

impl CommitRequest {
    /// Creates a request without candidate id or replaced composition text.
    pub fn new(
        revision: CommitRevision,
        session: SessionId,
        trigger: CommitTrigger,
        text: impl Into<String>,
        replace_range: InputRange,
    ) -> Self {
        Self {
            revision,
            session,
            candidate_id: None,
            trigger,
            text: text.into(),
            replaced: String::new(),
            replace_range,
        }
    }

    /// Attaches the committed candidate id.
    pub fn with_candidate(mut self, candidate_id: CandidateId) -> Self {
        self.candidate_id = Some(candidate_id);
        self
    }

    /// Attaches the original composition text that is replaced (for undo).
    pub fn with_replaced(mut self, replaced: impl Into<String>) -> Self {
        self.replaced = replaced.into();
        self
    }
}

impl fmt::Debug for CommitRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommitRequest")
            .field("revision", &self.revision)
            .field("session", &self.session)
            .field("candidate_id", &self.candidate_id)
            .field("trigger", &self.trigger)
            .field("text_len", &self.text.chars().count())
            .field("replaced_len", &self.replaced.chars().count())
            .field("replace_range", &self.replace_range)
            .finish()
    }
}

/// In-flight editor write transaction returned by [`CommitController`].
#[derive(Clone, PartialEq, Eq)]
pub struct CommitTransaction {
    revision: CommitRevision,
    session: SessionId,
    candidate_id: Option<CandidateId>,
    trigger: CommitTrigger,
    text: String,
    replaced: String,
    replace_range: InputRange,
    undo_target: Option<CommitRevision>,
}

impl CommitTransaction {
    /// Monotonic revision identifying this write.
    pub const fn revision(&self) -> CommitRevision {
        self.revision
    }

    /// Session snapshot the write was issued under.
    pub const fn session(&self) -> SessionId {
        self.session
    }

    /// Candidate id when committing a candidate.
    pub const fn candidate_id(&self) -> Option<CandidateId> {
        self.candidate_id
    }

    /// User action that confirmed the write.
    pub const fn trigger(&self) -> CommitTrigger {
        self.trigger
    }

    /// Text written into the editor.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Original composition text replaced by this write.
    pub fn replaced(&self) -> &str {
        &self.replaced
    }

    /// Editor range of the replaced composition.
    pub const fn replace_range(&self) -> InputRange {
        self.replace_range
    }

    /// `true` for an undo transaction.
    pub const fn is_undo(&self) -> bool {
        self.undo_target.is_some()
    }

    /// Confirmed commit revision this undo transaction targets.
    pub const fn undo_target(&self) -> Option<CommitRevision> {
        self.undo_target
    }
}

impl fmt::Debug for CommitTransaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommitTransaction")
            .field("revision", &self.revision)
            .field("session", &self.session)
            .field("candidate_id", &self.candidate_id)
            .field("trigger", &self.trigger)
            .field("text_len", &self.text.chars().count())
            .field("replaced_len", &self.replaced.chars().count())
            .field("replace_range", &self.replace_range)
            .field("undo_target", &self.undo_target)
            .finish()
    }
}

/// Reliable positive-feedback proof produced only by an applied commit
/// (plan §9). Debug output redacts the committed text.
#[derive(Clone, PartialEq, Eq)]
pub struct ConfirmedCommit {
    /// Revision of the applied write.
    pub revision: CommitRevision,
    /// Session snapshot the commit was issued under.
    pub session: SessionId,
    /// Candidate id when committing a candidate.
    pub candidate_id: Option<CandidateId>,
    /// User action that confirmed the write.
    pub trigger: CommitTrigger,
    /// Committed text now present in the editor.
    pub text: String,
    /// Original composition text replaced by the commit.
    pub replaced: String,
    /// Editor range that was replaced.
    pub replace_range: InputRange,
}

impl fmt::Debug for ConfirmedCommit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfirmedCommit")
            .field("revision", &self.revision)
            .field("session", &self.session)
            .field("candidate_id", &self.candidate_id)
            .field("trigger", &self.trigger)
            .field("text_len", &self.text.chars().count())
            .field("replaced_len", &self.replaced.chars().count())
            .field("replace_range", &self.replace_range)
            .finish()
    }
}

/// Result of an applied undo transaction.
#[derive(Clone, PartialEq, Eq)]
pub struct UndoneCommit {
    /// Revision of the undo write.
    pub undo_revision: CommitRevision,
    /// Revision of the commit that was undone.
    pub target_revision: CommitRevision,
    /// Session snapshot the undo was issued under.
    pub session: SessionId,
    /// Original composition text restored into the editor.
    pub restored_text: String,
    /// Text removed from the editor.
    pub removed_text: String,
    /// Editor range that was restored.
    pub replace_range: InputRange,
}

impl fmt::Debug for UndoneCommit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoneCommit")
            .field("undo_revision", &self.undo_revision)
            .field("target_revision", &self.target_revision)
            .field("session", &self.session)
            .field("restored_len", &self.restored_text.chars().count())
            .field("removed_len", &self.removed_text.chars().count())
            .field("replace_range", &self.replace_range)
            .finish()
    }
}

/// Confirmation returned when the editor acknowledges a write as applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteConfirmation {
    /// An applied commit that becomes reliable positive feedback.
    Commit(ConfirmedCommit),
    /// An applied undo that restored the previous composition.
    Undo(UndoneCommit),
}

/// Result of reconciling an unknown outcome against an editor snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reconciliation {
    /// The snapshot proves the write reached the editor.
    Applied(WriteConfirmation),
    /// The snapshot proves the write did not reach the editor.
    NotApplied {
        /// Revision whose outcome was resolved as not applied.
        revision: CommitRevision,
    },
    /// The snapshot cannot decide the outcome; the block stays in place.
    StillUnknown,
}

/// Errors from editor write transactions and undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitError {
    /// The request's session snapshot no longer matches the active session.
    StaleSession(StaleSession),
    /// The controller has not been bound to the request's active session.
    SessionNotBound,
    /// Another write is still awaiting an editor acknowledgement.
    CommitPending,
    /// No pending write matches the acknowledged revision.
    NoPendingCommit,
    /// An earlier write has an unresolved unknown outcome; resolve it first.
    UnresolvedOutcome,
    /// No unknown-outcome write is waiting for resolution.
    NoAmbiguousOutcome,
    /// Commits must carry non-empty text.
    EmptyCommit,
    /// The replacement range is inverted (`start > end`).
    InvalidRange,
    /// The revision does not advance beyond the highest revision issued.
    RevisionNotAdvancing,
    /// This revision was already applied and cannot be written again.
    DuplicateCommit,
    /// This revision had an unknown outcome and cannot be blindly retried.
    AmbiguousOutcome,
    /// The undo history is empty.
    NothingToUndo,
    /// The pending undo target is no longer at the top of the history.
    UndoTargetMissing,
}

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleSession(stale) => write!(f, "commit session is stale: {stale}"),
            Self::SessionNotBound => f.write_str("controller is not bound to the active session"),
            Self::CommitPending => f.write_str("another commit is still pending"),
            Self::NoPendingCommit => f.write_str("no matching pending commit"),
            Self::UnresolvedOutcome => {
                f.write_str("unresolved unknown commit outcome blocks new writes")
            }
            Self::NoAmbiguousOutcome => f.write_str("no unknown commit outcome to resolve"),
            Self::EmptyCommit => f.write_str("commit text must not be empty"),
            Self::InvalidRange => f.write_str("commit replacement range is inverted"),
            Self::RevisionNotAdvancing => f.write_str("commit revision must advance"),
            Self::DuplicateCommit => f.write_str("commit revision was already applied"),
            Self::AmbiguousOutcome => {
                f.write_str("commit revision has an unknown outcome; blind retry refused")
            }
            Self::NothingToUndo => f.write_str("no confirmed commit to undo"),
            Self::UndoTargetMissing => f.write_str("undo target is not the latest commit"),
        }
    }
}

impl std::error::Error for CommitError {}

/// Coordinates editor write transactions, acknowledgements, ambiguity
/// recovery and undo for one editor binding (plan §3.2, §10).
#[derive(Clone, Debug)]
pub struct CommitController {
    session: SessionId,
    last_seen_revision: CommitRevision,
    last_applied_revision: Option<CommitRevision>,
    last_ambiguous_revision: Option<CommitRevision>,
    pending: Option<CommitTransaction>,
    ambiguous: Option<CommitTransaction>,
    undo_stack: Vec<ConfirmedCommit>,
}

impl CommitController {
    /// Creates a controller bound to `session` with an empty history.
    pub fn new(session: SessionId) -> Self {
        Self {
            session,
            last_seen_revision: CommitRevision(0),
            last_applied_revision: None,
            last_ambiguous_revision: None,
            pending: None,
            ambiguous: None,
            undo_stack: Vec::new(),
        }
    }

    /// Session generation the controller is bound to.
    pub const fn session(&self) -> SessionId {
        self.session
    }

    /// Highest revision ever issued (or `0` before the first request).
    pub const fn last_seen_revision(&self) -> CommitRevision {
        self.last_seen_revision
    }

    /// Most recent applied write revision, if any.
    pub const fn last_applied_revision(&self) -> Option<CommitRevision> {
        self.last_applied_revision
    }

    /// Most recent revision that had an unknown outcome, if any.
    pub const fn last_ambiguous_revision(&self) -> Option<CommitRevision> {
        self.last_ambiguous_revision
    }

    /// Pending write waiting for an editor acknowledgement.
    pub fn pending(&self) -> Option<&CommitTransaction> {
        self.pending.as_ref()
    }

    /// Unknown-outcome write waiting for reconciliation.
    pub fn ambiguous_transaction(&self) -> Option<&CommitTransaction> {
        self.ambiguous.as_ref()
    }

    /// `true` while an unknown outcome blocks new writes.
    pub const fn has_unresolved_outcome(&self) -> bool {
        self.ambiguous.is_some()
    }

    /// Number of applied commits available for undo.
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// Most recently applied commit on the undo stack.
    pub fn last_confirmed(&self) -> Option<&ConfirmedCommit> {
        self.undo_stack.last()
    }

    /// Re-binds to a new editor/session generation.
    ///
    /// In-flight writes, unresolved outcomes and the undo history belong to
    /// the previous editor and are dropped; revisions stay monotonic so a
    /// stale write cannot be replayed against the new box.
    pub fn bind_session(&mut self, session: SessionId) {
        if session != self.session {
            self.session = session;
            self.pending = None;
            self.ambiguous = None;
            self.undo_stack.clear();
        }
    }

    /// Starts one editor write transaction.
    ///
    /// The session must verify against `tracker` and match the controller
    /// binding. Revisions must strictly advance; the same revision can never
    /// be requested twice.
    pub fn request_commit(
        &mut self,
        tracker: &SessionTracker,
        request: CommitRequest,
    ) -> Result<CommitTransaction, CommitError> {
        tracker
            .verify(request.session)
            .map_err(CommitError::StaleSession)?;
        if request.session != self.session {
            return Err(CommitError::SessionNotBound);
        }
        if self.pending.is_some() {
            return Err(CommitError::CommitPending);
        }
        self.check_revision(request.revision)?;
        if self.ambiguous.is_some() {
            return Err(CommitError::UnresolvedOutcome);
        }
        if request.text.is_empty() {
            return Err(CommitError::EmptyCommit);
        }
        if request.replace_range.start > request.replace_range.end {
            return Err(CommitError::InvalidRange);
        }
        let tx = CommitTransaction {
            revision: request.revision,
            session: request.session,
            candidate_id: request.candidate_id,
            trigger: request.trigger,
            text: request.text,
            replaced: request.replaced,
            replace_range: request.replace_range,
            undo_target: None,
        };
        self.last_seen_revision = tx.revision;
        self.pending = Some(tx.clone());
        Ok(tx)
    }

    /// Starts an undo transaction for the most recent confirmed commit.
    ///
    /// The undo write replaces the committed text with the original
    /// composition and requires a fresh revision, just like a commit.
    pub fn undo_last(
        &mut self,
        tracker: &SessionTracker,
        revision: CommitRevision,
    ) -> Result<CommitTransaction, CommitError> {
        tracker
            .verify(self.session)
            .map_err(CommitError::StaleSession)?;
        if self.pending.is_some() {
            return Err(CommitError::CommitPending);
        }
        self.check_revision(revision)?;
        if self.ambiguous.is_some() {
            return Err(CommitError::UnresolvedOutcome);
        }
        let Some(target) = self.undo_stack.last().cloned() else {
            return Err(CommitError::NothingToUndo);
        };
        let tx = CommitTransaction {
            revision,
            session: self.session,
            candidate_id: target.candidate_id,
            trigger: CommitTrigger::Undo,
            text: target.replaced.clone(),
            replaced: target.text.clone(),
            replace_range: target.replace_range,
            undo_target: Some(target.revision),
        };
        self.last_seen_revision = revision;
        self.pending = Some(tx.clone());
        Ok(tx)
    }

    /// Editor acknowledged the pending write was applied.
    ///
    /// A commit returns a [`ConfirmedCommit`] and enters the undo history; an
    /// undo removes its target from the history and returns [`UndoneCommit`].
    pub fn ack_applied(
        &mut self,
        revision: CommitRevision,
    ) -> Result<WriteConfirmation, CommitError> {
        if self.pending.as_ref().map(CommitTransaction::revision) != Some(revision) {
            return Err(CommitError::NoPendingCommit);
        }
        let Some(tx) = self.pending.take() else {
            return Err(CommitError::NoPendingCommit);
        };
        self.finish_applied(&tx)
    }

    /// Editor explicitly reported that the pending write was NOT applied.
    ///
    /// The revision stays consumed: a retry must use a new revision.
    pub fn ack_not_applied(&mut self, revision: CommitRevision) -> Result<(), CommitError> {
        if self.pending.as_ref().map(CommitTransaction::revision) != Some(revision) {
            return Err(CommitError::NoPendingCommit);
        }
        self.pending = None;
        Ok(())
    }

    /// Editor reported that the outcome of the pending write is unknown.
    ///
    /// The transaction is parked as ambiguous; new writes and blind retries of
    /// the same revision are refused until reconciliation or resolution.
    pub fn ack_outcome_unknown(&mut self, revision: CommitRevision) -> Result<(), CommitError> {
        if self.pending.as_ref().map(CommitTransaction::revision) != Some(revision) {
            return Err(CommitError::NoPendingCommit);
        }
        let Some(tx) = self.pending.take() else {
            return Err(CommitError::NoPendingCommit);
        };
        self.last_ambiguous_revision = Some(tx.revision);
        self.ambiguous = Some(tx);
        Ok(())
    }

    /// Resolves an unknown outcome explicitly.
    ///
    /// `applied == true` finalizes the write like [`Self::ack_applied`];
    /// `applied == false` records a known non-application. In both cases the
    /// ambiguous revision stays consumed and can never be retried.
    pub fn resolve_ambiguous(
        &mut self,
        applied: bool,
    ) -> Result<Option<WriteConfirmation>, CommitError> {
        let Some(tx) = self.ambiguous.take() else {
            return Err(CommitError::NoAmbiguousOutcome);
        };
        if applied {
            self.finish_applied(&tx).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Reconciles an unknown outcome against an editor snapshot.
    ///
    /// The write is treated as applied when the text before the cursor ends
    /// with the written text (and not with the replaced composition), and as
    /// not applied when it still ends with the replaced composition. Anything
    /// else is inconclusive and leaves the block in place.
    pub fn reconcile_with_snapshot(
        &mut self,
        snapshot: &EditorSnapshot,
    ) -> Result<Reconciliation, CommitError> {
        let Some(tx) = self.ambiguous.as_ref() else {
            return Err(CommitError::NoAmbiguousOutcome);
        };
        if snapshot.session.editor_epoch != tx.session.editor_epoch {
            return Err(CommitError::StaleSession(StaleSession {
                field: SessionField::EditorEpoch,
                expected: tx.session.editor_epoch,
                got: snapshot.session.editor_epoch,
                current: tx.session,
                submitted: snapshot.session,
            }));
        }
        let before = snapshot.text_before_cursor.as_str();
        let text_present = !tx.text.is_empty() && before.ends_with(&tx.text);
        let replaced_present = !tx.replaced.is_empty() && before.ends_with(&tx.replaced);
        let decision = match (text_present, replaced_present) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        let revision = tx.revision;
        match decision {
            Some(true) => match self.resolve_ambiguous(true)? {
                Some(confirmation) => Ok(Reconciliation::Applied(confirmation)),
                None => Ok(Reconciliation::StillUnknown),
            },
            Some(false) => {
                self.resolve_ambiguous(false)?;
                Ok(Reconciliation::NotApplied { revision })
            }
            None => Ok(Reconciliation::StillUnknown),
        }
    }

    fn check_revision(&self, revision: CommitRevision) -> Result<(), CommitError> {
        if self.last_applied_revision == Some(revision) {
            return Err(CommitError::DuplicateCommit);
        }
        if self.last_ambiguous_revision == Some(revision) {
            return Err(CommitError::AmbiguousOutcome);
        }
        if revision <= self.last_seen_revision {
            return Err(CommitError::RevisionNotAdvancing);
        }
        Ok(())
    }

    fn finish_applied(&mut self, tx: &CommitTransaction) -> Result<WriteConfirmation, CommitError> {
        if let Some(target_revision) = tx.undo_target {
            let Some(index) = self
                .undo_stack
                .iter()
                .rposition(|commit| commit.revision == target_revision)
            else {
                return Err(CommitError::UndoTargetMissing);
            };
            if index + 1 != self.undo_stack.len() {
                return Err(CommitError::UndoTargetMissing);
            }
            let target = self.undo_stack.remove(index);
            self.last_applied_revision = Some(tx.revision);
            Ok(WriteConfirmation::Undo(UndoneCommit {
                undo_revision: tx.revision,
                target_revision: target.revision,
                session: tx.session,
                restored_text: target.replaced,
                removed_text: target.text,
                replace_range: target.replace_range,
            }))
        } else {
            let confirmed = ConfirmedCommit {
                revision: tx.revision,
                session: tx.session,
                candidate_id: tx.candidate_id,
                trigger: tx.trigger,
                text: tx.text.clone(),
                replaced: tx.replaced.clone(),
                replace_range: tx.replace_range,
            };
            self.last_applied_revision = Some(tx.revision);
            if self.undo_stack.len() >= MAX_UNDO_HISTORY {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(confirmed.clone());
            Ok(WriteConfirmation::Commit(confirmed))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{DeleteGranularity, FieldKind, InputEvent, KeyCode};

    fn initial() -> (SessionTracker, CommitController) {
        let tracker = SessionTracker::new();
        let controller = CommitController::new(tracker.current());
        (tracker, controller)
    }

    fn request(revision: u64, session: SessionId, text: &str) -> CommitRequest {
        CommitRequest::new(
            CommitRevision::new(revision),
            session,
            CommitTrigger::CandidateTap,
            text,
            InputRange::new(0, 0),
        )
    }

    fn snapshot(session: SessionId, before: &str) -> EditorSnapshot {
        EditorSnapshot {
            session,
            text_before_cursor: before.to_owned(),
            text_after_cursor: String::new(),
            selection_start: before.chars().count() as i32,
            selection_end: before.chars().count() as i32,
            field_kind: FieldKind::Normal,
        }
    }

    #[test]
    fn verified_request_applies_and_confirms() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(
                &tracker,
                request(1, session, "你好")
                    .with_candidate(CandidateId(7))
                    .with_replaced("nihao"),
            )
            .unwrap();
        assert_eq!(tx.revision(), CommitRevision::new(1));
        assert_eq!(tx.text(), "你好");
        assert_eq!(tx.replaced(), "nihao");
        assert_eq!(tx.candidate_id(), Some(CandidateId(7)));
        assert_eq!(tx.trigger(), CommitTrigger::CandidateTap);
        assert!(!tx.is_undo());
        assert_eq!(
            controller.pending().map(CommitTransaction::revision),
            Some(CommitRevision(1))
        );

        let confirmation = controller.ack_applied(CommitRevision(1)).unwrap();
        let WriteConfirmation::Commit(confirmed) = confirmation else {
            panic!("a normal write must return a confirmed commit");
        };
        assert_eq!(confirmed.revision, CommitRevision(1));
        assert_eq!(confirmed.candidate_id, Some(CandidateId(7)));
        assert_eq!(confirmed.text, "你好");
        assert_eq!(confirmed.replaced, "nihao");
        assert!(controller.pending().is_none());
        assert_eq!(controller.undo_depth(), 1);
        assert_eq!(controller.last_applied_revision(), Some(CommitRevision(1)));
        assert_eq!(
            controller.last_confirmed().unwrap().revision,
            CommitRevision(1)
        );
    }

    #[test]
    fn stale_session_request_is_rejected() {
        let (mut tracker, mut controller) = initial();
        let stale = tracker.current();
        tracker.apply_input_event(&InputEvent::KeyDown {
            key: KeyCode::Char('n'),
            touch: None,
        });
        let err = controller
            .request_commit(&tracker, request(1, stale, "你"))
            .unwrap_err();
        match err {
            CommitError::StaleSession(stale) => {
                assert_eq!(stale.field, SessionField::InputRevision)
            }
            other => panic!("expected stale session, got {other:?}"),
        }
        assert!(controller.pending().is_none());
        assert_eq!(controller.last_seen_revision(), CommitRevision(0));
    }

    #[test]
    fn unbound_controller_rejects_current_request() {
        let (mut tracker, mut controller) = initial();
        let new_session = tracker.bind_editor();
        let err = controller
            .request_commit(&tracker, request(1, new_session, "新"))
            .unwrap_err();
        assert_eq!(err, CommitError::SessionNotBound);
        controller.bind_session(new_session);
        assert!(controller
            .request_commit(&tracker, request(1, new_session, "新"))
            .is_ok());
    }

    #[test]
    fn duplicate_revision_and_zero_revision_are_refused() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        assert_eq!(
            controller
                .request_commit(&tracker, request(0, session, "零"))
                .unwrap_err(),
            CommitError::RevisionNotAdvancing
        );
        let tx = controller
            .request_commit(&tracker, request(1, session, "一"))
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();

        let err = controller
            .request_commit(&tracker, request(1, session, "一"))
            .unwrap_err();
        assert_eq!(err, CommitError::DuplicateCommit);

        let err = controller
            .request_commit(&tracker, request(2, session, "二"))
            .unwrap();
        assert_eq!(err.revision(), CommitRevision(2));
    }

    #[test]
    fn not_applied_revision_stays_consumed_and_retry_requires_new_revision() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "词"))
            .unwrap();
        controller.ack_not_applied(tx.revision()).unwrap();
        assert!(controller.pending().is_none());
        assert_eq!(controller.undo_depth(), 0);
        assert_eq!(controller.last_applied_revision(), None);

        assert_eq!(
            controller
                .request_commit(&tracker, request(1, session, "词"))
                .unwrap_err(),
            CommitError::RevisionNotAdvancing
        );
        let retry = controller
            .request_commit(&tracker, request(2, session, "词"))
            .unwrap();
        controller.ack_applied(retry.revision()).unwrap();
        assert_eq!(controller.undo_depth(), 1);
    }

    #[test]
    fn outcome_unknown_blocks_blind_retry_and_new_writes() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "词"))
            .unwrap();
        controller.ack_outcome_unknown(tx.revision()).unwrap();
        assert!(controller.has_unresolved_outcome());
        assert!(controller.pending().is_none());
        assert_eq!(
            controller
                .ambiguous_transaction()
                .map(CommitTransaction::revision),
            Some(CommitRevision(1))
        );
        assert_eq!(
            controller.last_ambiguous_revision(),
            Some(CommitRevision(1))
        );

        // Blind retry of the same revision is explicitly refused.
        assert_eq!(
            controller
                .request_commit(&tracker, request(1, session, "词"))
                .unwrap_err(),
            CommitError::AmbiguousOutcome
        );
        // A fresh revision is also blocked until the ambiguity is resolved.
        assert_eq!(
            controller
                .request_commit(&tracker, request(2, session, "新"))
                .unwrap_err(),
            CommitError::UnresolvedOutcome
        );
        assert!(controller.has_unresolved_outcome());
        assert_eq!(controller.undo_depth(), 0);

        let resolved = controller.resolve_ambiguous(true).unwrap();
        let Some(WriteConfirmation::Commit(confirmed)) = resolved else {
            panic!("applied resolution must confirm the commit");
        };
        assert_eq!(confirmed.revision, CommitRevision(1));
        assert!(!controller.has_unresolved_outcome());
        assert_eq!(controller.undo_depth(), 1);

        // The ambiguous revision is still consumed after resolution.
        assert_eq!(
            controller
                .request_commit(&tracker, request(1, session, "词"))
                .unwrap_err(),
            CommitError::DuplicateCommit
        );
        controller
            .request_commit(&tracker, request(2, session, "新"))
            .unwrap();
    }

    #[test]
    fn resolved_not_applied_keeps_revision_consumed() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "词"))
            .unwrap();
        controller.ack_outcome_unknown(tx.revision()).unwrap();
        assert!(controller.resolve_ambiguous(false).unwrap().is_none());
        assert!(!controller.has_unresolved_outcome());
        assert_eq!(
            controller
                .request_commit(&tracker, request(1, session, "词"))
                .unwrap_err(),
            CommitError::AmbiguousOutcome
        );
        assert!(controller
            .request_commit(&tracker, request(2, session, "词"))
            .is_ok());
    }

    #[test]
    fn undo_creates_a_new_transaction_and_restores_composition() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(
                &tracker,
                request(1, session, "你好")
                    .with_candidate(CandidateId(3))
                    .with_replaced("nihao"),
            )
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();

        let undo = controller.undo_last(&tracker, CommitRevision(2)).unwrap();
        assert!(undo.is_undo());
        assert_eq!(undo.revision(), CommitRevision(2));
        assert_eq!(undo.undo_target(), Some(CommitRevision(1)));
        assert_eq!(undo.trigger(), CommitTrigger::Undo);
        assert_eq!(undo.text(), "nihao");
        assert_eq!(undo.replaced(), "你好");
        assert_eq!(controller.undo_depth(), 1);

        let confirmation = controller.ack_applied(CommitRevision(2)).unwrap();
        let WriteConfirmation::Undo(undone) = confirmation else {
            panic!("undo must return an undone commit");
        };
        assert_eq!(undone.undo_revision, CommitRevision(2));
        assert_eq!(undone.target_revision, CommitRevision(1));
        assert_eq!(undone.restored_text, "nihao");
        assert_eq!(undone.removed_text, "你好");
        assert_eq!(controller.undo_depth(), 0);
        assert_eq!(controller.last_applied_revision(), Some(CommitRevision(2)));
        assert_eq!(
            controller
                .undo_last(&tracker, CommitRevision(3))
                .unwrap_err(),
            CommitError::NothingToUndo
        );
    }

    #[test]
    fn failed_or_ambiguous_undo_keeps_target_on_stack() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "词"))
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();

        let undo = controller.undo_last(&tracker, CommitRevision(2)).unwrap();
        controller.ack_not_applied(undo.revision()).unwrap();
        assert_eq!(controller.undo_depth(), 1);

        let undo_retry = controller.undo_last(&tracker, CommitRevision(3)).unwrap();
        controller
            .ack_outcome_unknown(undo_retry.revision())
            .unwrap();
        assert_eq!(controller.undo_depth(), 1);
        assert!(controller.has_unresolved_outcome());

        assert_eq!(
            controller.last_ambiguous_revision(),
            Some(CommitRevision(3))
        );
        let resolved = controller.resolve_ambiguous(false).unwrap();
        assert!(resolved.is_none());
        assert_eq!(controller.undo_depth(), 1);

        let final_undo = controller.undo_last(&tracker, CommitRevision(4)).unwrap();
        controller.ack_applied(final_undo.revision()).unwrap();
        assert_eq!(controller.undo_depth(), 0);
    }

    #[test]
    fn reconcile_with_snapshot_detects_applied_not_applied_and_unknown() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();

        // Applied: snapshot ends with the committed text.
        let tx = controller
            .request_commit(&tracker, request(1, session, "你好").with_replaced("nihao"))
            .unwrap();
        controller.ack_outcome_unknown(tx.revision()).unwrap();

        // Snapshot from a different editor box is stale.
        let other_editor = EditorSnapshot {
            session: SessionId {
                editor_epoch: 1,
                ..session
            },
            ..snapshot(session, "你好")
        };
        let err = controller
            .reconcile_with_snapshot(&other_editor)
            .unwrap_err();
        match err {
            CommitError::StaleSession(stale) => {
                assert_eq!(stale.field, SessionField::EditorEpoch)
            }
            other => panic!("expected stale editor epoch, got {other:?}"),
        }
        assert!(controller.has_unresolved_outcome());

        let before_decision = snapshot(session, "前缀xxxx");
        assert_eq!(
            controller
                .reconcile_with_snapshot(&before_decision)
                .unwrap(),
            Reconciliation::StillUnknown
        );
        assert!(controller.has_unresolved_outcome());

        let applied = snapshot(session, "前缀你好");
        match controller.reconcile_with_snapshot(&applied).unwrap() {
            Reconciliation::Applied(WriteConfirmation::Commit(confirmed)) => {
                assert_eq!(confirmed.text, "你好")
            }
            other => panic!("expected applied commit, got {other:?}"),
        }
        assert!(!controller.has_unresolved_outcome());
        assert_eq!(controller.undo_depth(), 1);

        // Not applied: snapshot still ends with the replaced composition.
        let (tracker2, mut controller2) = initial();
        let session2 = tracker2.current();
        let tx2 = controller2
            .request_commit(
                &tracker2,
                request(1, session2, "你好").with_replaced("nihao"),
            )
            .unwrap();
        controller2.ack_outcome_unknown(tx2.revision()).unwrap();
        let not_applied = snapshot(session2, "草稿nihao");
        assert_eq!(
            controller2.reconcile_with_snapshot(&not_applied).unwrap(),
            Reconciliation::NotApplied {
                revision: CommitRevision(1)
            }
        );
        assert!(!controller2.has_unresolved_outcome());
        assert_eq!(controller2.undo_depth(), 0);

        // Undo deletion with empty text cannot be proven from the suffix alone.
        let (tracker3, mut controller3) = initial();
        let session3 = tracker3.current();
        let tx3 = controller3
            .request_commit(&tracker3, request(1, session3, "词"))
            .unwrap();
        controller3.ack_applied(tx3.revision()).unwrap();
        let undo_tx = controller3.undo_last(&tracker3, CommitRevision(2)).unwrap();
        assert_eq!(undo_tx.text(), "");
        controller3.ack_outcome_unknown(undo_tx.revision()).unwrap();
        let still_there = snapshot(session3, "前缀词");
        assert_eq!(
            controller3.reconcile_with_snapshot(&still_there).unwrap(),
            Reconciliation::NotApplied {
                revision: CommitRevision(2)
            }
        );
        assert_eq!(controller3.undo_depth(), 1);
    }

    #[test]
    fn undo_of_insert_only_commit_can_resolve_applied_explicitly() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "新词"))
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();
        let undo = controller.undo_last(&tracker, CommitRevision(2)).unwrap();
        assert_eq!(undo.text(), "");
        assert_eq!(undo.replaced(), "新词");
        controller.ack_outcome_unknown(undo.revision()).unwrap();
        let resolved = controller.resolve_ambiguous(true).unwrap();
        let Some(WriteConfirmation::Undo(undone)) = resolved else {
            panic!("applied undo resolution must return undone commit");
        };
        assert_eq!(undone.restored_text, "");
        assert_eq!(undone.removed_text, "新词");
        assert_eq!(controller.undo_depth(), 0);
    }

    #[test]
    fn pending_write_blocks_further_commits_and_undo() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, session, "词"))
            .unwrap();
        assert_eq!(
            controller
                .request_commit(&tracker, request(2, session, "词"))
                .unwrap_err(),
            CommitError::CommitPending
        );
        assert_eq!(
            controller
                .undo_last(&tracker, CommitRevision(2))
                .unwrap_err(),
            CommitError::CommitPending
        );
        assert_eq!(
            controller.ack_applied(CommitRevision(9)).unwrap_err(),
            CommitError::NoPendingCommit
        );
        assert_eq!(controller.pending().unwrap().revision(), tx.revision());
    }

    #[test]
    fn request_validation_rejects_empty_text_and_inverted_range() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        assert_eq!(
            controller
                .request_commit(&tracker, request(1, session, ""))
                .unwrap_err(),
            CommitError::EmptyCommit
        );
        let inverted = CommitRequest::new(
            CommitRevision::new(1),
            session,
            CommitTrigger::Other,
            "词",
            InputRange::new(5, 2),
        );
        assert_eq!(
            controller.request_commit(&tracker, inverted).unwrap_err(),
            CommitError::InvalidRange
        );
        // Failed validation did not consume a revision.
        assert_eq!(controller.last_seen_revision(), CommitRevision(0));
        assert!(controller
            .request_commit(&tracker, request(1, session, "词"))
            .is_ok());
    }

    #[test]
    fn bind_session_drops_pending_history_and_rejects_late_ack() {
        let (mut tracker, mut controller) = initial();
        let old_session = tracker.current();
        let pending = controller
            .request_commit(&tracker, request(1, old_session, "旧"))
            .unwrap();
        let new_session = tracker.bind_editor();
        controller.bind_session(new_session);
        assert!(controller.pending().is_none());
        assert_eq!(controller.undo_depth(), 0);
        assert_eq!(
            controller.ack_applied(pending.revision()).unwrap_err(),
            CommitError::NoPendingCommit
        );
        // Old session is rejected by the tracker.
        assert!(matches!(
            controller.request_commit(&tracker, request(2, old_session, "旧")),
            Err(CommitError::StaleSession(_))
        ));
        // New session works and revisions continue monotonically.
        let tx = controller
            .request_commit(&tracker, request(2, new_session, "新"))
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();
        assert_eq!(controller.undo_depth(), 1);
    }

    #[test]
    fn bind_session_drops_undo_stack_but_keeps_revision_watermark() {
        let (mut tracker, mut controller) = initial();
        let old_session = tracker.current();
        let tx = controller
            .request_commit(&tracker, request(1, old_session, "旧"))
            .unwrap();
        controller.ack_applied(tx.revision()).unwrap();
        assert_eq!(controller.undo_depth(), 1);

        let new_session = tracker.bind_editor();
        controller.bind_session(new_session);
        assert_eq!(controller.undo_depth(), 0);
        assert_eq!(
            controller
                .undo_last(&tracker, CommitRevision(2))
                .unwrap_err(),
            CommitError::NothingToUndo
        );
        assert_eq!(
            controller
                .request_commit(&tracker, request(1, new_session, "旧"))
                .unwrap_err(),
            CommitError::DuplicateCommit
        );
    }

    #[test]
    fn undo_history_is_bounded() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let total = MAX_UNDO_HISTORY as u64 + 5;
        for revision in 1..=total {
            let tx = controller
                .request_commit(&tracker, request(revision, session, "词"))
                .unwrap();
            controller.ack_applied(tx.revision()).unwrap();
        }
        assert_eq!(controller.undo_depth(), MAX_UNDO_HISTORY);
        assert_eq!(
            controller.last_confirmed().unwrap().revision,
            CommitRevision::new(total)
        );
    }

    #[test]
    fn edit_events_after_bind_invalidate_controller_session() {
        let (mut tracker, mut controller) = initial();
        let session = tracker.current();
        tracker.apply_input_event(&InputEvent::Delete {
            granularity: DeleteGranularity::Character,
        });
        controller.bind_session(tracker.current());
        let tx = controller.request_commit(&tracker, request(1, session, "词"));
        assert!(matches!(tx, Err(CommitError::StaleSession(_))));
    }

    #[test]
    fn debug_output_redacts_text_and_replaced() {
        let (tracker, mut controller) = initial();
        let session = tracker.current();
        let req = request(1, session, "秘密文本")
            .with_replaced("mimi")
            .with_candidate(CandidateId(1));
        assert!(!format!("{req:?}").contains("秘密文本"));
        assert!(!format!("{req:?}").contains("mimi"));

        let tx = controller.request_commit(&tracker, req).unwrap();
        assert!(!format!("{tx:?}").contains("秘密文本"));
        assert!(!format!("{controller:?}").contains("秘密文本"));
        assert!(!format!("{controller:?}").contains("mimi"));

        let confirmation = controller.ack_applied(tx.revision()).unwrap();
        let WriteConfirmation::Commit(confirmed) = confirmation else {
            panic!("expected confirmed commit");
        };
        assert!(!format!("{confirmed:?}").contains("秘密文本"));
        assert!(!format!("{confirmed:?}").contains("mimi"));

        let undo = controller.undo_last(&tracker, CommitRevision(2)).unwrap();
        controller.ack_outcome_unknown(undo.revision()).unwrap();
        assert!(!format!("{controller:?}").contains("秘密文本"));

        let resolved = controller.resolve_ambiguous(true).unwrap().unwrap();
        let WriteConfirmation::Undo(undone) = resolved else {
            panic!("expected undone commit");
        };
        assert!(!format!("{undone:?}").contains("秘密文本"));
        assert!(!format!("{undone:?}").contains("mimi"));
    }
}
