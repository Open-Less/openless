//! A single actor owns the microphone, gesture state and dictation engine.
//! Recognition advances alongside capture. Each stop receipt resolves only
//! after the final segment and any delivery have been accounted for.
mod capture;
mod keys;
mod live;
mod materials;
mod pipeline;
mod processing;
mod standby;
use crate::{
    Core, Job, ResultOf, assist,
    facade::*,
    history::Entry,
    next,
    operations::{Inbox, Request},
    providers::Reply,
};
use OperationError::{Audio, InvalidInput};
use openless_assist_contract::VoiceTask;
use openless_dictation_contract::*;
use openless_domain_dictation::{Destination, Engine, Error, Flush, GestureRecognizer, Settings};
use openless_domain_knowledge::{active_terms, correct, route_for};
use openless_history_contract::RecordSource;
use openless_knowledge_contract::KnowledgeState;
use openless_lifecycle_contract::{
    HotkeyAction, Notification, Preferences, TrayState, Window, WindowAction,
};
use openless_providers_contract::{
    ProviderConfiguration, ProviderError, ProviderWork, RecognitionAudio, TextStatus, TextUpdate,
};
use openless_remote_contract::RemoteSession;
use openless_values::AudioFrame;
use std::{future::pending, sync::Arc};
use tokio::sync::oneshot;

