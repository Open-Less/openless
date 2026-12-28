use crate::domains::{QaTextOptions, QaTextResponder};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use futures_util::future::BoxFuture;

use crate::domains::{
    QaApi, QaInput, QaMessage, QaPhase, QaProgress, QaProgressSink, QaRuntimeAdapter, QaSnapshot,
    QaTurnRequest, SelectionVoiceApi,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{
    BackendEventKind, BackendEventPublisher, QaRecordingLevel, QaStateEvent, QaStateKind,
};
use crate::ports::{HostAction, HostActions};
use crate::types::{
    DictationSession, HistoryChange, HistoryInsertStatus, HistorySource, PolishMode, SessionId,
};
use crate::{Clock, HistoryStore, PreferencesStore};

mod edit_session;
mod errors;
pub mod standalone;
#[cfg(test)]
mod edit_followup_tests;

use edit_session::BoundEditPreview;
use errors::QaFailureStage;

#[derive(Default)]
struct QaState {
    snapshot: QaSnapshot,
    active_edit_preview: Option<BoundEditPreview>,
}

enum QaSubmission {
    Text(String),
    ScopedText {
        text: String,
        options: QaTextOptions,
        expected_session: Option<SessionId>,
    },
    Captured(QaInput),
    SelectionEdit {
        selection_voice_session_id: SessionId,
        capture: crate::domains::SelectionCapture,
        instruction: String,
    },
}

pub const VOICE_QUESTIONS_UNAVAILABLE: &str = "Voice questions are unavailable in this build.";

#[derive(Clone)]
pub struct QaService {
    runtime: Arc<dyn QaRuntimeAdapter>,
    responder: Arc<Mutex<Option<Weak<dyn QaTextResponder>>>>,
    host_actions: Arc<dyn HostActions>,
    events: Arc<Mutex<Option<BackendEventPublisher>>>,
    state: Arc<Mutex<QaState>>,
    presentation: Arc<Mutex<()>>,
    recording_start: Arc<tokio::sync::Mutex<()>>,
    persistence: Option<Arc<QaPersistence>>,
    selection_voice: Option<Arc<dyn SelectionVoiceApi>>,
    voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
    runtime_work: Arc<crate::voice_session::RuntimeActivityGate>,
}

pub(crate) struct QaPersistence {
    config: Arc<crate::BackendConfig>,
    preferences: Arc<PreferencesStore>,
    history: Arc<HistoryStore>,
    history_revision: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
}

struct CancelContext {
    runtime_session_id: Option<SessionId>,
    cancelled_session_id: Option<SessionId>,
    conversation_id: Option<SessionId>,
    expected_preview_session_id: Option<SessionId>,
    bound_preview: Option<BoundEditPreview>,
    preview_edit_cancel: Option<BoxFuture<'static, Result<(), BackendError>>>,
    host_result: Result<(), BackendError>,
    clear: bool,
}

impl QaPersistence {
    pub(crate) fn new(
        config: Arc<crate::BackendConfig>,
        preferences: Arc<PreferencesStore>,
        history: Arc<HistoryStore>,
        history_revision: Arc<AtomicU64>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            config,
            preferences,
            history,
            history_revision,
            clock,
        }
    }
}

impl QaService {
    fn responder(&self) -> Option<Arc<dyn QaTextResponder>> {
        self.responder
            .lock()
            .expect("QA responder lock poisoned")
            .as_ref()
            .and_then(Weak::upgrade)
    }

    pub fn standalone_history_sink(&self) -> Arc<standalone::AskHistorySink> {
        let service = self.clone();
        Arc::new(move |question, answer| {
            service.persist_history(
                question.to_owned(),
                answer,
                crate::domains::QaRuntimeCompletion::default(),
                HistorySource::Qa,
            );
        })
    }

