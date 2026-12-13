use super::*;
use std::collections::HashMap;

pub(super) struct NativeModels {
    engine: Arc<NativeEngine>,
    leases: std::sync::Mutex<HashMap<u64, u64>>,
}
impl NativeModels {
    pub(super) fn new(engine: Arc<NativeEngine>) -> Self {
        Self {
            engine,
            leases: Default::default(),
        }
    }
    fn check(target: &LocalAsrTarget) -> Result<(), BackendError> {
        if target.runtime != LocalAsrRuntime::SherpaOnnx
            || !cfg!(all(target_os = "android", target_arch = "aarch64"))
        {
            return Err(unsupported());
        }
        Ok(())
    }
}
impl ModelRuntimeAdapter for NativeModels {
    fn engine_available(&self, runtime: LocalAsrRuntime) -> bool {
        runtime == LocalAsrRuntime::SherpaOnnx && self.engine.runtime.is_available()
    }
    fn runtime_status(
        &self,
        settings: LocalAsrSettings,
        _: PathBuf,
    ) -> BoxFuture<'static, Result<LocalAsrRuntimeStatus, BackendError>> {
        let runtime = self.engine.runtime.clone();
        Box::pin(async move {
            if settings.runtime != LocalAsrRuntime::SherpaOnnx {
                return Err(unsupported());
            }
            let status = runtime.status_snapshot(&settings.active_model).await;
            Ok(LocalAsrRuntimeStatus {
                restart_required: false,
                runtime: settings.runtime,
                provider_id: status.provider_id,
                available: status.available,
                loaded: status.runtime_ready,
                active_model: status.active_model,
                model_id: status.loaded_model_id,
                keep_loaded_secs: settings.keep_loaded_secs,
                runtime_source: None,
                endpoint: None,
                operation: None,
                error: status.error,
                last_error: status.last_error,
                last_prepare_ms: status.last_prepare_ms,
                last_transcribe_ms: status.last_transcribe_ms,
                last_audio_ms: status.last_audio_ms,
            })
        })
    }
    fn prepare(
        &self,
        target: LocalAsrTarget,
        _: FoundryRuntimeSource,
        model_dir: PathBuf,
        progress: ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        let valid = Self::check(&target);
        self.invalidate_scheduled_release(target.runtime);
        let runtime = self.engine.runtime.clone();
        Box::pin(async move {
            valid?;
            runtime
                .ensure_loaded_with_progress(target.model_id(), model_dir, move |p| {
                    let phase = match p.phase {
                        sherpa::SherpaPreparePhase::Runtime => LocalAsrPreparePhase::Runtime,
                        sherpa::SherpaPreparePhase::Model => LocalAsrPreparePhase::Model,
                        sherpa::SherpaPreparePhase::Load => LocalAsrPreparePhase::Load,
                        sherpa::SherpaPreparePhase::Finished => LocalAsrPreparePhase::Finished,
                        sherpa::SherpaPreparePhase::Failed => LocalAsrPreparePhase::Failed,
                    };
                    progress(LocalAsrPrepareProgress {
                        runtime: LocalAsrRuntimeKind::SherpaOnnx,
                        phase,
                        model_alias: p.model_alias,
                        label: p.label,
                        percent: p.percent,
                        error: p.error,
                    });
                })
                .await
                .map_err(native_error)
        })
    }
    fn cancel_prepare(
        &self,
        runtime: LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = if self.engine_available(runtime) {
            self.engine.runtime.request_cancel_prepare();
            Ok(())
        } else {
            Err(unsupported())
        };
        Box::pin(async move { result })
    }
    fn release(&self, runtime: LocalAsrRuntime) -> BoxFuture<'static, Result<(), BackendError>> {
        let available = self.engine_available(runtime);
        self.invalidate_scheduled_release(runtime);
        let native = self.engine.runtime.clone();
        Box::pin(async move {
            if !available {
                return Err(unsupported());
            }
            native.release_now().await.map_err(native_error)
        })
    }
    fn preload(
        &self,
        target: LocalAsrTarget,
        model_dir: PathBuf,
        provider: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let valid = Self::check(&target);
        self.invalidate_scheduled_release(target.runtime);
        let native = self.engine.runtime.clone();
        Box::pin(async move {
            valid?;
            if !matches!(provider.as_str(), "sherpa-onnx-local" | "sherpa-onnx") {
                return Err(unsupported());
            }
            if target.model_id() == SHERPA_ZIPFORMER_ZH_14M_ID {
                return native
                    .ensure_loaded(target.model_id(), &model_dir)
                    .await
                    .map(|_| ())
                    .map_err(native_error);
            }
            let status = native.status_snapshot(target.model_id()).await;
            if status.runtime_ready && status.loaded_model_id.as_deref() == Some(target.model_id())
            {
                Ok(())
            } else {
                Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "prepare the selected native ASR model before preload",
                ))
            }
        })
    }
    fn claim_lease(&self, lease: LocalAsrRuntimeLease) {
        if Self::check(&lease.target).is_err() {
            return;
        }
        let generation = self.engine.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(lease.generation, generation);
    }
    fn preload_lease(
        &self,
        lease: LocalAsrRuntimeLease,
        model_dir: PathBuf,
        provider: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = self.preload(lease.target.clone(), model_dir, provider);
        self.claim_lease(lease);
        result
    }
    fn release_lease(
        &self,
        lease: LocalAsrRuntimeLease,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let valid = Self::check(&lease.target);
        let expected = self
            .leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&lease.generation);
        let native = self.engine.runtime.clone();
        let generation = self.engine.generation.clone();
        Box::pin(async move {
            valid?;
            if let Some(expected) = expected {
                native
                    .release_if_generation(&generation, expected)
                    .await
                    .map_err(native_error)?;
            }
            Ok(())
        })
    }
    fn test_model(
        &self,
        target: LocalAsrTarget,
        model_dir: PathBuf,
    ) -> BoxFuture<'static, Result<LocalAsrTestResult, BackendError>> {
        self.test_model_for_provider(target, model_dir, sherpa::PROVIDER_ID.to_string())
    }
    fn test_model_for_provider(
        &self,
        target: LocalAsrTarget,
        model_dir: PathBuf,
        provider_type: String,
    ) -> BoxFuture<'static, Result<LocalAsrTestResult, BackendError>> {
        let valid = Self::check(&target);
        let runtime = self.engine.runtime.clone();
        let release = Release::new(&self.engine, 0);
        Box::pin(async move {
            valid?;
            if !matches!(provider_type.as_str(), "sherpa-onnx" | "sherpa-onnx-local") {
                return Err(unsupported());
            }
            let pcm =
                openless_core::audio::decode_dictation_wav(include_bytes!("local-asr-test.wav"))?;
            let audio_ms = openless_core::asr::pcm::pcm_duration_ms(pcm);
            let started = std::time::Instant::now();
            runtime
                .ensure_loaded(target.model_id(), &model_dir)
                .await
                .map_err(native_error)?;
            let load_ms = started.elapsed().as_millis() as u64;
            let started = std::time::Instant::now();
            let provider = sherpa_provider::SherpaOnnxAsr::new_for_model(
                runtime,
                target.model_id().to_string(),
                model_dir,
                None,
                None,
            )
            .await
            .map_err(native_error)?;
            provider.consume_pcm_chunk(pcm);
            let output = provider
                .transcribe(std::time::Duration::from_secs(30))
                .await
                .map_err(native_error)?;
            release.schedule();
            Ok(LocalAsrTestResult {
                target,
                backend: provider_type,
                expected_text: "Hello. This is a test of the Voxtrail speech-to-text system."
                    .into(),
                transcribed_text: output.text,
                audio_ms,
                load_ms,
                transcribe_ms: started.elapsed().as_millis() as u64,
            })
        })
    }
    fn invalidate_scheduled_release(&self, runtime: LocalAsrRuntime) {
        if runtime == LocalAsrRuntime::SherpaOnnx {
            self.engine.generation.fetch_add(1, Ordering::AcqRel);
        }
    }
    fn rebind_storage(
        &self,
        _: PathBuf,
    ) -> BoxFuture<'static, Result<StorageRebind, BackendError>> {
        self.invalidate_scheduled_release(LocalAsrRuntime::SherpaOnnx);
        let native = self.engine.runtime.clone();
        Box::pin(async move {
            native.release_now().await.map_err(native_error)?;
            Ok(StorageRebind::Applied)
        })
    }
}
