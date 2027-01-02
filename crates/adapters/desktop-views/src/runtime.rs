//! One event subscription drives all surfaces. Snapshot reads are replaceable; operations
//! always retain their original callbacks, even when the user navigates during an await.
use crate::{Desktop, Effect, feedback, shell::Page};
use openless_desktop_ui_kit::{Binding, Client, Frame};
use openless_facade::{lifecycle::*, *};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque},
    future::poll_fn,
    mem::{Discriminant, discriminant},
    pin::Pin,
    rc::Rc,
    task::Poll,
};

type SettingEdit = Box<dyn FnOnce(&mut Preferences)>;
type Update = Box<dyn FnOnce(&mut Desktop)>;
type Job = Pin<Box<dyn Future<Output = Update>>>;
pub(super) struct Runtime {
    client: Client,
    counter: u64,
    jobs: Vec<Job>,
    reads: HashMap<(Discriminant<SnapshotRequest>, usize), u64>,
    inflight: HashSet<OperationId>,
    reported: VecDeque<OperationId>,
    retry: Option<MonotonicTick>,
    opened_settings: Option<Generation>,
    acknowledging: HashSet<Generation>,
    startup_errors: Option<(Generation, Vec<OperationError>)>,
    pub(super) editing: Option<SavedPreferences>,
    changes: Vec<SettingEdit>,
}

impl Runtime {
    pub fn new(client: Client, seed: u64) -> Self {
        Self {
            client,
            counter: seed,
            jobs: vec![],
            reads: HashMap::new(),
            inflight: HashSet::new(),
            reported: VecDeque::new(),
            retry: None,
            opened_settings: None,
            acknowledging: HashSet::new(),
            startup_errors: None,
            editing: None,
            changes: vec![],
        }
    }
}