    pub fn new(runtime: Arc<dyn QaRuntimeAdapter>, host_actions: Arc<dyn HostActions>) -> Self {
        Self {
            runtime,
            responder: Default::default(),
            host_actions,
            events: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(QaState::default())),
            runtime_work: Arc::new(crate::voice_session::RuntimeActivityGate::default()),
            presentation: Arc::new(Mutex::new(())),
            recording_start: Arc::new(tokio::sync::Mutex::new(())),
            persistence: None,
            selection_voice: None,
            voice_sessions: Arc::new(crate::voice_session::VoiceSessionGate::default()),
        }
    }

    pub(crate) fn new_with_persistence(
        runtime: Arc<dyn QaRuntimeAdapter>,
        host_actions: Arc<dyn HostActions>,
        persistence: QaPersistence,
        selection_voice: Arc<dyn SelectionVoiceApi>,
        voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
    ) -> Self {
        Self {
            runtime,
            responder: Default::default(),
            host_actions,
            events: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(QaState::default())),
            runtime_work: Arc::new(crate::voice_session::RuntimeActivityGate::default()),
            presentation: Arc::new(Mutex::new(())),
            recording_start: Arc::new(tokio::sync::Mutex::new(())),
            persistence: Some(Arc::new(persistence)),
            selection_voice: Some(selection_voice),
            voice_sessions,
        }
    }

    fn begin_runtime_work(
        &self,
    ) -> Result<crate::voice_session::RuntimeActivityHold, BackendError> {
        let state = self.state.lock().expect("QA state lock poisoned");
        if matches!(
            state.snapshot.phase,
            QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
        ) {
            Ok(self.runtime_work.existing_work())
        } else {
            self.runtime_work.acquire()
        }
    }

    fn progress_sink(&self) -> Arc<dyn QaProgressSink> {
        Arc::new(QaServiceProgress {
            state: Arc::clone(&self.state),
            events: self.event_publisher(),
        })
    }

    fn event_publisher(&self) -> BackendEventPublisher {
        self.events
            .lock()
            .expect("QA event publisher lock poisoned")
            .clone()
            .expect("QA service must be attached to an OpenLessBackend before use")
    }

    fn publish_snapshot(&self, kind: QaStateKind, expected: Option<(SessionId, QaPhase)>) {
        let state = self.state.lock().expect("QA state lock poisoned");
        if let Some((session_id, phase)) = expected {
            if state.snapshot.session_id != Some(session_id) || state.snapshot.phase != phase {
                return;
            }
        }
        publish_qa_snapshot(&self.event_publisher(), &state.snapshot, kind, None, None);
    }

    async fn live_preview_for_bound(
        &self,
        bound: BoundEditPreview,
    ) -> Option<crate::domains::SelectionVoicePreview> {
        let voice = self.selection_voice.as_ref()?;
        match voice.preview(Some(bound.conversation_id)).await {
            Ok(Some(preview)) => edit_session::validate_existing_preview(
                preview,
                bound.conversation_id,
                Some(bound.selection_voice_session_id),
            )
            .ok(),
            Ok(None) | Err(_) => None,
        }
    }

    async fn live_bound_preview_for_active(
        &self,
        session_id: SessionId,
    ) -> Option<(BoundEditPreview, crate::domains::SelectionVoicePreview)> {
        let bound = {
            let state = self.state.lock().expect("QA state lock poisoned");
            if state.snapshot.session_id != Some(session_id)
                || !state.snapshot.edit_instruction_mode
                || !matches!(
                    state.snapshot.phase,
                    QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
                )
            {
                return None;
            }
            let conversation_id = state.snapshot.conversation_id?;
            state
                .active_edit_preview
                .filter(|bound| bound.expected_session_for(conversation_id).is_some())?
        };
        let preview = self.live_preview_for_bound(bound).await?;
        Some((bound, preview))
    }

    async fn fail_if_current(
        &self,
        session_id: SessionId,
        stage: QaFailureStage,
        error: &BackendError,
    ) {
        let edit_owner = {
            let state = self.state.lock().expect("QA state lock poisoned");
            (state.snapshot.session_id == Some(session_id)
                && state.snapshot.edit_instruction_mode
                && matches!(
                    state.snapshot.phase,
                    QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
                ))
            .then_some(state.snapshot.conversation_id)
            .flatten()
        };
        if let Some(owner) = edit_owner {
            self.cancel_preview_edit_best_effort(owner).await;
        }
        let live_bound_preview = self.live_bound_preview_for_active(session_id).await;
        self.apply_failure(session_id, stage, error, live_bound_preview.as_ref());
    }

    fn apply_failure(
        &self,
        session_id: SessionId,
        stage: QaFailureStage,
        error: &BackendError,
        live_bound_preview: Option<&(BoundEditPreview, crate::domains::SelectionVoicePreview)>,
    ) {
        let _presentation = self
            .presentation
            .lock()
            .expect("QA presentation lock poisoned");
        let (category, message) = errors::classify_qa_error(stage, error);
        let message = message.to_string();
        errors::log_qa_failure(stage, category, error);
        {
            let mut state = self.state.lock().expect("QA state lock poisoned");
            if state.snapshot.session_id != Some(session_id)
                || !matches!(
                    state.snapshot.phase,
                    QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
                )
            {
                return;
            }
            let preserved_preview = live_bound_preview.and_then(|(bound, preview)| {
                (state.snapshot.edit_instruction_mode
                    && state.snapshot.conversation_id == Some(bound.conversation_id)
                    && state.active_edit_preview == Some(*bound))
                .then_some(preview)
            });
            state.snapshot.phase = QaPhase::Failed;
            state.snapshot.activity = None;
            state.snapshot.pending_approval_token = None;
            state.snapshot.last_error = Some(message.clone());
            state.snapshot.edit_apply_available = preserved_preview.is_some();
            state.snapshot.edit_revert_available =
                preserved_preview.is_some_and(|preview| preview.can_revert);
            if state.snapshot.edit_instruction_mode {
                state.snapshot.selection_preview = None;
            }
            if state
                .snapshot
                .messages
                .last()
                .is_some_and(|message| message.role == "user")
            {
                state.snapshot.messages.pop();
            }
            let force_edit_fields = state.snapshot.edit_instruction_mode;
            drop(state);
            if let Err(error) = self.host_actions.request(HostAction::ShowQa) {
                log::warn!("failed to show QA error: {error}");
            }
            let state = self.state.lock().expect("QA state lock poisoned");
            publish_qa_snapshot_impl(
                &self.event_publisher(),
                &state.snapshot,
                QaStateKind::Error,
                None,
                Some(message),
                force_edit_fields,
            );
        }
    }

    fn is_current_thinking(&self, session_id: SessionId) -> bool {
        let state = self.state.lock().expect("QA state lock poisoned");
        state.snapshot.session_id == Some(session_id) && state.snapshot.phase == QaPhase::Thinking
    }

    async fn begin_recording(&self) -> Result<(), BackendError> {
        let _startup = self.recording_start.lock().await;
        let _runtime = self.begin_runtime_work()?;
        let session_id = SessionId::new();
        {
            let _presentation = self
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            let previous = {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                if !state.snapshot.edit_instruction_mode {
                    self.ensure_voice_questions_available()?;
                }
                ensure_qa_idle(&state.snapshot)?;
                self.voice_sessions
                    .acquire(session_id, crate::voice_session::VoiceSessionKind::Qa)?;
                let previous = state.snapshot.clone();
                state.snapshot.panel_open = true;
                let conversation_id = state.snapshot.conversation_id.unwrap_or(session_id);
                state.snapshot.phase = QaPhase::Recording;
                state.snapshot.activity = None;
                state.snapshot.session_id = Some(session_id);
                state.snapshot.conversation_id = Some(conversation_id);
                state.snapshot.pending_approval_token = None;
                state.snapshot.last_error = None;
                state.snapshot.selection_preview = None;
                state.snapshot.edit_apply_available = false;
                state.snapshot.edit_revert_available = false;
                previous
            };
            if let Err(error) = self.host_actions.request(HostAction::ShowQa) {
                self.state.lock().expect("QA state lock poisoned").snapshot = previous;
                self.voice_sessions.release(session_id);
                return Err(error);
            }
            self.publish_snapshot(
                QaStateKind::Recording,
                Some((session_id, QaPhase::Recording)),
            );
        }
        if let Err(error) = self
            .runtime
            .start_recording(session_id, self.progress_sink())
            .await
        {
            self.fail_if_current(session_id, QaFailureStage::Recording, &error)
                .await;
            self.cancel_runtime_best_effort(session_id).await;
            self.voice_sessions.release(session_id);
            return Err(errors::public_qa_backend_error(
                QaFailureStage::Recording,
                &error,
            ));
        }
        Ok(())
    }

    async fn finish_recording(&self, session_id: SessionId) -> Result<(), BackendError> {
        let startup = self.recording_start.lock().await;
        let _runtime = {
            let mut state = self.state.lock().expect("QA state lock poisoned");
            ensure_current_phase(&state.snapshot, session_id, QaPhase::Recording)?;
            state.snapshot.phase = QaPhase::Thinking;
            state.snapshot.activity = Some(crate::domains::QaActivity { kind: crate::domains::QaActivityKind::Thinking, tool_name: None });
            self.runtime_work.existing_work()
        };
        drop(startup);
        self.publish_snapshot(QaStateKind::Loading, Some((session_id, QaPhase::Thinking)));

        let input = match self.runtime.finish_recording(session_id).await {
            Ok(input) => input,
            Err(error) => {
                self.fail_if_current(session_id, QaFailureStage::Recording, &error)
                    .await;
                self.cancel_runtime_best_effort(session_id).await;
                self.voice_sessions.release(session_id);
                return Err(errors::public_qa_backend_error(
                    QaFailureStage::Recording,
                    &error,
                ));
            }
        };
        let result = self
            .answer_input(session_id, input, QaTextOptions::default(), None)
            .await;
        self.voice_sessions.release(session_id);
        result
    }

    async fn submit_text_inner(&self, text: String) -> Result<(), BackendError> {
        self.submit_inner(QaSubmission::Text(text)).await
    }

    async fn submit_selection_edit_inner(
        &self,
        selection_voice_session_id: SessionId,
        capture: crate::domains::SelectionCapture,
        instruction: String,
    ) -> Result<(), BackendError> {
        self.submit_inner(QaSubmission::SelectionEdit {
            selection_voice_session_id,
            capture,
            instruction,
        })
        .await
    }

    async fn submit_inner(&self, submission: QaSubmission) -> Result<(), BackendError> {
        let _runtime = self.begin_runtime_work()?;
        let options = match &submission {
            QaSubmission::ScopedText { options, .. } => options.clone(),
            _ => QaTextOptions::default(),
        };
        if options != QaTextOptions::default() && self.responder().is_none() {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Ask composer is unavailable",
            ));
        }
        let expected_session = match &submission {
            QaSubmission::ScopedText {
                expected_session, ..
            } => Some(*expected_session),
            _ => None,
        };
        let text = match &submission {
            QaSubmission::Text(text) => text,
            QaSubmission::ScopedText { text, .. } => text,
            QaSubmission::Captured(input) => &input.text,
            QaSubmission::SelectionEdit { instruction, .. } => instruction,
        }
        .trim()
        .to_string();
        if text.is_empty() {
            return Ok(());
        }
        // For an explicit new SelectionEdit, verify before mutating state that
        // we will not hijack a live preview from a different Selection Voice
        // session; if the old preview is already gone, rotate the conversation
        // so the new session never inherits stale messages.
        let selection_edit_rotation = match &submission {
            QaSubmission::SelectionEdit {
                selection_voice_session_id: incoming,
                ..
            } => {
                let (edit_mode, conv_id, bound, had_apply) = {
                    let state = self.state.lock().expect("QA state lock poisoned");
                    ensure_qa_idle(&state.snapshot)?;
                    (
                        state.snapshot.edit_instruction_mode,
                        state.snapshot.conversation_id,
                        state.active_edit_preview,
                        state.snapshot.edit_apply_available,
                    )
                };
                if edit_mode {
                    if let (Some(conv_id), Some(voice)) = (conv_id, &self.selection_voice) {
                        let expected_session = bound.and_then(|b| b.expected_session_for(conv_id));
                        if expected_session.is_some_and(|id| id != *incoming)
                            || (expected_session.is_none() && (bound.is_some() || had_apply))
                        {
                            match voice.preview(Some(conv_id)).await {
                                Ok(Some(preview)) if preview.session_id != *incoming => {
                                    return Err(errors::public_qa_backend_error(
                                        QaFailureStage::PreviewLookup,
                                        &edit_session::target_changed_error(),
                                    ));
                                }
                                Ok(Some(_)) => None,
                                Ok(None) => Some((conv_id, bound)),
                                Err(error) if error.code == BackendErrorCode::Unsupported => {
                                    return Err(errors::public_qa_backend_error(
                                        QaFailureStage::PreviewLookup,
                                        &edit_session::selection_editing_unavailable_error(),
                                    ));
                                }
                                Err(error) => {
                                    return Err(errors::public_qa_backend_error(
                                        QaFailureStage::PreviewLookup,
                                        &error,
                                    ));
                                }
                            }
                        } else if expected_session.is_none() {
                            match voice.preview(Some(conv_id)).await {
                                Ok(Some(preview)) if preview.session_id != *incoming => {
                                    return Err(errors::public_qa_backend_error(
                                        QaFailureStage::PreviewLookup,
                                        &edit_session::target_changed_error(),
                                    ));
                                }
                                Ok(_) | Err(_) => None,
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };

        let session_id = SessionId::new();
        let (previous, previous_bound, expected_preview_session, should_lookup_preview) = {
            let _presentation = self
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            let (previous, previous_bound) = {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                ensure_qa_idle(&state.snapshot)?;
                if state.snapshot.edit_instruction_mode && options != QaTextOptions::default() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "Edit instructions cannot contain attachments",
                    ));
                }
                if expected_session.is_some_and(|expected| expected != state.snapshot.session_id) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "qa_context_changed",
                    ));
                }
                if let Some((expected_conv, expected_bound)) = selection_edit_rotation {
                    if state.snapshot.conversation_id != Some(expected_conv)
                        || state.active_edit_preview != expected_bound
                    {
                        return Err(errors::public_qa_backend_error(
                            QaFailureStage::PreviewLookup,
                            &edit_session::target_changed_error(),
                        ));
                    }
                }
                let previous = state.snapshot.clone();
                let previous_bound = state.active_edit_preview;
                let conversation_id = if selection_edit_rotation.is_some() {
                    state.snapshot.messages.clear();
                    state.active_edit_preview = None;
                    session_id
                } else {
                    state.snapshot.conversation_id.unwrap_or(session_id)
                };
                state.snapshot.panel_open = true;
                state.snapshot.phase = QaPhase::Thinking;
                state.snapshot.activity = Some(crate::domains::QaActivity {
                    kind: crate::domains::QaActivityKind::Thinking,
                    tool_name: None,
                });
                state.snapshot.session_id = Some(session_id);
                state.snapshot.conversation_id = Some(conversation_id);
                state.snapshot.pending_approval_token = None;
                state.snapshot.last_error = None;
                state.snapshot.selection_preview = None;
                state.snapshot.edit_apply_available = false;
                state.snapshot.edit_revert_available = false;
                (previous, previous_bound)
            };
            if let Err(error) = self.host_actions.request(HostAction::ShowQa) {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                if state.snapshot.session_id == Some(session_id)
                    && state.snapshot.phase == QaPhase::Thinking
                {
                    state.snapshot = previous;
                    state.active_edit_preview = previous_bound;
                }
                return Err(error);
            }
            self.publish_snapshot(QaStateKind::Loading, Some((session_id, QaPhase::Thinking)));
            let expected_preview_session = previous
                .conversation_id
                .filter(|_| previous.edit_instruction_mode && selection_edit_rotation.is_none())
                .and_then(|cid| previous_bound.and_then(|b| b.expected_session_for(cid)));
            let should_lookup_preview = previous.edit_instruction_mode
                && previous.conversation_id.is_some()
                && selection_edit_rotation.is_none();
            (
                previous,
                previous_bound,
                expected_preview_session,
                should_lookup_preview,
            )
        };
        let had_bound_or_apply = expected_preview_session.is_some()
            || (previous.edit_instruction_mode
                && previous.edit_apply_available
                && selection_edit_rotation.is_none());
        let mut prepare_stage = QaFailureStage::Prepare;
        let mut prechecked_preview: Option<crate::domains::SelectionVoicePreview> = None;

        let prepared = match submission {
            QaSubmission::Text(_) | QaSubmission::ScopedText { .. } => {
                if previous.edit_instruction_mode && self.selection_voice.is_none() {
                    prepare_stage = QaFailureStage::PreviewLookup;
                    Err(edit_session::selection_editing_unavailable_error())
                } else if let (true, Some(owner), Some(voice)) = (
                    should_lookup_preview,
                    previous.conversation_id,
                    &self.selection_voice,
                ) {
                    prepare_stage = QaFailureStage::PreviewLookup;
                    match voice.preview(Some(owner)).await {
                        Ok(Some(preview)) => {
                            match edit_session::validate_existing_preview(
                                preview,
                                owner,
                                expected_preview_session,
                            ) {
                                Ok(preview) => {
                                    prepare_stage = QaFailureStage::Prepare;
                                    prechecked_preview = Some(preview.clone());
                                    self.runtime
                                        .prepare_selection_edit(
                                            session_id,
                                            preview.session_id,
                                            crate::SelectionCapture {
                                                text: preview.source_text,
                                                source_app: preview.source_app,
                                            },
                                            text,
                                        )
                                        .await
                                }
                                Err(error) => Err(error),
                            }
                        }
                        Ok(None) if had_bound_or_apply => {
                            Err(edit_session::preview_unavailable_error())
                        }
                        Ok(None) => {
                            prepare_stage = QaFailureStage::Prepare;
                            self.runtime.prepare_text(session_id, text).await
                        }
                        Err(error) if error.code == BackendErrorCode::Unsupported => {
                            Err(edit_session::selection_editing_unavailable_error())
                        }
                        Err(error) => Err(error),
                    }
                } else {
                    let _ = previous_bound;
                    self.runtime.prepare_text(session_id, text).await
                }
            }
            QaSubmission::Captured(mut input) => {
                input.text = text;
                self.runtime.prepare_captured_text(session_id, input).await
            }
            QaSubmission::SelectionEdit {
                selection_voice_session_id,
                capture,
                ..
            } => {
                self.runtime
                    .prepare_selection_edit(session_id, selection_voice_session_id, capture, text)
                    .await
            }
        };
        let input = match prepared {
            Ok(input) => input,
            Err(error) => {
                self.fail_if_current(session_id, prepare_stage, &error)
                    .await;
                self.cancel_runtime_best_effort(session_id).await;
                return Err(errors::public_qa_backend_error(prepare_stage, &error));
            }
        };
        self.answer_input(session_id, input, options, prechecked_preview)
            .await
    }

    async fn answer_input(
        &self,
        session_id: SessionId,
        mut input: QaInput,
        options: QaTextOptions,
        prechecked_preview: Option<crate::domains::SelectionVoicePreview>,
    ) -> Result<(), BackendError> {
        let current = {
            let state = self.state.lock().expect("QA state lock poisoned");
            ensure_current_phase(&state.snapshot, session_id, QaPhase::Thinking).map(|_| {
                let owner = state
                    .snapshot
                    .conversation_id
                    .filter(|_| state.snapshot.edit_instruction_mode);
                let expected = owner
                    .and_then(|cid| {
                        state
                            .active_edit_preview
                            .and_then(|b| b.expected_session_for(cid))
                    })
                    .or_else(|| {
                        prechecked_preview
                            .as_ref()
                            .map(|preview| preview.session_id)
                    });
                (owner, expected)
            })
        };
        let (owner, expected_preview_session) = match current {
            Ok(current) => current,
            Err(error) => {
                self.cancel_runtime_best_effort(session_id).await;
                return Err(error);
            }
        };
        let responder = self.responder();
        let temporary =
            owner.is_none() && responder.as_ref().is_some_and(|r| r.has_turn_reference());
        if temporary {
            input.selection_text = None;
            input.selection_source_app = None;
        }
        // Follow-up instructions always revise the preview bound before QA gained
        // focus. Never send the composer selection or rebind to a new control.
        let mut existing_preview = None;
        if let (Some(owner), Some(voice)) = (owner, &self.selection_voice) {
            match voice.preview(Some(owner)).await {
                Ok(Some(preview)) => {
                    let preview = match edit_session::validate_existing_preview(
                        preview,
                        owner,
                        expected_preview_session,
                    ) {
                        Ok(preview) => preview,
                        Err(error) => {
                            self.fail_if_current(session_id, QaFailureStage::PreviewLookup, &error)
                                .await;
                            self.cancel_runtime_best_effort(session_id).await;
                            return Err(errors::public_qa_backend_error(
                                QaFailureStage::PreviewLookup,
                                &error,
                            ));
                        }
                    };
                    input.selection_text = Some(preview.source_text.clone());
                    input.selection_source_app = preview.source_app.clone();
                    existing_preview = Some(preview);
                }
                Ok(None) if expected_preview_session.is_some() => {
                    let error = edit_session::preview_unavailable_error();
                    self.fail_if_current(session_id, QaFailureStage::PreviewLookup, &error)
                        .await;
                    self.cancel_runtime_best_effort(session_id).await;
                    return Err(errors::public_qa_backend_error(
                        QaFailureStage::PreviewLookup,
                        &error,
                    ));
                }
                Ok(None) => {}
                Err(error) => {
                    self.fail_if_current(session_id, QaFailureStage::PreviewLookup, &error)
                        .await;
                    self.cancel_runtime_best_effort(session_id).await;
                    return Err(errors::public_qa_backend_error(
                        QaFailureStage::PreviewLookup,
                        &error,
                    ));
                }
            }
        }
        input.text = input.text.trim().to_string();
        if input.text.is_empty() {
            if let Err(error) = self.runtime.complete(session_id).await {
                log::warn!("failed to release empty QA runtime session: {error}");
                self.cancel_runtime_best_effort(session_id).await;
            }
            let mut state = self.state.lock().expect("QA state lock poisoned");
            ensure_current_phase(&state.snapshot, session_id, QaPhase::Thinking)?;
            state.snapshot.phase = QaPhase::Completed;
            state.snapshot.activity = None;
            state.snapshot.selection_preview = None;
            if let (Some(owner), Some(preview)) = (owner, existing_preview.as_ref()) {
                if state.snapshot.conversation_id == Some(owner)
                    && state
                        .active_edit_preview
                        .is_none_or(|b| b.expected_session_for(owner) == Some(preview.session_id))
                {
                    state.snapshot.edit_apply_available = true;
                    state.snapshot.edit_revert_available = preview.can_revert;
                }
            }
            drop(state);
            self.publish_snapshot(QaStateKind::Idle, Some((session_id, QaPhase::Completed)));
            return Ok(());
        }

        let (request, edit_instruction_mode) = {
            let mut state = self.state.lock().expect("QA state lock poisoned");
            ensure_current_phase(&state.snapshot, session_id, QaPhase::Thinking)?;
            let conversation_id = state.snapshot.conversation_id.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "QA conversation owner is unavailable",
                )
            })?;
            let display_selection = existing_preview
                .as_ref()
                .map(|preview| preview.text.clone())
                .or_else(|| input.selection_text.clone());
            let user_content = compose_qa_user_content(
                display_selection.as_deref().unwrap_or_default(),
                &input.text,
            );
            state.snapshot.selection_preview = display_selection.clone();
            state.snapshot.messages.push(QaMessage {
                id: SessionId::new().to_string(),
                role: "user".to_string(),
                content: user_content,
                selection_text: display_selection,
            });
            (
                QaTurnRequest {
                    session_id,
                    conversation_id,
                    input,
                    messages: state.snapshot.messages.clone(),
                },
                state.snapshot.edit_instruction_mode,
            )
        };
        self.publish_snapshot(QaStateKind::Thinking, Some((session_id, QaPhase::Thinking)));

        let history_input = request.input.clone();
        let mut failure_stage = if edit_instruction_mode {
            QaFailureStage::EditExecution
        } else {
            QaFailureStage::Answer
        };
        let mut bound_preview_to_commit: Option<BoundEditPreview> = None;
        let turn_result = if edit_instruction_mode {
            let source_capture = match existing_preview.as_ref() {
                Some(preview) if !preview.text.trim().is_empty() => {
                    Ok(edit_session::edit_preview_capture(
                        Some(preview),
                        crate::domains::SelectionCapture {
                            text: preview.source_text.clone(),
                            source_app: preview.source_app.clone(),
                        },
                    ))
                }
                Some(_) => {
                    failure_stage = QaFailureStage::PreviewLookup;
                    Err(edit_session::preview_unavailable_error())
                }
                None => request
                    .input
                    .selection_text
                    .clone()
                    .filter(|text| !text.trim().is_empty())
                    .map(|text| crate::domains::SelectionCapture {
                        text,
                        source_app: request.input.selection_source_app.clone(),
                    })
                    .ok_or_else(edit_session::no_selection_error),
            };
            match (self.selection_voice.as_ref(), source_capture) {
                (Some(selection_voice), Ok(capture)) => {
                    let expected_existing = existing_preview.as_ref().map(|p| p.session_id);
                    let edit_result = selection_voice
                        .edit_preview(crate::domains::SelectionVoiceEditRequest {
                            owner_session_id: request.conversation_id,
                            capture,
                            instruction: request.input.text.clone(),
                        })
                        .await;
                    match edit_result {
                        Err(error)
                            if edit_session::is_vanished_preview_error(
                                expected_existing.is_some(),
                                &error,
                            ) =>
                        {
                            failure_stage = QaFailureStage::PreviewLookup;
                            Err(edit_session::preview_unavailable_error())
                        }
                        Err(error) => Err(error),
                        Ok(result) => {
                            if let Err(mismatch) = edit_session::verify_edit_preview_result(
                                &result,
                                request.conversation_id,
                                expected_existing,
                            ) {
                                failure_stage = QaFailureStage::TargetBinding;
                                if let Some(stray_id) = mismatch.stray {
                                    self.cancel_selection_voice_session_best_effort(stray_id)
                                        .await;
                                }
                                Err(edit_session::target_changed_error())
                            } else if !self.is_current_thinking(session_id) {
                                failure_stage = QaFailureStage::TargetBinding;
                                if !result.replaced_existing {
                                    self.cancel_selection_voice_session_best_effort(
                                        result.preview.session_id,
                                    )
                                    .await;
                                }
                                Err(BackendError::new(
                                    BackendErrorCode::Cancelled,
                                    "QA session is no longer active",
                                ))
                            } else {
                                let bind_result = if !result.replaced_existing {
                                    self.runtime.bind_selection_voice_target(
                                        session_id,
                                        result.preview.session_id,
                                    )
                                } else {
                                    Ok(())
                                };
                                match bind_result {
                                    Ok(()) => {
                                        bound_preview_to_commit = Some(BoundEditPreview {
                                            conversation_id: request.conversation_id,
                                            selection_voice_session_id: result.preview.session_id,
                                        });
                                        Ok((result.answer_text(), true, result.preview.can_revert))
                                    }
                                    Err(error) => {
                                        failure_stage = QaFailureStage::TargetBinding;
                                        if !result.replaced_existing {
                                            self.cancel_selection_voice_session_best_effort(
                                                result.preview.session_id,
                                            )
                                            .await;
                                        }
                                        Err(error)
                                    }
                                }
                            }
                        }
                    }
                }
                (None, _) => Err(edit_session::selection_editing_unavailable_error()),
                (_, Err(error)) => Err(error),
            }
        } else {
            let answer = match responder {
                Some(responder) if !self.runtime.has_audio_payload(session_id) => {
                    let basic = !temporary && options == QaTextOptions::default();
                    let result = responder
                        .answer(request.clone(), options, self.progress_sink())
                        .await;
                    // Some authenticated providers support the classic QA API only.
                    // Switch only on a preflight protocol rejection, never after a request.
                    if basic
                        && result.as_ref().is_err_and(|error| {
                            error.code == BackendErrorCode::Unsupported
                                && error.message == "askModelProtocolUnsupported"
                        })
                    {
                        self.runtime
                            .answer(request.clone(), self.progress_sink())
                            .await
                    } else {
                        result
                    }
                }
                _ if temporary => Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "askReferenceUnavailable",
                )),
                _ => {
                    self.runtime
                        .answer(request.clone(), self.progress_sink())
                        .await
                }
            };
            answer.map(|result| (result.answer, false, false))
        };
        let (answer, edit_apply_available, edit_revert_available) = match turn_result {
            Ok(result) => result,
            Err(error) => {
                self.fail_if_current(session_id, failure_stage, &error)
                    .await;
                self.cancel_runtime_best_effort(session_id).await;
                return Err(errors::public_qa_backend_error(failure_stage, &error));
            }
        };
        let delivery = self.responder().and_then(|r| r.delivery(session_id));
        let completion = match self.runtime.complete(session_id).await {
            Ok(completion) => completion,
            Err(error) => {
                log::warn!("failed to finalize QA runtime metadata: {error}");
                self.cancel_runtime_best_effort(session_id).await;
                Default::default()
            }
        };

        {
            let _presentation = self
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            let mut state = self.state.lock().expect("QA state lock poisoned");
            if state.snapshot.session_id != Some(session_id)
                || !matches!(
                    state.snapshot.phase,
                    QaPhase::Thinking | QaPhase::AwaitingApproval
                )
            {
                return Err(errors::public_qa_backend_error(
                    failure_stage,
                    &BackendError::new(
                        BackendErrorCode::Cancelled,
                        "QA session is no longer active",
                    ),
                ));
            }
            if let Some(bound) = bound_preview_to_commit {
                state.active_edit_preview = Some(bound);
            }
            state.snapshot.messages.push(QaMessage {
                id: SessionId::new().to_string(),
                role: "assistant".to_string(),
                content: answer.clone(),
                selection_text: None,
            });
            state.snapshot.phase = QaPhase::Completed;
            state.snapshot.activity = None;
            state.snapshot.selection_preview = None;
            state.snapshot.pending_approval_token = None;
            state.snapshot.last_error = None;
            state.snapshot.edit_apply_available = edit_apply_available;
            state.snapshot.edit_revert_available = edit_revert_available;
            drop(state);
            // Native delivery restored the editor. Do not take focus back
            // after a successful or uncertain write.
            if !matches!(
                delivery,
                Some(
                    crate::ask::AskDeliveryStatus::Written | crate::ask::AskDeliveryStatus::Unknown
                )
            ) {
                if let Err(error) = self.host_actions.request(HostAction::ShowQa) {
                    log::warn!("failed to show QA answer: {error}");
                }
            }
            self.publish_snapshot(QaStateKind::Answer, Some((session_id, QaPhase::Completed)));
        }
        if !temporary && delivery.is_none() {
            self.persist_history(
                history_input.text,
                &answer,
                completion,
                HistorySource::Voice,
            );
        }
        Ok(())
    }

    fn persist_history(
        &self,
        question: String,
        answer: &str,
        completion: crate::domains::QaRuntimeCompletion,
        source: HistorySource,
    ) {
        let Some(persistence) = &self.persistence else {
            return;
        };
        let preferences = persistence.preferences.get();
        if !preferences.qa_save_history {
            return;
        }
        let front = crate::shared_types::split_front_app_opt_with_profile(
            completion.front_app.as_deref(),
            &persistence.config.platform_profile,
        );
        let session = DictationSession {
            id: SessionId::new().to_string(),
            created_at: crate::timestamps::utc_text(persistence.clock.now_utc()),
            source,
            raw_transcript: completion.raw_transcript_override.unwrap_or(question),
            asr_transcript: None,
            final_text: answer.to_string(),
            mode: PolishMode::Raw,
            style_pack_id: None,
            translation_active: false,
            polish_source: None,
            app_bundle_id: front.bundle_id,
            app_name: front.name,
            provider_failure: None,
            insert_status: HistoryInsertStatus::CopiedFallback,
            error_code: Some("qaSession".to_string()),
            duration_ms: completion.duration_ms,
            dictionary_entry_count: None,
            has_audio_recording: None,
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: None,
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        match persistence.history.append_with_retention(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            Ok(()) => {
                let revision = persistence.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
                self.event_publisher().publish(
                    None,
                    BackendEventKind::HistoryChanged(HistoryChange { revision }),
                );
            }
            Err(error) => log::warn!("failed to persist QA history: {error}"),
        }
    }

    async fn cancel_inner(
        &self,
        requested_session_id: Option<SessionId>,
        clear: bool,
    ) -> Result<(), BackendError> {
        let hold = self.runtime_work.cleanup_hold();
        let context = match self.prepare_cancel(requested_session_id, clear) {
            Ok(Some(context)) => context,
            Ok(None) => {
                hold.complete();
                return Ok(());
            }
            Err(error) => {
                hold.complete();
                return Err(error);
            }
        };
        let service = self.clone();
        self.runtime_work
            .cleanup_with_hold(
                hold,
                Box::pin(async move { service.finish_cancel(context).await }),
            )
            .await
    }

    fn prepare_cancel(
        &self,
        requested_session_id: Option<SessionId>,
        clear: bool,
    ) -> Result<Option<CancelContext>, BackendError> {
        let _presentation = self
            .presentation
            .lock()
            .expect("QA presentation lock poisoned");
        let (
            runtime_session_id,
            cancelled_session_id,
            conversation_id,
            expected_preview_session_id,
            bound_preview,
            preview_edit_owner,
            publish_cancelled,
        ) = {
            let mut state = self.state.lock().expect("QA state lock poisoned");
            let active_session_id = state.snapshot.session_id;
            if let Some(requested) = requested_session_id {
                if Some(requested) != active_session_id {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "QA session is no longer active",
                    ));
                }
            }
            if !clear
                && matches!(state.snapshot.phase, QaPhase::Idle | QaPhase::Cancelled)
                && active_session_id.is_none()
            {
                return Ok(None);
            }
            let publish_cancelled =
                !matches!(state.snapshot.phase, QaPhase::Idle | QaPhase::Cancelled);
            let runtime_session_id = matches!(
                state.snapshot.phase,
                QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
            )
            .then_some(active_session_id)
            .flatten();
            if publish_cancelled {
                state.snapshot.phase = QaPhase::Cancelled;
                state.snapshot.activity = None;
                if !clear && runtime_session_id.is_some() && state.snapshot.edit_instruction_mode {
                    state.snapshot.selection_preview = None;
                    if state
                        .snapshot
                        .messages
                        .last()
                        .is_some_and(|message| message.role == "user")
                    {
                        state.snapshot.messages.pop();
                    }
                }
            }
            state.snapshot.pending_approval_token = None;
            state.snapshot.last_error = None;
            let (conversation_id, expected_preview_session_id, bound_preview, preview_edit_owner) =
                if clear {
                    let conv = state.snapshot.conversation_id.take();
                    let expected = state
                        .active_edit_preview
                        .take()
                        .and_then(|bound| conv.and_then(|cid| bound.expected_session_for(cid)));
                    let edit_owner = runtime_session_id.and(conv);
                    (conv, expected, None, edit_owner)
                } else {
                    let bound = (publish_cancelled && state.snapshot.edit_instruction_mode)
                        .then(|| {
                            let conv = state.snapshot.conversation_id?;
                            state
                                .active_edit_preview
                                .filter(|bound| bound.expected_session_for(conv).is_some())
                        })
                        .flatten();
                    let edit_owner = (publish_cancelled
                        && runtime_session_id.is_some()
                        && state.snapshot.edit_instruction_mode)
                        .then_some(state.snapshot.conversation_id)
                        .flatten();
                    (None, None, bound, edit_owner)
                };
            let cancelled_session_id = (!clear && publish_cancelled)
                .then_some(active_session_id)
                .flatten();
            (
                runtime_session_id,
                cancelled_session_id,
                conversation_id,
                expected_preview_session_id,
                bound_preview,
                preview_edit_owner,
                publish_cancelled,
            )
        };
        let preview_edit_cancel = preview_edit_owner.and_then(|owner| {
            self.selection_voice
                .as_ref()
                .map(|voice| voice.cancel_preview_edit(Some(owner)))
        });
        if let Some(session_id) = requested_session_id.or(runtime_session_id) {
            self.voice_sessions.release(session_id);
        }
        if publish_cancelled {
            self.publish_snapshot(QaStateKind::Cancelled, None);
        }
        if let Some(responder) = self.responder() {
            if let Some(id) = runtime_session_id {
                responder.cancel(id);
            }
            if clear {
                responder.dismiss();
            }
        }
        let host_result = if clear {
            {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                state.snapshot = QaSnapshot::default();
                state.active_edit_preview = None;
            }
            self.publish_snapshot(QaStateKind::Idle, None);
            self.host_actions.request(HostAction::HideQa)
        } else {
            Ok(())
        };
        Ok(Some(CancelContext {
            runtime_session_id,
            cancelled_session_id,
            conversation_id,
            expected_preview_session_id,
            bound_preview,
            preview_edit_cancel,
            host_result,
            clear,
        }))
    }

    async fn finish_cancel(&self, context: CancelContext) -> Result<(), BackendError> {
        let runtime_cancel = async {
            if let Some(session_id) = context.runtime_session_id {
                self.runtime.cancel(session_id).await
            } else {
                Ok(())
            }
        };
        let preview_edit_cancel = async {
            if let Some(cancel_edit) = context.preview_edit_cancel {
                if let Err(error) = cancel_edit.await {
                    if error.code != BackendErrorCode::Unsupported {
                        log::warn!(
                            "failed to cancel in-flight QA preview edit ({:?}): {error}",
                            error.code
                        );
                    }
                }
            }
        };
        let (runtime_result, ()) =
            futures_util::future::join(runtime_cancel, preview_edit_cancel).await;
        if context.clear {
            self.clear_edit_preview_if_matches(
                context.conversation_id,
                context.expected_preview_session_id,
            )
            .await;
        } else if let (Some(cancelled_id), Some(bound)) =
            (context.cancelled_session_id, context.bound_preview)
        {
            let live_preview = self.live_preview_for_bound(bound).await;
            let _presentation = self
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            let mut state = self.state.lock().expect("QA state lock poisoned");
            if state.snapshot.session_id == Some(cancelled_id)
                && state.snapshot.phase == QaPhase::Cancelled
                && state.snapshot.edit_instruction_mode
                && state.active_edit_preview == Some(bound)
            {
                state.snapshot.edit_apply_available = live_preview.is_some();
                state.snapshot.edit_revert_available = live_preview
                    .as_ref()
                    .is_some_and(|preview| preview.can_revert);
                publish_qa_snapshot_impl(
                    &self.event_publisher(),
                    &state.snapshot,
                    QaStateKind::Cancelled,
                    None,
                    None,
                    true,
                );
            }
        }
        context.host_result?;
        runtime_result
    }

    async fn cancel_preview_edit_best_effort(&self, conversation_id: SessionId) {
        let Some(selection_voice) = &self.selection_voice else {
            return;
        };
        if let Err(error) = selection_voice
            .cancel_preview_edit(Some(conversation_id))
            .await
        {
            if error.code != BackendErrorCode::Unsupported {
                log::warn!(
                    "failed to cancel in-flight QA preview edit ({:?}): {error}",
                    error.code
                );
            }
        }
    }

    async fn cancel_runtime_best_effort(&self, session_id: SessionId) {
        if let Err(error) = self
            .runtime_work
            .cleanup(self.runtime.cancel(session_id))
            .await
        {
            log::warn!("failed to release QA runtime session after an error: {error}");
        }
    }

    async fn cancel_selection_voice_session_best_effort(&self, session_id: SessionId) {
        let Some(selection_voice) = &self.selection_voice else {
            return;
        };
        if let Err(error) = selection_voice.cancel(Some(session_id)).await {
            log::warn!(
                "failed to cancel unbound QA edit preview ({:?})",
                error.code
            );
        }
    }

    async fn clear_edit_preview_if_matches(
        &self,
        conversation_id: Option<SessionId>,
        expected_preview_session_id: Option<SessionId>,
    ) {
        let (Some(selection_voice), Some(conversation_id)) =
            (&self.selection_voice, conversation_id)
        else {
            return;
        };
        let preview = match selection_voice.preview(Some(conversation_id)).await {
            Ok(preview) => preview,
            Err(error) if error.code == BackendErrorCode::Unsupported => return,
            Err(error) => {
                log::warn!(
                    "failed to query QA edit preview while dismissing ({:?})",
                    error.code
                );
                return;
            }
        };
        if let Some(preview) = preview {
            if expected_preview_session_id.is_some_and(|expected| preview.session_id != expected) {
                return;
            }
            if let Err(error) = selection_voice.cancel(Some(preview.session_id)).await {
                log::warn!(
                    "failed to clear QA edit preview while dismissing ({:?})",
                    error.code
                );
            }
        }
    }
}

