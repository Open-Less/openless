use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use futures_util::future::BoxFuture;
use openless_domain::selection::PreviewRevisions;

use crate::config::Clock;
use crate::correction::apply_correction_rules;
use crate::credentials::CredentialStore;
use crate::dictation_context::{
    DictationContext, DictationProviderInvocations, DictationStartOptions, ProviderInvocation,
};
use crate::domains::{
    SelectionApi, SelectionCapture, SelectionCaptureAuthorization, SelectionPhase,
    SelectionPolishRequest, SelectionRevision, SelectionRuntimeAdapter, SelectionSnapshot,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::ports::{HostAction, HostActions, TextPolisher, TextStreamChunk, TextStreamSink};
use crate::shared_types::{PipelineMode, SelectionPolishOutputMode};
use crate::style_packs::{style_pack_prompt, StylePack, StylePromptKind};
use crate::types::{
    DictationSession, HistoryChange, HistoryInsertStatus, HistorySource, SessionId,
    VocabularyChange,
};
use crate::{
    ActivityStore, CorrectionRuleStore, DictionaryStore, HistoryStore, PreferencesStore,
    StylePackStore,
};

#[derive(Clone)]
struct ActiveRevision {
    id: SessionId,
    cancel_tx: tokio::sync::watch::Sender<bool>,
}

impl ActiveRevision {
    fn new() -> (Self, tokio::sync::watch::Receiver<bool>) {
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        (
            Self {
                id: SessionId::new(),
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

struct ActiveRevisionGuard {
    inner: Arc<SelectionServiceInner>,
    session_id: SessionId,
    revision_id: SessionId,
    completed: bool,
}

impl ActiveRevisionGuard {
    fn disarm(&mut self) {
        self.completed = true;
    }
}

impl Drop for ActiveRevisionGuard {
    fn drop(&mut self) {
        if !self.completed {
            self.inner
                .clear_active_revision(self.session_id, self.revision_id);
        }
    }
}

#[derive(Clone, Default)]
struct SelectionState {
    snapshot: SelectionSnapshot,
    capture_authorization: Option<SelectionCaptureAuthorization>,
    source_app: Option<String>,
    style_pack: Option<StylePack>,
    context: Option<Arc<DictationContext>>,
    started_at: Option<std::time::Instant>,
    polish_source: Option<String>,
    polish_ms: Option<u64>,
    llm_used: bool,
    reverting: bool,
    revisions: Option<PreviewRevisions>,
    active_revision: Option<ActiveRevision>,
}

impl SelectionState {
    fn revoke_capture_authorization(&self) {
        if let Some(authorization) = &self.capture_authorization {
            authorization.revoke();
        }
    }

    fn cancel_active_revision(&mut self) -> Option<ActiveRevision> {
        let active = self.active_revision.take();
        if let Some(revision) = &active {
            revision.cancel();
        }
        active
    }
}

struct SelectionServiceInner {
    config: Arc<crate::BackendConfig>,
    preferences: Arc<PreferencesStore>,
    style_packs: Arc<StylePackStore>,
    runtime: Arc<dyn SelectionRuntimeAdapter>,
    polisher: Arc<dyn TextPolisher>,
    host_actions: Arc<dyn HostActions>,
    events: BackendEventPublisher,
    history: Arc<HistoryStore>,
    history_revision: Arc<AtomicU64>,
    clock: Arc<dyn Clock>,
    vocabulary: Arc<DictionaryStore>,
    vocabulary_revision: Arc<AtomicU64>,
    correction_rules: Arc<CorrectionRuleStore>,
    activity: Arc<ActivityStore>,
    credential_store: Arc<dyn CredentialStore>,
    state: RwLock<SelectionState>,
    runtime_work: Arc<crate::voice_session::RuntimeActivityGate>,
}

pub(crate) struct SelectionService {
    inner: Arc<SelectionServiceInner>,
}

pub(crate) struct SelectionServiceDependencies {
    pub(crate) config: Arc<crate::BackendConfig>,
    pub(crate) preferences: Arc<PreferencesStore>,
    pub(crate) style_packs: Arc<StylePackStore>,
    pub(crate) runtime: Arc<dyn SelectionRuntimeAdapter>,
    pub(crate) polisher: Arc<dyn TextPolisher>,
    pub(crate) host_actions: Arc<dyn HostActions>,
    pub(crate) events: BackendEventPublisher,
    pub(crate) history: Arc<HistoryStore>,
    pub(crate) history_revision: Arc<AtomicU64>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) vocabulary: Arc<DictionaryStore>,
    pub(crate) vocabulary_revision: Arc<AtomicU64>,
    pub(crate) correction_rules: Arc<CorrectionRuleStore>,
    pub(crate) activity: Arc<ActivityStore>,
    pub(crate) credential_store: Arc<dyn CredentialStore>,
}

impl SelectionService {
    pub(crate) fn new(dependencies: SelectionServiceDependencies) -> Self {
        Self {
            inner: Arc::new(SelectionServiceInner {
                config: dependencies.config,
                preferences: dependencies.preferences,
                style_packs: dependencies.style_packs,
                runtime: dependencies.runtime,
                polisher: dependencies.polisher,
                host_actions: dependencies.host_actions,
                events: dependencies.events,
                history: dependencies.history,
                history_revision: dependencies.history_revision,
                clock: dependencies.clock,
                vocabulary: dependencies.vocabulary,
                vocabulary_revision: dependencies.vocabulary_revision,
                correction_rules: dependencies.correction_rules,
                activity: dependencies.activity,
                credential_store: dependencies.credential_store,
                state: RwLock::new(SelectionState::default()),
                runtime_work: Arc::new(crate::voice_session::RuntimeActivityGate::default()),
            }),
        }
    }
}

impl SelectionServiceInner {
    fn begin_runtime_work(
        &self,
    ) -> Result<crate::voice_session::RuntimeActivityHold, BackendError> {
        let state = self.state.write().expect("selection state lock poisoned");
        if matches!(
            state.snapshot.phase,
            SelectionPhase::Capturing | SelectionPhase::Preview | SelectionPhase::Applying
        ) || state.reverting
        {
            Ok(self.runtime_work.existing_work())
        } else {
            self.runtime_work.acquire()
        }
    }

    async fn cancel_runtime_best_effort(&self, session_id: SessionId) {
        let polisher = Arc::clone(&self.polisher);
        let runtime = Arc::clone(&self.runtime);
        let _ = self
            .runtime_work
            .cleanup(Box::pin(async move {
                let runtime_cancel = runtime.cancel(session_id);
                let _ = futures_util::future::join(runtime_cancel, polisher.cancel(session_id)).await;
                Ok(())
            }))
            .await;
    }

    fn hide_preview(&self) {
        if let Err(error) = self.host_actions.request(HostAction::HideSelectionPreview) {
            log::warn!("failed to hide selection preview: {error}");
        }
    }

    fn begin(&self, request: &SelectionPolishRequest)
        -> Result<(SessionId, SelectionCaptureAuthorization), BackendError>
    {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if matches!(
            state.snapshot.phase,
            SelectionPhase::Capturing | SelectionPhase::Preview | SelectionPhase::Applying
        ) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection session is already active",
            ));
        }
        state.revoke_capture_authorization();
        state.cancel_active_revision();
        let session_id = SessionId::new();
        let authorization = SelectionCaptureAuthorization::new(session_id);
        state.capture_authorization = Some(authorization.clone());
        state.snapshot = SelectionSnapshot {
            phase: SelectionPhase::Capturing,
            session_id: Some(session_id),
            source_text: None,
            preview_text: None,
            instruction: request.instruction.clone(),
            insert_outcome: None,
            revert_outcome: None,
        };
        state.source_app = None;
        state.style_pack = None;
        state.context = None;
        state.started_at = Some(std::time::Instant::now());
        state.polish_source = None;
        state.polish_ms = None;
        state.llm_used = false;
        state.reverting = false;
        state.revisions = None;
        let snapshot = state.snapshot.clone();
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok((session_id, authorization))
    }

    fn ensure_active(state: &SelectionState, session_id: SessionId) -> Result<(), BackendError> {
        if state.snapshot.session_id != Some(session_id)
            || matches!(
                state.snapshot.phase,
                SelectionPhase::Cancelled | SelectionPhase::Failed
            )
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is no longer active",
            ));
        }
        Ok(())
    }

    fn publish_history_changed(&self) {
        let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(None, BackendEventKind::HistoryChanged(HistoryChange { revision }));
    }

    fn persist_original(
        &self,
        id: SessionId,
        capture: &SelectionCapture,
        style_pack: &StylePack,
    ) -> Result<(), BackendError> {
        let prefs = self.preferences.get();
        let mut record = original_record(
            &self.config.platform_profile,
            id,
            capture,
            style_pack.base_mode,
            HistorySource::SelectionPolish,
            self.clock.now_utc().to_rfc3339(),
        );
        record.style_pack_id = Some(style_pack.id.clone());
        self.history.upsert_with_retention(
            record,
            prefs.history_retention_days,
            prefs.history_max_entries,
        )?;
        self.publish_history_changed();
        Ok(())
    }

    fn set_capture(
        &self,
        session_id: SessionId,
        capture: &SelectionCapture,
        style_pack: &StylePack,
    ) -> Result<(), BackendError> {
        if capture.text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selected text must not be empty",
            ));
        }
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        self.persist_original(session_id, capture, style_pack)?;
        state.snapshot.source_text = Some(capture.text.clone());
        state.source_app = capture.source_app.clone();
        state.style_pack = Some(style_pack.clone());
        Ok(())
    }

    async fn resolve_selection_providers(
        &self,
        preferences: &crate::shared_types::UserPreferences,
    ) -> Result<(ProviderInvocation, ProviderInvocation), BackendError> {
        let mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let text = crate::provider_resolution::resolve_selection_text_provider(
            &self.credential_store,
            preferences,
        )
        .await?;
        Ok(match mode {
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
                    ProviderInvocation::for_provider(preferences.active_llm_provider.clone())
                };
                (llm, text)
            }
            PipelineMode::Traditional | PipelineMode::Deepseek => (
                text,
                ProviderInvocation::for_provider(preferences.active_omni_provider.clone()),
            ),
        })
    }

    async fn polish_context(
        &self,
        request: &SelectionPolishRequest,
        source_app: Option<String>,
        style_pack: &StylePack,
    ) -> Result<(DictationContext, SelectionPolishOutputMode, bool), BackendError> {
        let preferences = self.preferences.get();
        let mut selection_prompt = style_pack_prompt(style_pack, StylePromptKind::Selection);
        log::info!(
            "[selection-polish] style pack={} slot={} chars={}",
            style_pack.id,
            if !style_pack.selection_prompt.trim().is_empty() { "selectionPrompt" }
            else if !style_pack.prompt.trim().is_empty() { "prompt (legacy fallback)" }
            else { "builtin selection default" },
            selection_prompt.chars().count(),
        );
        let instruction = request
            .instruction
            .as_deref()
            .map(str::trim)
            .filter(|instruction| !instruction.is_empty());
        let uses_llm = style_pack.base_mode != crate::types::PolishMode::Raw
            || selection_prompt
                != crate::style_packs::default_selection_polish_style_prompt_for_mode(
                    crate::types::PolishMode::Raw,
                )
            || instruction.is_some();
        if let Some(block) = instruction.and_then(crate::prompts::selection_instruction_block) {
            selection_prompt = format!("{selection_prompt}\n\n{block}");
        }
        let (llm, omni) = if uses_llm {
            self.resolve_selection_providers(&preferences).await?
        } else {
            (
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_omni_provider.clone()),
            )
        };
        let mut context = DictationContext::capture_with_policy(
            &preferences,
            style_pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                llm,
                omni,
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions {
                front_app: source_app,
                ..DictationStartOptions::default()
            },
            crate::dictation_context::DictationCapturePolicy::without_inserter(
                &self.config.platform_profile,
                &preferences,
            ),
        );
        context.asr.prompt = None;
        context.polish.mode = style_pack.base_mode;
        context.polish.style_system_prompt = selection_prompt;
        context.polish.selection_input = true;
        context.polish.translation_active = false;
        context.polish.cursor_context = None;
        context.polish.context_window_minutes = 0;
        context.polish.prior_turns.clear();
        Ok((context, preferences.selection_polish_output_mode, uses_llm))
    }

    async fn revision_context(
        &self,
        source_app: Option<String>,
        style_pack: &StylePack,
        instruction: &str,
    ) -> Result<DictationContext, BackendError> {
        let preferences = self.preferences.get();
        let instruction_block = crate::prompts::selection_instruction_block(instruction)
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection instruction must not be empty",
                )
            })?;
        let (llm, omni) = self.resolve_selection_providers(&preferences).await?;
        let mut context = DictationContext::capture_with_policy(
            &preferences,
            style_pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                llm,
                omni,
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions {
                front_app: source_app,
                ..DictationStartOptions::default()
            },
            crate::dictation_context::DictationCapturePolicy::without_inserter(
                &self.config.platform_profile,
                &preferences,
            ),
        );
        context.asr.prompt = None;
        context.polish.mode = style_pack.base_mode;
        context.polish.style_system_prompt = instruction_block;
        context.polish.selection_input = true;
        context.polish.translation_active = false;
        context.polish.cursor_context = None;
        context.polish.context_window_minutes = 0;
        context.polish.prior_turns.clear();
        Ok(context)
    }

    async fn run_selection_model(
        &self,
        request_id: SessionId,
        context: Arc<DictationContext>,
        input_text: &str,
    ) -> Result<(crate::ports::PolishOutput, u64), BackendError> {
        let polish_started = std::time::Instant::now();
        let script_pref = context.polish.chinese_script_preference;
        let mut output = if context.pipeline_mode == PipelineMode::Multimodal
            && !crate::provider_rules::omni_uses_text_provider_for_auxiliary(
                &context.omni.provider_type,
            ) {
            crate::cloud_providers::polish_with_omni_text(
                self.credential_store.as_ref(),
                context.as_ref(),
                input_text,
            )
            .await?
        } else {
            self.polisher
                .polish(
                    request_id,
                    Arc::clone(&context),
                    input_text.to_string(),
                    Arc::new(DiscardTextStreamSink),
                )
                .await?
        };
        let body = if output.text == input_text {
            &output.text[..]
        } else {
            crate::prompts::selection_response_body(&output.text)
        };
        output.text = crate::streaming_insert::apply_chinese_script_preference(body, script_pref);
        let polish_ms = polish_started
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        Ok((output, polish_ms))
    }

    fn set_polish_output(
        &self,
        session_id: SessionId,
        output: &crate::ports::PolishOutput,
        polish_ms: Option<u64>,
        llm_used: bool,
    ) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        state.polish_source = output.source_text.clone();
        state.polish_ms = polish_ms;
        state.llm_used = llm_used;
        Ok(())
    }

    fn source_app(&self, session_id: SessionId) -> Result<Option<String>, BackendError> {
        let state = self.state.read().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        Ok(state.source_app.clone())
    }

    fn set_context(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        state.context = Some(context);
        Ok(())
    }

    fn set_preview(&self, session_id: SessionId, preview_text: String) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        update_original_record(
            &self.history,
            session_id,
            Some(&preview_text),
            "selectionPreview",
        )?;
        state.revisions = Some(PreviewRevisions::new(preview_text.clone()));
        state.snapshot.preview_text = Some(preview_text);
        state.snapshot.phase = SelectionPhase::Preview;
        let snapshot = state.snapshot.clone();
        drop(state);
        self.publish_history_changed();
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok(())
    }

    fn begin_revision(
        &self,
        session_id: SessionId,
        current_text: &str,
        instruction: &str,
    ) -> Result<
        (
            ActiveRevision,
            tokio::sync::watch::Receiver<bool>,
            Option<String>,
            StylePack,
            String,
        ),
        BackendError,
    > {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is stale",
            ));
        }
        if state.snapshot.phase != SelectionPhase::Preview {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is not active",
            ));
        }
        if state.revisions.is_none() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is unavailable",
            ));
        }
        if current_text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "preview text must not be empty",
            ));
        }
        let trimmed_instruction = instruction.trim().to_string();
        if trimmed_instruction.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selection instruction must not be empty",
            ));
        }
        if state.active_revision.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection preview revision is already in progress",
            ));
        }
        let style_pack = match state.style_pack.clone() {
            Some(pack) => pack,
            None => {
                let preferences = self.preferences.get();
                self.style_packs
                    .get_or_default_active(&preferences.selection_polish_style_pack_id)?
            }
        };
        let (active, cancel_rx) = ActiveRevision::new();
        state.active_revision = Some(active.clone());
        Ok((
            active,
            cancel_rx,
            state.source_app.clone(),
            style_pack,
            trimmed_instruction,
        ))
    }

    fn clear_active_revision(&self, session_id: SessionId, revision_id: SessionId) {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id == Some(session_id)
            && state
                .active_revision
                .as_ref()
                .is_some_and(|active| active.id == revision_id)
        {
            state.active_revision = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_revision(
        &self,
        session_id: SessionId,
        revision_id: SessionId,
        current_text: String,
        instruction: String,
        output: &crate::ports::PolishOutput,
        polish_ms: u64,
        revision_context: Arc<DictationContext>,
    ) -> Result<SelectionRevision, BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id)
            || state.snapshot.phase != SelectionPhase::Preview
            || !state
                .active_revision
                .as_ref()
                .is_some_and(|active| active.id == revision_id)
        {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection revision was cancelled",
            ));
        }
        state.active_revision = None;
        let revisions = state.revisions.as_mut().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is unavailable",
            )
        })?;
        let revision = revisions.record_revision(Some(current_text), output.text.clone());
        state.snapshot.preview_text = Some(revision.text.clone());
        state.snapshot.instruction = Some(instruction);
        if output.source_text.is_some() {
            state.polish_source = output.source_text.clone();
        }
        state.polish_ms = Some(polish_ms);
        if !state.llm_used {
            state.llm_used = true;
            if let Some(existing) = state.context.as_mut() {
                let mut updated = (**existing).clone();
                updated.pipeline_mode = revision_context.pipeline_mode;
                updated.llm = revision_context.llm.clone();
                updated.omni = revision_context.omni.clone();
                *existing = Arc::new(updated);
            } else {
                state.context = Some(revision_context);
            }
        }
        let snapshot = state.snapshot.clone();
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok(revision)
    }

    fn current_preview(&self, session_id: SessionId) -> Result<SelectionRevision, BackendError> {
        let state = self.state.read().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is stale",
            ));
        }
        if state.snapshot.phase != SelectionPhase::Preview {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is not active",
            ));
        }
        let revisions = state.revisions.as_ref().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is unavailable",
            )
        })?;
        Ok(revisions.revision())
    }

    fn move_preview(
        &self,
        session_id: SessionId,
        redo: bool,
    ) -> Result<SelectionRevision, BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is stale",
            ));
        }
        if state.snapshot.phase != SelectionPhase::Preview {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is not active",
            ));
        }
        if state.active_revision.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection preview revision is already in progress",
            ));
        }
        let revisions = state.revisions.as_mut().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is unavailable",
            )
        })?;
        let moved = revisions.step(redo).ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                if redo {
                    "selection preview cannot redo"
                } else {
                    "selection preview cannot undo"
                },
            )
        })?;
        let revision = moved;
        state.snapshot.preview_text = Some(revision.text.clone());
        let snapshot = state.snapshot.clone();
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok(revision)
    }

    fn applying_text(
        &self,
        session_id: SessionId,
        replacement: Option<String>,
    ) -> Result<(String, String), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is stale",
            ));
        }
        if state.snapshot.phase != SelectionPhase::Preview {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection preview is not awaiting confirmation",
            ));
        }
        if state.active_revision.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "a selection preview revision is already in progress",
            ));
        }
        let source_text = state.snapshot.source_text.clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "selection source is unavailable",
            )
        })?;
        require_original_record(&self.history, session_id, &source_text)?;
        let replacement_text = replacement
            .or_else(|| state.snapshot.preview_text.clone())
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "preview text must not be empty",
                )
            })?;
        state.snapshot.preview_text = Some(replacement_text.clone());
        state.snapshot.insert_outcome = None;
        state.snapshot.phase = SelectionPhase::Applying;
        let snapshot = state.snapshot.clone();
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok((source_text, replacement_text))
    }

    fn corrected_replacement(
        &self,
        session_id: SessionId,
        replacement_text: String,
    ) -> Result<String, BackendError> {
        let rules = match self.correction_rules.list() {
            Ok(rules) => rules,
            Err(error) => {
                log::warn!(
                    "failed to load correction rules for completed selection: {error}; continuing without correction"
                );
                Vec::new()
            }
        };
        let final_text = if rules.is_empty() {
            replacement_text
        } else {
            apply_correction_rules(&replacement_text, &rules)
        };
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        if state.snapshot.phase != SelectionPhase::Applying {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection session is not applying",
            ));
        }
        update_original_record(
            &self.history,
            session_id,
            Some(&final_text),
            "selectionPreview",
        )?;
        state.snapshot.preview_text = Some(final_text.clone());
        drop(state);
        self.publish_history_changed();
        Ok(final_text)
    }

    fn complete(
        &self,
        session_id: SessionId,
        outcome: crate::ports::InsertOutcome,
    ) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        state.snapshot.insert_outcome = Some(outcome);
        state.revoke_capture_authorization();
        state.cancel_active_revision();
        state.revisions = None;
        state.snapshot.phase = SelectionPhase::Completed;
        let completed = state.clone();
        let duration_ms = state
            .started_at
            .map(|started_at| started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(completed.snapshot.clone()),
        );
        self.persist_completed(session_id, completed, outcome, duration_ms);
        Ok(())
    }

    fn persist_completed(
        &self,
        session_id: SessionId,
        completed: SelectionState,
        outcome: crate::ports::InsertOutcome,
        duration_ms: Option<u64>,
    ) {
        let Some(context) = completed.context else {
            return;
        };
        let source_text = completed.snapshot.source_text.unwrap_or_default();
        let final_text = completed.snapshot.preview_text.unwrap_or_default();
        let front_app = context.captured_front_app();
        let insert_status = match outcome {
            crate::ports::InsertOutcome::Inserted => HistoryInsertStatus::Inserted,
            crate::ports::InsertOutcome::PasteSent => HistoryInsertStatus::PasteSent,
            crate::ports::InsertOutcome::CopiedFallback => HistoryInsertStatus::CopiedFallback,
        };
        let preferences = self.preferences.get();
        let final_text_chars = final_text.chars().count() as u64;
        let dictionary_entry_count = match self.vocabulary.record_hits(&final_text) {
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
                log::warn!("failed to record vocabulary hits for completed selection: {error}");
                None
            }
        };
        let (text_provider_id, text_model) = if context.pipeline_mode == PipelineMode::Multimodal
            && !crate::provider_rules::omni_uses_text_provider_for_auxiliary(
                &context.omni.provider_type,
            ) {
            (context.omni.provider_id.clone(), context.omni.model.clone())
        } else {
            (context.llm.provider_id.clone(), context.llm.model.clone())
        };
        let session = DictationSession {
            id: session_id.to_string(),
            created_at: self.clock.now_utc().to_rfc3339(),
            source: HistorySource::SelectionPolish,
            raw_transcript: source_text,
            asr_transcript: None,
            final_text,
            mode: context.polish.mode,
            style_pack_id: Some(context.polish.style_pack_id.clone()),
            translation_active: false,
            polish_source: completed.polish_source,
            app_bundle_id: front_app.bundle_id,
            app_name: front_app.name,
            provider_failure: None,
            insert_status,
            error_code: None,
            duration_ms,
            dictionary_entry_count,
            has_audio_recording: None,
            asr_provider: None,
            asr_model: None,
            llm_provider: completed.llm_used.then_some(text_provider_id),
            llm_model: completed.llm_used.then_some(text_model).flatten(),
            pipeline_mode: Some(
                match context.pipeline_mode {
                    PipelineMode::Traditional => "traditional",
                    PipelineMode::Deepseek => "deepseek",
                    PipelineMode::Multimodal => "multimodal",
                }
                .to_string(),
            ),
            asr_ms: None,
            polish_ms: completed.polish_ms,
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
            Err(error) => log::warn!("failed to persist completed selection history: {error}"),
        }
        if let Err(error) = self.activity.bump(
            &self.clock.today_local().format("%Y-%m-%d").to_string(),
            final_text_chars,
            duration_ms.unwrap_or_default(),
        ) {
            log::warn!("failed to persist completed selection activity: {error}");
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

    fn fail_if_active(&self, session_id: SessionId, cause: &BackendError) -> bool {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id == Some(session_id)
            && matches!(
                state.snapshot.phase,
                SelectionPhase::Capturing | SelectionPhase::Preview | SelectionPhase::Applying
            )
        {
            if state.snapshot.source_text.is_some() {
                if let Err(error) = update_original_record(
                    &self.history,
                    session_id,
                    state.snapshot.preview_text.as_deref(),
                    if matches!(cause.message.as_str(), "selectionInputTooLarge" | "selectionPolishWriteUnconfirmed") {
                        cause.message.as_str()
                    } else {
                        "selectionFailed"
                    },
                ) {
                    log::warn!("failed to settle selection history: {error}");
                }
            }
            state.revoke_capture_authorization();
            state.cancel_active_revision();
            state.revisions = None;
            state.snapshot.phase = SelectionPhase::Failed;
            let snapshot = state.snapshot.clone();
            drop(state);
            self.publish_history_changed();
            self.events.publish(
                Some(session_id),
                BackendEventKind::SelectionStateChanged(snapshot),
            );
            true
        } else {
            false
        }
    }

    fn settle_confirm_failure(&self, session_id: SessionId, error: &BackendError) -> bool {
        let settled = matches!(
            error.code,
            BackendErrorCode::Cancelled
                | BackendErrorCode::InvalidState
                | BackendErrorCode::InvalidArgument
                | BackendErrorCode::Busy
                | BackendErrorCode::OutcomeUnknown
        );
        let mut state = self.state.write().expect("selection state lock poisoned");
        let active = state.snapshot.session_id == Some(session_id)
            && !matches!(state.snapshot.phase, SelectionPhase::Cancelled);
        if !active {
            return false;
        }
        if error.code == BackendErrorCode::OutcomeUnknown {
            if let Err(persistence_error) = update_original_record(
                &self.history,
                session_id,
                state.snapshot.preview_text.as_deref(),
                "selectionPolishWriteUnconfirmed",
            ) {
                log::warn!("failed to settle uncertain selection history: {persistence_error}");
            }
        }
        if settled {
            state.revoke_capture_authorization();
            state.cancel_active_revision();
            state.revisions = None;
        }
        state.snapshot.phase = if settled {
            SelectionPhase::Failed
        } else {
            SelectionPhase::Preview
        };
        let snapshot = state.snapshot.clone();
        drop(state);
        if error.code == BackendErrorCode::OutcomeUnknown {
            self.publish_history_changed();
        }
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        settled
    }

    fn begin_revert(&self, session_id: SessionId) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id != Some(session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "selection session is stale",
            ));
        }
        if state.snapshot.phase != SelectionPhase::Completed
            || state.reverting
            || state.snapshot.revert_outcome.is_some()
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "selection session is not revertible",
            ));
        }
        state.reverting = true;
        Ok(())
    }

    fn finish_revert(
        &self,
        session_id: SessionId,
        outcome: crate::ports::InsertOutcome,
    ) -> Result<(), BackendError> {
        let mut state = self.state.write().expect("selection state lock poisoned");
        Self::ensure_active(&state, session_id)?;
        state.reverting = false;
        state.snapshot.revert_outcome = Some(outcome);
        let snapshot = state.snapshot.clone();
        drop(state);
        self.events.publish(
            Some(session_id),
            BackendEventKind::SelectionStateChanged(snapshot),
        );
        Ok(())
    }

    fn abort_revert(&self, session_id: SessionId) {
        let mut state = self.state.write().expect("selection state lock poisoned");
        if state.snapshot.session_id == Some(session_id) {
            state.reverting = false;
        }
    }
}

