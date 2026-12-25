use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use futures_util::future::BoxFuture;
use openless_domain::selection::PreviewRevisions;

use crate::config::Clock;
use crate::correction::apply_correction_rules;
use crate::credentials::CredentialStore;
use crate::dictation_context::{
    DictationContext, DictationProviderInvocations, DictationStartOptions, ProviderInvocation,
};
use crate::domains::{
    QaApi, SelectionCapture, SelectionVoiceApi, SelectionVoiceApplyOutcome,
    SelectionVoiceApplyTicket, SelectionVoiceDisposition, SelectionVoiceEditAction,
    SelectionVoiceEditPreviewResult, SelectionVoiceEditRequest, SelectionVoiceHotkeyAction,
    SelectionVoiceHotkeyEdge, SelectionVoiceInstructionRequest, SelectionVoiceIntentPrompt,
    SelectionVoicePhase, SelectionVoicePreview, SelectionVoicePreviewUpdate, SelectionVoiceRoute,
    SelectionVoiceSnapshot, VoiceEditPlanRequest, VoiceEditPlanResult,
};
use crate::edit_plan::{apply_selection_edit_plan, parse_edit_plan_with_priority, EditOperation, EditPlan};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::ports::{TextPolisher, TextStreamChunk, TextStreamSink};
use crate::selection_voice_intent::{
    classify_selection_voice_intent_with_provider_result, clean_selection_voice_compose_output,
    clean_selection_voice_translation_output, infer_selection_voice_translation_target,
    selection_voice_instruction_looks_like_translation, SelectionVoiceIntent,
};
use crate::shared_types::{PipelineMode, SelectionPolishOutputMode};
use crate::style_pack_store::StylePackStore;
use crate::style_packs::{style_pack_prompt, StylePromptKind};
use crate::types::{
    DictationSession, HistoryChange, HistoryInsertStatus, HistorySource, PolishMode, SessionId,
    VocabularyChange,
};
use crate::{ActivityStore, CorrectionRuleStore, DictionaryStore, HistoryStore, PreferencesStore};

#[derive(Debug, Clone)]
struct ActivePreviewEdit {
    request_id: SessionId,
    cancel_tx: tokio::sync::watch::Sender<bool>,
}

impl ActivePreviewEdit {
    fn new() -> (Self, tokio::sync::watch::Receiver<bool>) {
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        (
            Self {
                request_id: SessionId::new(),
                cancel_tx,
            },
            cancel_rx,
        )
    }

    fn cancel(&self) {
        let _ = self.cancel_tx.send(true);
    }
}