impl QaApi for QaService {
    fn new_conversation(
        &self,
        expected: Option<SessionId>,
        reference: Option<String>,
    ) -> Result<(), BackendError> {
        let _work = self.begin_runtime_work()?;
        let _presentation = self
            .presentation
            .lock()
            .expect("QA presentation lock poisoned");
        let mut state = self.state.lock().expect("QA state lock poisoned");
        ensure_qa_idle(&state.snapshot)?;
        if !state.snapshot.panel_open
            || state.snapshot.edit_instruction_mode
            || state.snapshot.session_id != expected
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "askSessionChanged",
            ));
        }
        let responder = self.responder().ok_or_else(|| {
            BackendError::new(BackendErrorCode::Unsupported, "askReferenceUnavailable")
        })?;
        responder.reset(reference)?;
        self.runtime.clear_pending_input();
        state.snapshot = QaSnapshot {
            panel_open: true,
            ..QaSnapshot::default()
        };
        state.active_edit_preview = None;
        publish_qa_snapshot(
            &self.event_publisher(),
            &state.snapshot,
            QaStateKind::Idle,
            None,
            None,
        );
        Ok(())
    }

    fn default_shortcut_behavior(&self) -> crate::shared_types::QaShortcutBehavior {
        use crate::shared_types::QaShortcutBehavior;
        if self.responder().is_some_and(|r| !r.auto_voice_on_open()) {
            QaShortcutBehavior::Open
        } else {
            QaShortcutBehavior::Record
        }
    }

    fn bind_text_responder(&self, responder: Weak<dyn QaTextResponder>) {
        *self.responder.lock().expect("QA responder lock poisoned") = Some(responder);
    }

    fn ensure_voice_questions_available(&self) -> Result<(), BackendError> {
        if self.runtime.voice_questions_available() {
            Ok(())
        } else {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                VOICE_QUESTIONS_UNAVAILABLE,
            ))
        }
    }

    fn ask_history_sink(&self) -> Option<Arc<standalone::AskHistorySink>> {
        Some(self.standalone_history_sink())
    }

    fn bind_runtime_restore_guard(
        &self,
        guard: crate::domains::RuntimeRestoreGuard,
        spawner: Arc<dyn crate::config::TaskSpawner>,
    ) -> Result<(), BackendError> {
        self.runtime_work.bind(guard, spawner)
    }

    fn runtime_restore_idle(&self) -> bool {
        self.state.lock().is_ok_and(|state| {
            matches!(
                state.snapshot.phase,
                QaPhase::Idle | QaPhase::Completed | QaPhase::Cancelled | QaPhase::Failed
            ) && self.runtime_work.runtime_restore_idle()
        })
    }

    fn bind_event_publisher(&self, publisher: BackendEventPublisher) {
        *self
            .events
            .lock()
            .expect("QA event publisher lock poisoned") = Some(publisher);
    }

    fn show(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _presentation = service
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            service.host_actions.request(HostAction::ShowQa)?;
            let mut state = service.state.lock().expect("QA state lock poisoned");
            state.snapshot.panel_open = true;
            service.event_publisher().publish(
                state.snapshot.session_id,
                BackendEventKind::QaState(QaStateEvent::from_snapshot(&state.snapshot)),
            );
            Ok(())
        })
    }

    fn snapshot(&self) -> BoxFuture<'static, Result<QaSnapshot, BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            Ok(state
                .lock()
                .expect("QA state lock poisoned")
                .snapshot
                .clone())
        })
    }

    fn start_question(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service.ensure_voice_questions_available()?;
            service.begin_recording().await
        })
    }

    fn toggle_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let snapshot = service
                .state
                .lock()
                .expect("QA state lock poisoned")
                .snapshot
                .clone();
            match (snapshot.phase, snapshot.session_id) {
                (QaPhase::Recording, Some(session_id)) => {
                    service.finish_recording(session_id).await
                }
                (QaPhase::Idle | QaPhase::Completed | QaPhase::Cancelled | QaPhase::Failed, _) => {
                    service.begin_recording().await
                }
                _ => Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "QA session is busy",
                )),
            }
        })
    }

    fn recording_fault(
        &self,
        session_id: SessionId,
        error: BackendError,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        self.runtime_work.cleanup(Box::pin(async move {
            {
                let state = service.state.lock().expect("QA state lock poisoned");
                ensure_current_phase(&state.snapshot, session_id, QaPhase::Recording)?;
            }
            service
                .fail_if_current(session_id, QaFailureStage::Recording, &error)
                .await;
            service.voice_sessions.release(session_id);
            service.runtime.cancel(session_id).await
        }))
    }

    fn stop_recording(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.finish_recording(session_id).await })
    }

    fn submit_text(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.submit_text_inner(text).await })
    }

    fn submit_text_in_context(
        &self,
        text: String,
        expected_session: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.submit_text_with_options(text, expected_session, QaTextOptions::default())
    }

    fn submit_text_with_options(
        &self,
        text: String,
        expected_session: Option<SessionId>,
        options: QaTextOptions,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .submit_inner(QaSubmission::ScopedText {
                    text,
                    expected_session,
                    options,
                })
                .await
        })
    }

    fn submit_captured_text(&self, input: QaInput) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.submit_inner(QaSubmission::Captured(input)).await })
    }

    fn submit_selection_edit(
        &self,
        selection_voice_session_id: SessionId,
        capture: crate::domains::SelectionCapture,
        instruction: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            service
                .submit_selection_edit_inner(selection_voice_session_id, capture, instruction)
                .await
        })
    }

    fn set_edit_instruction_mode(
        &self,
        enabled: bool,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _presentation = service
                .presentation
                .lock()
                .expect("QA presentation lock poisoned");
            let mut state = service.state.lock().expect("QA state lock poisoned");
            if matches!(
                state.snapshot.phase,
                QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "QA mode cannot change during an active turn",
                ));
            }
            state.snapshot.edit_instruction_mode = enabled;
            publish_qa_snapshot_impl(
                &service.event_publisher(),
                &state.snapshot,
                QaStateKind::Answer,
                None,
                None,
                true,
            );
            Ok(())
        })
    }

    fn revert_edit_preview(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            {
                let mut state = service.state.lock().expect("QA state lock poisoned");
                edit_session::ensure_edit_actionable_phase(
                    &state.snapshot,
                    state.active_edit_preview,
                    session_id,
                )?;
                let owner = state.snapshot.conversation_id.ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "QA conversation owner is unavailable",
                    )
                })?;
                let message_index = state
                    .snapshot
                    .messages
                    .iter()
                    .rposition(|message| message.role == "assistant")
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "QA assistant answer is unavailable",
                        )
                    })?;
                let preview = service
                    .selection_voice
                    .as_ref()
                    .ok_or_else(edit_session::selection_editing_unavailable_error)?
                    .revert_preview(Some(owner))?;
                if state
                    .active_edit_preview
                    .and_then(|bound| bound.expected_session_for(owner))
                    .is_some_and(|expected| preview.session_id != expected)
                {
                    return Err(edit_session::target_changed_error());
                }
                state.active_edit_preview = Some(BoundEditPreview {
                    conversation_id: owner,
                    selection_voice_session_id: preview.session_id,
                });
                state.snapshot.messages[message_index].content = preview.text;
                state.snapshot.phase = QaPhase::Completed;
                state.snapshot.last_error = None;
                state.snapshot.edit_apply_available = true;
                state.snapshot.edit_revert_available = preview.can_revert;
                publish_qa_snapshot(
                    &service.event_publisher(),
                    &state.snapshot,
                    QaStateKind::Answer,
                    None,
                    None,
                );
            }
            Ok(())
        })
    }

    fn begin_edit_preview_apply(
        &self,
        session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<crate::domains::SelectionVoiceApplyTicket, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let state = service.state.lock().expect("QA state lock poisoned");
            edit_session::ensure_edit_actionable_phase(
                &state.snapshot,
                state.active_edit_preview,
                session_id,
            )?;
            let owner = state.snapshot.conversation_id.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "QA conversation owner is unavailable",
                )
            })?;
            service
                .selection_voice
                .as_ref()
                .ok_or_else(edit_session::selection_editing_unavailable_error)?
                .begin_preview_apply(Some(owner), text)
        })
    }

    fn cancel(
        &self,
        session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.cancel_inner(session_id, false).await })
    }

    fn dismiss(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.cancel_inner(None, true).await })
    }

    fn dismiss_session(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let service = self.clone();
        Box::pin(async move { service.cancel_inner(Some(session_id), true).await })
    }
}

