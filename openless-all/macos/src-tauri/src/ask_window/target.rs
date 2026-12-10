use super::browser_capture::CaptureAuthorization;
use openless_core::ask::AskCompositionContext;
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

use super::browser_capture::CapturedAuthorization;

#[path = "target/macos.rs"]
mod native;

pub(super) use native::FocusRecovery;

const CAPTURE_TIMEOUT: Duration = Duration::from_millis(1200);
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(2);
const TARGET_FRESHNESS: Duration = Duration::from_secs(90);
const IDLE_WAIT: Duration = Duration::from_secs(3600);
const ACTIVE_LEASE_WAIT: Duration = Duration::from_secs(5);
const MAX_SELECTION_UTF16: usize = 8_000;
const MAX_SELECTION_SCALARS: usize = 4_000;
const MAX_DOCUMENT_UTF16: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExternalSelection {
    None,
    Selected(String),
    Unavailable,
}

#[derive(Clone)]
pub(crate) struct CapturedTarget {
    pub(crate) selection: ExternalSelection,
    pub(crate) write_target: Option<WriteTarget>,
    pub(crate) context: AskCompositionContext,
}

impl CapturedTarget {
    pub(super) fn unavailable() -> Self {
        Self {
            selection: ExternalSelection::Unavailable,
            write_target: None,
            context: AskCompositionContext::default(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ContextAccess {
    pub(crate) app_metadata: bool,
    pub(crate) surrounding_text: bool,
}

#[derive(Clone)]
pub(crate) struct WriteTarget(Arc<()>);

#[derive(Clone, Copy)]
pub(crate) enum WriteOperation {
    Insert,
    Replace,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteOutcome {
    Written,
    NotWritten,
    Unknown,
    Declined,
}

#[derive(Default)]
pub(crate) struct TargetTracker {
    running: Mutex<Option<Running>>,
    scope: Arc<AtomicU64>,
}

struct Running {
    sender: mpsc::SyncSender<Request>,
    active: Arc<AtomicBool>,
    waker: Arc<native::WakeHandle>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.waker.wake();
    }
}

type Claim = Box<dyn FnOnce() -> bool + Send>;
type Eligible = Arc<dyn Fn() -> bool + Send + Sync>;

enum Request {
    BrowserInspect {
        ticket: Arc<()>,
        reply: mpsc::Sender<Option<Option<String>>>,
    },

    BrowserBind {
        scope: u64,
        authorization: CaptureAuthorization,
        reply: oneshot::Sender<Arc<()>>,
    },

    BrowserRead {
        ticket: Arc<()>,
        key: openless_core::ask::AskTurnKey,
        grant: openless_core::browser_scene::SceneAuthorization,
        cancellation: openless_core::ask::AskCancellation,
        reply: oneshot::Sender<openless_core::assistant_api::AssistantContextResult>,
    },
    Capture {
        expected_pid: Option<u32>,
        scope: Option<u64>,
        context: ContextAccess,
        browser: Option<CaptureAuthorization>,
        reply: oneshot::Sender<CapturedTarget>,
    },
    Deliver {
        target: Arc<()>,
        operation: WriteOperation,
        text: String,
        claim: Claim,
        eligible: Eligible,

        recover: Arc<dyn Fn(FocusRecovery) + Send + Sync>,
        phase: Arc<DeliveryPhase>,
        reply: oneshot::Sender<WriteOutcome>,
    },
}

impl TargetTracker {
    pub(crate) async fn browser_source(
        self: &Arc<Self>,
        scope: u64,
        authorization: CaptureAuthorization,
    ) -> Option<Arc<dyn super::browser_context::BrowserReader>> {
        if !authorization.is_current() {
            return None;
        }
        let (reply, result) = oneshot::channel();
        if !self.send(Request::BrowserBind {
            scope,
            authorization,
            reply,
        }) {
            return None;
        }
        let ticket = tokio::time::timeout(CAPTURE_TIMEOUT, result)
            .await
            .ok()?
            .ok()?;
        Some(Arc::new(BrowserReader {
            tracker: self.clone(),
            ticket,
        }))
    }

    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn start(&self) -> io::Result<()> {
        let mut running = self.running.lock().unwrap();
        if running
            .as_ref()
            .is_some_and(|run| run.active.load(Ordering::Acquire))
        {
            return Ok(());
        }
        let (sender, receiver) = mpsc::sync_channel(4);
        let active = Arc::new(AtomicBool::new(true));
        let waker = Arc::new(native::WakeHandle::new());
        let worker_active = active.clone();
        let worker_waker = waker.clone();
        let scope = self.scope.clone();
        std::thread::Builder::new()
            .name("ask-external-target".into())
            .spawn(move || {
                run(receiver, &worker_active, &scope, worker_waker);
                worker_active.store(false, Ordering::Release);
            })?;
        *running = Some(Running {
            sender,
            active,
            waker,
        });
        Ok(())
    }

    pub(crate) fn stop(&self) {
        self.running.lock().unwrap().take();
    }

    fn send(&self, request: Request) -> bool {
        self.running.lock().unwrap().as_ref().is_some_and(|run| {
            let sent = run.sender.try_send(request).is_ok();
            if sent {
                run.waker.wake();
            }
            sent
        })
    }

    pub(crate) async fn capture(&self) -> CapturedTarget {
        self.capture_for(None, None, ContextAccess::default(), None, CAPTURE_TIMEOUT)
            .await
    }

    pub(crate) fn clear_capture(&self) {
        self.scope.store(0, Ordering::Release);
    }

    pub(crate) async fn capture_before_focus(
        &self,
        pid: Option<u32>,
        scope: u64,
        context: ContextAccess,
        browser: Option<CaptureAuthorization>,
    ) -> CapturedTarget {
        self.scope.store(scope, Ordering::Release);
        let Some(pid) = pid else {
            return CapturedTarget::unavailable();
        };
        self.capture_for(
            Some(pid),
            Some(scope),
            context,
            browser,
            Duration::from_millis(400),
        )
        .await
    }

    pub(crate) async fn capture_at_send(
        &self,
        scope: u64,
        context: ContextAccess,
    ) -> CapturedTarget {
        self.capture_for(None, Some(scope), context, None, CAPTURE_TIMEOUT)
            .await
    }

    async fn capture_for(
        &self,
        expected_pid: Option<u32>,
        scope: Option<u64>,
        context: ContextAccess,
        browser: Option<CaptureAuthorization>,
        timeout: Duration,
    ) -> CapturedTarget {
        let (reply, result) = oneshot::channel();
        if self.send(Request::Capture {
            expected_pid,
            scope,
            context,
            browser,
            reply,
        }) {
            if let Ok(Ok(captured)) = tokio::time::timeout(timeout, result).await {
                return captured;
            }
        }
        CapturedTarget::unavailable()
    }

    pub(crate) async fn deliver(
        &self,
        target: &WriteTarget,
        operation: WriteOperation,
        text: String,
        claim: Claim,
    ) -> WriteOutcome {
        self.deliver_scoped(
            target,
            operation,
            text,
            Arc::new(|| true),
            Arc::new(|_| {}),
            claim,
        )
        .await
    }

    pub(crate) async fn deliver_scoped(
        &self,
        target: &WriteTarget,
        operation: WriteOperation,
        text: String,
        eligible: Eligible,

        recover: Arc<dyn Fn(FocusRecovery) + Send + Sync>,
        claim: Claim,
    ) -> WriteOutcome {
        let guard = AbandonOnDrop(Arc::new(DeliveryPhase::default()));
        let (reply, result) = oneshot::channel();
        if !self.send(Request::Deliver {
            target: target.0.clone(),
            operation,
            text,
            claim,
            eligible,

            recover,
            phase: guard.0.clone(),
            reply,
        }) {
            return WriteOutcome::NotWritten;
        }
        match tokio::time::timeout(DELIVERY_TIMEOUT, result).await {
            Ok(Ok(outcome)) => outcome,
            _ => guard.0.abandon(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Foreground<Key> {
    Own,
    External(Key),
    Unknown,
}

struct Latest<Key, Identity> {
    front: Foreground<Key>,
    epoch: u64,
    bound: Option<Identity>,
}

impl<Key: Copy + Eq, Identity> Latest<Key, Identity> {
    fn new(_now: Instant) -> Self {
        Self {
            front: Foreground::Unknown,
            epoch: 0,
            bound: None,
        }
    }

    fn refresh(
        &mut self,
        front: Foreground<Key>,
        epoch: u64,
        _now: Instant,
        force: bool,
        bind: impl FnOnce(Key) -> Option<Identity>,
    ) {
        match front {
            Foreground::External(key) if force || front != self.front || epoch != self.epoch => {
                self.bound = bind(key);
            }
            Foreground::Unknown => self.bound = None,
            Foreground::Own if self.epoch != epoch => self.bound = None,
            _ => {}
        }
        self.epoch = epoch;
        self.front = front;
    }
}

// A focus transition discovers B; it does not invalidate A's independently bound lease.
// Delivery validates the actual control/document again and rejects a replaced invocation.
type TargetLease = (Weak<()>, native::Identity, Baseline, Instant, Option<u64>);

struct CapturedScope {
    id: u64,
    revision: u64,
    at: Instant,
    identity: native::Identity,

    browser: Option<CapturedAuthorization<()>>,
}

struct BrowserReader {
    tracker: Arc<TargetTracker>,
    ticket: Arc<()>,
}

thread_local! { static IN_BROWSER_OWNER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

impl BrowserReader {
    fn inspect(&self) -> Option<Option<String>> {
        let (reply, result) = mpsc::channel();
        self.tracker
            .send(Request::BrowserInspect {
                ticket: self.ticket.clone(),
                reply,
            })
            .then(|| result.recv_timeout(CAPTURE_TIMEOUT).ok())
            .flatten()
            .flatten()
    }
}

impl super::browser_context::BrowserReader for BrowserReader {
    fn is_current(&self) -> bool {
        // Owner callbacks already perform the native checks; never queue a
        // synchronous request back to that same owner from cancellation checks.
        IN_BROWSER_OWNER.with(|owner| owner.get()) || self.inspect().is_some()
    }
    fn selected_text(&self) -> Option<String> {
        self.inspect().flatten()
    }
    fn read(
        &self,
        key: openless_core::ask::AskTurnKey,
        grant: openless_core::browser_scene::SceneAuthorization,
        cancellation: openless_core::ask::AskCancellation,
    ) -> futures_util::future::BoxFuture<'_, openless_core::assistant_api::AssistantContextResult>
    {
        Box::pin(async move {
            let (reply, result) = oneshot::channel();
            if self.tracker.send(Request::BrowserRead {
                ticket: self.ticket.clone(),
                key,
                grant,
                cancellation: cancellation.clone(),
                reply,
            }) {
                tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => {},
                    response = tokio::time::timeout(CAPTURE_TIMEOUT, result) => {
                        if let Ok(Ok(response)) = response { return response; }
                    },
                }
            }
            openless_core::assistant_api::AssistantContextResult::Unavailable {
                reason: "browserReferenceExpired".into(),
            }
        })
    }
}

struct BrowserLease {
    consumed: bool,
    ticket: Weak<()>,
    identity: native::Identity,
    snapshot: crate::browser_scene::macos::Enrichment,
    _watch: crate::browser_scene::macos::PageWatch,
    scope: u64,
    authorization: CaptureAuthorization,
    at: Instant,
}

fn run(
    receiver: mpsc::Receiver<Request>,
    active: &AtomicBool,
    scope: &AtomicU64,
    waker: Arc<native::WakeHandle>,
) {
    IN_BROWSER_OWNER.with(|owner| owner.set(true));
    let epoch = Arc::new(AtomicU64::new(0));
    let Some(mut platform) = native::Platform::new(epoch.clone(), waker.clone()) else {
        return;
    };
    let mut latest = Latest::new(Instant::now());
    let mut targets: Vec<TargetLease> = Vec::new();
    let mut captured_scope: Option<CapturedScope> = None;

    let mut browser: Option<BrowserLease> = None;
    let mut first_pass = true;
    while active.load(Ordering::Acquire) {
        let request = if first_pass {
            first_pass = false;
            waker.clear_pending();
            match receiver.try_recv() {
                Ok(request) => Some(request),
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => None,
            }
        } else {
            let wait = if !targets.is_empty() || captured_scope.is_some() || browser.is_some() {
                ACTIVE_LEASE_WAIT
            } else {
                IDLE_WAIT
            };
            let request = match receiver.try_recv() {
                Ok(request) => Some(request),
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {
                    platform.wait_for_event(&waker, wait);
                    match receiver.try_recv() {
                        Ok(request) => Some(request),
                        Err(mpsc::TryRecvError::Disconnected) => break,
                        Err(mpsc::TryRecvError::Empty) => None,
                    }
                }
            };
            waker.clear_pending();
            request
        };
        if !active.load(Ordering::Acquire) {
            break;
        }
        targets.retain(|(lease, _, _, at, _)| {
            lease.strong_count() != 0 && at.elapsed() <= TARGET_FRESHNESS
        });
        platform.poll();
        if request.is_none()
            && targets.is_empty()
            && captured_scope.is_none()
            && browser.is_none()
        {
            let front = platform.foreground();
            let revision = epoch.load(Ordering::Acquire);
            if front == latest.front && revision == latest.epoch {
                continue;
            }
        }

        {
            if browser.as_ref().is_some_and(|lease| {
                lease.ticket.strong_count() == 0
                    || lease.scope != scope.load(Ordering::Acquire)
                    || lease.identity.read_revision() != platform.read_revision()
                    || lease.at.elapsed() > TARGET_FRESHNESS
                    || !lease.authorization.is_current()
            }) {
                browser = None;
            }
            if let Some(Request::BrowserInspect { ticket, reply }) = request {
                let mut result = browser
                    .as_ref()
                    .filter(|lease| lease.ticket.as_ptr() == Arc::as_ptr(&ticket))
                    .filter(|lease| {
                        platform.browser_is_current(
                            &lease.identity,
                            &lease.snapshot,
                            lease.authorization.grant(),
                            &|| lease.authorization.is_current(),
                        )
                    })
                    .map(|lease| lease.snapshot.selected_text.clone());
                platform.poll();
                if browser.as_ref().is_none_or(|lease| {
                    platform.read_revision() != lease.identity.read_revision()
                        || !lease.authorization.is_current()
                }) {
                    result = None;
                }
                if result.is_none() {
                    browser = None;
                }
                let _ = reply.send(result);
                continue;
            }
            if let Some(Request::BrowserBind {
                scope: requested,
                authorization,
                reply,
            }) = request
            {
                let grant = authorization.grant();
                if !reply.is_closed()
                    && authorization.is_current()
                    && requested == scope.load(Ordering::Acquire)
                {
                    if let Some(original) = captured_scope.as_ref().filter(|original| {
                        original.id == requested && original.at.elapsed() <= TARGET_FRESHNESS
                    }) {
                        if let Some((snapshot, watch)) =
                            original.browser.as_ref().and_then(|captured| {
                                captured.bind(&authorization, |_, authorized| {
                                    platform.browser_capture(&original.identity, grant, &|| {
                                        active.load(Ordering::Acquire)
                                            && authorized()
                                            && !reply.is_closed()
                                            && requested == scope.load(Ordering::Acquire)
                                    })
                                })
                            })
                        {
                            let ticket = Arc::new(());
                            browser = Some(BrowserLease {
                                consumed: false,
                                ticket: Arc::downgrade(&ticket),
                                identity: original.identity.clone(),
                                snapshot,
                                _watch: watch,
                                scope: requested,
                                authorization,
                                at: original.at,
                            });
                            let _ = reply.send(ticket);
                        }
                    }
                }
                continue;
            }
            if let Some(Request::BrowserRead {
                ticket,
                key,
                grant,
                cancellation,
                reply,
            }) = request
            {
                use openless_core::browser_scene::AuthorizedBrowserReference;
                let mut result =
                    openless_core::assistant_api::AssistantContextResult::Unavailable {
                        reason: "browserReferenceExpired".into(),
                    };
                let matches = browser.as_ref().is_some_and(|lease| {
                    !lease.consumed && lease.ticket.as_ptr() == Arc::as_ptr(&ticket)
                });
                if let Some(mut lease) = if matches { browser.take() } else { None } {
                    let current = || {
                        active.load(Ordering::Acquire)
                            && !reply.is_closed()
                            && !cancellation.is_cancelled()
                            && lease.scope == scope.load(Ordering::Acquire)
                            && lease.at.elapsed() <= TARGET_FRESHNESS
                            && lease.authorization.is_current()
                    };
                    if grant == lease.authorization.grant()
                        && current()
                        && platform.browser_is_current(
                            &lease.identity,
                            &lease.snapshot,
                            grant,
                            &current,
                        )
                    {
                        let app = lease.identity.input_app();
                        if let Some((app, location)) = app
                            .as_ref()
                            .and_then(openless_core::input_scene::recognize)
                            .zip(lease.snapshot.location.as_deref())
                        {
                            if let Some(mut reference) = AuthorizedBrowserReference::new(
                                key,
                                grant,
                                &lease.identity,
                                app.name,
                                location,
                                lease.snapshot.input_kind,
                                lease.snapshot.selected_text.clone(),
                            ) {
                                platform.poll();
                                result = super::browser_context::consume(
                                    &mut reference,
                                    key,
                                    grant,
                                    |identity| {
                                        current()
                                            && platform.browser_is_current(
                                                identity,
                                                &lease.snapshot,
                                                grant,
                                                &current,
                                            )
                                    },
                                );
                                platform.poll();
                                if !current()
                                    || platform.read_revision() != lease.identity.read_revision()
                                {
                                    result = openless_core::assistant_api::AssistantContextResult::Unavailable { reason: "browserReferenceExpired".into() };
                                }
                            }
                        }
                    }
                    lease.consumed = true;
                    browser = Some(lease);
                }
                let _ = reply.send(result);
                continue;
            }
        }
        if captured_scope.as_ref().is_some_and(|item| {
            item.id != scope.load(Ordering::Acquire) || item.at.elapsed() > TARGET_FRESHNESS
        }) {
            captured_scope = None;
        }

        if let Some(Request::Deliver {
            target,
            operation,
            text,
            claim,
            eligible,
            recover,
            phase,
            reply,
        }) = request
        {
            let outcome = targets
                .iter()
                .position(|(lease, _, _, _, _)| lease.as_ptr() == Arc::as_ptr(&target))
                .map_or(WriteOutcome::NotWritten, |index| {
                    let (_, identity, baseline, _, captured_scope) = targets.swap_remove(index);
                    if !active.load(Ordering::Acquire)
                        || !phase.pending()
                        || !eligible()
                        || captured_scope.is_some_and(|id| id != scope.load(Ordering::Acquire))
                        || text.is_empty()
                        || text.len() > MAX_DOCUMENT_UTF16 * 4
                        || !baseline.permits(operation)
                    {
                        return WriteOutcome::NotWritten;
                    }

                    return platform.write(
                        &identity,
                        &baseline,
                        operation,
                        &text,
                        || active.load(Ordering::Acquire) && phase.pending() && eligible(),
                        |proof| recover(proof),
                        || phase.claim(active, claim),
                    );
                });
            let _ = reply.send(outcome);
            continue;
        }

        let front = platform.foreground();
        let revision = epoch.load(Ordering::Acquire);
        let capture = match request {
            Some(Request::Capture {
                expected_pid,
                scope: requested,
                context,
                browser,
                reply,
            }) if !reply.is_closed() => {
                let mismatched =
                    expected_pid.is_some_and(|pid| front != Foreground::External(pid as i32));

                if mismatched || requested.is_some_and(|id| id != scope.load(Ordering::Acquire)) {
                    let _ = reply.send(CapturedTarget::unavailable());
                    continue;
                }
                let browser = browser.filter(CaptureAuthorization::is_current);
                Some((expected_pid, requested, context, browser, reply))
            }
            _ => None,
        };
        latest.refresh(front, revision, Instant::now(), capture.is_some(), |key| {
            platform.bind(key)
        });
        platform.poll();
        let stable = |platform: &native::Platform| {
            platform.foreground() == front && epoch.load(Ordering::Acquire) == revision
        };
        if !stable(&platform) {
            latest.bound = None;
        }
        if let Some((expected_pid, requested, context, browser, reply)) = capture {
            let mut captured = CapturedTarget::unavailable();
            let retained = captured_scope.as_ref().filter(|item| {
                expected_pid.is_none()
                    && requested == Some(item.id)
                    && revision == item.revision
                    && front == Foreground::Own
            });
            let bound = latest.bound.as_ref();
            let bound = if front == Foreground::Own && requested.is_some() {
                bound.or_else(|| retained.map(|old| &old.identity))
            } else {
                bound
            };
            if let Some(identity) = bound.cloned() {
                let mut identity = identity;

                let browser = browser
                    .as_ref()
                    .filter(|_| expected_pid.is_some())
                    .and_then(|authorization| {
                        authorization.freeze(|authorized| {
                            platform
                                .freeze_original(&mut identity, &|| {
                                    authorized()
                                        && active.load(Ordering::Acquire)
                                        && !reply.is_closed()
                                        && requested
                                            .is_some_and(|id| id == scope.load(Ordering::Acquire))
                                })
                                .then_some(())
                        })
                    });

                let read = if front == Foreground::Own && requested.is_some() {
                    platform.capture_retained(&identity)
                } else {
                    platform.capture(&identity)
                };

                platform.poll();
                if active.load(Ordering::Acquire)
                    && !reply.is_closed()
                    && stable(&platform)
                    && requested.is_none_or(|id| id == scope.load(Ordering::Acquire))
                {
                    let browser = browser.and_then(CapturedAuthorization::finish);

                    if browser.is_none() {
                        identity.discard_browser();
                    }
                    if let Some((selection, baseline)) = read {
                        let mut writing_context = if context.surrounding_text {
                            baseline.as_ref().map(Baseline::context).unwrap_or_default()
                        } else {
                            AskCompositionContext::default()
                        };

                        if context.app_metadata {
                            writing_context.source_app =
                                super::capture::app_identity(identity.pid()).and_then(|app| {
                                    openless_core::ask_context::AppMetadata::new(
                                        app.name.as_deref().unwrap_or_default(),
                                        app.bundle_id.as_deref(),
                                    )
                                });
                        }
                        captured =
                            lease_capture(&mut targets, &identity, selection, baseline, requested);
                        captured.context = writing_context;
                    }
                    if let (Some(_), Some(id)) = (expected_pid, requested) {
                        let browser = browser.and_then(CapturedAuthorization::finish);

                        if browser.is_none() {
                            identity.discard_browser();
                        }
                        captured_scope = Some(CapturedScope {
                            id,
                            revision,
                            at: Instant::now(),
                            identity: identity.clone(),

                            browser,
                        });
                    }
                }
            }
            let _ = reply.send(captured);
        }
    }
}

fn lease_capture(
    targets: &mut Vec<TargetLease>,
    identity: &native::Identity,
    selection: ExternalSelection,
    baseline: Option<Baseline>,
    scope: Option<u64>,
) -> CapturedTarget {
    let write_target = baseline.map(|baseline| {
        let lease = Arc::new(());
        targets.push((
            Arc::downgrade(&lease),
            identity.clone(),
            baseline,
            Instant::now(),
            scope,
        ));
        WriteTarget(lease)
    });
    CapturedTarget {
        selection,
        write_target,
        context: AskCompositionContext::default(),
    }
}

#[derive(PartialEq, Eq)]
struct Baseline {
    document: Vec<u16>,
    selection: Range<usize>,
}

impl Baseline {
    fn context(&self) -> AskCompositionContext {
        const SIDE_CHARS: usize = 300;
        let before = String::from_utf16(&self.document[..self.selection.start]).unwrap();
        let after = String::from_utf16(&self.document[self.selection.end..]).unwrap();
        AskCompositionContext {
            before: Some(
                before
                    .chars()
                    .rev()
                    .take(SIDE_CHARS)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect(),
            ),
            after: Some(after.chars().take(SIDE_CHARS).collect()),
            ..AskCompositionContext::default()
        }
    }

    fn new(document: Vec<u16>, selection: Range<usize>) -> Option<Self> {
        let selected = document.get(selection.clone())?;
        if document.len() > MAX_DOCUMENT_UTF16
            || char::decode_utf16(document.iter().copied()).any(|unit| unit.is_err())
            || !utf16_boundary(&document, selection.start)
            || !utf16_boundary(&document, selection.end)
            || selection_from_units(selected).is_none()
        {
            return None;
        }
        Some(Self {
            document,
            selection,
        })
    }

    fn permits(&self, operation: WriteOperation) -> bool {
        match operation {
            WriteOperation::Insert => self.selection.is_empty(),
            WriteOperation::Replace => !self.selection.is_empty(),
        }
    }

    fn expected(&self, text: &[u16]) -> Option<Vec<u16>> {
        let len = self.document.len() - self.selection.len() + text.len();
        if len > MAX_DOCUMENT_UTF16 {
            return None;
        }
        let mut result = Vec::with_capacity(len);
        result.extend_from_slice(&self.document[..self.selection.start]);
        result.extend_from_slice(text);
        result.extend_from_slice(&self.document[self.selection.end..]);
        Some(result)
    }

    fn selected(&self) -> &[u16] {
        &self.document[self.selection.clone()]
    }
}

fn utf16_boundary(units: &[u16], offset: usize) -> bool {
    units
        .get(offset)
        .is_none_or(|unit| !(0xDC00..=0xDFFF).contains(unit))
}

fn selection_from_units(units: &[u16]) -> Option<ExternalSelection> {
    if units.is_empty() {
        return Some(ExternalSelection::None);
    }
    if units.len() > MAX_SELECTION_UTF16 {
        return None;
    }
    let text = String::from_utf16(units).ok()?;
    (text.chars().count() <= MAX_SELECTION_SCALARS).then_some(ExternalSelection::Selected(text))
}

const PENDING: u8 = 0;
const AUTHORIZING: u8 = 1;
const WRITING: u8 = 2;
const DECLINED: u8 = 3;
const ABANDONED: u8 = 4;

#[derive(Default)]
struct DeliveryPhase(AtomicU8);

impl DeliveryPhase {
    fn pending(&self) -> bool {
        self.0.load(Ordering::Acquire) == PENDING
    }

    fn claim(&self, active: &AtomicBool, claim: Claim) -> Result<(), WriteOutcome> {
        if !active.load(Ordering::Acquire)
            || self
                .0
                .compare_exchange(PENDING, AUTHORIZING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err(WriteOutcome::NotWritten);
        }
        let (next, result) = if !claim() {
            (DECLINED, Err(WriteOutcome::Declined))
        } else if !active.load(Ordering::Acquire) {
            (ABANDONED, Err(WriteOutcome::NotWritten))
        } else {
            (WRITING, Ok(()))
        };
        self.0
            .compare_exchange(AUTHORIZING, next, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| WriteOutcome::NotWritten)?;
        result
    }

    fn abandon(&self) -> WriteOutcome {
        match self.0.swap(ABANDONED, Ordering::AcqRel) {
            WRITING => WriteOutcome::Unknown,
            DECLINED => WriteOutcome::Declined,
            _ => WriteOutcome::NotWritten,
        }
    }
}

struct AbandonOnDrop(Arc<DeliveryPhase>);

impl Drop for AbandonOnDrop {
    fn drop(&mut self) {
        self.0.abandon();
    }
}

#[cfg(test)]
#[path = "target/tests.rs"]
mod tests;