async fn wait_cancelled(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

struct ActivePreviewEditGuard {
    state: Arc<RwLock<SelectionVoiceState>>,
    session_id: SessionId,
    owner_session_id: Option<SessionId>,
    request_id: SessionId,
    completed: bool,
}

impl ActivePreviewEditGuard {
    fn disarm(&mut self) {
        self.completed = true;
    }
}

impl Drop for ActivePreviewEditGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        if let Ok(mut state) = self.state.write() {
            if state.session_id == Some(self.session_id) {
                if let Some(preview) = state.preview.as_mut() {
                    if preview.owner_session_id == self.owner_session_id
                        && preview
                            .active_edit
                            .as_ref()
                            .is_some_and(|active| active.request_id == self.request_id)
                    {
                        preview.active_edit = None;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct StoredPreview {
    owner_session_id: Option<SessionId>,
    revisions: PreviewRevisions,
    summary: Option<String>,
    active_edit: Option<ActivePreviewEdit>,
}

impl StoredPreview {
    fn cancel_active_edit(&mut self) -> Option<SessionId> {
        let active = self.active_edit.take()?;
        active.cancel();
        Some(active.request_id)
    }
}

#[derive(Default)]
struct SelectionVoiceState {
    original_clipboard_revision: Option<u64>,
    native_target: bool,
    confirmed_intent: bool,
    phase: SelectionVoicePhase,
    session_id: Option<SessionId>,
    selection: Option<SelectionCapture>,
    instruction_raw: Option<String>,
    instruction_polished: Option<String>,
    resolved_intent: Option<SelectionVoiceIntent>,
    intent_prompt: Option<SelectionVoiceIntentPrompt>,
    preview: Option<StoredPreview>,
    applying_ticket: Option<SelectionVoiceApplyTicket>,
    apply_outcome: Option<SelectionVoiceApplyOutcome>,
    started_at: Option<std::time::Instant>,
    recording_control: Option<Arc<dyn crate::ports::RecordingControlSink>>,
}

impl SelectionVoiceState {
    fn snapshot(&self) -> SelectionVoiceSnapshot {
        SelectionVoiceSnapshot {
            phase: self.phase,
            session_id: self.session_id,
            source_text: self.selection.as_ref().map(|capture| capture.text.clone()),
            instruction_raw: self.instruction_raw.clone(),
            instruction_polished: self.instruction_polished.clone(),
            intent_prompt: self.intent_prompt.clone(),
            preview: self.preview(),
            apply_outcome: self.apply_outcome,
        }
    }

    fn preview(&self) -> Option<SelectionVoicePreview> {
        let session_id = self.session_id?;
        let selection = self.selection.as_ref()?;
        let preview = self.preview.as_ref()?;
        Some(SelectionVoicePreview {
            session_id,
            owner_session_id: preview.owner_session_id,
            source_text: selection.text.clone(),
            text: preview.revisions.current().to_string(),
            summary: preview.summary.clone(),
            source_app: selection.source_app.clone(),
            can_revert: preview.revisions.can_undo(),
        })
    }

    fn ensure_session(&self, session_id: SessionId) -> Result<(), BackendError> {
        if self.session_id != Some(session_id) {
            return Err(cancelled("selection voice session is stale"));
        }
        Ok(())
    }

    fn disposition(
        &mut self,
        intent: SelectionVoiceIntent,
    ) -> Result<SelectionVoiceDisposition, BackendError> {
        let session_id = self
            .session_id
            .ok_or_else(|| invalid_state("selection voice is idle"))?;
        let selection = self
            .selection
            .clone()
            .ok_or_else(|| invalid_state("selection voice capture is unavailable"))?;
        let instruction = self
            .instruction_polished
            .clone()
            .ok_or_else(|| invalid_state("selection voice instruction is unavailable"))?;
        let intent = if intent == SelectionVoiceIntent::Edit && selection.text.trim().is_empty() {
            SelectionVoiceIntent::Compose
        } else {
            intent
        };
        self.resolved_intent = Some(intent);
        Ok(match intent {
            SelectionVoiceIntent::Question => SelectionVoiceDisposition::Question {
                session_id,
                selection,
                instruction,
            },
            SelectionVoiceIntent::Edit => SelectionVoiceDisposition::Edit {
                session_id,
                selection,
                instruction,
            },
            SelectionVoiceIntent::Compose => SelectionVoiceDisposition::Compose {
                session_id,
                selection,
                instruction,
            },
        })
    }
}

#[derive(Clone)]
pub(crate) struct SelectionVoiceService {
    state: Arc<RwLock<SelectionVoiceState>>,
    events: BackendEventPublisher,
    persistence: Arc<SelectionVoicePersistence>,
    workflow: Arc<SelectionVoiceWorkflow>,
    voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
    qa: Arc<RwLock<Option<Weak<dyn QaApi>>>>,
    auto_press_at: Arc<RwLock<Option<std::time::Instant>>>,
    runtime_work: Arc<crate::voice_session::RuntimeActivityGate>,
    applying_work: Arc<Mutex<HashMap<SessionId, crate::voice_session::RuntimeActivityHold>>>,
}

struct SelectionVoiceWorkflow {
    config: Arc<crate::BackendConfig>,
    runtime: Option<Arc<dyn crate::domains::SelectionRuntimeAdapter>>,
    preferences: Arc<PreferencesStore>,
    correction_rules: Arc<CorrectionRuleStore>,
    credential_store: Arc<dyn CredentialStore>,
    style_packs: Arc<StylePackStore>,
    polisher: Option<Arc<dyn TextPolisher>>,
}

struct SelectionVoicePersistence {
    config: Arc<crate::BackendConfig>,
    preferences: Arc<PreferencesStore>,
    history: Arc<HistoryStore>,
    history_revision: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
    vocabulary: Arc<DictionaryStore>,
    vocabulary_revision: Arc<AtomicU64>,
    correction_rules: Arc<CorrectionRuleStore>,
    activity: Arc<ActivityStore>,
    events: BackendEventPublisher,
}

impl SelectionVoiceService {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        config: Arc<crate::BackendConfig>,
        events: BackendEventPublisher,
        preferences: Arc<PreferencesStore>,
        history: Arc<HistoryStore>,
        history_revision: Arc<AtomicU64>,
        clock: Arc<dyn Clock>,
        vocabulary: Arc<DictionaryStore>,
        vocabulary_revision: Arc<AtomicU64>,
        correction_rules: Arc<CorrectionRuleStore>,
        activity: Arc<ActivityStore>,
        credential_store: Arc<dyn CredentialStore>,
        style_packs: Arc<StylePackStore>,
        polisher: Option<Arc<dyn TextPolisher>>,
        voice_sessions: Arc<crate::voice_session::VoiceSessionGate>,
        runtime: Option<Arc<dyn crate::domains::SelectionRuntimeAdapter>>,
    ) -> Self {
        Self {
            state: Arc::new(RwLock::new(SelectionVoiceState::default())),
            events: events.clone(),
            persistence: Arc::new(SelectionVoicePersistence {
                config: Arc::clone(&config),
                preferences: Arc::clone(&preferences),
                history,
                history_revision,
                clock,
                vocabulary,
                vocabulary_revision,
                correction_rules: Arc::clone(&correction_rules),
                activity,
                events,
            }),
            workflow: Arc::new(SelectionVoiceWorkflow {
                config,
                runtime,
                preferences,
                correction_rules,
                credential_store,
                style_packs,
                polisher,
            }),
            voice_sessions,
            qa: Arc::new(RwLock::new(None)),
            auto_press_at: Arc::new(RwLock::new(None)),
            runtime_work: Arc::new(crate::voice_session::RuntimeActivityGate::default()),
            applying_work: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn begin_runtime_work(
        &self,
    ) -> Result<crate::voice_session::RuntimeActivityHold, BackendError> {
        let state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if matches!(
            state.phase,
            SelectionVoicePhase::Recording
                | SelectionVoicePhase::Processing
                | SelectionVoicePhase::AwaitingIntent
                | SelectionVoicePhase::Preview
                | SelectionVoicePhase::Applying
        ) {
            Ok(self.runtime_work.existing_work())
        } else {
            self.runtime_work.acquire()
        }
    }

    fn qa(&self) -> Result<Arc<dyn QaApi>, BackendError> {
        self.qa
            .read()
            .expect("selection voice QA binding lock poisoned")
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Unsupported,
                    "selection voice QA routing is unavailable",
                )
            })
    }

    fn begin_session(
        &self,
        native_id: Option<SessionId>,
        capture: SelectionCapture,
        phase: SelectionVoicePhase,
    ) -> Result<SessionId, BackendError> {
        let _runtime = self.begin_runtime_work()?;
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if matches!(
            state.phase,
            SelectionVoicePhase::Recording
                | SelectionVoicePhase::Processing
                | SelectionVoicePhase::AwaitingIntent
                | SelectionVoicePhase::Preview
                | SelectionVoicePhase::Applying
        ) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection voice session is already active",
            ));
        }
        let session_id = native_id.unwrap_or_default();
        let original_saved = !capture.text.is_empty();
        if original_saved {
            let prefs = self.persistence.preferences.get();
            let record = crate::selection_service::original_record(
                &self.persistence.config.platform_profile,
                session_id,
                &capture,
                PolishMode::Light,
                HistorySource::SelectionVoiceEdit,
                self.persistence.clock.now_utc().to_rfc3339(),
            );
            self.persistence.history.upsert_with_retention(
                record,
                prefs.history_retention_days,
                prefs.history_max_entries,
            )?;
        }
        if phase == SelectionVoicePhase::Recording {
            self.voice_sessions.acquire(
                session_id,
                crate::voice_session::VoiceSessionKind::SelectionVoice,
            )?;
        }
        *state = SelectionVoiceState {
            phase,
            session_id: Some(session_id),
            selection: Some(capture),
            native_target: native_id.is_some(),
            started_at: Some(std::time::Instant::now()),
            ..SelectionVoiceState::default()
        };
        let snapshot = state.snapshot();
        drop(state);
        if original_saved { self.persistence.publish_history_changed(); }
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionVoiceStateChanged(snapshot),
        );
        Ok(session_id)
    }

    async fn protect_original(
        &self,
        session_id: SessionId,
        text: String,
    ) -> Result<(), BackendError> {
        if text.is_empty() {
            return Ok(());
        }
        let runtime = self.workflow.runtime.as_ref().ok_or_else(|| {
            BackendError::new(BackendErrorCode::Unsupported, "selectionOriginalCopyFailed")
        })?;
        let revision = runtime.protect_original(session_id, text).await?;
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        state.ensure_session(session_id)?;
        if !matches!(
            state.phase,
            SelectionVoicePhase::Recording | SelectionVoicePhase::Processing
        ) {
            return Err(cancelled("selection voice cancelled during protection"));
        }
        state.original_clipboard_revision = revision;
        Ok(())
    }

    fn begin_existing_preview_edit(
        &self,
        owner_session_id: Option<SessionId>,
    ) -> Result<
        Option<(
            SessionId,
            String,
            SessionId,
            tokio::sync::watch::Receiver<bool>,
        )>,
        BackendError,
    > {
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if state.phase != SelectionVoicePhase::Preview {
            return Ok(None);
        }
        let Some(session_id) = state.session_id else {
            return Ok(None);
        };
        let Some(preview) = state
            .preview
            .as_mut()
            .filter(|preview| preview.owner_session_id == owner_session_id)
        else {
            return Ok(None);
        };
        if preview.active_edit.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection voice preview edit is already in progress",
            ));
        }
        let draft = preview.revisions.current().to_string();
        let (active, cancel_rx) = ActivePreviewEdit::new();
        let request_id = active.request_id;
        preview.active_edit = Some(active);
        Ok(Some((session_id, draft, request_id, cancel_rx)))
    }

    fn commit_existing_preview_edit(
        &self,
        session_id: SessionId,
        owner_session_id: Option<SessionId>,
        request_id: SessionId,
        text: String,
        summary: Option<String>,
    ) -> Result<SelectionVoicePreview, BackendError> {
        if text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selection voice preview must not be empty",
            ));
        }
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if state.session_id != Some(session_id) || state.phase != SelectionVoicePhase::Preview {
            return Err(cancelled("selection voice preview edit was cancelled"));
        }
        let preview = state
            .preview
            .as_mut()
            .filter(|preview| preview.owner_session_id == owner_session_id)
            .ok_or_else(|| cancelled("selection voice preview owner is stale"))?;
        if !preview
            .active_edit
            .as_ref()
            .is_some_and(|active| active.request_id == request_id)
        {
            return Err(cancelled("selection voice preview edit was cancelled"));
        }
        preview.active_edit = None;
        preview.revisions.push(text);
        preview.summary = summary;
        let snapshot = state.snapshot();
        let updated = snapshot
            .preview
            .clone()
            .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionVoiceStateChanged(snapshot),
        );
        Ok(updated)
    }

    /// Generates draft text for Compose intent and transitions to ReadyToApply.
    fn prepare_compose(
        &self,
        session_id: SessionId,
        owner_session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<SelectionVoiceEditAction, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            let instruction = {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                state.ensure_session(session_id)?;
                if state.phase != SelectionVoicePhase::Processing
                    || state.resolved_intent != Some(SelectionVoiceIntent::Compose)
                {
                    return Err(invalid_state("selection voice compose is not ready"));
                }
                let _selection = state
                    .selection
                    .as_ref()
                    .ok_or_else(|| invalid_state("selection voice capture is unavailable"))?;
                state
                    .instruction_polished
                    .clone()
                    .ok_or_else(|| invalid_state("selection voice instruction is unavailable"))?
            };

            let (text, summary) = service
                .workflow
                .generate_compose(session_id, &instruction)
                .await?;
            service
                .set_preview(SelectionVoicePreviewUpdate {
                    session_id,
                    owner_session_id,
                    text,
                    summary,
                })
                .await?;
            let preview = service
                .preview(owner_session_id)
                .await?
                .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
            Ok(SelectionVoiceEditAction::ReadyToApply { preview })
        })
    }
}

struct DiscardTextStream;

impl TextStreamSink for DiscardTextStream {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

impl SelectionVoiceWorkflow {
    fn corrected_instruction(&self, transcript: &str) -> Result<String, BackendError> {
        let rules = self.correction_rules.list()?;
        Ok(apply_correction_rules(transcript, &rules))
    }

