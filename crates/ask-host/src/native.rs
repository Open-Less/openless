use crate::{
    access::{Access, AccessStore, Change},
    attachments::{self, AttachmentPort},
    context::{DesktopContext, DeviceFacts},
    entry_settings::{AskEntryIntentMode, AskEntrySettingsStore},
    files,
};
use futures_util::future::BoxFuture;
use openless_core::{
    ask::{
        AskActivity, AskAttachmentMetadata, AskDeliveryStatus, AskEventKind, AskIntentMode,
        AskOptions, AskPreparation, AskSearchStatus, AskSessionFence, AskSubmit, AskTurnKey,
        AskTurnStatus, ExternalSelection, StandaloneQaService,
    },
    ask_attachment::{AttachmentRegistry, AttachmentScope},
    BackendError, BackendErrorCode, OpenLessBackend, QaActivity, QaActivityKind, QaProgress,
    QaProgressSink, QaTextOptions, QaTextResponder, QaTurnRequest, QaTurnResult, SessionId,
};
use parking_lot::Mutex;
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

pub trait ExternalInput: Send + Sync {
    fn device(&self) -> DeviceFacts {
        DeviceFacts::default()
    }
    fn capture(&self, context: Arc<DesktopContext>, owner: Uuid) -> Option<BoxFuture<'static, ()>>;
    fn prepare(
        &self,
        context: Arc<DesktopContext>,
        owner: Uuid,
    ) -> BoxFuture<'static, AskPreparation> {
        let _ = (context, owner);
        Box::pin(async { AskPreparation::default() })
    }
    fn clear(&self) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub manual: bool,
    pub consumed: bool,
}

struct VisibleWriter {
    writer: Arc<dyn openless_core::ask::AskWriter>,
    text: Arc<Mutex<Option<String>>>,
}
impl openless_core::ask::AskWriter for VisibleWriter {
    fn has_original_caret(&self) -> bool {
        self.writer.has_original_caret()
    }

    fn write(
        &self,
        operation: openless_core::ask::AskWriteOperation,
        text: String,
        claim: openless_core::ask::AskWriteClaim,
    ) -> BoxFuture<'_, openless_core::ask::AskWriteOutcome> {
        *self.text.lock() = Some(text.clone());
        self.writer.write(operation, text, claim)
    }
}

#[derive(Default)]
struct Session {
    conversation: Option<Uuid>,
    active: Option<SessionId>,
    last: Option<(SessionId, AskTurnKey)>,
    delivery: Option<(SessionId, AskDeliveryStatus)>,
    fence: AskSessionFence,
}

struct Inner {
    service: StandaloneQaService,
    context: Arc<DesktopContext>,
    files: Arc<AttachmentRegistry>,
    session: Mutex<Session>,
    settings: AskEntrySettingsStore,
    access: AccessStore,
    input: Option<Arc<dyn ExternalInput>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.session.get_mut().fence.revoke();
        self.service.end_all();
    }
}

#[derive(Clone)]
pub struct NativeAsk(Arc<Inner>);

#[derive(Clone)]
pub struct Source {
    key: AskTurnKey,
    id: String,
    pub title: String,
}

impl NativeAsk {
    pub fn bind(backend: &Arc<OpenLessBackend>) -> Arc<Self> {
        Self::bind_input(backend, None, None)
    }

    pub fn bind_input(
        backend: &Arc<OpenLessBackend>,
        input: Option<Arc<dyn ExternalInput>>,
        legacy_directory: Option<PathBuf>,
    ) -> Arc<Self> {
        let device = input
            .as_ref()
            .map(|input| input.device())
            .unwrap_or_default();
        let context = Arc::new(DesktopContext::with_backend(backend.clone(), device));
        let files = Arc::new(AttachmentRegistry::default());
        let service = backend.create_standalone_ask(
            context.clone(),
            context.clone(),
            Arc::new(AttachmentPort(files.clone())),
        );
        let directory = &backend.config().data_dir;
        let current = directory.join(AskEntrySettingsStore::FILE_NAME);
        let settings_file = if current.exists() {
            current
        } else {
            legacy_directory
                .map(|d| d.join(AskEntrySettingsStore::FILE_NAME))
                .filter(|file| file.is_file())
                .unwrap_or(current)
        };
        let api = Arc::new(Self(Arc::new(Inner {
            service,
            input,
            access: AccessStore::load(directory, &context),
            context,
            files,
            session: Mutex::default(),
            settings: AskEntrySettingsStore::load(Some(settings_file)),
        })));
        let responder: Arc<dyn QaTextResponder> = api.clone();
        backend
            .services()
            .qa
            .bind_text_responder(Arc::downgrade(&responder));
        api
    }

