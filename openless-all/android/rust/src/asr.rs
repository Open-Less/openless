use futures_util::future::BoxFuture;
use openless_core::*;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
};
#[path = "asr/blocking_decode.rs"]
mod blocking_decode;
#[path = "asr/models.rs"]
mod models;
#[path = "asr/sherpa.rs"]
pub mod sherpa;
#[path = "asr/sherpa_provider.rs"]
pub mod sherpa_provider;
#[path = "asr/sherpa_runtime.rs"]
pub mod sherpa_runtime;

pub struct AsrPorts {
    pub transcription: Arc<dyn TranscriptionEngine>,
    pub polisher: Arc<dyn TextPolisher>,
    pub auxiliary_polisher: Arc<dyn TextPolisher>,
    pub model_store: Arc<ModelStore>,
    pub default_models_root: PathBuf,
    pub local_asr_runtime: Arc<dyn ModelRuntimeAdapter>,
    credentials: Arc<dyn CredentialStore>,
    spawner: Arc<dyn TaskSpawner>,
}
impl AsrPorts {
    pub fn dictation_engine(
        &self,
        recorder: Arc<dyn AudioRecorder>,
    ) -> Result<Arc<dyn DictationEngine>, BackendError> {
        let traditional = Arc::new(
            PipelineDictationEngine::new(
                recorder.clone(),
                self.transcription.clone(),
                self.polisher.clone(),
            )
            .with_local_startup_spawner(self.spawner.clone()),
        );
        let router = Arc::new(DictationEngineRouter::new(traditional));
        let omni: Arc<dyn DictationEngine> =
            Arc::new(SharedOmniDictationEngine::with_task_spawner(
                self.credentials.clone(),
                recorder,
                self.spawner.clone(),
            ));
        for provider in SHARED_OMNI_PROVIDER_TYPES {
            router.register_omni(*provider, omni.clone())?;
        }
        Ok(router)
    }
}

pub fn models_root(data_dir: &std::path::Path, base: Option<&str>) -> PathBuf {
    match base.map(str::trim).filter(|s| !s.is_empty()) {
        Some(base) => PathBuf::from(base).join("OpenLess").join("models"),
        None => data_dir.join("models"),
    }
}

pub fn build(
    credentials: Arc<dyn CredentialStore>,
    spawner: Arc<dyn TaskSpawner>,
    data_dir: PathBuf,
    models_base_dir: Option<String>,
) -> Result<AsrPorts, BackendError> {
    let model_store = Arc::new(ModelStore::new(ModelStoreConfig::new(models_root(
        &data_dir,
        models_base_dir.as_deref(),
    ))?)?);
    let native = Arc::new(NativeEngine {
        runtime: Arc::new(sherpa_runtime::SherpaOnnxRuntime::new()),
        generation: Arc::new(AtomicU64::new(0)),
        model_store: Arc::clone(&model_store),
        spawner: spawner.clone(),
    });
    let bundle = openless_core::ime_offline_asr::bundled_source_dir(&data_dir);
    if bundle.is_dir() {
        let store = Arc::clone(&model_store);
        let runtime = Arc::clone(&native.runtime);
        spawner.spawn(Box::pin(async move {
            let model_id = openless_core::ime_offline_asr::DEFAULT_MODEL_ID;
            match tokio::task::spawn_blocking(move || store.seed_bundled_model(model_id, &bundle))
                .await
            {
                Ok(Ok(directory)) if runtime.is_available() => {
                    if let Err(error) = runtime.ensure_loaded(model_id, &directory).await {
                        log::warn!("[native-sherpa] bundled recognizer warmup failed: {error}");
                    }
                }
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    log::warn!("[native-sherpa] bundled model registration failed: {error}")
                }
                Err(error) => log::warn!("[native-sherpa] bundled model worker failed: {error}"),
            }
        }));
    }
    let router = Arc::new(TranscriptionRouter::default());
    let cloud: Arc<dyn TranscriptionEngine> =
        Arc::new(SharedCloudTranscriptionEngine::with_task_spawner(
            Arc::clone(&credentials),
            Arc::clone(&native.spawner),
        ));
    for id in SHARED_CLOUD_ASR_PROVIDER_TYPES {
        router.register(*id, Arc::clone(&cloud))?;
    }
    for id in [sherpa::PROVIDER_ID, "sherpa-onnx"] {
        router.register(id, native.clone())?;
    }
    let polisher = Arc::new(TextPolisherRouter::default());
    let cloud: Arc<dyn TextPolisher> =
        Arc::new(SharedCloudTextPolisher::new(Arc::clone(&credentials)));
    for id in SHARED_CLOUD_LLM_PROVIDER_TYPES {
        polisher.register(*id, Arc::clone(&cloud))?;
    }
    let polisher: Arc<dyn TextPolisher> = polisher;
    let auxiliary_polisher = Arc::new(SharedAuxiliaryTextPolisher::new(
        credentials.clone(),
        Arc::clone(&polisher),
    ));
    Ok(AsrPorts {
        transcription: router,
        polisher,
        auxiliary_polisher,
        model_store,
        credentials,
        spawner,
        default_models_root: data_dir.join("models"),
        local_asr_runtime: Arc::new(models::NativeModels::new(native)),
    })
}