struct QaServiceProgress {
    state: Arc<Mutex<QaState>>,
    events: BackendEventPublisher,
}

impl QaProgressSink for QaServiceProgress {
    fn publish(&self, session_id: SessionId, progress: QaProgress) -> Result<(), BackendError> {
        match progress {
            QaProgress::Activity(activity) => {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                ensure_current_phase(&state.snapshot, session_id, QaPhase::Thinking)?;
                state.snapshot.activity = Some(activity);
                publish_qa_snapshot(&self.events, &state.snapshot, QaStateKind::Activity, None, None);
            }
            QaProgress::RecordingLevel(level) => {
                let state = self.state.lock().expect("QA state lock poisoned");
                ensure_current_phase(&state.snapshot, session_id, QaPhase::Recording)?;
                let level = if level.is_finite() {
                    level.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::QaLevel(QaRecordingLevel {
                        session_id: session_id.to_string(),
                        level,
                    }),
                );
            }
            QaProgress::SelectionCaptured(selection) => {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                ensure_current_phase(&state.snapshot, session_id, QaPhase::Recording)?;
                if state.snapshot.edit_instruction_mode
                    && edit_session::has_bound_preview(&state.snapshot, state.active_edit_preview)
                {
                    return Ok(());
                }
                state.snapshot.selection_preview = selection;
                publish_qa_snapshot(
                    &self.events,
                    &state.snapshot,
                    QaStateKind::Recording,
                    None,
                    None,
                );
            }
            QaProgress::AnswerDelta(chunk) => {
                let state = self.state.lock().expect("QA state lock poisoned");
                let snapshot = &state.snapshot;
                if snapshot.session_id != Some(session_id)
                    || !matches!(
                        snapshot.phase,
                        QaPhase::Thinking | QaPhase::AwaitingApproval
                    )
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "QA session is no longer active",
                    ));
                }
                publish_qa_snapshot(
                    &self.events,
                    snapshot,
                    QaStateKind::AnswerDelta,
                    Some(chunk),
                    None,
                );
            }
            QaProgress::AwaitingApproval { token } => {
                let mut state = self.state.lock().expect("QA state lock poisoned");
                ensure_current_phase(&state.snapshot, session_id, QaPhase::Thinking)?;
                state.snapshot.phase = QaPhase::AwaitingApproval;
                state.snapshot.pending_approval_token = Some(token);
                publish_qa_snapshot(
                    &self.events,
                    &state.snapshot,
                    QaStateKind::AwaitingApproval,
                    None,
                    None,
                );
            }
        }
        Ok(())
    }
}

