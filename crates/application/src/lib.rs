//! Shared application entry point. Only the host constructs a profile. Clients hold
//! a versioned CoreFacade and never need the executor, ports or feature controllers.
//!
//! Use a fresh request ID across all clients. Concurrent duplicates and the
//! latest 4096 completed IDs are rejected so retries cannot repeat side effects
//! or recover another caller's private result. Resnapshot after a replay gap.
//! Cancel is cooperative and stops at the first irreversible commit boundary.
extern crate tokio_sync as tokio;

mod assist;
mod dictation;
mod document;
mod events;
mod exchange;
mod history;
mod knowledge;
mod lifecycle;
mod operations;
pub mod ports;
mod providers;
mod remote;
mod snapshots;

pub use openless_domain_lifecycle::{Platform, ReleasePolicy, UpdateChannel};
pub use openless_facade as facade;
pub use openless_facade::CoreFacade;
pub use ports::CorePorts;

use events::{Events, View};
use facade::{
    lifecycle::{CliIntent, LifecycleState, Preferences},
    *,
};
use openless_lifecycle_contract::InstanceRole;
use operations::{Job, Mailbox, Registry};
use std::{
    future::Future,
    num::NonZeroU64,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{Mutex, watch};

pub struct LaunchOptions {
    pub catalog: openless_knowledge_contract::LibraryCatalog,
    pub platform: Platform,
    pub defaults: Preferences,
    pub disclosure: Revision,
    pub version: String,
    pub releases: ReleasePolicy,
    /// Schedule detached work on the same async runtime as the injected adapters.
    pub spawn: Arc<dyn Fn(BoxFuture<'static, ()>) + Send + Sync>,
    /// Fresh random nonce per launch, isolating cursors and durable operation IDs.
    pub epoch: NonZeroU64,
}

type ResultOf<T = ()> = Result<T, OperationError>;
type Outcome = ResultOf<OperationOutput>;

struct Core {
    ports: CorePorts,
    options: LaunchOptions,
    events: Events,
    ids: AtomicU64,
    jobs: Registry,
    provider_writer: Mutex<()>,
    shutdown: watch::Sender<bool>,
    workers: watch::Sender<u8>,
    // Revocation must be observed even across a rapid revoke/regrant.
    capture_lost: watch::Sender<()>,
    document_lost: watch::Sender<()>,
    cursor_lost: watch::Sender<()>,
    document_targets: document::Targets,
    references_lost: watch::Sender<()>,
    lifecycle: Mutex<Option<lifecycle::Lifecycle>>,
    preferences: watch::Sender<Option<Preferences>>,
    edit_observation: watch::Sender<()>,
    expression_changed: watch::Sender<()>,
    offers_lost: watch::Sender<()>,
    offers: knowledge::Offers,
    speech: Mailbox<dictation::Input>,
    assist: Mailbox<assist::Input>,
    assist_work: std::sync::Mutex<Option<(SessionId, Job)>>,
    remote: Mailbox<openless_remote_contract::RemoteCommand>,
    exchange: exchange::Exchange,
    history: history::Records,
}

/// Preclaim the single instance before opening exclusive resources. The owner
/// must accept a second claim. Start servicing window, tray and notification
/// requests before awaiting launch, including during permission recovery.
/// Returns None when another instance accepted the intent. No storage read or
/// capture can occur in that case. A migration failure exposes only Lifecycle.
pub async fn launch(
    ports: CorePorts,
    options: LaunchOptions,
    intent: CliIntent,
) -> ResultOf<Option<Arc<dyn CoreFacade>>> {
    if ports
        .lifecycle
        .instance
        .claim_or_forward(intent)
        .await
        .map_err(OperationError::Platform)?
        == InstanceRole::Forwarded
    {
        return Ok(None);
    }
    let lifecycle = lifecycle::Lifecycle::load(&ports, &options).await;
    let (controller, state) = match lifecycle {
        Ok(life) => {
            let state = life.state();
            (Some(life), state)
        }
        Err(OperationError::Migration(error)) => (None, LifecycleState::MigrationFailed(error)),
        Err(error) => return Err(error),
    };
    let enabled = controller.is_some();
    let (speech, commands) = Mailbox::channel();
    let (assist, requests) = Mailbox::channel();
    let (remote, messages) = Mailbox::channel();
    let core = Arc::new(Core {
        events: Events::new(options.epoch.get(), View::new(state)),
        ids: AtomicU64::new(options.epoch.get() & ((1 << 62) - 1)),
        ports,
        options,
        jobs: Registry::default(),
        provider_writer: Mutex::new(()),
        shutdown: watch::channel(false).0,
        workers: watch::channel(0).0,
        capture_lost: watch::channel(()).0,
        document_lost: watch::channel(()).0,
        cursor_lost: watch::channel(()).0,
        document_targets: Default::default(),
        references_lost: watch::channel(()).0,
        lifecycle: Mutex::new(controller),
        preferences: watch::channel(None).0,
        edit_observation: watch::channel(()).0,
        expression_changed: watch::channel(()).0,
        offers_lost: watch::channel(()).0,
        offers: Default::default(),
        speech,
        assist,
        remote,
        assist_work: Default::default(),
        exchange: Default::default(),
        history: Default::default(),
    });
    let handle = Arc::new(Client(core.clone()));
    if enabled {
        core.restore().await?;
        // These workers stop between commands, never within a committed write.
        core.worker(core.clone().speech_loop(commands));
        core.worker(core.clone().assist_loop(requests));
        // Pairing must retire its protected PIN even during shutdown.
        core.worker(core.clone().remote_loop(messages));
        core.background(core.clone().schedule_sync());
        if let Err(error) = core.dispatch_initial(intent).await {
            core.startup_error(error)
        }
        let worker = core.clone();
        core.background(async move {
            let clock = &worker.ports.lifecycle.clock;
            loop {
                let deadline =
                    MonotonicTick(clock.monotonic().0.saturating_add(86_400_000_000_000));
                if worker
                    .preferences
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| p.desktop.automatic_updates)
                {
                    worker.internal(Command::Lifecycle(
                        facade::lifecycle::LifecycleCommand::CheckUpdates,
                    ));
                }
                clock.sleep_until(deadline).await;
            }
        });
    }
    // The host still needs to receive Quit when migration locks the profile.
    core.background(core.clone().host_events());
    Ok(Some(handle))
}

struct Client(Arc<Core>);
impl Drop for Client {
    fn drop(&mut self) {
        self.0.stop()
    }
}

impl CoreFacade for Client {
    fn submit(
        &self,
        request: CommandEnvelope,
    ) -> BoxFuture<'_, Result<AcceptedOperation, CommandError>> {
        Box::pin(async move {
            let ContractVersion::V1 = request.version;
            self.0.gate(&request.command)?;
            self.0.enqueue(Some(request.request), request.command)
        })
    }
    fn snapshot(&self, request: SnapshotRequest) -> BoxFuture<'_, Result<Snapshot, QueryError>> {
        Box::pin(async move {
            // Even a nominally async read can enter a synchronous DB driver or
            // enumerate devices. Do not poll the read on the client's UI thread.
            let core = self.0.clone();
            let (mut sender, receiver) = tokio::sync::oneshot::channel();
            (self.0.options.spawn)(Box::pin(async move {
                tokio::select! {
                    biased;
                    _ = sender.closed() => {},
                    result = core.snapshot(request) => { let _ = sender.send(result); }
                }
            }));
            receiver.await.map_err(|_| QueryError::Unavailable)?
        })
    }
    fn subscribe(
        &self,
        after: EventCursor,
    ) -> BoxFuture<'_, Result<EventStream, SubscriptionError>> {
        Box::pin(async move { self.0.events.subscribe(after) })
    }
}