    async fn model_text(
        &self,
        session_id: SessionId,
        preferences: &crate::shared_types::UserPreferences,
        input: String,
        system_prompt: String,
        translation_target: Option<&str>,
        edit_plan_input: bool,
    ) -> Result<String, BackendError> {
        let text = crate::provider_resolution::resolve_selection_text_provider(
            &self.credential_store,
            preferences,
        )
        .await?;
        let mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let (llm, omni) = match mode {
            PipelineMode::Multimodal => {
                let llm = if crate::provider_rules::omni_uses_text_provider_for_auxiliary(
                    &text.provider_type,
                ) {
                    crate::provider_resolution::resolve_session_provider(
                        &self.credential_store,
                        crate::credentials::ProviderSlot::Llm,
                        &preferences.active_llm_provider,
                    )
                    .await?
                } else {
                    ProviderInvocation::for_provider("selection-voice-unused-llm")
                };
                (llm, text)
            }
            PipelineMode::Traditional | PipelineMode::Deepseek => (
                text,
                ProviderInvocation::for_provider("selection-voice-unused-omni"),
            ),
        };
        let translation_only = translation_target.is_some();
        let style_pack = crate::style_packs::builtin_style_pack_for_mode(if translation_only {
            PolishMode::Raw
        } else {
            PolishMode::Light
        });
        let mut context = DictationContext::capture_with_policy(
            preferences,
            &style_pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider("selection-voice-unused-asr"),
                llm,
                omni,
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions::default(),
            crate::dictation_context::DictationCapturePolicy::without_inserter(
                &self.config.platform_profile,
                preferences,
            ),
        );
        context.asr.prompt = None;
        context.polish.mode = if translation_only {
            PolishMode::Raw
        } else {
            PolishMode::Light
        };
        context.polish.style_system_prompt = if translation_only {
            style_pack.prompt
        } else {
            system_prompt
        };
        context.polish.translation_active = translation_only;
        context.polish.edit_plan_input = edit_plan_input;
        context.polish.direct_system_prompt = !translation_only && !edit_plan_input;
        context.polish.selection_input = edit_plan_input || translation_only;
        context.polish.translation_target_language = translation_target.unwrap_or_default().into();
        context.polish.hotwords.clear();
        context.polish.cursor_context = None;
        context.polish.context_window_minutes = 0;
        context.polish.prior_turns.clear();
        let output = if context.pipeline_mode == PipelineMode::Multimodal
            && !crate::provider_rules::omni_uses_text_provider_for_auxiliary(
                &context.omni.provider_type,
            ) {
            crate::cloud_providers::polish_with_omni_text(
                self.credential_store.as_ref(),
                &context,
                &input,
            )
            .await?
        } else {
            let polisher = self.polisher.as_ref().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Unsupported,
                    "selection voice model runtime is not configured",
                )
            })?;
            polisher
                .polish(
                    session_id,
                    Arc::new(context),
                    input,
                    Arc::new(DiscardTextStream),
                )
                .await?
        };
        let text = output.text.trim().to_string();
        if text.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "selection voice model returned empty text",
            ));
        }
        Ok(text)
    }

    async fn polish_instruction(
        &self,
        session_id: SessionId,
        preferences: &crate::shared_types::UserPreferences,
        instruction: String,
    ) -> Result<String, BackendError> {
        self.model_text(
            session_id,
            preferences,
            instruction,
            crate::prompts::selection_voice_instruction_polish_prompt(),
            None,
            false,
        )
        .await
    }

    async fn auto_classification(
        &self,
        session_id: SessionId,
        preferences: &crate::shared_types::UserPreferences,
        instruction: &str,
    ) -> Option<String> {
        if preferences.selection_voice_intent_mode != crate::types::SelectionVoiceIntentMode::Auto {
            return None;
        }
        match self
            .model_text(
                session_id,
                preferences,
                instruction.to_string(),
                crate::prompts::selection_voice_intent_classification_prompt(),
                None,
                false,
            )
            .await
        {
            Ok(classification) => Some(classification),
            Err(error) => {
                log::warn!(
                    "selection voice intent model failed: {error}; using the core heuristic"
                );
                None
            }
        }
    }

    async fn generate_edit_plan(
        &self,
        session_id: SessionId,
        draft: &str,
        instruction: &str,
    ) -> Result<EditPlan, BackendError> {
        self.generate_edit_plan_with_context(session_id, "", draft, instruction)
            .await
    }

    async fn generate_edit_plan_with_context(
        &self,
        session_id: SessionId,
        field_context: &str,
        draft: &str,
        instruction: &str,
    ) -> Result<EditPlan, BackendError> {
        let preferences = self.preferences.get();
        if selection_voice_instruction_looks_like_translation(instruction) {
            let target = infer_selection_voice_translation_target(instruction, &preferences);
            if !target.is_empty() {
                return self
                    .generate_translation_plan(session_id, draft, &target, &preferences)
                    .await;
            }
        }

        let safe_field_context =
            crate::prompts::sanitize_for_xml_envelope(field_context, "field_context");
        let safe_draft = crate::prompts::escape_xml_envelope(draft, "draft");
        let safe_instruction =
            crate::prompts::sanitize_for_xml_envelope(instruction, "instruction");
        let input = format!(
            "<field_context>\n{safe_field_context}\n</field_context>\n<draft>\n{safe_draft}\n</draft>\n\n<instruction>\n{safe_instruction}\n</instruction>"
        );
        let pack_prompt = self
            .style_packs
            .get_or_default_active(&preferences.selection_polish_style_pack_id)
            .ok()
            .map(|pack| style_pack_prompt(&pack, StylePromptKind::VoiceEdit))
            .unwrap_or_default();
        let format = preferences.selection_voice_edit_plan_format;
        let system_prompt = crate::prompts::resolve_voice_edit_system_prompt(
            &preferences.selection_voice_edit_system_prompt,
            &pack_prompt,
            format,
        );
        let raw = self
            .model_text(session_id, &preferences, input, system_prompt, None, true)
            .await?;
        match parse_edit_plan_with_priority(&raw, format) {
            Ok(plan) => Ok(plan),
            Err(error) => {
                log::warn!(
                    "selection voice EditPlan parse failed: {error}; preview={}",
                    raw.chars().take(240).collect::<String>()
                );
                if selection_voice_instruction_looks_like_translation(instruction) {
                    let target =
                        infer_selection_voice_translation_target(instruction, &preferences);
                    if !target.is_empty() {
                        return self
                            .generate_translation_plan(session_id, draft, &target, &preferences)
                            .await;
                    }
                }
                Err(BackendError::new(
                    BackendErrorCode::Provider,
                    format!(
                        "invalid EditPlan: {error}\n\n---model_output---\n{raw}\n---end_model_output---"
                    ),
                ))
            }
        }
    }

    async fn generate_translation_plan(
        &self,
        session_id: SessionId,
        draft: &str,
        target_language: &str,
        preferences: &crate::shared_types::UserPreferences,
    ) -> Result<EditPlan, BackendError> {
        let translated_raw = self
            .model_text(
                session_id,
                preferences,
                draft.to_string(),
                crate::prompts::translate_system_prompt(target_language),
                Some(target_language),
                false,
            )
            .await?;
        let translated = clean_selection_voice_translation_output(&translated_raw);
        if translated.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "translation produced empty text",
            ));
        }
        if translated == draft {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("translation unchanged for target={target_language}"),
            ));
        }
        Ok(EditPlan {
            operations: vec![EditOperation::FullRewrite { text: translated }],
            summary: Some(format!("翻译为{target_language}")),
        })
    }

    async fn generate_compose(
        &self,
        session_id: SessionId,
        instruction: &str,
    ) -> Result<(String, Option<String>), BackendError> {
        let preferences = self.preferences.get();
        let input = crate::prompts::voice_compose_user_prompt(instruction, None);
        let system_prompt = crate::prompts::voice_compose_system_prompt();
        let raw = self
            .model_text(session_id, &preferences, input, system_prompt, None, false)
            .await?;
        let text = clean_selection_voice_compose_output(&raw);
        if text.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "compose produced empty text",
            ));
        }
        Ok((text, None))
    }

    async fn generate_preview(
        &self,
        session_id: SessionId,
        draft: &str,
        instruction: &str,
    ) -> Result<(String, Option<String>), BackendError> {
        let plan = self
            .generate_edit_plan(session_id, draft, instruction)
            .await?;
        let preview = apply_selection_edit_plan(draft, &plan)
            .map_err(|error| BackendError::new(BackendErrorCode::Provider, error.to_string()))?;
        Ok((preview, plan.summary))
    }
}

impl SelectionVoicePersistence {
    fn publish_history_changed(&self) {
        let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(None, BackendEventKind::HistoryChanged(HistoryChange { revision }));
    }

    fn corrected_text(&self, text: String) -> String {
        match self.correction_rules.list() {
            Ok(rules) => apply_correction_rules(&text, &rules),
            Err(error) => {
                log::warn!(
                    "failed to load correction rules for selection voice apply: {error}; continuing without correction"
                );
                text
            }
        }
    }