    pub fn capture_before_activation(&self) -> Option<BoxFuture<'static, ()>> {
        let input = self.0.input.as_ref()?;
        let owner = self.conversation(&mut self.0.session.lock());
        input.capture(self.0.context.clone(), owner)
    }

    pub fn access(&self) -> Access {
        self.0.context.access()
    }

    pub fn context(&self) -> Arc<DesktopContext> {
        self.0.context.clone()
    }

    pub async fn update_access(
        &self,
        core: &OpenLessBackend,
        change: Change,
    ) -> Result<(), BackendError> {
        let qa = &core.services().qa;
        let snapshot = qa.snapshot().await.ok();
        let before = self.access();
        let ask = self.clone();
        let result = tokio::task::spawn_blocking(move || {
            ask.0
                .access
                .update(&ask.0.context, change, || ask.dismiss())
        })
        .await
        .map_err(|_| BackendError::new(BackendErrorCode::Persistence, "askContextSaveFailed"))?;
        if matches!(result, Ok(true)) || before.revoked_by(self.access()) {
            if let Some(stale) = snapshot.filter(|s| s.panel_open && !s.edit_instruction_mode) {
                if let Some(id) = stale.session_id {
                    let _ = qa.dismiss_session(id).await;
                } else {
                    let _ = qa.new_conversation(None, None);
                }
            }
        }
        result.map(|_| ())
    }

    pub fn reference(&self) -> Option<Reference> {
        let owner = self.0.session.lock().conversation?;
        let context = &self.0.context;
        context.has_reference_scope(owner).then(|| Reference {
            manual: context.manual_reference(owner),
            consumed: !context.reference_submission_allowed(owner),
        })
    }

    pub fn settings(&self) -> &AskEntrySettingsStore {
        &self.0.settings
    }

    fn conversation(&self, state: &mut Session) -> Uuid {
        *state.conversation.get_or_insert_with(|| {
            let id = self.0.service.open_transient();
            self.0.context.open_conversation(id);
            self.0.files.open_conversation(&id.to_string());
            id
        })
    }

    pub async fn capabilities(&self) -> Result<(bool, bool), BackendError> {
        self.0
            .service
            .model_capabilities()
            .await
            .map(|(_, caps)| (caps.image_input, caps.deep_thinking))
    }

    pub fn attachment_scope(&self) -> Result<(Uuid, AttachmentScope), BackendError> {
        let mut state = self.0.session.lock();
        let conversation = self.conversation(&mut state);
        let scope = self
            .0
            .files
            .scope(&conversation.to_string())
            .map_err(attachments::attachment_error)?;
        Ok((conversation, scope))
    }

    pub async fn attach(
        &self,
        conversation: Uuid,
        scope: &AttachmentScope,
        file: PathBuf,
    ) -> Result<AskAttachmentMetadata, BackendError> {
        let value = files::load_selected(scope, file)
            .await
            .map_err(attachments::attachment_error)?;
        let metadata = attachments::metadata(&value)?;
        let state = self.0.session.lock();
        if state.conversation != Some(conversation) {
            scope.remove(&value.attachment_id);
            return Err(cancelled());
        }
        self.0
            .service
            .publish_attachment(conversation, metadata.clone(), true)?;
        Ok(metadata)
    }

    pub fn remove(&self, id: Uuid) {
        let state = self.0.session.lock();
        if let Some(owner) = state.conversation {
            if let Ok(scope) = self.0.files.scope(&owner.to_string()) {
                scope.remove(&id.to_string());
            }
            let _ = self.0.service.publish_attachment_removed(owner, id);
        }
    }

    pub fn attachments(&self) -> Vec<AskAttachmentMetadata> {
        let Some(id) = self.0.session.lock().conversation else {
            return Vec::new();
        };
        self.0
            .files
            .scope(&id.to_string())
            .and_then(|s| s.list())
            .unwrap_or_default()
            .iter()
            .filter_map(|entry| attachments::metadata(entry).ok())
            .collect()
    }

    pub fn sources(&self, session: SessionId) -> Vec<Source> {
        let key = self.0.session.lock().last.filter(|(id, _)| *id == session);
        let Some((_, key)) = key else {
            return Vec::new();
        };
        let Ok(turn) = self.0.service.turn(key) else {
            return Vec::new();
        };
        turn.sources
            .into_iter()
            .map(|v| Source {
                key,
                title: v.title,
                id: v.source_id,
            })
            .collect()
    }

    pub fn source_url(&self, source: &Source) -> Result<String, BackendError> {
        self.0.service.source_url(source.key, &source.id)
    }

    async fn submit(
        &self,
        request: QaTurnRequest,
        options: QaTextOptions,
        sink: Arc<dyn QaProgressSink>,
    ) -> Result<QaTurnResult, BackendError> {
        let id = request.session_id;
        let (owner, permit) = {
            let mut state = self.0.session.lock();
            if state.active.is_some() {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "askTurnInProgress",
                ));
            }
            let owner = self.conversation(&mut state);
            if !self.0.context.reference_submission_allowed(owner) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "askReferenceNewConversationRequired",
                ));
            }
            let guard = self.0.context.submission_guard(owner);
            state.active = Some(id);
            (owner, state.fence.issue().requiring(move || guard()))
        };
        let mut events = self.0.service.subscribe();
        let result = async {
            let activity = |kind, tool_name| {
                sink.publish(id, QaProgress::Activity(QaActivity { kind, tool_name }))
            };
            activity(QaActivityKind::Thinking, None)?;
            let settings = self.0.settings.read().map_err(|_| {
                BackendError::new(BackendErrorCode::Persistence, "askEntrySettingsUnavailable")
            })?;
            let temporary = self.0.context.has_reference_scope(owner);
            let mut preparation = match &self.0.input {
                Some(input) if !temporary => input.prepare(self.0.context.clone(), owner).await,
                _ => AskPreparation::default(),
            };
            if permit.is_cancelled() {
                return Err(cancelled());
            }
            preparation.intent_mode = match settings.intent_mode {
                AskEntryIntentMode::SemanticHybrid => AskIntentMode::SemanticHybrid,
                AskEntryIntentMode::SeparateModel => AskIntentMode::SeparateModel,
                AskEntryIntentMode::MainModelTool => AskIntentMode::MainModelTool,
            };
            if !temporary
                && preparation.writer.is_none()
                && matches!(preparation.selection, ExternalSelection::Unavailable)
            {
                if let Some(text) = request.input.selection_text {
                    preparation.selection = ExternalSelection::Selected(text);
                }
            }
            let delivered = Arc::new(Mutex::new(None));
            if let Some(writer) = preparation.writer.take() {
                preparation.writer = Some(Arc::new(VisibleWriter {
                    writer,
                    text: delivered.clone(),
                }));
            }
            let ask = AskSubmit {
                conversation_id: owner,
                client_request_id: id.to_string(),
                text: request.input.text,
                attachment_ids: options.attachment_ids,
                options: AskOptions {
                    deep_thinking: options.deep_thinking,
                },
            };
            let turn_id = self
                .0
                .service
                .submit_prepared_guarded(
                    ask,
                    || async { Ok(preparation) },
                    || !permit.is_cancelled(),
                    permit.clone(),
                )
                .await?;
            let key = AskTurnKey {
                conversation_id: owner,
                turn_id,
            };
            {
                let mut state = self.0.session.lock();
                if state.active != Some(id) || state.conversation != Some(owner) {
                    let _ = self.0.service.cancel(key);
                    return Err(cancelled());
                }
                state.last = Some((id, key));
            }
            loop {
                let event = tokio::select! {
                    biased;
                    _ = permit.cancelled() => {
                        let error = self.0.service.turn(key).ok().and_then(|turn| turn.error);
                        return Err(error.unwrap_or_else(cancelled));
                    },
                    event = events.recv() => event,
                };
                let event = match event {
                    Ok(event)
                        if event.conversation_id == owner && event.turn_id == Some(turn_id) =>
                    {
                        event
                    }
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        return Err(cancelled())
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if self.0.service.turn(key)?.status != AskTurnStatus::Running {
                            break;
                        }
                        continue;
                    }
                };
                match &event.kind {
                    AskEventKind::AnswerDelta { delta, .. } => {
                        sink.publish(id, QaProgress::AnswerDelta(delta.clone()))?
                    }
                    AskEventKind::Search {
                        status: AskSearchStatus::Searching,
                        ..
                    } => activity(QaActivityKind::SearchingWeb, None)?,
                    AskEventKind::Search {
                        status: AskSearchStatus::Reading,
                        ..
                    } => activity(QaActivityKind::ReadingWeb, None)?,
                    AskEventKind::Tool { name, .. } => {
                        activity(QaActivityKind::UsingTool, Some(name.clone()))?
                    }
                    AskEventKind::Activity {
                        activity: AskActivity::Thinking | AskActivity::Generating,
                    } => activity(QaActivityKind::Thinking, None)?,
                    AskEventKind::Terminal {
                        status: AskTurnStatus::Completed,
                        text: Some(text),
                        ..
                    } if !text.trim().is_empty() => {
                        return Ok(QaTurnResult {
                            answer: text.clone(),
                        })
                    }
                    AskEventKind::Terminal {
                        error: Some(error), ..
                    } => return Err(error.clone()),
                    AskEventKind::Terminal { .. } => break,
                    _ => {}
                }
            }
            let snapshot = self.0.service.snapshot(owner)?;
            let turn = snapshot
                .submission
                .filter(|t| t.current_turn_id == turn_id)
                .ok_or_else(cancelled)?;
            if let Some(error) = turn.error {
                return Err(error);
            }
            if turn.status != AskTurnStatus::Completed {
                return Err(cancelled());
            }
            if let Some(outcome) = turn.delivery {
                let mut state = self.0.session.lock();
                if state.active != Some(id) || state.conversation != Some(owner) {
                    return Err(cancelled());
                }
                state.delivery = Some((id, outcome));
            }
            let answer = turn
                .result_text
                .or_else(|| delivered.lock().take())
                .or_else(|| {
                    snapshot
                        .messages
                        .into_iter()
                        .rev()
                        .find(|message| message.turn_id == turn_id && message.role == "assistant")
                        .map(|m| m.text)
                })
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| BackendError::new(BackendErrorCode::Provider, "askEmptyAnswer"))?;
            Ok(QaTurnResult { answer })
        }
        .await;
        let mut state = self.0.session.lock();
        if state.active == Some(id) {
            if result.is_err() {
                self.0.service.cancel_active_turns();
            }
            state.active = None;
        }
        result
    }
}

