//! Native Android microphone/PCM/DSP/archive adapter, no Tauri/Coordinator.
//!
//! The caller supplies a mandatory authorization callback that verifies the
//! originating user action and Android foreground-service eligibility. This
//! module also checks RECORD_AUDIO using the registered Application context; it
//! never requests permissions, opens an Activity or fabricates silent samples.
//! Android API contract: https://developer.android.com/reference/android/media/AudioRecord
//! Foreground restrictions: https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
//!
//! Extracted from src-tauri recorder/android_capture and core_adapters' recorder
//! path. Optional staged capture stays Unsupported (as on legacy Android).
#[path = "audio/archive.rs"]
mod archive;
#[cfg(target_os = "android")]
#[path = "audio/capture.rs"]
mod capture;

use archive::SessionArchive;
use futures_util::future::BoxFuture;
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendError, BackendErrorCode,
    DictationContext, DictationOutputTarget, RecordingArchive, RecordingEvent,
    RecordingProgressSink, SessionId,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

pub type AuthorizeCapture = Arc<dyn Fn(SessionId) -> Result<(), BackendError> + Send + Sync>;
const MAX_ACTIVE_RECORDER_ATTEMPTS: usize = 256;
const MAX_COMPLETED_RECORDER_TOMBSTONES: usize = 256;
struct AttemptState {
    active: HashMap<SessionId, Arc<StartReceipt>>,
    completed: HashSet<SessionId>,
    order: VecDeque<SessionId>,
}
/// Replay protection keeps active/unknown/quarantined identities indefinitely.
/// Only SDK-terminal attempts explicitly acknowledged by the host can move to
/// the bounded completed cache. Core session identities must never be reused.
struct SessionAttempts {
    active_limit: usize,
    completed_limit: usize,
    state: std::sync::Mutex<AttemptState>,
}
impl SessionAttempts {
    fn new(active_limit: usize, completed_limit: usize) -> Self {
        Self {
            active_limit,
            completed_limit,
            state: std::sync::Mutex::new(AttemptState {
                active: HashMap::new(),
                completed: HashSet::new(),
                order: VecDeque::new(),
            }),
        }
    }
    fn claim(&self, session: SessionId, truth: Arc<StartReceipt>) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| platform("recorder session ledger poisoned"))?;
        if state.active.contains_key(&session) || state.completed.contains(&session) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "duplicate recorder session attempt rejected",
            ));
        }
        if state.active.len() >= self.active_limit {
            // This sid is known absent under the same lock, and no Drop guard
            // or worker has been constructed. A direct native-port observer may
            // settle this immediate rejection; duplicates never get this proof.
            return Err(rejected_before_attempt());
        }
        state.active.insert(session, truth);
        Ok(())
    }
    fn acknowledge_host_settled(&self, session: SessionId) -> Result<(), BackendError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| platform("recorder session ledger poisoned"))?;
        if state.completed.contains(&session) {
            return Ok(());
        }
        let truth = state
            .active
            .get(&session)
            .ok_or_else(|| platform("unknown recorder attempt settlement"))?;
        if !truth.retire_allowed.load(Ordering::Acquire) {
            return Err(platform(
                "recorder resource outcome is active, unknown or quarantined",
            ));
        }
        state.active.remove(&session);
        state.completed.insert(session);
        state.order.push_back(session);
        while state.order.len() > self.completed_limit {
            if let Some(old) = state.order.pop_front() {
                state.completed.remove(&old);
            }
        }
        Ok(())
    }
}
pub type CaptureFault = Arc<dyn Fn(SessionId, BackendError) + Send + Sync>;
/// Session-owned resource teardown completion, not a stop request or timeout.
pub type CaptureReleased = Arc<dyn Fn(SessionId, Result<(), BackendError>) + Send + Sync>;
/// Proves this recorder attempt constructed no native resource. Not a generic
/// Core error/timeout, permission prompt result or speculative cancellation.
pub type CaptureUnopened = Arc<dyn Fn(SessionId) + Send + Sync>;
const PENDING: u8 = 0;
const OPENING: u8 = 1;
const NATIVE_OWNED: u8 = 2;
const UNOPENED_REPORTED: u8 = 3;
const RELEASE_REPORTED: u8 = 4;
struct StartReceipt {
    session: SessionId,
    unopened: CaptureUnopened,
    state: AtomicU8,
    retire_allowed: AtomicBool,
}
impl StartReceipt {
    fn new(session: SessionId, unopened: CaptureUnopened) -> Self {
        Self {
            session,
            unopened,
            state: AtomicU8::new(PENDING),
            retire_allowed: AtomicBool::new(false),
        }
    }
    fn begin_open(&self) -> bool {
        self.state
            .compare_exchange(PENDING, OPENING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    fn acquired(&self) {
        let _ =
            self.state
                .compare_exchange(OPENING, NATIVE_OWNED, Ordering::AcqRel, Ordering::Acquire);
    }
    fn notify_unopened(&self, expected: u8) -> bool {
        if self
            .state
            .compare_exchange(
                expected,
                UNOPENED_REPORTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }
        self.retire_allowed.store(true, Ordering::Release);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.unopened)(self.session)
        }));
        true
    }
    /// Cancellation may prove absence only before the worker claimed opening.
    fn cancel_before_open(&self) {
        self.notify_unopened(PENDING);
    }
    /// Worker-only proof after platform open returned no acquired object, or
    /// after the worker itself decided not to enter open at all.
    fn known_unopened_after_attempt(&self) {
        self.notify_unopened(OPENING);
    }
    fn released(&self) -> bool {
        loop {
            let state = self.state.load(Ordering::Acquire);
            if state != OPENING && state != NATIVE_OWNED {
                return false;
            }
            if self
                .state
                .compare_exchange(state, RELEASE_REPORTED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return true;
            }
        }
    }
}

type CleanupState = Arc<std::sync::Mutex<Option<Result<(), BackendError>>>>;
fn claim_native_open(truth: &StartReceipt, stop: &AtomicBool) -> Result<(), BackendError> {
    if !truth.begin_open() {
        return Err(platform(
            "capture startup canceled before native allocation",
        ));
    }
    if stop.load(Ordering::Acquire) {
        truth.known_unopened_after_attempt();
        return Err(platform(
            "capture startup canceled before native allocation",
        ));
    }
    Ok(())
}

