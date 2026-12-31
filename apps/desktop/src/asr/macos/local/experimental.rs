use futures_util::future::BoxFuture;
use openless_core::experimental_asr::{
    ExperimentalAsrModel as Model, ExperimentalAsrRuntime, ExperimentalAsrService,
};
use openless_core::{
    AudioConsumer, BackendError, BackendErrorCode, DictationContext, SessionId, TextStreamSink,
    TranscriptOutput, TranscriptionEngine, TranscriptionSession,
};
mod compute_policy;

use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::watch;
mod worker;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
pub(crate) use worker::run_worker;

#[cfg(any(target_arch = "aarch64", test))]
mod textstream;

fn failure(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, e.to_string())
}

/// macOS version readout via `-[NSProcessInfo operatingSystemVersion]`,
/// replacing the previous `/usr/bin/sw_vers -productVersion` subprocess.
#[cfg(target_arch = "aarch64")]
mod os_version {
    use objc2::{
        encode::{Encode, Encoding},
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };

    /// `NSOperatingSystemVersion`: three `NSInteger` fields returned by value.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OsVersion {
        pub major: isize,
        pub minor: isize,
        pub patch: isize,
    }

    // SAFETY: matches the C layout of `NSOperatingSystemVersion` (three
    // `NSInteger`, i.e. `isize`); only this struct is ever passed to the
    // runtime as a return type.
    unsafe impl Encode for OsVersion {
        const ENCODING: Encoding =
            Encoding::Struct("?", &[isize::ENCODING, isize::ENCODING, isize::ENCODING]);
    }

    /// The `major.minor.patch` rendering `sw_vers -productVersion` printed,
    /// so any caller-side version handling keeps working unchanged.
    pub fn string(version: OsVersion) -> String {
        format!("{}.{}.{}", version.major, version.minor, version.patch)
    }

    /// The major component, with the same 0 fallback the old `sw_vers` stdout
    /// parsing produced on failure.
    pub fn major(version: OsVersion) -> u32 {
        u32::try_from(version.major).unwrap_or(0)
    }

    /// Queries the live Foundation API. Runs inside an autorelease pool like
    /// the other Foundation helpers in this codebase.
    pub fn read_major() -> u32 {
        autoreleasepool(|_| unsafe {
            let Some(class) = AnyClass::get("NSProcessInfo") else {
                return 0;
            };
            let info: *mut AnyObject = msg_send![class, processInfo];
            if info.is_null() {
                return 0;
            }
            let version: OsVersion = msg_send![info, operatingSystemVersion];
            log::debug!("macOS {}", string(version));
            major(version)
        })
    }
}

pub struct ExperimentalNativeRuntime {
    sense: Arc<worker::Engine>,
    #[cfg(target_arch = "aarch64")]
    gemma: Arc<worker::Engine>,
    #[cfg(target_arch = "aarch64")]
    textstream: textstream::Runtime,
}
impl ExperimentalNativeRuntime {
    pub fn new(preferences: Arc<openless_core::PreferencesStore>) -> Arc<Self> {
        Self::with_idle_limit(move || preferences.get().local_asr_keep_loaded_secs)
    }

    fn with_idle_limit(idle: impl Fn() -> u32 + Send + Sync + 'static) -> Arc<Self> {
        let idle: Arc<dyn Fn() -> u32 + Send + Sync> = Arc::new(idle);
        Arc::new(Self {
            sense: worker::Engine::new(Model::SenseVoice, Arc::clone(&idle)),
            #[cfg(target_arch = "aarch64")]
            gemma: worker::Engine::new(Model::EmbeddingGemma, idle),
            #[cfg(target_arch = "aarch64")]
            textstream: textstream::Runtime::default(),
        })
    }

    fn engine(&self, model: Model) -> Option<Arc<worker::Engine>> {
        match model {
            Model::SenseVoice => Some(Arc::clone(&self.sense)),
            #[cfg(target_arch = "aarch64")]
            Model::EmbeddingGemma => Some(Arc::clone(&self.gemma)),
            _ => None,
        }
    }

