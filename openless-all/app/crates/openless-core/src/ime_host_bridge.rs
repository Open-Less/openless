//! Single-writer Android JNI / HarmonyOS N-API controller. No native binding or runtime here.
//! Only HostExecutor can execute writes; wire events never contain executable write actions.
use crate::{
    ime_asr as asr, ime_learning as learning, ime_mixed::MixedInput, ime_reranker as rerank,
    ime_touch_tolerance as touch, ime_transaction as tx,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// All cross-bridge u64 identities are canonical DECIMAL STRINGS, never JS numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(pub u64);
impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.to_string())
    }
}
impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.is_empty()
            || s.len() > 20
            || !s.bytes().all(|b| b.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return Err(serde::de::Error::custom("invalid decimal ID"));
        }
        s.parse()
            .map(Self)
            .map_err(|_| serde::de::Error::custom("ID overflow"))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub session: Id,
    pub generation: Id,
    pub revision: Id,
}
impl From<tx::Scope> for Scope {
    fn from(s: tx::Scope) -> Self {
        Self {
            session: Id(s.session_id.0),
            generation: Id(s.editor_generation),
            revision: Id(s.context_revision),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteToken {
    pub session: Id,
    pub transaction: Id,
    pub attempt: Id,
}
impl From<tx::WriteToken> for WriteToken {
    fn from(t: tx::WriteToken) -> Self {
        Self {
            session: Id(t.session_id.0),
            transaction: Id(t.transaction_id),
            attempt: Id(t.attempt),
        }
    }
}
impl From<WriteToken> for tx::WriteToken {
    fn from(t: WriteToken) -> Self {
        Self {
            session_id: tx::SessionId(t.session.0),
            transaction_id: t.transaction.0,
            attempt: t.attempt.0,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningId {
    pub replica: String,
    pub sequence: Id,
}
impl From<learning::EventId> for LearningId {
    fn from(id: learning::EventId) -> Self {
        Self {
            replica: id.replica.to_string(),
            sequence: Id(id.sequence),
        }
    }
}
impl LearningId {
    fn parse(&self) -> Result<learning::EventId, Error> {
        if self.replica.is_empty()
            || self.replica.len() > 39
            || !self.replica.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(Error::InvalidInput);
        }
        let value: u128 = self.replica.parse().map_err(|_| Error::InvalidInput)?;
        if value == 0 || value.to_string() != self.replica || self.sequence.0 == 0 {
            return Err(Error::InvalidInput);
        }
        Ok(learning::EventId {
            replica: value,
            sequence: self.sequence.0,
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LearningIntent {
    FrequentWord,
    PersonalCorrection { original: String },
    Association { previous: String },
}
impl LearningIntent {
    fn convert(self) -> Result<learning::Semantics, Error> {
        match self {
            Self::FrequentWord => Ok(learning::Semantics::FrequentWord),
            Self::PersonalCorrection { original } if short_text(&original, 128) => {
                Ok(learning::Semantics::PersonalCorrection { original })
            }
            Self::Association { previous } if short_text(&previous, 128) => {
                Ok(learning::Semantics::Association { previous })
            }
            _ => Err(Error::InvalidInput),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub id: Id,
    pub text: String,
    pub consume_end: u32,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub segment: u32,
    pub text: String,
}
/// Explicit generator facts for reranking. New command only; old PublishCandidates is unchanged.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RerankCandidateWire {
    pub id: Id,
    pub text: String,
    pub origin: rerank::Origin,
    #[serde(default)]
    pub raw_fidelity: bool,
    #[serde(default)]
    pub context_match: bool,
    #[serde(default)]
    pub lexicon_hit: bool,
}
#[derive(Serialize, Deserialize)]
pub struct RankedWire {
    pub id: Id,
    pub text: String,
    pub origin: rerank::Origin,
    pub score: i64,
    pub rejected: bool,
    pub features: Vec<rerank::FeatureContribution>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub version: u32,
    pub request: Id,
    pub command: Command,
}
/// Text-bearing wire types intentionally have no Debug. Do not log command/response JSON.
#[derive(Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    EnterEditor {
        editor: Id,
        field: tx::FieldKind,
        allow_learning: bool,
        target: tx::Target,
    },
    RefreshContext {
        document_revision: Id,
        selection: Span,
        composition: String,
        before: String,
        after: String,
    },
    InputText {
        text: String,
    },
    Cancel,
    ReserveCandidates {
        source: tx::CandidateSource,
    },
    PublishCandidates {
        ticket: Id,
        candidates: Vec<Candidate>,
        raw_preferred: bool,
    },
    PublishMixed {
        ticket: Id,
        id: Id,
        consume_end: u32,
        edits: Vec<Edit>,
    },
    TouchSuggest {
        segment: u32,
        lexicon: Vec<String>,
        max_edits: u8,
        max_branches: u16,
        max_candidates: u8,
    },
    /// One-shot rerank ticket. External model work MUST run outside the actor; scores return
    /// later through `rerank_scores`. Omitting scores runs only the deterministic baseline.
    ReserveRerank {
        input: String,
        candidates: Vec<RerankCandidateWire>,
        #[serde(default)]
        context: Option<String>,
    },
    RerankScores {
        ticket: Id,
        #[serde(default)]
        scores: Option<Vec<i32>>,
    },
    /// Capture only when the displayed preferred candidate is a non-raw correction and the
    /// user explicitly chose raw (ID 0). It is committed automatically after the raw Applied ack.
    CaptureRejection {
        revision: Id,
        chosen: Id,
    },
    ForgetRejection {
        input: String,
        correction: String,
    },
    ClearRejections,
    RejectionStats,
    Press {
        revision: Id,
        candidate: Option<Id>,
    },
    CommitPress {
        press: Id,
        learning: Option<LearningIntent>,
    },
    LockAndCommit {
        revision: Id,
        candidate: Option<Id>,
        learning: Option<LearningIntent>,
    },
    AckHostWrite {
        token: WriteToken,
        outcome: tx::WriteResult,
    },
    ReconcileUnknown {
        token: WriteToken,
        evidence: tx::RecoveryEvidence,
    },
    BeginAsr {
        sample_rate: u32,
        max_samples: u32,
        access: asr::Access,
    },
    PushAudio {
        recording: Id,
        samples: Vec<i16>,
    },
    StartAsr {
        recording: Id,
        access: asr::Access,
    },
    DispatchAsr {
        recording: Id,
        attempt: Id,
        access: asr::Access,
    },
    AsrResult {
        recording: Id,
        attempt: Id,
        access: asr::Access,
        final_text: Option<String>,
    },
    CancelAsr,
    PauseLearning {
        class: learning::Class,
        paused: bool,
    },
    UndoLearning {
        id: LearningId,
    },
    DeleteLearning {
        class: learning::Class,
        context: Option<String>,
        word: String,
    },
    DeleteAllLearning,
    ExportLearning,
    MergeLearning {
        json: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Wire,
    Version,
    Replay,
    Limit,
    StaleHandle,
    InvalidState,
    InvalidInput,
    PrivacyDenied,
    StaleScope,
    StaleRevision,
    Busy,
    Executor,
    ComposingRegion,
    CounterExhausted,
    Learning,
    Asr,
}
impl From<tx::Error> for Error {
    fn from(e: tx::Error) -> Self {
        match e {
            tx::Error::StaleScope => Self::StaleScope,
            tx::Error::StaleRevision => Self::StaleRevision,
            tx::Error::PrivacyDenied => Self::PrivacyDenied,
            tx::Error::Busy => Self::Busy,
            tx::Error::CounterExhausted => Self::CounterExhausted,
            tx::Error::InvalidState => Self::InvalidState,
            _ => Self::InvalidInput,
        }
    }
}
impl From<rerank::Error> for Error {
    fn from(e: rerank::Error) -> Self {
        match e {
            rerank::Error::PrivacyDenied => Self::PrivacyDenied,
            rerank::Error::Busy => Self::Busy,
            rerank::Error::StaleScope => Self::StaleScope,
            rerank::Error::Limit => Self::Limit,
            rerank::Error::CounterExhausted => Self::CounterExhausted,
            _ => Self::InvalidInput,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: Id,
    pub raw: Candidate,
    pub candidates: Vec<Candidate>,
    pub preferred: Id,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    State {
        scope: Scope,
        phase: tx::Phase,
        snapshot: Option<Snapshot>,
    },
    Rejected {
        code: Error,
    },
    Ticket {
        ticket: Id,
        scope: Scope,
        revision: Id,
    },
    PressLocked {
        press: Id,
    },
    WriteDispatched {
        token: WriteToken,
    },
    Acked {
        token: WriteToken,
        outcome: tx::WriteResult,
        consumed: Option<Span>,
    },
    ReadBackRequired,
    Preview {
        text: String,
    },
    AsrRecording {
        recording: Id,
    },
    AsrQueued {
        recording: Id,
        attempt: Id,
        backend: asr::Backend,
    },
    AsrDispatched {
        recording: Id,
        attempt: Id,
        backend: asr::Backend,
    },
    AsrCompleted {
        recording: Id,
    },
    AsrFailed {
        recording: Id,
    },
    Learned {
        id: LearningId,
    },
    LearningRejected,
    LearningExport {
        json: String,
    },
    RerankQueued {
        ticket: Id,
        scope: Scope,
        external_allowed: bool,
    },
    RerankReady {
        ticket: Id,
        ranked: Vec<RankedWire>,
        external: rerank::ExternalStatus,
        raw_preserved: bool,
    },
    RejectionCaptured,
    RejectionRecorded {
        count: u32,
    },
    RejectionRejected {
        code: Error,
    },
    RejectionForgotten {
        removed: bool,
    },
    RejectionsCleared,
    RejectionStats {
        pairs: u32,
    },
}
#[derive(Serialize, Deserialize)]
pub struct Response {
    pub version: u32,
    pub request: Id,
    pub events: Vec<Event>,
}

/// Captured independently from the CURRENT OS client by inspect(), not echoed from Core.
/// document_revision must change on external document edits, including unchanged selections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostState {
    pub editor: Id,
    pub document_revision: Id,
    pub selection: Span,
    pub field: tx::FieldKind,
    pub verified: bool,
    pub composing_region: bool,
}
pub enum HostOutcome {
    Pending,
    Immediate(tx::WriteResult),
}
/// Exactly one executor per bridge. Both inspect and final compare/write must run on the
/// serialized editor thread. write_once MUST compare expected to actual state AGAIN immediately
/// before OS mutation; mismatches guarantee NotApplied. An unverifiable/partial OS result is
/// OutcomeUnknown, never a second write. Core cannot force a dishonest native adapter to comply.
pub trait HostExecutor {
    /// Called after every actor command, before the next native dispatch. Queued actions MUST
    /// also match this scope at their final guard, even if editor/document identity is unchanged.
    /// Already-issued OS calls cannot be retracted and retain the normal ack/unknown barrier.
    /// None revokes all queued grants, including failed refresh at counter exhaustion.
    fn bind_scope(&mut self, scope: Option<Scope>);
    fn inspect(&mut self) -> Result<HostState, Error>;
    fn write_once(&mut self, expected: HostState, write: tx::HostWrite) -> HostOutcome;
    /// ONLY enqueue once into an INDEPENDENT execution domain and return immediately.
    /// Never run/wait for network, ASR, model loading, audio processing or long tasks here.
    /// The external worker final-checks scope/editor/privacy/permission before handing out PCM,
    /// then queues a ticketed AsrResult back to the actor; it never holds/mutates actor state.
    fn enqueue_asr(&mut self, recording: Id, expected: HostState, attempt: asr::AsrAttempt);
    /// Nonblocking read of a native latch: writes drained AND readback/confirmation completed
    /// in the external editor execution domain. Never wait/drain a task on the actor thread.
    /// A JSON assertion alone must not open the unknown-result barrier.
    fn recovery_ready(&mut self, token: WriteToken, evidence: tx::RecoveryEvidence) -> bool;
    /// Nonblocking cancellation signal. Do not join/wait for external workers under actor state.
    fn cancel_asr(&mut self, recording: Id);
}
struct Speech {
    id: Id,
    recording: asr::AsrRecording,
    queued: Option<asr::AsrAttempt>,
    dispatched: Option<asr::AttemptToken>,
}
struct RerankTicket {
    scope: tx::Scope,
    input: String,
    context: Option<String>,
    candidates: Vec<rerank::RerankCandidate>,
}
/// A synchronous actor reducer: sole mutable owner, no public transaction/learning/ASR escape
/// hatches, no runtime, locks or host tasks. JNI/N-API must queue all calls on ONE actor/thread.
/// request IDs must increase across all producers; the actor-facing transport assigns them.
struct Controller {
    transaction: tx::ImeTransaction,
    learning: learning::LearningStore,
    editor: Option<Id>,
    document_revision: Id,
    composition: String,
    tickets: BTreeMap<Id, tx::CandidateRequest>,
    presses: BTreeMap<Id, tx::PressLock>,
    speech: Option<Speech>,
    pending_learning: Option<learning::Semantics>,
    active_write: Option<(tx::Scope, tx::CandidateId)>,
    rejection: rerank::RejectionMemory,
    pending_rejection: Option<rerank::RejectionCapture>,
    rerank_tickets: BTreeMap<Id, RerankTicket>,
    rerank_weights: rerank::Weights,
    next_handle: u64,
    last_request: u64,
}
/// Owns exactly ONE executor and one private reducer. No mutable subsystem or executor getter.
/// Native adapters serialize all producers before calling handle/handle_json; &mut is the
/// single-writer boundary. No thread/runtime is hidden behind this synchronous actor.
pub struct HostBridge<E: HostExecutor> {
    controller: Controller,
    executor: E,
}
impl<E: HostExecutor> HostBridge<E> {
    pub const VERSION: u32 = 1;
    pub const MAX_FRAME_BYTES: usize = Controller::MAX_FRAME_BYTES;
    pub fn new(session: Id, dataset: u128, replica: u128, mut executor: E) -> Result<Self, Error> {
        let controller = Controller::new(session, dataset, replica)?;
        executor.bind_scope(None);
        Ok(Self {
            controller,
            executor,
        })
    }
    pub fn handle(&mut self, envelope: Envelope) -> Response {
        let response = self.controller.handle(envelope, &mut self.executor);
        self.bind_executor_scope();
        response
    }
    /// Registry destruction barrier: drop opaque handles, signal external cancellation and
    /// revoke queued grants. Already-issued native writes must be drained by the adapter.
    pub fn shutdown(&mut self) {
        self.controller.expire(&mut self.executor);
        self.controller.composition.clear();
        self.executor.bind_scope(None);
    }
    pub fn handle_json(&mut self, frame: &str) -> String {
        let response = self.controller.handle_json(frame, &mut self.executor);
        self.bind_executor_scope();
        response
    }
    fn bind_executor_scope(&mut self) {
        let scope = self
            .controller
            .transaction
            .snapshot()
            .map(|_| self.controller.transaction.scope().into());
        self.executor.bind_scope(scope);
    }
}
impl Controller {
    pub const VERSION: u32 = 1;
    pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
    pub const MAX_HANDLES: usize = 32;
    pub fn new(session: Id, dataset: u128, replica: u128) -> Result<Self, Error> {
        if session.0 == 0 {
            return Err(Error::InvalidInput);
        }
        Ok(Self {
            transaction: tx::ImeTransaction::new(tx::SessionId(session.0)),
            learning: learning::LearningStore::new(dataset, replica)
                .map_err(|_| Error::Learning)?,
            editor: None,
            document_revision: Id(0),
            composition: String::new(),
            tickets: BTreeMap::new(),
            presses: BTreeMap::new(),
            speech: None,
            pending_learning: None,
            active_write: None,
            rejection: rerank::RejectionMemory::new(dataset).map_err(|_| Error::InvalidInput)?,
            pending_rejection: None,
            rerank_tickets: BTreeMap::new(),
            rerank_weights: rerank::Weights::default(),
            next_handle: 0,
            last_request: 0,
        })
    }
    pub fn handle_json(&mut self, frame: &str, host: &mut impl HostExecutor) -> String {
        let response = if frame.len() > Self::MAX_FRAME_BYTES {
            self.malformed(host);
            self.rejected(Id(0), Error::Limit)
        } else {
            match serde_json::from_str::<Envelope>(frame) {
                Ok(envelope) => self.handle(envelope, host),
                Err(_) => {
                    self.malformed(host);
                    self.rejected(Id(0), Error::Wire)
                }
            }
        };
        serde_json::to_string(&response).expect("wire response has no fallible serializers")
    }
    pub fn handle(&mut self, envelope: Envelope, host: &mut impl HostExecutor) -> Response {
        if envelope.version != Self::VERSION {
            self.malformed(host);
            return self.rejected(envelope.request, Error::Version);
        }
        if envelope.request.0 <= self.last_request {
            return self.rejected(envelope.request, Error::Replay);
        }
        self.last_request = envelope.request.0;
        let mut events = Vec::new();
        if let Err(code) = self.apply(envelope.command, host, &mut events) {
            events.push(Event::Rejected { code });
        }
        events.push(self.state());
        Response {
            version: Self::VERSION,
            request: envelope.request,
            events,
        }
    }
    fn rejected(&self, request: Id, code: Error) -> Response {
        Response {
            version: Self::VERSION,
            request,
            events: vec![Event::Rejected { code }, self.state()],
        }
    }
    fn state(&self) -> Event {
        let candidate = |c: &tx::Candidate| Candidate {
            id: Id(c.id().0),
            text: c.text().to_owned(),
            consume_end: c.consume_range().end as u32,
        };
        Event::State {
            scope: self.transaction.scope().into(),
            phase: self.transaction.phase(),
            snapshot: self.transaction.snapshot().map(|s| Snapshot {
                revision: Id(s.candidate_revision()),
                raw: candidate(s.raw()),
                candidates: s.candidates().iter().map(candidate).collect(),
                preferred: Id(s.preferred().id().0),
            }),
        }
    }
    fn handle_id(&mut self) -> Result<Id, Error> {
        self.next_handle = self
            .next_handle
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        Ok(Id(self.next_handle))
    }
    fn cancel_speech(&mut self, host: &mut impl HostExecutor) {
        if let Some(mut speech) = self.speech.take() {
            speech.recording.cancel();
            host.cancel_asr(speech.id);
        }
    }
    fn expire(&mut self, host: &mut impl HostExecutor) {
        self.tickets.clear();
        self.presses.clear();
        self.rerank_tickets.clear();
        self.pending_rejection = None;
        self.cancel_speech(host);
        self.pending_learning = None;
    }
    fn malformed(&mut self, host: &mut impl HostExecutor) {
        self.expire(host);
        self.composition.clear();
        // Event payload cannot be trusted: revoke local authorization, preserving write barriers.
        let _ = self.transaction.refresh(1..0, "", "", "");
    }
    fn apply(
        &mut self,
        command: Command,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        match command {
            Command::EnterEditor {
                editor,
                field,
                allow_learning,
                target,
            } => {
                self.expire(host);
                self.composition.clear();
                self.editor = None;
                if let Err(error) = self.transaction.enter_editor(
                    tx::PrivacyPolicy {
                        field,
                        allow_personalization: allow_learning,
                    },
                    target,
                ) {
                    self.malformed(host);
                    return Err(error.into());
                }
                if editor.0 == 0 {
                    return Err(Error::InvalidInput);
                }
                self.editor = Some(editor);
                self.document_revision = Id(0);
            }
            Command::RefreshContext {
                document_revision,
                selection,
                composition,
                before,
                after,
            } => {
                self.expire(host);
                self.composition.clear();
                if !short_text(&composition, 4096)
                    || !short_text(&before, 128)
                    || !short_text(&after, 128)
                {
                    self.malformed(host);
                    return Err(Error::Limit);
                }
                self.transaction.refresh(
                    selection.start as usize..selection.end as usize,
                    &composition,
                    &before,
                    &after,
                )?;
                self.composition = composition;
                self.document_revision = document_revision;
            }
            Command::InputText { text } => {
                self.expire(host);
                if self.transaction.snapshot().is_none() {
                    return Err(Error::StaleScope);
                }
                let anchor = self.transaction.replace_anchor();
                let (before, after) = self
                    .transaction
                    .context()
                    .map(|(b, a)| (b.to_owned(), a.to_owned()))
                    .unwrap_or_default();
                if !short_text(&text, 4096)
                    || self.composition.chars().count() + text.chars().count() > 4096
                {
                    self.malformed(host);
                    return Err(Error::Limit);
                }
                self.composition.push_str(&text);
                self.transaction.refresh(
                    anchor.start..anchor.end,
                    &self.composition,
                    &before,
                    &after,
                )?;
            }
            Command::Cancel => {
                self.expire(host);
                self.composition.clear();
                if let Err(error) = self.transaction.cancel() {
                    let _ = self.transaction.refresh(1..0, "", "", "");
                    return Err(error.into());
                }
            }
            Command::ReserveCandidates { source } => {
                self.pending_rejection = None;
                self.rerank_tickets.clear();
                if self.tickets.len() == Self::MAX_HANDLES {
                    return Err(Error::Limit);
                }
                let id = self.handle_id()?;
                let ticket = self.transaction.reserve_candidates(source)?;
                events.push(Event::Ticket {
                    ticket: id,
                    scope: ticket.scope().into(),
                    revision: Id(ticket.candidate_revision()),
                });
                self.tickets.insert(id, ticket);
            }
            Command::PublishCandidates {
                ticket,
                candidates,
                raw_preferred,
            } => {
                self.pending_rejection = None;
                self.rerank_tickets.clear();
                let request = self.tickets.remove(&ticket).ok_or(Error::StaleHandle)?;
                if candidates.len() > 32 {
                    return Err(Error::Limit);
                }
                let raw = self
                    .transaction
                    .snapshot()
                    .ok_or(Error::StaleScope)?
                    .raw()
                    .text();
                let input = MixedInput::new(raw).map_err(|_| Error::Limit)?;
                let mut output = Vec::new();
                for c in candidates {
                    if !short_text(&c.text, 4096)
                        || !input.is_consume_boundary(c.consume_end as usize)
                    {
                        return Err(Error::InvalidInput);
                    }
                    output.push(tx::Candidate::new(
                        tx::CandidateId(c.id.0),
                        c.text,
                        0..c.consume_end as usize,
                    ));
                }
                if raw_preferred {
                    self.transaction.publish_raw_preferred(request, output)?;
                } else {
                    self.transaction.publish(request, output)?;
                }
            }
            Command::PublishMixed {
                ticket,
                id,
                consume_end,
                edits,
            } => {
                self.pending_rejection = None;
                self.rerank_tickets.clear();
                let request = self.tickets.remove(&ticket).ok_or(Error::StaleHandle)?;
                if edits.len() > 4096 {
                    return Err(Error::Limit);
                }
                let input = MixedInput::new(
                    self.transaction
                        .snapshot()
                        .ok_or(Error::StaleScope)?
                        .raw()
                        .text(),
                )
                .map_err(|_| Error::Limit)?;
                let edits: Vec<_> = edits
                    .iter()
                    .map(|e| (e.segment as usize, e.text.as_str()))
                    .collect();
                let candidate = input
                    .candidate(tx::CandidateId(id.0), consume_end as usize, &edits)
                    .map_err(|_| Error::InvalidInput)?;
                self.transaction.publish(request, vec![candidate])?;
            }
            Command::TouchSuggest {
                segment,
                lexicon,
                max_edits,
                max_branches,
                max_candidates,
            } => {
                self.pending_rejection = None;
                self.rerank_tickets.clear();
                if lexicon.len() > 2048 {
                    return Err(Error::Limit);
                }
                let request = self
                    .transaction
                    .reserve_candidates(tx::CandidateSource::Local)?;
                let input = MixedInput::new(
                    self.transaction
                        .snapshot()
                        .ok_or(Error::StaleScope)?
                        .raw()
                        .text(),
                )
                .map_err(|_| Error::Limit)?;
                let lexicon: Vec<_> = lexicon.iter().map(String::as_str).collect();
                let result = touch::suggest(
                    &input,
                    segment as usize,
                    &lexicon,
                    touch::Limits {
                        max_edits: max_edits as usize,
                        max_branches: max_branches as usize,
                        max_candidates: max_candidates as usize,
                    },
                )
                .map_err(|_| Error::InvalidInput)?;
                result
                    .publish(&mut self.transaction, request, tx::CandidateId(1))
                    .map_err(|_| Error::InvalidState)?;
            }
            Command::ReserveRerank {
                input,
                candidates,
                context,
            } => {
                self.pending_rejection = None;
                if matches!(
                    self.transaction.phase(),
                    tx::Phase::PendingCommit
                        | tx::Phase::HostWrite
                        | tx::Phase::Retryable
                        | tx::Phase::OutcomeUnknown
                ) {
                    return Err(Error::Busy);
                }
                if input.is_empty()
                    || input.chars().take(4097).count() > 4096
                    || candidates.is_empty()
                    || candidates.len() > 32
                {
                    return Err(Error::InvalidInput);
                }
                if let Some(context) = &context {
                    if !short_text(context, 128) {
                        return Err(Error::Limit);
                    }
                    if !self.transaction.policy().permits(tx::DataUse::Context) {
                        return Err(Error::PrivacyDenied);
                    }
                }
                let raw = self
                    .transaction
                    .snapshot()
                    .ok_or(Error::StaleScope)?
                    .raw()
                    .text();
                if raw != input {
                    return Err(Error::StaleScope);
                }
                let mut list = Vec::with_capacity(candidates.len());
                let mut raw_count = 0usize;
                for candidate in candidates {
                    if !short_text(&candidate.text, 4096) || candidate.text.is_empty() {
                        return Err(Error::InvalidInput);
                    }
                    if candidate.origin == rerank::Origin::Raw {
                        raw_count += 1;
                        if candidate.id.0 != 0 || candidate.text != input {
                            return Err(Error::InvalidInput);
                        }
                    }
                    list.push(
                        rerank::RerankCandidate::new(
                            candidate.id.0,
                            candidate.text,
                            candidate.origin,
                        )
                        .with_flags(
                            candidate.raw_fidelity,
                            candidate.context_match,
                            candidate.lexicon_hit,
                        ),
                    );
                }
                if raw_count != 1 {
                    return Err(Error::InvalidInput);
                }
                if self.rerank_tickets.len() == Self::MAX_HANDLES {
                    return Err(Error::Limit);
                }
                // Structural validation only; use restricted signals so no personal or
                // context lookup is read at reservation time.
                let request = rerank::RerankRequest {
                    input: &input,
                    candidates: &list,
                    signals: &rerank::Signals::restricted(self.transaction.policy()),
                };
                rerank::WeightedReranker::new(self.rerank_weights)?
                    .rerank_with_scores(&request, None)?;
                let ticket = self.handle_id()?;
                let external_allowed = self.transaction.policy().field == tx::FieldKind::Normal;
                self.rerank_tickets.insert(
                    ticket,
                    RerankTicket {
                        scope: self.transaction.scope(),
                        input,
                        context,
                        candidates: list,
                    },
                );
                events.push(Event::RerankQueued {
                    ticket,
                    scope: self.transaction.scope().into(),
                    external_allowed,
                });
            }
            Command::RerankScores { ticket, scores } => {
                self.pending_rejection = None;
                if matches!(
                    self.transaction.phase(),
                    tx::Phase::PendingCommit
                        | tx::Phase::HostWrite
                        | tx::Phase::Retryable
                        | tx::Phase::OutcomeUnknown
                ) {
                    return Err(Error::Busy);
                }
                let ticket_data = self
                    .rerank_tickets
                    .remove(&ticket)
                    .ok_or(Error::StaleHandle)?;
                if let Some(scores) = &scores {
                    if scores.is_empty() || scores.len() > 32 {
                        return Err(Error::Limit);
                    }
                }
                if ticket_data.scope != self.transaction.scope()
                    || self.transaction.snapshot().is_none()
                    || self
                        .transaction
                        .snapshot()
                        .is_none_or(|snapshot| snapshot.raw().text() != ticket_data.input)
                {
                    return Err(Error::StaleScope);
                }
                let policy = self.transaction.policy();
                let context = if policy.permits(tx::DataUse::Context) {
                    ticket_data.context.as_deref()
                } else {
                    None
                };
                let signals = rerank::Signals::new(
                    policy,
                    context,
                    Some(&self.learning as &dyn rerank::FrequencyLookup),
                    Some(&self.rejection as &dyn rerank::RejectionLookup),
                );
                let request = rerank::RerankRequest {
                    input: &ticket_data.input,
                    candidates: &ticket_data.candidates,
                    signals: &signals,
                };
                let output = rerank::WeightedReranker::new(self.rerank_weights)?
                    .rerank_with_scores(&request, scores.as_deref())?;
                let ranked = output
                    .ranked
                    .into_iter()
                    .map(|candidate| RankedWire {
                        id: Id(candidate.id),
                        text: candidate.text,
                        origin: candidate.origin,
                        score: candidate.score,
                        rejected: candidate.explanation.rejected,
                        features: candidate.explanation.features,
                    })
                    .collect();
                events.push(Event::RerankReady {
                    ticket,
                    ranked,
                    external: output.external,
                    raw_preserved: output.raw_preserved,
                });
            }
            Command::CaptureRejection { revision, chosen } => {
                if !self.transaction.policy().permits(tx::DataUse::Learning) {
                    return Err(Error::PrivacyDenied);
                }
                let capture = self.rejection.capture(
                    &self.transaction,
                    revision.0,
                    tx::CandidateId(chosen.0),
                )?;
                self.pending_rejection = Some(capture);
                events.push(Event::RejectionCaptured);
            }
            Command::ForgetRejection { input, correction } => {
                if !self.transaction.policy().permits(tx::DataUse::Learning) {
                    return Err(Error::PrivacyDenied);
                }
                if !short_text(&input, 4096) || !short_text(&correction, 4096) {
                    return Err(Error::Limit);
                }
                let removed = self.rejection.forget(&input, &correction);
                self.pending_rejection = None;
                events.push(Event::RejectionForgotten { removed });
            }
            Command::ClearRejections => {
                self.rejection.clear_all();
                self.pending_rejection = None;
                events.push(Event::RejectionsCleared);
            }
            Command::RejectionStats => {
                if !self.transaction.policy().permits(tx::DataUse::Learning) {
                    return Err(Error::PrivacyDenied);
                }
                events.push(Event::RejectionStats {
                    pairs: self.rejection.pair_count() as u32,
                });
            }
            Command::Press {
                revision,
                candidate,
            } => {
                if self.presses.len() == Self::MAX_HANDLES {
                    return Err(Error::Limit);
                }
                let lock = self.press(revision, candidate)?;
                let id = self.handle_id()?;
                self.presses.insert(id, lock);
                events.push(Event::PressLocked { press: id });
            }
            Command::CommitPress { press, learning } => {
                let lock = self.presses.remove(&press).ok_or(Error::StaleHandle)?;
                self.commit(lock, learning, host, events)?;
            }
            Command::LockAndCommit {
                revision,
                candidate,
                learning,
            } => {
                let lock = self.press(revision, candidate)?;
                self.commit(lock, learning, host, events)?;
            }
            Command::AckHostWrite { token, outcome } => {
                self.ack(token.into(), outcome, host, events)?
            }
            Command::ReconcileUnknown { token, evidence } => {
                if !host.recovery_ready(token, evidence) {
                    return Err(Error::Busy);
                }
                let policy = self.transaction.policy();
                // Native adapter attests stop/drain + readback/user reconciliation; timeout alone
                // is insufficient. New generation is deliberately Uncertain until a fresh enter.
                self.transaction.reconcile_unknown(
                    token.into(),
                    evidence,
                    policy,
                    tx::Target::Uncertain,
                )?;
                self.expire(host);
                self.composition.clear();
                self.editor = None;
                self.active_write = None;
                events.push(Event::ReadBackRequired);
            }
            Command::BeginAsr {
                sample_rate,
                max_samples,
                access,
            } => {
                self.cancel_speech(host);
                self.inspect(host)?;
                let id = self.handle_id()?;
                let recording = asr::AsrRecording::new(
                    id.0,
                    &self.transaction,
                    sample_rate,
                    max_samples as usize,
                    access,
                )
                .map_err(|_| Error::Asr)?;
                self.speech = Some(Speech {
                    id,
                    recording,
                    queued: None,
                    dispatched: None,
                });
                events.push(Event::AsrRecording { recording: id });
            }
            Command::PushAudio { recording, samples } => {
                if samples.len() > 48_000 {
                    self.cancel_speech(host);
                    return Err(Error::Limit);
                }
                let speech = self
                    .speech
                    .as_mut()
                    .filter(|s| s.id == recording)
                    .ok_or(Error::StaleHandle)?;
                if speech.recording.push(&self.transaction, &samples).is_err() {
                    self.cancel_speech(host);
                    return Err(Error::Asr);
                }
            }
            Command::StartAsr { recording, access } => {
                let speech = self
                    .speech
                    .as_mut()
                    .filter(|s| s.id == recording)
                    .ok_or(Error::StaleHandle)?;
                let grant = match speech.recording.start(&self.transaction, access) {
                    Ok(grant) => grant,
                    Err(_) => {
                        self.cancel_speech(host);
                        return Err(Error::Asr);
                    }
                };
                events.push(Event::AsrQueued {
                    recording,
                    attempt: Id(grant.token().attempt() as u64),
                    backend: grant.token().backend(),
                });
                speech.queued = Some(grant);
            }
            Command::DispatchAsr {
                recording,
                attempt,
                access,
            } => {
                let state = match self.inspect(host) {
                    Ok(state) => state,
                    Err(e) => {
                        self.cancel_speech(host);
                        return Err(e);
                    }
                };
                if !state.verified {
                    self.cancel_speech(host);
                    return Err(Error::PrivacyDenied);
                }
                let speech = self
                    .speech
                    .as_mut()
                    .filter(|s| s.id == recording)
                    .ok_or(Error::StaleHandle)?;
                let grant = speech
                    .queued
                    .as_ref()
                    .filter(|g| g.token().attempt() as u64 == attempt.0)
                    .ok_or(Error::StaleHandle)?;
                if speech
                    .recording
                    .validate_attempt(&self.transaction, access, grant.token())
                    .is_err()
                {
                    self.cancel_speech(host);
                    return Err(Error::Asr);
                }
                let grant = speech.queued.take().ok_or(Error::StaleHandle)?;
                speech.dispatched = Some(grant.token());
                events.push(Event::AsrDispatched {
                    recording,
                    attempt,
                    backend: grant.token().backend(),
                });
                host.enqueue_asr(recording, state, grant);
            }
            Command::AsrResult {
                recording,
                attempt,
                access,
                final_text,
            } => {
                if let Err(e) = self.inspect(host) {
                    self.cancel_speech(host);
                    return Err(e);
                }
                let speech = self
                    .speech
                    .as_mut()
                    .filter(|s| s.id == recording)
                    .ok_or(Error::StaleHandle)?;
                let token = speech
                    .dispatched
                    .filter(|t| t.attempt() as u64 == attempt.0)
                    .ok_or(Error::StaleHandle)?;
                let result = final_text
                    .map(asr::Recognition::Final)
                    .unwrap_or(asr::Recognition::Failed);
                let result =
                    match speech
                        .recording
                        .complete(&self.transaction, access, token, result)
                    {
                        Ok(result) => result,
                        Err(_) => {
                            self.cancel_speech(host);
                            return Err(Error::Asr);
                        }
                    };
                speech.dispatched = None;
                match result {
                    asr::Completion::RetryLocal(grant) => {
                        events.push(Event::AsrQueued {
                            recording,
                            attempt: Id(grant.token().attempt() as u64),
                            backend: grant.token().backend(),
                        });
                        speech.queued = Some(grant);
                    }
                    asr::Completion::Ready(text) => {
                        let composition = text.text().to_owned();
                        if text.install(&mut self.transaction).is_err() {
                            self.cancel_speech(host);
                            return Err(Error::Asr);
                        }
                        self.expire(host);
                        self.composition = composition;
                        events.push(Event::AsrCompleted { recording });
                    }
                    asr::Completion::Failed => {
                        self.cancel_speech(host);
                        events.push(Event::AsrFailed { recording });
                    }
                }
            }
            Command::CancelAsr => self.cancel_speech(host),
            Command::PauseLearning { class, paused } => self.learning.pause(class, paused),
            Command::UndoLearning { id } => {
                self.learning
                    .undo(id.parse()?)
                    .map_err(|_| Error::Learning)?;
            }
            Command::DeleteLearning {
                class,
                context,
                word,
            } => {
                let key =
                    learning::EntryKey::new(class, context, word).map_err(|_| Error::Learning)?;
                self.learning
                    .delete_key(&key)
                    .map_err(|_| Error::Learning)?;
            }
            Command::DeleteAllLearning => self.learning.delete_all(),
            Command::ExportLearning => events.push(Event::LearningExport {
                json: self
                    .learning
                    .export()
                    .encode()
                    .map_err(|_| Error::Learning)?,
            }),
            Command::MergeLearning { json } => self
                .learning
                .merge(learning::Snapshot::decode(&json).map_err(|_| Error::Learning)?)
                .map_err(|_| Error::Learning)?,
        }
        Ok(())
    }
    fn press(&self, revision: Id, candidate: Option<Id>) -> Result<tx::PressLock, Error> {
        match candidate {
            Some(id) => self.transaction.press(revision.0, tx::CandidateId(id.0)),
            None => self.transaction.preferred_press(revision.0),
        }
        .map_err(Into::into)
    }
    fn inspect(&self, host: &mut impl HostExecutor) -> Result<HostState, Error> {
        let actual = host.inspect()?;
        let anchor = self.transaction.replace_anchor();
        if self.editor != Some(actual.editor)
            || self.document_revision != actual.document_revision
            || actual.selection.start as usize != anchor.start
            || actual.selection.end as usize != anchor.end
            || actual.field != self.transaction.policy().field
        {
            return Err(Error::StaleScope);
        }
        Ok(actual)
    }
    fn commit(
        &mut self,
        lock: tx::PressLock,
        intent: Option<LearningIntent>,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let intent = intent.map(LearningIntent::convert).transpose()?;
        self.cancel_speech(host);
        self.transaction.pending_commit(lock)?;
        let state = match self.inspect(host) {
            Ok(s) => s,
            Err(e) => {
                let _ = self.transaction.cancel();
                return Err(e);
            }
        };
        if state.composing_region {
            self.transaction.cancel()?;
            return Err(Error::ComposingRegion);
        }
        let scope = self.transaction.scope();
        let anchor = self.transaction.replace_anchor();
        match self.transaction.host_write(
            scope,
            anchor,
            if state.verified {
                tx::Target::Verified
            } else {
                tx::Target::Uncertain
            },
        )? {
            tx::Dispatch::Preview(preview) => events.push(Event::Preview {
                text: preview.text().to_owned(),
            }),
            tx::Dispatch::Write(write) => {
                self.pending_learning = intent;
                let token = write.token;
                self.active_write = Some((write.scope, write.candidate_id));
                events.push(Event::WriteDispatched {
                    token: token.into(),
                });
                if let HostOutcome::Immediate(outcome) = host.write_once(state, write) {
                    self.ack(token, outcome, host, events)?;
                }
            }
        }
        Ok(())
    }
    fn ack(
        &mut self,
        token: tx::WriteToken,
        outcome: tx::WriteResult,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let active = self.active_write;
        let same_editor = active.is_some_and(|(scope, _)| {
            scope.session_id == self.transaction.scope().session_id
                && scope.editor_generation == self.transaction.scope().editor_generation
        });
        let was_raw = active.is_some_and(|(_, candidate)| candidate == tx::CandidateId(0));
        let consumed = match self.transaction.ack(token, outcome) {
            Ok(consumed) => consumed,
            Err(error) => {
                // A stale/duplicate ack must not leave a capture that a later raw ack claims.
                self.pending_rejection = None;
                return Err(error.into());
            }
        };
        if outcome != tx::WriteResult::OutcomeUnknown {
            self.active_write = None;
        }
        if let Some(sample) = self.transaction.take_learning() {
            if let Some(intent) = self.pending_learning.take() {
                match self.learning.record(sample, &self.transaction, intent) {
                    Ok(id) => events.push(Event::Learned { id: id.into() }),
                    Err(_) => events.push(Event::LearningRejected),
                }
            }
        }
        if outcome != tx::WriteResult::NotApplied {
            self.pending_learning = None;
        }
        // Rejections are personal signals, so they are committed only for a confirmed raw write
        // in the same editor. Timeout / NotApplied / focus switch always discards the capture.
        if outcome == tx::WriteResult::Applied && same_editor && was_raw {
            if let Some(capture) = self.pending_rejection.take() {
                match self.rejection.commit(capture, &self.transaction) {
                    Ok(count) => events.push(Event::RejectionRecorded { count }),
                    Err(e) => events.push(Event::RejectionRejected { code: e.into() }),
                }
            }
        } else {
            self.pending_rejection = None;
        }
        if let Some(range) = &consumed {
            self.composition = self.composition.chars().skip(range.end).collect();
        }
        events.push(Event::Acked {
            token: token.into(),
            outcome,
            consumed: consumed.map(|r| Span {
                start: r.start as u32,
                end: r.end as u32,
            }),
        });
        if outcome == tx::WriteResult::Applied
            && same_editor
            && self.transaction.snapshot().is_none()
        {
            self.tickets.clear();
            self.presses.clear();
            self.cancel_speech(host);
            events.push(Event::ReadBackRequired);
        }
        Ok(())
    }
}
fn short_text(s: &str, limit: usize) -> bool {
    s.chars().take(limit + 1).count() <= limit
}

#[cfg(test)]
mod tests;
