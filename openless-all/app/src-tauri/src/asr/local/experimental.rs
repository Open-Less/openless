//! Independent experimental engines. They never reuse/release the legacy ASR
//! caches, and all model I/O and inference runs off the audio/UI threads.
use futures_util::future::BoxFuture;
use openless_core::experimental_asr::{
    ExperimentalAsrModel as Model, ExperimentalAsrRuntime, ExperimentalAsrService,
};
use openless_core::{
    AudioConsumer, BackendError, BackendErrorCode, DictationContext, SessionId, TextStreamSink,
    TranscriptOutput, TranscriptionEngine, TranscriptionSession,
};
#[path = "experimental/compute_policy.rs"]
mod compute_policy;

use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};

fn failure(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, e.to_string())
}
struct Loaded {
    directory: PathBuf,
    cpu_threads: i32,
    engine: Engine,
}
enum Engine {
    Unavailable,
}
pub struct ExperimentalNativeRuntime {
    work: Arc<Mutex<()>>,
    loaded: [Arc<Mutex<Option<Loaded>>>; Model::ALL.len()],
    generation: [Arc<AtomicU64>; Model::ALL.len()],
}
fn index(model: Model) -> usize {
    match model {
        Model::SenseVoice => 0,
        Model::EmbeddingGemma => 1,
        Model::TextStream => 2,
    }
}
impl ExperimentalNativeRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            work: Arc::new(Mutex::new(())),
            loaded: std::array::from_fn(|_| Arc::new(Mutex::new(None))),
            generation: std::array::from_fn(|_| Arc::new(AtomicU64::new(0))),
        })
    }
    pub fn unavailable(model: Model) -> Option<String> {
        match model {
            Model::TextStream if cfg!(all(target_os = "macos", target_arch = "aarch64")) => None,
            Model::TextStream => Some("appleSiliconMac14Required".into()),
            Model::SenseVoice if cfg!(target_os = "macos") => None,
            Model::SenseVoice => Some("desktopRuntimeRequired".into()),
            Model::EmbeddingGemma => {
                Some("appleSiliconMac15Required".into())
            }
        }
    }
    fn transcribe(
        &self,
        model: Model,
        directory: PathBuf,
        pcm: Vec<u8>,
        cancelled: Arc<AtomicBool>,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let loaded = Arc::clone(&self.loaded[index(model)]);
        let generation = Arc::clone(&self.generation[index(model)]);
        let expected = generation.load(Ordering::Acquire);
        let work = Arc::clone(&self.work);
        Box::pin(async move {
            let timeout_cancelled = Arc::clone(&cancelled);
            let task = tokio::task::spawn_blocking(move || {
                let _background = compute_policy::BackgroundScope::enter();
                let _work = work.lock().map_err(failure)?;
                let budget = compute_policy::Budget::capture();
                let pacer = compute_policy::Pacer::new(budget);
                let mut guard = loaded.lock().map_err(failure)?;
                let ready = guard
                    .as_mut()
                    .filter(|m| m.directory == directory)
                    .ok_or_else(|| failure("Experimental model was unloaded; enable it again"))?;
                let check = || {
                    if cancelled.load(Ordering::Acquire)
                        || generation.load(Ordering::Acquire) != expected
                    {
                        Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "Experimental transcription cancelled",
                        ))
                    } else {
                        Ok(())
                    }
                };
                check()?;
                if pcm.len() % 2 != 0 {
                    return Err(failure("Invalid PCM length"));
                }
                let samples = pcm
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
                    .collect::<Vec<_>>();
                let text = match &mut ready.engine {
                    Engine::Unavailable => return Err(failure("Unsupported experimental runtime")),
                };
                check()?;
                Ok(text)
            });
            tokio::time::timeout(std::time::Duration::from_secs(180), task)
                .await
                .map_err(|_| {
                    timeout_cancelled.store(true, Ordering::Release);
                    failure("Experimental transcription timed out")
                })?
                .map_err(failure)?
        })
    }
}
impl ExperimentalAsrRuntime for ExperimentalNativeRuntime {
    fn unavailable_reason(&self, model: Model) -> Option<String> {
        Self::unavailable(model)
    }
    fn ensure_engine(&self, model: Model) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let _ = model;
            Ok(())
        })
    }
    fn install(
        &self,
        model: Model,
        directory: PathBuf,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let _ = (model, directory);
        Box::pin(async { Ok(()) })
    }
    fn installed(&self, model: Model, directory: &std::path::Path) -> bool {
        if model == Model::TextStream {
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
        let loaded = Arc::clone(&self.loaded[index(model)]);
        let generation = Arc::clone(&self.generation[index(model)]);
        let expected = generation.load(Ordering::Acquire);
        let work = Arc::clone(&self.work);
        let engine_ready = self.ensure_engine(model);
        Box::pin(async move {
            if let Some(reason) = Self::unavailable(model) {
                return Err(failure(reason));
            }
            engine_ready.await?;
            tokio::task::spawn_blocking(move || {
                let _background = compute_policy::BackgroundScope::enter();
                let _work = work.lock().map_err(failure)?;
                let budget = compute_policy::Budget::capture();
                let mut slot = loaded.lock().map_err(failure)?;
                if generation.load(Ordering::Acquire) != expected {
                    return Err(failure("Experimental model was disabled while loading"));
                }
                if slot.as_ref().is_some_and(|v| {
                    v.directory == directory
                        && (model != Model::SenseVoice || v.cpu_threads <= budget.threads)
                }) {
                    return Ok(());
                }
                openless_core::experimental_asr::verify_package(model, &directory)?;
                *slot = None;
                let loading = std::time::Instant::now();
                let engine = match model {
                    #[allow(unreachable_patterns)]
                    _ => return Err(failure("Unsupported experimental runtime")),
                };
                if generation.load(Ordering::Acquire) != expected {
                    return Err(failure("Experimental model was disabled while loading"));
                }
                log::info!(
                    "[experimental-asr] model={model:?} stage=load elapsed_ms={}",
                    loading.elapsed().as_millis()
                );
                *slot = Some(Loaded {
                    directory,
                    cpu_threads: if model == Model::SenseVoice {
                        1
                    } else {
                        budget.threads
                    },
                    engine,
                });
                Ok(())
            })
            .await
            .map_err(failure)?
        })
    }
    fn release(&self, model: Model) -> BoxFuture<'static, Result<(), BackendError>> {
        self.generation[index(model)].fetch_add(1, Ordering::AcqRel);
        let loaded = Arc::clone(&self.loaded[index(model)]);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                loaded.lock().map_err(failure)?.take();
                Ok(())
            })
            .await
            .map_err(failure)?
        })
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
            runtime.prepare(model, directory.clone()).await?;
            models.check_lease(model, generation)?;
            Ok(Arc::new(ExperimentalSession {
                model,
                generation,
                directory,
                models,
                runtime,
                pcm: Mutex::new(Vec::new()),
                cancelled: Arc::new(AtomicBool::new(false)),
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
    pcm: Mutex<Vec<u8>>,
    cancelled: Arc<AtomicBool>,
    overflowed: AtomicBool,
    finished: AtomicBool,
}
impl AudioConsumer for ExperimentalSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        if self.cancelled.load(Ordering::Acquire) || self.finished.load(Ordering::Acquire) {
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
        let cancelled = Arc::clone(&self.cancelled);
        let models = Arc::clone(&self.models);
        let runtime = Arc::clone(&self.runtime);
        let model = self.model;
        let generation = self.generation;
        let directory = self.directory.clone();
        Box::pin(async move {
            if invalid {
                return Err(failure(
                    "Recording already finalized or exceeds the experimental ten-minute limit",
                ));
            }
            if cancelled.load(Ordering::Acquire) {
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
                .transcribe(model, directory, pcm, Arc::clone(&cancelled))
                .await?;
            if cancelled.load(Ordering::Acquire) {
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
        self.cancelled.store(true, Ordering::Release);
        self.pcm.lock().unwrap().clear();
        Box::pin(async { Ok(()) })
    }
}
