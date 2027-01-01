use openless_core::domains::{SelectionRuntimeAdapter, VoiceEditPlanRequest};
use openless_core::{
    BackendError, BackendErrorCode, CancellationToken, DictationOutputTarget,
    DictationStartOptions, OpenLessBackend, SessionId, TextSelection, VoiceEditPhase,
    VoiceEditSession, VoiceEditSnapshot,
};
use openless_linux_host::LinuxSelectionRuntime;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub struct VoiceEdit {
    clipboard: openless_linux_host::LinuxClipboard,
    armed: Mutex<Option<Instant>>,
    state: Mutex<State>,
    epoch: Arc<AtomicU64>,
    access: Option<Arc<openless_linux_host::TextAccess>>,
}
#[derive(Default)]
struct State {
    active: Option<Active>,
    pending: Option<Pending>,
    last: Option<VoiceEditSnapshot>,
}
struct Active {
    session: VoiceEditSession,
    source: String,
    recording: Option<Arc<Recording>>,
    committed: Option<String>,
    field: Option<Arc<openless_linux_host::EditableField>>,
    selection: Option<Arc<Selection>>,
}
struct Recording {
    id: SessionId,
    backend: Arc<OpenLessBackend>,
    runtime: tokio::runtime::Handle,
    cancelled: AtomicBool,
}
impl Recording {
    fn new(id: SessionId, backend: Arc<OpenLessBackend>) -> Arc<Self> {
        Arc::new(Self {
            id,
            backend,
            runtime: tokio::runtime::Handle::current(),
            cancelled: AtomicBool::new(false),
        })
    }
    fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            let backend = self.backend.clone();
            let id = self.id;
            self.runtime.spawn(async move {
                let snapshot = backend.snapshot();
                if snapshot.dictation.session_id == Some(id)
                    || snapshot
                        .processing_dictations
                        .iter()
                        .any(|job| job.session_id == Some(id))
                {
                    let _ = backend.cancel_dictation(Some(id)).await;
                }
            });
        }
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.cancel();
    }
}
struct Selection {
    runtime: Arc<LinuxSelectionRuntime>,
    ticket: SessionId,
    executor: tokio::runtime::Handle,
    cancelled: AtomicBool,
}
impl Selection {
    fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            let runtime = self.runtime.clone();
            let ticket = self.ticket;
            self.executor.spawn(async move {
                let _ = runtime.cancel(ticket).await;
            });
        }
    }
}
impl Drop for Selection {
    fn drop(&mut self) {
        self.cancel();
    }
}
#[derive(Clone)]
struct Ticket {
    epoch: Arc<AtomicU64>,
    generation: u64,
    cancel: CancellationToken,
    claimed: Arc<AtomicBool>,
}
impl Ticket {
    fn current(&self) -> bool {
        self.epoch.load(Ordering::Acquire) == self.generation && !self.cancel.is_cancelled()
    }
    fn error(&self) -> BackendError {
        BackendError::new(
            if self.claimed.load(Ordering::Acquire) {
                BackendErrorCode::OutcomeUnknown
            } else {
                BackendErrorCode::Cancelled
            },
            "Voice edit operation was revoked; no result may be replayed",
        )
    }
    fn claim(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let ticket = self.clone();
        Arc::new(move || {
            if !ticket.current() {
                return false;
            }
            ticket.claimed.store(true, Ordering::Release);
            ticket.current()
        })
    }
}
struct Pending {
    ticket: Ticket,
    snapshot: Option<VoiceEditSnapshot>,
    recording: Option<Arc<Recording>>,
    selection: Option<Arc<Selection>>,
}
impl Pending {
    fn cancel(&self) {
        self.ticket.cancel.cancel();
        if let Some(recording) = &self.recording {
            recording.cancel();
        }
        if let Some(selection) = &self.selection {
            selection.cancel();
        }
    }
}
struct Operation<'a> {
    owner: &'a VoiceEdit,
    ticket: Ticket,
    finished: bool,
}
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.owner.abandon(&self.ticket);
        }
    }
}
enum Work {
    Finalize(Arc<Recording>),
    Start,
    Instruction(Arc<Recording>),
    Commit(String),
    Undo(String),
}
impl Default for VoiceEdit {
    fn default() -> Self {
        Self {
            armed: Mutex::new(None),
            state: Mutex::new(State::default()),
            epoch: Arc::new(AtomicU64::new(0)),
            access: None,
            clipboard: Default::default(),
        }
    }
}
impl VoiceEdit {
    pub fn with_input(
        access: Arc<openless_linux_host::TextAccess>,
        clipboard: openless_linux_host::LinuxClipboard,
    ) -> Self {
        Self {
            access: Some(access),
            clipboard,
            ..Default::default()
        }
    }
    pub fn arm(&self) {
        *self.armed.lock().unwrap() = Some(Instant::now() + Duration::from_secs(30));
    }
    pub fn take_arm(&self) -> bool {
        self.armed
            .lock()
            .unwrap()
            .take()
            .is_some_and(|deadline| Instant::now() <= deadline)
    }
    fn reserve(
        &self,
        state: &mut State,
        snapshot: Option<VoiceEditSnapshot>,
        recording: Option<Arc<Recording>>,
        selection: Option<Arc<Selection>>,
    ) -> Operation<'_> {
        let ticket = Ticket {
            epoch: self.epoch.clone(),
            generation: self.epoch.fetch_add(1, Ordering::AcqRel) + 1,
            cancel: CancellationToken::default(),
            claimed: Arc::new(AtomicBool::new(false)),
        };
        state.last = None;
        state.pending = Some(Pending {
            ticket: ticket.clone(),
            snapshot,
            recording,
            selection,
        });
        Operation {
            owner: self,
            ticket,
            finished: false,
        }
    }
    fn new_operation(&self) -> Result<Operation<'_>, BackendError> {
        let mut state = self.state.lock().unwrap();
        if state.pending.is_some()
            || state
                .active
                .as_ref()
                .is_some_and(|active| !terminal(active.session.snapshot().phase))
        {
            return Err(busy());
        }
        state.active = None;
        Ok(self.reserve(&mut state, None, None, None))
    }
    fn prepare(
        &self,
        id: &str,
        command: &str,
    ) -> Result<(Operation<'_>, Active, Work), BackendError> {
        let mut state = self.state.lock().unwrap();
        if state.pending.is_some() {
            return Err(busy());
        }
        let active = state
            .active
            .as_mut()
            .filter(|active| active.session.session_id().to_string() == id)
            .ok_or_else(|| invalid("Voice edit session is stale"))?;
        let work = match command {
            "finalize_voice_edit_dictation" => Work::Finalize(
                active
                    .recording
                    .take()
                    .ok_or_else(|| invalid("No draft dictation is recording"))?,
            ),
            "start_voice_edit_instruction" => {
                active.session.enter_editing().map_err(invalid)?;
                Work::Start
            }
            "stop_voice_edit_instruction" | "finalize_voice_edit_instruction" => {
                let recording = active
                    .recording
                    .as_ref()
                    .ok_or_else(|| invalid("No voice instruction is recording"))?
                    .clone();
                active.session.begin_applying().map_err(invalid)?;
                active.recording = None;
                Work::Instruction(recording)
            }
            "commit_voice_edit" | "commit_voice_edit_session" => {
                Work::Commit(active.session.begin_commit().map_err(invalid)?.text)
            }
            "revert_voice_edit" => {
                if active.session.snapshot().phase != VoiceEditPhase::Completed
                    || active.field.is_none()
                {
                    return Err(invalid("Only a completed full-field edit can be reverted"));
                }
                Work::Undo(
                    active
                        .committed
                        .clone()
                        .ok_or_else(|| invalid("No full-field replacement to undo"))?,
                )
            }
            _ => {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Unsupported voice edit command",
                ))
            }
        };
        let recording = match &work {
            Work::Finalize(recording) | Work::Instruction(recording) => Some(recording.clone()),
            _ => active.recording.clone(),
        };
        let snapshot = active.session.snapshot();
        let selection = active.selection.clone();
        let active = state.active.take().unwrap();
        let operation = self.reserve(&mut state, Some(snapshot), recording, selection);
        Ok((operation, active, work))
    }
    fn abandon(&self, ticket: &Ticket) {
        let mut state = self.state.lock().unwrap();
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.ticket.generation == ticket.generation)
        {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            let pending = state.pending.take().unwrap();
            pending.ticket.cancel.cancel();
            state.last = pending.snapshot.clone().map(|mut snapshot| {
                snapshot.phase = if ticket.claimed.load(Ordering::Acquire) {
                    VoiceEditPhase::OutcomeUnknown
                } else {
                    VoiceEditPhase::Cancelled
                };
                snapshot
            });
            drop(state);
            pending.cancel();
        }
    }
    fn invalidate(
        &self,
        id: Option<&str>,
        preserve: bool,
    ) -> Result<Option<VoiceEditSnapshot>, BackendError> {
        *self.armed.lock().unwrap() = None;
        let mut state = self.state.lock().unwrap();
        let snapshot = state
            .active
            .as_ref()
            .map(|active| active.session.snapshot())
            .or_else(|| {
                state
                    .pending
                    .as_ref()
                    .and_then(|pending| pending.snapshot.clone())
            })
            .or_else(|| state.last.clone());
        if id.is_some_and(|id| {
            snapshot
                .as_ref()
                .is_none_or(|snapshot| snapshot.session_id.to_string() != id)
        }) {
            return Err(invalid("Voice edit session is stale"));
        }
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let pending = state.pending.take();
        let active = state.active.take();
        if let Some(pending) = &pending {
            pending.ticket.cancel.cancel();
        }
        state.last = if preserve {
            snapshot.map(|mut snapshot| {
                if !terminal(snapshot.phase) {
                    snapshot.phase = if pending
                        .as_ref()
                        .is_some_and(|pending| pending.ticket.claimed.load(Ordering::Acquire))
                    {
                        VoiceEditPhase::OutcomeUnknown
                    } else {
                        VoiceEditPhase::Cancelled
                    };
                }
                snapshot
            })
        } else {
            None
        };
        let result = state.last.clone();
        drop(state);
        if let Some(pending) = pending {
            pending.cancel();
        }
        if let Some(active) = active {
            if let Some(recording) = &active.recording {
                recording.cancel();
            }
            if let Some(selection) = &active.selection {
                selection.cancel();
            }
        }
        Ok(result)
    }
    pub async fn revoke(&self, _backend: &OpenLessBackend) {
        let _ = self.invalidate(None, false);
    }
    pub fn can_undo(&self, id: openless_core::SessionId) -> bool {
        let state = self.state.lock().unwrap();
        state.active.as_ref().is_some_and(|active| {
            active.field.is_some()
                && active.committed.is_some()
                && active.session.session_id() == id
        })
    }

    pub async fn snapshot(&self) -> Option<VoiceEditSnapshot> {
        let state = self.state.lock().unwrap();
        state
            .active
            .as_ref()
            .map(|active| active.session.snapshot())
            .or_else(|| {
                state
                    .pending
                    .as_ref()
                    .and_then(|pending| pending.snapshot.clone())
            })
            .or_else(|| state.last.clone())
    }
    fn finish(
        &self,
        mut operation: Operation<'_>,
        active: Option<Active>,
        error: Option<BackendError>,
    ) -> Result<VoiceEditSnapshot, BackendError> {
        let mut state = self.state.lock().unwrap();
        if !operation.ticket.current()
            || !state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.ticket.generation == operation.ticket.generation)
        {
            return Err(operation.ticket.error());
        }
        operation.finished = true;
        state.pending = None;
        state.active = active;
        if let Some(error) = error {
            return Err(error);
        }
        state
            .active
            .as_ref()
            .map(|active| active.session.snapshot())
            .ok_or_else(|| invalid("Voice edit result is unavailable"))
    }
    async fn run(
        &self,
        operation: Operation<'_>,
        work: impl std::future::Future<Output = (Active, Result<(), BackendError>)>,
    ) -> Result<VoiceEditSnapshot, BackendError> {
        let result = tokio::select! {biased;_=operation.ticket.cancel.cancelled()=>return Err(operation.ticket.error()),result=work=>result};
        self.finish(operation, Some(result.0), result.1.err())
    }
    pub async fn capture(&self) -> Result<(), String> {
        let operation = self.new_operation().map_err(text)?;
        let ticket = operation.ticket.clone();
        let access = self.access.clone();
        let clipboard = self.clipboard.clone();
        let job = tokio::spawn(async move {
            let runtime = Arc::new(LinuxSelectionRuntime::new(clipboard, access, true));
            let selection = Arc::new(Selection {
                runtime,
                ticket: SessionId::new(),
                executor: tokio::runtime::Handle::current(),
                cancelled: AtomicBool::new(false),
            });
            let source = selection
                .runtime
                .capture(selection.ticket, None)
                .await?
                .text;
            let end = u32::try_from(source.chars().count()).map_err(invalid)?;
            let mut session =
                VoiceEditSession::start(source.clone(), Some(TextSelection { start: 0, end }))
                    .map_err(invalid)?;
            session.finish_dictation(source.clone()).map_err(invalid)?;
            if !ticket.current() {
                return Err(ticket.error());
            }
            Ok::<_, BackendError>(Active {
                session,
                source,
                recording: None,
                committed: None,
                field: None,
                selection: Some(selection),
            })
        });
        let result = tokio::select! {biased;_=operation.ticket.cancel.cancelled()=>return Err(text(operation.ticket.error())),result=job=>result.map_err(invalid).and_then(|result|result)};
        match result {
            Ok(active) => self
                .finish(operation, Some(active), None)
                .map(|_| ())
                .map_err(text),
            Err(error) => self
                .finish(operation, None, Some(error))
                .map(|_| ())
                .map_err(text),
        }
    }
    pub async fn start_full_field(
        &self,
        backend: &Arc<OpenLessBackend>,
        access: Arc<openless_linux_host::TextAccess>,
        record: bool,
    ) -> Result<VoiceEditSnapshot, String> {
        if !backend.get_preferences().voice_edit_enabled {
            return Err("Voice edit is disabled".into());
        }
        let operation = self.new_operation().map_err(text)?;
        let ticket = operation.ticket.clone();
        let backend = backend.clone();
        let job = tokio::spawn(async move {
            let field = Arc::new(
                tokio::task::spawn_blocking(move || access.capture_field())
                    .await
                    .map_err(invalid)??,
            );
            if !ticket.current() {
                return Err(ticket.error());
            }
            let source = field.original().to_owned();
            let mut session = VoiceEditSession::start(source.clone(), None).map_err(invalid)?;
            let recording = if record {
                Some(start_recording(backend, &ticket).await?)
            } else {
                session.finish_dictation(String::new()).map_err(invalid)?;
                None
            };
            Ok::<_, BackendError>(Active {
                session,
                source,
                recording,
                committed: None,
                field: Some(field),
                selection: None,
            })
        });
        let result = tokio::select! {biased;_=operation.ticket.cancel.cancelled()=>return Err(text(operation.ticket.error())),result=job=>result.map_err(invalid).and_then(|result|result)};
        match result {
            Ok(active) => self.finish(operation, Some(active), None).map_err(text),
            Err(error) => self.finish(operation, None, Some(error)).map_err(text),
        }
    }
    pub async fn action(
        &self,
        backend: &Arc<OpenLessBackend>,
        command: &str,
        id: &str,
    ) -> Result<VoiceEditSnapshot, BackendError> {
        if command == "cancel_voice_edit_session" {
            return self
                .invalidate(Some(id), true)?
                .ok_or_else(|| invalid("Voice edit session is stale"));
        }
        if command == "start_voice_edit_instruction"
            && !backend.get_preferences().voice_edit_enabled
        {
            return Err(invalid("Voice edit is disabled"));
        }
        let (operation, mut active, work) = self.prepare(id, command)?;
        let ticket = operation.ticket.clone();
        let backend = backend.clone();
        self.run(operation, async move {
            let result = perform(&mut active, work, backend, &ticket).await;
            (active, result)
        })
        .await
    }
}
async fn start_recording(
    backend: Arc<OpenLessBackend>,
    ticket: &Ticket,
) -> Result<Arc<Recording>, BackendError> {
    let current = ticket.clone();
    tokio::spawn(async move {
        if !current.current() {
            return Err(current.error());
        }
        let id = backend
            .start_dictation_with_options(DictationStartOptions {
                insert_text: false,
                output_target: DictationOutputTarget::VoiceEdit,
                ..Default::default()
            })
            .await?;
        let recording = Recording::new(id, backend);
        if !current.current() {
            recording.cancel();
            return Err(current.error());
        }
        Ok(recording)
    })
    .await
    .map_err(invalid)?
}
async fn perform(
    active: &mut Active,
    work: Work,
    backend: Arc<OpenLessBackend>,
    ticket: &Ticket,
) -> Result<(), BackendError> {
    match work {
        Work::Finalize(recording) => match backend.stop_dictation_session(recording.id).await {
            Ok(result) => {
                let draft = if result.polished_text.trim().is_empty() {
                    result.raw_text
                } else {
                    result.polished_text
                };
                active.session.finish_dictation(draft).map_err(invalid)?;
            }
            Err(error) => {
                recording.cancel();
                let _ = active.session.cancel();
                return Err(error);
            }
        },
        Work::Start => match start_recording(backend, ticket).await {
            Ok(recording) => active.recording = Some(recording),
            Err(error) => {
                let _ = active.session.recover_instruction();
                return Err(error);
            }
        },
        Work::Instruction(recording) => {
            if let Err(error) = apply_instruction(active, &backend, recording.id).await {
                recording.cancel();
                let _ = active.session.recover_instruction();
                return Err(invalid(error));
            }
        }
        Work::Undo(expected) => {
            let field = active
                .field
                .clone()
                .ok_or_else(|| invalid("Undo requires a full-field target"))?;
            let claim = ticket.claim();
            let result =
                tokio::task::spawn_blocking(move || field.revert_guarded(&expected, claim))
                    .await
                    .unwrap_or_else(|_| Err(unknown()));
            if result.is_ok()
                || result
                    .as_ref()
                    .is_err_and(|e| e.code == BackendErrorCode::OutcomeUnknown)
            {
                active.field = None;
                active.committed = None;
            }
            result?;
        }
        Work::Commit(text) => {
            if text != active.source {
                let committed = text.clone();
                let claim = ticket.claim();
                let result = if let Some(field) = active.field.clone() {
                    let source = active.source.clone();
                    tokio::task::spawn_blocking(move || {
                        field.replace_guarded(&source, &text, claim)
                    })
                    .await
                    .unwrap_or_else(|_| Err(unknown()))
                } else if let Some(selection) = &active.selection {
                    selection
                        .runtime
                        .apply_guarded(selection.ticket, active.source.clone(), text, claim)
                        .await
                        .map(|_| ())
                } else {
                    Err(invalid("Voice edit target is unavailable"))
                };
                if let Err(error) = result {
                    failed_commit(&mut active.session, &error);
                    return Err(error);
                }
                active.committed = Some(committed);
            }
            active.session.complete_commit().map_err(invalid)?;
            if let Some(selection) = &active.selection {
                selection.cancel();
            }
        }
    }
    Ok(())
}
async fn apply_instruction(
    active: &mut Active,
    backend: &OpenLessBackend,
    recording: SessionId,
) -> Result<(), String> {
    let result = backend
        .stop_dictation_session(recording)
        .await
        .map_err(text)?;
    let raw = result.raw_text;
    if raw.trim().is_empty() {
        return Err("The voice instruction is empty".into());
    }
    let polished = if result.polished_text.trim().is_empty() {
        raw.clone()
    } else {
        result.polished_text
    };
    let snapshot = active.session.snapshot();
    let context = snapshot.context.ok_or("Voice edit draft is missing")?;
    let plan = backend
        .services()
        .selection_voice
        .voice_edit_plan(VoiceEditPlanRequest {
            session_id: snapshot.session_id,
            field_context: context.field_text,
            draft: context.preview,
            instruction_raw: raw.clone(),
            instruction_polished: polished,
        })
        .await
        .map_err(text)?;
    active
        .session
        .apply_instruction(raw, plan.instruction_polished, plan.plan)
        .map_err(text)
}
pub fn terminal(phase: VoiceEditPhase) -> bool {
    matches!(
        phase,
        VoiceEditPhase::Completed | VoiceEditPhase::Cancelled | VoiceEditPhase::OutcomeUnknown
    )
}
fn invalid(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidState, error.to_string())
}
fn busy() -> BackendError {
    BackendError::new(BackendErrorCode::Busy, "Voice edit is busy")
}
fn unknown() -> BackendError {
    BackendError::new(
        BackendErrorCode::OutcomeUnknown,
        "Native write result is unknown; inspect the original field",
    )
}
fn failed_commit(session: &mut VoiceEditSession, error: &BackendError) {
    if error.code == BackendErrorCode::OutcomeUnknown {
        let _ = session.mark_commit_outcome_unknown();
    } else {
        let _ = session.recover_commit();
    }
}
fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}
#[cfg(test)]
mod tests;