    /// Reports whether the experimental SenseVoice worker process is alive or an
    /// in-flight SenseVoice call may still map the shared Sherpa dynamic libraries.
    /// Gemma (Core ML) and TextStream (Python/MLX) do not load Sherpa libraries.
    pub fn sherpa_library_in_use(&self) -> bool {
        self.sense.in_use()
    }

    pub fn unavailable(model: Model) -> Option<String> {
        match model {
            Model::TextStream if cfg!(target_arch = "aarch64") => None,
            Model::TextStream => Some("appleSiliconMac14Required".into()),
            Model::SenseVoice => None,
            Model::EmbeddingGemma => {
                #[cfg(target_arch = "aarch64")]
                {
                    static MAJOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                    let major = MAJOR.get_or_init(os_version::read_major);
                    if *major >= 15 {
                        return None;
                    }
                }
                Some("appleSiliconMac15Required".into())
            }
        }
    }
    async fn transcribe(
        &self,
        model: Model,
        directory: PathBuf,
        pcm: Vec<u8>,
        sample: compute_policy::Sample,
        cancelled: watch::Sender<bool>,
    ) -> Result<String, BackendError> {
        let engine = self
            .engine(model)
            .ok_or_else(|| failure("Unsupported local model"))?;
        let mut stop = cancelled.subscribe();
        tokio::select! {
            biased;
            _ = stop.wait_for(|stopped| *stopped) => Err(worker::cancelled()),
            value = engine.infer(directory, &pcm, sample.budget()) => value,
        }
    }
}
impl ExperimentalAsrRuntime for ExperimentalNativeRuntime {
    fn unavailable_reason(&self, model: Model) -> Option<String> {
        Self::unavailable(model)
    }
    fn ensure_engine(&self, model: Model) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            if model == Model::SenseVoice {
                let data_dir = crate::persistence::data_dir().map_err(failure)?;
                openless_sherpa_engine::ensure_installed(data_dir, true)
                    .await
                    .map_err(failure)?;
            }
            let _ = model;
            Ok(())
        })
    }
    fn install(
        &self,
        model: Model,
        directory: PathBuf,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        #[cfg(target_arch = "aarch64")]
        if model == Model::TextStream {
            return Box::pin(textstream::install(directory));
        }
        let _ = (model, directory);
        Box::pin(async { Ok(()) })
    }
    fn installed(&self, model: Model, directory: &std::path::Path) -> bool {
        if model == Model::TextStream {
            #[cfg(target_arch = "aarch64")]
            return textstream::installed(directory);
            #[cfg(not(target_arch = "aarch64"))]
            return false;
        }
        let _ = directory;
        true
    }
    fn prepare(
        &self,
        model: Model,
        directory: PathBuf,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let engine = self.engine(model);
        let generation = engine.as_ref().map(|engine| engine.epoch());
        let ready = self.ensure_engine(model);
        Box::pin(async move {
            if let Some(reason) = Self::unavailable(model) {
                return Err(failure(reason));
            }
            let Some(engine) = engine else { return Ok(()) };
            let _active = engine.enter_call();
            let sample = compute_policy::Sample::begin();
            if !engine.running() {
                ready.await?;
            }
            if generation != Some(engine.epoch()) {
                return Err(worker::cancelled());
            }
            engine
                .infer(directory, &[], sample.budget())
                .await
                .map(|_| ())
        })
    }

    fn release(&self, model: Model) -> BoxFuture<'static, Result<(), BackendError>> {
        #[cfg(target_arch = "aarch64")]
        if model == Model::TextStream {
            return self.textstream.stop();
        }
        if let Some(engine) = self.engine(model) {
            engine.stop();
        }
        Box::pin(async { Ok(()) })
    }
}