fn ensure_qa_idle(snapshot: &QaSnapshot) -> Result<(), BackendError> {
    if matches!(
        snapshot.phase,
        QaPhase::Recording | QaPhase::Thinking | QaPhase::AwaitingApproval
    ) {
        return Err(BackendError::new(
            BackendErrorCode::Busy,
            "QA session is busy",
        ));
    }
    Ok(())
}

fn ensure_current_phase(
    snapshot: &QaSnapshot,
    session_id: SessionId,
    phase: QaPhase,
) -> Result<(), BackendError> {
    if snapshot.session_id != Some(session_id) || snapshot.phase != phase {
        return Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "QA session is no longer active",
        ));
    }
    Ok(())
}

fn compose_qa_user_content(selection_text: &str, question: &str) -> String {
    if selection_text.trim().is_empty() {
        return question.to_string();
    }
    let safe_selection =
        crate::prompts::sanitize_for_xml_envelope(selection_text.trim(), "selected_text");
    format!("<selected_text>\n{safe_selection}\n</selected_text>\n\n# 我的问题\n{question}")
}

fn publish_qa_snapshot(
    events: &BackendEventPublisher,
    snapshot: &QaSnapshot,
    kind: QaStateKind,
    chunk: Option<String>,
    error: Option<String>,
) {
    publish_qa_snapshot_impl(events, snapshot, kind, chunk, error, false);
}