/// Shared by the real platform gate and tests. Resource acquisition changes
/// Drop from release-on-exit to quarantine-unless-confirmed.
struct CaptureOwnership {
    gate: Arc<AtomicBool>,
    release_allowed: bool,
}
impl CaptureOwnership {
    fn acquire(gate: Arc<AtomicBool>) -> Result<Self, BackendError> {
        gate.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| platform("Android microphone owner is active or quarantined"))?;
        Ok(Self {
            gate,
            release_allowed: true,
        })
    }
    fn resources_acquired(&mut self) {
        self.release_allowed = false;
    }
    fn cleanup_confirmed(&mut self, success: bool) {
        self.release_allowed = success;
    }
}
impl Drop for CaptureOwnership {
    fn drop(&mut self) {
        if self.release_allowed {
            self.gate.store(false, Ordering::Release);
        }
    }
}
fn cleanup_outcome(state: &CleanupState) -> Result<(), BackendError> {
    state
        .lock()
        .ok()
        .and_then(|value| value.clone())
        .unwrap_or_else(|| Err(platform("Android native cleanup was not confirmed")))
}
/// A missing cleanup result after acquisition is unknown/quarantined, never
/// evidence that no object existed (including a poisoned cleanup-state lock).
fn open_failure_cleanup(
    acquired: bool,
    cleanup: &CleanupState,
) -> Option<Result<(), BackendError>> {
    acquired.then(|| cleanup_outcome(cleanup))
}
struct ReleaseRoute {
    session: SessionId,
    callback: CaptureReleased,
    reported: AtomicBool,
    truth: Arc<StartReceipt>,
}
impl ReleaseRoute {
    fn complete(&self, outcome: Result<(), BackendError>) {
        if !self.truth.released() || self.reported.swap(true, Ordering::AcqRel) {
            return;
        }
        self.truth
            .retire_allowed
            .store(outcome.is_ok(), Ordering::Release);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.callback)(self.session, outcome)
        }));
    }
}
/// Remains on the native worker; blocked Drop means no completion signal yet.
struct ReleasedResource<T> {
    resource: Option<T>,
    release: Arc<ReleaseRoute>,
    cleanup: CleanupState,
}
impl<T> Drop for ReleasedResource<T> {
    fn drop(&mut self) {
        drop(self.resource.take());
        self.release.complete(cleanup_outcome(&self.cleanup));
    }
}

fn platform(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message.into())
}
fn persistence(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence, message.into())
}
#[cfg(target_os = "android")]
fn permission() -> BackendError {
    BackendError::new(
        BackendErrorCode::PermissionDenied,
        "microphone permission has not been granted",
    )
}

/// A real Core recorder port. Authorization is intentionally not optional and
/// defaults cannot silently grant capture. data_root must be filesDir/OpenLess.
pub fn make_recorder(
    data_root: PathBuf,
    authorize: AuthorizeCapture,
    fault: CaptureFault,
    released: CaptureReleased,
    unopened: CaptureUnopened,
) -> Arc<NativeRecorder> {
    Arc::new(NativeRecorder {
        data_root,
        authorize,
        fault,
        released,
        unopened,
        attempts: SessionAttempts::new(
            MAX_ACTIVE_RECORDER_ATTEMPTS,
            MAX_COMPLETED_RECORDER_TOMBSTONES,
        ),
    })
}
/// One running-session fault, published before potentially blocking native
/// release. Both sinks must be non-blocking; stale-session rejection stays Core-owned.
struct FaultRoute {
    session: SessionId,
    progress: Arc<dyn RecordingProgressSink>,
    callback: CaptureFault,
    reported: AtomicBool,
}
impl FaultRoute {
    fn report(&self, error: BackendError) {
        if self.reported.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = self.progress.publish(RecordingEvent::Fatal(error.clone()));
        }));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.callback)(self.session, error)
        }));
    }
}

pub struct NativeRecorder {
    data_root: PathBuf,
    authorize: AuthorizeCapture,
    fault: CaptureFault,
    released: CaptureReleased,
    unopened: CaptureUnopened,
    attempts: SessionAttempts,
}

fn rejected_before_attempt() -> BackendError {
    let mut error = BackendError::new(
        BackendErrorCode::Busy,
        "unsettled recorder session ledger is full",
    );
    error.details = Some(serde_json::json!({"openlessNativeRecorder": {
        "schemaVersion": 1, "outcome": "rejectedBeforeAttempt", "reason": "unsettledLedgerFull"
    }}));
    error
}
impl NativeRecorder {
    /// Only RootObservedRecorder may call this on the direct error returned by
    /// THIS NativeRecorder.start. Never scan arbitrary Core/provider errors or
    /// match message strings to infer release/no-resource. Duplicate/poisoned
    /// attempts deliberately do not carry this proof.
    pub fn rejected_before_attempt(error: &BackendError) -> bool {
        error.code == BackendErrorCode::Busy
            && error.details.as_ref()
                == Some(&serde_json::json!({"openlessNativeRecorder": {
                    "schemaVersion": 1, "outcome": "rejectedBeforeAttempt", "reason": "unsettledLedgerFull"
                }}))
    }
    /// Call only AFTER the host registry truly settled this exact session's
    /// unopened or SDK-confirmed release result. Never acknowledge terminal UI
    /// state, stop request, blocked cleanup or quarantine. No callback runs under
    /// this ledger lock; a lifecycle receiver may acknowledge reentrantly.
    pub fn acknowledge_host_settled(&self, session: SessionId) -> Result<(), BackendError> {
        self.attempts.acknowledge_host_settled(session)
    }
}

fn validate_plan(context: &DictationContext) -> Result<(), BackendError> {
    if context
        .recording
        .microphone_device_name
        .as_ref()
        .is_some_and(|name| !name.trim().is_empty())
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "named Android microphone selection is not ported",
        ));
    }
    // Legacy Android did not have a real output-loopback stream. Do not claim
    // far-end DSP works merely because a desktop-only option was selected.
    if context.recording.audio_processing.echo_cancellation_enabled
        || !matches!(
            context.recording.audio_processing.dsp.aec_mode,
            openless_core::AecMode::Off
        )
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "Android playback-reference capture is not available in this recorder",
        ));
    }
    if context.recording.mute_during_recording {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "Android playback mute guard is not ported",
        ));
    }
    if context.recording.archive_required
        && (!context.recording.archive_enabled || !context.recording.archive_processed)
    {
        return Err(persistence(
            "required canonical recording archive is disabled",
        ));
    }
    Ok(())
}

struct StartupGuard {
    stop: Arc<AtomicBool>,
    armed: bool,
    truth: Option<Arc<StartReceipt>>,
}
impl Drop for StartupGuard {
    fn drop(&mut self) {
        if self.armed {
            self.stop.store(true, Ordering::Release);
            if let Some(truth) = &self.truth {
                truth.cancel_before_open();
            }
        }
    }
}

struct ActiveCapture {
    stop: Arc<AtomicBool>,
    done: Option<mpsc::Receiver<Result<(), BackendError>>>,
    archive: Option<Arc<SessionArchive>>,
}
impl Drop for ActiveCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl ActiveRecording for ActiveCapture {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|a| a.clone() as Arc<dyn RecordingArchive>)
    }
    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        self.stop.store(true, Ordering::Release);
        let done = self.done.take();
        Box::pin(async move {
            let done = done.ok_or_else(|| platform("recording stop already consumed"))?;
            // Never block the Android main thread. Bounded join does not release
            // the capture owner early; an OEM-stuck worker keeps its ownership.
            tokio::task::spawn_blocking(move || match done.recv_timeout(Duration::from_secs(3)) {
                Ok(result) => result,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    Err(platform("Android recording teardown is still pending"))
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(platform(
                    "Android recording worker terminated without finalization",
                )),
            })
            .await
            .map_err(|_| platform("join Android recording stop failed"))?
        })
    }
}