impl Core {
    fn id(&self) -> OperationId {
        OperationId(self.ids.fetch_add(1, Ordering::Relaxed) + 1)
    }
    fn worker(&self, task: impl Future<Output = ()> + Send + 'static) {
        struct Guard(watch::Sender<u8>);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.send_modify(|n| *n -= 1)
            }
        }
        self.workers.send_modify(|n| *n += 1);
        let guard = Guard(self.workers.clone());
        (self.options.spawn)(Box::pin(async move {
            let _guard = guard;
            task.await;
        }));
    }
    fn background(&self, worker: impl Future<Output = ()> + Send + 'static) {
        let mut stop = self.shutdown.subscribe();
        (self.options.spawn)(Box::pin(async move {
            tokio::select! {
                biased;
                _ = stop.wait_for(|halt| *halt) => {},
                _ = worker => {}
            }
        }));
    }
    fn stop(&self) {
        self.history.recovery.clear();
        self.shutdown.send_replace(true);
        self.preferences.send_replace(None);
        self.jobs.cancel_all();
    }
    fn internal(self: &Arc<Self>, command: Command) {
        if self.gate(&command).is_ok() {
            drop(self.enqueue(None, command));
        }
    }
    fn changed(&self, feature: Feature) {
        if matches!(
            feature,
            Feature::Knowledge | Feature::History | Feature::Providers
        ) {
            self.local_change()
        }
        self.events.emit(EventPayload::Changed(feature))
    }
}

async fn next<T>(stream: &mut BoxStream<'_, T>) -> Option<T> {
    std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await
}

struct OutputStream<S>(std::pin::Pin<Box<S>>);
impl<T, S: futures_util::Stream<Item = T>> Stream for OutputStream<S> {
    type Item = T;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<T>> {
        self.0.as_mut().poll_next(cx)
    }
}
fn stream<T: 'static>(
    s: impl futures_util::Stream<Item = T> + Send + 'static,
) -> BoxStream<'static, T> {
    Box::pin(OutputStream(Box::pin(s)))
}