fn publish_qa_snapshot_impl(
    events: &BackendEventPublisher,
    snapshot: &QaSnapshot,
    kind: QaStateKind,
    chunk: Option<String>,
    error: Option<String>,
    force_edit_fields: bool,
) {
    events.publish(
        snapshot.session_id,
        BackendEventKind::QaState(QaStateEvent::from_snapshot_transition(
            snapshot,
            kind,
            chunk,
            error,
            force_edit_fields,
        )),
    );
}

#[cfg(test)]
mod runtime_restore_tests {
    use super::*;
    use crate::domains::QaTurnResult;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    #[derive(Clone, Default)]
    struct Runtime {
        calls: Arc<AtomicUsize>,
        block_prepare: Arc<AtomicBool>,
        fail_prepare: Arc<AtomicBool>,
        prepare_entered: Arc<tokio::sync::Notify>,
        prepare_release: Arc<tokio::sync::Notify>,
        block_cancel: Arc<AtomicBool>,
        cancel_entered: Arc<tokio::sync::Notify>,
        cancel_release: Arc<tokio::sync::Notify>,
        cancel_done: Arc<tokio::sync::Notify>,
    }
    impl QaRuntimeAdapter for Runtime {
        fn prepare_text(
            &self,
            _: SessionId,
            text: String,
        ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
            let this = self.clone();
            Box::pin(async move {
                this.calls.fetch_add(1, Ordering::SeqCst);
                if this.fail_prepare.load(Ordering::SeqCst) {
                    return Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "fixture prepare failure",
                    ));
                }
                if this.block_prepare.load(Ordering::SeqCst) {
                    this.prepare_entered.notify_one();
                    this.prepare_release.notified().await;
                }
                Ok(QaInput {
                    text,
                    selection_text: None,
                    selection_source_app: None,
                })
            })
        }
        fn start_recording(
            &self,
            _: SessionId,
            _: Arc<dyn QaProgressSink>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn finish_recording(
            &self,
            _: SessionId,
        ) -> BoxFuture<'static, Result<QaInput, BackendError>> {
            Box::pin(async {
                Ok(QaInput {
                    text: "question".into(),
                    selection_text: None,
                    selection_source_app: None,
                })
            })
        }
        fn answer(
            &self,
            _: QaTurnRequest,
            _: Arc<dyn QaProgressSink>,
        ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
            Box::pin(async {
                Ok(QaTurnResult {
                    answer: "answer".into(),
                })
            })
        }
        fn cancel(&self, _: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
            let this = self.clone();
            Box::pin(async move {
                if this.block_cancel.load(Ordering::SeqCst) {
                    this.cancel_entered.notify_one();
                    this.cancel_release.notified().await;
                }
                this.cancel_done.notify_one();
                Ok(())
            })
        }
    }
    fn service(runtime: Runtime, restoring: Arc<AtomicBool>) -> QaService {
        let service = QaService::new(Arc::new(runtime), Arc::new(crate::ports::NoopHostActions));
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(32),
        )));
        service
            .bind_runtime_restore_guard(
                Arc::new(move || {
                    if restoring.load(Ordering::Acquire) {
                        Err(BackendError::new(BackendErrorCode::Busy, "restoring"))
                    } else {
                        Ok(())
                    }
                }),
                Arc::new(crate::config::TokioTaskSpawner),
            )
            .unwrap();
        service
    }

    #[tokio::test]
    async fn runtime_restore_rejects_qa_text_and_voice_before_host_work_but_keeps_snapshot_readable(
    ) {
        let runtime = Runtime::default();
        let flag = Arc::new(AtomicBool::new(true));
        let service = service(runtime.clone(), flag.clone());
        assert_eq!(
            service
                .submit_text("question".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Busy
        );
        assert_eq!(
            service.toggle_recording().await.unwrap_err().code,
            BackendErrorCode::Busy
        );
        assert_eq!(runtime.calls.load(Ordering::SeqCst), 0);
        assert_eq!(service.snapshot().await.unwrap().phase, QaPhase::Idle);
        assert!(service.runtime_restore_idle());
        flag.store(false, Ordering::Release);
        service.submit_text("question".into()).await.unwrap();
        assert_eq!(service.snapshot().await.unwrap().phase, QaPhase::Completed);
        assert!(service.runtime_restore_idle());
    }

    #[tokio::test]
    async fn runtime_restore_qa_text_lease_does_not_take_the_exclusive_voice_slot() {
        let runtime = Runtime::default();
        runtime.block_prepare.store(true, Ordering::SeqCst);
        let flag = Arc::new(AtomicBool::new(false));
        let service = service(runtime.clone(), flag.clone());
        let text = tokio::spawn(service.submit_text("question".into()));
        runtime.prepare_entered.notified().await;
        assert!(!service.runtime_restore_idle());
        let voice = SessionId::new();
        service
            .voice_sessions
            .acquire(voice, crate::voice_session::VoiceSessionKind::Dictation)
            .unwrap();
        service.voice_sessions.release(voice);
        flag.store(true, Ordering::Release);
        assert_eq!(
            service
                .submit_text("another".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Busy
        );
        runtime.prepare_release.notify_one();
        text.await.unwrap().unwrap();
        assert!(
            service.runtime_restore_idle(),
            "an attempted restore must not break the accepted turn"
        );
    }

    #[tokio::test]
    async fn runtime_restore_qa_cancel_waiter_drop_keeps_cleanup_busy_until_drained() {
        let runtime = Runtime::default();
        runtime.block_cancel.store(true, Ordering::SeqCst);
        let service = service(runtime.clone(), Arc::new(AtomicBool::new(false)));
        service.toggle_recording().await.unwrap();
        let cancel = tokio::spawn(service.cancel(None));
        runtime.cancel_entered.notified().await;
        assert_eq!(service.snapshot().await.unwrap().phase, QaPhase::Cancelled);
        assert!(!service.runtime_restore_idle());
        cancel.abort();
        assert!(cancel.await.unwrap_err().is_cancelled());
        assert!(!service.runtime_restore_idle());
        runtime.cancel_release.notify_one();
        runtime.cancel_done.notified().await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(service.runtime_restore_idle());
    }

    #[test]
    fn runtime_restore_qa_probe_cannot_pass_between_check_and_claim() {
        let flag = Arc::new(AtomicBool::new(false));
        let service = QaService::new(
            Arc::new(Runtime::default()),
            Arc::new(crate::ports::NoopHostActions),
        );
        let (checked, receive_checked) = std::sync::mpsc::channel();
        let (resume, receive_resume) = std::sync::mpsc::channel();
        let receive_resume = Mutex::new(receive_resume);
        let check_flag = flag.clone();
        service.bind_event_publisher(BackendEventPublisher::new(Arc::new(
            crate::events::EventBus::new(32),
        )));
        service
            .bind_runtime_restore_guard(
                Arc::new(move || {
                    assert!(!check_flag.load(Ordering::Acquire));
                    checked.send(()).unwrap();
                    receive_resume.lock().unwrap().recv().unwrap();
                    Ok(())
                }),
                Arc::new(crate::config::TokioTaskSpawner),
            )
            .unwrap();
        let start = std::thread::spawn({
            let service = service.clone();
            move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(service.toggle_recording())
            }
        });
        receive_checked
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        flag.store(true, Ordering::Release);
        let probe = std::thread::spawn({
            let service = service.clone();
            move || service.runtime_restore_idle()
        });
        resume.send(()).unwrap();
        start.join().unwrap().unwrap();
        assert!(!probe.join().unwrap());
    }
    #[tokio::test]
    async fn runtime_restore_error_cleanup_survives_dropping_the_failed_submit_waiter() {
        let runtime = Runtime::default();
        runtime.fail_prepare.store(true, Ordering::SeqCst);
        runtime.block_cancel.store(true, Ordering::SeqCst);
        let service = service(runtime.clone(), Arc::new(AtomicBool::new(false)));
        let submitting = tokio::spawn(service.submit_text("fixture".into()));
        runtime.cancel_entered.notified().await;
        assert_eq!(service.snapshot().await.unwrap().phase, QaPhase::Failed);
        submitting.abort();
        assert!(submitting.await.unwrap_err().is_cancelled());
        assert!(
            !service.runtime_restore_idle(),
            "error cleanup still owns native runtime work"
        );
        runtime.cancel_release.notify_one();
        runtime.cancel_done.notified().await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(service.runtime_restore_idle());
    }
    #[tokio::test]
    async fn runtime_restore_cancel_return_does_not_release_an_inflight_text_reader() {
        let runtime = Runtime::default();
        runtime.block_prepare.store(true, Ordering::SeqCst);
        let service = service(runtime.clone(), Arc::new(AtomicBool::new(false)));
        let question = tokio::spawn(service.submit_text("fixture".into()));
        runtime.prepare_entered.notified().await;
        service.cancel(None).await.unwrap();
        assert_eq!(service.snapshot().await.unwrap().phase, QaPhase::Cancelled);
        assert!(
            !service.runtime_restore_idle(),
            "old context preparation has not drained"
        );
        runtime.prepare_release.notify_one();
        assert_eq!(
            question.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert!(service.runtime_restore_idle());
    }
}
