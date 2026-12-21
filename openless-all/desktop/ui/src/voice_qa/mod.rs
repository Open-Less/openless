use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputEvent, InputState};
use openless_core::{
    BackendError, BackendErrorCode, BackendEvent, BackendEventKind, DictationPhase, SessionId,
    ask::{
        AskActivity, AskAttachment, AskCancellation, AskCompositionContext, AskContext,
        AskEventKind, AskIntentMode, AskOptions, AskPreparation, AskSearchStatus, AskSessionFence,
        AskSnapshot, AskSource, AskSubmit, AskTurnKey, AskTurnStatus, AttachmentReader,
        ContextProvider, ExternalSelection, StandaloneQaService,
    },
    assistant_api::{AssistantContextProvider, AssistantContextQuery, AssistantContextResult},
};
use uuid::Uuid;

use crate::{Desktop, locale::Language, shell::Workspace, tool_window::ToolWindow, widgets::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceQaGesture {
    Start { gesture_id: u64 },
    StopAndSubmit { gesture_id: u64 },
    Cancel { gesture_id: u64 },
    Dismiss { gesture_id: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceQaPhase {
    Recognizing,
    Submitting,
    Streaming,
    Done,
    Error {
        code: &'static str,
        message: String,
        retryable: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct VoiceQaTurnEntry {
    pub(crate) turn_id: Option<Uuid>,
    pub(crate) question: String,
    pub(crate) attachment_ids: Vec<Uuid>,
    pub(crate) answer: String,
    pub(crate) activity: Option<AskActivity>,
    pub(crate) search_status: AskSearchStatus,
    pub(crate) sources: Vec<AskSource>,
    pub(crate) error: Option<String>,
    pub(crate) completed: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct VoiceQaWindowState {
    pub(crate) gesture_id: u64,
    pub(crate) epoch: u64,
    pub(crate) conversation_id: Option<Uuid>,
    pub(crate) phase: VoiceQaPhase,
    pub(crate) turns: Vec<VoiceQaTurnEntry>,
}

struct ActiveRecording {
    gesture_id: u64,
    id: SessionId,
    epoch: u64,
    cancelled: Arc<AtomicBool>,
    stopping: bool,
    stop_dispatched: bool,
    conversation_id: Option<Uuid>,
}

struct NoopContext;
impl ContextProvider for NoopContext {
    fn context(&self, _: AskTurnKey, _: AskCancellation) -> BoxFuture<'_, Result<AskContext, BackendError>> {
        Box::pin(async {
            Ok(AskContext { static_version: String::new(), static_instructions: String::new(), facts: Vec::new(), missing: Vec::new() })
        })
    }
}

struct NoopAssistantContext;
impl AssistantContextProvider for NoopAssistantContext {
    fn read(&self, _: AskTurnKey, _: AssistantContextQuery, _: AskCancellation) -> BoxFuture<'_, Result<AssistantContextResult, BackendError>> {
        Box::pin(async { Ok(AssistantContextResult::Unavailable { reason: "voiceQaIsolated".into() }) })
    }
}

struct NoopAttachments;
impl AttachmentReader for NoopAttachments {
    fn acquire(&self, _: AskTurnKey, attachment_ids: &[Uuid]) -> Result<Vec<AskAttachment>, BackendError> {
        if attachment_ids.is_empty() {
            Ok(Vec::new())
        } else {
            Err(BackendError::new(BackendErrorCode::Unsupported, "askAttachmentsUnsupported"))
        }
    }
    fn end_conversation(&self, _: Uuid) {}
}

#[derive(Default)]
pub(crate) struct VoiceQa {
    service: Option<StandaloneQaService>,
    fence: Arc<AskSessionFence>,
    epoch: Arc<AtomicU64>,
    active_recording: Option<ActiveRecording>,
    active_gesture_id: Option<u64>,
    window: Option<ToolWindow<VoiceQaView>>,
    window_view: Option<WeakEntity<VoiceQaView>>,
    state: Option<VoiceQaWindowState>,
    submitted_recordings: VecDeque<SessionId>,
    suppressed_capsules: VecDeque<SessionId>,
    known_recordings: VecDeque<SessionId>,
    event_task: Option<Task<()>>,
}

impl VoiceQa {
    pub(crate) fn preparation() -> AskPreparation {
        AskPreparation {
            intent_mode: AskIntentMode::DirectAnswer,
            selection: ExternalSelection::None,
            writer: None,
            clipboard: None,
            original_context: AskCompositionContext::default(),
            selection_context: AskCompositionContext::default(),
            recent_voice: Vec::new(),
        }
    }

    pub(crate) fn recognizes_recording(&self, id: SessionId) -> bool {
        self.active_recording
            .as_ref()
            .is_some_and(|rec| rec.id == id)
            || self.known_recordings.contains(&id)
    }

    pub(crate) fn capsule_is_suppressed(&self, id: SessionId) -> bool {
        self.suppressed_capsules.contains(&id)
    }

    fn remember_recording(&mut self, id: SessionId) {
        if !self.known_recordings.contains(&id) {
            self.known_recordings.push_back(id);
            if self.known_recordings.len() > 32 {
                self.known_recordings.pop_front();
            }
        }
    }

    fn suppress_capsule(&mut self, id: SessionId) {
        if !self.suppressed_capsules.contains(&id) {
            self.suppressed_capsules.push_back(id);
            if self.suppressed_capsules.len() > 32 {
                self.suppressed_capsules.pop_front();
            }
        }
    }

    fn bump_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    fn claim_submission(&mut self, id: SessionId) -> bool {
        claim_unique_recording(&mut self.submitted_recordings, id)
    }

    fn ensure_service(&mut self, core: &openless_core::OpenLessBackend) -> StandaloneQaService {
        self.service
            .get_or_insert_with(|| {
                core.create_standalone_ask(
                    Arc::new(NoopContext),
                    Arc::new(NoopAssistantContext),
                    Arc::new(NoopAttachments),
                )
            })
            .clone()
    }

    fn push_view_state(&self, cx: &mut App) {
        if let (Some(view), Some(state)) = (&self.window_view, &self.state) {
            let next = state.clone();
            let _ = view.update(cx, |v, cx| {
                v.state = next;
                cx.notify();
            });
        }
    }
}

fn claim_unique_recording(submitted: &mut VecDeque<SessionId>, id: SessionId) -> bool {
    if submitted.contains(&id) {
        return false;
    }
    submitted.push_back(id);
    if submitted.len() > 32 {
        submitted.pop_front();
    }
    true
}

pub(crate) fn normalize_voice_qa_transcript(polished: &str, raw: &str) -> Option<String> {
    let trimmed = polished.trim();
    if !trimmed.is_empty() {
        return Some(trimmed.to_string());
    }
    let fallback = raw.trim();
    if !fallback.is_empty() {
        return Some(fallback.to_string());
    }
    None
}

pub(crate) fn classify_voice_qa_error(code: BackendErrorCode, message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    const RULES: &[(&[&str], &str)] = &[
        (&["empty_transcript", "empty transcript"], "empty_transcript"),
        (&["askmodelnotconfigured", "not configured"], "askModelNotConfigured"),
        (&["askmodelprotocolunsupported"], "askModelProtocolUnsupported"),
        (&["asksearchdisabled"], "askSearchDisabled"),
        (&["asksearchprivatequeryblocked"], "askSearchPrivateQueryBlocked"),
        (&["asksearchnoresults"], "askSearchNoResults"),
        (&["asksearchunverified"], "askSearchUnverified"),
        (&["401", "unauthorized", "invalid api key"], "unauthorized"),
        (&["429", "rate limit"], "rate_limited"),
        (&["timeout", "timed out"], "timeout"),
        (&["network", "connection", "dns"], "network"),
    ];
    for (needles, label) in RULES {
        if needles.iter().any(|n| lower.contains(n)) {
            return label;
        }
    }
    match code {
        BackendErrorCode::Busy => "busy",
        BackendErrorCode::PermissionDenied => "permission_denied",
        BackendErrorCode::InvalidArgument => "invalid_argument",
        BackendErrorCode::Provider => "askAsrFailed",
        _ => "ask-voice",
    }
}

fn localized_error(lang: Language, code: &str, fallback: &str) -> SharedString {
    let key = match code {
        "empty_transcript" => "desktop.voiceQaEmptyTranscript",
        "askModelNotConfigured" => "desktop.voiceQaModelNotConfigured",
        "askModelProtocolUnsupported" => "desktop.voiceQaModelUnsupported",
        "askSearchDisabled" => "desktop.voiceQaSearchDisabled",
        "askSearchPrivateQueryBlocked" => "desktop.voiceQaSearchPrivateBlocked",
        "askSearchNoResults" => "desktop.voiceQaSearchNoResults",
        "askSearchUnverified" => "desktop.voiceQaSearchUnverified",
        "unauthorized" => "desktop.voiceQaUnauthorized",
        "rate_limited" => "desktop.voiceQaRateLimited",
        "timeout" => "desktop.voiceQaTimeout",
        "network" => "desktop.voiceQaNetwork",
        _ => "",
    };
    if !key.is_empty()
        && let Some(text) = lang.find(key)
    {
        return text;
    }
    if !fallback.trim().is_empty() {
        fallback.to_owned().into()
    } else {
        lang.t("desktop.voiceQaFailed")
    }
}

fn should_dismiss_gesture(active_gesture_id: Option<u64>, target_gesture_id: u64) -> bool {
    active_gesture_id == Some(target_gesture_id)
}

fn apply_terminal_to_turn(
    state: &mut VoiceQaWindowState,
    turn_index: usize,
    status: &AskTurnStatus,
    error: Option<&BackendError>,
    final_text: Option<&str>,
) {
    let Some(turn) = state.turns.get_mut(turn_index) else { return };
    turn.activity = None;
    turn.completed = true;
    if let Some(text) = final_text {
        turn.answer = text.to_owned();
    }
    match status {
        AskTurnStatus::Completed => {
            turn.error = None;
            state.phase = VoiceQaPhase::Done;
        }
        AskTurnStatus::Cancelled => {
            turn.error = Some("askCancelled".into());
            state.phase = VoiceQaPhase::Error { code: "ask-voice", message: "Cancelled".into(), retryable: true };
        }
        _ => {
            let msg = error.map(|e| e.message.clone()).unwrap_or_default();
            let code = error.map(|e| classify_voice_qa_error(e.code, &e.message)).unwrap_or("ask-voice");
            turn.error = Some(msg.clone());
            state.phase = VoiceQaPhase::Error { code, message: msg, retryable: true };
        }
    }
}

fn resync_turn_from_snapshot(
    state: &mut VoiceQaWindowState,
    turn_index: usize,
    turn_id: Uuid,
    snapshot: &AskSnapshot,
) -> bool {
    let Some(snap) = snapshot.turns.iter().find(|t| t.turn_id == turn_id) else { return true };
    let text = snapshot.messages.iter().find(|m| m.message_id == snap.assistant_message_id).map(|m| m.text.as_str());
    let Some(turn) = state.turns.get_mut(turn_index) else { return true };
    if let Some(text) = text {
        turn.answer = text.to_owned();
    }
    turn.activity = snap.activity;
    turn.search_status = snap.search_status.clone();
    turn.sources = snap.sources.clone();
    if snap.status == AskTurnStatus::Running {
        state.phase = VoiceQaPhase::Streaming;
        false
    } else {
        apply_terminal_to_turn(state, turn_index, &snap.status, snap.error.as_ref(), text);
        true
    }
}

impl Workspace {
    pub(crate) fn voice_qa_gesture(&mut self, gesture: VoiceQaGesture, cx: &mut Context<Self>) {
        match gesture {
            VoiceQaGesture::Start { gesture_id } => self.voice_qa_start(gesture_id, cx),
            VoiceQaGesture::StopAndSubmit { gesture_id } => {
                self.voice_qa_stop_and_submit(gesture_id, cx)
            }
            VoiceQaGesture::Cancel { gesture_id } => self.voice_qa_cancel(Some(gesture_id), cx),
            VoiceQaGesture::Dismiss { gesture_id } => {
                // Fence queued dismissal strictly to the gesture being dismissed so a
                // rapid Fn-dismiss -> Fn+Space follow-up never cancels the new session.
                if should_dismiss_gesture(self.voice_qa.active_gesture_id, gesture_id) {
                    self.voice_qa_dismiss(Some(gesture_id), cx);
                }
            }
        }
    }

    pub(crate) fn voice_qa_intercept_capsule_control(
        &mut self,
        id: SessionId,
        cancel: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(gesture_id) = self
            .voice_qa
            .active_recording
            .as_ref()
            .filter(|rec| rec.id == id)
            .map(|rec| rec.gesture_id)
        else {
            return false;
        };
        if cancel {
            self.desktop.platform.voice_qa_finish(Some(gesture_id));
            self.voice_qa_cancel(Some(gesture_id), cx);
        } else {
            // Keep macOS hotkey state machine synchronized with capsule Confirm stop.
            self.desktop.platform.voice_qa_mark_finalizing(gesture_id);
            self.voice_qa_stop_and_submit(gesture_id, cx);
        }
        true
    }

    fn release_voice_qa_audio_surface(&mut self, id: SessionId) {
        self.voice_qa.suppress_capsule(id);
        if self.overlay.release_audio(id) {
            self.desktop.platform.recording(false, false);
        }
    }

    fn cancel_recording_async(&self, rec: &ActiveRecording) {
        rec.cancelled.store(true, Ordering::Release);
        let core = self.desktop.core.clone();
        let id = rec.id;
        tokio::spawn(async move {
            let _ = core.cancel_dictation(Some(id)).await;
        });
    }

    fn show_voice_qa_error(
        &mut self,
        gesture_id: u64,
        epoch: u64,
        conversation_id: Option<Uuid>,
        code: &'static str,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.voice_qa.state = Some(VoiceQaWindowState {
            gesture_id,
            epoch,
            conversation_id,
            phase: VoiceQaPhase::Error { code, message, retryable: false },
            turns: Vec::new(),
        });
        self.open_or_update_voice_qa_window(gesture_id, cx);
    }

    fn voice_qa_start(&mut self, gesture_id: u64, cx: &mut Context<Self>) {
        if let Some(prev) = self.voice_qa.active_recording.take() {
            self.release_voice_qa_audio_surface(prev.id);
            self.cancel_recording_async(&prev);
        }
        self.voice_qa.fence.revoke();
        self.voice_qa.event_task = None;
        if let Some(win) = self.voice_qa.window.take() {
            win.dismiss(cx);
        }
        self.voice_qa.window_view = None;
        self.voice_qa.state = None;

        let epoch = self.voice_qa.bump_epoch();
        self.voice_qa.active_gesture_id = Some(gesture_id);
        let id = SessionId::new();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.voice_qa.remember_recording(id);
        self.voice_qa.active_recording = Some(ActiveRecording {
            gesture_id, id, epoch, cancelled: cancelled.clone(),
            stopping: false, stop_dispatched: false, conversation_id: None,
        });
        log::info!("[voice-qa] start gesture_id={gesture_id} recording_id={id}");

        let core = self.desktop.core.clone();
        let epoch_ref = self.voice_qa.epoch.clone();
        cx.spawn(async move |view, cx| {
            let mut attempt = 0u8;
            let result = loop {
                let res = core
                    .start_dictation_for_ask_composer(id, || {
                        !cancelled.load(Ordering::Acquire)
                            && epoch_ref.load(Ordering::Acquire) == epoch
                    })
                    .await;
                match res {
                    Err(ref err)
                        if err.code == BackendErrorCode::Busy
                            && attempt < 12
                            && !cancelled.load(Ordering::Acquire)
                            && epoch_ref.load(Ordering::Acquire) == epoch =>
                    {
                        attempt += 1;
                        Timer::after(Duration::from_millis(25)).await;
                    }
                    other => break other,
                }
            };
            if let Err(err) = result {
                let _ = view.update(cx, |s, cx| {
                    s.voice_qa_start_failed(gesture_id, id, epoch, err, cx);
                });
            }
        })
        .detach();
    }

    fn voice_qa_start_failed(
        &mut self,
        gesture_id: u64,
        id: SessionId,
        epoch: u64,
        err: BackendError,
        cx: &mut Context<Self>,
    ) {
        if !self.voice_qa.active_recording.as_ref().is_some_and(|r| {
            r.id == id && r.gesture_id == gesture_id && r.epoch == epoch
        }) {
            return;
        }
        let rec = self.voice_qa.active_recording.take().unwrap();
        self.release_voice_qa_audio_surface(rec.id);
        if rec.cancelled.load(Ordering::Acquire)
            || self.voice_qa.current_epoch() != epoch
            || err.code == BackendErrorCode::Cancelled
        {
            self.desktop.platform.voice_qa_finish(Some(gesture_id));
            return;
        }
        self.dismiss_after(0, cx);
        let code = classify_voice_qa_error(err.code, &err.message);
        self.show_voice_qa_error(gesture_id, epoch, rec.conversation_id, code, err.message, cx);
    }

    fn voice_qa_stop_and_submit(&mut self, gesture_id: u64, cx: &mut Context<Self>) {
        let Some(rec) = self
            .voice_qa
            .active_recording
            .as_mut()
            .filter(|rec| rec.gesture_id == gesture_id)
        else {
            return;
        };
        if rec.stopping || rec.cancelled.load(Ordering::Acquire) {
            return;
        }
        rec.stopping = true;
        let (id, epoch) = (rec.id, rec.epoch);
        let should_dispatch_stop = !rec.stop_dispatched
            && self.desktop.core.snapshot().dictation.session_id == Some(id);
        if should_dispatch_stop {
            rec.stop_dispatched = true;
        }

        self.release_voice_qa_audio_surface(id);
        self.dismiss_after(0, cx);

        let service = self.voice_qa.ensure_service(&self.desktop.core);
        self.voice_qa.fence.revoke();
        let conversation_id = service.open_transient();
        if let Some(rec) = self.voice_qa.active_recording.as_mut() {
            rec.conversation_id = Some(conversation_id);
        }
        self.voice_qa.state = Some(VoiceQaWindowState {
            gesture_id, epoch, conversation_id: Some(conversation_id),
            phase: VoiceQaPhase::Recognizing, turns: Vec::new(),
        });
        self.open_or_update_voice_qa_window(gesture_id, cx);

        if should_dispatch_stop {
            let core = self.desktop.core.clone();
            tokio::spawn(async move {
                if core.snapshot().dictation.session_id == Some(id) {
                    let _ = core.stop_dictation_session(id).await;
                }
            });
        }
    }

    fn voice_qa_cancel(&mut self, gesture_id: Option<u64>, cx: &mut Context<Self>) {
        let matches = self.voice_qa.active_recording.as_ref().is_some_and(|rec| {
            gesture_id.is_none_or(|expected| rec.gesture_id == expected)
        });
        if matches {
            let rec = self.voice_qa.active_recording.take().unwrap();
            self.cancel_recording_async(&rec);
            self.release_voice_qa_audio_surface(rec.id);
            self.dismiss_after(0, cx);
            self.voice_qa_dismiss(Some(rec.gesture_id), cx);
        } else if let Some(gid) = gesture_id
            && should_dismiss_gesture(self.voice_qa.active_gesture_id, gid)
        {
            self.voice_qa_dismiss(Some(gid), cx);
        }
    }

    pub(crate) fn voice_qa_dismiss(&mut self, gesture_id: Option<u64>, cx: &mut Context<Self>) {
        if let Some(gid) = gesture_id
            && self.voice_qa.active_gesture_id != Some(gid)
        {
            return;
        }
        let closing_gesture = gesture_id.or(self.voice_qa.active_gesture_id);
        self.voice_qa.bump_epoch();
        self.voice_qa.fence.revoke();
        self.voice_qa.event_task = None;
        if let Some(rec) = self.voice_qa.active_recording.take() {
            self.cancel_recording_async(&rec);
            self.release_voice_qa_audio_surface(rec.id);
        }
        if let Some(service) = self.voice_qa.service.as_ref() {
            service.cancel_active_turns();
        }
        if let Some(win) = self.voice_qa.window.take() {
            win.dismiss(cx);
        }
        self.voice_qa.window_view = None;
        self.voice_qa.state = None;
        self.voice_qa.active_gesture_id = None;
        self.desktop.platform.voice_qa_finish(closing_gesture);
    }

    pub(crate) fn voice_qa_backend_event(
        &mut self,
        event: &BackendEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(rec_id) = self.voice_qa.active_recording.as_ref().map(|r| r.id) else {
            return false;
        };
        if event.session_id != Some(rec_id) {
            return false;
        }
        match &event.kind {
            BackendEventKind::DictationStateChanged(state) => match state.phase {
                DictationPhase::Starting | DictationPhase::Recording => {
                    if let Some(rec) = self.voice_qa.active_recording.as_mut()
                        && rec.stopping
                        && !rec.stop_dispatched
                    {
                        rec.stop_dispatched = true;
                        let core = self.desktop.core.clone();
                        tokio::spawn(async move {
                            if core.snapshot().dictation.session_id == Some(rec_id) {
                                let _ = core.stop_dictation_session(rec_id).await;
                            }
                        });
                    }
                    false
                }
                DictationPhase::Failed => {
                    let rec = self.voice_qa.active_recording.take().unwrap();
                    self.release_voice_qa_audio_surface(rec.id);
                    self.dismiss_after(0, cx);
                    if rec.cancelled.load(Ordering::Acquire)
                        || self.voice_qa.current_epoch() != rec.epoch
                    {
                        self.desktop.platform.voice_qa_finish(Some(rec.gesture_id));
                        return true;
                    }
                    let reason = state.message.as_deref().unwrap_or("processing");
                    let code = classify_voice_qa_error(BackendErrorCode::Provider, reason);
                    self.show_voice_qa_error(
                        rec.gesture_id, rec.epoch, rec.conversation_id, code, reason.to_owned(), cx,
                    );
                    true
                }
                DictationPhase::Cancelled => {
                    let rec = self.voice_qa.active_recording.take().unwrap();
                    self.release_voice_qa_audio_surface(rec.id);
                    self.dismiss_after(0, cx);
                    if self.voice_qa.current_epoch() == rec.epoch {
                        self.voice_qa_dismiss(Some(rec.gesture_id), cx);
                    } else {
                        self.desktop.platform.voice_qa_finish(Some(rec.gesture_id));
                    }
                    true
                }
                _ => {
                    self.release_voice_qa_audio_surface(rec_id);
                    true
                }
            },
            BackendEventKind::DictationCompleted(done) => {
                let rec = self.voice_qa.active_recording.take().unwrap();
                self.release_voice_qa_audio_surface(rec.id);
                self.dismiss_after(0, cx);
                if rec.cancelled.load(Ordering::Acquire)
                    || self.voice_qa.current_epoch() != rec.epoch
                {
                    self.desktop.platform.voice_qa_finish(Some(rec.gesture_id));
                    return true;
                }
                let Some(question) =
                    normalize_voice_qa_transcript(&done.polished_text, &done.raw_text)
                else {
                    self.show_voice_qa_error(
                        rec.gesture_id, rec.epoch, rec.conversation_id, "empty_transcript", String::new(), cx,
                    );
                    return true;
                };
                if !self.voice_qa.claim_submission(rec.id) {
                    return true;
                }
                let conversation_id = rec.conversation_id.unwrap_or_else(|| {
                    self.voice_qa.ensure_service(&self.desktop.core).open_transient()
                });
                self.voice_qa_submit_question(
                    rec.gesture_id, rec.epoch, conversation_id,
                    format!("voice-qa:{}", rec.id), question, Vec::new(), false, cx,
                );
                true
            }
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn voice_qa_submit_question(
        &mut self,
        gesture_id: u64,
        epoch: u64,
        conversation_id: Uuid,
        client_request_id: String,
        question: String,
        attachment_ids: Vec<Uuid>,
        replace_last_turn: bool,
        cx: &mut Context<Self>,
    ) {
        let trimmed = question.trim().to_string();
        if trimmed.is_empty() || self.voice_qa.current_epoch() != epoch {
            return;
        }
        if self.voice_qa.state.as_ref().is_some_and(|s| {
            matches!(s.phase, VoiceQaPhase::Submitting | VoiceQaPhase::Streaming)
        }) {
            return;
        }
        let service = self.voice_qa.ensure_service(&self.desktop.core);
        let state = self
            .voice_qa
            .state
            .get_or_insert_with(|| VoiceQaWindowState {
                gesture_id,
                epoch,
                conversation_id: Some(conversation_id),
                phase: VoiceQaPhase::Submitting,
                turns: Vec::new(),
            });
        state.conversation_id = Some(conversation_id);
        state.phase = VoiceQaPhase::Submitting;
        let entry = VoiceQaTurnEntry {
            turn_id: None,
            question: trimmed.clone(),
            attachment_ids: attachment_ids.clone(),
            answer: String::new(),
            activity: Some(AskActivity::Thinking),
            search_status: AskSearchStatus::Idle,
            sources: Vec::new(),
            error: None,
            completed: false,
        };
        if replace_last_turn && let Some(last) = state.turns.last_mut() {
            *last = entry;
        } else {
            state.turns.push(entry);
        }
        let turn_index = state.turns.len() - 1;
        self.open_or_update_voice_qa_window(gesture_id, cx);

        let epoch_ref = self.voice_qa.epoch.clone();
        let cancellation = self
            .voice_qa
            .fence
            .issue()
            .requiring(move || epoch_ref.load(Ordering::Acquire) == epoch);
        let current_epoch_ref = self.voice_qa.epoch.clone();
        let request = AskSubmit {
            conversation_id,
            client_request_id,
            text: trimmed,
            attachment_ids,
            options: AskOptions {
                deep_thinking: false,
            },
        };
        let mut events = service.subscribe();
        let task = cx.spawn(async move |view, cx| {
            let submit_result = service
                .submit_prepared_guarded(
                    request,
                    || async { Ok(VoiceQa::preparation()) },
                    move || current_epoch_ref.load(Ordering::Acquire) == epoch,
                    cancellation,
                )
                .await;
            let turn_id = match submit_result {
                Ok(turn_id) => turn_id,
                Err(err) => {
                    let _ = view.update(cx, |s, cx| {
                        if s.voice_qa.current_epoch() != epoch
                            || err.code == BackendErrorCode::Cancelled
                        {
                            return;
                        }
                        let code = classify_voice_qa_error(err.code, &err.message);
                        if let Some(state) = s.voice_qa.state.as_mut() {
                            if let Some(turn) = state.turns.get_mut(turn_index) {
                                turn.error = Some(err.message.clone());
                                turn.activity = None;
                                turn.completed = true;
                            }
                            state.phase = VoiceQaPhase::Error {
                                code,
                                message: err.message,
                                retryable: true,
                            };
                        }
                        s.voice_qa.push_view_state(cx);
                    });
                    return;
                }
            };
            let _ = view.update(cx, |s, cx| {
                if s.voice_qa.current_epoch() != epoch {
                    return;
                }
                if let Some(state) = s.voice_qa.state.as_mut() {
                    if let Some(turn) = state.turns.get_mut(turn_index) {
                        turn.turn_id = Some(turn_id);
                    }
                    state.phase = VoiceQaPhase::Streaming;
                }
                s.voice_qa.push_view_state(cx);
            });

            let mut last_sequence = 0u64;
            loop {
                match events.recv().await {
                    Ok(ev)
                        if ev.conversation_id == conversation_id
                            && ev.turn_id == Some(turn_id) =>
                    {
                        if ev.sequence <= last_sequence {
                            continue;
                        }
                        last_sequence = ev.sequence;
                        let mut finished = false;
                        let _ = view.update(cx, |s, cx| {
                            if s.voice_qa.current_epoch() != epoch {
                                finished = true;
                                return;
                            }
                            let Some(state) = s.voice_qa.state.as_mut() else {
                                finished = true;
                                return;
                            };
                            let Some(turn) = state.turns.get_mut(turn_index) else {
                                finished = true;
                                return;
                            };
                            match &ev.kind {
                                AskEventKind::AnswerDelta { delta, .. } => {
                                    turn.answer.push_str(delta);
                                    state.phase = VoiceQaPhase::Streaming;
                                }
                                AskEventKind::Activity { activity } => {
                                    turn.activity = Some(*activity);
                                }
                                AskEventKind::Search { status, .. } => {
                                    turn.search_status = status.clone();
                                }
                                AskEventKind::Source { source, .. } => {
                                    if let Some(existing) = turn
                                        .sources
                                        .iter_mut()
                                        .find(|s| s.source_id == source.source_id)
                                    {
                                        *existing = source.clone();
                                    } else {
                                        turn.sources.push(source.clone());
                                    }
                                }
                                AskEventKind::Terminal { status, error, text } => {
                                    finished = true;
                                    apply_terminal_to_turn(
                                        state,
                                        turn_index,
                                        status,
                                        error.as_ref(),
                                        text.as_deref(),
                                    );
                                }
                                _ => {}
                            }
                            s.voice_qa.push_view_state(cx);
                        });
                        if finished {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let Ok(snapshot) = service.snapshot(conversation_id) else {
                            break;
                        };
                        last_sequence = last_sequence.max(snapshot.sequence);
                        let mut finished = false;
                        let _ = view.update(cx, |s, cx| {
                            if s.voice_qa.current_epoch() != epoch {
                                finished = true;
                                return;
                            }
                            let Some(state) = s.voice_qa.state.as_mut() else {
                                finished = true;
                                return;
                            };
                            finished =
                                resync_turn_from_snapshot(state, turn_index, turn_id, &snapshot);
                            s.voice_qa.push_view_state(cx);
                        });
                        if finished {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    _ => {}
                }
            }
        });
        self.voice_qa.event_task = Some(task);
    }

    fn open_or_update_voice_qa_window(&mut self, gesture_id: u64, cx: &mut Context<Self>) {
        self.desktop.platform.voice_qa_mark_window_open(gesture_id);
        let Some(state) = self.voice_qa.state.clone() else {
            return;
        };
        if self.voice_qa.window.is_some() && self.voice_qa.window_view.is_some() {
            self.voice_qa.push_view_state(cx);
            return;
        }
        let workspace = cx.weak_entity();
        let desktop = self.desktop.clone();
        let lang = self.lang;
        let p = self.p;
        let title = lang.t("desktop.voiceQaTitle");
        let view_slot: std::rc::Rc<std::cell::RefCell<Option<WeakEntity<VoiceQaView>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(None));
        let view_slot_inner = view_slot.clone();
        match ToolWindow::open(
            title,
            [560., 440.],
            [420., 280.],
            cx,
            move |w, cx| {
                *view_slot_inner.borrow_mut() = Some(cx.weak_entity());
                let input = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder(lang.t("desktop.voiceQaFollowUpPlaceholder"))
                });
                let sub = cx.subscribe_in(&input, w, |view: &mut VoiceQaView, _, event: &InputEvent, w, cx| {
                    if matches!(event, InputEvent::PressEnter { secondary: false }) {
                        view.send_follow_up(w, cx);
                    }
                });
                VoiceQaView {
                    workspace,
                    desktop,
                    state,
                    input,
                    _input_sub: sub,
                    lang,
                    p,
                    copied_at: None,
                }
            },
            |view, _, cx| {
                let gesture_id = view.state.gesture_id;
                let ws = view.workspace.clone();
                cx.defer(move |cx| {
                    let _ = ws.update(cx, |s, cx| {
                        s.voice_qa_dismiss(Some(gesture_id), cx);
                    });
                });
                true
            },
        ) {
            Ok(window) => {
                self.voice_qa.window = Some(window);
                self.voice_qa.window_view = view_slot.borrow_mut().take();
            }
            Err(err) => {
                log::warn!("[voice-qa] failed to open Ask window: {err}");
                self.desktop.platform.voice_qa_finish(Some(gesture_id));
            }
        }
    }
}

pub(crate) struct VoiceQaView {
    workspace: WeakEntity<Workspace>,
    desktop: Arc<Desktop>,
    state: VoiceQaWindowState,
    input: Entity<InputState>,
    _input_sub: Subscription,
    lang: Language,
    p: Palette,
    copied_at: Option<Instant>,
}

impl VoiceQaView {
    fn dismiss(&self, w: &mut Window, cx: &mut Context<Self>) {
        let gesture_id = self.state.gesture_id;
        let ws = self.workspace.clone();
        w.remove_window();
        cx.defer(move |cx| {
            let _ = ws.update(cx, |s, cx| {
                s.voice_qa_dismiss(Some(gesture_id), cx);
            });
        });
    }

    fn send_follow_up(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.state.phase,
            VoiceQaPhase::Recognizing | VoiceQaPhase::Submitting | VoiceQaPhase::Streaming
        ) {
            return;
        }
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(conversation_id) = self.state.conversation_id else {
            return;
        };
        let gesture_id = self.state.gesture_id;
        let epoch = self.state.epoch;
        let ws = self.workspace.clone();
        self.input.update(cx, |input, cx| input.set_value("", w, cx));
        let req_id = format!("voice-qa-followup:{}", Uuid::new_v4());
        cx.defer(move |cx| {
            let _ = ws.update(cx, |s, cx| {
                s.voice_qa_submit_question(
                    gesture_id,
                    epoch,
                    conversation_id,
                    req_id,
                    text,
                    Vec::new(),
                    false,
                    cx,
                );
            });
        });
    }

    fn retry_last(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.state.phase,
            VoiceQaPhase::Recognizing | VoiceQaPhase::Submitting | VoiceQaPhase::Streaming
        ) {
            return;
        }
        let Some(conversation_id) = self.state.conversation_id else {
            return;
        };
        let Some(last) = self.state.turns.last() else {
            return;
        };
        let question = last.question.clone();
        // Retain any original attachment IDs when retrying a failed/cancelled turn.
        let attachment_ids = last.attachment_ids.clone();
        let gesture_id = self.state.gesture_id;
        let epoch = self.state.epoch;
        let ws = self.workspace.clone();
        // Guard immediately against rapid double-clicks before `cx.defer` executes.
        self.state.phase = VoiceQaPhase::Submitting;
        cx.notify();
        let req_id = format!("voice-qa-retry:{}", Uuid::new_v4());
        cx.defer(move |cx| {
            let _ = ws.update(cx, |s, cx| {
                s.voice_qa_submit_question(
                    gesture_id,
                    epoch,
                    conversation_id,
                    req_id,
                    question,
                    attachment_ids,
                    true,
                    cx,
                );
            });
        });
    }

    fn copy_answer(&mut self, text: String, cx: &mut Context<Self>) {
        if self.desktop.platform.copy_fallback(&text).is_err() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        self.copied_at = Some(Instant::now());
        cx.notify();
        cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(1600)).await;
            let _ = view.update(cx, |v, cx| {
                v.copied_at = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn status_badge(&self, l: Language, p: Palette) -> Option<(SharedString, Hsla)> {
        if let Some(turn) = self.state.turns.last() {
            match turn.search_status {
                AskSearchStatus::Searching => {
                    return Some((l.t("desktop.voiceQaSearching"), p.blue));
                }
                AskSearchStatus::Reading => {
                    return Some((l.t("desktop.voiceQaReadingSources"), p.blue));
                }
                _ => {}
            }
        }
        match &self.state.phase {
            VoiceQaPhase::Recognizing => Some((l.t("desktop.voiceQaRecognizing"), p.blue)),
            VoiceQaPhase::Submitting => Some((l.t("desktop.voiceQaThinking"), p.blue)),
            VoiceQaPhase::Streaming => Some((l.t("desktop.voiceQaAnswering"), p.blue)),
            VoiceQaPhase::Error { .. } => Some((l.t("desktop.voiceQaErrorBadge"), p.red)),
            VoiceQaPhase::Done => None,
        }
    }
}

impl Render for VoiceQaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(gpui_component::Theme::global(cx).is_dark());
        let l = self.workspace.read_with(cx, |ws, _| ws.lang).unwrap_or(self.lang);
        self.p = p;
        self.lang = l;
        let status = self.status_badge(l, p);
        let last_answer = self
            .state
            .turns
            .iter()
            .rev()
            .find(|t| !t.answer.trim().is_empty())
            .map(|t| t.answer.clone());
        let show_retry = matches!(
            self.state.phase,
            VoiceQaPhase::Error { retryable: true, .. }
        ) && !self.state.turns.is_empty();
        let copied = self.copied_at.is_some();

        let header = row()
            .justify_between().px(dp(18.)).pt(dp(12.)).pb(dp(10.)).border_b_1().border_color(p.line)
            .child(
                row().gap(dp(8.))
                    .child(label(l.t("desktop.voiceQaTitle"), 14., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .when_some(status, |d, (text, color)| {
                        d.child(div().px(dp(8.)).py(dp(2.)).rounded_full().bg(color.opacity(0.14))
                            .child(label(text, 11., color).font_weight(FontWeight::MEDIUM)))
                    }),
            )
            .child(
                row().gap(dp(6.))
                    .when_some(last_answer, |d, answer| {
                        let copy_lbl = if copied { l.t("common.copied") } else { l.t("common.copy") };
                        d.child(p.button("voice-qa-copy", copy_lbl).on_press(cx.listener(move |v, _, _, cx| v.copy_answer(answer.clone(), cx))))
                    })
                    .when(show_retry, |d| {
                        d.child(p.button("voice-qa-retry", l.t("desktop.voiceQaRetry")).on_press(cx.listener(|v, _, _, cx| v.retry_last(cx))))
                    })
                    .child(p.button("voice-qa-close", l.t("common.close")).on_press(cx.listener(|v, _, w, cx| v.dismiss(w, cx)))),
            );

        let mut feed = col().id("voice-qa-feed").flex_1().min_h_0().overflow_y_scroll().px(dp(18.)).py(dp(14.)).gap(dp(12.));

        if self.state.turns.is_empty() {
            match &self.state.phase {
                VoiceQaPhase::Recognizing => feed = feed.child(paragraph(l.t("desktop.voiceQaRecognizingHint"), 13., p.secondary)),
                VoiceQaPhase::Error { code, message, .. } => {
                    feed = feed.child(
                        div().p(dp(12.)).rounded(dp(10.)).bg(p.red.opacity(0.1)).border_1().border_color(p.red.opacity(0.3))
                            .child(paragraph(localized_error(l, code, message), 13., p.red)),
                    );
                }
                _ => {}
            }
        } else {
            for (idx, turn) in self.state.turns.iter().enumerate() {
                feed = feed.child(div().px(dp(12.)).py(dp(8.)).rounded(dp(10.)).bg(p.subtle).child(paragraph(turn.question.clone(), 13., p.ink)));
                if !turn.answer.is_empty() {
                    feed = feed.child(div().px(dp(2.)).child(paragraph(turn.answer.clone(), 14., p.text)));
                } else if !turn.completed {
                    feed = feed.child(paragraph(l.t("desktop.voiceQaThinking"), 13., p.muted));
                }
                if !turn.sources.is_empty() {
                    let sources_row = row().flex_wrap().gap(dp(6.)).children(turn.sources.iter().enumerate().map(|(s_idx, src)| {
                        let url = src.url.clone();
                        let title = if src.title.trim().is_empty() { src.url.clone() } else { src.title.clone() };
                        p.button(SharedString::from(format!("src-{idx}-{s_idx}")), title)
                            .on_press(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                    }));
                    feed = feed.child(sources_row);
                }
                if let Some(err_msg) = &turn.error
                    && idx + 1 == self.state.turns.len()
                    && let VoiceQaPhase::Error { code, .. } = &self.state.phase
                {
                    feed = feed.child(
                        div().p(dp(10.)).rounded(dp(10.)).bg(p.red.opacity(0.1)).border_1().border_color(p.red.opacity(0.3))
                            .child(paragraph(localized_error(l, code, err_msg), 13., p.red)),
                    );
                }
            }
        }

        let footer = self.state.conversation_id.is_some().then(|| {
            row().px(dp(18.)).py(dp(10.)).gap(dp(8.)).border_t_1().border_color(p.line)
                .child(div().flex_1().child(Input::new(&self.input)))
                .child(p.button("voice-qa-send", l.t("desktop.voiceQaSend")).on_press(cx.listener(|v, _, w, cx| v.send_follow_up(w, cx))))
        });

        col()
            .size_full()
            .bg(p.bg)
            .capture_action(cx.listener(|v, _: &crate::Close, w, cx| {
                cx.stop_propagation();
                v.dismiss(w, cx);
            }))
            .capture_key_down(cx.listener(|v, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    v.dismiss(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().w_full().h(dp(3.)).bg(p.blue))
            .child(header)
            .child(feed)
            .when_some(footer, |d, f| d.child(f))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        VoiceQa, claim_unique_recording, classify_voice_qa_error, normalize_voice_qa_transcript,
        should_dismiss_gesture,
    };
    use openless_core::{
        BackendErrorCode, SessionId,
        ask::{AskIntentMode, ExternalSelection},
    };
    use std::collections::VecDeque;

    #[test]
    fn voice_qa_preparation_uses_direct_answer_and_reads_no_external_context() {
        let prep = VoiceQa::preparation();
        assert_eq!(prep.intent_mode, AskIntentMode::DirectAnswer);
        assert!(matches!(prep.selection, ExternalSelection::None));
        assert!(prep.writer.is_none());
        assert!(prep.clipboard.is_none());
        assert!(prep.original_context.source_app.is_none());
        assert!(prep.original_context.before.is_none());
        assert!(prep.original_context.after.is_none());
        assert!(prep.selection_context.source_app.is_none());
        assert!(prep.recent_voice.is_empty());
    }

    #[test]
    fn voice_qa_submission_guard_allows_each_recording_id_only_once() {
        let mut submitted = VecDeque::new();
        let first = SessionId::new();
        let second = SessionId::new();
        assert!(claim_unique_recording(&mut submitted, first));
        assert!(!claim_unique_recording(&mut submitted, first));
        assert!(claim_unique_recording(&mut submitted, second));
        assert!(!claim_unique_recording(&mut submitted, second));
    }

    #[test]
    fn voice_qa_dismiss_is_fenced_to_matching_gesture_id() {
        assert!(should_dismiss_gesture(Some(7), 7));
        assert!(!should_dismiss_gesture(Some(8), 7));
        assert!(!should_dismiss_gesture(None, 7));
    }

    #[test]
    fn voice_qa_transcript_normalization_trims_and_rejects_empty() {
        assert_eq!(
            normalize_voice_qa_transcript("  什么是 RAG？ \n", "fallback"),
            Some("什么是 RAG？".to_string())
        );
        assert_eq!(
            normalize_voice_qa_transcript("   ", "  今天天气  "),
            Some("今天天气".to_string())
        );
        assert_eq!(normalize_voice_qa_transcript("", "   "), None);
    }

    #[test]
    fn voice_qa_error_classification_covers_search_and_model_errors() {
        assert_eq!(
            classify_voice_qa_error(BackendErrorCode::Provider, "askModelNotConfigured"),
            "askModelNotConfigured"
        );
        assert_eq!(
            classify_voice_qa_error(BackendErrorCode::Unsupported, "askSearchDisabled"),
            "askSearchDisabled"
        );
        assert_eq!(
            classify_voice_qa_error(BackendErrorCode::InvalidArgument, "askSearchPrivateQueryBlocked"),
            "askSearchPrivateQueryBlocked"
        );
    }

    #[test]
    fn voice_qa_terminal_replaces_partial_answer_and_lagged_resync_recovers_state() {
        use super::{
            VoiceQaPhase, VoiceQaTurnEntry, VoiceQaWindowState, apply_terminal_to_turn,
            resync_turn_from_snapshot,
        };
        use openless_core::ask::{
            AskActivity, AskMessage, AskReadStatus, AskSearchStatus, AskSnapshot, AskSource,
            AskTurn, AskTurnStatus,
        };
        use uuid::Uuid;

        let (conv_id, turn_id, user_id, asst_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut state = VoiceQaWindowState {
            gesture_id: 1, epoch: 1, conversation_id: Some(conv_id), phase: VoiceQaPhase::Streaming,
            turns: vec![VoiceQaTurnEntry {
                turn_id: Some(turn_id), question: "Today's news?".into(), attachment_ids: Vec::new(),
                answer: "Partial ".into(), activity: Some(AskActivity::Generating),
                search_status: AskSearchStatus::Searching, sources: Vec::new(), error: None, completed: false,
            }],
        };

        apply_terminal_to_turn(&mut state, 0, &AskTurnStatus::Completed, None, Some("Complete authoritative answer"));
        assert_eq!(state.turns[0].answer, "Complete authoritative answer");
        assert_eq!(state.phase, VoiceQaPhase::Done);
        assert!(state.turns[0].completed);

        state.phase = VoiceQaPhase::Streaming;
        state.turns[0].answer = "Truncated".into();
        state.turns[0].completed = false;
        let mut snap = AskSnapshot {
            conversation_id: conv_id, sequence: 5, current_turn_id: Some(turn_id), submission: None,
            messages: vec![AskMessage { message_id: asst_id, turn_id, role: "assistant", text: "Recovered streaming text".into(), attachment_ids: Vec::new() }],
            turns: vec![AskTurn {
                turn_id, client_request_id: "req-1".into(), user_message_id: user_id, assistant_message_id: asst_id,
                deep_thinking: false, attachments: Vec::new(), status: AskTurnStatus::Running,
                activity: Some(AskActivity::Generating), search_status: AskSearchStatus::Done, search_error: None,
                tool_call_id: None,
                sources: vec![AskSource { source_id: "s1".into(), url: "https://example.com".into(), title: "Ex".into(), snippet: None, providers: vec![], read_status: AskReadStatus::Read }],
                tools: Vec::new(), error: None, usage: Vec::new(),
            }],
            attachments: Vec::new(), cache: Vec::new(),
        };
        assert!(!resync_turn_from_snapshot(&mut state, 0, turn_id, &snap));
        assert_eq!(state.turns[0].answer, "Recovered streaming text");
        assert_eq!(state.turns[0].sources.len(), 1);
        assert_eq!(state.phase, VoiceQaPhase::Streaming);

        snap.turns[0].status = AskTurnStatus::Completed;
        snap.turns[0].activity = None;
        snap.messages[0].text = "Final recovered text".into();
        assert!(resync_turn_from_snapshot(&mut state, 0, turn_id, &snap));
        assert_eq!(state.turns[0].answer, "Final recovered text");
        assert_eq!(state.phase, VoiceQaPhase::Done);
        assert!(state.turns[0].completed);
    }
}