impl SelectionApi for SelectionService {
    fn bind_runtime_restore_guard(
        &self,
        guard: crate::domains::RuntimeRestoreGuard,
        spawner: Arc<dyn crate::config::TaskSpawner>,
    ) -> Result<(), BackendError> {
        self.inner.runtime_work.bind(guard, spawner)
    }

    fn runtime_restore_idle(&self) -> bool {
        self.inner.state.read().is_ok_and(|state| {
            matches!(
                state.snapshot.phase,
                SelectionPhase::Idle
                    | SelectionPhase::Completed
                    | SelectionPhase::Cancelled
                    | SelectionPhase::Failed
            ) && !state.reverting
                && state.active_revision.is_none()
                && self.inner.runtime_work.runtime_restore_idle()
        })
    }

    fn snapshot(&self) -> BoxFuture<'static, Result<SelectionSnapshot, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            Ok(inner
                .state
                .read()
                .expect("selection state lock poisoned")
                .snapshot
                .clone())
        })
    }

    fn begin_polish(
        &self,
        request: SelectionPolishRequest,
    ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _runtime = inner.begin_runtime_work()?;
            let (session_id, authorization) = inner.begin(&request)?;
            let result = async {
                let preferences = inner.preferences.get();
                let style_pack = inner.style_packs
                    .get_or_default_active(&preferences.selection_polish_style_pack_id)?;
                let capture = inner
                    .runtime
                    .capture_authorized(session_id, request.selected_text.clone(), authorization)
                    .await?;
                inner.set_capture(session_id, &capture, &style_pack)?;
                inner
                    .runtime
                    .protect_original(session_id, capture.text.clone())
                    .await?;
                let (context, output_mode, uses_llm) = inner
                    .polish_context(&request, inner.source_app(session_id)?, &style_pack)
                    .await?;
                let context = Arc::new(context);
                inner.set_context(session_id, Arc::clone(&context))?;
                let (output, polish_ms) = if uses_llm {
                    let (output, polish_ms) = inner
                        .run_selection_model(session_id, Arc::clone(&context), &capture.text)
                        .await?;
                    (output, Some(polish_ms))
                } else {
                    (crate::ports::PolishOutput::text(capture.text.clone()), None)
                };
                inner.set_polish_output(session_id, &output, polish_ms, uses_llm)?;
                match output_mode {
                    SelectionPolishOutputMode::PreviewConfirm => {
                        inner.runtime.prepare_preview(session_id).await?;
                        inner.set_preview(session_id, output.text)?;
                        inner
                            .host_actions
                            .request(HostAction::ShowSelectionPreview)?;
                    }
                    SelectionPolishOutputMode::DirectReplace => {
                        inner.set_preview(session_id, output.text)?;
                        let (source_text, replacement_text) =
                            inner.applying_text(session_id, None)?;
                        let replacement_text =
                            inner.corrected_replacement(session_id, replacement_text)?;
                        let outcome = inner
                            .runtime
                            .apply(session_id, source_text, replacement_text)
                            .await?;
                        inner.complete(session_id, outcome)?;
                    }
                }
                Ok(session_id)
            }
            .await;
            if let Err(error) = &result {
                if inner.fail_if_active(session_id, error) {
                    inner.cancel_runtime_best_effort(session_id).await;
                    inner.hide_preview();
                }
            }
            result
        })
    }

    fn revise_preview(
        &self,
        session_id: SessionId,
        current_text: String,
        instruction: String,
    ) -> BoxFuture<'static, Result<SelectionRevision, BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _runtime = inner.begin_runtime_work()?;
            let (active, mut cancel_rx, source_app, style_pack, trimmed_instruction) =
                inner.begin_revision(session_id, &current_text, &instruction)?;
            let revision_id = active.id;
            let mut guard = ActiveRevisionGuard {
                inner: Arc::clone(&inner),
                session_id,
                revision_id,
                completed: false,
            };
            let context = tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_rx) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection revision was cancelled",
                    ));
                }
                context = inner.revision_context(source_app, &style_pack, &trimmed_instruction) => {
                    Arc::new(context?)
                }
            };
            let (output, polish_ms) = tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_rx) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection revision was cancelled",
                    ));
                }
                output = inner.run_selection_model(
                    revision_id,
                    Arc::clone(&context),
                    &current_text,
                ) => {
                    output?
                }
            };
            if output.text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "selection revision returned empty text",
                ));
            }
            let revision = inner.commit_revision(
                session_id,
                revision_id,
                current_text,
                trimmed_instruction,
                &output,
                polish_ms,
                context,
            )?;
            guard.disarm();
            Ok(revision)
        })
    }

    fn move_preview(
        &self,
        session_id: SessionId,
        redo: bool,
    ) -> Result<SelectionRevision, BackendError> {
        self.inner.move_preview(session_id, redo)
    }

    fn current_preview(&self, session_id: SessionId) -> Result<SelectionRevision, BackendError> {
        self.inner.current_preview(session_id)
    }

    fn confirm(
        &self,
        session_id: SessionId,
        text: Option<String>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _runtime = inner.begin_runtime_work()?;
            let (source_text, replacement_text) = inner.applying_text(session_id, text)?;
            let replacement_text = inner.corrected_replacement(session_id, replacement_text)?;
            let result = inner
                .runtime
                .apply(session_id, source_text, replacement_text)
                .await;
            match result {
                Ok(outcome) => {
                    inner.complete(session_id, outcome)?;
                    inner.hide_preview();
                    Ok(())
                }
                Err(error) => {
                    if inner.settle_confirm_failure(session_id, &error) {
                        inner.cancel_runtime_best_effort(session_id).await;
                        inner.hide_preview();
                    }
                    Err(error)
                }
            }
        })
    }

    fn cancel(
        &self,
        session_id: Option<SessionId>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        self.inner.runtime_work.cleanup(Box::pin(async move {
            let active_session = {
                let mut state = inner.state.write().expect("selection state lock poisoned");
                let Some(active_session) = state.snapshot.session_id else {
                    return Ok(());
                };
                if session_id.is_some() && session_id != Some(active_session) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection session is stale",
                    ));
                }
                if state.snapshot.phase == SelectionPhase::Cancelled {
                    return Ok(());
                }
                state.revoke_capture_authorization();
                let active_revision = state.cancel_active_revision();
                state.revisions = None;
                if matches!(
                    state.snapshot.phase,
                    SelectionPhase::Capturing | SelectionPhase::Preview | SelectionPhase::Applying
                ) && state.snapshot.source_text.is_some()
                {
                    if let Err(error) = update_original_record(
                        &inner.history,
                        active_session,
                        state.snapshot.preview_text.as_deref(),
                        "selectionCancelled",
                    ) {
                        log::warn!("failed to settle cancelled selection history: {error}");
                    }
                }
                state.snapshot.phase = SelectionPhase::Cancelled;
                let snapshot = state.snapshot.clone();
                (active_session, active_revision, snapshot)
            };
            inner.events.publish(
                Some(active_session.0),
                BackendEventKind::SelectionStateChanged(active_session.2),
            );
            inner.publish_history_changed();
            inner.hide_preview();
            let polisher_cancel_id = active_session
                .1
                .as_ref()
                .map(|rev| rev.id)
                .unwrap_or(active_session.0);
            let active_session = active_session.0;
            let runtime_cancel = inner.runtime.cancel(active_session);
            let (runtime_result, polish_result) = futures_util::future::join(
                runtime_cancel,
                inner.polisher.cancel(polisher_cancel_id),
            )
            .await;
            polish_result?;
            runtime_result
        }))
    }

    fn revert(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _runtime = inner.begin_runtime_work()?;
            inner.begin_revert(session_id)?;
            match inner.runtime.revert(session_id).await {
                Ok(outcome) => inner.finish_revert(session_id, outcome),
                Err(error) => {
                    inner.abort_revert(session_id);
                    Err(error)
                }
            }
        })
    }
}

