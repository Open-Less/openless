use futures_util::future::BoxFuture;
use openless_core::ports::{
    AudioConsumer, CapturedPcm, TextStreamSink, TranscriptOutput, TranscriptionSession,
};
use openless_core::*;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[cfg(all(target_os = "linux", feature = "local-asr"))]
#[allow(dead_code)]
#[path = "../../../app/shared/local-asr/sherpa_engine/mod.rs"]
mod engine;
#[cfg(all(target_os = "linux", feature = "local-asr"))]
use engine::native;

#[cfg(all(target_os = "linux", feature = "local-asr"))]
mod preview;

pub fn poll_offline_caption(id: SessionId) -> Option<String> {
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    return preview::poll(id);
    #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
    {
        let _ = id;
        None
    }
}

pub const AVAILABLE: bool = cfg!(all(
    target_os = "linux",
    feature = "local-asr",
    any(target_arch = "x86_64", target_arch = "aarch64")
));
fn unsupported() -> BackendError {
    BackendError::new(BackendErrorCode::Unsupported, "This build supports only Linux Sherpa CPU ASR; Foundry and Apple/MLX engines are platform-specific")
}
fn failure(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, e.to_string())
}
#[cfg(all(target_os = "linux", feature = "local-asr"))]
enum Recognizer {
    Offline(native::OfflineRecognizer),
    Online(Arc<native::OnlineRecognizer>),
}
#[derive(Default, Clone)]
struct State {
    model: Option<String>,
    lease: Option<u64>,
    generation: u64,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    recognizer: Option<Arc<Mutex<Recognizer>>>,
}
#[derive(Clone)]
pub struct LinuxLocalAsrRuntime {
    #[allow(dead_code)]
    data_dir: PathBuf,
    root: Arc<Mutex<PathBuf>>,
    state: Arc<Mutex<State>>,
    generation: Arc<std::sync::atomic::AtomicU64>,
    prepare_epoch: Arc<std::sync::atomic::AtomicU64>,
}
/// Linux streaming (Zipformer) recognizer used by voice activation. Wraps
/// the shared sherpa engine so the standby worker can own a recognizer
/// independent of the dictation-time local-ASR lease.
#[cfg(all(target_os = "linux", feature = "local-asr"))]
pub struct LinuxOnlineRecognizer(Arc<native::OnlineRecognizer>);

