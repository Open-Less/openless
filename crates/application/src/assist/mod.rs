mod conversation;
mod search;
mod selection;
use crate::document::Grant;
use conversation::Dialogue;
use selection::BoundSelection;

use crate::{
    Core, Job, ResultOf, dictation::Input as Speech, facade::*, history::Entry, operations::Inbox,
};
use OperationError::{Assist as Fault, Document, InvalidInput};
use openless_assist_contract::*;
use openless_dictation_contract::{DeliveryOutcome, DictationCommand, HostError, TranscriptUpdate};
use openless_domain_assist::{Actions, Conversation, PermissionMode, Selection};
use openless_history_contract::RecordSource;
use openless_lifecycle_contract::{Window, WindowAction};
use openless_providers_contract::{ProviderContent, ProviderWork};
use std::sync::Arc;

pub(crate) enum Input {
    Command(AssistCommand),
    Listen(SessionId, VoiceTask),
    Abort(SessionId),
    Dismiss(crate::operations::Dismiss),
    Voice(SessionId, VoiceTask, Vec<TranscriptUpdate>, Box<Entry>),
}
struct Assistant<'a> {
    core: &'a Arc<Core>,
    actions: Actions<'a>,
    selection: Option<BoundSelection>,
    conversation: Option<Dialogue>,
    voice: Vec<TranscriptUpdate>,
    voice_context: Option<(String, Grant)>,
}
impl Core {
    pub(crate) async fn dismiss_ask(&self, job: &Job) -> ResultOf {
        if let Some(target) = job.dismiss {
            if let Some(capture) = target.capture
                && self.events.read(
                    |s| matches!(s.assist,AssistState::Listening{session,..} if session==capture),
                )
            {
                self.speech.send(job, Speech::DismissAsk(capture)).await?;
            }
            self.assist.send(job, Input::Dismiss(target)).await?;
        }
        Ok(())
    }
    pub async fn assistance(&self, job: &Job, command: AssistCommand) -> ResultOf {
        if job.dismiss.is_some() {
            return self.dismiss_ask(job).await;
        }
        match command {
            AssistCommand::StartVoice(task) => {
                self.speech.send(job, Speech::StartVoice(task)).await
            }
            AssistCommand::StopVoice(session) => {
                self.speech.send(job, Speech::StopVoice(session)).await
            }
            AssistCommand::Cancel(id)
                if self.events.read(
                    |s| matches!(s.assist,AssistState::Listening{session,..} if session==id),
                ) =>
            {
                self.speech
                    .send(job, Speech::Command(DictationCommand::Cancel(id)))
                    .await
            }
            other => {
                if let AssistCommand::Cancel(id) = other
                    && let Some((session, active)) = &*self.assist_work.lock().unwrap()
                    && id == *session
                {
                    active.cancel();
                }
                self.assist.send(job, Input::Command(other)).await
            }
        }
    }
    pub async fn assist_loop(self: Arc<Self>, mut commands: Inbox<Input>) {
        let p = &self.ports.assistance;
        let mut controller = Assistant {
            core: &self,
            actions: Actions::new(PermissionMode::Default, &*p.health, &*p.execution),
            selection: None,
            conversation: None,
            voice: vec![],
            voice_context: None,
        };
        let mut shutdown = self.shutdown.subscribe();
        let mut revoked = self.document_lost.subscribe();
        let mut cursor = self.cursor_lost.subscribe();
        let mut scopes = self.document_targets.changed.subscribe();
        loop {
            let request = tokio::select! {
                biased;
                _ = async { let _ = shutdown.wait_for(|v| *v).await; } => break,
                _ = async {tokio::select!{_=scopes.changed()=>{},_=cursor.changed()=>{}}} => {
                    if controller.voice_context.as_ref().is_some_and(|(_,g)|g.expired()) {
                        controller.voice_context=None;
                    }
                    if let Some(dialogue)=&mut controller.conversation && dialogue.grant.as_ref().is_some_and(Grant::expired){
                        dialogue.clear_context();
                    }
                    if controller.selection.as_ref().is_some_and(|s|s.grant.expired()) {
                        controller.close_pending_selection().await;
                    }
                    continue
                }
                _ = revoked.changed() => {
                    controller.revoke().await;
                    continue
                }
                next = commands.recv() => match next { Some(req) => req, None => break },
            };
            let finishing_voice = matches!(request.input, Input::Voice(..));
            let result = controller.run(&request.job, request.input).await;
            *self.assist_work.lock().unwrap() = None;
            if result.is_err()
                && self.events.read(|s| {
                    matches!(s.assist, AssistState::Working(_))
                        || finishing_voice && matches!(s.assist, AssistState::Listening { .. })
                })
            {
                let prior = controller
                    .selection
                    .as_ref()
                    .map(|s| s.selection.state())
                    .filter(|s| matches!(s, AssistState::Reviewing { .. }))
                    .or_else(|| controller.conversation.as_ref().map(Dialogue::state));
                controller.publish(prior.unwrap_or(AssistState::Idle));
                controller.voice_context = None;
            }
            let _ = request.result.send(result);
        }
    }
}
impl Assistant<'_> {
    async fn revoke(&mut self) {
        self.voice_context = None;
        if let Some(conversation) = &mut self.conversation {
            conversation.clear_context();
        }
        self.close_pending_selection().await;
    }
    async fn close_pending_selection(&mut self) {
        if self.selection.take().is_some() {
            self.voice.clear();
            self.publish(AssistState::Idle);
            let _ = self
                .core
                .window(Window::SelectionPreview, WindowAction::Hide)
                .await;
        }
    }
    fn publish(&self, state: AssistState) {
        self.core
            .events
            .change(Feature::Assist, |s| s.assist = state)
    }
    fn working(&self, session: SessionId, job: &Job) {
        *self.core.assist_work.lock().unwrap() = Some((session, job.clone()));
        self.publish(AssistState::Working(session));
    }
    async fn run(&mut self, job: &Job, input: Input) -> ResultOf {
        use AssistCommand::*;
        job.check()?;
        let state = self.core.events.read(|s| s.assist.clone());
        if let Input::Dismiss(target) = input {
            if self.conversation.as_ref().is_some_and(|dialogue|matches!(dialogue.state(),AssistState::Conversation{session,..} if session==target.session)){
                self.conversation=None;
            }
            if matches!(state,AssistState::Working(session)|AssistState::Conversation{session,..}|AssistState::Listening{session,task:VoiceTask::Ask{..}} if target.matches(session))
            {
                self.voice.clear();
                self.voice_context = None;
                self.publish(AssistState::Idle)
            }
            return Ok(());
        }
        if matches!(state, AssistState::AwaitingApproval(_))
            && !matches!(input, Input::Command(Confirm(_) | Reject(_)))
        {
            return Err(Fault(AssistError::Unauthorized));
        }
        if matches!(state, AssistState::Listening { .. })
            && !matches!(input, Input::Abort(_) | Input::Voice(..))
        {
            return Err(Fault(AssistError::Cancelled));
        }
        if matches!(
            input,
            Input::Command(
                Preview(_)
                    | EditPreview { .. }
                    | Apply { .. }
                    | ReviewVersion { .. }
                    | Restore { .. }
            ) | Input::Voice(_, VoiceTask::Selection, _, _)
        ) && let Some(selected) = &self.selection
            && selected.grant.check(self.core).await.is_err()
        {
            self.revoke().await;
            return Err(Document(HostError::PermissionDenied));
        }
        match input {
            Input::Dismiss(_) => unreachable!(),
            Input::Listen(id, task) => {
                if let VoiceTask::Ask { conversation, .. } = &task {
                    if let Some(prior)=conversation && !self.conversation.as_ref().is_some_and(|d|matches!(d.state(),AssistState::Conversation{session,..} if session==*prior)){
                        return Err(Fault(AssistError::Cancelled));
                    }
                    self.core
                        .jobs
                        .begin_ask(job, conversation.unwrap_or(id), Some(id))?;
                }
                self.selection = None;
                self.voice_context = None;
                if task == VoiceTask::Selection {
                    self.selection = Some(self.capture(id).await?);
                } else if matches!(
                    task,
                    VoiceTask::Ask {
                        conversation: None,
                        ..
                    }
                ) {
                    self.conversation = None;
                    self.voice_context = job.wait(self.context()).await?;
                }
                job.commit()?;
                self.voice.clear();
                self.publish(AssistState::Listening { session: id, task });
                Ok(())
            }
            Input::Abort(id) => {
                if !matches!(state,AssistState::Listening{session,..} if session==id) {
                    return Err(InvalidInput);
                }
                self.selection = None;
                self.voice_context = None;
                if self.core.jobs.closed_ask(id) {
                    self.conversation = None;
                }
                self.publish(
                    self.conversation
                        .as_ref()
                        .map_or(AssistState::Idle, Dialogue::state),
                );
                Ok(())
            }
            Input::Voice(id, task, voice, entry) => {
                if !matches!(state,AssistState::Listening{session,task:ref t} if session==id && *t==task)
                {
                    return Err(InvalidInput);
                }
                self.voice = voice;
                match task {
                    VoiceTask::Computer { server, tool } => {
                        let text = self.voice.first().ok_or(InvalidInput)?.text.clone();
                        if text.trim().is_empty() {
                            return Err(InvalidInput);
                        }
                        self.working(id, job);
                        job.commit()?;
                        let result = self
                            .actions
                            .propose(
                                job.id,
                                Action::Computer {
                                    server,
                                    tool,
                                    arguments: vec![("instruction".into(), text)],
                                },
                            )
                            .await;
                        self.publish(self.actions.state());
                        self.core.usage(entry.usage).await?;
                        result.map_err(Fault)
                    }
                    VoiceTask::Selection => {
                        let selected = self.selection.take().ok_or(InvalidInput)?;
                        let task = selected
                            .selection
                            .automatic(&self.voice.first().ok_or(InvalidInput)?.text)
                            .map_err(Fault)?;
                        self.preview(job, selected, task, *entry).await
                    }
                    VoiceTask::Ask {
                        conversation,
                        attachments,
                        allow_web_fallback,
                    } => {
                        self.ask(
                            job,
                            Ask {
                                conversation,
                                prompt: Prompt::Voice(id),
                                attachments,
                                allow_web_fallback,
                            },
                            *entry,
                        )
                        .await
                    }
                }
            }
            Input::Command(c) => match c {
                StartVoice(_) | StopVoice(_) => Err(InvalidInput),
                Preview(task) => {
                    let selected = if matches!(state, AssistState::Reviewing { .. }) {
                        self.selection
                            .as_ref()
                            .ok_or(InvalidInput)?
                            .draft()
                            .map_err(Fault)?
                    } else {
                        self.capture(SessionId(self.core.id().0)).await?
                    };
                    let source = if matches!(task, SelectionTask::Polish) {
                        RecordSource::SelectionPolish
                    } else {
                        RecordSource::VoiceEdit
                    };
                    let entry = selected.grant.stage(job, self.core.entry(source)).await?;
                    self.preview(job, selected, task, entry).await
                }
                EditPreview {
                    session,
                    revision,
                    text,
                } => {
                    let selected = self
                        .selection
                        .as_mut()
                        .ok_or(Fault(AssistError::Cancelled))?;
                    job.commit()?;
                    selected
                        .selection
                        .edit_preview(session, revision, text)
                        .map_err(Fault)?;
                    let updated = selected.selection.state();
                    self.publish(updated);
                    Ok(())
                }
                ReviewVersion {
                    session,
                    revision,
                    redo,
                } => {
                    if !matches!(state,AssistState::Reviewing{session:id,..} if session==id) {
                        return Err(Fault(AssistError::Cancelled));
                    }
                    let selection = self
                        .selection
                        .as_mut()
                        .ok_or(Fault(AssistError::Cancelled))?;
                    selection
                        .selection
                        .review_version(session, revision, redo)
                        .map_err(Fault)?;
                    let state = selection.selection.state();
                    self.publish(state);
                    Ok(())
                }
                Apply { .. } if matches!(state, AssistState::Reviewing { .. }) => {
                    self.mutate(job, c).await
                }
                Restore { .. } if matches!(state, AssistState::Applied { .. }) => {
                    self.mutate(job, c).await
                }
                Apply { .. } | Restore { .. } => Err(Document(HostError::StaleReceipt)),
                Ask { .. } => {
                    self.selection = None;
                    let entry = job.wait(self.core.entry(RecordSource::Qa)).await??;
                    self.ask(job, c, entry).await
                }
                Cancel(id) => {
                    if matches!(state,AssistState::Conversation{session,..} if session==id) {
                        self.conversation = None;
                    } else if let Some(selection) = &mut self.selection {
                        selection.selection.cancel(id).map_err(Fault)?;
                        self.selection = None;
                        let _ = self
                            .core
                            .window(Window::SelectionPreview, WindowAction::Hide)
                            .await;
                    } else if !matches!(state, AssistState::Idle) {
                        return Err(Fault(AssistError::Cancelled));
                    }
                    self.voice.clear();
                    self.publish(AssistState::Idle);
                    Ok(())
                }
                Propose(_) | Confirm(_) | Reject(_) => {
                    self.selection = None;
                    job.commit()?;
                    let outcome = match c {
                        Propose(action) => self.actions.propose(job.id, action).await,
                        Confirm(id) => self.actions.confirm(id).await,
                        Reject(id) => self.actions.reject(id),
                        _ => unreachable!(),
                    };
                    self.publish(self.actions.state());
                    outcome.map_err(Fault)
                }
            },
        }
    }
}