/// Panel-owned requests can be withdrawn before their first poll. Once dispatch
/// starts, cancellation must reach the core even if the receipt is still pending.
#[derive(Clone)]
pub(crate) struct Admission {
    pub id: RequestId,
    started: Rc<Cell<bool>>,
    retired: Rc<Cell<bool>>,
}
impl Admission {
    pub fn revoke(self) -> bool {
        self.retired.set(true);
        self.started.get()
    }
}
impl Desktop {
    pub(crate) fn admission(&mut self) -> Admission {
        Admission {
            id: RequestId(self.new_id()),
            started: Rc::default(),
            retired: Rc::default(),
        }
    }
    pub(super) fn new_id(&mut self) -> u64 {
        let id = self.runtime.counter;
        self.runtime.counter = id.wrapping_add(1).max(1);
        id
    }
    fn schedule<T: 'static>(
        &mut self,
        job: impl Future<Output = T> + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
    ) {
        self.runtime.jobs.push(Box::pin(async move {
            let output = job.await;
            Box::new(move |d: &mut Self| done(d, output)) as Update
        }));
    }
    /// Wait for a projection, operation or event. Cancellation keeps all pending work intact.
    pub async fn next(&mut self) {
        let update = poll_fn(|cx| {
            for (i, job) in self.runtime.jobs.iter_mut().enumerate() {
                if let Poll::Ready(update) = job.as_mut().poll(cx) {
                    drop(self.runtime.jobs.remove(i));
                    return Poll::Ready(update);
                }
            }
            Poll::Pending
        })
        .await;
        update(self);
    }
    pub(super) fn connect(&mut self) {
        let client = self.runtime.client.clone();
        self.runtime.retry = None;
        self.schedule(
            async move { client.bind(|| SnapshotRequest::Lifecycle).await },
            |d, result| match result {
                Ok(binding) => {
                    d.lifecycle_snapshot(&binding);
                    d.refresh_all();
                    d.listen(binding);
                }
                Err(_) => d.disconnected(),
            },
        );
    }
    fn disconnected(&mut self) {
        self.runtime.retry = Some(MonotonicTick(
            self.env.uptime.0.saturating_add(2_000_000_000),
        ));
        self.error("emptyStates.failed.startupTitle");
    }
    pub(super) fn retry_connection(&mut self) {
        if self
            .runtime
            .retry
            .is_some_and(|deadline| self.env.uptime >= deadline)
        {
            self.connect()
        }
    }
    fn lifecycle_snapshot(&mut self, binding: &Binding) {
        if let Projection::Lifecycle(state) = &binding.snapshot().projection {
            let previous = match &self.lifecycle {
                LifecycleState::Running { preferences, .. } => Some(&preferences.settings.language),
                _ => None,
            };
            if let LifecycleState::Running { preferences, .. } = state
                && previous != Some(&preferences.settings.language)
            {
                self.effects
                    .push(Effect::SetLocale(preferences.settings.language.clone()));
            }
            if matches!(self.lifecycle, LifecycleState::Running { .. })
                && !matches!(state, LifecycleState::Running { .. })
            {
                self.suspend_settings();
                self.cancel_dialog();
                self.clear_transients();
                self.show_assist(assist::AssistState::Idle);
                self.show_dictation(dictation::DictationState::Idle);
            }
            if !matches!(self.lifecycle, LifecycleState::Running { .. })
                && let LifecycleState::Running { preferences, .. } = state
            {
                self.nav.groups = preferences.settings.desktop.typography.sidebar_groups;
            }
            self.lifecycle = state.clone();
        }
    }
    fn listen(&mut self, mut binding: Binding) {
        self.schedule(
            async move {
                let next = binding.next_frame().await;
                (binding, next)
            },
            |d, (binding, next)| match next {
                Ok(frame) => {
                    let previous = discriminant(&d.lifecycle);
                    d.lifecycle_snapshot(&binding);
                    let changed = previous != discriminant(&d.lifecycle);
                    d.frame(frame, changed);
                    d.listen(binding);
                }
                Err(_) => d.disconnected(),
            },
        );
    }
    fn frame(&mut self, frame: Frame, phase_changed: bool) {
        if frame.resynced || phase_changed {
            self.clear_transients();
            self.refresh_all();
        }
        for (session, level) in frame.meters {
            self.audio_level(session, level)
        }
        let mut dirty = Vec::new();
        for event in frame.events {
            match event.payload {
                EventPayload::Changed(feature) => {
                    if !dirty.contains(&feature) {
                        dirty.push(feature)
                    }
                }
                EventPayload::OpenSettings(id) => {
                    self.open_settings_once(id);
                    self.read_startup();
                }
                EventPayload::OpenComputer(action) => self.open_computer(action),
                EventPayload::AudioLevel { session, per_mille } => {
                    self.audio_level(session, per_mille)
                }
                EventPayload::MicrophoneLevel {
                    operation,
                    per_mille,
                } => self.monitor_level(operation, per_mille),
                EventPayload::Transcript(update) => self.transcript(update),
                EventPayload::ModelProgress { operation, update } => {
                    self.model_progress(operation, update)
                }
                EventPayload::PlaybackProgress {
                    operation,
                    recording,
                    position_ms,
                } => self.playback_progress(operation, recording, position_ms),
                EventPayload::OperationFailed { operation, error } => {
                    if !self.runtime.inflight.contains(&operation)
                        && !self.runtime.reported.contains(&operation)
                    {
                        self.operation_error(error)
                    }
                }
                EventPayload::OperationCompleted(_) => {}
            }
        }
        if !frame.resynced && !phase_changed {
            for feature in dirty {
                self.refresh(feature)
            }
        }
    }
    fn open_settings_once(&mut self, generation: Generation) {
        if self
            .runtime
            .opened_settings
            .is_none_or(|seen| seen.0 < generation.0)
        {
            self.runtime.opened_settings = Some(generation);
            self.go(Page::Settings)
        }
    }
    fn acknowledge_startup(&mut self, generation: Generation) {
        if !self.runtime.acknowledging.insert(generation) {
            return;
        }
        self.start_tracked(
            Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(generation)),
            move |d| {
                d.runtime.acknowledging.remove(&generation);
            },
            |_, _| {},
            move |d, _, result| {
                d.runtime.acknowledging.remove(&generation);
                if let Err(error) = result {
                    d.operation_error(error)
                }
            },
        )
    }
    fn read_startup(&mut self) {
        self.query(
            || SnapshotRequest::Startup,
            |d, p| {
                let Projection::Startup(notice) = p else {
                    return;
                };
                if notice.open_settings {
                    d.open_settings_once(notice.generation);
                    d.acknowledge_startup(notice.generation);
                }
                if notice.errors.is_empty() {
                    d.runtime.startup_errors = None;
                    return;
                }
                // Until acknowledged the core appends distinct failures to the same batch.
                // A later snapshot can therefore contain errors already shown in a toast.
                let unseen = match d.runtime.startup_errors.as_ref() {
                    Some((id, _)) if *id == notice.error_generation => &[][..],
                    Some((_, previous))
                        if previous.len() < notice.errors.len()
                            && notice.errors.starts_with(previous) =>
                    {
                        &notice.errors[previous.len()..]
                    }
                    _ => &notice.errors[..],
                };
                for &error in unseen {
                    d.operation_error(error)
                }
                d.runtime.startup_errors = Some((notice.error_generation, notice.errors.clone()));
                d.acknowledge_startup(notice.error_generation);
            },
        );
    }
    fn refresh_all(&mut self) {
        match self.lifecycle {
            LifecycleState::AwaitingPermissions(_) => {
                self.refresh(Feature::Lifecycle);
                self.refresh(Feature::Providers);
            }
            LifecycleState::Running { .. } => {
                self.refresh(Feature::Lifecycle);
                for feature in [
                    Feature::Dictation,
                    Feature::Providers,
                    Feature::Knowledge,
                    Feature::Assist,
                ] {
                    self.refresh(feature)
                }
                self.read_unsaved();
                self.load_page();
            }
            _ => {}
        }
    }
    fn refresh(&mut self, feature: Feature) {
        use Feature::*;
        match feature {
            Lifecycle => {
                if matches!(
                    self.lifecycle,
                    LifecycleState::Running { .. } | LifecycleState::AwaitingPermissions(_)
                ) {
                    self.read_startup();
                }
                if matches!(self.lifecycle, LifecycleState::AwaitingPermissions(_)) {
                    self.query(
                        || SnapshotRequest::Preferences,
                        |d, p| {
                            if let Projection::Preferences(saved) = p
                                && matches!(d.lifecycle, LifecycleState::AwaitingPermissions(_))
                            {
                                if d.startup_preferences
                                    .as_ref()
                                    .is_none_or(|v| v.settings.language != saved.settings.language)
                                {
                                    d.effects
                                        .push(Effect::SetLocale(saved.settings.language.clone()));
                                }
                                if d.startup_preferences.is_none() {
                                    d.nav.groups = saved.settings.desktop.typography.sidebar_groups;
                                }
                                d.startup_preferences = Some(saved.clone());
                            }
                        },
                    );
                }
                self.query(
                    || SnapshotRequest::Guide,
                    |d, p| {
                        if let Projection::Guide(v) = p {
                            let previous = d.guide.left();
                            d.show_guide(v.clone());
                            if !previous
                                && d.guide.left()
                                && matches!(d.lifecycle, LifecycleState::AwaitingPermissions(_))
                            {
                                d.refresh(Feature::Knowledge);
                                d.read_overview();
                                d.read_unsaved();
                                d.load_page();
                            }
                        }
                    },
                );
                self.query(
                    || SnapshotRequest::Permissions,
                    |d, p| {
                        if let Projection::Permissions(v) = p {
                            d.permissions = v.clone()
                        }
                    },
                );
                self.query(
                    || SnapshotRequest::Microphones,
                    |d, p| {
                        if let Projection::Microphones(v) = p {
                            d.microphones_checked = true;
                            d.microphones = v.clone()
                        }
                    },
                );
            }
            Dictation => {
                self.read_standby();
                self.query(
                    || SnapshotRequest::DictationActivity,
                    |d, p| {
                        if let Projection::DictationActivity(activity) = p
                            && matches!(d.lifecycle, LifecycleState::Running { .. })
                        {
                            d.overlay.activity = activity.clone()
                        }
                    },
                );
                self.query(
                    || SnapshotRequest::Dictation,
                    |d, p| {
                        if let Projection::Dictation(v) = p
                            && matches!(d.lifecycle, LifecycleState::Running { .. })
                        {
                            d.show_dictation(v.clone())
                        }
                    },
                )
            }
            Providers => {
                self.processing_channels();
                if self.nav.page == Page::Overview
                    && matches!(self.lifecycle, LifecycleState::Running { .. })
                {
                    self.read_overview()
                }
                self.query(
                    || SnapshotRequest::Providers,
                    |d, p| {
                        if let Projection::Providers(v) = p {
                            d.providers = Some(v.clone())
                        }
                    },
                );
                self.query(
                    || SnapshotRequest::ProviderCatalog,
                    |d, p| {
                        if let Projection::ProviderCatalog(v) = p {
                            d.catalog = v.clone()
                        }
                    },
                );
                if self.models_visible() {
                    self.read_models(None)
                }
            }
            Knowledge => {
                self.read_expression();
                self.query(
                    || SnapshotRequest::Knowledge,
                    |d, p| {
                        if let Projection::Knowledge(v) = p {
                            d.update_library(v)
                        }
                    },
                )
            }
            History => {
                self.refresh_history();
                self.read_unsaved()
            }
            Assist => self.query(
                || SnapshotRequest::Assist,
                |d, p| {
                    if let Projection::Assist(v) = p
                        && matches!(d.lifecycle, LifecycleState::Running { .. })
                    {
                        d.show_assist(v.clone())
                    }
                },
            ),
            Remote => self.read_remote(),
            Sync => self.read_sync(),
            Marketplace => self.read_market(),
        }
    }
    /// A receipt-dependent read must resolve even if a newer public snapshot arrives.
    pub(super) fn receipt_snapshot(
        &mut self,
        query: SnapshotRequest,
        done: impl FnOnce(&mut Self, Option<&Projection>) + 'static,
    ) {
        let client = self.runtime.client.clone();
        self.schedule(
            async move { client.bind(move || query.clone()).await },
            move |d, r| match r {
                Ok(binding) => done(d, Some(&binding.snapshot().projection)),
                Err(error) => {
                    done(d, None);
                    d.error(feedback::query_message(error))
                }
            },
        );
    }
    pub(super) fn query(
        &mut self,
        query: impl Fn() -> SnapshotRequest + Send + Sync + 'static,
        done: impl FnOnce(&mut Self, &Projection) + 'static,
    ) {
        self.query_index(0, query, done)
    }
    pub(super) fn query_index(
        &mut self,
        index: usize,
        query: impl Fn() -> SnapshotRequest + Send + Sync + 'static,
        done: impl FnOnce(&mut Self, &Projection) + 'static,
    ) {
        let slot = (discriminant(&query()), index);
        let id = self.new_id();
        self.runtime.reads.insert(slot, id);
        let client = self.runtime.client.clone();
        self.schedule(async move { client.bind(query).await }, move |d, result| {
            if d.runtime.reads.get(&slot) != Some(&id) {
                return;
            }
            d.runtime.reads.remove(&slot);
            match result {
                Ok(binding) => done(d, &binding.snapshot().projection),
                Err(error) => d.error(feedback::query_message(error)),
            }
        });
    }
    pub(super) fn command(&mut self, command: Command) {
        self.submit(command, |_, _, _| {});
    }
    pub(super) fn submit(
        &mut self,
        command: Command,
        done: impl FnOnce(&mut Self, OperationId, OperationOutput) + 'static,
    ) {
        self.start(
            command,
            |_, _| {},
            move |d, id, result| match result {
                Ok(output) => done(d, id, output),
                Err(error) => d.operation_error(error),
            },
        );
    }
    pub(super) fn start(
        &mut self,
        command: Command,
        accepted: impl FnOnce(&mut Self, OperationId) + 'static,
        done: impl FnOnce(&mut Self, OperationId, Result<OperationOutput, OperationError>) + 'static,
    ) {
        self.start_tracked(command, |_| {}, accepted, done)
    }
    pub(super) fn start_tracked(
        &mut self,
        command: Command,
        rejected: impl FnOnce(&mut Self) + 'static,
        accepted: impl FnOnce(&mut Self, OperationId) + 'static,
        done: impl FnOnce(&mut Self, OperationId, Result<OperationOutput, OperationError>) + 'static,
    ) {
        self.dispatch_tracked(None, command, rejected, accepted, done)
    }
    pub(crate) fn dispatch_tracked(
        &mut self,
        admission: Option<Admission>,
        command: Command,
        rejected: impl FnOnce(&mut Self) + 'static,
        accepted: impl FnOnce(&mut Self, OperationId) + 'static,
        done: impl FnOnce(&mut Self, OperationId, Result<OperationOutput, OperationError>) + 'static,
    ) {
        let client = self.runtime.client.clone();
        let request = admission
            .as_ref()
            .map(|a| a.id)
            .unwrap_or_else(|| RequestId(self.new_id()));
        let guard = admission.clone();
        self.schedule(
            async move {
                if let Some(a) = guard {
                    if a.retired.get() {
                        return None;
                    }
                    a.started.set(true)
                }
                Some(client.dispatch(request, command).await)
            },
            move |d, reply| {
                let Some(reply) = reply else { return };
                match reply {
                    Ok(AcceptedOperation { id, result }) => {
                        d.runtime.inflight.insert(id);
                        accepted(d, id);
                        d.schedule(result, move |d, output| {
                            d.runtime.inflight.remove(&id);
                            // The public failure event may arrive after the caller's result.
                            if output.is_err() {
                                if d.runtime.reported.len() == 128 {
                                    d.runtime.reported.pop_front();
                                }
                                d.runtime.reported.push_back(id);
                            }
                            done(d, id, output);
                        });
                    }
                    Err(error) => {
                        if !admission.is_some_and(|a| a.retired.get()) {
                            rejected(d);
                            d.error(feedback::command_message(error));
                        }
                    }
                }
            },
        );
    }
    pub(super) fn lifecycle(&mut self, cmd: LifecycleCommand) {
        self.command(Command::Lifecycle(cmd))
    }
    pub(super) fn edit_preferences(
        &mut self,
        edit: impl FnOnce(&mut Preferences) + Clone + 'static,
    ) {
        if let Some(pending) = &mut self.runtime.editing {
            edit.clone()(&mut pending.settings);
            self.runtime.changes.push(Box::new(edit));
        } else if let Some(mut draft) = self.preferences().cloned() {
            edit(&mut draft.settings);
            self.save_preferences(draft)
        }
    }
    fn save_preferences(&mut self, draft: SavedPreferences) {
        let expected_revision = draft.revision;
        self.runtime.editing = Some(draft.clone());
        let proposal = LifecycleCommand::ProposeSettings {
            expected_revision,
            settings: draft.settings,
        };
        self.settings_step(proposal, |d, id| {
            d.settings_step(LifecycleCommand::ConfirmSettings(id), |d, _| {
                d.reload_preferences()
            })
        })
    }
    // A competing settings writer may have won in the meantime. Only replay the
    // queued field edits against a freshly confirmed projection, never a stale form.
    fn reload_preferences(&mut self) {
        let client = self.runtime.client.clone();
        self.schedule(
            async move { client.bind(|| SnapshotRequest::Preferences).await },
            |d, result| {
                d.runtime.editing = None;
                let changes = std::mem::take(&mut d.runtime.changes);
                let binding = match result {
                    Ok(b) => b,
                    Err(e) => return d.error(feedback::query_message(e)),
                };
                let Projection::Preferences(saved) = &binding.snapshot().projection else {
                    return;
                };
                let language_changed = d
                    .preferences()
                    .is_none_or(|old| old.settings.language != saved.settings.language);
                match &mut d.lifecycle {
                    LifecycleState::Running { preferences, .. } => *preferences = saved.clone(),
                    LifecycleState::AwaitingPermissions(_) => {
                        d.startup_preferences = Some(saved.clone())
                    }
                    _ => return,
                }
                if language_changed {
                    d.effects
                        .push(Effect::SetLocale(saved.settings.language.clone()))
                }
                if !changes.is_empty() {
                    let mut draft = saved.clone();
                    for change in changes {
                        change(&mut draft.settings);
                    }
                    if draft != *saved {
                        d.save_preferences(draft)
                    }
                }
            },
        );
    }
    fn settings_step(
        &mut self,
        command: LifecycleCommand,
        next: impl FnOnce(&mut Self, OperationId) + 'static,
    ) {
        self.start_tracked(
            Command::Lifecycle(command),
            Self::reload_preferences,
            |_, _| {},
            move |d, id, result| match result {
                Ok(_) => next(d, id),
                Err(error) => {
                    d.operation_error(error);
                    d.reload_preferences()
                }
            },
        )
    }
}
pub(super) fn page(after: Option<PageCursor>) -> PageRequest {
    PageRequest {
        after,
        limit: std::num::NonZeroU16::new(80).unwrap(),
    }
}