struct DiscardTextStreamSink;

impl TextStreamSink for DiscardTextStreamSink {
    fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
        Ok(())
    }
}

pub(crate) fn original_record(
    profile: &crate::PlatformProfile,
    id: SessionId,
    capture: &SelectionCapture,
    mode: crate::types::PolishMode,
    source: HistorySource,
    created_at: String,
) -> DictationSession {
    let app = crate::shared_types::split_front_app_opt_with_profile(
        capture.source_app.as_deref(),
        profile,
    );
    DictationSession {
        id: id.to_string(),
        created_at,
        source,
        raw_transcript: capture.text.clone(),
        asr_transcript: None,
        final_text: String::new(),
        mode,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: app.bundle_id,
        app_name: app.name,
        provider_failure: None,
        insert_status: HistoryInsertStatus::NotRequested,
        error_code: Some("selectionProcessing".into()),
        duration_ms: None,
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
    }
}

pub(crate) fn update_original_record(
    history: &HistoryStore,
    id: SessionId,
    result: Option<&str>,
    status: &str,
) -> Result<(), BackendError> {
    if let Some(mut row) = history.read_entry(&id.to_string())? {
        if let Some(result) = result {
            row.final_text = result.to_string();
        }
        row.error_code = Some(status.to_string());
        history.update_entry(row)?;
    } else {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "selectionOriginalUnavailable",
        ));
    }
    Ok(())
}

