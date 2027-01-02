mod guide;
mod preferences;
mod settings;
pub(crate) use settings::shortcut;
mod updates;

use crate::{Core, CorePorts, Job, LaunchOptions, ResultOf, facade::*, next};
use OperationError::{InvalidInput, Platform as Host};
use openless_assist_contract::{AssistCommand, AssistState, VoiceTask};
use openless_dictation_contract::{
    Activation, DictationCommand, DictationState, DictationTarget, StyleTarget,
};
use openless_domain_lifecycle::*;
use openless_lifecycle_contract::*;
use openless_providers_contract::ProviderConfiguration;
use std::sync::Arc;

pub(super) struct Lifecycle {
    startup: StartupSnapshot,
    plan: Option<SettingsEffectPlan>,
    guide: Guide,
    guide_visible: bool,
    update: UpdateState,
    release: Option<(SignedUpdate, UpdateChannel)>,
    channels: ProviderConfiguration,
    hotkey_failed: bool,
}
pub(super) fn preference(error: PreferenceError) -> OperationError {
    match error {
        PreferenceError::Conflict { current } => OperationError::Conflict { current },
        PreferenceError::WriteFailed | PreferenceError::Unreadable => OperationError::Unavailable,
    }
}
impl Lifecycle {
    pub async fn load(p: &CorePorts, o: &LaunchOptions) -> ResultOf<Self> {
        let startup = StartupSnapshot::load(
            o.platform,
            o.defaults.clone(),
            &*p.storage.migration,
            &*p.storage.preferences,
            &*p.lifecycle.permissions,
            &*p.lifecycle.startup,
        )
        .await
        .map_err(|e| match e {
            StartupError::Migration(m) => OperationError::Migration(m),
            StartupError::Preferences(e) => preference(e),
            StartupError::Platform(e) => Host(e),
        })?;
        let saved = &startup.preferences.settings;
        let checkpoint = p
            .storage
            .preferences
            .guide_checkpoint()
            .await
            .map_err(preference)?;
        let guide = Guide::restore(saved.onboarding, &checkpoint).map_err(preference)?;
        let channels = p
            .storage
            .channels
            .load()
            .await
            .map_err(crate::providers::configuration)?;
        let mut life = Self {
            startup,
            guide,
            guide_visible: false,
            channels,
            plan: None,
            update: UpdateState::Idle,
            release: None,
            hotkey_failed: false,
        };
        life.open(o);
        Ok(life)
    }
    pub fn state(&self) -> LifecycleState {
        let mut state = self.startup.state();
        if let LifecycleState::Running {
            pending, update, ..
        } = &mut state
        {
            *pending = self.plan.as_ref().map(|p| Box::new(p.preview().clone()));
            *update = self.update.clone();
        }
        state
    }
    fn publish(&self, core: &Core) {
        let guide = self.guide_state(&core.options);
        let state = self.state();
        let preferences = if matches!(state, LifecycleState::Running { .. }) {
            Some(self.startup.preferences.settings.clone())
        } else {
            None
        };
        core.events.change(Feature::Lifecycle, |s| {
            if matches!(s.lifecycle, LifecycleState::ShuttingDown) {
                return;
            }
            s.lifecycle = state;
            s.guide = Some(guide);
            s.saved = Some(self.startup.preferences.clone());
        });
        if preferences.is_none()
            || matches!(
                self.startup.access.status(Permission::DocumentAccess),
                Some(
                    Ok(PermissionStatus::Denied
                        | PermissionStatus::Restricted
                        | PermissionStatus::PromptRequired)
                        | Err(_)
                )
            )
        {
            core.document_lost.send_replace(());
        }
        core.document_targets.refresh();
        if core.preferences.send_if_modified(|old| {
            if *core.shutdown.borrow() {
                return false;
            }
            if *old == preferences {
                return false;
            }
            if preferences.is_none() {
                core.capture_lost.send_replace(());
            }
            if let Some(prior) = old.as_ref() {
                let current = preferences.as_ref().map(|p| &p.capture);
                if prior.capture.insertion.cursor_context
                    && current.is_none_or(|c| !c.insertion.cursor_context)
                {
                    core.cursor_lost.send_replace(());
                }
                let vocabulary_lost = prior.capture.vocabulary_learning
                    && current.is_none_or(|c| !c.vocabulary_learning);
                let expression_lost = prior.capture.expression_learning_enabled
                    && current.is_none_or(|c| !c.expression_learning_enabled);
                if vocabulary_lost {
                    core.offers_lost.send_replace(());
                }
                if expression_lost {
                    core.expression_changed.send_replace(());
                }
                if vocabulary_lost || expression_lost {
                    core.edit_observation.send_replace(());
                }
            }
            if old
                .as_ref()
                .is_some_and(|p| p.capture.dictation_references_enabled)
                && !preferences
                    .as_ref()
                    .is_some_and(|p| p.capture.dictation_references_enabled)
            {
                core.references_lost.send_replace(());
            }
            *old = preferences;
            true
        }) {
            core.local_change()
        }
    }
}
impl Core {
    pub fn startup_error(&self, error: OperationError) {
        self.events.startup_error(error);
    }
    pub async fn restore(&self) -> ResultOf {
        let knowledge = self.library_state().await?;
        self.library()
            .seed(knowledge.revision, &self.options.catalog)
            .await
            .map_err(crate::knowledge::error)?;
        self.cleanup().await?;
        self.restore_sync().await;
        let lock = self.lifecycle.lock().await;
        let life = lock.as_ref().ok_or(OperationError::Unavailable)?;
        // Initial restore must not delete an imported history before review.
        // Enforce count limits on subsequent capture or explicit policy edits.
        let microphone = &life.startup.preferences.settings.capture.microphone;
        if self
            .ports
            .dictation
            .microphone
            .select(microphone.as_deref())
            .is_err()
        {
            self.startup_error(OperationError::Audio(dictation::AudioError::DeviceLost));
        }
        if life.startup.registration == RegistrationStatus::ApprovalRequired {
            self.notify(Notification::StartupApprovalRequired).await;
        }
        life.publish(self);
        let missing = life.startup.access.missing();
        let _ = self
            .ports
            .lifecycle
            .tray
            .set_state(if missing.is_empty() {
                TrayState::Idle
            } else {
                TrayState::NeedsAttention
            })
            .await;
        Ok(())
    }
    pub async fn dispatch_initial(self: &Arc<Self>, intent: CliIntent) -> ResultOf {
        if self
            .events
            .read(|s| s.guide.as_ref().is_some_and(|g| g.step.is_some()))
            && matches!(intent, CliIntent::ShowMain)
        {
            return self.window(Window::Onboarding, WindowAction::Show).await;
        }
        if intent == CliIntent::ShowMain
            && self
                .preferences
                .borrow()
                .as_ref()
                .is_some_and(|p| p.desktop.start_minimized)
        {
            return Ok(());
        }
        if self
            .gate(&Command::Lifecycle(LifecycleCommand::Dispatch(intent)))
            .is_err()
        {
            self.window(Window::Onboarding, WindowAction::Show).await
        } else {
            self.dispatch(&Job::new(self.id()), intent).await
        }
    }
    pub async fn window(&self, window: Window, action: WindowAction) -> ResultOf {
        self.ports
            .lifecycle
            .windows
            .perform(window, action)
            .await
            .map_err(Host)
    }
    pub async fn notify(&self, n: Notification) {
        let _ = self.ports.lifecycle.notifications.notify(n).await;
    }
    pub async fn host_events(self: Arc<Self>) {
        let mut tray = self.ports.lifecycle.tray.actions();
        let mut instance = self.ports.lifecycle.instance.forwarded();
        let (mut a, mut b) = (true, true);
        loop {
            let intent = tokio::select! {
                item=next(&mut tray),if a=>{a=item.is_some();item},
                item=next(&mut instance),if b=>{b=item.is_some();item},
                else=>break,
            };
            match intent {
                Some(Ok(intent)) => {
                    self.internal(Command::Lifecycle(LifecycleCommand::Dispatch(intent)))
                }
                Some(Err(error)) => self.events.emit(EventPayload::OperationFailed {
                    operation: self.id(),
                    error: Host(error),
                }),
                None => {}
            }
        }
    }
    async fn dispatch(self: &Arc<Self>, job: &Job, intent: CliIntent) -> ResultOf {
        use CliIntent::*;
        match intent {
            ShowMain | OpenSettings => {
                if intent == OpenSettings {
                    self.events.open_settings()
                }
                self.window(Window::Main, WindowAction::Show).await?;
                self.window(Window::Main, WindowAction::Focus).await?;
                Ok(())
            }
            ToggleQa => {
                let command = self.events.read(|s| match &s.assist {
                    AssistState::Listening { session, .. } => AssistCommand::StopVoice(*session),
                    other => AssistCommand::StartVoice(VoiceTask::Ask {
                        conversation: match other {
                            AssistState::Conversation { session, .. } => Some(*session),
                            _ => None,
                        },
                        attachments: vec![],
                        allow_web_fallback: s.saved.as_ref().is_some_and(|saved| {
                            saved.settings.desktop.search.service
                                != openless_assist_contract::SearchService::Off
                        }),
                    }),
                });
                self.assistance(job, command).await
            }
            StartDictation | StopDictation | CancelDictation | ToggleDictation => {
                let active = self.events.read(|s| match s.dictation {
                    DictationState::Listening { session, .. } => Some(session),
                    DictationState::Processing { session, .. }
                        if matches!(intent, CancelDictation | StopDictation) =>
                    {
                        Some(session)
                    }
                    _ => None,
                });
                let c = match (intent, active) {
                    (CancelDictation, Some(id)) => DictationCommand::Cancel(id),
                    (ToggleDictation | StopDictation, Some(id)) => DictationCommand::Stop(id),
                    (ToggleDictation | StartDictation, None) => DictationCommand::Start {
                        activation: Activation::Manual,
                        target: DictationTarget {
                            style: StyleTarget::Automatic,
                            translate_to: None,
                        },
                    },
                    _ => return Err(InvalidInput),
                };
                self.dictation(job, c).await
            }
            Quit => {
                if self.shutdown.send_replace(true) {
                    return Ok(());
                }
                self.events.change(Feature::Lifecycle, |s| {
                    s.lifecycle = LifecycleState::ShuttingDown
                });
                self.stop();
                self.jobs.drain(job.id).await;
                let mut workers = self.workers.subscribe();
                let _ = workers.wait_for(|active| *active == 0).await;
                Ok(())
            }
        }
    }
    pub async fn lifecycle(self: &Arc<Self>, job: &Job, command: LifecycleCommand) -> ResultOf {
        use LifecycleCommand::*;
        if let Dispatch(intent) = command {
            return self.dispatch(job, intent).await;
        }
        let mut lock = self.lifecycle.lock().await;
        let life = lock.as_mut().ok_or(OperationError::Unavailable)?;
        job.check()?;
        let result = match command {
            Dispatch(_) => unreachable!(),
            AcknowledgeStartup(generation) => {
                self.events.acknowledge_startup(generation);
                return Ok(());
            }
            Diagnose(_) => unreachable!(),
            RecheckPermissions => {
                life.startup.access.recheck(self.as_ref()).await;
                if life.guide.recover(&life.startup.access, false) == Recovery::Exit {
                    life.guide_visible = false;
                    let _ = self.window(Window::Onboarding, WindowAction::Hide).await;
                } else if !life.guide_visible {
                    life.open(&self.options);
                    if life.guide_visible {
                        let _ = self.window(Window::Onboarding, WindowAction::Show).await;
                    }
                }
                let _ = self
                    .ports
                    .lifecycle
                    .tray
                    .set_state(if life.startup.access.missing().is_empty() {
                        TrayState::Idle
                    } else {
                        TrayState::NeedsAttention
                    })
                    .await;
                Ok(())
            }
            RequestPermission(permission) => {
                job.commit()?;
                let result = life
                    .startup
                    .access
                    .request(self.as_ref(), permission)
                    .await
                    .map_err(Host);
                if life.startup.access.missing().contains(&permission) {
                    self.notify(Notification::PermissionRequired(permission))
                        .await;
                }
                if life.guide.recover(&life.startup.access, false) == Recovery::Exit {
                    life.guide_visible = false;
                    let _ = self.window(Window::Onboarding, WindowAction::Hide).await;
                }
                result
            }
            CheckUpdates | CheckChannel(_) | InstallUpdate { .. } => {
                life.updates(self, job, command).await
            }
            ProposeSettings {
                expected_revision,
                settings,
            } => {
                let prior = &life.startup.preferences.settings.desktop;
                if settings.desktop.remote != prior.remote
                    || settings.desktop.search != prior.search
                {
                    return Err(InvalidInput);
                }
                life.propose(self, job, expected_revision, settings)
            }
            ConfirmSettings(operation) => {
                let policy = life.startup.preferences.settings.desktop.clone();
                let confirmed = life.confirm(self, job, operation).await;
                let current = &life.startup.preferences.settings.desktop;
                if confirmed.is_ok()
                    && (current.history_limit != policy.history_limit
                        || current.history_retention_days != policy.history_retention_days
                        || current.audio_limit != policy.audio_limit)
                {
                    life.publish(self);
                    let _guard = self.history.recording_writes.lock().await;
                    self.prune(&life.startup.preferences.settings.desktop, None)
                        .await?;
                    self.changed(Feature::History);
                }
                confirmed
            }
            AdvanceOnboarding | NavigateGuide(_) | SetGuideName(_) | ReopenGuide | DismissGuide => {
                life.guide(self, job, command).await
            }
        };
        life.publish(self);
        result
    }
    pub async fn refresh_settings(&self) -> ResultOf {
        let mut lock = self.lifecycle.lock().await;
        let life = lock.as_mut().ok_or(OperationError::Unavailable)?;
        life.channels = self.configuration().await?;
        let saved = self
            .ports
            .storage
            .preferences
            .load()
            .await
            .map_err(preference)?
            .ok_or(OperationError::Unavailable)?;
        if life.startup.preferences != saved {
            self.ports
                .dictation
                .microphone
                .select(saved.settings.capture.microphone.as_deref())
                .map_err(OperationError::Audio)?;
            life.startup.preferences = saved;
            life.plan = None;
        }
        life.adapt(&self.options);
        life.publish(self);
        Ok(())
    }
    pub async fn hotkey_error(&self, error: dictation::HostError) {
        if let Some(life) = self.lifecycle.lock().await.as_mut() {
            life.hotkey_failed = true;
            life.open(&self.options);
            life.publish(self);
        }
        self.startup_error(OperationError::Document(error));
    }
}
