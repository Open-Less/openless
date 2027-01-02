//! Operations are independent of the caller's result receiver. Cancel can win
//! while waiting for input or a provider, never halfway through a durable write.
use crate::facade::{
    assist::AssistCommand,
    dictation::DictationCommand,
    lifecycle::{CliIntent, LifecycleCommand, LifecycleState},
};
use crate::{Core, Outcome, ResultOf, facade::*};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Active,
    Cancelled,
    Committing,
}
#[derive(Clone)]
pub(super) struct Job {
    pub id: OperationId,
    phase: watch::Sender<Phase>,
    playback: bool,
    request: Option<RequestId>,
    asks: bool,
    pub(super) dismiss: Option<Dismiss>,
    followup: Option<SessionId>,
    closing: Option<SessionId>,
}
impl Job {
    pub fn new(id: OperationId) -> Self {
        Self {
            id,
            phase: watch::channel(Phase::Active).0,
            playback: false,
            request: None,
            asks: false,
            dismiss: None,
            followup: None,
            closing: None,
        }
    }
    pub fn check(&self) -> ResultOf {
        if *self.phase.borrow() == Phase::Cancelled {
            Err(OperationError::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn commit(&self) -> ResultOf {
        self.phase.send_if_modified(|p| {
            if *p == Phase::Active {
                *p = Phase::Committing;
                true
            } else {
                false
            }
        });
        self.check()
    }
    pub fn cancel(&self) -> bool {
        self.phase.send_if_modified(|p| {
            if *p == Phase::Active {
                *p = Phase::Cancelled;
                true
            } else {
                false
            }
        })
    }
    pub async fn cancelled(&self) {
        let mut phase = self.phase.subscribe();
        let _ = phase.wait_for(|p| *p == Phase::Cancelled).await;
    }
    pub async fn wait<T>(&self, work: impl Future<Output = T>) -> ResultOf<T> {
        tokio::select! {biased; _=self.cancelled()=>Err(OperationError::Cancelled), v=work=>Ok(v)}
    }
}

mod ask;
pub(super) use ask::Dismiss;
#[derive(Default)]
struct Active {
    turn: Option<ask::Turn>,
    requests: HashSet<RequestId>,
    finished: VecDeque<RequestId>,
    jobs: HashMap<OperationId, Job>,
    closed: bool,
}
#[derive(Default)]
pub(super) struct Registry(Mutex<Active>, tokio::sync::Notify);
impl Registry {
    fn register(
        &self,
        request: Option<RequestId>,
        job: &mut Job,
        command: &Command,
    ) -> Result<(), CommandError> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err(CommandError::Unavailable);
        }
        if request.is_some_and(|r| !state.requests.insert(r)) {
            return Err(CommandError::InvalidRequest);
        }
        state.bind_ask(job, command);
        // Cancellation must cover work accepted before a mailbox task starts.
        if let Some(id) = job.closing {
            for active in state.jobs.values().filter(|j| j.followup == Some(id)) {
                active.cancel();
            }
        }
        if let Some(id) = job.followup
            && state.jobs.values().any(|j| j.closing == Some(id))
        {
            job.cancel();
        }
        state.jobs.insert(job.id, job.clone());
        Ok(())
    }
    fn finish(&self, request: Option<RequestId>, job: OperationId) {
        let mut state = self.0.lock().unwrap();
        state.jobs.remove(&job);
        if state.closed {
            self.1.notify_one()
        }
        if let Some(request) = request {
            state.finished.push_back(request);
            if state.finished.len() > 4096 {
                let old = state.finished.pop_front().unwrap();
                state.requests.remove(&old);
            }
        }
    }
    pub fn cancel(&self, id: OperationId) -> bool {
        self.0
            .lock()
            .unwrap()
            .jobs
            .get(&id)
            .is_some_and(Job::cancel)
    }
    pub async fn drain(&self, except: OperationId) {
        while self.0.lock().unwrap().jobs.keys().any(|id| *id != except) {
            self.1.notified().await;
        }
    }
    pub fn cancel_playback(&self, id: OperationId) {
        if let Some(job) = self.0.lock().unwrap().jobs.get(&id)
            && job.playback
        {
            job.cancel();
        }
    }
    pub fn cancel_all(&self) {
        let mut state = self.0.lock().unwrap();
        state.closed = true;
        for job in state.jobs.values() {
            job.cancel();
        }
    }
}

pub(super) struct Request<C> {
    pub job: Job,
    pub input: C,
    pub result: oneshot::Sender<ResultOf>,
}
pub(super) type Inbox<C> = mpsc::Receiver<Request<C>>;
pub(super) struct Mailbox<C>(mpsc::Sender<Request<C>>);
impl<C> Mailbox<C> {
    pub fn channel() -> (Self, Inbox<C>) {
        let (tx, rx) = mpsc::channel(64);
        (Self(tx), rx)
    }
    pub async fn send(&self, job: &Job, input: C) -> ResultOf {
        job.check()?;
        let (result, reply) = oneshot::channel();
        self.0
            .send(Request {
                job: job.clone(),
                input,
                result,
            })
            .await
            .map_err(|_| OperationError::Unavailable)?;
        reply.await.map_err(|_| OperationError::Unavailable)?
    }
}

impl Core {
    pub fn gate(&self, command: &Command) -> Result<(), CommandError> {
        self.events.read(|s| match &s.lifecycle {
            LifecycleState::Running { .. } => Ok(()),
            LifecycleState::MigrationFailed(_)
                if matches!(
                    command,
                    Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit))
                ) =>
            {
                Ok(())
            }
            LifecycleState::AwaitingPermissions(_) => match command {
                Command::Dictation(
                    DictationCommand::Start { .. }
                    | DictationCommand::StartNote
                    | DictationCommand::MonitorMicrophone
                    | DictationCommand::SetVoiceActivation(true)
                    | DictationCommand::SetStandby(true),
                )
                | Command::Lifecycle(LifecycleCommand::Dispatch(
                    CliIntent::StartDictation | CliIntent::ToggleDictation | CliIntent::ToggleQa,
                ))
                | Command::Assist(
                    AssistCommand::StartVoice(_)
                    | AssistCommand::Preview(_)
                    | AssistCommand::EditPreview { .. }
                    | AssistCommand::ReviewVersion { .. }
                    | AssistCommand::Apply { .. }
                    | AssistCommand::Restore { .. },
                )
                | Command::GenerateRemotePin
                | Command::Remote(
                    remote::RemoteCommand::EnablePairing { .. }
                    | remote::RemoteCommand::BeginPairing(_)
                    | remote::RemoteCommand::Restart
                    | remote::RemoteCommand::Configure(remote::RemoteConfig {
                        enabled: true, ..
                    }),
                ) => Err(CommandError::PermissionDenied),
                _ => Ok(()),
            },
            _ => Err(CommandError::Unavailable),
        })
    }
    pub fn enqueue(
        self: &Arc<Self>,
        request: Option<RequestId>,
        command: Command,
    ) -> Result<AcceptedOperation, CommandError> {
        let id = self.id();
        let mut job = Job::new(id);
        job.request = request;

        job.playback = matches!(
            command,
            Command::History(
                history::HistoryCommand::Play(_) | history::HistoryCommand::PlayFrom { .. }
            )
        );
        self.jobs.register(request, &mut job, &command)?;
        let (sender, result) = oneshot::channel();
        let core = self.clone();
        (self.options.spawn)(Box::pin(async move {
            let outcome = core.execute(&job, command).await;
            core.jobs.finish(request, id);
            core.events.emit(match &outcome {
                Ok(_) => EventPayload::OperationCompleted(id),
                Err(error) => EventPayload::OperationFailed {
                    operation: id,
                    error: *error,
                },
            });
            let _ = sender.send(outcome);
        }));
        Ok(AcceptedOperation {
            id,
            result: Box::pin(async move { result.await.map_err(|_| OperationError::Unavailable)? }),
        })
    }
    async fn execute(self: &Arc<Self>, job: &Job, command: Command) -> Outcome {
        use Command::*;
        job.check()?;
        match command {
            CancelAsk(_) => self.dismiss_ask(job).await?,
            Cancel(target) => {
                if job.id == target || !self.jobs.cancel(target) {
                    return Err(OperationError::InvalidInput);
                }
            }
            ChannelDraft {
                action,
                expected_revision,
                channel,
                secret,
            } => {
                return self
                    .draft(job, action, expected_revision, channel, secret)
                    .await;
            }
            CopyUnsaved { session, original } => self.copy_unsaved(job, session, original).await?,
            ConfigureSearch {
                expected_revision,
                settings,
                secret,
            } => {
                self.configure_search(job, expected_revision, settings, secret)
                    .await?
            }
            Lifecycle(lifecycle::LifecycleCommand::Diagnose(q)) => {
                return self.diagnose(job, q).await;
            }
            StoreCredential { purpose, input } => {
                use openless_credentials_contract::SecretPurpose::*;
                job.commit()?;
                let vault = &self.ports.storage.credentials;
                let key = if matches!(purpose, Provider(_) | SyncAccount | SearchProvider) {
                    vault.stage(purpose, input).await
                } else {
                    vault.store(purpose, input).await
                }
                .map_err(OperationError::Credentials)?;
                self.changed(Feature::Providers);
                return Ok(OperationOutput::Credential(key));
            }
            RemoveCredential(reference) => {
                job.commit()?;
                self.ports
                    .storage
                    .credentials
                    .remove(reference)
                    .await
                    .map_err(OperationError::Credentials)?;
                self.changed(Feature::Providers);
            }
            Lifecycle(c) => self.lifecycle(job, c).await?,
            Dictation(c) => self.dictation(job, c).await?,
            Providers(c) => return self.providers(job, c).await,
            Knowledge(c) => return self.knowledge(job, c).await,
            History(c) => return self.history(job, c).await,
            Assist(c) => self.assistance(job, c).await?,
            GenerateRemotePin => return self.generate_pin(job).await,
            Remote(c) => self.remote.send(job, c).await?,
            Sync(c) => return self.sync(job, c).await,
            Marketplace(c) => return self.marketplace(job, c).await,
        }
        Ok(OperationOutput::Completed)
    }
}
