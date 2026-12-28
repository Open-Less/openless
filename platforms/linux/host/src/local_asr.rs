use futures_util::future::BoxFuture;
use openless_core::ports::{
    AudioConsumer, CapturedPcm, TextStreamSink, TranscriptOutput, TranscriptionSession,
};
use openless_core::*;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[cfg(all(target_os = "linux", feature = "local-asr"))]
use openless_sherpa_engine::{
    self as engine,
    worker::{
        offline_pcm_chunks, LoadedModelSpec, OnlineStreamMode, SherpaWorkerClient, WorkerProgress,
        LINUX_ONLINE_TAIL_SAMPLES, LOAD_TIMEOUT, ONLINE_ACCEPT_TIMEOUT, ONLINE_CANCEL_GRACE,
        ONLINE_CLOSE_TIMEOUT, ONLINE_OPEN_TIMEOUT,
    },
};

#[cfg(all(target_os = "linux", feature = "local-asr"))]
const ONLINE_COALESCE_MAX_BYTES: usize = 64 * 1024;
#[cfg(all(target_os = "linux", feature = "local-asr"))]
const ONLINE_CANCEL_CLEANUP_LIMIT: Duration = ONLINE_CANCEL_GRACE
    .saturating_add(ONLINE_CLOSE_TIMEOUT)
    .saturating_add(Duration::from_millis(250));

pub const AVAILABLE: bool = cfg!(all(
    target_os = "linux",
    feature = "local-asr",
    any(target_arch = "x86_64", target_arch = "aarch64")
));

fn unsupported() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "This build supports only Linux Sherpa CPU ASR; Foundry and Apple/MLX engines are platform-specific",
    )
}

fn failure(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, e.to_string())
}

fn cancelled_error(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, message)
}

async fn wait_cancelled(cancelled: &AtomicBool, notify: &tokio::sync::Notify) {
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        notified.await;
    }
}

#[derive(Default, Clone)]
struct State {
    model: Option<String>,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    model_dir: Option<PathBuf>,
    lease: Option<u64>,
    generation: u64,
}

#[derive(Clone)]
pub struct LinuxLocalAsrRuntime {
    #[allow(dead_code)]
    data_dir: PathBuf,
    root: Arc<Mutex<PathBuf>>,
    state: Arc<Mutex<State>>,
    generation: Arc<AtomicU64>,
    prepare_epoch: Arc<AtomicU64>,
    prepare_cancel: Arc<tokio::sync::watch::Sender<u64>>,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    worker: SherpaWorkerClient,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    load_lock: Arc<tokio::sync::Mutex<()>>,
}