fn unsupported() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "native Sherpa inference requires arm64 Android",
    )
}
fn native_error(error: anyhow::Error) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, format!("{error:#}"))
}
fn diagnostic(
    probe: &str,
    hypotheses: &[&str],
    component: &str,
    stage: &str,
    metadata: serde_json::Value,
) {
    log::debug!("[native-sherpa] {probe} {hypotheses:?} {component} {stage} {metadata}");
}

struct NativeEngine {
    runtime: Arc<sherpa_runtime::SherpaOnnxRuntime>,
    generation: Arc<AtomicU64>,
    model_store: Arc<ModelStore>,
    spawner: Arc<dyn TaskSpawner>,
}
impl TranscriptionEngine for NativeEngine {
    fn start(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let runtime = Arc::clone(&self.runtime);
        let store = Arc::clone(&self.model_store);
        let release = Release::new(self, context.asr.keep_loaded_secs.unwrap_or(0));
        Box::pin(async move {
            if !runtime.is_available() {
                return Err(unsupported());
            }
            let model = context
                .asr
                .model
                .clone()
                .filter(|m| LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, m).is_ok())
                .unwrap_or_else(|| LocalAsrRuntime::SherpaOnnx.default_model().to_string());
            let target = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, model.clone())?;
            if !store.is_installed(&target)? {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Sherpa model is not downloaded",
                ));
            }
            let offset = Arc::new(AtomicU64::new(0));
            let segment = Arc::new(AtomicU64::new(0));
            let handler = Arc::new(move |emission: sherpa_runtime::SherpaTokenEmission| {
                let len = emission.text.chars().count() as u64;
                let at = if emission.is_new_segment {
                    let at = offset.fetch_add(len, Ordering::AcqRel);
                    segment.store(at, Ordering::Release);
                    at
                } else if emission.is_delta {
                    offset.fetch_add(len, Ordering::AcqRel)
                } else {
                    let at = segment.load(Ordering::Acquire);
                    offset.store(at + len, Ordering::Release);
                    at
                };
                if let Err(error) = partials.publish(TextStreamChunk {
                    text: emission.text,
                    offset: at,
                }) {
                    log::warn!("Sherpa partial publish failed: {error}");
                }
            });
            let provider = sherpa_provider::SherpaOnnxAsr::new_for_model(
                runtime,
                model.clone(),
                store.runtime_model_dir(&target)?,
                context.asr.language.clone(),
                Some(handler),
            )
            .await
            .map_err(native_error)?;
            Ok(Arc::new(NativeSession {
                inner: Arc::new(SessionInner { provider, release }),
                label: AsrCallLabel::new(context.asr.provider_type.clone(), Some(model)),
            }) as Arc<dyn TranscriptionSession>)
        })
    }
}
struct Release {
    runtime: Arc<sherpa_runtime::SherpaOnnxRuntime>,
    generation: Arc<AtomicU64>,
    expected: u64,
    keep_secs: u32,
    spawner: Arc<dyn TaskSpawner>,
    released: AtomicBool,
}
impl Release {
    fn new(engine: &NativeEngine, keep_secs: u32) -> Self {
        Self {
            runtime: engine.runtime.clone(),
            generation: engine.generation.clone(),
            expected: engine.generation.fetch_add(1, Ordering::AcqRel) + 1,
            keep_secs,
            spawner: engine.spawner.clone(),
            released: AtomicBool::new(false),
        }
    }
    fn schedule(&self) {
        if self.released.swap(true, Ordering::AcqRel)
            || self.keep_secs == LOCAL_ASR_KEEP_LOADED_FOREVER_SECS
        {
            return;
        }
        let runtime = self.runtime.clone();
        let generation = self.generation.clone();
        let expected = self.expected;
        let delay = std::time::Duration::from_secs(self.keep_secs as u64);
        self.spawner.spawn(Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            if let Err(error) = runtime.release_if_generation(&generation, expected).await {
                log::warn!("Sherpa release failed: {error:#}");
            }
        }));
    }
}
impl Drop for Release {
    fn drop(&mut self) {
        self.schedule();
    }
}
struct SessionInner {
    provider: sherpa_provider::SherpaOnnxAsr,
    release: Release,
}
impl Drop for SessionInner {
    fn drop(&mut self) {
        self.provider.cancel();
        self.release.schedule();
    }
}
#[derive(Clone)]
struct NativeSession {
    inner: Arc<SessionInner>,
    label: AsrCallLabel,
}
impl AudioConsumer for NativeSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.inner.provider.consume_pcm_chunk(pcm);
    }
}
impl TranscriptionSession for NativeSession {
    fn asr_call_label(&self) -> Option<AsrCallLabel> {
        Some(self.label.clone())
    }
    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let timeout = provider_rules::native_transcribe_timeout(
                sherpa::PROVIDER_ID,
                inner.provider.buffer_duration_ms(),
            );
            let result = inner
                .provider
                .transcribe(timeout)
                .await
                .map_err(native_error);
            if result.is_err() {
                inner.provider.cancel();
            }
            inner.release.schedule();
            result
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            inner.provider.cancel();
            inner.release.schedule();
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct UnusedCredentials;
    impl CredentialStore for UnusedCredentials {
        fn status(
            &self,
            _: UserPreferences,
        ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
            panic!("factory must not inspect vault")
        }
        fn read(
            &self,
            _: CredentialKey,
        ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
            panic!("factory must not read secrets")
        }
        fn write(
            &self,
            _: CredentialKey,
            _: SecretValue,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("factory must not write secrets")
        }
        fn remove(&self, _: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
            panic!("factory must not delete secrets")
        }
    }
    #[derive(Default)]
    struct QueuedSpawner(std::sync::Mutex<Vec<BoxFuture<'static, ()>>>);
    impl TaskSpawner for QueuedSpawner {
        fn spawn(&self, task: BoxFuture<'static, ()>) {
            self.0.lock().unwrap().push(task);
        }
    }
    struct UnusedRecorder;
    impl AudioRecorder for UnusedRecorder {
        fn start(
            &self,
            _: SessionId,
            _: Arc<DictationContext>,
            _: Arc<dyn AudioConsumer>,
            _: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
            panic!("factory must not capture audio")
        }
    }
    #[tokio::test]
    async fn factory_is_inert_and_keeps_shared_model_store_path() {
        let data = std::env::temp_dir().join(format!("native-asr-inert-{}", SessionId::new()));
        let tasks = Arc::new(QueuedSpawner::default());
        let ports = build(
            Arc::new(UnusedCredentials),
            tasks.clone(),
            data.clone(),
            None,
        )
        .unwrap();
        assert_eq!(ports.model_store.models_root_dir(), data.join("models"));
        assert_eq!(ports.default_models_root, data.join("models"));
        assert!(ports.dictation_engine(Arc::new(UnusedRecorder)).is_ok());
        assert!(tasks.0.lock().unwrap().is_empty());
        #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
        for provider in ["sherpa-onnx-local", "sherpa-onnx"] {
            let mut context = DictationContext::default();
            context.asr.provider_type = provider.to_string();
            struct Sink;
            impl TextStreamSink for Sink {
                fn publish(&self, _: TextStreamChunk) -> Result<(), BackendError> {
                    panic!("unsupported target must not publish text")
                }
            }
            let result = ports
                .transcription
                .start(SessionId::new(), Arc::new(context), Arc::new(Sink))
                .await;
            assert!(matches!(
                result,
                Err(BackendError {
                    code: BackendErrorCode::Unsupported,
                    ..
                })
            ));
        }
    }
    #[test]
    fn dropped_release_uses_injected_executor_exactly_once() {
        let spawner = Arc::new(QueuedSpawner::default());
        let release = Release {
            runtime: Arc::new(sherpa_runtime::SherpaOnnxRuntime::new()),
            generation: Arc::new(AtomicU64::new(1)),
            expected: 1,
            keep_secs: 0,
            spawner: spawner.clone(),
            released: AtomicBool::new(false),
        };
        release.schedule();
        release.schedule();
        drop(release);
        assert_eq!(spawner.0.lock().unwrap().len(), 1);
        let release = Release {
            runtime: Arc::new(sherpa_runtime::SherpaOnnxRuntime::new()),
            generation: Arc::new(AtomicU64::new(1)),
            expected: 1,
            keep_secs: LOCAL_ASR_KEEP_LOADED_FOREVER_SECS,
            spawner: spawner.clone(),
            released: AtomicBool::new(false),
        };
        drop(release);
        assert_eq!(spawner.0.lock().unwrap().len(), 1);
    }
    #[test]
    fn model_paths_preserve_old_layout() {
        let data = std::path::Path::new("/private/files/OpenLess");
        assert_eq!(models_root(data, None), data.join("models"));
        assert_eq!(models_root(data, Some("  ")), data.join("models"));
        assert_eq!(
            models_root(data, Some(" /storage/models ")),
            PathBuf::from("/storage/models/OpenLess/models")
        );
        assert!(ModelStoreConfig::new(models_root(data, Some("../bad"))).is_err());
    }
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    #[tokio::test]
    async fn unsupported_runtime_never_reports_model_load_success() {
        let runtime = sherpa_runtime::SherpaOnnxRuntime::new();
        assert!(runtime
            .ensure_loaded("sense-voice-small-zh", std::path::Path::new("unused"))
            .await
            .is_err());
        assert!(
            !runtime
                .status_snapshot("sense-voice-small-zh")
                .await
                .runtime_ready
        );
    }
}
