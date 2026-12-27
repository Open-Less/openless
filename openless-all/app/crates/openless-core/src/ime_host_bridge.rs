//! Single-writer Android JNI / HarmonyOS N-API controller. No native binding or runtime here.
//! Only HostExecutor can execute writes; wire events never contain executable write actions.
use crate::{
    ime_asr as asr, ime_context_lexicon as context_lexicon, ime_context_prediction as prediction,
    ime_learning as learning, ime_mixed::MixedInput, ime_native, ime_reranker as rerank,
    ime_spatial as spatial, ime_touch_tolerance as touch, ime_transaction as tx,
};
use context::{lexicon_error, lexicon_now};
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
/// Candidate planning policy. Auto uses verified native resources when supported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateRoute {
    #[default]
    Auto,
    Rime,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateBackend {
    Native,
    Rime,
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
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextCandidateRequest {
    pub raw: String,
    #[serde(default)]
    pub context: String,
    pub scheme: crate::ime_pro::Scheme,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextCandidateStatus {
    NativeUnavailable,
    NativeUnsupported,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextCandidate {
    pub id: Id,
    pub text: String,
    pub consume_end: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextCandidateReply {
    pub status: Option<TextCandidateStatus>,
    pub generation: Id,
    pub revision: Id,
    pub candidates: Vec<TextCandidate>,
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
pub struct CorrectionRectWire {
    pub min: [f32; 2],
    pub max: [f32; 2],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionKeyWire {
    pub letter: u8,
    pub center: [f32; 2],
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub cluster: u8,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionTouchWire {
    pub raw_offset: u8,
    pub layout_gen: Id,
    pub point: [f32; 2],
    pub quality: f32,
}
#[derive(Serialize, Deserialize)]
pub struct CorrectionReadingWire {
    pub spelling: String,
    pub boundaries: Vec<u8>,
    pub edits: u8,
    pub cost: f32,
    pub complete: bool,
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
    UpdateContextDictionary {
        entries: Vec<crate::types::DictionaryEntry>,
        #[serde(default)]
        readings: BTreeMap<String, Vec<String>>,
    },
    UpdateContactsContext {
        entries: Vec<context_lexicon::ContactContext>,
    },
    UpdateCalendarContext {
        entries: Vec<context_lexicon::CalendarContext>,
    },
    ClearExternalContext {
        #[serde(default)]
        layer: context_lexicon::ExternalContext,
    },
    ExportVoiceHotwords {
        budget: context_lexicon::VoiceBudget,
    },
    UpdateContextCorrectionRules {
        rules: Vec<crate::types::CorrectionRule>,
    },
    ExportPolishLexiconContext {
        cursor_context_enabled: bool,
        sensitive: bool,
    },
    PlanAi {
        scope: Scope,
        operation: crate::ime_twenty::AiOperation,
        #[serde(default)]
        cursor_before: Option<String>,
    },
    ClaimAi {
        ticket: Id,
    },
    /// Same one-shot AI panel authority, but for an on-device worker only.
    ClaimLocalSlm {
        ticket: Id,
    },
    ConfigureModelLayers {
        layers: crate::config::ImeModelLayers,
    },
    PublishAi {
        ticket: Id,
        text: Option<String>,
    },
    ApplyAi {
        ticket: Id,
        action: crate::ime_twenty::AiApply,
    },
    CancelAi,
    RecommendClipboard {
        persistent: Vec<crate::ime_twenty::ClipboardRecommendation>,
    },
    ExtractSmsCode {
        text: String,
    },
    PlanTranslation {
        scope: Scope,
        source: crate::ime_fifteen::Language,
        target: crate::ime_fifteen::Language,
    },
    ClaimTranslation {
        ticket: Id,
    },
    PublishTranslation {
        ticket: Id,
        text: Option<String>,
    },
    CancelTranslation,
    CommitTranslation {
        ticket: Id,
    },
    RecognizeHandwriting {
        scope: Scope,
        ink: crate::ime_fifteen::Ink,
        external: bool,
    },
    PublishHandwriting {
        ticket: Id,
        candidates: Vec<crate::ime_fifteen::InkCandidate>,
    },
    ClearHandwriting,
    SelectT9 {
        scope: Scope,
        input: String,
        prefix: String,
    },
    SetScript {
        traditional: bool,
    },
    ClipboardAdd {
        text: String,
        sensitive: bool,
    },
    ClipboardList,
    ClipboardPin {
        id: Id,
        pinned: bool,
    },
    ClipboardDelete {
        id: Id,
    },
    ClipboardClear,
    ClipboardPaste {
        id: Id,
    },
    ConfigurePro {
        config: crate::ime_pro::Config,
    },
    ConfigureCandidateRoute {
        route: CandidateRoute,
    },
    PlanPro {
        scope: Scope,
        input: String,
        english: bool,
    },
    PlanHostCandidates {
        scope: Scope,
        input: String,
        english: bool,
    },
    PublishPrimary {
        ticket: Id,
        results: Vec<Vec<String>>,
        #[serde(default)]
        evidence: Vec<Vec<Option<rerank::NativeEvidence>>>,
        clock: crate::ime_pro::Clock,
    },
    PublishPro {
        ticket: Id,
        results: Vec<Vec<String>>,
        #[serde(default)]
        evidence: Vec<Vec<Option<rerank::NativeEvidence>>>,
        clock: crate::ime_pro::Clock,
    },
    CandidatePage {
        revision: Id,
        page: u8,
    },
    CandidateAction {
        revision: Id,
        candidate: Id,
        action: crate::ime_ux::CandidateAction,
    },
    Punctuation {
        symbol: String,
        language: crate::ime_ux::InputLanguage,
    },
    MoveCursor {
        delta: i8,
    },
    OfferSuggestions {
        text: String,
    },
    ConsumeSuggestion {
        offer: Id,
        index: u8,
    },
    /// Trusted hint, only capability-restricting; changing scene invalidates old grants.
    ConfigureScene {
        scene: crate::ime_scene::Scene,
    },
    /// Explicit local management query; suggestions still require user reading confirmation.
    Rank32WordSuggestions,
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
    TextCandidates {
        request: TextCandidateRequest,
    },
    QueryNativeCandidates {
        scope: Scope,
        revision: Id,
    },
    /// Scalar-indexed edit of the uncommitted draft; never edits the host document.
    EditComposition {
        position: u32,
        delete_before: u32,
        text: String,
    },
    Calculate,
    DoubleSpace {
        language: crate::ime_ux::InputLanguage,
    },
    SymbolLayout {
        channel: symbols::Channel,
    },
    SymbolInput {
        channel: symbols::Channel,
        symbol: String,
        language: crate::ime_ux::InputLanguage,
    },
    ResetSymbolFrequency,
    ConfigureUx {
        auto_space_letters: bool,
        auto_space_digits: bool,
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
    /// Cold, explicit opt-in. Missing model uses deterministic OL-RANK-32 fallback.
    ConfigureRank32 {
        enabled: bool,
        #[serde(default)]
        model: Option<Vec<u8>>,
    },
    ConfigureRank32Shadow {
        enabled: bool,
    },
    /// Stable semantic identity, not a resource generation.
    ConfigureRank32Identity {
        schema_id: Id,
        mode: u8,
    },
    RollbackRank32Model,
    ClearRank32Learning,
    Rank32LearningStats,
    UndoRank32Learning {
        operation: Id,
    },
    RejectRank32 {
        reading: String,
        word: String,
    },
    ConfigureCorrection {
        layout_gen: Id,
        schema_gen: Id,
        syllables: Vec<String>,
        keys: Vec<CorrectionKeyWire>,
        clusters: Vec<CorrectionRectWire>,
    },
    /// Only computes shadow readings. Never replays keys or queries/commits through Rime.
    /// Ordinary tap terminal event, after raw refresh. CANCEL/multitouch clear all evidence.
    CorrectionTapFinal {
        scope: Scope,
        layout_gen: Id,
        sequence: Id,
        raw_offset: u8,
        letter: u8,
        point: [f32; 2],
        pointer_count: u8,
        cancelled: bool,
    },
    CorrectionShadow {
        scope: Scope,
        layout_gen: Id,
        schema_gen: Id,
        model_gen: Id,
        observations: Vec<CorrectionTouchWire>,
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
    SpatialDecode {
        scope: Scope,
        point: spatial::Point,
        priors: Vec<spatial::LetterPrior>,
        limit: u8,
    },
    PinyinNextLetters {
        scope: Scope,
        prefix: String,
        dictionary: Vec<spatial::WordPrior>,
    },
    CalibrateTouch {
        scope: Scope,
        intended_key: String,
        point: spatial::Point,
    },
    TouchCalibrationStats,
    ClearTouchCalibration,
    NativeGlideDecode {
        scope: Scope,
        points: Vec<spatial::Point>,
        english: bool,
        limit: u8,
    },
    GlideDecode {
        scope: Scope,
        points: Vec<spatial::Point>,
        dictionary: Vec<spatial::WordPrior>,
        limit: u8,
    },
    PredictNext {
        scope: Scope,
        #[serde(default)]
        dictionary: Vec<prediction::NextWord>,
        limit: u8,
    },
    SuggestSpacing {
        scope: Scope,
        text: String,
        mode: prediction::SpacingMode,
    },
    SegmentPinyin {
        scope: Scope,
        dictionary: Vec<prediction::PinyinTerm>,
        max_edits: u8,
        budget: u32,
    },
    /// Explicit confirmed prefix locks; scope must match current composition revision.
    SegmentPinyinLocked {
        scope: Scope,
        locks: Vec<prediction::partial::SegmentLock>,
        dictionary: Vec<prediction::PinyinTerm>,
        max_edits: u8,
        budget: u32,
    },
    ArmUndoCommit {
        token: WriteToken,
        document_revision: Id,
        selection: Span,
        replaced_text: String,
    },
    SmartBackspace,
    DeleteBackward,
    DeleteGesture {
        steps: u16,
        words: bool,
    },
    ArmDeleteGesture,
    /// Clear local composition, otherwise selected text or the complete verified field.
    ClearField,
    RestoreClearField,
    ArmClearField,
    RestoreUndoEditing {
        document_revision: Id,
        selection: Span,
        before: String,
        after: String,
    },
    Press {
        revision: Id,
        candidate: Option<Id>,
    },
    CommitPress {
        press: Id,
        learning: Option<LearningIntent>,
    },
    CommitTouchRaw {
        revision: Id,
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
    NativeUnavailable,
    NativeUnsupported,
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
impl From<crate::ime_native::Reject> for Error {
    fn from(error: crate::ime_native::Reject) -> Self {
        match error {
            crate::ime_native::Reject::Stale => Self::StaleRevision,
            crate::ime_native::Reject::Privacy => Self::PrivacyDenied,
            crate::ime_native::Reject::Input => Self::InvalidInput,
            crate::ime_native::Reject::Resource => Self::InvalidState,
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
    SmsCodeCandidate {
        code: String,
    },
    LexiconMatches {
        revision: Id,
        matches: Vec<context_lexicon::LexiconHit>,
    },
    PolishLexiconContext {
        context: context_lexicon::PolishLexiconContext,
    },
    VoiceHotwords {
        hotwords: Vec<context_lexicon::LexiconHit>,
    },
    ScenePolicy {
        policy: crate::ime_scene::ScenePolicy,
    },
    Rank32WordSuggestions {
        words: Vec<(String, String)>,
    },
    TextCandidates {
        reply: TextCandidateReply,
    },
    CandidateRouteSelected {
        backend: CandidateBackend,
        reason: String,
    },
    ProPlanned {
        ticket: Id,
        queries: Vec<String>,
        #[serde(default)]
        host_tail_allowed: bool,
        #[serde(default)]
        syllables: Vec<String>,
    },
    AiQueued {
        ticket: Id,
        source: String,
        selection: bool,
    },
    AiWork {
        ticket: Id,
        request: crate::ime_twenty::AiRequest,
    },
    AiPreview {
        ticket: Id,
        text: Option<String>,
    },
    TranslationQueued {
        ticket: Id,
        delay_ms: u32,
    },
    TranslationWork {
        ticket: Id,
        request: crate::ime_fifteen::TranslationRequest,
    },
    TranslationPreview {
        ticket: Id,
        text: Option<String>,
    },
    HandwritingPlanned {
        ticket: Id,
        request: crate::ime_fifteen::RecognitionRequest,
    },
    ClipboardHistory {
        rows: Vec<crate::ime_fourteen::ClipRow>,
    },
    CandidatePage {
        revision: Id,
        page: u8,
        pages: u8,
        preferred: Id,
        candidates: Vec<Candidate>,
    },
    Suggestions {
        offer: Id,
        suggestions: Vec<crate::ime_ux::ParsedSuggestion>,
    },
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
    Rank32Telemetry {
        feature_version: u32,
        model_gen: Id,
        elapsed_us: u64,
        fallback: bool,
        shadow: bool,
    },
    Rank32LearningFailure {
        total: Id,
    },
    Rank32PersistenceFailure {
        total: Id,
    },
    Rank32Configured {
        enabled: bool,
        model_gen: Id,
    },
    Rank32LearningChanged {
        operation: Id,
    },
    Rank32LearningStats {
        events: u32,
    },
    CorrectionShadowReady {
        scope: Scope,
        raw_valid: bool,
        repairs: Vec<CorrectionReadingWire>,
        fallback: Option<String>,
        states: u64,
        arcs: u64,
        elapsed_ns: u64,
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
    SymbolLayout {
        channel: symbols::Channel,
        symbols: Vec<String>,
    },
    RejectionsCleared,
    RejectionStats {
        pairs: u32,
    },
    SpatialDecoded {
        scope: Scope,
        candidates: Vec<spatial::SpatialCandidate>,
    },
    NextLetters {
        scope: Scope,
        priors: Vec<spatial::LetterPrior>,
    },
    TouchCalibrated {
        stats: spatial::CalibrationStats,
    },
    TouchCalibrationCleared,
    GlideDecoded {
        scope: Scope,
        result: spatial::GlideResult,
    },
    Predicted {
        scope: Scope,
        candidates: Vec<prediction::Prediction>,
    },
    SpacingSuggested {
        scope: Scope,
        result: prediction::Spacing,
    },
    PinyinSegmented {
        scope: Scope,
        result: prediction::SentenceSegmentation,
    },
    UndoArmed,
    UndoRestored,
    BackspaceNoop,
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
    /// Native-only retained BEFORE-write selection + current inserted-text readback proof.
    /// Default false keeps old/preview executors safely unable to arm undo.
    /// Optional bounded native readback for post-commit predictions without invalidating Undo.
    fn deletion_target(&mut self, _current: HostState) -> Result<Option<(Span, String)>, Error> {
        Err(Error::Executor)
    }
    fn daily_document(&mut self, _current: HostState) -> Result<String, Error> {
        Err(Error::Executor)
    }
    fn prediction_context(&mut self) -> Option<(HostState, String)> {
        None
    }
    fn verify_undo_receipt(
        &mut self,
        _token: WriteToken,
        _current: HostState,
        _range: Span,
        _written: &str,
        _replaced: &str,
    ) -> bool {
        false
    }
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
    context_lexicon: context_lexicon::LexiconHub,
    lexicon_exposed: bool,
    lexicon: std::sync::Arc<lexicon::Lexicon>,
    transaction: tx::ImeTransaction,
    learning: learning::LearningStore,
    editor: Option<Id>,
    // Physical host field identity is distinct from a scene-restricted data-use policy.
    editor_field: tx::FieldKind,
    document_revision: Id,
    composition: String,
    tickets: BTreeMap<Id, tx::CandidateRequest>,
    presses: BTreeMap<Id, (tx::PressLock, bool)>,
    speech: Option<Speech>,
    pending_learning: Option<learning::Semantics>,
    pending_explicit: bool,
    active_write: Option<(tx::Scope, tx::CandidateId, tx::WriteKind)>,
    calibration: spatial::TouchCalibration,
    pending_touch: Option<(tx::WriteToken, Vec<(u8, spatial::Point)>)>,
    rejection: rerank::RejectionMemory,
    pending_rejection: Option<rerank::RejectionCapture>,
    daily: daily::DailyState,
    delete_journal: Option<delete_gesture::Journal>,
    clear_journal: Option<delete_gesture::ClearJournal>,
    pro: pro::ProState,
    native_engine: crate::ime_native::NativeImeEngine,
    native_resources_ready: bool,
    candidate_route: CandidateRoute,
    fifteen: fifteen::FifteenState,
    twenty: twenty::TwentyState,
    rerank_tickets: BTreeMap<Id, RerankTicket>,
    model_layers: crate::config::ImeModelLayers,
    rerank_weights: rerank::Weights,
    rank32_enabled: bool,
    scene_policy: Option<crate::ime_scene::ScenePolicy>,
    rank32_shadow: bool,
    rank32_schema_id: u64,
    rank32_mode: u8,
    rank32_journal: Option<rerank::personal::persistence::AsyncJournal>,
    rank32_base_day: f64,
    pending_rank32_attribution: Option<(tx::WriteToken, rerank::personal::Key)>,
    rank32_learning_failures: u64,
    rank32_persistence_failures: u64,
    rank32_models: rerank::rank32::Models,
    rank32_stats: rerank::personal::Store,
    rank32_learning_ids: BTreeMap<learning::EventId, u64>,
    rank32_started: std::time::Instant,
    correction_schema: Option<(u64, crate::ime_correction::Syllables)>,
    correction_geometry: Option<crate::ime_correction::Geometry>,
    correction_work: Option<crate::ime_correction::Workspace>,
    correction_touches: crate::ime_correction::TouchCollector,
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
    /// Load build-generated local assets once, before exposing this actor to dispatch.
    pub fn load_lexicon_assets(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        self.controller.lexicon = lexicon::Lexicon::load(dir)?;
        // Optional decoder resources do not prevent the legacy Rime route loading.
        self.controller.native_resources_ready = false;
        if let Err(error) = self.load_native_ime_assets(dir) {
            log::warn!("native IME resources unavailable: {error}");
        }
        Ok(())
    }
    /// Verify build-generated expected digests before enabling automatic native routing.
    pub(crate) fn load_native_ime_assets(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        self.controller.native_resources_ready = false;
        let invalid = || std::io::Error::new(
            std::io::ErrorKind::InvalidData, "invalid native IME resource manifest");
        let manifest_path = dir.join("native-olx-sources.json");
        if crate::fs_ops::metadata(&manifest_path)?.len() > 16 << 10 {
            return Err(invalid());
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Source {
            output_sha256: String,
        }
        let manifest: BTreeMap<String, Source> =
            serde_json::from_slice(&crate::fs_ops::read(&manifest_path)?)?;
        if manifest.len() != 3
            || ["base", "characters", "english"]
                .into_iter()
                .any(|name| !manifest.contains_key(name))
        {
            return Err(invalid());
        }
        let mut packs = Vec::new();
        for (name, kind) in [("base", 0), ("characters", 0), ("english", 1)] {
            let expected: [u8; 32] = hex::decode(
                &manifest.get(name).ok_or_else(invalid)?.output_sha256
            ).map_err(|_| invalid())?.try_into().map_err(|_| invalid())?;
            let path = dir.join(format!("{name}.olx"));
            if crate::fs_ops::metadata(&path)?.len() > 128 << 20 {
                return Err(invalid());
            }
            let bytes = crate::fs_ops::read(&path)?;
            if bytes.get(4) != Some(&kind) {
                return Err(invalid());
            }
            let pack = if name == "base" {
                ime_native::Pack::load_base(bytes, expected)
            } else {
                ime_native::Pack::load(bytes, expected)
            };
            packs.push(pack.map_err(|_| invalid())?);
        }
        let engine = ime_native::NativeImeEngine::new(self.controller.native_engine.mode, packs)
            .map_err(|_| invalid())?;
        #[cfg(any(feature = "staged-ime-char-lm", test))]
        let engine = {
            let mut engine = engine;
            match crate::ime_compact_lm::staged_android_chars(dir) {
                Ok(Some(chars)) => {
                    engine.set_models(ime_native::Models { chars: Some(chars), words: None });
                    log::info!("native IME: R5 debug character LM active, word evidence off");
                }
                Ok(None) => {}
                Err(error) => log::warn!("native IME: optional character LM skipped: {error}"),
            }
            engine
        };
        // Publish the complete verified generation together. The verified character pack
        // supplies CJK recall without adding an unverified reading-table side channel.
        self.controller.native_engine = engine;
        self.controller.native_resources_ready = true;
        Ok(())
    }
    /// Configuration only: disk access is deferred behind the learning privacy gate.
    pub fn configure_personal_storage(&mut self, dir: std::path::PathBuf) {
        self.controller.rank32_journal =
            Some(rerank::personal::persistence::AsyncJournal::new(dir));
    }
    /// Read-only native text generation. This path has no editor evidence and performs no write.
    pub fn generate_text_candidates(&mut self, request: TextCandidateRequest) -> TextCandidateReply {
        self.controller.generate_text_candidates(request)
    }
    /// Registry destruction barrier: drop opaque handles, signal external cancellation and
    /// revoke queued grants. Already-issued native writes must be drained by the adapter.
    /// Native focus/cursor revocation observed before a delayed ack. No wire request ID is
    /// manufactured; queued grants and learning are revoked while in-flight barrier survives.
    pub fn invalidate_native_context(&mut self) {
        self.controller.malformed(&mut self.executor);
        self.executor.bind_scope(None);
    }
    /// No resource loading or personal content reads; metadata only.
    pub fn rank_identity(&self) -> serde_json::Value {
        let c = &self.controller;
        serde_json::json!({"schema":rerank::rank32::SCHEMA_ID,
            "model":c.rank32_models.artifact_sha256(),"model_generation":c.rank32_models.generation,
            "decoder_schema_id":c.rank32_schema_id,"mode":c.rank32_mode,
            "enabled":c.rank32_enabled,"shadow":c.rank32_shadow,
            "native_pinyin_ready":c.native_resources_ready,
            "personal_ready":c.rank32_journal.as_ref().is_none_or(|j| j.is_loaded())})
    }
    /// Startup-only recovery barrier for hosts that prefer admission before accepting keys.
    pub fn prepare_personal(&mut self) -> std::io::Result<()> {
        if let Some(j) = self.controller.rank32_journal.as_mut() {
            let was_loaded = j.is_loaded();
            j.prepare(
                self.controller.transaction.policy(),
                &mut self.controller.rank32_stats,
            )?;
            if !was_loaded && j.is_loaded() {
                self.controller.rank32_base_day = self.controller.rank32_stats.resume_day();
                self.controller.rank32_started = std::time::Instant::now();
            }
        }
        Ok(())
    }
    pub fn flush_personal(&self) -> std::io::Result<()> {
        self.controller
            .rank32_journal
            .as_ref()
            .map_or(Ok(()), |j| j.flush())
    }
    pub fn shutdown(&mut self) {
        let _ = self.flush_personal();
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
            .authorization_scope()
            .map(Into::into);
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
            lexicon: std::sync::Arc::new(lexicon::Lexicon::without_assets()),
            transaction: tx::ImeTransaction::new(tx::SessionId(session.0)),
            learning: learning::LearningStore::new(dataset, replica)
                .map_err(|_| Error::Learning)?,
            editor: None,
            editor_field: tx::FieldKind::Unknown,
            document_revision: Id(0),
            composition: String::new(),
            tickets: BTreeMap::new(),
            presses: BTreeMap::new(),
            speech: None,
            pending_learning: None,
            pending_explicit: false,
            active_write: None,
            calibration: spatial::TouchCalibration::default(),
            pending_touch: None,
            context_lexicon: Default::default(),
            lexicon_exposed: false,
            rejection: rerank::RejectionMemory::new(dataset).map_err(|_| Error::InvalidInput)?,
            pending_rejection: None,
            daily: daily::DailyState::default(),
            delete_journal: None,
            clear_journal: None,
            pro: pro::ProState::default(),
            native_resources_ready: false,
            candidate_route: CandidateRoute::Auto,
            native_engine: crate::ime_native::NativeImeEngine::new(
                crate::ime_native::Mode::Keys(crate::ime_pro::Scheme::Full),
                Vec::new(),
            )
            .expect("empty native IME engine"),
            fifteen: fifteen::FifteenState::default(),
            twenty: twenty::TwentyState::default(),
            rerank_tickets: BTreeMap::new(),
            model_layers: crate::config::ImeModelLayers::default(),
            rerank_weights: rerank::Weights::default(),
            rank32_enabled: false,
            scene_policy: None,
            rank32_shadow: true,
            rank32_schema_id: 1,
            rank32_mode: 0,
            rank32_journal: None,
            rank32_base_day: 0.,
            pending_rank32_attribution: None,
            rank32_learning_failures: 0,
            rank32_persistence_failures: 0,
            rank32_models: rerank::rank32::Models::default(),
            rank32_stats: rerank::personal::Store::default(),
            rank32_learning_ids: BTreeMap::new(),
            rank32_started: std::time::Instant::now(),
            correction_schema: None,
            correction_geometry: None,
            correction_work: None,
            correction_touches: Default::default(),
            next_handle: 0,
            last_request: 0,
        })
    }
    // Both decoders pass previous context (not the reading) as the first callback
    // argument. Bind the raw input once, using the same key as acknowledged writes.
    fn native_personal_scorer(&self, reading: &str) -> impl Fn(&str, &str) -> i32 + use<> {
        let scope = self.transaction.scope();
        let policy = self.transaction.policy();
        let snapshot = (self.rank32_enabled
            && policy.permits(tx::DataUse::Learning)
            && policy.permits(tx::DataUse::Context)
            && !self.learning.is_paused(learning::Class::FrequentWord)
            && self.rank32_journal.as_ref().is_none_or(|j| j.is_loaded()))
        .then(|| {
            self.rank32_stats.native_snapshot(
                policy,
                scope,
                self.rank32_schema_id,
                self.rank32_mode,
                reading,
                self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
            )
        });
        let version = self.rank32_stats.dirty_version();
        move |_, word| snapshot.as_ref().map_or(0, |s| s.score(policy, scope, version, word))
    }
    fn generate_text_candidates(&mut self, request: TextCandidateRequest) -> TextCandidateReply {
        let scope = self.transaction.scope();
        let base = TextCandidateReply { status: None, generation: Id(scope.editor_generation), revision: Id(scope.context_revision), candidates: Vec::new() };
        if !self.native_resources_ready { return TextCandidateReply { status: Some(TextCandidateStatus::NativeUnavailable), ..base }; }
        if request.scheme != crate::ime_pro::Scheme::Full || !short_text(&request.raw, 128) || !short_text(&request.context, 128) {
            return TextCandidateReply { status: Some(TextCandidateStatus::NativeUnsupported), ..base };
        }
        self.native_engine.mode = crate::ime_native::Mode::Keys(request.scheme);
        let policy = self.transaction.policy();
        let personal = self.native_personal_scorer(&request.raw);
        match self.native_engine.generate_text_with_personal(
            &request.raw, &request.context, scope, policy, &personal,
        ) {
            Ok(reply) => TextCandidateReply { status: None, generation: Id(scope.editor_generation), revision: Id(scope.context_revision), candidates: reply.choices.into_iter().map(|c| TextCandidate { id: Id(c.id.0), text: c.text, consume_end: c.bytes.end as u32 }).collect() },
            Err(crate::ime_native::Reject::Privacy) => TextCandidateReply { status: Some(TextCandidateStatus::NativeUnsupported), ..base },
            Err(_) => TextCandidateReply { status: Some(TextCandidateStatus::NativeUnavailable), ..base },
        }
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
        let voice_export = matches!(
            &envelope.command,
            Command::ExportVoiceHotwords { .. } | Command::ExportPolishLexiconContext { .. }
        );
        let reject = |this: &Self, code| {
            if voice_export {
                Response {
                    version: Self::VERSION,
                    request: envelope.request,
                    events: vec![Event::Rejected { code }],
                }
            } else {
                this.rejected(envelope.request, code)
            }
        };
        if envelope.version != Self::VERSION {
            self.malformed(host);
            return reject(self, Error::Version);
        }
        if envelope.request.0 <= self.last_request {
            return reject(self, Error::Replay);
        }
        let mut events = Vec::new();
        // A focus transition must establish its NEW privacy policy before any lazy read.
        if !voice_export
            && !matches!(
                &envelope.command,
                Command::EnterEditor { .. } | Command::ConfigureScene { .. }
            )
        {
            self.load_personal(&mut events);
        }
        // Optional personal recovery must never stall editor startup or ordinary writes.
        // Only personal mutations wait, preventing a cold image from replacing the ledger.
        self.last_request = envelope.request.0;
        self.synchronize_correction_touches();
        if let Err(code) = self.apply(envelope.command, host, &mut events) {
            events.push(Event::Rejected { code });
        }
        self.synchronize_correction_touches();
        if !voice_export {
            self.load_personal(&mut events);
        }
        if let Some(journal) = self.rank32_journal.as_mut().filter(|_| !voice_export) {
            if journal.needs_save(&self.rank32_stats) {
                self.rank32_stats.checkpoint_age(
                    self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
                );
            }
            if journal.needs_save(&self.rank32_stats)
                && journal
                    .save(self.transaction.policy(), &self.rank32_stats)
                    .is_err()
            {
                self.rank32_persistence_failures =
                    self.rank32_persistence_failures.saturating_add(1);
                events.push(Event::Rank32PersistenceFailure {
                    total: Id(self.rank32_persistence_failures),
                });
            }
        }
        if !voice_export {
            events.push(self.state());
        }
        Response {
            version: Self::VERSION,
            request: envelope.request,
            events,
        }
    }
    fn correction_stamp(&self) -> crate::ime_correction::Stamp {
        let scope: Scope = self.transaction.scope().into();
        crate::ime_correction::Stamp {
            editor_epoch: scope.generation.0,
            composition_id: scope.session.0,
            input_rev: scope.revision.0,
            layout_gen: self
                .correction_geometry
                .as_ref()
                .map_or(0, |g| g.generation),
            schema_gen: self.correction_schema.as_ref().map_or(0, |(g, _)| *g),
            model_gen: self.rank32_models.generation,
        }
    }
    fn synchronize_correction_touches(&mut self) {
        self.correction_touches
            .synchronize(self.correction_stamp(), &self.composition);
    }
    fn load_personal(&mut self, events: &mut Vec<Event>) {
        if !self.transaction.policy().permits(tx::DataUse::Learning) {
            return;
        }
        if let Some(journal) = self.rank32_journal.as_mut() {
            let was_loaded = journal.is_loaded();
            if journal
                .load(self.transaction.policy(), &mut self.rank32_stats)
                .is_err()
            {
                self.rank32_persistence_failures =
                    self.rank32_persistence_failures.saturating_add(1);
                events.push(Event::Rank32PersistenceFailure {
                    total: Id(self.rank32_persistence_failures),
                });
            } else if !was_loaded && journal.is_loaded() {
                self.rank32_base_day = self.rank32_stats.resume_day();
                self.rank32_started = std::time::Instant::now();
            }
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
    fn query_native_candidates(&mut self) -> Result<(), Error> {
        self.native_engine.mode = if self.pro.config.t9 {
            crate::ime_native::Mode::Nine
        } else {
            crate::ime_native::Mode::Keys(self.pro.config.scheme)
        };
        let field = match self.editor_field {
            tx::FieldKind::Normal => openless_ime_engine::protocol::FieldKind::Normal,
            tx::FieldKind::Password => openless_ime_engine::protocol::FieldKind::Password,
            tx::FieldKind::Unknown => openless_ime_engine::protocol::FieldKind::Unknown,
        };
        let raw = self.transaction.snapshot().ok_or(Error::StaleRevision)?.raw().text();
        let personal = self.native_personal_scorer(raw);
        let (ticket, reply) = self
            .native_engine
            .query_ranked(&mut self.transaction, &[], &personal, field)
            .map_err(Error::from)?;
        self.native_engine
            .publish(&mut self.transaction, ticket, reply)
            .map_err(Error::from)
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
        self.daily.offer = None;
        self.pro.pending = None;
        self.fifteen.translation = None;
        self.twenty.ai = None;
        self.fifteen.ink_pending = None;
        self.tickets.clear();
        self.presses.clear();
        self.rerank_tickets.clear();
        self.pending_rejection = None;
        self.cancel_speech(host);
        self.pending_learning = None;
        self.pending_rank32_attribution = None;
        self.pending_touch = None;
    }
    fn malformed(&mut self, host: &mut impl HostExecutor) {
        self.lexicon_exposed = false;
        self.pro.originals.clear();
        self.delete_journal = None;
        self.clear_journal = None;
        self.expire(host);
        self.composition.clear();
        // Event payload cannot be trusted: revoke local authorization, preserving write barriers.
        // Deliberately invalid bounds make refresh revoke without authorizing a new context.
        let _ = self
            .transaction
            .refresh(std::ops::Range { start: 1, end: 0 }, "", "", "");
    }
    fn apply(
        &mut self,
        command: Command,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        if matches!(
            &command,
            Command::ClearRank32Learning | Command::DeleteAllLearning
        ) {
            if let Some(journal) = self.rank32_journal.as_mut() {
                journal
                    .erase_cold(&mut self.rank32_stats)
                    .map_err(|_| Error::InvalidState)?;
            }
        }
        if self.rank32_journal.as_ref().is_some_and(|j| !j.is_loaded())
            && matches!(
                &command,
                Command::DeleteLearning { .. }
                    | Command::UndoRank32Learning { .. }
                    | Command::RejectRank32 { .. }
            )
        {
            return Err(Error::Busy);
        }
        if let Some(policy) = self.scene_policy {
            if !policy.cloud
                && matches!(
                    &command,
                    Command::ReserveCandidates {
                        source: tx::CandidateSource::Cloud
                    } | Command::RerankScores {
                        scores: Some(_),
                        ..
                    } | Command::PlanAi { .. }
                        | Command::ClaimAi { .. }
                        | Command::ClaimLocalSlm { .. }
                        | Command::PlanTranslation { .. }
                        | Command::ClaimTranslation { .. }
                        | Command::StartAsr { .. }
                        | Command::DispatchAsr { .. }
                )
            {
                return Err(Error::PrivacyDenied);
            }
            if !policy.associations
                && matches!(
                    &command,
                    Command::OfferSuggestions { .. }
                        | Command::ConsumeSuggestion { .. }
                        | Command::PredictNext { .. }
                )
            {
                return Err(Error::PrivacyDenied);
            }
            if matches!(
                &command,
                Command::ConfigureUx {
                    auto_space_letters: true,
                    ..
                } | Command::ConfigureUx {
                    auto_space_digits: true,
                    ..
                } | Command::DoubleSpace { .. }
            ) {
                return Err(Error::PrivacyDenied);
            }
        }
        // Any unrelated edit/query or editor event invalidates recall, even an ABA change.
        if !matches!(
            &command,
            Command::DeleteGesture { .. }
                | Command::ArmDeleteGesture
                | Command::RestoreClearField
                | Command::ArmClearField
                | Command::AckHostWrite { .. }
        ) {
            self.delete_journal = None;
            self.clear_journal = None;
        }
        if !matches!(&command, Command::AckHostWrite { .. }) {
            self.daily.symbols.pending = None;
        }
        self.expire_calendar_context(host)?;
        match command {
            Command::UpdateContextDictionary { entries, readings } => {
                self.context_lexicon
                    .update_dictionary(entries, readings)
                    .map_err(lexicon_error)?;
                self.revoke_lexicon_exposure(host)?;
            }
            Command::UpdateContactsContext { entries } => {
                self.context_lexicon
                    .update_contacts_context(entries)
                    .map_err(lexicon_error)?;
                self.revoke_lexicon_exposure(host)?;
            }
            Command::UpdateCalendarContext { entries } => {
                self.context_lexicon
                    .update_calendar_context(entries, lexicon_now()?)
                    .map_err(lexicon_error)?;
                self.revoke_lexicon_exposure(host)?;
            }
            Command::ClearExternalContext { layer } => {
                self.context_lexicon.clear_external_context(layer);
                self.revoke_lexicon_exposure(host)?;
            }
            Command::UpdateContextCorrectionRules { rules } => {
                self.context_lexicon
                    .update_correction_rules(rules)
                    .map_err(context::lexicon_error)?;
                self.revoke_lexicon_exposure(host)?;
            }
            Command::ExportPolishLexiconContext {
                cursor_context_enabled,
                sensitive,
            } => {
                let policy = self.transaction.policy();
                let mut learned = context_lexicon::LearnedTerms::default();
                if !sensitive && cursor_context_enabled && policy.permits(tx::DataUse::Learning) {
                    if self.transaction.snapshot().is_none() || !self.transaction.verified_target()
                    {
                        return Err(Error::StaleScope);
                    }
                    self.undo_host_state(self.inspect(host)?)?;
                    if !self.learning.is_paused(learning::Class::FrequentWord) {
                        self.learning.voice_frequencies(policy, &mut learned);
                        self.rank32_stats.lexicon_terms(
                            policy,
                            self.lexicon_age(),
                            None,
                            &mut learned,
                        );
                    }
                }
                let context = self.context_lexicon.export_polish_context(
                    policy,
                    &learned,
                    context::lexicon_now()?,
                    cursor_context_enabled,
                    sensitive,
                    self.rejection.polish_rejections(),
                );
                events.push(Event::PolishLexiconContext { context });
            }
            Command::ExportVoiceHotwords { budget } => {
                let hotwords = self.voice_hotwords(host, budget)?;
                events.push(Event::VoiceHotwords { hotwords });
            }
            Command::SymbolLayout { channel } => self.symbol_layout(channel, host, events)?,
            Command::SymbolInput {
                channel,
                symbol,
                language,
            } => self.symbol_input(channel, symbol, language, host, events)?,
            Command::ResetSymbolFrequency => {
                self.daily.symbols = Default::default();
            }
            Command::Rank32WordSuggestions => {
                if !self.transaction.policy().permits(tx::DataUse::Learning) {
                    return Err(Error::PrivacyDenied);
                }
                events.push(Event::Rank32WordSuggestions {
                    words: self.rank32_stats.confirmed_words(
                        self.transaction.policy(),
                        self.rank32_schema_id,
                        self.rank32_mode,
                        self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
                    ),
                });
            }
            Command::ConfigureScene { scene } => {
                let policy =
                    crate::ime_scene::ScenePolicy::resolve(scene, self.transaction.policy());
                // A scene transition is a field transition, never an in-place grant upgrade.
                self.expire(host);
                self.composition.clear();
                self.transaction
                    .restrict_scene(policy.privacy(self.transaction.policy()))?;
                self.scene_policy = Some(policy);
                self.lexicon_exposed = false;
                self.pro.originals.clear();
                self.daily.auto_space_letters = false;
                self.daily.auto_space_digits = false;
                events.push(Event::ScenePolicy { policy });
            }
            Command::EnterEditor {
                editor,
                field,
                allow_learning,
                target,
            } => {
                self.scene_policy = None;
                self.lexicon_exposed = false;
                self.pro.t9_lock = None;
                self.pro.originals.clear();
                if field != tx::FieldKind::Normal || self.editor != Some(editor) {
                    self.pro.clipboard.clear();
                }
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
                self.editor_field = field;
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
                if self.pro.t9_lock.as_ref().is_some_and(|(raw, _, revision)| {
                    composition.is_empty()
                        || !composition.starts_with(raw)
                        || *revision != document_revision
                }) {
                    self.pro.t9_lock = None;
                }
                self.composition = composition;
                self.document_revision = document_revision;
            }
            Command::ConfigureUx {
                auto_space_letters,
                auto_space_digits,
            } => {
                self.daily.auto_space_letters = auto_space_letters;
                self.daily.auto_space_digits = auto_space_digits;
            }
            Command::DoubleSpace { language } => self.daily_double_space(language, host, events)?,
            Command::Calculate => {
                self.expire(host);
                let result = calculator::calculate(&self.composition).ok_or(Error::InvalidInput)?;
                let ticket = self
                    .transaction
                    .reserve_candidates(tx::CandidateSource::Local)?;
                self.transaction.publish(
                    ticket,
                    vec![tx::Candidate::new(
                        tx::CandidateId(1),
                        result,
                        0..self.composition.chars().count(),
                    )],
                )?;
            }
            Command::EditComposition {
                position,
                delete_before,
                text,
            } => {
                self.correction_touches.clear();
                let mut chars: Vec<char> = self.composition.chars().collect();
                let pos = position as usize;
                let delete = delete_before as usize;
                if pos > chars.len()
                    || delete > pos
                    || !short_text(&text, 4096)
                    || chars.len() - delete + text.chars().count() > 4096
                {
                    return Err(Error::InvalidInput);
                }
                if self.transaction.snapshot().is_none() {
                    return Err(Error::StaleScope);
                }
                self.expire(host);
                chars.splice(pos - delete..pos, text.chars());
                let edited: String = chars.into_iter().collect();
                let anchor = self.transaction.replace_anchor();
                let (before, after) = self
                    .transaction
                    .context()
                    .map(|(b, a)| (b.to_owned(), a.to_owned()))
                    .unwrap_or_default();
                self.transaction
                    .refresh(anchor.start..anchor.end, &edited, &before, &after)?;
                self.composition = edited;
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
            Command::TextCandidates { request } => {
                let reply = self.generate_text_candidates(request);
                events.push(Event::TextCandidates { reply });
            }
            Command::QueryNativeCandidates { scope, revision } => {
                if scope != self.transaction.scope().into() {
                    return Err(Error::StaleScope);
                }
                if self
                    .transaction
                    .snapshot()
                    .is_none_or(|snapshot| snapshot.candidate_revision() != revision.0)
                {
                    return Err(Error::StaleRevision);
                }
                if !self.native_resources_ready {
                    return Err(Error::NativeUnavailable);
                }
                if self.pro.config.scheme != crate::ime_pro::Scheme::Full
                    || self.pro.config.t9
                    || self.pro.t9_lock.is_some()
                    || self.composition.chars().count() > 128
                {
                    return Err(Error::NativeUnsupported);
                }
                self.query_native_candidates()
                    .map_err(|_| Error::NativeUnavailable)?;
            }
            Command::Cancel => {
                self.correction_touches.clear();
                self.pro.t9_lock = None;
                self.expire(host);
                self.composition.clear();
                if let Err(error) = self.transaction.cancel() {
                    let _ =
                        self.transaction
                            .refresh(std::ops::Range { start: 1, end: 0 }, "", "", "");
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
                if !self.daily.preferences.is_empty() {
                    self.daily_reorder()?;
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
                // An unchanged full-input mixed candidate is already present as the
                // raw escape (ID 0). A prefix with its own consumption is not a duplicate.
                let output = if candidate.id().0 != 0
                    && candidate.text() == input.text()
                    && candidate.consume_range().end == input.scalar_len()
                {
                    Vec::new()
                } else {
                    vec![candidate]
                };
                self.transaction.publish(request, output)?;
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
                let external_allowed = self.model_layers.l2_nnlm
                    && self.transaction.policy().field == tx::FieldKind::Normal;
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
                let scores = scores.filter(|_| self.model_layers.l2_nnlm);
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
                    Some(self as &dyn rerank::RejectionLookup),
                );
                let request = rerank::RerankRequest {
                    input: &ticket_data.input,
                    candidates: &ticket_data.candidates,
                    signals: &signals,
                };
                let output = if self.rank32_enabled && scores.is_none() {
                    rerank::rerank32_with_mode(
                        &request,
                        self.rank32_models.active(),
                        &self.rank32_stats,
                        self.rank32_schema_id,
                        self.rank32_mode,
                        self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
                    )?
                } else {
                    rerank::WeightedReranker::new(self.rerank_weights)?
                        .rerank_with_scores(&request, scores.as_deref())?
                };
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
            Command::ConfigureRank32 { enabled, model } => {
                if let Some(bytes) = model {
                    self.rank32_models
                        .install(&bytes)
                        .map_err(|_| Error::InvalidInput)?;
                }
                self.rank32_enabled = enabled;
                self.rerank_tickets.clear();
                events.push(Event::Rank32Configured {
                    enabled,
                    model_gen: Id(self.rank32_models.generation),
                });
            }
            Command::ConfigureRank32Shadow { enabled } => {
                self.rank32_shadow = enabled;
            }
            Command::ConfigureRank32Identity { schema_id, mode } => {
                if schema_id.0 == 0 {
                    return Err(Error::InvalidInput);
                }
                self.rank32_schema_id = schema_id.0;
                self.rank32_mode = mode;
                self.rerank_tickets.clear();
            }
            Command::RollbackRank32Model => {
                if !self.rank32_models.rollback() {
                    return Err(Error::InvalidState);
                }
                self.rerank_tickets.clear();
                events.push(Event::Rank32Configured {
                    enabled: self.rank32_enabled,
                    model_gen: Id(self.rank32_models.generation),
                });
            }
            Command::ClearRank32Learning => {
                self.rank32_stats.clear();
                self.rank32_learning_ids.clear();
            }
            Command::Rank32LearningStats => {
                let count = self
                    .rank32_stats
                    .len(self.transaction.policy())
                    .map_err(|_| Error::PrivacyDenied)?;
                events.push(Event::Rank32LearningStats {
                    events: count as u32,
                });
            }
            Command::UndoRank32Learning { operation } => {
                self.rank32_stats
                    .undo(self.transaction.policy(), operation.0)
                    .map_err(|_| Error::PrivacyDenied)?;
            }
            Command::RejectRank32 { reading, word } => {
                if !self.transaction.policy().permits(tx::DataUse::Learning)
                    || self.transaction.snapshot().is_some_and(|s| {
                        s.candidates().iter().any(|c| {
                            c.is_external_context()
                                && (c.text() == word
                                    || self.pro.originals.get(c.text()) == Some(&word))
                        })
                    })
                {
                    return Err(Error::PrivacyDenied);
                }
                let key = rerank::personal::Key::new(
                    rerank::personal::Namespace::Learned,
                    self.rank32_schema_id,
                    self.rank32_mode,
                    &reading,
                    &word,
                    None,
                )
                .ok_or(Error::InvalidInput)?;
                let id = self
                    .rank32_stats
                    .reject(
                        self.transaction.policy(),
                        key,
                        self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
                        false,
                    )
                    .map_err(|_| Error::Limit)?;
                events.push(Event::Rank32LearningChanged { operation: Id(id) });
            }
            Command::ConfigureCorrection {
                layout_gen,
                schema_gen,
                syllables,
                keys,
                clusters,
            } => {
                use crate::ime_correction as c;
                if self
                    .correction_schema
                    .as_ref()
                    .is_some_and(|(g, _)| schema_gen.0 <= *g)
                    || self
                        .correction_geometry
                        .as_ref()
                        .is_some_and(|g| layout_gen.0 <= g.generation)
                {
                    return Err(Error::StaleScope);
                }
                if syllables.len() > 512 || keys.len() > 26 || clusters.len() > 4 {
                    return Err(Error::Limit);
                }
                let syllables: Vec<_> = syllables.iter().map(String::as_str).collect();
                let trie = c::Syllables::new(if syllables.is_empty() {
                    crate::ime_pro::syllables()
                } else {
                    &syllables
                })
                .ok_or(Error::InvalidInput)?;
                let geometry = c::Geometry::new(
                    keys.into_iter()
                        .map(|k| c::KeyGeometry {
                            letter: k.letter,
                            center: k.center,
                            hit: c::Rect {
                                min: k.min,
                                max: k.max,
                            },
                            cluster: k.cluster,
                        })
                        .collect(),
                    clusters
                        .into_iter()
                        .map(|r| c::Rect {
                            min: r.min,
                            max: r.max,
                        })
                        .collect(),
                    layout_gen.0,
                )
                .ok_or(Error::InvalidInput)?;
                self.correction_schema = Some((schema_gen.0, trie));
                self.correction_geometry = Some(geometry);
                self.correction_work = Some(c::Workspace::default());
                self.rerank_tickets.clear();
            }
            Command::CorrectionTapFinal {
                scope,
                layout_gen,
                sequence,
                raw_offset,
                letter,
                point,
                pointer_count,
                cancelled,
            } => {
                self.advanced(scope)?;
                let stamp = self.correction_stamp();
                let accepted = self.correction_touches.tap_final(
                    stamp,
                    sequence.0,
                    raw_offset as usize,
                    letter,
                    crate::ime_correction::Observation {
                        layout_gen: layout_gen.0,
                        point,
                        quality: 1.0,
                    },
                    pointer_count,
                    cancelled,
                );
                if !accepted {
                    return Ok(());
                }
                if self.correction_geometry.is_none() || self.correction_schema.is_none() {
                    self.correction_touches.clear();
                    return Ok(());
                }
                // Shadow search only: no resolver, candidate publication, Rime mutation or write.
                self.apply(
                    Command::CorrectionShadow {
                        scope,
                        layout_gen,
                        schema_gen: Id(stamp.schema_gen),
                        model_gen: Id(stamp.model_gen),
                        observations: Vec::new(),
                    },
                    host,
                    events,
                )?;
            }
            Command::CorrectionShadow {
                scope,
                layout_gen,
                schema_gen,
                model_gen,
                observations,
            } => {
                use crate::ime_correction as c;
                if !self
                    .transaction
                    .policy()
                    .permits(tx::DataUse::LocalCandidates)
                {
                    return Err(Error::PrivacyDenied);
                }
                if scope != self.transaction.scope().into() {
                    return Err(Error::StaleScope);
                }
                let (sg, trie) = self.correction_schema.as_ref().ok_or(Error::InvalidState)?;
                let geometry = self
                    .correction_geometry
                    .as_ref()
                    .ok_or(Error::InvalidState)?;
                if *sg != schema_gen.0
                    || geometry.generation != layout_gen.0
                    || self.rank32_models.generation != model_gen.0
                {
                    return Err(Error::StaleScope);
                }
                if observations.len() > 64 {
                    return Err(Error::Limit);
                }
                let mut touches = [None; 64];
                if observations.is_empty() {
                    for (slot, observation) in touches
                        .iter_mut()
                        .zip(self.correction_touches.observations())
                    {
                        *slot = *observation;
                    }
                }
                for t in observations {
                    let i = t.raw_offset as usize;
                    if i >= self.composition.len().min(64)
                        || touches[i].is_some()
                        || t.layout_gen != layout_gen
                        || !t.quality.is_finite()
                        || !(0. ..=1.).contains(&t.quality)
                        || t.point.iter().any(|v| !v.is_finite())
                    {
                        continue;
                    }
                    touches[i] = Some(c::Observation {
                        layout_gen: t.layout_gen.0,
                        point: t.point,
                        quality: t.quality,
                    });
                }
                let stamp = c::Stamp {
                    editor_epoch: scope.generation.0,
                    composition_id: scope.session.0,
                    input_rev: scope.revision.0,
                    layout_gen: layout_gen.0,
                    schema_gen: schema_gen.0,
                    model_gen: model_gen.0,
                };
                let work = self.correction_work.as_mut().ok_or(Error::InvalidState)?;
                let r = work.search(
                    &self.composition,
                    stamp,
                    stamp,
                    trie,
                    Some(geometry),
                    &touches,
                    true,
                    std::time::Duration::from_millis(1),
                );
                events.push(Event::CorrectionShadowReady {
                    scope,
                    raw_valid: !r.exact.is_empty(),
                    repairs: r
                        .repairs
                        .into_iter()
                        .map(|r| CorrectionReadingWire {
                            spelling: r.spelling,
                            boundaries: r.boundaries,
                            edits: r.edits,
                            cost: r.cost,
                            complete: r.complete,
                        })
                        .collect(),
                    fallback: r.fallback.map(|e| format!("{e:?}")),
                    states: work.stats.states,
                    arcs: work.stats.arcs,
                    elapsed_ns: work.stats.elapsed_ns,
                });
            }
            Command::CaptureRejection { revision, chosen } => {
                if !self.transaction.policy().permits(tx::DataUse::Learning)
                    || self.transaction.snapshot().is_some_and(|s| {
                        s.candidates()
                            .iter()
                            .any(|c| c.id().0 == chosen.0 && c.is_external_context())
                    })
                {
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
                self.daily.preferences.clear();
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
            Command::SpatialDecode {
                scope,
                point,
                priors,
                limit,
            } => {
                let policy = self.advanced(scope)?;
                let candidates = spatial::decode_touch(
                    policy,
                    &self.calibration,
                    point,
                    &priors,
                    limit as usize,
                )
                .map_err(|_| Error::InvalidInput)?;
                events.push(Event::SpatialDecoded { scope, candidates });
            }
            Command::PinyinNextLetters {
                scope,
                prefix,
                dictionary,
            } => {
                let policy = self.advanced(scope)?;
                let priors = spatial::next_letter_priors(policy, &prefix, &dictionary)
                    .map_err(|_| Error::InvalidInput)?;
                events.push(Event::NextLetters { scope, priors });
            }
            Command::CalibrateTouch {
                scope,
                intended_key,
                point,
            } => {
                let policy = self.advanced(scope)?;
                if !policy.permits(tx::DataUse::Learning) {
                    return Err(Error::PrivacyDenied);
                }
                self.calibration
                    .observe(policy, &intended_key, point)
                    .map_err(|_| Error::InvalidInput)?;
                events.push(Event::TouchCalibrated {
                    stats: self
                        .calibration
                        .stats(policy)
                        .map_err(|_| Error::PrivacyDenied)?,
                });
            }
            Command::TouchCalibrationStats => {
                events.push(Event::TouchCalibrated {
                    stats: self
                        .calibration
                        .stats(self.transaction.policy())
                        .map_err(|_| Error::PrivacyDenied)?,
                });
            }
            Command::ClearTouchCalibration => {
                self.pending_touch = None;
                self.correction_touches.clear();
                self.calibration.clear();
                events.push(Event::TouchCalibrationCleared);
            }
            Command::NativeGlideDecode {
                scope,
                points,
                english,
                limit,
            } => {
                let policy = self.advanced(scope)?;
                if !(2..=256).contains(&points.len())
                    || points.iter().any(|p| {
                        !p.x.is_finite()
                            || !p.y.is_finite()
                            || !(0.0..=1.0).contains(&p.x)
                            || !(0.0..=1.0).contains(&p.y)
                    })
                {
                    return Err(Error::InvalidInput);
                }
                let dictionary = self.lexicon.glide(&points, english);
                let result = spatial::decode_glide(
                    policy,
                    &self.calibration,
                    &points,
                    &dictionary,
                    limit as usize,
                )
                .map_err(|_| Error::InvalidInput)?;
                events.push(Event::GlideDecoded { scope, result });
            }
            Command::GlideDecode {
                scope,
                points,
                dictionary,
                limit,
            } => {
                let policy = self.advanced(scope)?;
                let result = spatial::decode_glide(
                    policy,
                    &self.calibration,
                    &points,
                    &dictionary,
                    limit as usize,
                )
                .map_err(|_| Error::InvalidInput)?;
                events.push(Event::GlideDecoded { scope, result });
            }
            Command::PredictNext {
                scope,
                dictionary,
                limit,
            } => {
                let policy = self.transaction.policy();
                if !policy.permits(tx::DataUse::LocalCandidates) {
                    return Err(Error::PrivacyDenied);
                }
                let before_owned;
                let before = if self.transaction.snapshot().is_some() {
                    self.advanced(scope)?;
                    self.transaction.context().map(|(b, _)| b).unwrap_or("")
                } else {
                    if scope != self.transaction.scope().into() {
                        return Err(Error::StaleScope);
                    }
                    let evidence = self
                        .transaction
                        .armed_undo_evidence()
                        .ok_or(Error::InvalidState)?;
                    let (state, text) = host.prediction_context().ok_or(Error::Executor)?;
                    self.undo_host_state(state)?;
                    if undo_evidence(state) != evidence || !short_text(&text, 128) {
                        return Err(Error::StaleScope);
                    }
                    before_owned = text;
                    &before_owned
                };
                let dictionary = if dictionary.is_empty() {
                    self.lexicon.predictions(before)
                } else {
                    dictionary
                };
                let mut candidates = prediction::predict(
                    policy,
                    before,
                    &dictionary,
                    &self.learning,
                    limit as usize,
                )
                .map_err(|_| Error::InvalidInput)?;
                if self.pro.config.traditional {
                    traditional_predictions(&mut candidates);
                }
                events.push(Event::Predicted { scope, candidates });
            }
            Command::SuggestSpacing { scope, text, mode } => {
                let policy = self.advanced(scope)?;
                let (before, after) = self.transaction.context().unwrap_or(("", ""));
                let result = prediction::spacing(policy, before, &text, after, mode)
                    .map_err(|_| Error::InvalidInput)?;
                events.push(Event::SpacingSuggested { scope, result });
            }
            Command::SegmentPinyinLocked {
                scope,
                locks,
                dictionary,
                max_edits,
                budget,
            } => {
                let policy = self.advanced(scope)?;
                let snapshot = self.transaction.snapshot().ok_or(Error::StaleScope)?;
                let result = prediction::partial::segment_locked(
                    policy,
                    snapshot.raw().text(),
                    locks,
                    &dictionary,
                    max_edits,
                    budget,
                )
                .map_err(|_| Error::InvalidInput)?;
                events.push(Event::PinyinSegmented { scope, result });
            }
            Command::SegmentPinyin {
                scope,
                dictionary,
                max_edits,
                budget,
            } => {
                let policy = self.advanced(scope)?;
                let raw = self
                    .transaction
                    .snapshot()
                    .ok_or(Error::StaleScope)?
                    .raw()
                    .text();
                let result = prediction::segment(policy, raw, &dictionary, max_edits, budget)
                    .map_err(|_| Error::InvalidInput)?;
                events.push(Event::PinyinSegmented { scope, result });
            }
            Command::ArmUndoCommit {
                token,
                document_revision,
                selection,
                replaced_text,
            } => {
                if !self
                    .transaction
                    .policy()
                    .permits(tx::DataUse::LocalCandidates)
                {
                    return Err(Error::PrivacyDenied);
                }
                if !short_text(&replaced_text, 4096) {
                    return Err(Error::Limit);
                }
                let current = host.inspect()?;
                self.undo_host_state(current)?;
                if current.document_revision != document_revision || current.selection != selection
                {
                    self.transaction.discard_undo();
                    return Err(Error::StaleScope);
                }
                let (range, written) = self.transaction.undo_expectation(token.into())?;
                let span = Span {
                    start: range.start.try_into().map_err(|_| Error::Limit)?,
                    end: range.end.try_into().map_err(|_| Error::Limit)?,
                };
                if !host.verify_undo_receipt(token, current, span, written, &replaced_text) {
                    self.transaction.discard_undo();
                    return Err(Error::StaleScope);
                }
                self.transaction
                    .arm_undo(token.into(), undo_evidence(current), &replaced_text)?;
                self.document_revision = document_revision;
                events.push(Event::UndoArmed);
            }
            Command::SmartBackspace => {
                if !self
                    .transaction
                    .policy()
                    .permits(tx::DataUse::LocalCandidates)
                {
                    return Err(Error::PrivacyDenied);
                }
                let current = host.inspect()?;
                if let Err(e) = self.undo_host_state(current) {
                    self.transaction.discard_undo();
                    return Err(e);
                }
                if current.document_revision != self.document_revision {
                    self.transaction.discard_undo();
                    return Err(Error::StaleScope);
                }
                self.transaction.prepare_undo(undo_evidence(current))?;
                self.expire(host);
                let action = self.transaction.host_write(
                    self.transaction.scope(),
                    self.transaction.replace_anchor(),
                    tx::Target::Verified,
                )?;
                let tx::Dispatch::Write(write) = action else {
                    return Err(Error::InvalidState);
                };
                // Undo has no renderable snapshot: publish its freshly minted authorization
                // to the native final guard BEFORE dispatching the sole write action.
                self.dispatch_write(current, write, host, events)?;
            }
            Command::PlanAi {
                scope,
                operation,
                cursor_before,
            } => self.plan_ai(scope, operation, cursor_before.as_deref(), host, events)?,
            Command::ExtractSmsCode { text } => {
                let code = otp::extract_sms_code(&text).ok_or(Error::InvalidInput)?;
                events.push(Event::SmsCodeCandidate { code });
            }
            Command::ConfigureModelLayers { layers } => {
                if self.model_layers.l2_nnlm != layers.l2_nnlm {
                    self.rerank_tickets.clear();
                }
                if !layers.l3_slm
                    && self.twenty.ai.as_ref().and_then(|ai| ai.worker)
                        == Some(twenty::AiWorker::LocalSlm)
                {
                    self.twenty.ai = None;
                }
                self.model_layers = layers;
            }
            Command::ClaimLocalSlm { ticket } => {
                if !self.model_layers.l3_slm {
                    return Err(Error::PrivacyDenied);
                }
                self.claim_ai(ticket, twenty::AiWorker::LocalSlm, host, events)?;
            }
            Command::ClaimAi { ticket } => {
                self.claim_ai(ticket, twenty::AiWorker::Provider, host, events)?;
            }
            Command::PublishAi { ticket, text } => self.publish_ai(ticket, text, host, events)?,
            Command::ApplyAi { ticket, action } => self.apply_ai(ticket, action, host, events)?,
            Command::CancelAi => self.twenty.ai = None,
            Command::RecommendClipboard { persistent } => {
                self.recommend_clipboard(persistent, host, events)?
            }
            Command::PlanTranslation {
                scope,
                source,
                target,
            } => self.plan_translation(scope, source, target, host, events)?,
            Command::ClaimTranslation { ticket } => self.claim_translation(ticket, host, events)?,
            Command::PublishTranslation { ticket, text } => {
                self.publish_translation(ticket, text, host, events)?
            }
            Command::CancelTranslation => {
                self.fifteen.translation = None;
            }
            Command::CommitTranslation { ticket } => {
                self.commit_translation(ticket, host, events)?
            }
            Command::RecognizeHandwriting {
                scope,
                ink,
                external,
            } => self.recognize_handwriting(scope, ink, external, host, events)?,
            Command::PublishHandwriting { ticket, candidates } => {
                self.publish_handwriting(ticket, candidates, host)?
            }
            Command::ClearHandwriting => self.clear_handwriting(host)?,
            Command::SelectT9 {
                scope,
                input,
                prefix,
            } => {
                self.advanced(scope)?;
                if !self.pro.config.t9 {
                    return Err(Error::InvalidState);
                }
                crate::ime_fourteen::t9(&input, &prefix).map_err(|_| Error::InvalidInput)?;
                if self
                    .transaction
                    .snapshot()
                    .is_none_or(|s| s.raw().text() != input)
                {
                    return Err(Error::StaleScope);
                }
                self.pro.t9_lock = Some((input, prefix, self.document_revision));
                self.expire(host);
                let reservation = self
                    .transaction
                    .reserve_candidates(tx::CandidateSource::Local)?;
                self.transaction
                    .publish_raw_preferred(reservation, vec![])?;
            }
            Command::SetScript { traditional } => {
                self.advanced(self.transaction.scope().into())?;
                self.undo_host_state(self.inspect(host)?)?;
                self.set_script(traditional, host)?;
            }
            Command::ClipboardAdd { text, sensitive } => {
                self.clipboard_add(text, sensitive, host, events)?
            }
            Command::ClipboardList => self.clipboard_list(host, events)?,
            Command::ClipboardPin { id, pinned } => {
                self.clipboard_gate(host)?;
                self.pro
                    .clipboard
                    .pin(id.0, pinned)
                    .map_err(|_| Error::InvalidInput)?;
                self.clipboard_list(host, events)?;
            }
            Command::ClipboardDelete { id } => {
                self.clipboard_gate(host)?;
                self.pro
                    .clipboard
                    .delete(id.0)
                    .map_err(|_| Error::InvalidInput)?;
                self.clipboard_list(host, events)?;
            }
            Command::ClipboardClear => {
                self.clipboard_gate(host)?;
                self.pro.clipboard.clear();
                self.clipboard_list(host, events)?;
            }
            Command::ClipboardPaste { id } => self.clipboard_paste(id, host, events)?,
            Command::ConfigureCandidateRoute { route } => {
                self.pro.pending = None;
                self.candidate_route = route;
            }
            Command::ConfigurePro { config } => self.configure_pro(config, host)?,
            Command::PlanPro {
                scope,
                input,
                english,
            } => self.plan_pro(scope, input, english, host, events)?,
            Command::PlanHostCandidates {
                scope,
                input,
                english,
            } => self.plan_host_candidates(scope, input, english, host, events)?,
            Command::PublishPrimary {
                ticket,
                results,
                evidence,
                clock,
            } => self.publish_primary(ticket, results, evidence, clock, host, events)?,
            Command::PublishPro {
                ticket,
                results,
                evidence,
                clock,
            } => self.publish_pro(ticket, results, evidence, clock, host, events)?,
            Command::CandidatePage { revision, page } => self.daily_page(revision, page, events)?,
            Command::CandidateAction {
                revision,
                candidate,
                action,
            } => self.daily_candidate(revision, candidate, action, host)?,
            Command::Punctuation { symbol, language } => {
                self.daily_punctuation(&symbol, language, host, events)?
            }
            Command::MoveCursor { delta } => self.daily_cursor(delta, host, events)?,
            Command::OfferSuggestions { text } => self.daily_offer(&text, host, events)?,
            Command::ConsumeSuggestion { offer, index } => {
                self.daily_consume(offer, index, host, events)?
            }
            Command::DeleteGesture { steps, words } => {
                self.delete_gesture(steps, words, host, events)?
            }
            Command::ArmDeleteGesture => self.arm_delete_gesture(host)?,
            Command::ClearField => self.clear_field(host, events)?,
            Command::RestoreClearField => self.restore_clear_field(host, events)?,
            Command::ArmClearField => self.arm_clear_field(host)?,
            Command::DeleteBackward => {
                self.advanced(self.transaction.scope().into())?;
                let current = self.inspect(host)?;
                self.undo_host_state(current)?;
                let Some((range, expected)) = host.deletion_target(current)? else {
                    events.push(Event::BackspaceNoop);
                    return Ok(());
                };
                self.transaction
                    .prepare_delete(range.start as usize..range.end as usize, expected)?;
                self.expire(host);
                let tx::Dispatch::Write(write) = self.transaction.host_write(
                    self.transaction.scope(),
                    self.transaction.replace_anchor(),
                    tx::Target::Verified,
                )?
                else {
                    return Err(Error::InvalidState);
                };
                self.dispatch_write(current, write, host, events)?;
            }
            Command::RestoreUndoEditing {
                document_revision,
                selection,
                before,
                after,
            } => {
                if !self
                    .transaction
                    .policy()
                    .permits(tx::DataUse::LocalCandidates)
                {
                    return Err(Error::PrivacyDenied);
                }
                if !short_text(&before, 128) || !short_text(&after, 128) {
                    self.transaction.discard_undo();
                    return Err(Error::Limit);
                }
                let current = host.inspect()?;
                if let Err(e) = self.undo_host_state(current) {
                    self.transaction.discard_undo();
                    return Err(e);
                }
                if current.document_revision != document_revision || current.selection != selection
                {
                    self.transaction.discard_undo();
                    return Err(Error::StaleScope);
                }
                self.transaction
                    .restore_undo(undo_evidence(current), &before, &after)?;
                self.expire(host);
                self.document_revision = document_revision;
                self.composition = self
                    .transaction
                    .snapshot()
                    .ok_or(Error::InvalidState)?
                    .raw()
                    .text()
                    .to_owned();
                events.push(Event::UndoRestored);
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
                self.presses.insert(id, (lock, candidate.is_some()));
                events.push(Event::PressLocked { press: id });
            }
            Command::CommitPress { press, learning } => {
                let (lock, explicit) = self.presses.remove(&press).ok_or(Error::StaleHandle)?;
                self.commit_explicit(lock, learning, explicit, host, events)?;
            }
            Command::CommitTouchRaw { revision } => {
                let lock = self.daily_spacing_press(revision, Some(Id(0)))?;
                self.commit_mode(
                    lock,
                    Some(LearningIntent::FrequentWord),
                    true,
                    true,
                    host,
                    events,
                )?;
            }
            Command::LockAndCommit {
                revision,
                candidate,
                learning,
            } => {
                let lock = self.daily_spacing_press(revision, candidate)?;
                self.commit_explicit(lock, learning, candidate.is_some(), host, events)?;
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
                let id = id.parse()?;
                self.learning.undo(id).map_err(|_| Error::Learning)?;
                if let Some(sidecar) = self.rank32_learning_ids.remove(&id) {
                    let _ = self.rank32_stats.undo(self.transaction.policy(), sidecar);
                }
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
                self.rank32_stats.forget_word(key.word());
            }
            Command::DeleteAllLearning => {
                self.learning.delete_all().map_err(|_| Error::Learning)?;
                self.rank32_stats.clear();
                self.rank32_learning_ids.clear();
                self.rejection.clear_all();
                self.daily = daily::DailyState::default();
            }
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
    fn advanced(&self, scope: Scope) -> Result<tx::PrivacyPolicy, Error> {
        let policy = self.transaction.policy();
        if !policy.permits(tx::DataUse::LocalCandidates) {
            return Err(Error::PrivacyDenied);
        }
        if scope != self.transaction.scope().into() || self.transaction.snapshot().is_none() {
            return Err(Error::StaleScope);
        }
        if matches!(
            self.transaction.phase(),
            tx::Phase::PendingCommit
                | tx::Phase::HostWrite
                | tx::Phase::Retryable
                | tx::Phase::OutcomeUnknown
        ) {
            return Err(Error::Busy);
        }
        Ok(policy)
    }
    fn undo_host_state(&self, state: HostState) -> Result<(), Error> {
        if self.editor != Some(state.editor)
            || state.field != self.editor_field
            || !state.verified
            || state.composing_region
        {
            return Err(Error::StaleScope);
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
            || actual.field != self.editor_field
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
        self.commit_explicit(lock, intent, false, host, events)
    }
    fn commit_explicit(
        &mut self,
        lock: tx::PressLock,
        intent: Option<LearningIntent>,
        explicit: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        self.commit_mode(lock, intent, explicit, false, host, events)
    }
    fn commit_mode(
        &mut self,
        lock: tx::PressLock,
        intent: Option<LearningIntent>,
        explicit: bool,
        calibrate: bool,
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
                self.pending_explicit = explicit;
                self.pending_touch = None;
                if calibrate
                    && write.candidate_id.0 == 0
                    && write.text() == self.composition
                    && self.transaction.policy().permits(tx::DataUse::Learning)
                {
                    let observations = self.correction_touches.observations();
                    let samples: Option<Vec<_>> = self
                        .composition
                        .bytes()
                        .enumerate()
                        .map(|(i, key)| {
                            let point = observations.get(i)?.as_ref()?.point;
                            Some((
                                key,
                                spatial::Point {
                                    x: f64::from(point[0]) / 10.,
                                    y: f64::from(point[1]) / 3.,
                                },
                            ))
                        })
                        .collect();
                    self.pending_touch = samples.map(|points| (write.token, points));
                }
                self.pending_rank32_attribution = if self.rank32_enabled
                    && explicit
                    && write.candidate_id.0 != 0
                    && self.transaction.policy().permits(tx::DataUse::Learning)
                    && self.rank32_journal.as_ref().is_none_or(|j| j.is_loaded())
                {
                    let reading: String = self
                        .composition
                        .chars()
                        .take(write.consume_range.end)
                        .collect();
                    rerank::personal::Key::new(
                        rerank::personal::Namespace::Learned,
                        self.rank32_schema_id,
                        self.rank32_mode,
                        &reading,
                        write.text(),
                        None,
                    )
                    .map(|key| (write.token, key))
                } else {
                    None
                };
                self.send_write(state, write, host, events)?;
            }
        }
        Ok(())
    }
    fn dispatch_write(
        &mut self,
        state: HostState,
        write: tx::HostWrite,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        host.bind_scope(Some(write.scope.into()));
        self.send_write(state, write, host, events)
    }

    fn send_write(
        &mut self,
        state: HostState,
        write: tx::HostWrite,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        let token = write.token;
        self.active_write = Some((write.scope, write.candidate_id, write.kind));
        events.push(Event::WriteDispatched {
            token: token.into(),
        });
        if let HostOutcome::Immediate(outcome) = host.write_once(state, write) {
            self.ack(token, outcome, host, events)?;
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
        let same_editor = active.is_some_and(|(scope, _, _)| {
            scope.session_id == self.transaction.scope().session_id
                && scope.editor_generation == self.transaction.scope().editor_generation
        });
        let was_raw = active.is_some_and(|(_, candidate, kind)| {
            candidate == tx::CandidateId(0) && kind == tx::WriteKind::Commit
        });
        // Use the immutable dispatch-time semantic key, never current configuration or a
        // refreshed candidate list. Unknown attribution has no learning fallback.
        let rank32_key = if self.transaction.policy().permits(tx::DataUse::Learning)
            && self.rank32_journal.as_ref().is_none_or(|j| j.is_loaded())
        {
            self.pending_rank32_attribution
                .as_ref()
                .filter(|(t, _)| *t == token)
                .map(|(_, key)| key.clone())
        } else {
            None
        };
        let consumed = match self.transaction.ack(token, outcome) {
            Ok(consumed) => consumed,
            Err(error) => {
                // A stale/duplicate ack must not leave a capture that a later raw ack claims.
                self.pending_rejection = None;
                return Err(error.into());
            }
        };
        let policy = self.transaction.policy();
        if let Some((expected, points)) = self.pending_touch.take() {
            if expected == token
                && same_editor
                && was_raw
                && outcome == tx::WriteResult::Applied
                && policy.permits(tx::DataUse::Learning)
            {
                for (key, point) in points {
                    let _ = self
                        .calibration
                        .observe(policy, &char::from(key).to_string(), point);
                }
            }
        }
        self.daily.symbols.ack(
            token,
            outcome == tx::WriteResult::Applied && same_editor,
            self.transaction.policy().permits(tx::DataUse::Learning),
        );
        if outcome != tx::WriteResult::OutcomeUnknown {
            self.active_write = None;
            self.pending_rank32_attribution = None;
        }
        if let Some(sample) = self.transaction.take_learning() {
            if let Some(intent) = self.pending_learning.take() {
                let class = match &intent {
                    learning::Semantics::FrequentWord => learning::Class::FrequentWord,
                    learning::Semantics::PersonalCorrection { .. } => {
                        learning::Class::PersonalCorrection
                    }
                    learning::Semantics::Association { .. } => learning::Class::Association,
                };
                let mut sidecar_id = None;
                if let Some(key) = rank32_key
                    .filter(|_| sample.candidate_id().0 != 0 && !self.learning.is_paused(class))
                {
                    // Exact path is unknown in this bridge; never infer it from text/comment.
                    match self.rank32_stats.record(
                        &sample,
                        &self.transaction,
                        key,
                        self.rank32_base_day + self.rank32_started.elapsed().as_secs_f64() / 86400.,
                        self.pending_explicit,
                        false,
                    ) {
                        Ok(Some(id)) => sidecar_id = Some(id),
                        Ok(None) => (),
                        Err(_) => {
                            self.rank32_learning_failures =
                                self.rank32_learning_failures.saturating_add(1);
                            events.push(Event::Rank32LearningFailure {
                                total: Id(self.rank32_learning_failures),
                            });
                        }
                    }
                }
                let original = if active
                    .is_some_and(|(_, id, kind)| id.0 != 0 && kind == tx::WriteKind::Commit)
                {
                    self.pro.originals.get(sample.text()).map(String::as_str)
                } else {
                    None
                };
                match self
                    .learning
                    .record_word(sample, &self.transaction, intent, original)
                {
                    Ok(id) => {
                        if let Some(sidecar) = sidecar_id {
                            // Sidecar undo history slides; its cross-store identity map must too.
                            let floor =
                                sidecar.saturating_sub(rerank::personal::Store::MAX_EVENTS as u64);
                            self.rank32_learning_ids.retain(|_, event| *event > floor);
                            self.rank32_learning_ids.insert(id, sidecar);
                            events.push(Event::Rank32LearningChanged {
                                operation: Id(sidecar),
                            });
                        }
                        events.push(Event::Learned { id: id.into() });
                    }
                    Err(_) => {
                        if let Some(sidecar) = sidecar_id {
                            let _ = self.rank32_stats.undo(self.transaction.policy(), sidecar);
                        }
                        events.push(Event::LearningRejected);
                    }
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
fn undo_evidence(s: HostState) -> tx::UndoEvidence {
    tx::UndoEvidence {
        document_revision: s.document_revision.0,
        selection_start: s.selection.start as usize,
        selection_end: s.selection.end as usize,
    }
}
fn short_text(s: &str, limit: usize) -> bool {
    s.chars().take(limit + 1).count() <= limit
}

// Convert only the bounded, ranked output. Keep the original context and
// learning evidence, including the first row when two spellings converge.
fn traditional_predictions(rows: &mut Vec<prediction::Prediction>) {
    let mut seen = std::collections::HashSet::new();
    rows.retain_mut(|row| {
        if !row.text.is_ascii() {
            row.text = crate::ime_fourteen::script(&row.text, true);
        }
        !row.text.is_empty() && short_text(&row.text, 128) && seen.insert(row.text.clone())
    });
}

#[cfg(test)]
#[test]
fn traditional_predictions_keep_first_evidence() {
    let mut rows = ["预报", "預報", "变化", "OpenLess", "人"]
        .into_iter()
        .enumerate()
        .map(|(i, text)| prediction::Prediction {
            text: text.into(),
            score: 90 - i as u32,
            context_scalars: 4 - i,
            personal_count: i,
        })
        .collect();
    traditional_predictions(&mut rows);
    let labels: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(labels, ["預報", "變化", "OpenLess", "人"]);
    assert_eq!(rows[0].score, 90);
    assert_eq!(rows[0].context_scalars, 4);
    assert_eq!(rows[0].personal_count, 0);
}

mod calculator;
mod context;
mod daily;
mod delete_gesture;
mod fifteen;
mod input_modes;
mod lexicon;
mod otp;
mod pro;
mod symbols;
#[cfg(test)]
mod tests;
mod twenty;