impl AudioRecorder for NativeRecorder {
    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        // A duplicate call must not emit a no-resource receipt that could
        // settle the first call's live capture under the same Core session.
        let truth = Arc::new(StartReceipt::new(session_id, Arc::clone(&self.unopened)));
        if let Err(error) = self.attempts.claim(session_id, Arc::clone(&truth)) {
            return Box::pin(async move { Err(error) });
        }
        let root = self.data_root.clone();
        let authorize = Arc::clone(&self.authorize);
        let fault = Arc::clone(&self.fault);
        let released = Arc::clone(&self.released);
        let stop = Arc::new(AtomicBool::new(false));
        // The future owns this guard even before its first poll. Dropping a
        // never-polled attempt is direct module proof of no native acquisition.
        let startup_guard = StartupGuard {
            stop: Arc::clone(&stop),
            armed: true,
            truth: Some(Arc::clone(&truth)),
        };
        Box::pin(async move {
            // Move the whole Drop guard, not just a copied field, into the
            // future's polled lifetime on every cfg (including host probes).
            let mut startup_guard = startup_guard;
            validate_plan(&context)?;
            if !root.is_absolute() {
                return Err(persistence("recording data root must be absolute"));
            }
            authorize(session_id)?;
            #[cfg(not(target_os = "android"))]
            {
                let _ = (root, fault, released, consumer, progress);
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Android AudioRecord requires Android",
                ));
            }
            #[cfg(target_os = "android")]
            {
                let worker_stop = Arc::clone(&stop);
                let (startup_tx, startup_rx) = mpsc::sync_channel(1);
                let (done_tx, done_rx) = mpsc::channel();
                let (accept_tx, accept_rx) = mpsc::sync_channel(1);
                let worker_progress = Arc::clone(&progress);
                let release_route = Arc::new(ReleaseRoute {
                    session: session_id,
                    callback: released,
                    reported: AtomicBool::new(false),
                    truth: Arc::clone(&truth),
                });
                let fault_route = Arc::new(FaultRoute {
                    session: session_id,
                    progress: Arc::clone(&progress),
                    callback: fault,
                    reported: AtomicBool::new(false),
                });
                std::thread::Builder::new()
                    .name("openless-native-audio".into())
                    .spawn(move || {
                        let mut accepted = false;
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            // Revalidate at actual worker dispatch, not only when
                            // the async start future was polled by Core.
                            if let Err(error) = authorize(session_id) {
                                truth.cancel_before_open();
                                let _ = startup_tx.send(Err(error.clone()));
                                return Err(error);
                            }
                            claim_native_open(&truth, &worker_stop)?;
                            let record = match capture::Record::open(
                                context.recording.audio_processing.dsp,
                                || authorize(session_id),
                                &worker_stop,
                            ) {
                                Ok(record) => {
                                    truth.acquired();
                                    ReleasedResource {
                                        cleanup: record.cleanup_state(),
                                        resource: Some(record),
                                        release: Arc::clone(&release_route),
                                    }
                                }
                                Err(failure) => {
                                    // A partial setup reports its verified cleanup
                                    // result before startErr; None means platform
                                    // construction acquired no resource at all.
                                    if let Some(outcome) = failure.cleanup {
                                        release_route.complete(outcome);
                                    } else {
                                        truth.known_unopened_after_attempt();
                                    }
                                    let _ = startup_tx.send(Err(failure.error.clone()));
                                    return Err(failure.error);
                                }
                            };
                            if worker_stop.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            let plan = &context.recording;
                            let permanent = matches!(
                                context.output_target,
                                DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided
                            );
                            let archive = if plan.archive_enabled
                                && (plan.archive_processed || plan.archive_raw)
                            {
                                match SessionArchive::create(
                                    root,
                                    &session_id.to_string(),
                                    permanent,
                                    plan.archive_processed || plan.archive_raw,
                                    plan.archive_processed && plan.archive_raw,
                                ) {
                                    Ok(archive) => Some(Arc::new(archive)),
                                    Err(error) if plan.archive_required => {
                                        let _ = startup_tx.send(Err(error.clone()));
                                        return Err(error);
                                    }
                                    // Optional debug archive failure does not invent
                                    // a functional archive or prevent microphone use.
                                    Err(_) => None,
                                }
                            } else {
                                None
                            };
                            if startup_tx.send(Ok(archive.clone())).is_err() {
                                if let Some(archive) = &archive {
                                    let _ = archive.discard_now();
                                }
                                return Ok(());
                            }
                            // The startup receiver lives in spawn_blocking, so a
                            // successful send alone does NOT prove Core received
                            // ActiveRecording. The unique accept sender lives only
                            // in the async start future and drops on cancellation.
                            if let Err(error) = await_acceptance(accept_rx, archive.as_deref()) {
                                return Err(error);
                            }
                            accepted = true;
                            let mut pipeline = Pipeline::new(
                                plan.audio_processing,
                                consumer,
                                worker_progress,
                                archive.clone(),
                            );
                            pipeline.processed_main = plan.archive_processed;
                            run_capture(
                                record,
                                Arc::clone(&worker_stop),
                                &mut pipeline,
                                Arc::clone(&fault_route),
                            )
                        }))
                        .unwrap_or_else(|_| {
                            // If setup claimed OPENING, unwinding is not proof
                            // of no allocation. Partial RAII has finished by
                            // this catch boundary, but its result may be unknown;
                            // preserve FGS/owner safety with a typed quarantine.
                            if truth.state.load(Ordering::Acquire) == OPENING {
                                release_route.complete(Err(platform(
                                    "native setup cleanup state unknown after panic",
                                )));
                            }
                            Err(platform("Android recording worker panicked"))
                        });
                        // A panic before open cannot make a later worker open:
                        // close only a still-PENDING attempt, never OPENING.
                        truth.cancel_before_open();
                        if let Err(error) = &result {
                            if accepted {
                                fault_route.report(error.clone());
                            }
                        }
                        let _ = done_tx.send(result);
                    })
                    .map_err(|_| platform("Android audio worker could not be created"))?;
                // Startup can itself wait in an OEM's platform constructor. Do
                // not hold the async executor. Cancellation drops the unique
                // acceptance sender; the late worker cleans its unaccepted archive.
                let archive = tokio::task::spawn_blocking(move || {
                    startup_rx
                        .recv()
                        .map_err(|_| platform("Android audio startup worker terminated"))
                })
                .await
                .map_err(|_| platform("join Android audio startup failed"))??;
                let archive = archive?;
                // No suspension between the handshake and returning the owned
                // handle. A caller dropping the returned handle requests stop,
                // but that is not an unaccepted-start archive cleanup.
                accept_tx
                    .send(())
                    .map_err(|_| platform("Android recording startup acceptance expired"))?;
                startup_guard.armed = false;
                Ok(Box::new(ActiveCapture {
                    stop,
                    done: Some(done_rx),
                    archive,
                }) as Box<dyn ActiveRecording>)
            }
        })
    }
}

fn await_acceptance(
    accept: mpsc::Receiver<()>,
    archive: Option<&SessionArchive>,
) -> Result<(), BackendError> {
    await_acceptance_for(accept, archive, Duration::from_secs(5))
}
fn await_acceptance_for(
    accept: mpsc::Receiver<()>,
    archive: Option<&SessionArchive>,
    timeout: Duration,
) -> Result<(), BackendError> {
    if accept.recv_timeout(timeout).is_ok() {
        return Ok(());
    }
    if let Some(archive) = archive {
        archive.discard_now()?;
    }
    Err(platform("Android recording startup was not accepted"))
}

/// Pure read-loop liveness model: zero reads are not fabricated silence.
struct PcmDeadline {
    started: Instant,
    last_pcm: Option<Instant>,
}
impl PcmDeadline {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            last_pcm: None,
        }
    }
    fn note(&mut self, now: Instant) {
        self.last_pcm = Some(now);
    }
    fn expired(&self, now: Instant) -> bool {
        match self.last_pcm {
            Some(last) => now.saturating_duration_since(last) >= Duration::from_secs(3),
            None => now.saturating_duration_since(self.started) >= Duration::from_secs(5),
        }
    }
}

