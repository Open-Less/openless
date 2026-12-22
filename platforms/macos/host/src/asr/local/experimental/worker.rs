//! The desktop process keeps the engine lease, the child owns the native
//! handles. A decode always carries its model identity so idle eviction or a
//! previous crash can be recovered without replaying the recording session.
use super::*;
use openless_asr_supervisor::{serve, LocalAsrSupervisor, WorkerError};
use std::sync::atomic::AtomicUsize;

const LOAD_TIMEOUT: Duration = Duration::from_secs(90);

fn request_timeout(model: Model, pcm_len: usize, loading: bool) -> Duration {
    if pcm_len == 0 {
        return LOAD_TIMEOUT;
    }
    let duration_ms = pcm_len as u64 / 32;
    let transcribe =
        openless_core::provider_rules::native_transcribe_timeout(model.provider_type(), duration_ms);
    if loading {
        transcribe.saturating_add(LOAD_TIMEOUT)
    } else {
        transcribe
    }
}

pub(super) struct CallGuard<'a>(&'a AtomicUsize);
impl Drop for CallGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Request {
    model: Model,
    directory: PathBuf,
    avoid_gpu: bool,
    cores: f64,
}

pub(super) fn cancelled() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "Local transcription cancelled")
}

pub(super) struct Engine {
    model: Model,
    supervisor: LocalAsrSupervisor,
    epoch: AtomicU64,
    active_calls: AtomicUsize,
    avoid_gpu: AtomicBool,
    idle_limit: Arc<dyn Fn() -> u32 + Send + Sync>,
    route: tokio::sync::Mutex<()>,
}

impl Engine {
    pub(super) fn new(model: Model, idle_limit: Arc<dyn Fn() -> u32 + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            model,
            #[cfg(not(test))]
            supervisor: LocalAsrSupervisor::new("mac-local"),
            #[cfg(test)]
            supervisor: LocalAsrSupervisor::for_desktop_test("mac-local"),
            epoch: AtomicU64::new(0),
            active_calls: AtomicUsize::new(0),
            avoid_gpu: AtomicBool::new(false),
            idle_limit,
            route: tokio::sync::Mutex::new(()),
        })
    }

    pub(super) fn enter_call(&self) -> CallGuard<'_> {
        self.active_calls.fetch_add(1, Ordering::AcqRel);
        CallGuard(&self.active_calls)
    }

    pub(super) fn in_use(&self) -> bool {
        self.supervisor.is_running() || self.active_calls.load(Ordering::Acquire) > 0
    }

    pub(super) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    pub(super) fn running(&self) -> bool {
        self.supervisor.is_running()
    }

    pub(super) fn stop(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.supervisor.stop();
        self.avoid_gpu.store(false, Ordering::Release);
    }

    pub(super) async fn infer(
        &self,
        directory: PathBuf,
        pcm: &[u8],
        budget: compute_policy::Budget,
    ) -> Result<String, BackendError> {
        let _active = self.enter_call();
        let epoch = self.epoch();
        let _route = self.route.lock().await;
        let mut request = Request {
            model: self.model,
            directory,
            avoid_gpu: self.avoid_gpu.load(Ordering::Acquire),
            cores: budget.cores,
        };
        loop {
            if self.epoch() != epoch {
                return Err(cancelled());
            }
            let timeout = request_timeout(self.model, pcm.len(), !self.supervisor.is_running());
            let response = self
                .supervisor
                .call::<_, Result<String, BackendError>>(&request, pcm, timeout)
                .await;
            if self.epoch() != epoch {
                return Err(cancelled());
            }
            match response {
                Ok(result) => {
                    let ttl = (self.idle_limit)();
                    if ttl < openless_core::shared_types::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS {
                        self.supervisor
                            .release_after(Duration::from_secs(ttl.into()));
                    }
                    return result;
                }
                Err(WorkerError::Stopped) => return Err(cancelled()),
                Err(error)
                    if self.model == Model::EmbeddingGemma
                        && !request.avoid_gpu
                        && (error.is_process_failure()
                            || matches!(error, WorkerError::Failed(_))) =>
                {
                    // No partial transcripts are published by this batch engine.
                    // Release the failed accelerator process before disabling GPU execution.
                    self.supervisor.stop();
                    self.avoid_gpu.store(true, Ordering::Release);
                    request.avoid_gpu = true;
                    log::warn!("[experimental-asr] model=gemma stage=retry device=cpu+neural-engine");
                }
                Err(error) => return Err(failure(error)),
            }
        }
    }
}