pub(crate) enum Input {
    RetryHotkeys,
    WakeModelReady,
    Command(DictationCommand),
    StartVoice(VoiceTask),
    StopVoice(SessionId),
    DismissAsk(SessionId),
    RemoteStart(RemoteSession),
    RemoteAudio(RemoteSession, AudioFrame),
    RemoteEnd(RemoteSession),
    RemoteAbort(RemoteSession),
}
enum Purpose {
    Deliver,
    Note,
    Remote(RemoteSession),
    Assist(VoiceTask),
}
impl Purpose {
    fn delivery(&self) -> bool {
        matches!(self, Self::Deliver | Self::Remote(_))
    }
}
struct Session {
    id: SessionId,
    purpose: Purpose,
    owner: Option<HotkeyAction>,
    binding: Option<crate::document::Grant>,
    ambient: Option<crate::document::Grant>,
    overlapping: bool,
    blocked_by: Option<OperationError>,
    materials: Option<materials::Captured>,
    received_copy: bool,
    shared_copy: bool,
    target: DictationTarget,
    entry: Entry,
    library: KnowledgeState,
    configuration: Arc<ProviderConfiguration>,
    live_route: bool,
    language: Option<LanguageTag>,
    rendered: u64,
    voice: Option<openless_domain_dictation::VoiceCommands>,
    deadline: Option<MonotonicTick>,
}
impl Session {
    fn omni(&self) -> bool {
        self.purpose.delivery()
            && self.configuration.pipeline == openless_providers_contract::Pipeline::Multimodal
    }
}
struct Inference {
    recognition: bool,
    content_grant: Option<crate::document::Grant>,
    sequence: SequenceNo,
    future: BoxFuture<'static, Result<Reply, ProviderError>>,
}
struct Stop {
    job: Job,
    result: Option<oneshot::Sender<ResultOf>>,
}
struct Processor {
    core: Arc<Core>,
    engine: Engine,
    settings: Option<Preferences>,
    session: Option<Session>,
    inference: Option<Inference>,
    live: Option<live::Live>,
    stopping: Option<Stop>,
    recover_by: Option<MonotonicTick>,
}
struct Speech {
    core: Arc<Core>,
    active: Processor,
    earlier: std::collections::VecDeque<Processor>,
    source: Option<SessionId>,
    indicators: bool,
    host_capture: Option<(SessionId, bool)>,
    suspended: bool,
    paused: bool,
    idle: standby::Idle,
    copies: Option<materials::Copies>,
    mic: Option<BoxStream<'static, Result<AudioFrame, AudioError>>>,
    reference: Option<BoxStream<'static, Result<AudioFrame, AudioError>>>,
    keys: Option<BoxStream<'static, Result<KeyEvent, HostError>>>,
    bindings: Vec<(HotkeyAction, Gesture, GestureRecognizer)>,
}
fn error(e: Error) -> OperationError {
    match e {
        Error::Audio(e) => Audio(e),
        Error::Provider(ProviderError::Cancelled) => OperationError::Cancelled,
        Error::Provider(e) => OperationError::Provider(e),
        Error::NoSpeech
        | Error::InvalidSettings
        | Error::MissingStyle
        | Error::InvalidContinuation
        | Error::Stale
        | Error::InvalidTransition => InvalidInput,
    }
}
fn settings(p: &Preferences) -> Settings {
    let c = &p.capture;
    Settings {
        shortcut: None,
        dsp: c.dsp.clone(),
        polish_skip_chars: c.polish_skip_chars,
        working_languages: c.working_languages.clone(),
        language: c.language.clone(),
        silence_ms: c.silence_ms,
        segment_seconds: c.segment_seconds,
        stable_transcription: c.stable_transcription,
        echo_cancellation: c.echo_cancellation,
        noise_reduction: c.noise_reduction,
        script: c.script,
        quick_translate: p.translation_language.clone().zip(c.quick_translate_taps),
        ..Default::default()
    }
}
pub(super) fn validate(p: &Preferences) -> ResultOf {
    Engine::new(settings(p)).map_err(error)?;
    openless_domain_dictation::VoiceCommands::new(
        p.capture.wake_phrase.as_deref(),
        p.capture.finish_phrase.as_deref(),
    )
    .map_err(error)?;
    if p.capture.voice_timeout_seconds == Some(0)
        || p.capture
            .working_languages
            .iter()
            .any(|tag| tag.0.trim().is_empty() || tag.0.contains(char::is_control))
    {
        return Err(InvalidInput);
    }
    for (_, key) in &p.capture.shortcuts {
        GestureRecognizer::new(key.clone()).map_err(error)?;
    }
    Ok(())
}
async fn poll<T>(source: &mut Option<BoxStream<'static, T>>) -> Option<T> {
    match source {
        Some(s) => next(s).await,
        None => pending().await,
    }
}
async fn cancelled(stop: &Option<Stop>) {
    if let Some(s) = stop {
        s.job.cancelled().await
    } else {
        pending().await
    }
}
async fn room(session: &mut Option<Session>) {
    if let Some(s) = session {
        s.entry.room().await
    } else {
        pending().await
    }
}
async fn complete(pending_work: &mut Option<Inference>) -> Result<Reply, ProviderError> {
    if let Some(v) = pending_work {
        v.future.as_mut().await
    } else {
        pending().await
    }
}
impl Core {
    pub async fn dictation(&self, job: &Job, command: DictationCommand) -> ResultOf {
        match command {
            DictationCommand::MonitorMicrophone => {
                let mut revoked = self.capture_lost.subscribe();
                let p = self
                    .preferences
                    .borrow()
                    .clone()
                    .ok_or(Audio(AudioError::PermissionDenied))?;
                self.ports
                    .dictation
                    .microphone
                    .select(p.capture.microphone.as_deref())
                    .map_err(Audio)?;
                let mut meter = self.ports.dictation.microphone.meter();

                while let Some(level) = tokio::select! {
                    biased;
                    _ = revoked.changed() => return Err(Audio(AudioError::PermissionDenied)),
                    level = job.wait(next(&mut meter)) => level?,
                } {
                    self.events.emit(EventPayload::MicrophoneLevel {
                        operation: job.id,
                        per_mille: level.map_err(Audio)?.min(1000),
                    });
                }
                Ok(())
            }
            DictationCommand::SetShortcut(shortcut) => {
                self.capture_settings(job, |p| {
                    crate::lifecycle::shortcut(p, HotkeyAction::Dictation, shortcut)
                })
                .await
            }
            DictationCommand::SetVoiceActivation(enabled) => {
                self.capture_settings(job, |p| p.voice_activation = enabled)
                    .await
            }
            DictationCommand::Start {
                activation: Activation::Remote,
                ..
            } => Err(InvalidInput),
            other => self.speech.send(job, Input::Command(other)).await,
        }
    }
    pub async fn speech_loop(self: Arc<Self>, mut inbox: Inbox<Input>) {
        let mut actor = Speech {
            core: self.clone(),
            active: Processor::new(
                self.clone(),
                Engine::new(Settings::default()).expect("valid defaults"),
            ),
            earlier: Default::default(),
            mic: None,
            copies: None,
            source: None,
            indicators: false,
            host_capture: None,
            suspended: false,
            paused: false,
            idle: Default::default(),
            reference: None,
            keys: None,
            bindings: vec![],
        };
        let mut preferences = self.preferences.subscribe();
        preferences.mark_changed();
        let mut shutdown = self.shutdown.subscribe();
        let mut revoked = self.capture_lost.subscribe();
        let mut document = self.document_lost.subscribe();
        let mut scopes = self.document_targets.changed.subscribe();
        let mut references = self.references_lost.subscribe();
        let mut draining = false;

        loop {
            if !preferences.has_changed().unwrap_or(false) {
                actor.arm();
            }
            let committed = actor.active.session.is_some() && actor.active.engine.committed();
            if draining && !committed {
                break;
            }
            let recovery_deadline = actor.active.recover_by;
            let recovery = async {
                if let Some(at) = recovery_deadline {
                    self.ports.lifecycle.clock.sleep_until(at).await
                } else {
                    pending().await
                }
            };
            let deadline = actor.active.session.as_ref().and_then(|s| s.deadline);
            let timeout = async {
                if let Some(at) = deadline {
                    self.ports.lifecycle.clock.sleep_until(at).await
                } else {
                    pending().await
                }
            };
            let action = tokio::select! {
                biased;
                _ = revoked.changed() => {
                    actor.discard_pending(Audio(AudioError::PermissionDenied)).await;
                    if committed {
                        actor.active.retire_edits();
                        continue;
                    }
                    actor.revoke_capture().await
                }
                _ = scopes.changed() => {
                    actor.retire_scoped_references();
                    continue
                }
                _ = references.changed() => {
                    actor.discard_references();
                    continue
                }
                _ = document.changed() => {
                    actor.discard_references();
                    if !actor.active.session.as_ref().is_some_and(Session::selection) { continue }
                    Err(OperationError::Document(HostError::PermissionDenied))
                }
                () = timeout => {
                    let s = actor.active.session.as_mut().expect("active timeout");
                    s.deadline = None;
                    actor.active.engine.command(DictationCommand::Stop(s.id)).map_err(error)
                }
                () = recovery => Err(OperationError::Provider(ProviderError::Timeout)),
                () = async { let _ = shutdown.wait_for(|v| *v).await; }, if !draining => {
                    actor.mic=None;
                    actor.reference=None;
                    actor.end_capture().await;
                    self.ports.dictation.hotkeys.recording(false);
                    actor.recover_parked().await;
                    if committed {
                        draining = true;
                        actor.active.retire_edits();
                        continue;
                    }
                    actor.active.resolve(Err(OperationError::Cancelled));
                    break
                }
                event = preferences.changed() => {
                    if event.is_err() { break }
                    if committed { continue }
                    actor.configure()
                }
                event = poll(&mut actor.reference) => {
                    match event {
                        Some(Ok(frame)) => actor.active.engine.reference(actor.source.unwrap(),frame).map_err(error),
                        _ => {
                            actor.reference = None;
                            Ok(())
                        }
                    }
                }
                event = poll(&mut actor.keys) => {
                    match event {
                        Some(Ok(event)) => {
                            let active = actor.active.session.is_some();
                            match actor.key(event).await {
                                Err(error) if active => {
                                    self.events.emit(EventPayload::OperationFailed { operation: self.id(), error });
                                    Ok(())
                                },
                                result=>result,
                            }
                        },
                        other => {
                            actor.keys = None;
                            if let Some(Err(error)) = other { self.hotkey_error(error).await }
                            Ok(())
                        }
                    }
                }
                copy = poll(&mut actor.copies) => {
                    actor.copied(copy).await;
                    continue
                }
                request = inbox.recv() => {
                    let Some(request) = request else { break };
                    actor.command(request).await;
                    continue;
                }
                (index,signal) = processing::next_pending(&mut actor.earlier) => {
                    actor.resume(index,signal).await;
                    // Recheck queued cancellation and permission changes
                    // before committing a newly unblocked foreground stop.
                    continue;
                }
                () = std::future::ready(()), if actor.earlier.is_empty() && actor.active.ready_to_finish() => Ok(()),
                _ = room(&mut actor.active.session) => Ok(()),
                response = actor.idle.poll() => actor.detected(response).await,
                reply = complete(&mut actor.active.inference) => actor.active.complete(reply),
                () = cancelled(&actor.active.stopping) => Err(OperationError::Cancelled),
                frame = poll(&mut actor.mic), if !actor.idle.busy() => {
                    let frame = frame.unwrap_or(Err(AudioError::Interrupted));
                    if actor.active.session.is_none() {
                        if let Err(fault) = frame.map_err(Audio).and_then(|f| actor.idle.frame(f)) {
                            actor.block_idle(fault);
                        }
                        continue;
                    }
                    let id = actor.source.unwrap();
                    match frame {
                        Ok(frame) => actor.audio(id, frame).await,
                        Err(e) => {
                            let _ = actor.active.engine.capture_failed(id, e);
                            Err(Audio(e))
                        }
                    }
                }
            };
            let result = match action {
                Ok(()) => actor.advance().await,
                Err(e) => Err(e),
            };
            if let Err(error) = result {
                actor.fail(error).await
            }
        }
    }
    fn destination(&self) -> Destination<'_> {
        let p = &self.ports.dictation;
        Destination {
            document: &*p.document,
            context: &*p.foreground,
            delivery: &*p.delivery,
            clipboard: &*p.clipboard,
        }
    }
}
impl Session {
    fn selection(&self) -> bool {
        matches!(self.purpose, Purpose::Assist(VoiceTask::Selection))
    }
}
impl Speech {
    async fn revoke_capture(&mut self) -> ResultOf {
        self.disarm();
        self.keys = None;
        self.active.settings = None;
        if self.active.session.is_some() {
            self.reset().await;
            self.active
                .resolve(Err(Audio(AudioError::PermissionDenied)));
        }
        self.configure()
    }
    async fn command(&mut self, request: Request<Input>) {
        let Request { job, input, result } = request;
        if let Err(error) = job.check() {
            let _ = result.send(Err(error));
            return;
        }
        let was_processing = self.active.stopping.is_some();
        let session = self.active.session.as_ref().map(|s| s.id);
        if let Err(error) = self.handle(&job, input).await {
            if session.is_none()
                || self.active.session.is_none()
                || matches!(self.active.engine.state(), DictationState::Idle)
            {
                self.reset().await;
            }
            let _ = result.send(Err(error));
            return;
        }
        let processing = matches!(
            self.active.engine.state(),
            DictationState::Processing { .. }
        );
        let deferred = !was_processing && processing;
        let mut result = Some(result);
        if deferred {
            self.active.stopping = Some(Stop {
                job: job.clone(),
                result: result.take(),
            })
        }
        let outcome = self.advance().await;
        if let Err(error) = outcome {
            self.fail(error).await
        }
        if let Some(reply) = result {
            let _ = reply.send(outcome);
        }
    }
    async fn handle(&mut self, job: &Job, input: Input) -> ResultOf {
        use DictationCommand::*;
        let remote = |s: &Session| {
            if let Purpose::Remote(source) = s.purpose {
                Some(source)
            } else {
                None
            }
        };
        match input {
            Input::WakeModelReady => {
                if matches!(self.idle, standby::Idle::Blocked(_)) {
                    self.idle = standby::Idle::Off;
                    self.arm();
                }
                Ok(())
            }
            Input::Command(SetStandby(enabled)) => {
                self.configure()?;
                self.pause(!enabled)
            }
            Input::RetryHotkeys => {
                if self.active.session.is_some() {
                    return Err(InvalidInput);
                }
                self.configure()?;
                self.listen(
                    &self
                        .active
                        .settings
                        .clone()
                        .ok_or(Audio(AudioError::PermissionDenied))?,
                )
            }
            Input::StartVoice(task) => self.start(job, Purpose::Assist(task), manual()).await,
            Input::Command(StartNote) => self.start(job, Purpose::Note, StartNote).await,
            Input::Command(cmd @ Start { .. }) => self.start(job, Purpose::Deliver, cmd).await,
            Input::RemoteStart(source) => {
                self.start(
                    job,
                    Purpose::Remote(source),
                    Start {
                        activation: Activation::Remote,
                        target: automatic(),
                    },
                )
                .await
            }
            Input::RemoteAudio(source, frame) => {
                let s = self
                    .active
                    .session
                    .as_ref()
                    .filter(|s| remote(s) == Some(source))
                    .ok_or(InvalidInput)?;
                self.audio(s.id, frame).await
            }
            Input::RemoteEnd(source) | Input::RemoteAbort(source) => {
                let s = self
                    .active
                    .session
                    .as_ref()
                    .filter(|s| remote(s) == Some(source))
                    .ok_or(InvalidInput)?;
                let cmd = if matches!(input, Input::RemoteEnd(_)) {
                    Stop(s.id)
                } else {
                    Cancel(s.id)
                };
                self.active.engine.command(cmd).map_err(error)
            }
            Input::DismissAsk(id) => {
                if self.active.session.as_ref().is_some_and(|s| {
                    s.id == id && matches!(s.purpose, Purpose::Assist(VoiceTask::Ask { .. }))
                }) {
                    self.active.engine.command(Cancel(id)).map_err(error)?;
                }
                Ok(())
            }
            Input::StopVoice(id) => {
                if !self
                    .active
                    .session
                    .as_ref()
                    .is_some_and(|s| s.id == id && matches!(s.purpose, Purpose::Assist(_)))
                {
                    return Err(InvalidInput);
                }
                if self.active.session.as_ref().is_some_and(Session::selection)
                    && !self.core.document_allowed().await
                {
                    let _ = self.active.engine.command(Cancel(id));
                    return Err(OperationError::Document(HostError::PermissionDenied));
                }
                self.active.engine.command(Stop(id)).map_err(error)
            }
            Input::Command(Cancel(id))
                if self
                    .earlier
                    .iter()
                    .any(|p| p.session.as_ref().is_some_and(|s| s.id == id)) =>
            {
                self.cancel_earlier(id).await
            }
            Input::Command(Cancel(id))
                if self.active.engine.committed()
                    && self.active.session.as_ref().is_some_and(|s| s.id == id) =>
            {
                self.active.retire_edits();
                Ok(())
            }
            Input::Command(Retarget { session, target }) => self.retarget(session, target),
            Input::Command(cmd) => self.active.engine.command(cmd).map_err(error),
        }
    }
    async fn advance(&mut self) -> ResultOf {
        if self.active.session.is_some()
            && matches!(self.active.engine.state(), DictationState::Idle)
        {
            self.reset().await;
            self.active.resolve(Err(OperationError::Cancelled));
            return Ok(());
        }
        self.input()?;
        let Some(session) = self.active.session.as_ref() else {
            return Ok(());
        };
        let id = session.id;
        let asking = matches!(session.purpose, Purpose::Assist(VoiceTask::Ask { .. }));
        let processing = matches!(
            self.active.engine.state(),
            DictationState::Processing { .. }
        );
        if processing {
            self.end_capture().await;
            if let Some(s) = self.active.session.as_mut() {
                s.deadline = None
            }
        }
        if processing && self.active.stopping.is_none() {
            self.active.stopping = Some(Stop {
                job: Job::new(self.core.id()),
                result: None,
            });
        }
        if processing
            && asking
            && let Some(stop) = &self.active.stopping
        {
            self.core.jobs.processing_voice(id, &stop.job);
            stop.job.check()?;
        }
        if processing
            && self
                .core
                .events
                .read(|s| !matches!(s.dictation, DictationState::Processing { .. }))
        {
            self.publish();
            let _ = self
                .core
                .ports
                .lifecycle
                .tray
                .set_state(TrayState::Processing)
                .await;
        }
        if self
            .active
            .drive(id, processing, self.earlier.is_empty())
            .await?
        {
            self.reset().await;
            self.active.resolve(Ok(()));
        }
        Ok(())
    }
    async fn fail(&mut self, error: OperationError) {
        if matches!(error, Audio(_)) {
            self.suspended = true;
        }
        let error = if self.active.session.is_some() && self.active.engine.committed() {
            self.active
                .recover_prefix(error)
                .await
                .err()
                .unwrap_or(error)
        } else {
            error
        };
        self.reset().await;
        self.active.resolve(Err(error));
    }
}
fn automatic() -> DictationTarget {
    DictationTarget {
        style: StyleTarget::Automatic,
        translate_to: None,
    }
}
fn manual() -> DictationCommand {
    DictationCommand::Start {
        activation: Activation::Manual,
        target: automatic(),
    }
}
