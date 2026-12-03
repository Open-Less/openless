//! Platform-neutral IME transactions. Hosts must serialize calls and honor write/ack semantics.
//! No text is logged; text-bearing types deliberately do not implement `Debug` or serialization.

use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CandidateId(pub u64);

/// All offsets in this module are Unicode scalar offsets, not bytes or UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub session_id: SessionId,
    pub editor_generation: u64,
    /// Advances on input, selection, cursor, deletion, and context refresh.
    pub context_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Normal,
    Password,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivacyPolicy {
    pub field: FieldKind,
    pub allow_personalization: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataUse {
    LocalCandidates,
    CloudCandidates,
    Context,
    Learning,
    ContentLog,
}

impl PrivacyPolicy {
    /// Content logging is never allowed by this contract, even in normal fields.
    pub fn permits(self, usage: DataUse) -> bool {
        self.field == FieldKind::Normal
            && match usage {
                DataUse::Learning => self.allow_personalization,
                DataUse::ContentLog => false,
                _ => true,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplaceAnchor {
    pub scope: Scope,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Host can revalidate the editor identity and selection immediately before writing.
    Verified,
    Uncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateSource {
    Local,
    Cloud,
}

#[derive(Clone)]
pub struct Candidate {
    id: CandidateId,
    text: String,
    consume_range: Range<usize>,
}

impl Candidate {
    pub fn new(id: CandidateId, text: String, consume_range: Range<usize>) -> Self {
        Self {
            id,
            text,
            consume_range,
        }
    }
    pub fn id(&self) -> CandidateId {
        self.id
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn consume_range(&self) -> Range<usize> {
        self.consume_range.clone()
    }
}

/// A complete immutable rendering/commit mapping. Render this object, not a separate label list.
#[derive(Clone)]
pub struct CandidateSnapshot {
    scope: Scope,
    candidate_revision: u64,
    candidates: Vec<Candidate>,
    raw: Candidate,
}

impl CandidateSnapshot {
    pub fn scope(&self) -> Scope {
        self.scope
    }
    pub fn candidate_revision(&self) -> u64 {
        self.candidate_revision
    }
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
    pub fn raw(&self) -> &Candidate {
        &self.raw
    }
    /// Space and Enter must both use this exact candidate.
    pub fn preferred(&self) -> &Candidate {
        self.candidates.first().unwrap_or(&self.raw)
    }
}

/// Opaque, one-shot press-to-release handle. A later snapshot cannot change its mapping.
pub struct PressLock {
    scope: Scope,
    candidate_revision: u64,
    candidate: Candidate,
}

/// Bounded context never exposes text for restricted fields.
struct CursorContext {
    before: String,
    after: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    PendingCommit,
    HostWrite,
    Retryable,
    OutcomeUnknown,
    Acked,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    StaleScope,
    StaleRevision,
    InvalidCandidate,
    InvalidRange,
    InvalidState,
    PrivacyDenied,
    Busy,
    CounterExhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteResult {
    Applied,
    /// Only use when the host guarantees that no mutation occurred.
    NotApplied,
    /// Timeout, partial write, lost reply, or any ambiguous outcome.
    OutcomeUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteToken {
    pub session_id: SessionId,
    pub transaction_id: u64,
    pub attempt: u64,
}

/// No Clone: one returned action authorizes one host attempt, never automatic replay.
pub struct HostWrite {
    pub token: WriteToken,
    pub scope: Scope,
    pub candidate_revision: u64,
    pub candidate_id: CandidateId,
    pub consume_range: Range<usize>,
    pub replace_anchor: ReplaceAnchor,
    text: String,
}
impl HostWrite {
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Preview does not write to an editor or clipboard. Copy requires an explicit user action.
pub struct Preview {
    text: String,
}
impl Preview {
    pub fn text(&self) -> &str {
        &self.text
    }
}

pub enum Dispatch {
    Write(HostWrite),
    Preview(Preview),
}

/// Ephemeral, one-shot learning authorization, minted only for a confirmed current-scope write.
/// A host must recheck its current privacy policy before persisting; never queue across focus changes.
pub struct LearningSample {
    pub scope: Scope,
    pub candidate_id: CandidateId,
    text: String,
}
impl LearningSample {
    pub fn text(&self) -> &str {
        &self.text
    }
}

struct Transaction {
    id: u64,
    scope: Scope,
    candidate_revision: u64,
    candidate: Candidate,
    anchor: ReplaceAnchor,
    attempt: u64,
}

/// One instance per IME session; session IDs must not be reused during delayed host callbacks.
/// The host owns editor identity, actual document validation, thread dispatch and storage policy.
pub struct ImeTransaction {
    scope: Scope,
    policy: PrivacyPolicy,
    target: Target,
    anchor: ReplaceAnchor,
    context: Option<CursorContext>,
    composition_len: usize,
    snapshot: Option<CandidateSnapshot>,
    next_revision: u64,
    next_transaction: u64,
    phase: Phase,
    transaction: Option<Transaction>,
    learning: Option<LearningSample>,
}

impl ImeTransaction {
    pub const MAX_CONTEXT_CHARS: usize = 128;

    pub fn new(session_id: SessionId) -> Self {
        let scope = Scope {
            session_id,
            editor_generation: 0,
            context_revision: 0,
        };
        Self {
            scope,
            policy: PrivacyPolicy {
                field: FieldKind::Unknown,
                allow_personalization: false,
            },
            target: Target::Uncertain,
            anchor: ReplaceAnchor {
                scope,
                start: 0,
                end: 0,
            },
            context: None,
            composition_len: 0,
            snapshot: None,
            next_revision: 0,
            next_transaction: 0,
            phase: Phase::Idle,
            transaction: None,
            learning: None,
        }
    }

    /// Drain synchronously after ack, before any new editor event. Never contains restricted text.
    pub fn take_learning(&mut self) -> Option<LearningSample> {
        self.learning.take()
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn policy(&self) -> PrivacyPolicy {
        self.policy
    }
    pub fn replace_anchor(&self) -> ReplaceAnchor {
        self.anchor
    }
    pub fn snapshot(&self) -> Option<&CandidateSnapshot> {
        self.snapshot.as_ref()
    }
    pub fn context(&self) -> Option<(&str, &str)> {
        self.context
            .as_ref()
            .map(|c| (c.before.as_str(), c.after.as_str()))
    }

    fn invalidate(&mut self) {
        self.learning = None;
        self.snapshot = None;
        self.context = None;
        self.composition_len = 0;
        // An in-flight/unknown write survives invalidation as a barrier, not as a valid anchor.
        if !matches!(self.phase, Phase::HostWrite | Phase::OutcomeUnknown) {
            self.transaction = None;
            self.phase = Phase::Cancelled;
        }
    }

    /// Call on focus/field-policy changes, blur, clear, or editor replacement (even same field ID).
    pub fn enter_editor(&mut self, policy: PrivacyPolicy, target: Target) -> Result<Scope, Error> {
        let generation = self
            .scope
            .editor_generation
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.invalidate();
        self.scope.editor_generation = generation;
        self.scope.context_revision = 0;
        self.policy = policy;
        self.target = target;
        self.anchor = ReplaceAnchor {
            scope: self.scope,
            start: 0,
            end: 0,
        };
        Ok(self.scope)
    }

    /// Refresh on every input, backspace, cursor/selection move and surrounding-text change.
    /// `before` and `after` must be read only after checking `policy().permits(Context)`.
    /// Empty context is allowed for raw/local input. Old anchors and suggestions die immediately.
    pub fn refresh(
        &mut self,
        selection: Range<usize>,
        composition: &str,
        before: &str,
        after: &str,
    ) -> Result<Scope, Error> {
        if selection.start > selection.end {
            return Err(Error::InvalidRange);
        }
        if !self.policy.permits(DataUse::Context) && (!before.is_empty() || !after.is_empty()) {
            return Err(Error::PrivacyDenied);
        }
        let revision = self
            .scope
            .context_revision
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.invalidate();
        self.scope.context_revision = revision;
        self.anchor = ReplaceAnchor {
            scope: self.scope,
            start: selection.start,
            end: selection.end,
        };
        self.composition_len = composition.chars().count();
        if self.policy.permits(DataUse::Context) {
            let mut tail: Vec<char> = before.chars().rev().take(Self::MAX_CONTEXT_CHARS).collect();
            tail.reverse();
            self.context = Some(CursorContext {
                before: tail.into_iter().collect(),
                after: after.chars().take(Self::MAX_CONTEXT_CHARS).collect(),
            });
        }
        // Raw is always available, including original pinyin and original ASR transcription.
        self.publish_raw(composition)?;
        Ok(self.scope)
    }

    fn publish_raw(&mut self, raw: &str) -> Result<(), Error> {
        let revision = self
            .next_revision
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.next_revision = revision;
        self.snapshot = Some(CandidateSnapshot {
            scope: self.scope,
            candidate_revision: revision,
            candidates: Vec::new(),
            raw: Candidate::new(CandidateId(0), raw.to_owned(), 0..self.composition_len),
        });
        Ok(())
    }

    /// Request tokens are the scope captured BEFORE starting async work. Never retag old results.
    /// Revisions must be globally increasing within this session (including raw snapshots).
    pub fn publish(
        &mut self,
        scope: Scope,
        candidate_revision: u64,
        source: CandidateSource,
        candidates: Vec<Candidate>,
    ) -> Result<(), Error> {
        if scope != self.scope {
            return Err(Error::StaleScope);
        }
        let usage = match source {
            CandidateSource::Local => DataUse::LocalCandidates,
            CandidateSource::Cloud => DataUse::CloudCandidates,
        };
        if !self.policy.permits(usage) {
            return Err(Error::PrivacyDenied);
        }
        if candidate_revision <= self.next_revision {
            return Err(Error::StaleRevision);
        }
        let mut ids = HashSet::new();
        for c in &candidates {
            if c.id == CandidateId(0) || !ids.insert(c.id) {
                return Err(Error::InvalidCandidate);
            }
            if c.consume_range.start != 0
                || c.consume_range.end == 0
                || c.consume_range.end > self.composition_len
            {
                return Err(Error::InvalidRange);
            }
        }
        let raw = self.snapshot.as_ref().ok_or(Error::StaleScope)?.raw.clone();
        self.next_revision = candidate_revision;
        self.snapshot = Some(CandidateSnapshot {
            scope,
            candidate_revision,
            candidates,
            raw,
        });
        Ok(())
    }

    /// Call on pointer-down with the revision that was actually rendered.
    pub fn press(&self, revision: u64, id: CandidateId) -> Result<PressLock, Error> {
        let snapshot = self.snapshot.as_ref().ok_or(Error::StaleScope)?;
        if revision != snapshot.candidate_revision {
            return Err(Error::StaleRevision);
        }
        let c = if id == CandidateId(0) {
            Some(&snapshot.raw)
        } else {
            snapshot.candidates.iter().find(|c| c.id == id)
        };
        Ok(PressLock {
            scope: self.scope,
            candidate_revision: revision,
            candidate: c.ok_or(Error::InvalidCandidate)?.clone(),
        })
    }

    /// Space and Enter use the displayed revision; never silently choose a newer preferred item.
    pub fn preferred_press(&self, displayed_revision: u64) -> Result<PressLock, Error> {
        let snapshot = self.snapshot.as_ref().ok_or(Error::StaleScope)?;
        self.press(displayed_revision, snapshot.preferred().id)
    }

    /// Pointer-up consumes the lock; pointer cancellation simply drops it.
    pub fn pending_commit(&mut self, lock: PressLock) -> Result<(), Error> {
        if lock.scope != self.scope || self.snapshot.is_none() {
            return Err(Error::StaleScope);
        }
        if matches!(
            self.phase,
            Phase::PendingCommit | Phase::HostWrite | Phase::Retryable | Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        if lock.candidate.consume_range.end == 0 {
            return Err(Error::InvalidRange);
        }
        let id = self
            .next_transaction
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.next_transaction = id;
        self.learning = None;
        self.transaction = Some(Transaction {
            id,
            scope: lock.scope,
            candidate_revision: lock.candidate_revision,
            candidate: lock.candidate,
            anchor: self.anchor,
            attempt: 0,
        });
        self.phase = Phase::PendingCommit;
        Ok(())
    }

    /// Host passes freshly revalidated scope/anchor and target certainty immediately before write.
    /// If identity cannot be proven, return preview only; never paste into a guessed target.
    pub fn host_write(
        &mut self,
        scope: Scope,
        anchor: ReplaceAnchor,
        target: Target,
    ) -> Result<Dispatch, Error> {
        if !matches!(self.phase, Phase::PendingCommit | Phase::Retryable) {
            return Err(Error::InvalidState);
        }
        let tx = self.transaction.as_mut().ok_or(Error::InvalidState)?;
        if scope != self.scope || scope != tx.scope || anchor != tx.anchor {
            return Err(Error::StaleScope);
        }
        if target == Target::Uncertain || self.target == Target::Uncertain {
            let text = tx.candidate.text.clone();
            self.transaction = None;
            self.phase = Phase::Cancelled;
            return Ok(Dispatch::Preview(Preview { text }));
        }
        tx.attempt = tx.attempt.checked_add(1).ok_or(Error::CounterExhausted)?;
        self.phase = Phase::HostWrite;
        Ok(Dispatch::Write(HostWrite {
            token: WriteToken {
                session_id: scope.session_id,
                transaction_id: tx.id,
                attempt: tx.attempt,
            },
            scope,
            candidate_revision: tx.candidate_revision,
            candidate_id: tx.candidate.id,
            consume_range: tx.candidate.consume_range.clone(),
            replace_anchor: tx.anchor,
            text: tx.candidate.text.clone(),
        }))
    }

    /// Acknowledgments are correlated to the exact attempt, including after a focus change.
    /// Returns the consumed prefix ONLY after Applied in the still-current scope.
    pub fn ack(
        &mut self,
        token: WriteToken,
        result: WriteResult,
    ) -> Result<Option<Range<usize>>, Error> {
        if self.phase != Phase::HostWrite {
            return Err(Error::InvalidState);
        }
        let tx = self.transaction.as_ref().ok_or(Error::InvalidState)?;
        if token
            != (WriteToken {
                session_id: tx.scope.session_id,
                transaction_id: tx.id,
                attempt: tx.attempt,
            })
        {
            return Err(Error::StaleRevision);
        }
        let current = tx.scope == self.scope;
        let same_editor = tx.scope.editor_generation == self.scope.editor_generation;
        match result {
            WriteResult::Applied => {
                let consumed = current.then(|| tx.candidate.consume_range.clone());
                if current
                    && self.policy.permits(DataUse::Learning)
                    && tx.candidate.id != CandidateId(0)
                {
                    self.learning = Some(LearningSample {
                        scope: tx.scope,
                        candidate_id: tx.candidate.id,
                        text: tx.candidate.text.clone(),
                    });
                }
                self.transaction = None;
                self.phase = Phase::Acked;
                // Even when typing/cursor moved during write, require host read-back/rebase in
                // that editor before another commit; otherwise an old prefix could be duplicated.
                // A different editor's composition is unrelated and must remain untouched.
                if same_editor {
                    self.snapshot = None;
                    self.context = None;
                    // Exhaustion fails closed: no snapshot can be used to commit again.
                    self.scope.context_revision = self.scope.context_revision.saturating_add(1);
                }
                Ok(consumed)
            }
            WriteResult::NotApplied => {
                if current {
                    self.phase = Phase::Retryable;
                } else {
                    self.transaction = None;
                    self.phase = Phase::Cancelled;
                }
                Ok(None)
            }
            WriteResult::OutcomeUnknown => {
                self.phase = Phase::OutcomeUnknown;
                Ok(None)
            }
        }
    }

    /// Cancellation cannot retract a dispatched write. Keep its ack/unknown barrier intact.
    pub fn cancel(&mut self) -> Result<(), Error> {
        if matches!(self.phase, Phase::HostWrite | Phase::OutcomeUnknown) {
            return Err(Error::Busy);
        }
        self.invalidate();
        self.scope.context_revision = self
            .scope
            .context_revision
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.phase = Phase::Cancelled;
        Ok(())
    }

    /// Only after host read-back/user reconciliation AND all outstanding operations have quiesced.
    /// This never retries. Start a fresh editor generation and reread actual document state.
    pub fn reconcile_unknown(
        &mut self,
        policy: PrivacyPolicy,
        target: Target,
    ) -> Result<Scope, Error> {
        if self.phase != Phase::OutcomeUnknown {
            return Err(Error::InvalidState);
        }
        self.scope
            .editor_generation
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        self.phase = Phase::Cancelled;
        self.transaction = None;
        self.enter_editor(policy, target)
    }
}

#[cfg(test)]
mod tests;