pub struct ExperimentalTranscriptionEngine {
    pub models: Arc<ExperimentalAsrService>,
    pub runtime: Arc<ExperimentalNativeRuntime>,
}
impl TranscriptionEngine for ExperimentalTranscriptionEngine {
    fn start(
        &self,
        _id: SessionId,
        context: Arc<DictationContext>,
        _partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let models = Arc::clone(&self.models);
        let runtime = Arc::clone(&self.runtime);
        Box::pin(async move {
            let model = Model::from_provider(context.asr.provider_type.as_str())
                .ok_or_else(|| failure("Unknown experimental provider"))?;
            let (directory, generation) = models.lease(model)?;
            #[cfg(target_arch = "aarch64")]
            if model == Model::TextStream {
                return runtime
                    .textstream
                    .start(directory, models, generation, _partials)
                    .await;
            }
            runtime.prepare(model, directory.clone()).await?;
            models.check_lease(model, generation)?;
            Ok(Arc::new(ExperimentalSession {
                model,
                generation,
                directory,
                models,
                runtime,
                sample: compute_policy::Sample::begin(),
                pcm: Mutex::new(Vec::new()),
                cancelled: watch::channel(false).0,
                overflowed: AtomicBool::new(false),
                finished: AtomicBool::new(false),
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}
struct ExperimentalSession {
    model: Model,
    generation: u64,
    directory: PathBuf,
    models: Arc<ExperimentalAsrService>,
    runtime: Arc<ExperimentalNativeRuntime>,
    sample: compute_policy::Sample,
    pcm: Mutex<Vec<u8>>,
    cancelled: watch::Sender<bool>,
    overflowed: AtomicBool,
    finished: AtomicBool,
}
impl AudioConsumer for ExperimentalSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if *self.cancelled.borrow() || self.finished.load(Ordering::Acquire) {
            return;
        }
        let mut buffer = self.pcm.lock().unwrap();
        if buffer.len().saturating_add(pcm.len()) > 32_000 * 600 {
            self.overflowed.store(true, Ordering::Release);
            return;
        }
        buffer.extend_from_slice(pcm);
    }
}
impl TranscriptionSession for ExperimentalSession {
    fn asr_call_label(&self) -> Option<openless_core::AsrCallLabel> {
        Some(openless_core::AsrCallLabel::new(
            self.model.provider_type(),
            Some(self.model.model_id().into()),
        ))
    }
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let invalid =
            self.finished.swap(true, Ordering::AcqRel) || self.overflowed.load(Ordering::Acquire);
        let pcm = std::mem::take(&mut *self.pcm.lock().unwrap());
        let cancelled = self.cancelled.clone();
        let models = Arc::clone(&self.models);
        let runtime = Arc::clone(&self.runtime);
        let model = self.model;
        let generation = self.generation;
        let sample = self.sample;
        let directory = self.directory.clone();
        Box::pin(async move {
            if invalid {
                return Err(failure(
                    "Recording already finalized or exceeds the experimental ten-minute limit",
                ));
            }
            if *cancelled.borrow() {
                return Err(failure("Transcription cancelled"));
            }
            models.check_lease(model, generation)?;
            let duration_ms = pcm.len() as u64 / 32;
            if pcm.is_empty() {
                return Ok(TranscriptOutput {
                    text: String::new(),
                    duration_ms,
                });
            }
            let text = runtime
                .transcribe(model, directory, pcm, sample, cancelled.clone())
                .await?;
            if *cancelled.borrow() {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "Transcription cancelled",
                ));
            }
            models.check_lease(model, generation)?;
            Ok(TranscriptOutput { text, duration_ms })
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.send_replace(true);
        self.pcm.lock().unwrap().clear();
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn os_version_string_matches_the_sw_vers_output_shape() {
        let version = os_version::OsVersion {
            major: 15,
            minor: 3,
            patch: 1,
        };
        assert_eq!(os_version::string(version), "15.3.1");
        assert_eq!(os_version::major(version), 15);
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn os_version_major_falls_back_to_zero_like_the_old_stdout_parsing() {
        assert_eq!(
            os_version::major(os_version::OsVersion {
                major: -1,
                minor: 0,
                patch: 0,
            }),
            0
        );
        assert_eq!(
            os_version::string(os_version::OsVersion {
                major: 26,
                minor: 0,
                patch: 0,
            }),
            "26.0.0"
        );
    }

    async fn smoke(model: Model, variable: &str) {
        if model == Model::SenseVoice {
            openless_sherpa_engine::ensure_installed(
                crate::persistence::data_dir().unwrap(),
                false,
            )
            .await
            .unwrap();
        }
        let directory = PathBuf::from(
            std::env::var_os(variable)
                .expect("set the model-directory environment variable for this ignored smoke test"),
        );
        let runtime = ExperimentalNativeRuntime::with_idle_limit(|| 300);
        let started = std::time::Instant::now();
        runtime.prepare(model, directory.clone()).await.unwrap();
        let load = started.elapsed();
        let warm_started = std::time::Instant::now();
        runtime.prepare(model, directory.clone()).await.unwrap();
        let warm_prepare = warm_started.elapsed();
        let wav = std::fs::read(
            std::env::var_os("OPENLESS_ASR_ENGLISH_TEST_WAV")
                .expect("provide the English 16kHz PCM smoke-test WAV"),
        )
        .unwrap();
        let samples = super::super::test_run::decode_wav_16k_mono(&wav).unwrap();
        let pcm = samples
            .iter()
            .flat_map(|s| ((s * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes())
            .collect();
        let inference = std::time::Instant::now();
        let text = runtime
            .transcribe(
                model,
                directory,
                pcm,
                compute_policy::Sample::begin(),
                watch::channel(false).0,
            )
            .await
            .unwrap();
        println!(
            "{model:?}: load={load:?} warm_prepare={warm_prepare:?} inference={:?} audio={:.3}s text={text}",
            inference.elapsed(),
            samples.len() as f64 / 16000.0
        );
        let normalized = text.to_lowercase();
        assert!(
            normalized.contains("hello")
                && normalized.contains("test")
                && normalized.contains("system"),
            "unexpected fixture transcription: {text}"
        );
        runtime.release(model).await.unwrap();
    }
    #[test]
    fn sherpa_library_in_use_reflects_only_sensevoice() {
        let runtime = ExperimentalNativeRuntime::with_idle_limit(|| 0);
        assert!(!runtime.sherpa_library_in_use());
        #[cfg(target_arch = "aarch64")]
        {
            let gemma_call = runtime.gemma.enter_call();
            assert!(!runtime.sherpa_library_in_use());
            drop(gemma_call);
        }
        let sense_call = runtime.sense.enter_call();
        assert!(runtime.sherpa_library_in_use());
        drop(sense_call);
        assert!(!runtime.sherpa_library_in_use());
    }

    #[tokio::test]
    #[ignore = "requires pinned SenseVoice package; no download in the test"]
    async fn sensevoice_recognizes_public_fixture() {
        smoke(Model::SenseVoice, "OPENLESS_SENSEVOICE_MODEL_DIR").await;
    }
    #[tokio::test]
    #[ignore = "requires the pinned SenseVoice package and a 16 kHz Mandarin fixture"]
    async fn sensevoice_recognizes_mandarin() {
        openless_sherpa_engine::ensure_installed(crate::persistence::data_dir().unwrap(), false)
            .await
            .unwrap();
        let directory = PathBuf::from(
            std::env::var_os("OPENLESS_SENSEVOICE_MODEL_DIR").expect("model directory"),
        );
        let wav = std::fs::read(
            std::env::var_os("OPENLESS_SENSEVOICE_CHINESE_WAV").expect("Mandarin WAV path"),
        )
        .unwrap();
        let samples = super::super::test_run::decode_wav_16k_mono(&wav).unwrap();
        let pcm = samples
            .iter()
            .flat_map(|s| ((s * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes())
            .collect();
        let runtime = ExperimentalNativeRuntime::with_idle_limit(|| 300);
        runtime
            .prepare(Model::SenseVoice, directory.clone())
            .await
            .unwrap();
        let text = runtime
            .transcribe(
                Model::SenseVoice,
                directory,
                pcm,
                compute_policy::Sample::begin(),
                watch::channel(false).0,
            )
            .await
            .unwrap();
        println!("SenseVoice Mandarin: {text}");
        assert!(
            text.chars()
                .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                .count()
                >= 4
        );
        runtime.release(Model::SenseVoice).await.unwrap();
    }
    #[cfg(target_arch = "aarch64")]
    #[tokio::test]
    #[ignore = "requires pinned English Core ML package and macOS 15+"]
    async fn gemma_recognizes_public_fixture() {
        smoke(Model::EmbeddingGemma, "OPENLESS_GEMMA_MODEL_DIR").await;
    }
}

#[cfg(target_arch = "aarch64")]
mod gemma;