#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl LinuxOnlineRecognizer {
    pub async fn create(data_dir: PathBuf, model_dir: PathBuf) -> Result<Self, BackendError> {
        engine::prepare_in(data_dir, false)
            .await
            .map_err(failure)?;
        let recognizer = tokio::task::spawn_blocking(move || {
            native::OnlineRecognizer::create(&model_dir).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| failure(e.to_string()))?
        .map_err(failure)?;
        Ok(Self(Arc::new(recognizer)))
    }
    pub fn create_stream(&self) -> Result<LinuxOnlineStream, BackendError> {
        Ok(LinuxOnlineStream(self.0.create_stream().map_err(failure)?))
    }
    pub fn is_ready(&self, stream: &LinuxOnlineStream) -> bool {
        self.0.is_ready(&stream.0)
    }
    pub fn is_endpoint(&self, stream: &LinuxOnlineStream) -> bool {
        self.0.is_endpoint(&stream.0)
    }
    pub fn reset(&self, stream: &LinuxOnlineStream) {
        self.0.reset(&stream.0)
    }
    pub fn decode(&self, stream: &LinuxOnlineStream) {
        self.0.decode(&stream.0)
    }
    pub fn get_result(&self, stream: &LinuxOnlineStream) -> String {
        self.0
            .get_result(&stream.0)
            .map(|r| r.text)
            .unwrap_or_default()
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
pub struct LinuxOnlineStream(native::OnlineStream);

#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl LinuxOnlineStream {
    pub fn accept_waveform(&self, rate: i32, samples: &[f32]) {
        self.0.accept_waveform(rate, samples)
    }
    pub fn input_finished(&self) {
        self.0.input_finished()
    }
}

#[cfg(any(test, all(target_os = "linux", feature = "local-asr")))]
/// Samples of leading silence (0.5s @16k) fed to an online stream before the
/// utterance so the first word isn't eaten when speech starts at frame 0.
const ONLINE_LEADING_PAD_SAMPLES: usize = 8_000;

#[cfg(any(test, all(target_os = "linux", feature = "local-asr")))]
fn prime_online_stream(accept: impl FnOnce(i32, &[f32])) {
    static SILENCE: [f32; ONLINE_LEADING_PAD_SAMPLES] = [0.0; ONLINE_LEADING_PAD_SAMPLES];
    accept(16_000, &SILENCE);
}

#[test]
fn online_stream_primes_half_second_before_immediate_speech() {
    let mut input = Vec::new();
    prime_online_stream(|rate, samples| {
        assert_eq!(rate, 16_000);
        input.extend_from_slice(samples);
    });
    input.extend_from_slice(&[0.75, -0.75]);
    assert!(input[..8_000].iter().all(|&sample| sample == 0.0));
    assert_eq!(&input[8_000..], &[0.75, -0.75]);
}

impl LinuxLocalAsrRuntime {
    pub fn new(data_dir: PathBuf, models_root: PathBuf) -> Self {
        Self {
            data_dir,
            root: Arc::new(Mutex::new(models_root)),
            state: Arc::default(),
            generation: Arc::default(),
            prepare_epoch: Arc::default(),
        }
    }
    pub(crate) fn set_initial_models_root(&self, root: PathBuf) {
        *self.root.lock().unwrap() = root;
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
        // Normal dictation and the UI's immediate preload both enter through
        // load_snapshot. Ensure the pinned native runtime is installed here so
        // a valid local model can cold-start without a separate setup action.
        self.ensure_engine(target.runtime).await?;
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        engine::prepare_in(self.data_dir.clone(), false)
            .await
            .map_err(failure)?;
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            {
                let check_cancelled = || {
                    if prepare_epoch.is_some_and(|epoch| {
                        this.prepare_epoch
                            .load(std::sync::atomic::Ordering::Acquire)
                            != epoch
                    }) {
                        Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "Sherpa preparation cancelled",
                        ))
                    } else {
                        Ok(())
                    }
                };
                let mut state = this.state.lock().map_err(failure)?;
                check_cancelled()?;
                if state.model.as_deref() != Some(target.model_id()) {
                    let family = target.sherpa_family().ok_or_else(unsupported)?;
                    let recognizer = if family == SherpaModelFamily::Zipformer {
                        Recognizer::Online(Arc::new(
                            native::OnlineRecognizer::create(&dir).map_err(failure)?,
                        ))
                    } else {
                        Recognizer::Offline(
                            native::OfflineRecognizer::create(family, &dir).map_err(failure)?,
                        )
                    };
                    check_cancelled()?;
                    state.recognizer = Some(Arc::new(Mutex::new(recognizer)));
                    state.model = Some(target.model_id().into());
                }
                state.lease = lease;
                state.generation = this
                    .generation
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                    + 1;
                Ok(state.clone())
            }
            #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
            {
                let _ = (this, target, dir, lease, prepare_epoch);
                Err(unsupported())
            }
        })
        .await
        .map_err(failure)?
    }
    fn schedule_release(&self, generation: u64, seconds: u32) {
        if seconds == openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS {
            return;
        }
        let this = self.clone();
        if let Ok(executor) = tokio::runtime::Handle::try_current() {
            executor.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(seconds.into())).await;
                let _ = tokio::task::spawn_blocking(move || {
                    let mut state = this.state.lock().unwrap();
                    if this.generation.load(std::sync::atomic::Ordering::Acquire) == generation {
                        *state = State::default();
                    }
                })
                .await;
            });
        }
    }
    async fn decode(
        &self,
        pcm: Vec<f32>,
        language: Option<String>,
    ) -> Result<String, BackendError> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            {
                let state = this.state.lock().map_err(failure)?;
                let recognizer = state
                    .recognizer
                    .as_ref()
                    .ok_or_else(unsupported)?
                    .lock()
                    .map_err(failure)?;
                match &*recognizer {
                    Recognizer::Offline(r) => {
                        let mut texts = Vec::new();
                        let chunk_size = if state
                            .model
                            .as_deref()
                            .is_some_and(|m| m.starts_with("qwen3"))
                        {
                            480_000
                        } else {
                            pcm.len().max(1)
                        };
                        for samples in pcm.chunks(chunk_size) {
                            let stream = r.create_stream().map_err(failure)?;
                            if let Some(language) = language.as_deref().filter(|s| !s.is_empty()) {
                                if stream.has_option("language") {
                                    stream.set_option("language", language);
                                }
                            }
                            stream.accept_waveform(16_000, samples);
                            r.decode(&stream);
                            texts.push(
                                stream
                                    .get_result()
                                    .map(|r| r.text)
                                    .ok_or_else(|| failure("Sherpa returned no transcript"))?,
                            );
                        }
                        Ok(openless_core::asr::whisper::join_transcript_chunks(&texts))
                    }
                    Recognizer::Online(r) => {
                        let stream = r.create_stream().map_err(failure)?;
                        // Leading context: a streaming transducer needs some
                        // silence before speech onset to lock onto the first
                        // frames. A clip that starts talking immediately
                        // (the bundled test WAV crosses audibility within
                        // ~3ms) otherwise loses its first word ("Hello.").
                        // Offline recognizers see the whole utterance at
                        // once and don't need this, so pad only here.
                        prime_online_stream(|rate, samples| stream.accept_waveform(rate, samples));
                        stream.accept_waveform(16_000, &pcm);
                        stream.accept_waveform(16_000, &vec![0.0; 8_000]);
                        stream.input_finished();
                        while r.is_ready(&stream) {
                            r.decode(&stream);
                        }
                        r.get_result(&stream)
                            .map(|r| r.text)
                            .ok_or_else(|| failure("Sherpa returned no transcript"))
                    }
                }
            }
            #[cfg(not(all(target_os = "linux", feature = "local-asr")))]
            {
                let _ = (this, pcm, language);
                Err(unsupported())
            }
        })
        .await
        .map_err(failure)?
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
                engine::prepare_in(this.data_dir, true)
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
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    fn cancel_prepare(
        &self,
        runtime: LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if runtime == LocalAsrRuntime::SherpaOnnx {
            self.prepare_epoch
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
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
            *this.state.lock().map_err(failure)? = State::default();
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
            let state = this.state.lock().map_err(failure)?;
            let available = this.engine_available(settings.runtime);
            Ok(LocalAsrRuntimeStatus {
                restart_required: false,
                runtime: settings.runtime,
                provider_id: settings.provider_id,
                available,
                loaded: available && state.model.is_some(),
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
            let epoch = this
                .prepare_epoch
                .load(std::sync::atomic::Ordering::Acquire);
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
            let mut state = this.state.lock().map_err(failure)?;
            if state.lease == Some(lease.generation)
                && state.model.as_deref() == Some(lease.target.model_id())
            {
                *state = State::default();
            }
            Ok(())
        })
    }
    fn release(&self, runtime: LocalAsrRuntime) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if runtime == LocalAsrRuntime::SherpaOnnx {
                *this.state.lock().map_err(failure)? = State::default();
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
            let start = std::time::Instant::now();
            let frozen = this.load_snapshot(target.clone(), dir, None, None).await?;
            let this = Self {
                state: Arc::new(Mutex::new(frozen)),
                ..this
            };
            let load_ms = start.elapsed().as_millis() as u64;
            let pcm = openless_core::audio::decode_dictation_wav(include_bytes!(
                "../../../app/shared/local-asr/local-asr-test.wav"
            ))?;
            let pcm: Vec<f32> = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                .collect();
            let audio_ms = pcm.len() as u64 / 16;
            let start = std::time::Instant::now();
            let text = this.decode(pcm, None).await?;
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
        _id: SessionId,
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
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            let family = target.sherpa_family();
            let frozen = this.load_snapshot(target, dir.clone(), None, None).await?;
            let generation = frozen.generation;
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            let online = frozen.recognizer.as_ref().and_then(|recognizer| {
                if matches!(*recognizer.lock().unwrap(), Recognizer::Online(_)) {
                    Some(OnlineSession::start(
                        recognizer.clone(),
                        cancelled.clone(),
                        Arc::clone(&partials),
                    ))
                } else {
                    None
                }
            });
            let owner = this.clone();
            let runtime = Self {
                state: Arc::new(Mutex::new(frozen)),
                ..this
            };
            Ok(Arc::new(Session {
                runtime,
                owner,
                generation,
                keep_loaded_secs: context.asr.keep_loaded_secs.unwrap_or(0),
                pcm: Arc::default(),
                language: context.asr.language.clone(),
                cancelled,
                #[cfg(all(target_os = "linux", feature = "local-asr"))]
                preview: family
                    .filter(|_| online.is_none() && !context.recording.transcribe_after_stop)
                    .and_then(|family| {
                        preview::Preview::new(
                            _id,
                            family,
                            dir,
                            context.asr.language.clone(),
                            context.insertion.composition_input.then_some(partials),
                        )
                    }),
                #[cfg(all(target_os = "linux", feature = "local-asr"))]
                online,
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}
struct Session {
    runtime: LinuxLocalAsrRuntime,
    owner: LinuxLocalAsrRuntime,
    generation: u64,
    keep_loaded_secs: u32,
    pcm: Arc<CapturedPcm>,
    language: Option<String>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    online: Option<OnlineSession>,
    #[cfg(all(target_os = "linux", feature = "local-asr"))]
    preview: Option<Arc<preview::Preview>>,
}
impl Drop for Session {
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(preview) = &self.preview {
            preview.close();
        }
        self.owner
            .schedule_release(self.generation, self.keep_loaded_secs);
    }
}
impl AudioConsumer for Session {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if !self.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            if let Some(online) = &self.online {
                if let Some(send) = online.input.lock().unwrap().as_ref() {
                    if matches!(
                        send.try_send(pcm.to_vec()),
                        Err(tokio::sync::mpsc::error::TrySendError::Full(_))
                    ) {
                        online
                            .overflow
                            .store(true, std::sync::atomic::Ordering::Release);
                    }
                }
                return;
            }
            self.pcm.consume_pcm_chunk(pcm);
            #[cfg(all(target_os = "linux", feature = "local-asr"))]
            if let Some(preview) = &self.preview {
                preview.push(pcm);
            }
        }
    }
}
impl TranscriptionSession for Session {
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(preview) = &self.preview {
            preview.close();
        }
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            online.input.lock().unwrap().take();
            let worker = online.worker.lock().unwrap().take();
            return Box::pin(async move {
                worker
                    .ok_or_else(|| failure("Online session already finished"))?
                    .await
                    .map_err(failure)?
            });
        }
        let this = self.runtime.clone();
        let pcm = self.pcm.snapshot();
        let language = self.language.clone();
        let cancelled = self.cancelled.clone();
        Box::pin(async move {
            let check = || {
                if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                    Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "Local ASR session cancelled",
                    ))
                } else {
                    Ok(())
                }
            };
            check()?;
            let duration_ms = pcm.len() as u64 / 32;
            let samples = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                .collect();
            let text = this.decode(samples, language).await?;
            check()?;
            Ok(TranscriptOutput { text, duration_ms })
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(preview) = &self.preview {
            preview.close();
        }
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        #[cfg(all(target_os = "linux", feature = "local-asr"))]
        if let Some(online) = &self.online {
            online.input.lock().unwrap().take();
        }
        Box::pin(async { Ok(()) })
    }
}