pub(crate) fn require_original_record(
    history: &HistoryStore,
    id: SessionId,
    original: &str,
) -> Result<(), BackendError> {
    if history
        .read_entry(&id.to_string())?
        .is_some_and(|row| row.raw_transcript == original)
    {
        Ok(())
    } else {
        Err(BackendError::new(
            BackendErrorCode::Persistence,
            "selectionOriginalUnavailable",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domains::{SelectionCapture, SelectionPhase, SelectionPolishRequest};
    use crate::ports::{InsertOutcome, PolishOutput};
    use crate::testing::{FixtureSelectionRuntime, FixtureTextPolisher};
    use crate::types::PolishMode;

    fn test_service(data_dir: &std::path::Path) -> SelectionService {
        openless_adapters_storage::filesystem::install();
        let config = Arc::new(crate::BackendConfig {
            data_dir: data_dir.to_path_buf(),
            ..crate::BackendConfig::default()
        });
        let repos = crate::BackendRepositories::open(data_dir, &config.platform_profile).unwrap();
        let events = BackendEventPublisher::new(Arc::new(crate::events::EventBus::new(32)));
        SelectionService::new(SelectionServiceDependencies {
            config,
            preferences: repos.preferences,
            style_packs: repos.style_packs,
            runtime: Arc::new(FixtureSelectionRuntime::successful(
                SelectionCapture {
                    text: "original".into(),
                    source_app: Some("Editor".into()),
                },
                InsertOutcome::Inserted,
            )),
            polisher: Arc::new(FixtureTextPolisher::successful("V1")),
            host_actions: Arc::new(crate::ports::NoopHostActions),
            events,
            history: repos.history,
            history_revision: Arc::new(AtomicU64::new(0)),
            clock: Arc::new(crate::config::SystemClock),
            vocabulary: repos.vocabulary,
            vocabulary_revision: Arc::new(AtomicU64::new(0)),
            correction_rules: repos.correction_rules,
            activity: repos.activity,
            credential_store: Arc::new(crate::credentials::UnsupportedCredentialStore),
        })
    }

    #[tokio::test]
    async fn late_commit_and_guard_drop_cannot_pollute_a_newer_revision_or_session() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-selection-service-unit-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let service = test_service(&data_dir);
        let mut prefs = service.inner.preferences.get();
        prefs.selection_polish_output_mode = SelectionPolishOutputMode::PreviewConfirm;
        service.inner.preferences.set(prefs).unwrap();

        let s1 = service
            .begin_polish(SelectionPolishRequest {
                selected_text: None,
                mode: PolishMode::Light,
                instruction: None,
            })
            .await
            .unwrap();
        let (rev1, _rx1, source_app, style_pack, instruction) =
            service.inner.begin_revision(s1, "V1", "shorter").unwrap();
        let stale_guard = ActiveRevisionGuard {
            inner: Arc::clone(&service.inner),
            session_id: s1,
            revision_id: rev1.id,
            completed: false,
        };
        let rev_context = Arc::new(
            service
                .inner
                .revision_context(source_app, &style_pack, &instruction)
                .await
                .unwrap(),
        );

        // Simulate a newer revision taking over on the same session (e.g. after cancellation/restart).
        let (rev2, _rx2) = ActiveRevision::new();
        {
            let mut state = service.inner.state.write().unwrap();
            state.active_revision = Some(rev2.clone());
        }

        // Dropping the stale guard must not clear rev2.
        drop(stale_guard);
        assert_eq!(
            service
                .inner
                .state
                .read()
                .unwrap()
                .active_revision
                .as_ref()
                .map(|r| r.id),
            Some(rev2.id)
        );

        // Late commit from rev1 must be rejected without touching revisions or rev2.
        let err = service
            .inner
            .commit_revision(
                s1,
                rev1.id,
                "V1".into(),
                "shorter".into(),
                &PolishOutput::text("late V1 pollution"),
                10,
                Arc::clone(&rev_context),
            )
            .unwrap_err();
        assert_eq!(err.code, BackendErrorCode::Cancelled);
        assert_eq!(service.current_preview(s1).unwrap().text, "V1");
        assert_eq!(
            service
                .inner
                .state
                .read()
                .unwrap()
                .active_revision
                .as_ref()
                .map(|r| r.id),
            Some(rev2.id)
        );

        // Close s1 and open s2; a late commit for s1 or rev2 must not pollute s2.
        service.cancel(Some(s1)).await.unwrap();
        let s2 = service
            .begin_polish(SelectionPolishRequest {
                selected_text: Some("second original".into()),
                mode: PolishMode::Light,
                instruction: None,
            })
            .await
            .unwrap();
        assert_eq!(
            service.snapshot().await.unwrap().phase,
            SelectionPhase::Preview
        );
        let late_s1 = service
            .inner
            .commit_revision(
                s1,
                rev2.id,
                "V1".into(),
                "shorter".into(),
                &PolishOutput::text("late cross-session pollution"),
                10,
                rev_context,
            )
            .unwrap_err();
        assert_eq!(late_s1.code, BackendErrorCode::Cancelled);
        assert_eq!(service.current_preview(s2).unwrap().text, "V1");

        let _ = std::fs::remove_dir_all(data_dir);
    }
}