impl LinuxLocalAsrRuntime {
    pub fn new(data_dir: PathBuf, models_root: PathBuf) -> Self {
        let (prepare_cancel, _) = tokio::sync::watch::channel(0u64);
        Self {
            data_dir,
            root: Arc::new(Mutex::new(models_root)),
            state: Arc::default(),
            generation: Arc::default(),
            prepare_epoch: Arc::default(),
            prepare_cancel: Arc::new(prepare_cancel),
            #[cfg(all(target_os = "linux", feature = "local-asr", not(test)))]
            worker: SherpaWorkerClient::new(),
            #[cfg(all(target_os = "linux", feature = "local-asr", test))]
            worker: SherpaWorkerClient::from_supervisor(
                openless_asr_supervisor::LocalAsrSupervisor::for_desktop_test("sherpa"),
            ),
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            load_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub(crate) fn set_initial_models_root(&self, root: PathBuf) {
        *self.root.lock().unwrap() = root;
    }

    fn stop_worker_and_clear(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::default();
        }
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        self.worker.stop();
    }

    fn reconcile_worker_state(&self, state: &mut State) {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if !self.worker.is_running() && state.model.is_some() {
            state.model = None;
            state.model_dir = None;
            state.lease = None;
        }
        #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
        let _ = state;
    }

    async fn load(
        &self,
        target: LocalAsrTarget,
        dir: PathBuf,
        lease: Option<u64>,
    ) -> Result<(), BackendError> {
        self.load_snapshot(target, dir, lease, None)
            .await
            .map(|_| ())
    }

    async fn load_snapshot(
        &self,
        target: LocalAsrTarget,
        dir: PathBuf,
        lease: Option<u64>,
        prepare_epoch: Option<u64>,
    ) -> Result<State, BackendError> {
        if !self.supports_model(&target) {
            return Err(unsupported());
        }
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        {
            let _load_guard = self.load_lock.lock().await;
            let check_cancelled = || {
                if prepare_epoch
                    .is_some_and(|epoch| self.prepare_epoch.load(Ordering::Acquire) != epoch)
                {
                    Err(cancelled_error("Sherpa preparation cancelled"))
                } else {
                    Ok(())
                }
            };
            check_cancelled()?;
            let family = target.sherpa_family().ok_or_else(unsupported)?;
            let spec = LoadedModelSpec {
                data_dir: self.data_dir.clone(),
                model_id: target.model_id().to_string(),
                family,
                model_dir: dir.clone(),
            };
            if !self.worker.is_loaded_for(&spec) {
                if !dir.is_dir() {
                    return Err(failure(format!(
                        "Sherpa model directory not found: {}",
                        dir.display()
                    )));
                }
                let runtime_dir = engine::Library(self.data_dir.clone()).install_dir();
                if !runtime_dir.is_dir() {
                    return Err(failure(format!(
                        "Verified Sherpa runtime missing at {}",
                        runtime_dir.display()
                    )));
                }
                let mut cancel_rx = self.prepare_cancel.subscribe();
                check_cancelled()?;
                let load_result = if prepare_epoch.is_some() {
                    tokio::select! {
                        biased;
                        _ = cancel_rx.changed() => {
                            return Err(cancelled_error("Sherpa preparation cancelled"));
                        }
                        result = self.worker.load(spec.clone(), LOAD_TIMEOUT) => result,
                    }
                } else {
                    self.worker.load(spec.clone(), LOAD_TIMEOUT).await
                };
                if let Err(error) = load_result {
                    if error.is_process_failure() {
                        if let Ok(mut state) = self.state.lock() {
                            state.model = None;
                            state.model_dir = None;
                            state.lease = None;
                        }
                    }
                    return Err(failure(error));
                }
                if let Err(cancelled) = check_cancelled() {
                    self.stop_worker_and_clear();
                    return Err(cancelled);
                }
            }
            let mut state = self.state.lock().map_err(failure)?;
            state.model = Some(target.model_id().to_string());
            state.model_dir = Some(dir);
            state.lease = lease;
            state.generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            Ok(state.clone())
        }
        #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
        {
            let _ = (dir, lease, prepare_epoch);
            Err(unsupported())
        }
    }

    fn schedule_release(&self, generation: u64, seconds: u32) {
        if seconds == openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS {
            return;
        }
        let this = self.clone();
        if let Ok(executor) = tokio::runtime::Handle::try_current() {
            executor.spawn(async move {
                if seconds > 0 {
                    tokio::time::sleep(Duration::from_secs(seconds.into())).await;
                }
                let should_stop = {
                    let mut state = this.state.lock().unwrap();
                    if this.generation.load(Ordering::Acquire) == generation {
                        *state = State::default();
                        true
                    } else {
                        false
                    }
                };
                if should_stop {
                    #[cfg(all(target_os = "linux", feature = "local-asr"))]
                    this.worker.stop();
                }
            });
        }
    }

    async fn decode_pcm(
        &self,
        target: &LocalAsrTarget,
        pcm: &[u8],
        language: Option<String>,
        timeout: Duration,
    ) -> Result<String, BackendError> {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        {
            let even_pcm = &pcm[..pcm.len() & !1];
            if even_pcm.is_empty() {
                return Ok(String::new());
            }
            let family = target.sherpa_family().ok_or_else(unsupported)?;
            if family == SherpaModelFamily::Zipformer {
                let result = self
                    .worker
                    .online_decode_oneshot(
                        target.model_id(),
                        even_pcm,
                        Some(LINUX_ONLINE_TAIL_SAMPLES),
                        timeout,
                    )
                    .await;
                return result.map_err(|error| {
                    if error.is_process_failure() {
                        if let Ok(mut state) = self.state.lock() {
                            state.model = None;
                            state.model_dir = None;
                            state.lease = None;
                        }
                    }
                    failure(error)
                });
            }
            let chunks = offline_pcm_chunks(target, even_pcm);
            let deadline = Instant::now() + timeout;
            let mut texts = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    self.stop_worker_and_clear();
                    return Err(failure("Sherpa transcription timed out"));
                }
                let text = self
                    .worker
                    .offline_decode(
                        target.model_id(),
                        chunk,
                        language.as_deref(),
                        &[],
                        remaining,
                    )
                    .await
                    .map_err(|error| {
                        if error.is_process_failure() {
                            if let Ok(mut state) = self.state.lock() {
                                state.model = None;
                                state.model_dir = None;
                                state.lease = None;
                            }
                        }
                        failure(error)
                    })?;
                texts.push(text);
            }
            Ok(openless_core::asr::whisper::join_transcript_chunks(&texts))
        }
        #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
        {
            let _ = (target, pcm, language, timeout);
            Err(unsupported())
        }
    }
}

impl ModelRuntimeAdapter for LinuxLocalAsrRuntime {
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    fn sherpa_library(&self) -> Option<Arc<dyn SherpaLibrary>> {
        Some(Arc::new(engine::Library(self.data_dir.clone())))
    }