    fn persist_completed(
        &self,
        ticket: SelectionVoiceApplyTicket,
        outcome: SelectionVoiceApplyOutcome,
        duration_ms: Option<u64>,
    ) {
        let preferences = self.preferences.get();
        let dictionary_entry_count = match self.vocabulary.record_hits(&ticket.replacement_text) {
            Ok(hits) => {
                if hits > 0 {
                    let revision = self.vocabulary_revision.fetch_add(1, Ordering::AcqRel) + 1;
                    self.events.publish(
                        None,
                        BackendEventKind::VocabularyChanged(VocabularyChange { revision }),
                    );
                }
                Some(hits.min(u64::from(u32::MAX)) as u32)
            }
            Err(error) => {
                log::warn!("failed to record selection voice vocabulary hits: {error}");
                None
            }
        };
        let front = crate::shared_types::split_front_app_opt_with_profile(
            ticket.source_app.as_deref(),
            &self.config.platform_profile,
        );
        let insert_status = match outcome {
            SelectionVoiceApplyOutcome::Inserted => HistoryInsertStatus::Inserted,
            SelectionVoiceApplyOutcome::PasteSent => HistoryInsertStatus::PasteSent,
            SelectionVoiceApplyOutcome::CopiedFallback => HistoryInsertStatus::CopiedFallback,
            SelectionVoiceApplyOutcome::Failed => return,
        };
        let final_chars = ticket.replacement_text.chars().count() as u64;
        let pipeline_mode = match crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        ) {
            crate::shared_types::PipelineMode::Traditional => "traditional",
            crate::shared_types::PipelineMode::Deepseek => "deepseek",
            crate::shared_types::PipelineMode::Multimodal => "multimodal",
        };
        let session = DictationSession {
            id: ticket.session_id.to_string(),
            created_at: self.clock.now_utc().to_rfc3339(),
            source: HistorySource::SelectionVoiceEdit,
            raw_transcript: ticket.source_text,
            asr_transcript: None,
            final_text: ticket.replacement_text,
            mode: PolishMode::Light,
            style_pack_id: None,
            translation_active: false,
            polish_source: ticket.summary,
            app_bundle_id: front.bundle_id,
            app_name: front.name,
            provider_failure: None,
            insert_status,
            error_code: None,
            duration_ms,
            dictionary_entry_count,
            has_audio_recording: None,
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: Some(pipeline_mode.to_string()),
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        let activity_app = session.app_name.clone();
        let mut changed = false;
        match self.history.upsert_with_retention(
            session,
            preferences.history_retention_days,
            preferences.history_max_entries,
        ) {
            Ok(()) => changed = true,
            Err(error) => log::warn!("failed to persist selection voice history: {error}"),
        }
        if let Err(error) = self.activity.bump(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            final_chars,
            duration_ms.unwrap_or_default(),
        ) {
            log::warn!("failed to persist selection voice activity: {error}");
        } else {
            changed = true;
        }
        if let Err(error) = self.activity.bump_app(&self.clock.today_local().format("%Y-%m-%d").to_string(), activity_app.as_deref()) {
            log::warn!("failed to persist application activity: {error}");
        }
        if changed {
            let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
            self.events.publish(
                None,
                BackendEventKind::HistoryChanged(HistoryChange { revision }),
            );
        }
    }
}

impl SelectionVoiceApi for SelectionVoiceService {
    fn bind_runtime_restore_guard(
        &self,
        guard: crate::domains::RuntimeRestoreGuard,
        spawner: Arc<dyn crate::config::TaskSpawner>,
    ) -> Result<(), BackendError> {
        self.runtime_work.bind(guard, spawner)
    }

    fn runtime_restore_idle(&self) -> bool {
        self.state.read().is_ok_and(|state| {
            matches!(
                state.phase,
                SelectionVoicePhase::Idle
                    | SelectionVoicePhase::Completed
                    | SelectionVoicePhase::Cancelled
                    | SelectionVoicePhase::Failed
            ) && self.runtime_work.runtime_restore_idle()
        })
    }

    fn bind_qa(&self, qa: Weak<dyn QaApi>) {
        *self
            .qa
            .write()
            .expect("selection voice QA binding lock poisoned") = Some(qa);
    }