/// The device read loop never performs DSP or disk I/O. A bounded queue
/// makes overload explicit rather than growing memory or silently losing PCM.
#[cfg(target_os = "android")]
fn run_capture(
    record: ReleasedResource<capture::Record>,
    stop: Arc<AtomicBool>,
    pipeline: &mut Pipeline,
    fault: Arc<FaultRoute>,
) -> Result<(), BackendError> {
    let _stop_on_exit = StartupGuard {
        stop: Arc::clone(&stop),
        armed: true,
        truth: None,
    };
    let (frames_tx, frames_rx) = mpsc::sync_channel::<Vec<f32>>(32);
    let (result_tx, result_rx) = mpsc::channel();
    let read_stop = Arc::clone(&stop);
    let read_fault = Arc::clone(&fault);
    std::thread::Builder::new()
        .name("openless-native-pcm".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                record
                    .resource
                    .as_ref()
                    .expect("owned recording resource")
                    .pump(&read_stop, |samples| {
                        frames_tx.try_send(samples.to_vec()).map_err(|_| {
                            platform("bounded Android PCM queue unavailable or overloaded")
                        })
                    })
            }))
            .unwrap_or_else(|_| Err(platform("Android PCM reader panicked")));
            if let Err(error) = &result {
                read_fault.report(error.clone());
            }
            drop(frames_tx);
            let cleanup = Arc::clone(&record.cleanup);
            drop(record); // failed release quarantines owner; blocked release sends nothing.
            let _ = result_tx.send(result.and(cleanup_outcome(&cleanup)));
        })
        .map_err(|_| platform("Android PCM worker could not be created"))?;
    let mut processing = Ok(());
    while let Ok(samples) = frames_rx.recv() {
        if processing.is_ok() {
            if let Err(error) = pipeline.frame(&samples, capture::RATE) {
                fault.report(error.clone());
                processing = Err(error);
                stop.store(true, Ordering::Release);
            }
        }
        // On failure continue draining the bounded queue so the native reader
        // cannot be held alive by a blocked sender. Never deliver partial extras.
    }
    let captured = result_rx
        .recv()
        .map_err(|_| platform("Android PCM reader ended without status"))?;
    let finalized = pipeline.finish();
    if let Err(error) = &finalized {
        fault.report(error.clone());
    }
    processing.and(captured).and(finalized)
}