fn cancelled() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "Ask turn ended")
}

impl QaTextResponder for NativeAsk {
    fn delivery(&self, id: SessionId) -> Option<AskDeliveryStatus> {
        self.0
            .session
            .lock()
            .delivery
            .filter(|(owner, _)| *owner == id)
            .map(|(_, status)| status)
    }

    fn has_turn_reference(&self) -> bool {
        self.reference().is_some()
    }

    fn reset(&self, reference: Option<String>) -> Result<(), BackendError> {
        if let Some(text) = &reference {
            if text.trim().is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "askReferenceEmpty",
                ));
            }
            if !openless_core::browser_scene::valid_reference_text(text) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "askReferenceLimit",
                ));
            }
        }
        let mut state = self.0.session.lock();
        self.end(&mut state);
        if let Some(text) = reference {
            let id = self.conversation(&mut state);
            self.0.context.set_manual_reference(id, text);
        }
        Ok(())
    }

    fn auto_voice_on_open(&self) -> bool {
        self.settings()
            .read()
            .is_ok_and(|settings| settings.auto_voice_on_open)
    }

    fn answer(
        &self,
        request: QaTurnRequest,
        options: QaTextOptions,
        progress: Arc<dyn QaProgressSink>,
    ) -> BoxFuture<'static, Result<QaTurnResult, BackendError>> {
        let ask = self.clone();
        Box::pin(async move { ask.submit(request, options, progress).await })
    }

    fn cancel(&self, id: SessionId) {
        let mut state = self.0.session.lock();
        if state.active == Some(id) {
            state.active = None;
            state.fence.revoke();
            self.0.service.cancel_active_turns();
        }
    }

    fn dismiss(&self) {
        self.end(&mut self.0.session.lock());
    }
}

impl NativeAsk {
    fn end(&self, state: &mut Session) {
        state.fence.revoke();
        if let Some(input) = &self.0.input {
            input.clear();
        }
        state.active = None;
        state.last = None;
        state.delivery = None;
        if let Some(id) = state.conversation.take() {
            self.0.service.end_all();
            self.0.context.close_conversation(id);
            self.0.files.end_conversation(&id.to_string());
        }
    }
}