    fn engine_available(&self, runtime: LocalAsrRuntime) -> bool {
        AVAILABLE && runtime == LocalAsrRuntime::SherpaOnnx
    }

    fn ensure_engine(
        &self,
        runtime: LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if !this.engine_available(runtime) {
                return Err(unsupported());
            }
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            {
                engine::ensure_installed(this.data_dir, true)
                    .await
                    .map_err(failure)
            }
            #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
            {
                Err(unsupported())
            }
        })
    }

    fn invalidate_scheduled_release(&self, _: LocalAsrRuntime) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    fn cancel_prepare(
        &self,
        runtime: LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if runtime == LocalAsrRuntime::SherpaOnnx {
            self.prepare_epoch.fetch_add(1, Ordering::AcqRel);
            self.prepare_cancel
                .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            engine::cancel();
        }
        Box::pin(async { Ok(()) })
    }

    fn rebind_storage(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'static, Result<StorageRebind, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            *this.root.lock().map_err(failure)? = root;
            this.generation.fetch_add(1, Ordering::AcqRel);
            this.stop_worker_and_clear();
            Ok(StorageRebind::Applied)
        })
    }

    fn runtime_status(
        &self,
        settings: LocalAsrSettings,
        _: PathBuf,
    ) -> BoxFuture<'static, Result<LocalAsrRuntimeStatus, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let mut state = this.state.lock().map_err(failure)?;
            this.reconcile_worker_state(&mut state);
            let available = this.engine_available(settings.runtime);
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            let worker_running = this.worker.is_running();
            #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
            let worker_running = false;
            Ok(LocalAsrRuntimeStatus {
                restart_required: false,
                runtime: settings.runtime,
                provider_id: settings.provider_id,
                available,
                loaded: available && (state.model.is_some() || worker_running),
                active_model: settings.active_model,
                model_id: if available { state.model.clone() } else { None },
                keep_loaded_secs: settings.keep_loaded_secs,
                runtime_source: settings.runtime_source,
                endpoint: None,
                operation: None,
                error: None,
                last_error: None,
                last_prepare_ms: None,
                last_transcribe_ms: None,
                last_audio_ms: None,
            })
        })
    }

    fn prepare(
        &self,
        target: LocalAsrTarget,
        _: FoundryRuntimeSource,
        dir: PathBuf,
        progress: ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let id = target.model_id().to_owned();
            let epoch = this.prepare_epoch.load(Ordering::Acquire);
            let emit = |phase, label: &str, percent, error| {
                progress(LocalAsrPrepareProgress {
                    runtime: LocalAsrRuntimeKind::SherpaOnnx,
                    phase,
                    model_alias: id.clone(),
                    label: label.into(),
                    percent,
                    error,
                })
            };
            emit(
                LocalAsrPreparePhase::Runtime,
                "Verify Sherpa-ONNX runtime",
                None,
                None,
            );
            let result = async {
                this.ensure_engine(target.runtime).await?;
                emit(
                    LocalAsrPreparePhase::Load,
                    "Load Sherpa-ONNX model",
                    Some(0.0),
                    None,
                );
                this.load_snapshot(target, dir, None, Some(epoch)).await
            }
            .await;
            if let Err(error) = &result {
                emit(
                    LocalAsrPreparePhase::Failed,
                    "Sherpa-ONNX preparation failed",
                    None,
                    Some(error.to_string()),
                );
            } else {
                emit(
                    LocalAsrPreparePhase::Finished,
                    "Sherpa-ONNX model ready",
                    Some(100.0),
                    None,
                );
            }
            result.map(|_| id)
        })
    }

    fn preload(
        &self,
        target: LocalAsrTarget,
        dir: PathBuf,
        _: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.load(target, dir, None).await })
    }

    fn preload_lease(
        &self,
        lease: LocalAsrRuntimeLease,
        dir: PathBuf,
        _: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.load(lease.target, dir, Some(lease.generation)).await })
    }

    fn claim_lease(&self, lease: LocalAsrRuntimeLease) {
        let mut state = self.state.lock().unwrap();
        self.reconcile_worker_state(&mut state);
        if state.model.as_deref() == Some(lease.target.model_id()) {
            state.lease = Some(lease.generation);
        }
    }

    fn release_lease(
        &self,
        lease: LocalAsrRuntimeLease,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let should_stop = {
                let mut state = this.state.lock().map_err(failure)?;
                if state.lease == Some(lease.generation)
                    && state.model.as_deref() == Some(lease.target.model_id())
                {
                    *state = State::default();
                    true
                } else {
                    false
                }
            };
            if should_stop {
                this.generation.fetch_add(1, Ordering::AcqRel);
                #[cfg(all(target_os = "linux", feature = "local-asr"))]
                this.worker.stop();
            }
            Ok(())
        })
    }

    fn release(&self, runtime: LocalAsrRuntime) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if runtime == LocalAsrRuntime::SherpaOnnx {
                this.generation.fetch_add(1, Ordering::AcqRel);
                this.stop_worker_and_clear();
            }
            Ok(())
        })
    }

    fn test_model(
        &self,
        target: LocalAsrTarget,
        dir: PathBuf,
    ) -> BoxFuture<'static, Result<LocalAsrTestResult, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            this.ensure_engine(target.runtime).await?;
            let start = Instant::now();
            let _ = this.load_snapshot(target.clone(), dir, None, None).await?;
            let load_ms = start.elapsed().as_millis() as u64;
            let pcm = openless_core::audio::decode_dictation_wav(include_bytes!(
                "../../../../shared/assets/local-asr-test.wav"
            ))?;
            let audio_ms = pcm.len() as u64 / 32;
            let timeout = openless_core::provider_rules::native_transcribe_timeout(
                "sherpa-onnx-local",
                audio_ms,
            );
            let start = Instant::now();
            let text = this.decode_pcm(&target, pcm, None, timeout).await?;
            Ok(LocalAsrTestResult {
                target,
                backend: "sherpa-onnx".into(),
                expected_text: "Hello. This is a test of the Voxtrail speech-to-text system."
                    .into(),
                transcribed_text: text,
                audio_ms,
                load_ms,
                transcribe_ms: start.elapsed().as_millis() as u64,
            })
        })
    }
}