/// Pure PCM/processing/archive stage shared with capture and injected tests.
struct Pipeline {
    processed: openless_core::AudioProcessor,
    raw: openless_core::PcmNormalizer,
    consumer: Arc<dyn AudioConsumer>,
    progress: Arc<dyn RecordingProgressSink>,
    archive: Option<Arc<SessionArchive>>,
    processed_main: bool,
    started: Instant,
    last_progress: Duration,
    delivered: u64,
}
impl Pipeline {
    fn new(
        config: openless_core::AudioProcessingConfig,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
        archive: Option<Arc<SessionArchive>>,
    ) -> Self {
        Self {
            processed: openless_core::AudioProcessor::new(config),
            raw: Default::default(),
            consumer,
            progress,
            archive,
            processed_main: true,
            started: Instant::now(),
            last_progress: Duration::ZERO,
            delivered: 0,
        }
    }
    fn frame(&mut self, samples: &[f32], rate: u32) -> Result<(), BackendError> {
        let raw = self.raw.process(samples, 1, rate);
        let chunk = self.processed.process(samples, 1, rate);
        if let Some(archive) = &self.archive {
            let main = if self.processed_main {
                chunk.as_ref()
            } else {
                raw.as_ref()
            };
            archive.append(
                main.map(|c| c.pcm_i16_le.as_slice()),
                raw.as_ref().map(|c| c.pcm_i16_le.as_slice()),
            )?;
        }
        if let Some(chunk) = chunk {
            self.deliver(&chunk)?;
        }
        Ok(())
    }
    fn deliver(&mut self, chunk: &openless_core::NormalizedPcmChunk) -> Result<(), BackendError> {
        if chunk.pcm_i16_le.len() % 2 != 0 {
            return Err(platform("DSP produced unaligned canonical PCM"));
        }
        self.consumer.consume_pcm_chunk(&chunk.pcm_i16_le);
        self.delivered += chunk.pcm_i16_le.len() as u64;
        let elapsed = self.started.elapsed();
        if elapsed.saturating_sub(self.last_progress) >= Duration::from_millis(40)
            || self.last_progress == Duration::ZERO
        {
            self.last_progress = elapsed;
            self.progress.publish_level(
                elapsed.as_millis().min(u128::from(u64::MAX)) as u64,
                chunk.level,
            )?;
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<(), BackendError> {
        let tail = self.processed.finish();
        let result = if let Some(tail) = tail {
            if self.processed_main {
                if let Some(archive) = &self.archive {
                    archive.append(Some(&tail.pcm_i16_le), None)?;
                }
            }
            self.deliver(&tail)
        } else {
            Ok(())
        };
        if let Some(archive) = &self.archive {
            if let Err(error) = &result {
                archive.fail(error);
            }
            archive.finalize()?;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    fn acquired_truth(session: SessionId) -> Arc<StartReceipt> {
        let truth = Arc::new(StartReceipt::new(
            session,
            Arc::new(|_| panic!("owned resource cannot be unopened")),
        ));
        assert!(truth.begin_open());
        truth.acquired();
        truth
    }
    struct Consumer(Mutex<Vec<u8>>);
    impl AudioConsumer for Consumer {
        fn consume_pcm_chunk(&self, bytes: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(bytes);
        }
    }
    struct Progress(Mutex<Vec<f32>>);
    impl RecordingProgressSink for Progress {
        fn publish_level(&self, _: u64, level: f32) -> Result<(), BackendError> {
            self.0.lock().unwrap().push(level);
            Ok(())
        }
    }
    fn receipt_fixture(
        session: SessionId,
    ) -> (
        Arc<StartReceipt>,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<ReleaseRoute>,
    ) {
        use std::sync::atomic::AtomicUsize;
        let unopened = Arc::new(AtomicUsize::new(0));
        let released = Arc::new(AtomicUsize::new(0));
        let no = unopened.clone();
        let yes = released.clone();
        let truth = Arc::new(StartReceipt::new(
            session,
            Arc::new(move |id| {
                assert_eq!(id, session);
                no.fetch_add(1, Ordering::AcqRel);
            }),
        ));
        let route = Arc::new(ReleaseRoute {
            session,
            truth: truth.clone(),
            reported: AtomicBool::new(false),
            callback: Arc::new(move |id, _| {
                assert_eq!(id, session);
                yes.fetch_add(1, Ordering::AcqRel);
            }),
        });
        (truth, unopened, released, route)
    }
    fn valid_context() -> DictationContext {
        let mut context = DictationContext::default();
        context.recording.microphone_device_name = None;
        context.recording.mute_during_recording = false;
        context.recording.audio_processing = Default::default();
        context.recording.archive_required = false;
        context
    }
    #[test]
    fn duplicate_actual_recorder_start_cannot_settle_the_first_attempt() {
        use std::sync::atomic::AtomicUsize;
        let count = Arc::new(AtomicUsize::new(0));
        let out = count.clone();
        let session = SessionId::new();
        let recorder = make_recorder(
            std::env::temp_dir(),
            Arc::new(|_| panic!("first attempt is not polled")),
            Arc::new(|_, _| panic!("no running fault")),
            Arc::new(|_, _| panic!("no resource release")),
            Arc::new(move |id| {
                assert_eq!(id, session);
                out.fetch_add(1, Ordering::AcqRel);
            }),
        );
        let args = || {
            (
                Arc::new(valid_context()),
                Arc::new(Consumer(Mutex::new(Vec::new()))),
                Arc::new(Progress(Mutex::new(Vec::new()))),
            )
        };
        let (context, consumer, progress) = args();
        let first = recorder.start(session, context, consumer, progress);
        let (context, consumer, progress) = args();
        assert!(tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(recorder.start(session, context, consumer, progress))
            .is_err());
        assert_eq!(
            count.load(Ordering::Acquire),
            0,
            "duplicate must not settle the still-owned first future"
        );
        drop(first);
        assert_eq!(count.load(Ordering::Acquire), 1);
        let (context, consumer, progress) = args();
        assert!(tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(recorder.start(session, context, consumer, progress))
            .is_err());
        assert_eq!(
            count.load(Ordering::Acquire),
            1,
            "settled identities are not recycled or re-notified"
        );
    }
    #[test]
    fn session_attempt_ledger_is_bounded_and_never_recycles_unknown_or_completed_ids() {
        let ledger = SessionAttempts::new(2, 2);
        let a = SessionId::new();
        let b = SessionId::new();
        ledger.claim(a, acquired_truth(a)).unwrap();
        ledger.claim(b, acquired_truth(b)).unwrap();
        let extra = SessionId::new();
        assert!(ledger.claim(extra, acquired_truth(extra)).is_err());
        assert!(ledger.claim(a, acquired_truth(a)).is_err());
        assert!(ledger.claim(b, acquired_truth(b)).is_err());
        assert_eq!(ledger.state.lock().unwrap().active.len(), 2);
    }
    #[test]
    fn concurrent_duplicate_claims_admit_only_one_attempt() {
        let ledger = Arc::new(SessionAttempts::new(16, 16));
        let session = SessionId::new();
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let ledger = ledger.clone();
                std::thread::spawn(move || ledger.claim(session, acquired_truth(session)).is_ok())
            })
            .collect();
        assert_eq!(
            threads
                .into_iter()
                .map(|t| usize::from(t.join().unwrap()))
                .sum::<usize>(),
            1
        );
    }
    #[test]
    fn sdk_terminal_requires_explicit_host_ack_before_active_slot_recycles() {
        let ledger = SessionAttempts::new(1, 2);
        let a = SessionId::new();
        let (truth, _, _, _) = receipt_fixture(a);
        ledger.claim(a, truth.clone()).unwrap();
        assert!(ledger.acknowledge_host_settled(a).is_err());
        truth.cancel_before_open(); // Exact SDK no-object terminal, host has not settled yet.
        let b = SessionId::new();
        let full = ledger.claim(b, acquired_truth(b)).unwrap_err();
        assert!(NativeRecorder::rejected_before_attempt(&full));
        let duplicate = ledger.claim(a, acquired_truth(a)).unwrap_err();
        assert!(!NativeRecorder::rejected_before_attempt(&duplicate));
        assert!(!NativeRecorder::rejected_before_attempt(
            &BackendError::new(BackendErrorCode::Busy, full.message.clone())
        ));
        ledger.acknowledge_host_settled(a).unwrap();
        ledger.claim(b, acquired_truth(b)).unwrap();
        assert!(ledger.claim(a, acquired_truth(a)).is_err());
    }
    #[test]
    fn normal_settled_recordings_continue_far_beyond_bounded_tombstone_capacity() {
        use std::sync::atomic::AtomicUsize;
        let count = Arc::new(AtomicUsize::new(0));
        let out = count.clone();
        let recorder = make_recorder(
            std::env::temp_dir(),
            Arc::new(|_| Err(permission_for_test())),
            Arc::new(|_, _| panic!("no runtime")),
            Arc::new(|_, _| panic!("no native object")),
            Arc::new(move |_| {
                out.fetch_add(1, Ordering::AcqRel);
            }),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for _ in 0..(MAX_COMPLETED_RECORDER_TOMBSTONES * 3) {
            let sid = SessionId::new();
            assert!(runtime
                .block_on(recorder.start(
                    sid,
                    Arc::new(valid_context()),
                    Arc::new(Consumer(Mutex::new(Vec::new()))),
                    Arc::new(Progress(Mutex::new(Vec::new())))
                ))
                .is_err());
            // Parent has consumed the exact unopened receipt and settled registry.
            recorder.acknowledge_host_settled(sid).unwrap();
        }
        assert_eq!(
            count.load(Ordering::Acquire),
            MAX_COMPLETED_RECORDER_TOMBSTONES * 3
        );
        let state = recorder.attempts.state.lock().unwrap();
        assert!(state.active.is_empty());
        assert_eq!(state.completed.len(), MAX_COMPLETED_RECORDER_TOMBSTONES);
        assert_eq!(state.order.len(), MAX_COMPLETED_RECORDER_TOMBSTONES);
    }
    #[test]
    fn active_and_quarantined_identities_survive_completed_tombstone_pruning() {
        let ledger = SessionAttempts::new(3, 2);
        let active = SessionId::new();
        let unknown = acquired_truth(active);
        ledger.claim(active, unknown).unwrap();
        let quarantined = SessionId::new();
        let (truth, _, _, route) = receipt_fixture(quarantined);
        ledger.claim(quarantined, truth.clone()).unwrap();
        assert!(truth.begin_open());
        route.complete(Err(platform("release unknown")));
        for _ in 0..20 {
            let sid = SessionId::new();
            let (truth, _, _, _) = receipt_fixture(sid);
            ledger.claim(sid, truth.clone()).unwrap();
            truth.cancel_before_open();
            ledger.acknowledge_host_settled(sid).unwrap();
        }
        assert!(ledger.acknowledge_host_settled(active).is_err());
        assert!(ledger.acknowledge_host_settled(quarantined).is_err());
        let state = ledger.state.lock().unwrap();
        assert!(state.active.contains_key(&active));
        assert!(state.active.contains_key(&quarantined));
        assert_eq!(state.completed.len(), 2);
    }
    #[test]
    fn lifecycle_callback_can_acknowledge_its_own_recorder_without_ledger_deadlock() {
        use std::sync::Weak;
        let holder: Arc<Mutex<Option<Weak<NativeRecorder>>>> = Arc::new(Mutex::new(None));
        let target = holder.clone();
        let recorder = make_recorder(
            std::env::temp_dir(),
            Arc::new(|_| Err(permission_for_test())),
            Arc::new(|_, _| panic!("no runtime")),
            Arc::new(|_, _| panic!("no native object")),
            Arc::new(move |sid| {
                let weak = target.lock().unwrap().clone().unwrap();
                weak.upgrade()
                    .unwrap()
                    .acknowledge_host_settled(sid)
                    .unwrap();
            }),
        );
        *holder.lock().unwrap() = Some(Arc::downgrade(&recorder));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let sid = SessionId::new();
        assert!(runtime
            .block_on(recorder.start(
                sid,
                Arc::new(valid_context()),
                Arc::new(Consumer(Mutex::new(Vec::new()))),
                Arc::new(Progress(Mutex::new(Vec::new())))
            ))
            .is_err());
        assert!(recorder.attempts.state.lock().unwrap().active.is_empty());
    }
    #[test]
    fn constructor_attempt_with_no_returned_object_is_unknown_not_unopened() {
        let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
        assert!(truth.begin_open());
        let gate = Arc::new(AtomicBool::new(false));
        {
            let mut owner = CaptureOwnership::acquire(gate.clone()).unwrap();
            // Exactly the production boundary immediately before new_object.
            owner.resources_acquired();
        }
        let cleanup: CleanupState = Arc::new(Mutex::new(None));
        route.complete(open_failure_cleanup(true, &cleanup).unwrap());
        truth.known_unopened_after_attempt();
        assert!(gate.load(Ordering::Acquire));
        assert!(CaptureOwnership::acquire(gate).is_err());
        assert_eq!(unopened.load(Ordering::Acquire), 0);
        assert_eq!(released.load(Ordering::Acquire), 1);
    }
    #[test]
    fn never_polled_actual_recorder_future_reports_unopened_only_when_dropped() {
        use std::sync::atomic::AtomicUsize;
        let count = Arc::new(AtomicUsize::new(0));
        let observed = count.clone();
        let session = SessionId::new();
        let recorder = make_recorder(
            std::env::temp_dir(),
            Arc::new(|_| panic!("never polled")),
            Arc::new(|_, _| panic!("no running recorder")),
            Arc::new(|_, _| panic!("no native object")),
            Arc::new(move |id| {
                assert_eq!(id, session);
                observed.fetch_add(1, Ordering::AcqRel);
            }),
        );
        let future = recorder.start(
            session,
            Arc::new(valid_context()),
            Arc::new(Consumer(Mutex::new(Vec::new()))),
            Arc::new(Progress(Mutex::new(Vec::new()))),
        );
        assert_eq!(count.load(Ordering::Acquire), 0);
        drop(future);
        assert_eq!(count.load(Ordering::Acquire), 1);
    }
    #[test]
    fn early_validation_and_authorization_failures_have_exact_no_resource_receipts() {
        use std::sync::atomic::AtomicUsize;
        for kind in 0..3 {
            let count = Arc::new(AtomicUsize::new(0));
            let observed = count.clone();
            let attempts = Arc::new(AtomicUsize::new(0));
            let called = attempts.clone();
            let session = SessionId::new();
            let mut context = valid_context();
            if kind == 0 {
                context.recording.mute_during_recording = true;
            }
            let root = if kind == 1 {
                PathBuf::from("relative-root")
            } else {
                std::env::temp_dir()
            };
            let recorder = make_recorder(
                root,
                Arc::new(move |_| {
                    called.fetch_add(1, Ordering::AcqRel);
                    Err(permission_for_test())
                }),
                Arc::new(|_, _| panic!("preflight has no runtime fault")),
                Arc::new(|_, _| panic!("preflight has no resource release")),
                Arc::new(move |id| {
                    assert_eq!(id, session);
                    observed.fetch_add(1, Ordering::AcqRel);
                }),
            );
            let result = tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(recorder.start(
                    session,
                    Arc::new(context),
                    Arc::new(Consumer(Mutex::new(Vec::new()))),
                    Arc::new(Progress(Mutex::new(Vec::new()))),
                ));
            assert!(result.is_err());
            assert_eq!(count.load(Ordering::Acquire), 1);
            assert_eq!(
                attempts.load(Ordering::Acquire),
                if kind == 2 { 1 } else { 0 }
            );
        }
    }
    fn permission_for_test() -> BackendError {
        BackendError::new(
            BackendErrorCode::PermissionDenied,
            "fixture authorization denied",
        )
    }
    #[test]
    fn dropped_pending_future_closes_claim_before_a_late_worker_can_allocate() {
        use std::{
            future::Future,
            task::{Context, Poll},
        };
        let (truth, unopened, released, _) = receipt_fixture(SessionId::new());
        let stop = Arc::new(AtomicBool::new(false));
        let guard = StartupGuard {
            stop: stop.clone(),
            armed: true,
            truth: Some(truth.clone()),
        };
        let mut future = Box::pin(async move {
            let _owned_guard = guard;
            std::future::pending::<()>().await;
        });
        let waker = futures_util::task::noop_waker_ref();
        let mut cx = Context::from_waker(waker);
        assert!(matches!(future.as_mut().poll(&mut cx), Poll::Pending));
        drop(future);
        assert!(claim_native_open(&truth, &stop).is_err());
        assert_eq!(unopened.load(Ordering::Acquire), 1);
        assert_eq!(released.load(Ordering::Acquire), 0);
        assert!(!truth.begin_open());
    }
    #[test]
    fn cancellation_during_unknown_blocking_open_never_claims_unopened() {
        let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
        let stop = Arc::new(AtomicBool::new(false));
        claim_native_open(&truth, &stop).unwrap();
        drop(StartupGuard {
            stop,
            armed: true,
            truth: Some(truth.clone()),
        });
        assert_eq!(unopened.load(Ordering::Acquire), 0);
        assert_eq!(released.load(Ordering::Acquire), 0);
        // The slow open later succeeds: only its actual cleanup result may settle it.
        truth.acquired();
        route.complete(Ok(()));
        truth.known_unopened_after_attempt();
        assert_eq!(unopened.load(Ordering::Acquire), 0);
        assert_eq!(released.load(Ordering::Acquire), 1);
    }
    #[test]
    fn canceled_worker_before_construction_can_prove_no_resource_without_release() {
        let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
        let stop = Arc::new(AtomicBool::new(false));
        assert!(truth.begin_open());
        stop.store(true, Ordering::Release);
        // The platform's preconstruction cancellation branch returns acquired=false.
        let cleanup: CleanupState = Arc::new(Mutex::new(None));
        assert!(open_failure_cleanup(false, &cleanup).is_none());
        truth.known_unopened_after_attempt();
        route.complete(Ok(()));
        assert_eq!(unopened.load(Ordering::Acquire), 1);
        assert_eq!(released.load(Ordering::Acquire), 0);
    }
    #[test]
    fn partial_or_unknown_cleanup_is_never_misclassified_as_unopened() {
        for outcome in [
            None,
            Some(Ok(())),
            Some(Err(platform("fixture cleanup failed"))),
        ] {
            let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
            assert!(truth.begin_open());
            let cleanup: CleanupState = Arc::new(Mutex::new(outcome));
            let result =
                open_failure_cleanup(true, &cleanup).expect("a native object was acquired");
            route.complete(result);
            truth.known_unopened_after_attempt();
            truth.cancel_before_open();
            assert_eq!(unopened.load(Ordering::Acquire), 0);
            assert_eq!(released.load(Ordering::Acquire), 1);
        }
    }
    #[test]
    fn unknown_opening_after_setup_panic_is_quarantined_not_unopened() {
        let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
        assert!(truth.begin_open());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            panic!("fixture setup panic")
        }));
        assert!(result.is_err());
        route.complete(Err(platform("setup cleanup unknown")));
        truth.cancel_before_open();
        truth.known_unopened_after_attempt();
        assert_eq!(unopened.load(Ordering::Acquire), 0);
        assert_eq!(released.load(Ordering::Acquire), 1);
    }
    #[test]
    fn before_open_panic_or_callback_panic_cannot_reopen_or_duplicate_receipts() {
        use std::sync::atomic::AtomicUsize;
        let count = Arc::new(AtomicUsize::new(0));
        let out = count.clone();
        let truth = StartReceipt::new(
            SessionId::new(),
            Arc::new(move |_| {
                out.fetch_add(1, Ordering::AcqRel);
                panic!("fixture receiver panic");
            }),
        );
        truth.cancel_before_open();
        truth.cancel_before_open();
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert!(!truth.begin_open());
    }
    #[test]
    fn competing_receipts_cannot_report_both_no_resource_and_release() {
        for _ in 0..64 {
            let (truth, unopened, released, route) = receipt_fixture(SessionId::new());
            let cancel = truth.clone();
            let worker = truth.clone();
            let first = std::thread::spawn(move || cancel.cancel_before_open());
            let second = std::thread::spawn(move || {
                if worker.begin_open() {
                    worker.acquired();
                    route.complete(Ok(()));
                }
            });
            first.join().unwrap();
            second.join().unwrap();
            assert_eq!(
                unopened.load(Ordering::Acquire) + released.load(Ordering::Acquire),
                1
            );
        }
    }
    #[test]
    fn resource_release_callback_occurs_only_after_actual_drop_returns() {
        use std::sync::atomic::AtomicUsize;
        struct BlockedResource {
            entered: mpsc::Sender<()>,
            allow: mpsc::Receiver<()>,
            released: Arc<AtomicBool>,
            cleanup: CleanupState,
        }
        impl Drop for BlockedResource {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.allow.recv().unwrap();
                self.released.store(true, Ordering::Release);
                *self.cleanup.lock().unwrap() = Some(Ok(()));
            }
        }
        let cleanup: CleanupState = Arc::new(Mutex::new(None));
        let session = SessionId::new();
        let count = Arc::new(AtomicUsize::new(0));
        let actually_released = Arc::new(AtomicBool::new(false));
        let observed = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let (allow_tx, allow_rx) = mpsc::channel();
        let count_callback = count.clone();
        let released_callback = actually_released.clone();
        let observed_callback = observed.clone();
        let route = Arc::new(ReleaseRoute {
            session,
            reported: AtomicBool::new(false),
            truth: acquired_truth(session),
            callback: Arc::new(move |id, outcome| {
                assert!(outcome.is_ok());
                assert!(released_callback.load(Ordering::Acquire));
                count_callback.fetch_add(1, Ordering::AcqRel);
                observed_callback.lock().unwrap().push(id);
            }),
        });
        let resource = ReleasedResource {
            resource: Some(BlockedResource {
                entered: entered_tx,
                allow: allow_rx,
                released: actually_released,
                cleanup: cleanup.clone(),
            }),
            cleanup,
            release: route.clone(),
        };
        let thread = std::thread::spawn(move || drop(resource));
        entered_rx.recv().unwrap();
        assert_eq!(
            count.load(Ordering::Acquire),
            0,
            "a stop wait timeout cannot announce blocked release"
        );
        allow_tx.send(()).unwrap();
        thread.join().unwrap();
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert_eq!(*observed.lock().unwrap(), vec![session]);
        route.complete(Ok(()));
        assert_eq!(count.load(Ordering::Acquire), 1);
    }
    #[test]
    fn release_routes_are_not_shared_between_recording_sessions() {
        let first = SessionId::new();
        let second = SessionId::new();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let make_route = |session| {
            let out = observed.clone();
            Arc::new(ReleaseRoute {
                session,
                reported: AtomicBool::new(false),
                truth: acquired_truth(session),
                callback: Arc::new(move |id, outcome| {
                    assert!(outcome.is_ok());
                    out.lock().unwrap().push(id);
                }),
            })
        };
        let a = make_route(first);
        let b = make_route(second);
        a.complete(Ok(()));
        a.complete(Ok(()));
        assert_eq!(*observed.lock().unwrap(), vec![first]);
        b.complete(Ok(()));
        assert_eq!(*observed.lock().unwrap(), vec![first, second]);
    }
    #[test]
    fn cleanup_failure_retains_capture_gate_and_emits_error_not_demote_success() {
        struct FailedRelease {
            owner: CaptureOwnership,
            cleanup: CleanupState,
        }
        impl Drop for FailedRelease {
            fn drop(&mut self) {
                self.owner.cleanup_confirmed(false);
                *self.cleanup.lock().unwrap() = Some(Err(platform("fixture SDK release failed")));
            }
        }
        let gate = Arc::new(AtomicBool::new(false));
        let mut owner = CaptureOwnership::acquire(gate.clone()).unwrap();
        owner.resources_acquired();
        let cleanup: CleanupState = Arc::new(Mutex::new(None));
        let observed = Arc::new(Mutex::new(Vec::new()));
        let out = observed.clone();
        let session = SessionId::new();
        let route = Arc::new(ReleaseRoute {
            session,
            reported: AtomicBool::new(false),
            truth: acquired_truth(session),
            callback: Arc::new(move |id, result| {
                out.lock().unwrap().push((id, result.is_ok()));
            }),
        });
        drop(ReleasedResource {
            resource: Some(FailedRelease {
                owner,
                cleanup: cleanup.clone(),
            }),
            cleanup,
            release: route.clone(),
        });
        assert!(
            gate.load(Ordering::Acquire),
            "owner Drop must not clear a quarantined gate"
        );
        assert!(
            CaptureOwnership::acquire(gate.clone()).is_err(),
            "new capture must remain blocked"
        );
        assert_eq!(*observed.lock().unwrap(), vec![(session, false)]);
        route.complete(Ok(()));
        assert_eq!(*observed.lock().unwrap(), vec![(session, false)]);
    }
    #[test]
    fn successful_sdk_cleanup_releases_gate_and_missing_confirmation_fails_closed() {
        let gate = Arc::new(AtomicBool::new(false));
        {
            let mut owner = CaptureOwnership::acquire(gate.clone()).unwrap();
            owner.resources_acquired();
            owner.cleanup_confirmed(true);
        }
        assert!(!gate.load(Ordering::Acquire));
        let missing: CleanupState = Arc::new(Mutex::new(None));
        assert!(cleanup_outcome(&missing).is_err());
    }
    #[test]
    fn rejection_before_resource_construction_does_not_quarantine_owner() {
        let gate = Arc::new(AtomicBool::new(false));
        {
            let _owner = CaptureOwnership::acquire(gate.clone()).unwrap();
        }
        assert!(!gate.load(Ordering::Acquire));
    }
    #[test]
    fn concurrent_runtime_faults_publish_once_to_the_owning_session() {
        use std::sync::atomic::AtomicUsize;
        struct FaultProgress(AtomicUsize);
        impl RecordingProgressSink for FaultProgress {
            fn publish_level(&self, _: u64, _: f32) -> Result<(), BackendError> {
                Ok(())
            }
            fn publish(&self, event: RecordingEvent) -> Result<(), BackendError> {
                if matches!(event, RecordingEvent::Fatal(_)) {
                    self.0.fetch_add(1, Ordering::AcqRel);
                }
                Ok(())
            }
        }
        let session = SessionId::new();
        let progress = Arc::new(FaultProgress(AtomicUsize::new(0)));
        let observed = Arc::new(Mutex::new(Vec::new()));
        let callback_observed = observed.clone();
        let route = Arc::new(FaultRoute {
            session,
            progress: progress.clone(),
            callback: Arc::new(move |id, _| callback_observed.lock().unwrap().push(id)),
            reported: AtomicBool::new(false),
        });
        let threads: Vec<_> = (0..12)
            .map(|_| {
                let route = route.clone();
                std::thread::spawn(move || route.report(platform("fixture failure")))
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(progress.0.load(Ordering::Acquire), 1);
        assert_eq!(*observed.lock().unwrap(), vec![session]);
    }
    #[test]
    fn unaccepted_start_discards_only_its_own_archive() {
        let root = std::env::temp_dir().join(format!("native-audio-handoff-{}", SessionId::new()));
        let archive = SessionArchive::create(root.clone(), "aa", false, true, true).unwrap();
        let other = SessionArchive::create(root.clone(), "bb", false, true, false).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        drop(tx);
        assert!(await_acceptance_for(rx, Some(&archive), Duration::ZERO).is_err());
        assert!(!archive.is_available());
        assert!(other.is_available());
        assert!(!root.join("recordings/aa.wav").exists());
        assert!(!root.join("recordings/aa.raw.wav").exists());
        other.discard_now().unwrap();
        drop(other);
        drop(archive);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn accepted_handoff_keeps_archive_even_if_later_active_handle_stops() {
        let root = std::env::temp_dir().join(format!("native-audio-accepted-{}", SessionId::new()));
        let archive = SessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(()).unwrap();
        drop(tx);
        await_acceptance_for(rx, Some(&archive), Duration::ZERO).unwrap();
        assert!(archive.is_available());
        assert!(root.join("recordings/aa.wav").exists());
        archive.discard_now().unwrap();
        drop(archive);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn startup_acceptance_timeout_discards_without_reassigning_ownership() {
        let root = std::env::temp_dir().join(format!("native-audio-timeout-{}", SessionId::new()));
        let archive = SessionArchive::create(root.clone(), "aa", false, true, false).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        assert!(await_acceptance_for(rx, Some(&archive), Duration::ZERO).is_err());
        assert!(tx.send(()).is_err());
        assert!(!archive.is_available());
        drop(archive);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn no_pcm_deadline_distinguishes_first_frame_stall_and_stop() {
        let now = Instant::now();
        let mut deadline = PcmDeadline::new(now);
        assert!(!deadline.expired(now + Duration::from_secs(4)));
        assert!(deadline.expired(now + Duration::from_secs(5)));
        deadline.note(now + Duration::from_secs(2));
        assert!(!deadline.expired(now + Duration::from_secs(4)));
        assert!(deadline.expired(now + Duration::from_secs(5)));
        deadline.note(now + Duration::from_secs(5));
        assert!(!deadline.expired(now + Duration::from_secs(7)));
    }
    #[test]
    fn cancellation_guard_stops_late_startup_but_success_transfer_does_not() {
        let flag = Arc::new(AtomicBool::new(false));
        {
            let _guard = StartupGuard {
                stop: flag.clone(),
                armed: true,
                truth: None,
            };
        }
        assert!(flag.load(Ordering::Acquire));
        flag.store(false, Ordering::Release);
        {
            let mut guard = StartupGuard {
                stop: flag.clone(),
                armed: true,
                truth: None,
            };
            guard.armed = false;
        }
        assert!(!flag.load(Ordering::Acquire));
    }
    #[test]
    fn authorization_denial_precedes_platform_or_filesystem_effects() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let recorder = make_recorder(
            std::env::temp_dir().join("never-created-audio-fixture"),
            Arc::new(|_| {
                Err(BackendError::new(
                    BackendErrorCode::PermissionDenied,
                    "fixture denied",
                ))
            }),
            Arc::new(|_, _| panic!("a rejected start is not a running fault")),
            Arc::new(|_, _| panic!("preflight rejection never acquired a microphone")),
            Arc::new(|_| {}),
        );
        let mut context = DictationContext::default();
        context.recording.microphone_device_name = None;
        context.recording.mute_during_recording = false;
        context.recording.audio_processing = Default::default();
        context.recording.archive_required = false;
        let consumer = Arc::new(Consumer(Mutex::new(Vec::new())));
        let progress = Arc::new(Progress(Mutex::new(Vec::new())));
        let result = runtime.block_on(recorder.start(
            SessionId::new(),
            Arc::new(context),
            consumer,
            progress,
        ));
        assert!(matches!(
            result,
            Err(BackendError {
                code: BackendErrorCode::PermissionDenied,
                ..
            })
        ));
    }
    #[test]
    fn raw_only_policy_keeps_primary_wav_and_archive_errors_propagate() {
        let root = std::env::temp_dir().join(format!("native-audio-pipeline-{}", SessionId::new()));
        let archive =
            Arc::new(SessionArchive::create(root.clone(), "aa", false, true, false).unwrap());
        let consumer = Arc::new(Consumer(Mutex::new(Vec::new())));
        let progress = Arc::new(Progress(Mutex::new(Vec::new())));
        let mut pipeline = Pipeline::new(
            Default::default(),
            consumer,
            progress,
            Some(archive.clone()),
        );
        pipeline.processed_main = false;
        pipeline.frame(&vec![0.1; 960], 48_000).unwrap();
        pipeline.finish().unwrap();
        assert!(root.join("recordings/aa.wav").exists());
        assert!(!root.join("recordings/aa.raw.wav").exists());
        assert!(
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(archive.pcm_byte_len())
                .unwrap()
                > 0
        );
        archive.discard_now().unwrap();
        drop(pipeline);
        drop(archive);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn actual_pcm_is_normalized_and_levels_are_not_synthetic() {
        let consumer = Arc::new(Consumer(Mutex::new(Vec::new())));
        let progress = Arc::new(Progress(Mutex::new(Vec::new())));
        let mut silence =
            Pipeline::new(Default::default(), consumer.clone(), progress.clone(), None);
        silence.frame(&vec![0.0; 960], 48_000).unwrap();
        silence.finish().unwrap();
        assert!(!consumer.0.lock().unwrap().is_empty());
        assert_eq!(progress.0.lock().unwrap()[0], 0.0);
        let loud = Arc::new(Progress(Mutex::new(Vec::new())));
        let mut voiced = Pipeline::new(Default::default(), consumer, loud.clone(), None);
        voiced.frame(&vec![0.1; 960], 48_000).unwrap();
        voiced.finish().unwrap();
        assert!(loud.0.lock().unwrap()[0] > 0.0);
        assert!(loud
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }
    #[test]
    fn archive_required_policy_fails_closed_before_any_platform_calls() {
        let mut context = DictationContext::default();
        context.recording.archive_required = true;
        context.recording.archive_enabled = false;
        assert_eq!(
            validate_plan(&context).unwrap_err().code,
            BackendErrorCode::Persistence
        );
    }
    #[test]
    fn unsupported_device_mute_or_reference_is_never_silently_ignored() {
        let mut context = DictationContext::default();
        context.recording.microphone_device_name = Some("named".into());
        assert_eq!(
            validate_plan(&context).unwrap_err().code,
            BackendErrorCode::Unsupported
        );
        context.recording.microphone_device_name = None;
        context.recording.mute_during_recording = true;
        assert_eq!(
            validate_plan(&context).unwrap_err().code,
            BackendErrorCode::Unsupported
        );
        context.recording.mute_during_recording = false;
        context.recording.audio_processing.echo_cancellation_enabled = true;
        assert_eq!(
            validate_plan(&context).unwrap_err().code,
            BackendErrorCode::Unsupported
        );
    }
}