enum NativeModel {
    Sense(openless_sherpa_engine::native::OfflineRecognizer),
    #[cfg(target_arch = "aarch64")]
    Gemma(gemma::Handle),
}

impl NativeModel {
    fn load(request: &Request) -> anyhow::Result<Self> {
        match request.model {
            Model::SenseVoice => {
                openless_sherpa_engine::load_installed(&crate::persistence::data_dir()?)?;
                Ok(Self::Sense(
                    openless_sherpa_engine::native::OfflineRecognizer::create(
                        openless_core::SherpaModelFamily::SenseVoice,
                        &request.directory,
                    )?,
                ))
            }
            #[cfg(target_arch = "aarch64")]
            Model::EmbeddingGemma => Ok(Self::Gemma(gemma::Handle::load(
                &request.directory,
                request.avoid_gpu,
                &|| false,
            )?)),
            _ => anyhow::bail!("Unsupported local model"),
        }
    }

    fn decode(&mut self, pcm: &[u8], budget: compute_policy::Budget) -> anyhow::Result<String> {
        anyhow::ensure!(pcm.len().is_multiple_of(2), "Invalid PCM length");
        let samples = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
            .collect::<Vec<_>>();
        match self {
            Self::Sense(recognizer) => {
                let pacer = compute_policy::Pacer::new(budget);
                let mut parts = Vec::new();
                for chunk in samples.chunks(16_000 * 20) {
                    let stream = recognizer.create_stream()?;
                    stream.accept_waveform(16_000, chunk);
                    recognizer.decode(&stream);
                    parts.push(
                        stream
                            .get_result()
                            .ok_or_else(|| anyhow::anyhow!("SenseVoice returned no result"))?
                            .text,
                    );
                    pacer.checkpoint(|| false);
                }
                Ok(openless_core::asr::whisper::join_transcript_chunks(&parts))
            }
            #[cfg(target_arch = "aarch64")]
            Self::Gemma(handle) => Ok(handle.transcribe(&samples, budget, &|| false)?),
        }
    }
}

pub(crate) fn run_worker() -> i32 {
    let _background = compute_policy::BackgroundScope::enter();
    let mut current: Option<(Model, PathBuf, bool, NativeModel)> = None;
    serve::<Request, Result<String, BackendError>>(move |request, pcm, _| {
        anyhow::ensure!(request.cores.is_finite() && request.cores > 0.0 && request.cores <= 2.0);
        let budget = compute_policy::Budget {
            cores: request.cores,
        };
        if !current.as_ref().is_some_and(|(model, dir, cpu, _)| {
            *model == request.model && dir == &request.directory && *cpu == request.avoid_gpu
        }) {
            if let Err(error) =
                openless_core::experimental_asr::verify_package(request.model, &request.directory)
            {
                return Ok(Err(error));
            }
            current.take();
            let engine = NativeModel::load(&request)?;
            current = Some((request.model, request.directory, request.avoid_gpu, engine));
        }
        let engine = &mut current.as_mut().expect("loaded above").3;
        if pcm.is_empty() {
            return Ok(Ok(String::new()));
        }
        Ok(Ok(engine.decode(&pcm, budget)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_timeout_aligns_with_native_transcribe_timeout_and_cold_load() {
        for model in [Model::SenseVoice, Model::EmbeddingGemma] {
            assert_eq!(request_timeout(model, 0, true), LOAD_TIMEOUT);
            assert_eq!(request_timeout(model, 0, false), LOAD_TIMEOUT);
            for duration_ms in [1_000_u64, 60_000, 600_000] {
                let pcm_len = (duration_ms * 32) as usize;
                let expected = openless_core::provider_rules::native_transcribe_timeout(
                    model.provider_type(),
                    duration_ms,
                );
                assert_eq!(request_timeout(model, pcm_len, false), expected);
                assert_eq!(
                    request_timeout(model, pcm_len, true),
                    expected.saturating_add(LOAD_TIMEOUT)
                );
            }
        }
    }

    #[test]
    fn engine_in_use_tracks_active_calls_without_spawning_worker() {
        let engine = Engine::new(Model::SenseVoice, Arc::new(|| 0));
        assert!(!engine.in_use());
        let first = engine.enter_call();
        assert!(engine.in_use());
        let second = engine.enter_call();
        assert!(engine.in_use());
        drop(first);
        assert!(engine.in_use());
        drop(second);
        assert!(!engine.in_use());
    }
}