impl TranscriptionEngine for LinuxLocalAsrRuntime {
    fn start(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
        let _ = partials;
        let this = self.clone();
        Box::pin(async move {
            let target = LocalAsrTarget::parse(
                LocalAsrRuntime::SherpaOnnx,
                context
                    .asr
                    .model
                    .as_deref()
                    .unwrap_or(LocalAsrRuntime::SherpaOnnx.default_model()),
            )?;
            let dir = this
                .root
                .lock()
                .map_err(failure)?
                .join("sherpa-onnx")
                .join(target.model_id());
            let frozen = this.load_snapshot(target.clone(), dir, None, None).await?;
            let generation = frozen.generation;
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancel_notify = Arc::new(tokio::sync::Notify::new());
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            let online = if target.sherpa_execution_mode() == Some(LocalAsrExecutionMode::Online) {
                let session_id = this
                    .worker
                    .online_open(
                        target.model_id(),
                        OnlineStreamMode::Cumulative,
                        LINUX_ONLINE_TAIL_SAMPLES,
                        &[],
                        ONLINE_OPEN_TIMEOUT,
                    )
                    .await
                    .map_err(|error| {
                        if error.is_process_failure() {
                            if let Ok(mut state) = this.state.lock() {
                                state.model = None;
                                state.model_dir = None;
                                state.lease = None;
                            }
                        }
                        failure(error)
                    })?;
                Some(OnlineSession::start(
                    this.clone(),
                    session_id,
                    Arc::clone(&cancelled),
                    Arc::clone(&cancel_notify),
                    partials,
                ))
            } else {
                None
            };
            Ok(Arc::new(Session {
                owner: this,
                target,
                generation,
                keep_loaded_secs: context.asr.keep_loaded_secs.unwrap_or(0),
                pcm: Arc::default(),
                language: context.asr.language.clone(),
                cancelled,
                cancel_notify,
                #[cfg(all(target_os = "linux", feature = "local-asr"))]
                online,
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}

struct Session {
    owner: LinuxLocalAsrRuntime,
    target: LocalAsrTarget,
    generation: u64,
    keep_loaded_secs: u32,
    pcm: Arc<CapturedPcm>,
    language: Option<String>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<tokio::sync::Notify>,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    online: Option<OnlineSession>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            online.input.lock().unwrap().take();
            online.finish_tx.lock().unwrap().take();
            if let Some(task) = online.task.lock().unwrap().take() {
                reap_cancelled_online_task(
                    task,
                    self.owner.clone(),
                    ONLINE_CANCEL_CLEANUP_LIMIT,
                );
            }
        }
        self.owner
            .schedule_release(self.generation, self.keep_loaded_secs);
    }
}

impl AudioConsumer for Session {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if self.cancelled.load(Ordering::Acquire) {
            return;
        }
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            if !pcm.is_empty() {
                online
                    .audio_bytes
                    .fetch_add((pcm.len() & !1) as u64, Ordering::AcqRel);
                if let Some(send) = online.input.lock().unwrap().as_ref() {
                    if matches!(
                        send.try_send(pcm.to_vec()),
                        Err(tokio::sync::mpsc::error::TrySendError::Full(_))
                    ) {
                        online.overflow.store(true, Ordering::Release);
                    }
                }
            }
            return;
        }
        self.pcm.consume_pcm_chunk(pcm);
    }
}

impl TranscriptionSession for Session {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            let duration_ms = online.audio_bytes.load(Ordering::Acquire) / 32;
            let timeout = openless_core::provider_rules::native_transcribe_timeout(
                "sherpa-onnx-local",
                duration_ms,
            );
            let cancelled = Arc::clone(&self.cancelled);
            let cancel_notify = Arc::clone(&self.cancel_notify);
            if !cancelled.load(Ordering::Acquire) {
                if let Some(finish_tx) = online.finish_tx.lock().unwrap().take() {
                    let _ = finish_tx.send(timeout);
                }
            } else {
                online.finish_tx.lock().unwrap().take();
            }
            online.input.lock().unwrap().take();
            let result_rx = online.result_rx.lock().unwrap().take();
            let task = online.task.lock().unwrap().take();
            let owner = self.owner.clone();
            return Box::pin(async move {
                finish_online_session(
                    owner,
                    cancelled,
                    cancel_notify,
                    result_rx,
                    task,
                    timeout,
                    ONLINE_CANCEL_CLEANUP_LIMIT,
                )
                .await
            });
        }
        let owner = self.owner.clone();
        let target = self.target.clone();
        let pcm = self.pcm.snapshot();
        let language = self.language.clone();
        let cancelled = Arc::clone(&self.cancelled);
        let cancel_notify = Arc::clone(&self.cancel_notify);
        Box::pin(async move {
            let check = || {
                if cancelled.load(Ordering::Acquire) {
                    Err(cancelled_error("Local ASR session cancelled"))
                } else {
                    Ok(())
                }
            };
            check()?;
            let duration_ms = (pcm.len() & !1) as u64 / 32;
            let timeout = openless_core::provider_rules::native_transcribe_timeout(
                "sherpa-onnx-local",
                duration_ms,
            );
            let outcome = tokio::select! {
                biased;
                _ = wait_cancelled(&cancelled, &cancel_notify) => None,
                result = owner.decode_pcm(&target, &pcm, language, timeout) => Some(result),
            };
            let Some(result) = outcome else {
                if let Ok(mut state) = owner.state.lock() {
                    owner.reconcile_worker_state(&mut state);
                }
                return Err(cancelled_error("Local ASR session cancelled"));
            };
            let text = result?;
            check()?;
            Ok(TranscriptOutput { text, duration_ms })
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            online.input.lock().unwrap().take();
            online.finish_tx.lock().unwrap().take();
        }
        Box::pin(async { Ok(()) })
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
fn reap_cancelled_online_task(
    task: tokio::task::JoinHandle<()>,
    owner: LinuxLocalAsrRuntime,
    limit: Duration,
) {
    if task.is_finished() {
        return;
    }
    let abort_handle = task.abort_handle();
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            if tokio::time::timeout(limit, task).await.is_err() {
                abort_handle.abort();
                owner.stop_worker_and_clear();
            }
        });
    } else {
        abort_handle.abort();
        owner.stop_worker_and_clear();
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
struct CancelOnlineOnDrop {
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<tokio::sync::Notify>,
    task: Option<tokio::task::JoinHandle<()>>,
    owner: LinuxLocalAsrRuntime,
    cleanup_limit: Duration,
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl CancelOnlineOnDrop {
    async fn finish_cancelled(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        if let Some(task) = self.task.as_mut() {
            if tokio::time::timeout(self.cleanup_limit, task)
                .await
                .is_err()
            {
                if let Some(task) = self.task.take() {
                    task.abort();
                }
                self.owner.stop_worker_and_clear();
                return;
            }
            self.task = None;
        }
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl Drop for CancelOnlineOnDrop {
    fn drop(&mut self) {
        let Some(task) = self.task.take() else {
            return;
        };
        self.cancelled.store(true, Ordering::Release);
        self.cancel_notify.notify_waiters();
        reap_cancelled_online_task(task, self.owner.clone(), self.cleanup_limit);
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
async fn finish_online_session(
    owner: LinuxLocalAsrRuntime,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<tokio::sync::Notify>,
    result_rx: Option<tokio::sync::oneshot::Receiver<Result<TranscriptOutput, BackendError>>>,
    task: Option<tokio::task::JoinHandle<()>>,
    timeout: Duration,
    cleanup_limit: Duration,
) -> Result<TranscriptOutput, BackendError> {
    let mut cancel_guard = CancelOnlineOnDrop {
        cancelled: Arc::clone(&cancelled),
        cancel_notify: Arc::clone(&cancel_notify),
        task,
        owner: owner.clone(),
        cleanup_limit,
    };
    if cancelled.load(Ordering::Acquire) {
        cancel_guard.finish_cancelled().await;
        return Err(cancelled_error("Local ASR session cancelled"));
    }
    let result_rx = result_rx.ok_or_else(|| failure("Online session already finished"))?;
    let outcome = tokio::select! {
        biased;
        _ = wait_cancelled(&cancelled, &cancel_notify) => None,
        timed = tokio::time::timeout(timeout, result_rx) => Some(timed),
    };
    match outcome {
        None => {
            cancel_guard.finish_cancelled().await;
            Err(cancelled_error("Local ASR session cancelled"))
        }
        Some(Ok(Ok(Ok(output)))) => {
            if let Some(handle) = cancel_guard.task.take() {
                let _ = handle.await;
            }
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error("Local ASR session cancelled"));
            }
            Ok(output)
        }
        Some(Ok(Ok(Err(error)))) => {
            if let Some(handle) = cancel_guard.task.take() {
                let _ = handle.await;
            }
            Err(error)
        }
        Some(Ok(Err(_))) => {
            cancel_guard.finish_cancelled().await;
            Err(failure("Online session closed unexpectedly"))
        }
        Some(Err(_)) => {
            cancel_guard.finish_cancelled().await;
            if let Ok(mut state) = owner.state.lock() {
                owner.reconcile_worker_state(&mut state);
            }
            Err(failure("Sherpa online transcription timed out"))
        }
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
struct OnlineSession {
    input: Mutex<Option<tokio::sync::mpsc::Sender<Vec<u8>>>>,
    finish_tx: Mutex<Option<tokio::sync::oneshot::Sender<Duration>>>,
    result_rx:
        Mutex<Option<tokio::sync::oneshot::Receiver<Result<TranscriptOutput, BackendError>>>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    audio_bytes: Arc<AtomicU64>,
    overflow: Arc<AtomicBool>,
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
async fn run_online_cancellable<T>(
    cancelled: &AtomicBool,
    cancel_notify: &tokio::sync::Notify,
    fut: impl std::future::Future<Output = Result<T, openless_sherpa_engine::worker::ClientError>>,
) -> Result<T, BackendError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(cancelled_error("Local ASR session cancelled"));
    }
    tokio::pin!(fut);
    tokio::select! {
        biased;
        res = &mut fut => res.map_err(failure),
        _ = wait_cancelled(cancelled, cancel_notify) => {
            // Brief grace window lets a fast in-flight chunk finish cleanly;
            // a wedged C++ call is dropped after ONLINE_CANCEL_GRACE, which
            // causes LocalAsrSupervisor to kill the worker process.
            let _ = tokio::time::timeout(ONLINE_CANCEL_GRACE, &mut fut).await;
            Err(cancelled_error("Local ASR session cancelled"))
        }
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl OnlineSession {
    fn start(
        owner: LinuxLocalAsrRuntime,
        session_id: u64,
        cancelled: Arc<AtomicBool>,
        cancel_notify: Arc<tokio::sync::Notify>,
        partials: Arc<dyn TextStreamSink>,
    ) -> Self {
        use openless_core::ports::TextStreamChunk;

        let (input, mut receiver) = tokio::sync::mpsc::channel::<Vec<u8>>(512);
        let (finish_tx, mut finish_rx) = tokio::sync::oneshot::channel::<Duration>();
        let (result_tx, result_rx) =
            tokio::sync::oneshot::channel::<Result<TranscriptOutput, BackendError>>();
        let audio_bytes = Arc::new(AtomicU64::new(0));
        let overflow = Arc::new(AtomicBool::new(false));
        let worker_overflow = Arc::clone(&overflow);
        let worker_bytes = Arc::clone(&audio_bytes);

        let task = tokio::spawn(async move {
            let mut finished = false;
            let result = loop {
                if cancelled.load(Ordering::Acquire) {
                    break Err(cancelled_error("Local ASR session cancelled"));
                }
                if worker_overflow.load(Ordering::Acquire) {
                    break Err(failure("Local ASR fell behind microphone capture"));
                }
                let packet = tokio::select! {
                    biased;
                    _ = wait_cancelled(&cancelled, &cancel_notify) => {
                        break Err(cancelled_error("Local ASR session cancelled"));
                    }
                    msg = receiver.recv() => msg,
                };
                match packet {
                    Some(mut pcm) => {
                        while pcm.len() < ONLINE_COALESCE_MAX_BYTES {
                            match receiver.try_recv() {
                                Ok(more) => pcm.extend_from_slice(&more),
                                Err(_) => break,
                            }
                        }
                        if worker_overflow.load(Ordering::Acquire) {
                            break Err(failure("Local ASR fell behind microphone capture"));
                        }
                        let even_len = pcm.len() & !1;
                        if even_len == 0 {
                            continue;
                        }
                        let partials_ref = Arc::clone(&partials);
                        let cancelled_ref = Arc::clone(&cancelled);
                        let accept = owner.worker.online_accept(
                            session_id,
                            &pcm[..even_len],
                            ONLINE_ACCEPT_TIMEOUT,
                            move |event| {
                                if cancelled_ref.load(Ordering::Acquire) {
                                    return;
                                }
                                if let WorkerProgress::Cumulative { text } = event {
                                    let _ =
                                        partials_ref.publish(TextStreamChunk { text, offset: 0 });
                                }
                            },
                        );
                        if let Err(error) =
                            run_online_cancellable(&cancelled, &cancel_notify, accept).await
                        {
                            if !owner.worker.is_running() {
                                if let Ok(mut state) = owner.state.lock() {
                                    state.model = None;
                                    state.model_dir = None;
                                    state.lease = None;
                                }
                            }
                            break Err(error);
                        }
                    }
                    None => {
                        if cancelled.load(Ordering::Acquire) {
                            break Err(cancelled_error("Local ASR session cancelled"));
                        }
                        let Ok(timeout) = finish_rx.try_recv() else {
                            break Err(cancelled_error("Local ASR session cancelled"));
                        };
                        let finish_call = owner.worker.online_finish(session_id, timeout, |_| {});
                        match run_online_cancellable(&cancelled, &cancel_notify, finish_call).await
                        {
                            Ok(text) => {
                                finished = true;
                                break Ok(TranscriptOutput {
                                    text,
                                    duration_ms: worker_bytes.load(Ordering::Acquire) / 32,
                                });
                            }
                            Err(error) => {
                                if !owner.worker.is_running() {
                                    if let Ok(mut state) = owner.state.lock() {
                                        owner.reconcile_worker_state(&mut state);
                                    }
                                }
                                break Err(error);
                            }
                        }
                    }
                }
            };
            if !finished {
                let _ = owner
                    .worker
                    .online_close(session_id, ONLINE_CLOSE_TIMEOUT)
                    .await;
                if !owner.worker.is_running() {
                    if let Ok(mut state) = owner.state.lock() {
                        owner.reconcile_worker_state(&mut state);
                    }
                }
            }
            let _ = result_tx.send(result);
        });

        Self {
            input: Mutex::new(Some(input)),
            finish_tx: Mutex::new(Some(finish_tx)),
            result_rx: Mutex::new(Some(result_rx)),
            task: Mutex::new(Some(task)),
            audio_bytes,
            overflow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_sample_matches_canonical_dictation_pcm() {
        let pcm = openless_core::audio::decode_dictation_wav(include_bytes!(
            "../../../../shared/assets/local-asr-test.wav"
        ))
        .unwrap();
        assert!(pcm.len() > 32_000);
    }

    #[test]
    fn engine_matrix_is_independent_of_desktop_and_native_installation() {
        let runtime = LinuxLocalAsrRuntime::new("/nonexistent".into(), "/models".into());
        assert_eq!(
            runtime.engine_available(LocalAsrRuntime::SherpaOnnx),
            AVAILABLE
        );
        assert!(!runtime.engine_available(LocalAsrRuntime::Foundry));
        assert!(!runtime.engine_available(LocalAsrRuntime::Generic));
    }

    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    #[tokio::test]
    #[ignore = "downloads the official pinned Sherpa and ONNX runtime"]
    async fn installs_and_loads_the_official_native_runtime() {
        let temp = tempfile::tempdir().unwrap();
        let library = engine::Library(temp.path().to_owned());
        library.prepare().await.unwrap();
        let status = library.subscribe().borrow().clone();
        assert_eq!(status.phase, SherpaPhase::Ready);
        assert_eq!(status.percent, 100.0);
        if let Some(model_dir) = std::env::var_os("OPENLESS_TEST_SENSEVOICE_DIR") {
            let runtime = LinuxLocalAsrRuntime::new(temp.path().into(), temp.path().join("models"));
            let target =
                LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
            let result = runtime.test_model(target, model_dir.into()).await.unwrap();
            assert!(
                result
                    .transcribed_text
                    .to_lowercase()
                    .contains("this is a test"),
                "{}",
                result.transcribed_text
            );
        }
    }

    #[tokio::test]
    async fn failed_load_does_not_fabricate_a_loaded_model() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = LinuxLocalAsrRuntime::new(temp.path().into(), "/models".into());
        let target =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        assert!(runtime
            .load(target, "/nonexistent".into(), None)
            .await
            .is_err());
        assert!(runtime.state.lock().unwrap().model.is_none());
    }

    #[tokio::test]
    async fn cancel_prepare_notifies_waiters_and_release_clears_state() {
        let runtime = LinuxLocalAsrRuntime::new("/nonexistent".into(), "/models".into());
        let cancel_rx = runtime.prepare_cancel.subscribe();
        runtime
            .cancel_prepare(LocalAsrRuntime::SherpaOnnx)
            .await
            .unwrap();
        assert!(cancel_rx.has_changed().unwrap());
        assert_eq!(runtime.prepare_epoch.load(Ordering::Acquire), 1);

        runtime.state.lock().unwrap().model = Some("sense-voice-small-zh".into());
        runtime.state.lock().unwrap().lease = Some(42);
        let target =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        runtime
            .release_lease(LocalAsrRuntimeLease {
                target,
                generation: 42,
            })
            .await
            .unwrap();
        assert!(runtime.state.lock().unwrap().model.is_none());
        assert!(runtime.state.lock().unwrap().lease.is_none());
    }

    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    #[tokio::test]
    async fn runtime_status_and_claim_lease_clear_stale_model_when_worker_is_dead() {
        let runtime = LinuxLocalAsrRuntime::new("/nonexistent".into(), "/models".into());
        {
            let mut state = runtime.state.lock().unwrap();
            state.model = Some("sense-voice-small-zh".into());
            state.lease = None;
        }
        let target =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        runtime.claim_lease(LocalAsrRuntimeLease {
            target,
            generation: 7,
        });
        assert!(runtime.state.lock().unwrap().model.is_none());
        assert!(runtime.state.lock().unwrap().lease.is_none());

        runtime.state.lock().unwrap().model = Some("sense-voice-small-zh".into());
        let status = runtime
            .runtime_status(
                LocalAsrSettings {
                    runtime: LocalAsrRuntime::SherpaOnnx,
                    provider_id: "sherpa-onnx-local".into(),
                    active_model: "sense-voice-small-zh".into(),
                    mirror: LocalAsrMirror::default(),
                    models_base_dir: None,
                    models_root_dir: "/models".into(),
                    engine_available: AVAILABLE,
                    language_hint: None,
                    runtime_source: None,
                    keep_loaded_secs: 0,
                },
                "/models".into(),
            )
            .await
            .unwrap();
        assert!(!status.loaded);
        assert!(status.model_id.is_none());
    }

    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    #[tokio::test]
    async fn finish_online_session_cancel_allows_close_and_bounds_wedged_tasks() {
        let owner = LinuxLocalAsrRuntime::new("/nonexistent".into(), "/models".into());
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_notify = Arc::new(tokio::sync::Notify::new());
        let (result_tx, result_rx) =
            tokio::sync::oneshot::channel::<Result<TranscriptOutput, BackendError>>();
        let closed = Arc::new(AtomicBool::new(false));
        let task_cancelled = Arc::clone(&cancelled);
        let task_notify = Arc::clone(&cancel_notify);
        let task_closed = Arc::clone(&closed);
        let task = tokio::spawn(async move {
            wait_cancelled(&task_cancelled, &task_notify).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            task_closed.store(true, Ordering::SeqCst);
            let _ = result_tx.send(Err(cancelled_error("Local ASR session cancelled")));
        });

        let cancel_flag = Arc::clone(&cancelled);
        let notify = Arc::clone(&cancel_notify);
        let finish_fut = finish_online_session(
            owner.clone(),
            cancelled,
            cancel_notify,
            Some(result_rx),
            Some(task),
            Duration::from_secs(5),
            Duration::from_secs(1),
        );
        tokio::pin!(finish_fut);
        tokio::task::yield_now().await;
        cancel_flag.store(true, Ordering::Release);
        notify.notify_waiters();
        let error = finish_fut.await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(
            closed.load(Ordering::SeqCst),
            "cancel must let the online task finish online_close instead of aborting between frames"
        );

        // Truly hung cleanup still terminates within the bounded cleanup limit.
        let wedged_cancelled = Arc::new(AtomicBool::new(true));
        let wedged_notify = Arc::new(tokio::sync::Notify::new());
        let (_tx, wedged_rx) =
            tokio::sync::oneshot::channel::<Result<TranscriptOutput, BackendError>>();
        let dropped = Arc::new(AtomicBool::new(false));
        let task_dropped = Arc::clone(&dropped);
        let wedged_task = tokio::spawn(async move {
            struct MarkDrop(Arc<AtomicBool>);
            impl Drop for MarkDrop {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _mark = MarkDrop(task_dropped);
            std::future::pending::<()>().await;
        });
        let error = finish_online_session(
            owner,
            wedged_cancelled,
            wedged_notify,
            Some(wedged_rx),
            Some(wedged_task),
            Duration::from_secs(5),
            Duration::from_millis(30),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        tokio::task::yield_now().await;
        assert!(dropped.load(Ordering::SeqCst));
    }
}