#[cfg(all(target_os = "linux", feature = "local-asr"))]
struct OnlineSession {
    input: Mutex<Option<tokio::sync::mpsc::Sender<Vec<u8>>>>,
    overflow: Arc<std::sync::atomic::AtomicBool>,
    worker: Mutex<Option<tokio::task::JoinHandle<Result<TranscriptOutput, BackendError>>>>,
}
#[cfg(all(target_os = "linux", feature = "local-asr"))]
impl OnlineSession {
    fn start(
        recognizer: Arc<Mutex<Recognizer>>,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
        partials: Arc<dyn TextStreamSink>,
    ) -> Self {
        use openless_core::ports::TextStreamChunk;
        let (input, mut receiver) = tokio::sync::mpsc::channel::<Vec<u8>>(512);
        let overflow = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_overflow = overflow.clone();
        let worker = tokio::task::spawn_blocking(move || {
            let stream = {
                let lease = recognizer.lock().map_err(failure)?;
                let Recognizer::Online(r) = &*lease else {
                    return Err(unsupported());
                };
                r.create_stream().map_err(failure)?
            };
            prime_online_stream(|rate, samples| stream.accept_waveform(rate, samples));
            let mut samples_seen = 0u64;
            let mut last_text = String::new();
            let mut segments = Vec::new();
            loop {
                let packet = receiver.blocking_recv();
                let mut lease = recognizer.lock().map_err(failure)?;
                let Recognizer::Online(r) = &mut *lease else {
                    unreachable!();
                };
                if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                    drop(stream);
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "Local ASR session cancelled",
                    ));
                }
                if worker_overflow.load(std::sync::atomic::Ordering::Acquire) {
                    drop(stream);
                    return Err(failure("Local ASR fell behind microphone capture"));
                }
                if let Some(pcm) = packet.as_ref() {
                    let samples: Vec<_> = pcm
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                        .collect();
                    samples_seen += samples.len() as u64;
                    stream.accept_waveform(16_000, &samples);
                } else {
                    stream.accept_waveform(16_000, &[0.0; 8000]);
                    stream.input_finished();
                }
                while r.is_ready(&stream) {
                    r.decode(&stream);
                }
                let latest = r.get_result(&stream).map(|r| r.text).unwrap_or_default();
                let terminal = packet.is_none();
                let endpoint = !terminal && r.is_endpoint(&stream);
                let text = if terminal || endpoint {
                    segments.push(latest);
                    openless_core::asr::whisper::join_transcript_chunks(&segments)
                } else {
                    segments.push(latest);
                    let text = openless_core::asr::whisper::join_transcript_chunks(&segments);
                    segments.pop();
                    text
                };
                if terminal {
                    drop(stream);
                    return Ok(TranscriptOutput {
                        text,
                        duration_ms: samples_seen / 16,
                    });
                }
                if endpoint {
                    r.reset(&stream);
                }
                drop(lease);
                if text != last_text {
                    let _ = partials.publish(TextStreamChunk {
                        text: text.clone(),
                        offset: 0,
                    });
                    last_text = text;
                }
            }
        });
        Self {
            input: Mutex::new(Some(input)),
            overflow,
            worker: Mutex::new(Some(worker)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_sample_matches_canonical_dictation_pcm() {
        let pcm = openless_core::audio::decode_dictation_wav(include_bytes!(
            "../../../app/shared/local-asr/local-asr-test.wav"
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
}