    fn bind_recording_control(
        &self,
        session_id: SessionId,
        control: Arc<dyn crate::ports::RecordingControlSink>,
    ) -> Result<(), BackendError> {
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if state.session_id != Some(session_id) || state.phase != SelectionVoicePhase::Recording {
            drop(state);
            cancel_recording_control(Some(control), session_id)?;
            return Err(cancelled(
                "selection voice was cancelled before capture registration",
            ));
        }
        if state.recording_control.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "selection voice capture is already registered",
            ));
        }
        state.recording_control = Some(control);
        Ok(())
    }

    fn dispatch_hotkey_edge(
        &self,
        edge: SelectionVoiceHotkeyEdge,
    ) -> Result<SelectionVoiceHotkeyAction, BackendError> {
        use crate::shared_types::HotkeyMode;

        const AUTO_HOLD_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(350);

        let preferences = self.workflow.preferences.get();
        if !preferences.selection_voice_enabled {
            return Ok(SelectionVoiceHotkeyAction::Noop);
        }
        let phase = self
            .state
            .read()
            .expect("selection voice state lock poisoned")
            .phase;
        let active = phase == SelectionVoicePhase::Recording;
        let idle = matches!(
            phase,
            SelectionVoicePhase::Idle
                | SelectionVoicePhase::Completed
                | SelectionVoicePhase::Cancelled
                | SelectionVoicePhase::Failed
        );
        Ok(match edge {
            SelectionVoiceHotkeyEdge::Pressed { at } if idle => {
                *self
                    .auto_press_at
                    .write()
                    .expect("selection voice hotkey lock poisoned") =
                    (preferences.hotkey.mode == HotkeyMode::Auto).then_some(at);
                SelectionVoiceHotkeyAction::Start
            }
            SelectionVoiceHotkeyEdge::Pressed { .. } if active => match preferences.hotkey.mode {
                HotkeyMode::Toggle | HotkeyMode::Auto | HotkeyMode::DoubleClick => {
                    *self
                        .auto_press_at
                        .write()
                        .expect("selection voice hotkey lock poisoned") = None;
                    SelectionVoiceHotkeyAction::Finish
                }
                HotkeyMode::Hold => SelectionVoiceHotkeyAction::Noop,
            },
            SelectionVoiceHotkeyEdge::Released { .. }
                if active && preferences.hotkey.mode == HotkeyMode::Hold =>
            {
                SelectionVoiceHotkeyAction::Finish
            }
            SelectionVoiceHotkeyEdge::Released { at }
                if active && preferences.hotkey.mode == HotkeyMode::Auto =>
            {
                let pressed_at = self
                    .auto_press_at
                    .write()
                    .expect("selection voice hotkey lock poisoned")
                    .take();
                if pressed_at.is_some_and(|pressed| {
                    at.saturating_duration_since(pressed) >= AUTO_HOLD_THRESHOLD
                }) {
                    SelectionVoiceHotkeyAction::Finish
                } else {
                    SelectionVoiceHotkeyAction::Noop
                }
            }
            SelectionVoiceHotkeyEdge::Pressed { .. }
            | SelectionVoiceHotkeyEdge::Released { .. } => SelectionVoiceHotkeyAction::Noop,
        })
    }

    fn recording_fault(
        &self,
        session_id: SessionId,
        _error: BackendError,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        let voice_sessions = Arc::clone(&self.voice_sessions);
        let polisher = self.workflow.polisher.clone();
        let target = self.workflow.runtime.clone();
        Box::pin(async move {
            let (snapshot, control, native) = {
                let mut state = state.write().expect("selection voice state lock poisoned");
                state.ensure_session(session_id)?;
                if state.phase != SelectionVoicePhase::Recording {
                    return Err(invalid_state("selection voice is not recording"));
                }
                state.phase = SelectionVoicePhase::Failed;
                (
                    state.snapshot(),
                    state.recording_control.take(),
                    std::mem::take(&mut state.native_target),
                )
            };
            events.publish(
                Some(session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            voice_sessions.release(session_id);
            let host_result = cancel_recording_control(control, session_id);
            if let (true, Some(runtime)) = (native, target) {
                let _ = runtime.cancel(session_id).await;
            }
            if let Some(polisher) = polisher {
                polisher.cancel(session_id).await?;
            }
            host_result
        })
    }

    fn snapshot(&self) -> BoxFuture<'static, Result<SelectionVoiceSnapshot, BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            Ok(state
                .read()
                .expect("selection voice state lock poisoned")
                .snapshot())
        })
    }

    fn begin_at_focus(&self) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _work = service.begin_runtime_work()?;
            let runtime = service
                .workflow
                .runtime
                .as_ref()
                .ok_or_else(|| invalid_state("selection capture unavailable"))?;
            let id = SessionId::new();
            {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                if !matches!(
                    state.phase,
                    SelectionVoicePhase::Idle
                        | SelectionVoicePhase::Completed
                        | SelectionVoicePhase::Cancelled
                        | SelectionVoicePhase::Failed
                ) {
                    return Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "selection voice is active",
                    ));
                }
                // Claim the microphone gate before touching the live selection.
                // Two rapidly repeated presses must never revoke the first target.
                service
                    .voice_sessions
                    .acquire(id, crate::voice_session::VoiceSessionKind::SelectionVoice)?;
            }
            struct Admission<'a>(
                &'a crate::voice_session::VoiceSessionGate,
                Option<SessionId>,
            );
            impl Drop for Admission<'_> {
                fn drop(&mut self) {
                    if let Some(id) = self.1 {
                        self.0.release(id);
                    }
                }
            }
            let mut claim = Admission(&service.voice_sessions, Some(id));
            let capture = runtime.capture_for_voice(id).await?;
            let text = capture.text.clone();
            if let Err(error) =
                service.begin_session(Some(id), capture, SelectionVoicePhase::Recording)
            {
                let _ = runtime.cancel(id).await;
                return Err(error);
            }
            claim.1 = None;
            if let Err(error) = service.protect_original(id, text).await {
                let _ = service.cancel(Some(id)).await;
                return Err(error);
            }
            Ok(id)
        })
    }

    fn attach_native_target(&self, session_id: SessionId) -> Result<(), BackendError> {
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        state.ensure_session(session_id)?;
        if state.phase != SelectionVoicePhase::Preview
            || state.native_target
            || state
                .preview
                .as_ref()
                .and_then(|preview| preview.owner_session_id)
                .is_none()
        {
            return Err(cancelled("selection preview cannot accept a native target"));
        }
        state.native_target = true;
        Ok(())
    }

    fn apply_at_focus(
        &self,
        ticket_id: SessionId,
    ) -> BoxFuture<'static, Result<SelectionVoiceApplyOutcome, BackendError>> {
        let service = self.clone();
        self.runtime_work.cleanup(Box::pin(async move {
            let runtime = service
                .workflow
                .runtime
                .as_ref()
                .ok_or_else(|| invalid_state("selection delivery unavailable"))?;
            let (ticket, refocus, _apply) = {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                let ticket = state
                    .applying_ticket
                    .as_ref()
                    .filter(|ticket| ticket.ticket_id == ticket_id && state.native_target)
                    .cloned()
                    .ok_or_else(|| cancelled("stale selection voice delivery"))?;
                let refocus = ticket.owner_session_id.is_some() || state.confirmed_intent;
                // Only the dispatcher owning this native target can claim the hold.
                // Once claimed, it outlives a concurrent UI cancellation.
                let hold = service
                    .applying_work
                    .lock()
                    .expect("selection voice apply work lock poisoned")
                    .remove(&ticket_id)
                    .ok_or_else(|| cancelled("selection voice delivery already claimed"))?;
                (ticket, refocus, hold)
            };
            let id = ticket.session_id;
            let result = async {
                if refocus {
                    runtime.prepare_preview(id).await?;
                }
                runtime
                    .apply(id, ticket.source_text, ticket.replacement_text)
                    .await
            }
            .await;
            use crate::ports::InsertOutcome;
            let outcome = match &result {
                Ok(InsertOutcome::Inserted) => SelectionVoiceApplyOutcome::Inserted,
                Ok(InsertOutcome::PasteSent) => SelectionVoiceApplyOutcome::PasteSent,
                Ok(InsertOutcome::CopiedFallback) => SelectionVoiceApplyOutcome::CopiedFallback,
                Err(_) => SelectionVoiceApplyOutcome::Failed,
            };
            service.finish_preview_apply(ticket_id, outcome).await?;
            if let Err(error) = result {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    let _ = service.cancel(Some(id)).await;
                }
                return Err(error);
            }
            let _ = runtime.cancel(id).await;
            Ok(outcome)
        }))
    }

    fn begin(
        &self,
        capture: SelectionCapture,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let text = capture.text.clone();
            let id = service.begin_session(None, capture, SelectionVoicePhase::Recording)?;
            if let Err(error) = service.protect_original(id, text).await {
                let _ = service.cancel(Some(id)).await;
                return Err(error);
            }
            Ok(id)
        })
    }

    fn mark_processing(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        Box::pin(async move {
            let mut state = state.write().expect("selection voice state lock poisoned");
            state.ensure_session(session_id)?;
            if state.phase != SelectionVoicePhase::Recording {
                return Err(invalid_state("selection voice is not recording"));
            }
            state.phase = SelectionVoicePhase::Processing;
            let snapshot = state.snapshot();
            drop(state);
            events.publish(
                Some(session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            Ok(())
        })
    }

    fn process_transcript(
        &self,
        session_id: SessionId,
        transcript: String,
    ) -> BoxFuture<'static, Result<SelectionVoiceDisposition, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                state.ensure_session(session_id)?;
                if state.phase != SelectionVoicePhase::Processing {
                    return Err(invalid_state("selection voice is not processing"));
                }
            }
            let transcript = transcript.trim();
            if transcript.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice instruction must not be empty",
                ));
            }
            let raw = service.workflow.corrected_instruction(transcript)?;
            let preferences = service.workflow.preferences.get();
            let polished = service
                .workflow
                .polish_instruction(session_id, &preferences, raw.clone())
                .await?;
            let auto_classification = service
                .workflow
                .auto_classification(session_id, &preferences, &polished)
                .await;
            service
                .resolve_instruction(SelectionVoiceInstructionRequest {
                    session_id,
                    raw,
                    polished,
                    intent_mode: preferences.selection_voice_intent_mode,
                    manual_intent: preferences.selection_voice_manual_intent,
                    question_keywords: preferences.selection_voice_edit_keywords,
                    auto_classification,
                })
                .await
        })
    }

    fn resolve_instruction(
        &self,
        request: SelectionVoiceInstructionRequest,
    ) -> BoxFuture<'static, Result<SelectionVoiceDisposition, BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        Box::pin(async move {
            if request.polished.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice instruction must not be empty",
                ));
            }
            let mut state = state.write().expect("selection voice state lock poisoned");
            state.ensure_session(request.session_id)?;
            if state.phase != SelectionVoicePhase::Processing {
                return Err(invalid_state("selection voice is not processing"));
            }
            state.instruction_raw = Some(request.raw);
            state.instruction_polished = Some(request.polished.clone());
            if request.intent_mode == crate::types::SelectionVoiceIntentMode::Prompt {
                let prompt = SelectionVoiceIntentPrompt {
                    session_id: request.session_id,
                    instruction: request.polished,
                    source_text: state
                        .selection
                        .as_ref()
                        .map(|capture| capture.text.clone())
                        .unwrap_or_default(),
                };
                state.intent_prompt = Some(prompt.clone());
                state.phase = SelectionVoicePhase::AwaitingIntent;
                let snapshot = state.snapshot();
                drop(state);
                events.publish(
                    Some(request.session_id),
                    BackendEventKind::SelectionVoiceStateChanged(snapshot),
                );
                return Ok(SelectionVoiceDisposition::AwaitingIntent { prompt });
            }
            let classification = {
                let selection_empty = state
                    .selection
                    .as_ref()
                    .map(|capture| capture.text.trim().is_empty())
                    .unwrap_or(true);
                classify_selection_voice_intent_with_provider_result(
                    request.intent_mode,
                    request.manual_intent,
                    &request.question_keywords,
                    &request.polished,
                    selection_empty,
                    request.auto_classification.as_deref(),
                )
            };
            let intent = {
                let selection_empty = state
                    .selection
                    .as_ref()
                    .map(|capture| capture.text.trim().is_empty())
                    .unwrap_or(true);
                if classification.intent == SelectionVoiceIntent::Edit && selection_empty {
                    SelectionVoiceIntent::Compose
                } else {
                    classification.intent
                }
            };
            state.resolved_intent = Some(intent);
            let disposition = state.disposition(intent)?;
            let snapshot = state.snapshot();
            drop(state);
            events.publish(
                Some(request.session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            Ok(disposition)
        })
    }

    fn confirm_intent(
        &self,
        session_id: SessionId,
        intent: String,
    ) -> BoxFuture<'static, Result<SelectionVoiceDisposition, BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        Box::pin(async move {
            let intent = match intent.trim().to_ascii_lowercase().as_str() {
                "question" => SelectionVoiceIntent::Question,
                "edit" => SelectionVoiceIntent::Edit,
                "compose" => SelectionVoiceIntent::Compose,
                other => {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        format!("invalid selection voice intent: {other}"),
                    ))
                }
            };
            let mut state = state.write().expect("selection voice state lock poisoned");
            state.ensure_session(session_id)?;
            if state.phase != SelectionVoicePhase::AwaitingIntent || state.intent_prompt.is_none() {
                return Err(invalid_state(
                    "selection voice intent prompt is unavailable",
                ));
            }
            state.intent_prompt = None;
            state.confirmed_intent = true;
            state.phase = SelectionVoicePhase::Processing;
            let selection_empty = state
                .selection
                .as_ref()
                .map(|capture| capture.text.trim().is_empty())
                .unwrap_or(true);
            let intent = if intent == SelectionVoiceIntent::Edit && selection_empty {
                SelectionVoiceIntent::Compose
            } else {
                intent
            };
            state.resolved_intent = Some(intent);
            let disposition = state.disposition(intent)?;
            let snapshot = state.snapshot();
            drop(state);
            events.publish(
                Some(session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            Ok(disposition)
        })
    }

    fn route_disposition(
        &self,
        disposition: SelectionVoiceDisposition,
    ) -> BoxFuture<'static, Result<SelectionVoiceRoute, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            let session_id = match &disposition {
                SelectionVoiceDisposition::AwaitingIntent { prompt } => prompt.session_id,
                SelectionVoiceDisposition::Question { session_id, .. }
                | SelectionVoiceDisposition::Edit { session_id, .. }
                | SelectionVoiceDisposition::Compose { session_id, .. } => *session_id,
            };
            let routed = async {
                match disposition {
                    SelectionVoiceDisposition::AwaitingIntent { prompt } => {
                        Ok(SelectionVoiceRoute::AwaitingIntent { prompt })
                    }
                    SelectionVoiceDisposition::Question {
                        instruction,
                        selection,
                        ..
                    } => {
                        let qa = service.qa()?;
                        qa.show().await?;
                        qa.set_edit_instruction_mode(false).await?;
                        qa.submit_captured_text(crate::QaInput {
                            text: instruction,
                            selection_text: (!selection.text.is_empty()).then_some(selection.text),
                            selection_source_app: selection.source_app,
                        })
                        .await?;
                        service.complete(session_id).await?;
                        Ok(SelectionVoiceRoute::QuestionCompleted { session_id })
                    }
                    SelectionVoiceDisposition::Edit { .. } => {
                        match service.prepare_edit(session_id, None).await? {
                            SelectionVoiceEditAction::OpenConversation {
                                session_id,
                                selection,
                                instruction,
                            } => {
                                let qa = service.qa()?;
                                qa.set_edit_instruction_mode(true).await?;
                                qa.show().await?;
                                qa.submit_selection_edit(session_id, selection, instruction)
                                    .await?;
                                Ok(SelectionVoiceRoute::EditConversationOpened { session_id })
                            }
                            SelectionVoiceEditAction::ReadyToApply { preview } => {
                                Ok(SelectionVoiceRoute::ReadyToApply { preview })
                            }
                        }
                    }
                    SelectionVoiceDisposition::Compose { .. } => {
                        match service.prepare_compose(session_id, None).await? {
                            SelectionVoiceEditAction::ReadyToApply { preview } => {
                                Ok(SelectionVoiceRoute::ReadyToApply { preview })
                            }
                            SelectionVoiceEditAction::OpenConversation { .. } => {
                                Err(invalid_state(
                                    "compose must deliver ReadyToApply, not OpenConversation",
                                ))
                            }
                        }
                    }
                }
            }
            .await;
            if routed.is_err() {
                let _ = service.cancel(Some(session_id)).await;
            }
            routed
        })
    }

    fn prepare_edit(
        &self,
        session_id: SessionId,
        owner_session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<SelectionVoiceEditAction, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            let (selection, instruction) = {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                state.ensure_session(session_id)?;
                if state.phase != SelectionVoicePhase::Processing
                    || state.resolved_intent != Some(SelectionVoiceIntent::Edit)
                {
                    return Err(invalid_state("selection voice edit is not ready"));
                }
                (
                    state
                        .selection
                        .clone()
                        .ok_or_else(|| invalid_state("selection voice capture is unavailable"))?,
                    state.instruction_polished.clone().ok_or_else(|| {
                        invalid_state("selection voice instruction is unavailable")
                    })?,
                )
            };
            if service
                .workflow
                .preferences
                .get()
                .selection_polish_output_mode
                != SelectionPolishOutputMode::DirectReplace
            {
                return Ok(SelectionVoiceEditAction::OpenConversation {
                    session_id,
                    selection,
                    instruction,
                });
            }

            let (text, summary) = service
                .workflow
                .generate_preview(session_id, &selection.text, &instruction)
                .await?;
            service
                .set_preview(SelectionVoicePreviewUpdate {
                    session_id,
                    owner_session_id,
                    text,
                    summary,
                })
                .await?;
            let preview = service
                .preview(owner_session_id)
                .await?
                .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
            Ok(SelectionVoiceEditAction::ReadyToApply { preview })
        })
    }

    fn edit_preview(
        &self,
        request: SelectionVoiceEditRequest,
    ) -> BoxFuture<'static, Result<SelectionVoiceEditPreviewResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            let instruction = request.instruction.trim().to_string();
            if instruction.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice instruction must not be empty",
                ));
            }
            let owner = Some(request.owner_session_id);
            if let Some((session_id, draft, request_id, mut cancel_rx)) =
                service.begin_existing_preview_edit(owner)?
            {
                let mut guard = ActivePreviewEditGuard {
                    state: Arc::clone(&service.state),
                    session_id,
                    owner_session_id: owner,
                    request_id,
                    completed: false,
                };
                let (text, summary) = tokio::select! {
                    biased;
                    _ = wait_cancelled(&mut cancel_rx) => {
                        return Err(cancelled("selection voice preview edit was cancelled"));
                    }
                    generated = service
                        .workflow
                        .generate_preview(request_id, &draft, &instruction) =>
                    {
                        generated?
                    }
                };
                let preview = service
                    .commit_existing_preview_edit(session_id, owner, request_id, text, summary)?;
                guard.disarm();
                return Ok(SelectionVoiceEditPreviewResult {
                    preview,
                    replaced_existing: true,
                });
            }

            if request.capture.text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selected text must not be empty",
                ));
            }
            let reusable_session = {
                let state = service
                    .state
                    .read()
                    .expect("selection voice state lock poisoned");
                if state.phase == SelectionVoicePhase::Processing
                    && state.resolved_intent == Some(SelectionVoiceIntent::Edit)
                {
                    let selection = state
                        .selection
                        .as_ref()
                        .ok_or_else(|| invalid_state("selection voice capture is unavailable"))?;
                    if selection.text != request.capture.text {
                        return Err(cancelled(
                            "selection voice capture changed before edit preview",
                        ));
                    }
                    state.session_id
                } else {
                    None
                }
            };
            let created_session = reusable_session.is_none();
            let session_id = match reusable_session {
                Some(session_id) => session_id,
                None => service.begin_session(
                    None,
                    request.capture.clone(),
                    SelectionVoicePhase::Processing,
                )?,
            };
            if created_session {
                if let Err(error) = service
                    .protect_original(session_id, request.capture.text.clone())
                    .await
                {
                    let _ = service.cancel(Some(session_id)).await;
                    return Err(error);
                }
            }
            let generated = service
                .workflow
                .generate_preview(session_id, &request.capture.text, &instruction)
                .await;
            let (text, summary) = match generated {
                Ok(generated) => generated,
                Err(error) => {
                    if created_session {
                        let _ = service.cancel(Some(session_id)).await;
                    }
                    return Err(error);
                }
            };
            service
                .set_preview(SelectionVoicePreviewUpdate {
                    session_id,
                    owner_session_id: owner,
                    text,
                    summary,
                })
                .await?;
            let preview = service
                .preview(owner)
                .await?
                .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
            Ok(SelectionVoiceEditPreviewResult {
                preview,
                replaced_existing: false,
            })
        })
    }

    fn cancel_preview_edit(
        &self,
        owner_session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let cancelled_request = {
            let mut state = self
                .state
                .write()
                .expect("selection voice state lock poisoned");
            if state.phase == SelectionVoicePhase::Preview {
                state
                    .preview
                    .as_mut()
                    .filter(|preview| preview.owner_session_id == owner_session_id)
                    .and_then(StoredPreview::cancel_active_edit)
            } else {
                None
            }
        };
        let Some(request_id) = cancelled_request else {
            return Box::pin(async { Ok(()) });
        };
        let Some(polisher) = self.workflow.polisher.clone() else {
            return Box::pin(async { Ok(()) });
        };
        self.runtime_work
            .cleanup(Box::pin(async move { polisher.cancel(request_id).await }))
    }

    fn voice_edit_plan(
        &self,
        request: VoiceEditPlanRequest,
    ) -> BoxFuture<'static, Result<VoiceEditPlanResult, BackendError>> {
        let service = self.clone();
        Box::pin(async move {
            let _runtime = service.begin_runtime_work()?;
            let raw = request.instruction_raw.trim();
            let supplied_polished = request.instruction_polished.trim();
            if request.draft.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "voice edit draft must not be empty",
                ));
            }
            if raw.is_empty() && supplied_polished.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "voice edit instruction must not be empty",
                ));
            }
            let corrected = if raw.is_empty() {
                supplied_polished.to_string()
            } else {
                service.workflow.corrected_instruction(raw)?
            };
            let preferences = service.workflow.preferences.get();
            let polished = if supplied_polished.is_empty() {
                service
                    .workflow
                    .polish_instruction(request.session_id, &preferences, corrected)
                    .await?
            } else {
                supplied_polished.to_string()
            };
            let plan = service
                .workflow
                .generate_edit_plan_with_context(
                    request.session_id,
                    &request.field_context,
                    &request.draft,
                    &polished,
                )
                .await?;
            let preview = apply_selection_edit_plan(&request.draft, &plan).map_err(|error| {
                BackendError::new(BackendErrorCode::Provider, error.to_string())
            })?;
            if preview.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "voice edit plan produced an empty preview",
                ));
            }
            Ok(VoiceEditPlanResult {
                instruction_polished: polished,
                plan,
                preview,
            })
        })
    }

    fn set_preview(
        &self,
        update: SelectionVoicePreviewUpdate,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let persistence = Arc::clone(&self.persistence);
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        let voice_sessions = Arc::clone(&self.voice_sessions);
        Box::pin(async move {
            if update.text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice preview must not be empty",
                ));
            }
            let mut state = state.write().expect("selection voice state lock poisoned");
            state.ensure_session(update.session_id)?;
            if state.phase != SelectionVoicePhase::Processing {
                return Err(invalid_state("selection voice is not processing"));
            }
            if let Some(capture) = state
                .selection
                .as_ref()
                .filter(|capture| !capture.text.is_empty())
            {
                crate::selection_service::require_original_record(
                    &persistence.history,
                    update.session_id,
                    &capture.text,
                )?;
                crate::selection_service::update_original_record(
                    &persistence.history,
                    update.session_id,
                    Some(&update.text),
                    "selectionPreview",
                )?;
            }
            state.preview = Some(StoredPreview {
                owner_session_id: update.owner_session_id,
                revisions: PreviewRevisions::new(update.text),
                summary: update.summary,
                active_edit: None,
            });
            state.phase = SelectionVoicePhase::Preview;
            voice_sessions.release(update.session_id);
            let snapshot = state.snapshot();
            drop(state);
            persistence.publish_history_changed();
            events.publish(
                Some(update.session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            Ok(())
        })
    }

    fn replace_preview(
        &self,
        owner_session_id: Option<SessionId>,
        text: String,
        summary: Option<String>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        Box::pin(async move {
            if text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice preview must not be empty",
                ));
            }
            let mut state = state.write().expect("selection voice state lock poisoned");
            if state.phase != SelectionVoicePhase::Preview {
                return Err(invalid_state("selection voice preview is unavailable"));
            }
            let preview = matching_preview_mut(&mut state, owner_session_id)?;
            if preview.active_edit.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "a selection voice preview edit is already in progress",
                ));
            }
            preview.revisions.push(text);
            preview.summary = summary;
            let session_id = state.session_id;
            let snapshot = state.snapshot();
            drop(state);
            events.publish(
                session_id,
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            Ok(())
        })
    }

    fn preview(
        &self,
        owner_session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<Option<SelectionVoicePreview>, BackendError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let state = state.read().expect("selection voice state lock poisoned");
            Ok(state
                .preview()
                .filter(|preview| preview.owner_session_id == owner_session_id))
        })
    }

    fn revert_preview(
        &self,
        owner_session_id: Option<SessionId>,
    ) -> Result<SelectionVoicePreview, BackendError> {
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if state.phase != SelectionVoicePhase::Preview {
            return Err(invalid_state("selection voice preview is unavailable"));
        }
        let preview = matching_preview_mut(&mut state, owner_session_id)?;
        if preview.active_edit.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection voice preview edit is already in progress",
            ));
        }
        preview
            .revisions
            .undo()
            .ok_or_else(|| invalid_state("selection voice preview cannot be reverted"))?;
        preview.summary = None;
        let snapshot = state.snapshot();
        let preview = snapshot
            .preview
            .clone()
            .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
        drop(state);
        self.events.publish(
            snapshot.session_id,
            BackendEventKind::SelectionVoiceStateChanged(snapshot),
        );
        Ok(preview)
    }

    fn begin_preview_apply(
        &self,
        owner_session_id: Option<SessionId>,
        text: String,
    ) -> Result<SelectionVoiceApplyTicket, BackendError> {
        let _runtime = self.begin_runtime_work()?;
        let replacement_text = self.persistence.corrected_text(text.trim().to_string());
        if replacement_text.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selection voice output must not be empty",
            ));
        }
        let mut state = self
            .state
            .write()
            .expect("selection voice state lock poisoned");
        if state.phase != SelectionVoicePhase::Preview || state.applying_ticket.is_some() {
            return Err(invalid_state("selection voice preview is not applyable"));
        }
        let summary = {
            let preview = matching_preview_mut(&mut state, owner_session_id)?;
            if preview.active_edit.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "a selection voice preview edit is already in progress",
                ));
            }
            preview.revisions.replace_current(replacement_text.clone());
            preview.summary.clone()
        };
        let session_id = state
            .session_id
            .ok_or_else(|| invalid_state("selection voice session is unavailable"))?;
        let selection = state
            .selection
            .as_ref()
            .ok_or_else(|| invalid_state("selection voice capture is unavailable"))?;
        if !selection.text.is_empty() {
            crate::selection_service::require_original_record(
                &self.persistence.history,
                session_id,
                &selection.text,
            )?;
            crate::selection_service::update_original_record(
                &self.persistence.history,
                session_id,
                Some(&replacement_text),
                "selectionPreview",
            )?;
        }
        let ticket = SelectionVoiceApplyTicket {
            ticket_id: SessionId::new(),
            session_id,
            owner_session_id,
            source_text: selection.text.clone(),
            original_clipboard_revision: state.original_clipboard_revision,
            replacement_text,
            summary,
            source_app: selection.source_app.clone(),
        };
        self.applying_work
            .lock()
            .expect("selection voice apply work lock poisoned")
            .insert(ticket.ticket_id, _runtime);
        state.applying_ticket = Some(ticket.clone());
        state.apply_outcome = None;
        state.phase = SelectionVoicePhase::Applying;
        let snapshot = state.snapshot();
        drop(state);
        self.persistence.publish_history_changed();
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionVoiceStateChanged(snapshot),
        );
        Ok(ticket)
    }

    fn finish_preview_apply(
        &self,
        ticket_id: SessionId,
        outcome: SelectionVoiceApplyOutcome,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        let persistence = Arc::clone(&self.persistence);
        let voice_sessions = Arc::clone(&self.voice_sessions);
        let runtime_work = Arc::clone(&self.runtime_work);
        let applying_work = Arc::clone(&self.applying_work);
        Box::pin(async move {
            let _apply = applying_work
                .lock()
                .expect("selection voice apply work lock poisoned")
                .remove(&ticket_id);
            let mut state = state.write().expect("selection voice state lock poisoned");
            let _runtime = runtime_work.existing_work();
            let ticket = state
                .applying_ticket
                .as_ref()
                .filter(|ticket| ticket.ticket_id == ticket_id)
                .cloned()
                .ok_or_else(|| cancelled("selection voice apply ticket is stale"))?;
            if state.session_id != Some(ticket.session_id) {
                return Err(cancelled("selection voice apply session is stale"));
            }
            state.applying_ticket = None;
            state.apply_outcome = Some(outcome);
            if outcome.may_have_applied() {
                state.preview = None;
                state.phase = SelectionVoicePhase::Completed;
            } else {
                state.phase = SelectionVoicePhase::Preview;
            }
            let session_id = state.session_id;
            let duration_ms = state.started_at.map(|started_at| {
                started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
            });
            let snapshot = state.snapshot();
            drop(state);
            events.publish(
                session_id,
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            if outcome.may_have_applied() {
                persistence.persist_completed(ticket, outcome, duration_ms);
                if let Some(session_id) = session_id {
                    voice_sessions.release(session_id);
                }
            }
            Ok(())
        })
    }

    fn complete(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        let voice_sessions = Arc::clone(&self.voice_sessions);
        let runtime = self.workflow.runtime.clone();
        Box::pin(async move {
            let (snapshot, native) = {
                let mut state = state.write().expect("selection voice state lock poisoned");
                state.ensure_session(session_id)?;
                if matches!(
                    state.phase,
                    SelectionVoicePhase::Idle
                        | SelectionVoicePhase::Completed
                        | SelectionVoicePhase::Cancelled
                        | SelectionVoicePhase::Failed
                        | SelectionVoicePhase::Applying
                ) {
                    return Err(invalid_state("selection voice session cannot be completed"));
                }
                state.phase = SelectionVoicePhase::Completed;
                state.intent_prompt = None;
                if let Some(preview) = state.preview.as_mut() {
                    preview.cancel_active_edit();
                }
                state.preview = None;
                state.applying_ticket = None;
                (state.snapshot(), std::mem::take(&mut state.native_target))
            };
            events.publish(
                Some(session_id),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            voice_sessions.release(session_id);
            if let (true, Some(runtime)) = (native, runtime) {
                let _ = runtime.cancel(session_id).await;
            }
            Ok(())
        })
    }

    fn cancel(
        &self,
        session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let persistence = Arc::clone(&self.persistence);
        let state = Arc::clone(&self.state);
        let events = self.events.clone();
        let polisher = self.workflow.polisher.clone();
        let voice_sessions = Arc::clone(&self.voice_sessions);
        let target = self.workflow.runtime.clone();
        let applying_work = Arc::clone(&self.applying_work);
        self.runtime_work.cleanup(Box::pin(async move {
            let (active_session, cancelled_edit_request, snapshot, control, native) = {
                let mut state = state.write().expect("selection voice state lock poisoned");
                let Some(active_session) = state.session_id else {
                    return Ok(());
                };
                if session_id.is_some() && session_id != Some(active_session) {
                    return Err(cancelled("selection voice session is stale"));
                }
                if matches!(
                    state.phase,
                    SelectionVoicePhase::Cancelled
                        | SelectionVoicePhase::Completed
                        | SelectionVoicePhase::Failed
                ) {
                    return Ok(());
                }
                if let Some(ticket) = state.applying_ticket.take() {
                    // Native dispatch has either claimed the hold or cannot start
                    // after cancellation. External tickets await their host callback.
                    if state.native_target {
                        applying_work
                            .lock()
                            .expect("selection voice apply work lock poisoned")
                            .remove(&ticket.ticket_id);
                    }
                }
                let cancelled_edit_request = state
                    .preview
                    .as_mut()
                    .and_then(StoredPreview::cancel_active_edit);
                state.phase = SelectionVoicePhase::Cancelled;
                state.intent_prompt = None;
                state.preview = None;
                (
                    active_session,
                    cancelled_edit_request,
                    state.snapshot(),
                    state.recording_control.take(),
                    std::mem::take(&mut state.native_target),
                )
            };
            let _ = crate::selection_service::update_original_record(
                &persistence.history,
                active_session,
                None,
                "selectionCancelled",
            );
            events.publish(
                Some(active_session),
                BackendEventKind::SelectionVoiceStateChanged(snapshot),
            );
            voice_sessions.release(active_session);
            let host_result = cancel_recording_control(control, active_session);
            if let (true, Some(runtime)) = (native, target) {
                let _ = runtime.cancel(active_session).await;
            }
            if let Some(polisher) = polisher {
                if let Some(request_id) = cancelled_edit_request {
                    if let Err(error) = polisher.cancel(request_id).await {
                        log::warn!(
                            "failed to cancel selection voice preview edit request: {error}"
                        );
                    }
                }
                if let Err(error) = polisher.cancel(active_session).await {
                    log::warn!("failed to cancel selection voice model request: {error}");
                }
            }
            host_result
        }))
    }
}

fn cancel_recording_control(
    control: Option<Arc<dyn crate::ports::RecordingControlSink>>,
    session_id: SessionId,
) -> Result<(), BackendError> {
    control.map_or(Ok(()), |control| {
        control.request(session_id, crate::events::RecordingControlAction::Cancel)
    })
}

fn matching_preview_mut(
    state: &mut SelectionVoiceState,
    owner_session_id: Option<SessionId>,
) -> Result<&mut StoredPreview, BackendError> {
    let preview = state
        .preview
        .as_mut()
        .ok_or_else(|| invalid_state("selection voice preview is unavailable"))?;
    if preview.owner_session_id != owner_session_id {
        return Err(cancelled("selection voice preview owner is stale"));
    }
    Ok(preview)
}

fn invalid_state(message: &'static str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidState, message)
}

fn cancelled(message: &'static str) -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::InsertOutcome;
    use crate::testing::{FixtureSelectionRuntime, FixtureTextPolisher};

    fn test_service(data_dir: &std::path::Path) -> SelectionVoiceService {
        openless_adapters_storage::filesystem::install();
        let config = Arc::new(crate::BackendConfig {
            data_dir: data_dir.to_path_buf(),
            ..crate::BackendConfig::default()
        });
        let repos = crate::BackendRepositories::open(data_dir, &config.platform_profile).unwrap();
        let events = BackendEventPublisher::new(Arc::new(crate::events::EventBus::new(32)));
        SelectionVoiceService::new(
            config,
            events,
            repos.preferences,
            repos.history,
            Arc::new(AtomicU64::new(0)),
            Arc::new(crate::config::SystemClock),
            repos.vocabulary,
            Arc::new(AtomicU64::new(0)),
            repos.correction_rules,
            repos.activity,
            Arc::new(crate::credentials::UnsupportedCredentialStore),
            repos.style_packs,
            Some(Arc::new(FixtureTextPolisher::successful("unused"))),
            Arc::new(crate::voice_session::VoiceSessionGate::default()),
            Some(Arc::new(FixtureSelectionRuntime::successful(
                SelectionCapture {
                    text: "source".into(),
                    source_app: Some("Editor".into()),
                },
                InsertOutcome::Inserted,
            ))),
        )
    }

    #[tokio::test]
    async fn late_commit_and_stale_guard_drop_cannot_pollute_preview_or_clear_newer_edit() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-selection-voice-unit-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let service = test_service(&data_dir);
        let owner = Some(SessionId::new());
        let session_id = service
            .begin(SelectionCapture {
                text: "source".into(),
                source_app: Some("Editor".into()),
            })
            .await
            .unwrap();
        service.mark_processing(session_id).await.unwrap();
        service
            .set_preview(SelectionVoicePreviewUpdate {
                session_id,
                owner_session_id: owner,
                text: "V1".into(),
                summary: None,
            })
            .await
            .unwrap();

        let (sid1, draft1, req1, _rx1) = service
            .begin_existing_preview_edit(owner)
            .unwrap()
            .expect("must claim existing preview");
        assert_eq!(sid1, session_id);
        assert_eq!(draft1, "V1");
        let stale_guard = ActivePreviewEditGuard {
            state: Arc::clone(&service.state),
            session_id,
            owner_session_id: owner,
            request_id: req1,
            completed: false,
        };

        // Cancelling the edit invalidates req1 without dropping the preview.
        service.cancel_preview_edit(owner).await.unwrap();
        assert_eq!(
            service
                .commit_existing_preview_edit(session_id, owner, req1, "LATE".into(), None)
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        let preview = service.preview(owner).await.unwrap().unwrap();
        assert_eq!(preview.text, "V1");
        assert!(!preview.can_revert);

        // Start req2, then drop stale_guard for req1: req2 must stay active and committable.
        let (_, _, req2, _rx2) = service
            .begin_existing_preview_edit(owner)
            .unwrap()
            .expect("retry after cancel must claim immediately");
        assert_ne!(req1, req2);
        drop(stale_guard);
        assert_eq!(
            service
                .commit_existing_preview_edit(session_id, owner, req1, "LATE2".into(), None)
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        let committed = service
            .commit_existing_preview_edit(session_id, owner, req2, "V2".into(), None)
            .unwrap();
        assert_eq!(committed.text, "V2");
        assert!(committed.can_revert);

        let _ = std::fs::remove_dir_all(data_dir);
    }
}
