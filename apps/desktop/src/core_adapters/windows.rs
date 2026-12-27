use super::*;

use openless_core::{
    TextStreamChunk, TextStreamSink, TranscriptOutput, TranscriptionSession,
    VoiceActivationCommand, VoiceActivationConfig, VoiceActivationError, VoiceActivationPhase,
    VoiceActivationSignal, VoiceActivationStopReason, VoiceCommandRecognizer,
    VoiceDictationHandoff, VoiceDictationHandoffRequest,
};
use std::sync::atomic::{AtomicU32, AtomicU64};
#[derive(Clone)]
pub(crate) struct NativeAsrDependencies {
    foundry: Arc<crate::asr::local::FoundryLocalRuntime>,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    foundry_generation: Arc<AtomicU64>,
    sherpa_generation: Arc<AtomicU64>,
}

impl NativeAsrDependencies {
    pub(crate) fn new(
        foundry: Arc<crate::asr::local::FoundryLocalRuntime>,
        sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    ) -> Self {
        Self {
            foundry,
            sherpa,
            foundry_generation: Arc::new(AtomicU64::new(0)),
            sherpa_generation: Arc::new(AtomicU64::new(0)),
        }
    }
}

pub(super) fn install(
    dependencies: &mut openless_core::BackendDependencies,
    app: &AppHandleSlot,
    backend: &BackendSlot,
    transcription: &openless_core::TranscriptionRouter,
    model_store: Option<Arc<openless_core::ModelStore>>,
    preferences: Arc<openless_core::PreferencesStore>,
) {
    let native_asr_dependencies = NativeAsrDependencies::new(
        Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
        Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
    );
    let warm_hub = warm_capture_hub();
    let voice_activation_runtime = Arc::new(NativeVoiceActivationRuntime::new(
        Arc::clone(app),
        Arc::clone(backend),
        Arc::clone(&native_asr_dependencies.sherpa),
        model_store.clone(),
        Arc::clone(&warm_hub),
        Arc::clone(&preferences),
    ));
    let local_asr_runtime = Arc::new(NativeLocalAsrRuntimeAdapter::new(
        native_asr_dependencies.clone(),
    ));
    let native_asr: Arc<dyn TranscriptionEngine> = Arc::new(NativeTranscriptionEngine::new(
        native_asr_dependencies,
        model_store.clone(),
        Arc::clone(backend),
    ));
    for provider_type in [
        crate::asr::local::foundry::PROVIDER_ID,
        "foundry-local",
        "foundry-whisper",
    ] {
        transcription
            .register(provider_type, Arc::clone(&native_asr))
            .expect("native ASR provider ids are non-empty");
    }
    for provider_type in [crate::asr::local::sherpa::PROVIDER_ID, "sherpa-onnx"] {
        transcription
            .register(provider_type, Arc::clone(&native_asr))
            .expect("native ASR provider ids are non-empty");
    }
    dependencies.voice_activation_runtime = Some(voice_activation_runtime);
    dependencies.local_asr_runtime = Some(local_asr_runtime);
    dependencies.services.host_context = Arc::new(NativeHostContextAdapter::default());
    dependencies.services.edit_observation = Arc::new(NativeEditObservationAdapter {
        app: Arc::clone(app),
        watcher: Mutex::new(None),
    });
    dependencies.text_inserter = Arc::new(NativeTextInserter::new(app.clone(), backend.clone()));
}

fn local_asr_backend_error(code: BackendErrorCode, error: impl std::fmt::Display) -> BackendError {
    BackendError::new(code, error.to_string())
}

struct NativeLocalAsrRuntimeAdapter {
    native: NativeAsrDependencies,
}

impl NativeLocalAsrRuntimeAdapter {
    fn new(native: NativeAsrDependencies) -> Self {
        Self { native }
    }
}

impl openless_core::ModelRuntimeAdapter for NativeLocalAsrRuntimeAdapter {
    fn sherpa_library(&self) -> Option<Arc<dyn openless_core::SherpaLibrary>> {
        Some(Arc::new(openless_sherpa_engine::Library(
            crate::persistence::data_dir().ok()?,
        )))
    }

    fn engine_available(&self, runtime: openless_core::LocalAsrRuntime) -> bool {
        match runtime {
            openless_core::LocalAsrRuntime::Generic => false,
            openless_core::LocalAsrRuntime::Foundry => true,
            openless_core::LocalAsrRuntime::SherpaOnnx => true,
        }
    }

    fn supports_model(&self, target: &openless_core::LocalAsrTarget) -> bool {
        self.engine_available(target.runtime)
    }

    fn ensure_engine(
        &self,
        runtime: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            if runtime == openless_core::LocalAsrRuntime::SherpaOnnx {
                let data_dir = crate::persistence::data_dir().map_err(|error| {
                    local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
                })?;
                openless_sherpa_engine::ensure_installed(data_dir, true)
                    .await
                    .map_err(|e| {
                        local_asr_backend_error(BackendErrorCode::Platform, format!("{e:#}"))
                    })?;
            }
            Ok(())
        })
    }

    fn inspect_native_models(
        &self,
        targets: Vec<openless_core::LocalAsrTarget>,
    ) -> BoxFuture<'static, Result<Vec<openless_core::NativeModelState>, BackendError>> {
        let foundry = Arc::clone(&self.native.foundry);
        Box::pin(async move {
            let foundry_targets = targets
                .into_iter()
                .filter(|target| target.runtime == openless_core::LocalAsrRuntime::Foundry)
                .collect::<Vec<_>>();
            if foundry_targets.is_empty() {
                return Ok(Vec::new());
            }
            let aliases = foundry_targets
                .iter()
                .map(|target| target.model_id().to_string())
                .collect::<Vec<_>>();
            let states = foundry.inspect_models(&aliases).await.map_err(|error| {
                local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
            })?;
            Ok(states
                .into_iter()
                .filter_map(|state| {
                    foundry_targets
                        .iter()
                        .find(|target| target.model_id() == state.alias)
                        .cloned()
                        .map(|target| openless_core::NativeModelState {
                            target,
                            installed: state.cached,
                            size_bytes: state.size_bytes,
                            display_name: state.display_name,
                        })
                })
                .collect())
        })
    }

    fn restart_required(&self, runtime: openless_core::LocalAsrRuntime) -> bool {
        if runtime == openless_core::LocalAsrRuntime::Foundry {
            return self.native.foundry.restart_required();
        }
        let _ = runtime;
        false
    }

    fn download_native_model(
        &self,
        target: openless_core::LocalAsrTarget,
        source: openless_core::FoundryRuntimeSource,
        progress: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let foundry = Arc::clone(&self.native.foundry);
        Box::pin(async move {
            if target.runtime != openless_core::LocalAsrRuntime::Foundry {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "native download is only available for Foundry",
                ));
            }
            foundry
                .download_with_progress(target.model_id(), source.as_str(), move |payload| {
                    let phase = match payload.phase {
                        crate::asr::local::foundry::FoundryPreparePhase::Runtime => {
                            openless_core::LocalAsrPreparePhase::Runtime
                        }
                        crate::asr::local::foundry::FoundryPreparePhase::Model => {
                            openless_core::LocalAsrPreparePhase::Model
                        }
                        crate::asr::local::foundry::FoundryPreparePhase::Load => {
                            openless_core::LocalAsrPreparePhase::Load
                        }
                        crate::asr::local::foundry::FoundryPreparePhase::Finished => {
                            openless_core::LocalAsrPreparePhase::Finished
                        }
                        crate::asr::local::foundry::FoundryPreparePhase::Failed => {
                            openless_core::LocalAsrPreparePhase::Failed
                        }
                    };
                    progress(openless_core::LocalAsrPrepareProgress {
                        runtime: openless_core::LocalAsrRuntimeKind::Foundry,
                        phase,
                        model_alias: payload.model_alias,
                        label: payload.label,
                        percent: payload.percent,
                        error: payload.error,
                    });
                })
                .await
                .map_err(map_native_asr_error)
        })
    }

    fn native_model_dir(
        &self,
        target: openless_core::LocalAsrTarget,
        fallback: PathBuf,
    ) -> BoxFuture<'static, Result<PathBuf, BackendError>> {
        if target.runtime != openless_core::LocalAsrRuntime::Foundry {
            return Box::pin(async move { Ok(fallback) });
        }
        let foundry = Arc::clone(&self.native.foundry);
        Box::pin(async move {
            foundry
                .model_dir_for_alias(target.model_id())
                .await
                .map_err(|error| {
                    local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
                })
        })
    }

    fn delete_native_model(
        &self,
        target: openless_core::LocalAsrTarget,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let foundry = Arc::clone(&self.native.foundry);
        Box::pin(async move {
            if target.runtime != openless_core::LocalAsrRuntime::Foundry {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "only Foundry uses native model deletion",
                ));
            }
            foundry
                .delete_model(target.model_id())
                .await
                .map_err(|error| {
                    local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
                })
        })
    }

    fn rebind_storage(
        &self,
        _models_root: PathBuf,
    ) -> BoxFuture<'static, Result<openless_core::StorageRebind, BackendError>> {
        self.native.foundry.rebind_storage();
        Box::pin(async move { Ok(openless_core::StorageRebind::Applied) })
    }

    fn runtime_status(
        &self,
        settings: openless_core::LocalAsrSettings,
        _model_dir: PathBuf,
    ) -> BoxFuture<'static, Result<openless_core::LocalAsrRuntimeStatus, BackendError>> {
        let foundry = Arc::clone(&self.native.foundry);
        let sherpa = Arc::clone(&self.native.sherpa);
        Box::pin(async move {
            match settings.runtime {
                openless_core::LocalAsrRuntime::Generic => {
                    let loaded: Option<String> = None;
                    Ok(openless_core::LocalAsrRuntimeStatus {
                        restart_required: false,
                        runtime: settings.runtime,
                        provider_id: settings.provider_id,
                        available: false,
                        loaded: loaded.is_some(),
                        active_model: settings.active_model,
                        model_id: loaded,
                        keep_loaded_secs: settings.keep_loaded_secs,
                        runtime_source: None,
                        endpoint: None,
                        operation: None,
                        error: None,
                        last_error: None,
                        last_prepare_ms: None,
                        last_transcribe_ms: None,
                        last_audio_ms: None,
                    })
                }
                openless_core::LocalAsrRuntime::Foundry => {
                    let status = foundry
                        .status_snapshot(
                            &settings.active_model,
                            settings.runtime_source.unwrap_or_default().as_str(),
                        )
                        .await;
                    Ok(openless_core::LocalAsrRuntimeStatus {
                        restart_required: false,
                        runtime: settings.runtime,
                        provider_id: status.provider_id,
                        available: status.available,
                        loaded: status.runtime_ready,
                        active_model: status.active_model,
                        model_id: status.loaded_model_id,
                        keep_loaded_secs: settings.keep_loaded_secs,
                        runtime_source: Some(openless_core::FoundryRuntimeSource::from_legacy(
                            &status.runtime_source,
                        )),
                        endpoint: status.endpoint,
                        operation: None,
                        error: status.error,
                        last_error: None,
                        last_prepare_ms: None,
                        last_transcribe_ms: None,
                        last_audio_ms: None,
                    })
                }
                openless_core::LocalAsrRuntime::SherpaOnnx => {
                    let status = sherpa.status_snapshot(&settings.active_model).await;
                    Ok(openless_core::LocalAsrRuntimeStatus {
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
                }
            }
        })
    }

    fn prepare(
        &self,
        target: openless_core::LocalAsrTarget,
        runtime_source: openless_core::FoundryRuntimeSource,
        model_dir: PathBuf,
        progress: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        self.invalidate_scheduled_release(target.runtime);
        let foundry = Arc::clone(&self.native.foundry);
        let sherpa = Arc::clone(&self.native.sherpa);
        Box::pin(async move {
            let loaded = match target.runtime {
                openless_core::LocalAsrRuntime::Foundry => {
                    let progress = Arc::clone(&progress);
                    foundry
                        .ensure_loaded_with_progress(
                            target.model_id(),
                            runtime_source.as_str(),
                            move |payload| {
                                let phase = match payload.phase {
                                    crate::asr::local::foundry::FoundryPreparePhase::Runtime => {
                                        openless_core::LocalAsrPreparePhase::Runtime
                                    }
                                    crate::asr::local::foundry::FoundryPreparePhase::Model => {
                                        openless_core::LocalAsrPreparePhase::Model
                                    }
                                    crate::asr::local::foundry::FoundryPreparePhase::Load => {
                                        openless_core::LocalAsrPreparePhase::Load
                                    }
                                    crate::asr::local::foundry::FoundryPreparePhase::Finished => {
                                        openless_core::LocalAsrPreparePhase::Finished
                                    }
                                    crate::asr::local::foundry::FoundryPreparePhase::Failed => {
                                        openless_core::LocalAsrPreparePhase::Failed
                                    }
                                };
                                progress(openless_core::LocalAsrPrepareProgress {
                                    runtime: openless_core::LocalAsrRuntimeKind::Foundry,
                                    phase,
                                    model_alias: payload.model_alias,
                                    label: payload.label,
                                    percent: payload.percent,
                                    error: payload.error,
                                });
                            },
                        )
                        .await
                        .map_err(|error| {
                            local_asr_backend_error(
                                BackendErrorCode::Platform,
                                format!("{error:#}"),
                            )
                        })
                }
                openless_core::LocalAsrRuntime::SherpaOnnx => {
                    let progress = Arc::clone(&progress);
                    sherpa
                        .ensure_loaded_with_progress(
                            target.model_id(),
                            model_dir.clone(),
                            move |payload| {
                                let phase = match payload.phase {
                                    crate::asr::local::sherpa::SherpaPreparePhase::Runtime => {
                                        openless_core::LocalAsrPreparePhase::Runtime
                                    }
                                    crate::asr::local::sherpa::SherpaPreparePhase::Model => {
                                        openless_core::LocalAsrPreparePhase::Model
                                    }
                                    crate::asr::local::sherpa::SherpaPreparePhase::Load => {
                                        openless_core::LocalAsrPreparePhase::Load
                                    }
                                    crate::asr::local::sherpa::SherpaPreparePhase::Finished => {
                                        openless_core::LocalAsrPreparePhase::Finished
                                    }
                                    crate::asr::local::sherpa::SherpaPreparePhase::Failed => {
                                        openless_core::LocalAsrPreparePhase::Failed
                                    }
                                };
                                progress(openless_core::LocalAsrPrepareProgress {
                                    runtime: openless_core::LocalAsrRuntimeKind::SherpaOnnx,
                                    phase,
                                    model_alias: payload.model_alias,
                                    label: payload.label,
                                    percent: payload.percent,
                                    error: payload.error,
                                });
                            },
                        )
                        .await
                        .map_err(|error| {
                            local_asr_backend_error(
                                BackendErrorCode::Platform,
                                format!("{error:#}"),
                            )
                        })
                }
                openless_core::LocalAsrRuntime::Generic => {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "Legacy local ASR has been retired",
                    ))
                }
            }?;
            let _ = model_dir;
            Ok(loaded)
        })
    }

    fn cancel_prepare(
        &self,
        runtime: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let result = match runtime {
            openless_core::LocalAsrRuntime::Foundry => {
                self.native.foundry.request_cancel_prepare();
                Ok(())
            }
            openless_core::LocalAsrRuntime::SherpaOnnx => {
                self.native.sherpa.request_cancel_prepare();
                openless_sherpa_engine::cancel();
                Ok(())
            }
            openless_core::LocalAsrRuntime::Generic => Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "generic local ASR preload has no separate prepare cancellation",
            )),
        };
        Box::pin(async move { result })
    }

    fn release(
        &self,
        runtime: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.invalidate_scheduled_release(runtime);
        let foundry = Arc::clone(&self.native.foundry);
        let sherpa = Arc::clone(&self.native.sherpa);
        Box::pin(async move {
            match runtime {
                openless_core::LocalAsrRuntime::Generic => Ok(()),
                openless_core::LocalAsrRuntime::Foundry => {
                    foundry.release_now().await.map_err(|error| {
                        local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
                    })
                }
                openless_core::LocalAsrRuntime::SherpaOnnx => {
                    sherpa.release_now().await.map_err(|error| {
                        local_asr_backend_error(BackendErrorCode::Platform, format!("{error:#}"))
                    })
                }
            }
        })
    }

    fn preload(
        &self,
        target: openless_core::LocalAsrTarget,
        model_dir: PathBuf,
        provider_type: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.preload_for_lease(target, model_dir, provider_type, None)
    }

    fn preload_lease(
        &self,
        lease: openless_core::LocalAsrRuntimeLease,
        model_dir: PathBuf,
        provider_type: String,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.preload_for_lease(
            lease.target,
            model_dir,
            provider_type,
            Some(lease.generation),
        )
    }

    fn test_model_for_provider(
        &self,
        target: openless_core::LocalAsrTarget,
        model_dir: PathBuf,
        provider_type: String,
    ) -> BoxFuture<'static, Result<openless_core::LocalAsrTestResult, BackendError>> {
        {
            match target.runtime {
                openless_core::LocalAsrRuntime::SherpaOnnx => {
                    let sherpa = Arc::clone(&self.native.sherpa);
                    Box::pin(test_sherpa_model(target, model_dir, provider_type, sherpa))
                }
                openless_core::LocalAsrRuntime::Foundry => {
                    let foundry = Arc::clone(&self.native.foundry);
                    Box::pin(test_foundry_model(target, provider_type, foundry))
                }
                openless_core::LocalAsrRuntime::Generic => {
                    let _ = (target, model_dir, provider_type);
                    Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Unsupported,
                            "legacy generic local ASR verification is not supported",
                        ))
                    })
                }
            }
        }
    }

    fn invalidate_route(&self, runtime: openless_core::LocalAsrRuntime) {
        if runtime == openless_core::LocalAsrRuntime::Foundry {
            self.native.foundry.invalidate_route();
        }
    }

    fn invalidate_scheduled_release(&self, runtime: openless_core::LocalAsrRuntime) {
        match runtime {
            openless_core::LocalAsrRuntime::Foundry => &self.native.foundry_generation,
            openless_core::LocalAsrRuntime::SherpaOnnx => &self.native.sherpa_generation,
            openless_core::LocalAsrRuntime::Generic => return,
        }
        .fetch_add(1, Ordering::AcqRel);
    }
}

const LOCAL_ASR_TEST_WAV: &[u8] = include_bytes!("../../../../shared/assets/local-asr-test.wav");

async fn test_foundry_model(
    target: openless_core::LocalAsrTarget,
    provider_type: String,
    foundry: Arc<crate::asr::local::FoundryLocalRuntime>,
) -> Result<openless_core::LocalAsrTestResult, BackendError> {
    if target.runtime != openless_core::LocalAsrRuntime::Foundry
        || !matches!(
            provider_type.as_str(),
            "foundry-local" | "foundry-whisper" | "foundry-local-whisper"
        )
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "native Foundry channel verification requires a Foundry provider",
        ));
    }
    let samples = crate::asr::local::test_run::decode_wav_16k_mono(LOCAL_ASR_TEST_WAV)
        .map_err(|error| local_asr_backend_error(BackendErrorCode::Platform, error))?;
    let audio_ms = samples.len() as u64 * 1_000 / 16_000;
    let pcm = samples
        .iter()
        .flat_map(|sample| ((*sample * 32_768.0).clamp(-32_768.0, 32_767.0) as i16).to_le_bytes())
        .collect::<Vec<_>>();
    let model_id = target.model_id().to_string();

    let load_started = Instant::now();
    foundry
        .ensure_loaded(&model_id, "auto")
        .await
        .map_err(map_native_asr_error)?;
    let load_ms = load_started.elapsed().as_millis() as u64;

    let provider = crate::asr::local::FoundryLocalWhisperAsr::new(
        Arc::clone(&foundry),
        model_id,
        "auto".into(),
        None,
    );
    NativeAudioConsumer::consume_pcm_chunk(&provider, &pcm);
    let transcribe_started = Instant::now();
    let result = provider
        .transcribe_with_fallback_notice(std::time::Duration::from_secs(30), Arc::new(|_| {}))
        .await
        .map_err(map_native_asr_error);
    if let Err(error) = foundry.release_now().await {
        log::warn!("[local-asr-test] failed to release Foundry model: {error:#}");
    }
    let output = result?;
    let transcribe_ms = transcribe_started.elapsed().as_millis() as u64;

    Ok(openless_core::LocalAsrTestResult {
        target,
        backend: provider_type,
        expected_text: "Hello. This is a test of the Voxtrail speech-to-text system.".into(),
        transcribed_text: output.raw.text,
        audio_ms,
        load_ms,
        transcribe_ms,
    })
}

async fn test_sherpa_model(
    target: openless_core::LocalAsrTarget,
    model_dir: PathBuf,
    provider_type: String,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
) -> Result<openless_core::LocalAsrTestResult, BackendError> {
    if target.runtime != openless_core::LocalAsrRuntime::SherpaOnnx
        || !matches!(provider_type.as_str(), "sherpa-onnx" | "sherpa-onnx-local")
    {
        return Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "native Sherpa channel verification requires a Sherpa provider",
        ));
    }
    let samples = crate::asr::local::test_run::decode_wav_16k_mono(LOCAL_ASR_TEST_WAV)
        .map_err(|error| local_asr_backend_error(BackendErrorCode::Platform, error))?;
    let audio_ms = samples.len() as u64 * 1_000 / 16_000;
    let pcm = samples
        .iter()
        .flat_map(|sample| ((*sample * 32_768.0).clamp(-32_768.0, 32_767.0) as i16).to_le_bytes())
        .collect::<Vec<_>>();
    let model_id = target.model_id().to_string();

    let load_started = Instant::now();
    if let Err(error) = sherpa.ensure_loaded(&model_id, &model_dir).await {
        if let Err(release_error) = sherpa.release_now().await {
            log::warn!("[local-asr-test] failed to release Sherpa model: {release_error:#}");
        }
        return Err(map_native_asr_error(error));
    }
    let load_ms = load_started.elapsed().as_millis() as u64;

    let transcribe_started = Instant::now();
    let result = async {
        let provider = crate::asr::local::SherpaOnnxAsr::new_for_model(
            Arc::clone(&sherpa),
            model_id,
            model_dir,
            None,
            None,
        )
        .await
        .map_err(map_native_asr_error)?;
        NativeAudioConsumer::consume_pcm_chunk(&provider, &pcm);
        provider
            .transcribe(std::time::Duration::from_secs(30))
            .await
            .map_err(map_native_asr_error)
    }
    .await;
    if let Err(error) = sherpa.release_now().await {
        log::warn!("[local-asr-test] failed to release Sherpa model: {error:#}");
    }
    let output = result?;
    let transcribe_ms = transcribe_started.elapsed().as_millis() as u64;

    Ok(openless_core::LocalAsrTestResult {
        target,
        backend: provider_type,
        expected_text: "Hello. This is a test of the Voxtrail speech-to-text system.".into(),
        transcribed_text: output.text,
        audio_ms,
        load_ms,
        transcribe_ms,
    })
}

impl NativeLocalAsrRuntimeAdapter {
    fn preload_for_lease(
        &self,
        target: openless_core::LocalAsrTarget,
        model_dir: PathBuf,
        provider_type: String,
        _activation_generation: Option<u64>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let foundry = Arc::clone(&self.native.foundry);
        let sherpa = Arc::clone(&self.native.sherpa);
        Box::pin(async move {
            if target.runtime != openless_core::LocalAsrRuntime::Generic {
                {
                    let ready = match target.runtime {
                        openless_core::LocalAsrRuntime::Foundry => {
                            foundry.is_loaded_for(target.model_id())
                        }
                        openless_core::LocalAsrRuntime::SherpaOnnx => {
                            let status = sherpa.status_snapshot(target.model_id()).await;
                            status.runtime_ready
                                && status.loaded_model_id.as_deref() == Some(target.model_id())
                        }
                        openless_core::LocalAsrRuntime::Generic => unreachable!(),
                    };
                    return ready.then_some(()).ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "prepare the selected native ASR model before preload",
                        )
                    });
                }
            }
            let _ = model_dir;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                format!("generic local ASR provider is unavailable: {provider_type}"),
            ))
        })
    }
}

const VOICE_ACTIVATION_MODEL_ALIAS: &str = "zipformer-bilingual-zh-en-streaming";

const MAX_VOICE_RECOGNIZER_CONTEXT_CHARS: usize = 256;

fn map_voice_activation_recorder_error(error: RecorderError) -> VoiceActivationError {
    match error {
        RecorderError::Cancelled => VoiceActivationError::Runtime(error.to_string()),
        RecorderError::PermissionDenied => VoiceActivationError::PermissionDenied,
        RecorderError::NoInputDevice => {
            VoiceActivationError::Runtime("no microphone input device detected".into())
        }
        RecorderError::EngineFailed(message) if message.to_ascii_lowercase().contains("busy") => {
            VoiceActivationError::MicBusy
        }
        RecorderError::EngineFailed(message) => VoiceActivationError::Runtime(message),
    }
}

struct VoiceActivationEmitter {
    backend: BackendSlot,
    sink: Arc<dyn openless_core::VoiceActivationSink>,
    generation: u64,
    command: VoiceActivationCommand,
    session_id: Arc<Mutex<Option<SessionId>>>,
    binding_gate: Mutex<()>,
    state: Mutex<VoiceActivationEmitterState>,
}

struct VoiceActivationEmitterState {
    recognizer: VoiceCommandRecognizer,
    text: String,
    segment_text: String,
    pending_finish: bool,
    pending_finish_match: bool,
}

impl VoiceActivationEmitter {
    fn new(
        backend: BackendSlot,
        sink: Arc<dyn openless_core::VoiceActivationSink>,
        generation: u64,
        command: VoiceActivationCommand,
        config: &VoiceActivationConfig,
        session_id: Arc<Mutex<Option<SessionId>>>,
    ) -> Result<Self, VoiceActivationError> {
        let recognizer = VoiceCommandRecognizer::new(config)
            .map_err(|error| VoiceActivationError::InvalidConfig(error.to_string()))?;
        Ok(Self {
            backend,
            sink,
            generation,
            command,
            session_id,
            binding_gate: Mutex::new(()),
            state: Mutex::new(VoiceActivationEmitterState {
                recognizer,
                text: String::new(),
                segment_text: String::new(),
                pending_finish: false,
                pending_finish_match: false,
            }),
        })
    }

    fn observe(&self, piece: String, is_delta: bool, is_new_segment: bool) {
        if piece.trim().is_empty() {
            return;
        }
        let _binding = self.binding_gate.lock();
        let bound_session_id = if self.command == VoiceActivationCommand::Finish {
            *self.session_id.lock()
        } else {
            None
        };
        let signal = {
            let mut state = self.state.lock();
            if is_new_segment {
                state.text.push_str(&piece);
                state.segment_text = piece;
            } else if is_delta {
                state.text.push_str(&piece);
                state.segment_text.push_str(&piece);
            } else {
                let prefix_len = state
                    .text
                    .chars()
                    .count()
                    .saturating_sub(state.segment_text.chars().count());
                state.text = state.text.chars().take(prefix_len).collect();
                state.text.push_str(&piece);
                state.segment_text = piece;
            }
            if state.text.chars().count() > MAX_VOICE_RECOGNIZER_CONTEXT_CHARS {
                state.text = state
                    .text
                    .chars()
                    .rev()
                    .take(MAX_VOICE_RECOGNIZER_CONTEXT_CHARS)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                state.segment_text = state.text.clone();
                state.recognizer.reset();
            }
            let text = state.text.clone();
            let matched = state.recognizer.observe(&text, self.command);
            if self.command == VoiceActivationCommand::Finish && bound_session_id.is_none() {
                state.pending_finish = true;
                state.pending_finish_match |= matched.is_some();
                return;
            }
            let Some(_) = matched else {
                state.pending_finish = false;
                return;
            };
            state.pending_finish = false;
            state.pending_finish_match = false;
            match self.command {
                VoiceActivationCommand::Wake => VoiceActivationSignal::WakeDetected {
                    activation_generation: self.generation,
                },
                VoiceActivationCommand::Finish => VoiceActivationSignal::FinishDetected {
                    activation_generation: self.generation,
                    session_id: bound_session_id.expect("finish session was checked above"),
                },
            }
        };
        let _ = self.sink.publish(signal.clone());
        if let Some(backend) = self
            .backend
            .lock()
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
        {
            backend.handle_voice_activation_signal(signal);
        }
    }

    fn bind_session(&self, session_id: SessionId) {
        {
            let _binding = self.binding_gate.lock();
            *self.session_id.lock() = Some(session_id);
        }
        self.retry_pending();
    }

    fn retry_pending(&self) {
        let (text, pending_match) = {
            let _binding = self.binding_gate.lock();
            let mut state = self.state.lock();
            if !state.pending_finish {
                return;
            }
            let pending_match = state.pending_finish_match;
            state.pending_finish = false;
            state.pending_finish_match = false;
            (state.text.clone(), pending_match)
        };
        if pending_match {
            let Some(session_id) = *self.session_id.lock() else {
                return;
            };
            let signal = VoiceActivationSignal::FinishDetected {
                activation_generation: self.generation,
                session_id,
            };
            let _ = self.sink.publish(signal.clone());
            if let Some(backend) = self
                .backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
            {
                backend.handle_voice_activation_signal(signal);
            }
        } else if !text.is_empty() {
            self.observe(text, false, false);
        }
    }
}

struct NativeVoiceActivationRuntime {
    app: AppHandleSlot,
    backend: BackendSlot,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    model_store: Option<Arc<openless_core::ModelStore>>,
    warm_hub: Arc<WarmCaptureHub>,
    preferences: Arc<openless_core::PreferencesStore>,
}

impl NativeVoiceActivationRuntime {
    fn new(
        app: AppHandleSlot,
        backend: BackendSlot,
        sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
        model_store: Option<Arc<openless_core::ModelStore>>,
        warm_hub: Arc<WarmCaptureHub>,
        preferences: Arc<openless_core::PreferencesStore>,
    ) -> Self {
        Self {
            app,
            backend,
            sherpa,
            model_store,
            warm_hub,
            preferences,
        }
    }
}

impl openless_core::VoiceActivationRuntime for NativeVoiceActivationRuntime {
    fn set_capture_paused(&self, revision: u64, paused: bool) {
        self.warm_hub.set_capture_paused(revision, paused);
    }

    fn configure(
        &self,
        config: VoiceActivationConfig,
        sink: Arc<dyn openless_core::VoiceActivationSink>,
    ) -> BoxFuture<
        'static,
        Result<Box<dyn openless_core::VoiceActivationHandle>, VoiceActivationError>,
    > {
        let app = Arc::clone(&self.app);
        let backend = Arc::clone(&self.backend);
        let sherpa = Arc::clone(&self.sherpa);
        let model_store = self.model_store.clone();
        let warm_hub = Arc::clone(&self.warm_hub);
        let preferences = Arc::clone(&self.preferences);
        Box::pin(async move {
            let config = config
                .normalized()
                .map_err(|error| VoiceActivationError::InvalidConfig(error.to_string()))?;
            let target = openless_core::LocalAsrTarget::parse(
                openless_core::LocalAsrRuntime::SherpaOnnx,
                VOICE_ACTIVATION_MODEL_ALIAS,
            )
            .map_err(|error| VoiceActivationError::InvalidConfig(error.to_string()))?;
            let Some(model_store) = model_store else {
                return Err(VoiceActivationError::ModelMissing);
            };
            if !model_store
                .is_installed(&target)
                .map_err(|error| VoiceActivationError::Runtime(error.to_string()))?
            {
                return Err(VoiceActivationError::ModelMissing);
            }
            let model_dir = model_store
                .runtime_model_dir(&target)
                .map_err(|error| VoiceActivationError::Runtime(error.to_string()))?;
            let session_id = Arc::new(Mutex::new(None));
            let emitter = Arc::new(VoiceActivationEmitter::new(
                Arc::clone(&backend),
                Arc::clone(&sink),
                config.activation_generation,
                VoiceActivationCommand::Wake,
                &config,
                Arc::clone(&session_id),
            )?);
            let wake_asr = if config.wake_enabled {
                let emitter_for_handler = Arc::clone(&emitter);
                let token_handler = Arc::new(
                    move |emission: crate::asr::local::sherpa_runtime::SherpaTokenEmission| {
                        emitter_for_handler.observe(
                            emission.text,
                            emission.is_delta,
                            emission.is_new_segment,
                        )
                    },
                );
                Some(Arc::new(
                    crate::asr::local::SherpaOnnxAsr::new_for_model(
                        Arc::clone(&sherpa),
                        VOICE_ACTIVATION_MODEL_ALIAS.to_string(),
                        model_dir.clone(),
                        Some("zh".into()),
                        Some(token_handler),
                    )
                    .await
                    .map_err(|error| VoiceActivationError::Runtime(error.to_string()))?,
                ))
            } else {
                None
            };
            let preferences_snapshot = preferences.get();
            let fallback_warm_capture_enabled = crate::recorder::warm_capture_enabled(
                preferences_snapshot.low_latency_dictation_enabled,
                false,
            );
            let audio_processing = openless_core::AudioProcessingConfig {
                enhancement_enabled: preferences_snapshot.audio_enhancement_enabled,
                echo_cancellation_enabled: preferences_snapshot.echo_cancellation_enabled,
                dsp: preferences_snapshot.audio_dsp,
            };
            if let Some(wake_asr) = wake_asr.as_ref() {
                warm_hub.set_activation_generation(config.activation_generation);
                if !warm_hub.set_activation_consumer_for_generation(
                    config.activation_generation,
                    Some(Arc::clone(wake_asr) as Arc<dyn NativeAudioConsumer>),
                    false,
                ) {
                    return Err(VoiceActivationError::Runtime(
                        "voice activation generation became stale".into(),
                    ));
                }
                let fault_backend = Arc::clone(&backend);
                let fault_sink = Arc::clone(&sink);
                let fault_generation = config.activation_generation;
                warm_hub.set_activation_fault_handler(
                    fault_generation,
                    Some(Arc::new(move |error| {
                        log::warn!("[voice-activation] warm microphone restart failed: {error}");
                        let signal = VoiceActivationSignal::RuntimeStateChanged {
                            activation_generation: fault_generation,
                            phase: VoiceActivationPhase::Failed,
                        };
                        let _ = fault_sink.publish(signal.clone());
                        if let Some(backend) = fault_backend
                            .lock()
                            .as_ref()
                            .and_then(std::sync::Weak::upgrade)
                        {
                            backend.handle_voice_activation_signal(signal);
                        }
                    })),
                );
            }
            warm_hub.configure(
                wake_asr.is_some() || fallback_warm_capture_enabled,
                config.microphone_device_name.clone(),
                audio_processing,
            );
            if wake_asr.is_some() && !warm_hub.is_cold_capture_active() {
                let probe = match warm_hub.arm_without_preroll(
                    config.activation_generation,
                    config.microphone_device_name.clone(),
                ) {
                    Ok(probe) => probe,
                    Err(error) => {
                        warm_hub.clear_activation_fault_handler_if(config.activation_generation);
                        warm_hub.clear_activation_generation_if(config.activation_generation);
                        warm_hub.set_activation_consumer(None);
                        warm_hub.configure(
                            fallback_warm_capture_enabled,
                            config.microphone_device_name.clone(),
                            audio_processing,
                        );
                        return Err(map_voice_activation_recorder_error(error));
                    }
                };
                drop(probe);
            }
            let handle = NativeVoiceActivationHandle {
                app,
                backend,
                sherpa,
                model_dir,
                model_alias: VOICE_ACTIVATION_MODEL_ALIAS.to_string(),
                warm_hub,
                session_id,
                sink: Arc::clone(&sink),
                preferences,
                config: config.clone(),
                wake_asr: Arc::new(Mutex::new(wake_asr)),
                finish_asr: Arc::new(Mutex::new(None)),
                finish_emitter: Arc::new(Mutex::new(None)),
            };
            let _ = sink.publish(VoiceActivationSignal::RuntimeStateChanged {
                activation_generation: config.activation_generation,
                phase: VoiceActivationPhase::ListeningForWake,
            });
            Ok(Box::new(handle) as Box<dyn openless_core::VoiceActivationHandle>)
        })
    }
}

struct NativeVoiceActivationHandle {
    app: AppHandleSlot,
    backend: BackendSlot,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    model_dir: PathBuf,
    model_alias: String,
    warm_hub: Arc<WarmCaptureHub>,
    session_id: Arc<Mutex<Option<SessionId>>>,
    sink: Arc<dyn openless_core::VoiceActivationSink>,
    preferences: Arc<openless_core::PreferencesStore>,
    config: VoiceActivationConfig,
    wake_asr: Arc<Mutex<Option<Arc<crate::asr::local::SherpaOnnxAsr>>>>,
    finish_asr: Arc<Mutex<Option<Arc<crate::asr::local::SherpaOnnxAsr>>>>,
    finish_emitter: Arc<Mutex<Option<Arc<VoiceActivationEmitter>>>>,
}

impl openless_core::VoiceActivationHandle for NativeVoiceActivationHandle {
    fn bind_dictation_session(&self, session_id: SessionId) {
        if let Some(emitter) = self.finish_emitter.lock().clone() {
            emitter.bind_session(session_id);
        } else {
            *self.session_id.lock() = Some(session_id);
        }
    }

    fn handoff_to_dictation(
        &self,
        request: VoiceDictationHandoffRequest,
    ) -> BoxFuture<'static, Result<VoiceDictationHandoff, VoiceActivationError>> {
        let app = Arc::clone(&self.app);
        let backend = Arc::clone(&self.backend);
        let backend_for_generation = Arc::clone(&backend);
        let requested_generation = request.activation_generation;
        let sherpa = Arc::clone(&self.sherpa);
        let model_dir = self.model_dir.clone();
        let model_alias = self.model_alias.clone();
        let warm_hub = Arc::clone(&self.warm_hub);
        let session_id = Arc::clone(&self.session_id);
        let sink = Arc::clone(&self.sink);
        let config = self.config.clone();
        let wake_asr = Arc::clone(&self.wake_asr);
        let finish_asr = Arc::clone(&self.finish_asr);
        let finish_emitter_slot = Arc::clone(&self.finish_emitter);
        Box::pin(async move {
            let generation_is_current = || {
                backend_for_generation
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .is_some_and(|backend| {
                        backend.voice_activation_generation_is_current(requested_generation)
                    })
            };
            if !generation_is_current() {
                return Err(VoiceActivationError::Runtime(
                    "voice activation generation is stale".into(),
                ));
            }
            let staged = warm_hub
                .arm_with_preroll(
                    config.activation_generation,
                    config.microphone_device_name.clone(),
                )
                .map_err(map_voice_activation_recorder_error)?;
            if !generation_is_current() {
                drop(staged);
                return Err(VoiceActivationError::Runtime(
                    "voice activation generation is stale".into(),
                ));
            }
            if !warm_hub.set_activation_consumer_for_generation(requested_generation, None, false) {
                drop(staged);
                return Err(VoiceActivationError::Runtime(
                    "voice activation generation is stale".into(),
                ));
            }
            if let Some(wake_asr) = wake_asr.lock().take() {
                wake_asr.cancel();
            }
            if config.finish_enabled {
                let emitter = Arc::new(VoiceActivationEmitter::new(
                    Arc::clone(&backend),
                    sink,
                    config.activation_generation,
                    VoiceActivationCommand::Finish,
                    &config,
                    Arc::clone(&session_id),
                )?);
                let emitter_for_handler = Arc::clone(&emitter);
                let token_handler = Arc::new(
                    move |emission: crate::asr::local::sherpa_runtime::SherpaTokenEmission| {
                        emitter_for_handler.observe(
                            emission.text,
                            emission.is_delta,
                            emission.is_new_segment,
                        )
                    },
                );
                let asr = Arc::new(
                    crate::asr::local::SherpaOnnxAsr::new_for_model(
                        Arc::clone(&sherpa),
                        model_alias,
                        model_dir,
                        Some("zh".into()),
                        Some(token_handler),
                    )
                    .await
                    .map_err(|error| VoiceActivationError::Runtime(error.to_string()))?,
                );
                if !generation_is_current() {
                    asr.cancel();
                    drop(staged);
                    return Err(VoiceActivationError::Runtime(
                        "voice activation generation is stale".into(),
                    ));
                }
                if !warm_hub.set_activation_consumer_for_generation(
                    requested_generation,
                    Some(Arc::clone(&asr) as Arc<dyn NativeAudioConsumer>),
                    true,
                ) {
                    asr.cancel();
                    drop(staged);
                    return Err(VoiceActivationError::Runtime(
                        "voice activation generation is stale".into(),
                    ));
                }
                *finish_asr.lock() = Some(asr);
                *finish_emitter_slot.lock() = Some(emitter);
            }
            Ok(VoiceDictationHandoff {
                capture: capture::handoff(app, backend, warm_hub, staged),
            })
        })
    }

    fn stop(
        &self,
        _reason: VoiceActivationStopReason,
    ) -> BoxFuture<'static, Result<(), VoiceActivationError>> {
        let warm_hub = Arc::clone(&self.warm_hub);
        let wake_asr = Arc::clone(&self.wake_asr);
        let finish_asr = Arc::clone(&self.finish_asr);
        let preferences = Arc::clone(&self.preferences);
        let activation_generation = self.config.activation_generation;
        Box::pin(async move {
            let owns_activation = warm_hub.clear_activation_generation_if(activation_generation);
            if owns_activation {
                warm_hub.clear_activation_fault_handler_if(activation_generation);
                warm_hub.set_activation_consumer(None);
            }
            if let Some(asr) = wake_asr.lock().take() {
                asr.cancel();
            }
            if let Some(asr) = finish_asr.lock().take() {
                asr.cancel();
            }
            if owns_activation {
                let prefs = preferences.get();
                warm_hub.configure(
                    crate::recorder::warm_capture_enabled(
                        prefs.low_latency_dictation_enabled,
                        false,
                    ),
                    (!prefs.microphone_device_name.trim().is_empty())
                        .then(|| prefs.microphone_device_name.clone()),
                    openless_core::AudioProcessingConfig {
                        enhancement_enabled: prefs.audio_enhancement_enabled,
                        echo_cancellation_enabled: prefs.echo_cancellation_enabled,
                        dsp: prefs.audio_dsp,
                    },
                );
            }
            Ok(())
        })
    }
}

struct NativeTranscriptionEngine {
    dependencies: NativeAsrDependencies,
    model_store: Option<Arc<openless_core::ModelStore>>,
    backend: BackendSlot,
}

impl NativeTranscriptionEngine {
    fn new(
        dependencies: NativeAsrDependencies,
        model_store: Option<Arc<openless_core::ModelStore>>,
        _backend: BackendSlot,
    ) -> Self {
        Self {
            dependencies,
            model_store,
            backend: _backend,
        }
    }
}

#[derive(Clone)]
enum NativeTranscriptionSessionKind {
    Foundry {
        provider: Arc<crate::asr::local::FoundryLocalWhisperAsr>,
        runtime: Arc<crate::asr::local::FoundryLocalRuntime>,
    },
    Sherpa {
        provider: Arc<crate::asr::local::SherpaOnnxAsr>,
        runtime: Arc<crate::asr::local::SherpaOnnxRuntime>,
    },
}

#[derive(Clone)]
struct NativeTranscriptionSession {
    kind: NativeTranscriptionSessionKind,
    asr_call_label: openless_core::AsrCallLabel,
    backend: BackendSlot,
    session_id: SessionId,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    keep_loaded_secs: u32,
    released: Arc<AtomicBool>,
}

enum NativeStartReleaseRuntime {
    Foundry(Arc<crate::asr::local::FoundryLocalRuntime>),
    Sherpa(Arc<crate::asr::local::SherpaOnnxRuntime>),
}

struct NativeStartReleaseGuard {
    runtime: NativeStartReleaseRuntime,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    armed: bool,
}

impl NativeStartReleaseGuard {
    fn new(
        runtime: NativeStartReleaseRuntime,
        keep_loaded_secs: u32,
        generation: u64,
        current_generation: Arc<AtomicU64>,
    ) -> Self {
        Self {
            runtime,
            keep_loaded_secs,
            generation,
            current_generation,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for NativeStartReleaseGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        match &self.runtime {
            NativeStartReleaseRuntime::Foundry(runtime) => schedule_foundry_release(
                Arc::clone(runtime),
                None,
                self.keep_loaded_secs,
                self.generation,
                Arc::clone(&self.current_generation),
            ),
            NativeStartReleaseRuntime::Sherpa(runtime) => schedule_sherpa_release(
                Arc::clone(runtime),
                self.keep_loaded_secs,
                self.generation,
                Arc::clone(&self.current_generation),
            ),
        }
    }
}

impl TranscriptionEngine for NativeTranscriptionEngine {
    fn start(
        &self,
        _session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        let current_generation = Arc::clone(
            if context.asr.provider_type == openless_core::LocalAsrRuntime::Foundry.provider_id() {
                &self.dependencies.foundry_generation
            } else {
                &self.dependencies.sherpa_generation
            },
        );
        let keep_loaded_secs = context.asr.keep_loaded_secs.unwrap_or(0);

        let foundry = Arc::clone(&self.dependencies.foundry);
        let backend = Arc::clone(&self.backend);
        let sherpa = Arc::clone(&self.dependencies.sherpa);
        let model_store = self.model_store.clone();

        Box::pin(async move {
            let provider_type = context.asr.provider_type.as_str();
            let generation = current_generation.fetch_add(1, Ordering::AcqRel) + 1;
            let release_runtime =
                if provider_type == openless_core::LocalAsrRuntime::Foundry.provider_id() {
                    NativeStartReleaseRuntime::Foundry(Arc::clone(&foundry))
                } else {
                    NativeStartReleaseRuntime::Sherpa(Arc::clone(&sherpa))
                };
            let mut start_release_guard = NativeStartReleaseGuard::new(
                release_runtime,
                keep_loaded_secs,
                generation,
                Arc::clone(&current_generation),
            );
            let (kind, label_model) =
                if provider_type == openless_core::LocalAsrRuntime::Foundry.provider_id() {
                    let model = context
                        .asr
                        .model
                        .clone()
                        .filter(|model| {
                            openless_core::LocalAsrTarget::parse(
                                openless_core::LocalAsrRuntime::Foundry,
                                model,
                            )
                            .is_ok()
                        })
                        .unwrap_or_else(|| {
                            openless_core::LocalAsrRuntime::Foundry
                                .default_model()
                                .to_string()
                        });
                    (
                        NativeTranscriptionSessionKind::Foundry {
                            provider: Arc::new(crate::asr::local::FoundryLocalWhisperAsr::new(
                                Arc::clone(&foundry),
                                model.clone(),
                                context
                                    .asr
                                    .runtime
                                    .clone()
                                    .unwrap_or_else(|| "auto".to_string()),
                                context.asr.language.clone(),
                            )),
                            runtime: foundry,
                        },
                        Some(model),
                    )
                } else if matches!(provider_type, "sherpa-onnx-local" | "sherpa-onnx") {
                    let model = context
                        .asr
                        .model
                        .clone()
                        .filter(|model| {
                            openless_core::LocalAsrTarget::parse(
                                openless_core::LocalAsrRuntime::SherpaOnnx,
                                model,
                            )
                            .is_ok()
                        })
                        .unwrap_or_else(|| {
                            openless_core::LocalAsrRuntime::SherpaOnnx
                                .default_model()
                                .to_string()
                        });
                    let token_sink = Arc::clone(&partials);
                    let token_offset = Arc::new(AtomicU64::new(0));
                    let segment_start = Arc::new(AtomicU64::new(0));
                    let handler_offset = Arc::clone(&token_offset);
                    let handler_segment_start = Arc::clone(&segment_start);
                    let token_handler = Arc::new(
                        move |emission: crate::asr::local::sherpa_runtime::SherpaTokenEmission| {
                            let text_len = emission.text.chars().count() as u64;
                            let offset = if emission.is_new_segment {
                                let offset = handler_offset.load(Ordering::Acquire);
                                handler_segment_start.store(offset, Ordering::Release);
                                handler_offset.fetch_add(text_len, Ordering::AcqRel)
                            } else if emission.is_delta {
                                handler_offset.fetch_add(text_len, Ordering::AcqRel)
                            } else {
                                let offset = handler_segment_start.load(Ordering::Acquire);
                                handler_offset.store(offset + text_len, Ordering::Release);
                                offset
                            };
                            if let Err(error) = token_sink.publish(TextStreamChunk {
                                text: emission.text,
                                offset,
                            }) {
                                log::warn!("[core-adapter] publish sherpa partial failed: {error}");
                            }
                        },
                    );
                    let target = openless_core::LocalAsrTarget::parse(
                        openless_core::LocalAsrRuntime::SherpaOnnx,
                        model.clone(),
                    )?;
                    let store = model_store.as_ref().ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Unsupported,
                            "Core model store is unavailable",
                        )
                    })?;
                    if !store.is_installed(&target)? {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "Sherpa model is not downloaded",
                        ));
                    }
                    let model_dir = store.runtime_model_dir(&target)?;
                    let provider = crate::asr::local::SherpaOnnxAsr::new_for_model(
                        Arc::clone(&sherpa),
                        model.clone(),
                        model_dir,
                        context.asr.language.clone(),
                        Some(token_handler),
                    )
                    .await
                    .map_err(map_native_asr_error)?;
                    (
                        NativeTranscriptionSessionKind::Sherpa {
                            provider: Arc::new(provider),
                            runtime: sherpa,
                        },
                        Some(model),
                    )
                } else {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        format!("native ASR provider is unavailable: {provider_type}"),
                    ));
                };

            let _ = partials;

            let asr_call_label =
                openless_core::AsrCallLabel::new(context.asr.provider_type.clone(), label_model);

            let session = Arc::new(NativeTranscriptionSession {
                kind,
                asr_call_label,
                backend,
                session_id: _session_id,
                generation,
                current_generation,
                keep_loaded_secs,
                released: Arc::new(AtomicBool::new(false)),
            });
            start_release_guard.disarm();
            Ok(session as Arc<dyn TranscriptionSession>)
        })
    }
}

impl CoreAudioConsumer for NativeTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        match &self.kind {
            NativeTranscriptionSessionKind::Foundry { provider, .. } => {
                NativeAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
            NativeTranscriptionSessionKind::Sherpa { provider, .. } => {
                NativeAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
        }
    }
}

impl TranscriptionSession for NativeTranscriptionSession {
    fn asr_call_label(&self) -> Option<openless_core::AsrCallLabel> {
        Some(self.asr_call_label.clone())
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        use crate::asr::local::foundry_runtime as foundry;

        let session = self.clone();
        let kind = self.kind.clone();
        Box::pin(async move {
            let mut recovery = None;
            let result = async {
            let output = match kind {
                NativeTranscriptionSessionKind::Foundry { provider, .. } => {
                    let timeout = openless_core::provider_rules::native_transcribe_timeout(
                        "foundry-local-whisper", provider.buffer_duration_ms());
                    let result = match provider
                        .transcribe_with_fallback_notice(
                            timeout,
                            foundry_transcription_notices(
                                Arc::clone(&session.backend),
                                session.session_id,
                                Arc::clone(&session.released),
                            ),
                        )
                        .await
                    {
                        Ok(result) => result,
                        Err(error)
                            if foundry::is_terminal_foundry_fallback_error(
                                &error,
                            ) =>
                        {
                            log::error!(
                                "[core-adapter] Foundry retranscription reached terminal fallback error: {error:#}"
                            );
                            let message = foundry::FOUNDRY_FALLBACK_TERMINAL_USER_MESSAGE;
                            let mut backend_error = BackendError::new(
                                BackendErrorCode::Provider,
                                message,
                            );
                            backend_error.details = Some(serde_json::json!({
                                "terminal": "foundry_fallback"
                            }));
                            return Err(backend_error);
                        }
                        Err(error) => return Err(map_native_asr_error(error).retryable(true)),
                    };
                    recovery = result.primary_recovery;
                    result.raw
                }
                NativeTranscriptionSessionKind::Sherpa { provider, .. } => {
                    let timeout = openless_core::provider_rules::native_transcribe_timeout(
                        "sherpa-onnx-local", provider.buffer_duration_ms());
                    let output = provider
                        .transcribe(timeout)
                        .await
                        .map_err(map_native_asr_error)?;
                    output
                }
            };
            Ok(TranscriptOutput {
                text: output.text,
                duration_ms: output.duration_ms,
            })
            }.await;
            if result.is_err() {
                session.cancel_native();
            }
            session.release_native(result.is_err(), recovery);
            result
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            session.cancel_native();
            session.release_native(true, None);
            Ok(())
        })
    }
}

fn foundry_transcription_notices(
    backend: BackendSlot,
    session_id: SessionId,
    released: Arc<AtomicBool>,
) -> crate::asr::local::foundry_runtime::FoundryFallbackNoticeCallback {
    Arc::new(move |notice| {
        if released.load(Ordering::Acquire) {
            return;
        }
        let Some(backend) = backend.lock().as_ref().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        backend.event_publisher().publish(
            Some(session_id),
            openless_core::BackendEventKind::Notification(openless_core::NotificationPayload {
                level: openless_core::NotificationLevel::Warning,
                message: notice.message().into(),
            }),
        );
    })
}

impl NativeTranscriptionSession {
    fn cancel_native(&self) {
        match &self.kind {
            NativeTranscriptionSessionKind::Foundry { provider, .. } => provider.cancel(),
            NativeTranscriptionSessionKind::Sherpa { provider, .. } => provider.cancel(),
        }
    }

    fn release_native(
        &self,
        discard: bool,
        recovery: Option<crate::asr::local::foundry_runtime::FoundryPrimaryRecoveryToken>,
    ) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        match &self.kind {
            NativeTranscriptionSessionKind::Foundry { runtime, .. } => {
                schedule_foundry_release(
                    Arc::clone(runtime),
                    recovery,
                    self.keep_loaded_secs,
                    self.generation,
                    Arc::clone(&self.current_generation),
                );
            }
            NativeTranscriptionSessionKind::Sherpa { runtime, .. } => {
                schedule_sherpa_release(
                    Arc::clone(runtime),
                    self.keep_loaded_secs,
                    self.generation,
                    Arc::clone(&self.current_generation),
                );
            }
        }
        let _ = discard;
    }
}

fn local_asr_release_delay(keep_loaded_secs: u32) -> Option<std::time::Duration> {
    (keep_loaded_secs != openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS)
        .then(|| std::time::Duration::from_secs(keep_loaded_secs as u64))
}

fn schedule_foundry_release(
    runtime: Arc<crate::asr::local::FoundryLocalRuntime>,
    recovery: Option<crate::asr::local::foundry_runtime::FoundryPrimaryRecoveryToken>,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
) {
    runtime::spawn(async move {
        if current_generation.load(Ordering::Acquire) != generation {
            return;
        }
        if let Some(recovery) = recovery.as_ref() {
            if keep_loaded_secs > 0
                && !runtime
                    .restore_primary_for_keep_alive(recovery)
                    .await
                    .unwrap_or(false)
            {
                return;
            }
        }
        let Some(delay) = local_asr_release_delay(keep_loaded_secs) else {
            return;
        };
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if current_generation.load(Ordering::Acquire) != generation {
            return;
        }
        let result = match recovery.as_ref() {
            Some(recovery) => runtime
                .release_primary_if_current(recovery)
                .await
                .map(|_| ()),
            None => runtime
                .release_if_generation(&current_generation, generation)
                .await
                .map(|_| ()),
        };
        if let Err(error) = result {
            log::warn!("[core-adapter] release Foundry runtime failed: {error:#}");
        }
    });
}

fn schedule_sherpa_release(
    runtime: Arc<crate::asr::local::SherpaOnnxRuntime>,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
) {
    let Some(delay) = local_asr_release_delay(keep_loaded_secs) else {
        return;
    };
    runtime::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if current_generation.load(Ordering::Acquire) == generation {
            if let Err(error) = runtime
                .release_if_generation(&current_generation, generation)
                .await
            {
                log::warn!("[core-adapter] release sherpa runtime failed: {error:#}");
            }
        }
    });
}

fn map_native_asr_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::Provider,
        format!("native ASR provider failed: {error}"),
    )
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenNativeInsertionParams {
    macos_newline_mode: openless_core::shared_types::MacosNewlineMode,
    windows_insertion_mode: openless_core::shared_types::WindowsInsertionMode,
    windows_sendinput_newline_mode: openless_core::shared_types::WindowsSendInputNewlineMode,
    windows_composition_input: bool,
    insert_at_current_cursor: bool,
    auto_enter_after_insert: bool,
    allow_non_tsf_fallback: bool,
    restore_clipboard_after_paste: bool,
    paste_shortcut: openless_core::shared_types::PasteShortcut,
}

impl FrozenNativeInsertionParams {
    fn from_preferences(
        preferences: &crate::types::UserPreferences,
        front_app: Option<&str>,
    ) -> Self {
        Self {
            macos_newline_mode: openless_core::streaming_insert::resolve_macos_newline_mode(
                preferences.macos_newline_mode,
                front_app,
            ),
            windows_insertion_mode: preferences.windows_insertion_mode,
            windows_sendinput_newline_mode: preferences.windows_sendinput_newline_mode,
            windows_composition_input: preferences.windows_composition_input,
            insert_at_current_cursor: preferences.insert_at_current_cursor,
            auto_enter_after_insert: preferences.auto_enter_after_insert,
            allow_non_tsf_fallback: preferences.allow_non_tsf_insertion_fallback,
            restore_clipboard_after_paste: preferences.restore_clipboard_after_paste,
            paste_shortcut: preferences.paste_shortcut,
        }
    }

    fn from_context(context: &DictationContext) -> Self {
        Self {
            macos_newline_mode: context.insertion.macos_newline_mode,
            windows_insertion_mode: context.insertion.windows_insertion_mode,
            windows_sendinput_newline_mode: context.insertion.windows_sendinput_newline_mode,
            windows_composition_input: context.insertion.composition_input,
            insert_at_current_cursor: context.insertion.insert_at_current_cursor,
            auto_enter_after_insert: context.insertion.auto_enter_after_insert,
            allow_non_tsf_fallback: context.insertion.allow_non_tsf_fallback,
            restore_clipboard_after_paste: context.insertion.restore_clipboard_after_paste,
            paste_shortcut: context.insertion.paste_shortcut,
        }
    }
}

#[derive(Clone)]
pub(crate) struct NativeTextInserter {
    references: Option<Arc<crate::dictation_references::TargetLease>>,
    app: AppHandleSlot,
    backend: BackendSlot,
    insertion_target: Option<crate::selection::SelectionInsertionTarget>,
    frozen_params: Option<FrozenNativeInsertionParams>,
    ime_target: Option<crate::insertion::windows_ime_ipc::ImeSubmitTarget>,
}

#[derive(Default)]
pub(crate) struct VocabPlacementState {
    targets: Mutex<
        crate::vocab_card_placement::TargetHandoff<
            SessionId,
            crate::selection::SelectionInsertionTarget,
        >,
    >,
    anchors: Mutex<crate::vocab_card_placement::AnchorRegistry>,
    observed_targets: Mutex<Vec<(u64, crate::selection::SelectionInsertionTarget)>>,
}

impl VocabPlacementState {
    fn remember_target(
        &self,
        session: SessionId,
        target: crate::selection::SelectionInsertionTarget,
    ) {
        self.targets.lock().remember(session, target);
    }

    fn take_target(
        &self,
        session: SessionId,
    ) -> Option<crate::selection::SelectionInsertionTarget> {
        self.targets.lock().take(session)
    }

    fn begin(&self, id: u64, target: Option<&crate::selection::SelectionInsertionTarget>) {
        let mut targets = self.observed_targets.lock();
        targets.retain(|(key, _)| *key != id);
        if let Some(target) = target {
            targets.push((id, target.clone()));
        }
        if targets.len() > 8 {
            targets.remove(0);
        }
        self.anchors.lock().begin(id);
    }

    pub(crate) fn source_is_current(&self, id: u64) -> bool {
        let target = self
            .observed_targets
            .lock()
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, target)| target.clone());
        target
            .as_ref()
            .is_some_and(crate::selection::selection_insertion_target_is_current)
    }

    pub(crate) fn snapshot(&self, id: u64) -> Option<crate::vocab_card_placement::AnchorSnapshot> {
        self.anchors.lock().get(id)
    }

    pub(crate) fn retain(&self, ids: &[u64]) {
        self.anchors.lock().retain(ids);
    }
}

struct NativeEditObservationAdapter {
    app: AppHandleSlot,
    watcher: Mutex<Option<crate::host_document::EditWatcher>>,
}

impl EditObservationAdapter for NativeEditObservationAdapter {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        let app = self.app.lock().clone();
        let state = app.as_ref().and_then(desktop_host::placement);
        let observation_id = sink.observation_id();
        let target = sink
            .session_id()
            .and_then(|session| state.as_ref()?.take_target(session));
        if let (Some(state), Some(id)) = (state.as_ref(), observation_id) {
            state.begin(id, target.as_ref());
        }
        drop(state);
        let update_app = app.clone();
        *self.watcher.lock() = crate::host_document::watch_for_edits(
            typed_text,
            sink.observation_duration(),
            target,
            move |edit, snapshot| {
                if let (Some(app), Some(id)) = (update_app.as_ref(), observation_id) {
                    if let Some(state) = desktop_host::placement(app) {
                        let mut anchors = state.anchors.lock();
                        match snapshot {
                            Some(snapshot) => {
                                anchors.update(id, snapshot);
                            }
                            None => anchors.invalidate(id),
                        }
                    }
                }
                sink.publish(edit)
            },
            move || {
                if let (Some(app), Some(id)) = (app.as_ref(), observation_id) {
                    if let Some(state) = desktop_host::placement(app) {
                        state.anchors.lock().invalidate(id);
                    }
                }
            },
        );
        Ok(())
    }

    fn disarm(&self) {
        if let Some(app) = self.app.lock().as_ref() {
            if let Some(state) = desktop_host::placement(app) {
                state.anchors.lock().stop();
            }
        }
        *self.watcher.lock() = None;
    }
}

impl NativeTextInserter {
    fn new(app: AppHandleSlot, backend: BackendSlot) -> Self {
        Self {
            app,
            backend,
            insertion_target: None,
            references: None,
            frozen_params: None,
            ime_target: None,
        }
    }

    fn native_params(&self, context: &DictationContext) -> FrozenNativeInsertionParams {
        let mut params = self
            .frozen_params
            .clone()
            .unwrap_or_else(|| FrozenNativeInsertionParams::from_context(context));
        params.auto_enter_after_insert &= context.insertion.auto_enter_after_insert;
        params
    }
}

#[cfg(test)]
mod frozen_native_insertion_tests {
    use super::*;
    use openless_core::shared_types::{
        MacosNewlineMode, PasteShortcut, WindowsInsertionMode, WindowsSendInputNewlineMode,
    };

    #[tokio::test]
    async fn a_session_without_a_live_composition_has_no_pending_native_cleanup() {
        for mode in [
            WindowsInsertionMode::Tsf,
            WindowsInsertionMode::SendInput,
            WindowsInsertionMode::Paste,
        ] {
            let mut context = DictationContext::default();
            context.insertion.windows_insertion_mode = mode;
            context.insertion.composition_input = false;
            {
                let mut inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
                inserter.insertion_target = Some(Default::default());
                let session = inserter
                    .begin(SessionId::new(), Arc::new(context))
                    .await
                    .unwrap();
                assert!(!session.retains_cleanup_on_terminal_error(), "{mode:?}");
            }
        }
    }

    #[test]
    fn session_policy_keeps_the_captured_windows_mode_after_preferences_change() {
        for mode in [
            WindowsInsertionMode::Tsf,
            WindowsInsertionMode::SendInput,
            WindowsInsertionMode::Paste,
        ] {
            for composition in [false, true] {
                let captured = crate::types::UserPreferences {
                    windows_insertion_mode: mode,
                    windows_composition_input: composition,
                    insert_at_current_cursor: false,
                    ..openless_core::UserPreferences::default_for_profile(
                        &crate::build_identity::platform_profile(),
                    )
                };
                let mut inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
                inserter.frozen_params = Some(FrozenNativeInsertionParams::from_preferences(
                    &captured, None,
                ));
                let changed = crate::types::UserPreferences {
                    windows_insertion_mode: if mode == WindowsInsertionMode::SendInput {
                        WindowsInsertionMode::Tsf
                    } else {
                        WindowsInsertionMode::SendInput
                    },
                    windows_composition_input: !composition,
                    ..captured
                };
                let policy = inserter.resolve_session_policy(&changed, Some("later focused app"));
                assert_eq!(
                    policy.allow_streaming,
                    mode == WindowsInsertionMode::SendInput,
                );
                assert_eq!(
                    policy.composition_input,
                    composition && mode == WindowsInsertionMode::Tsf,
                );
                inserter.frozen_params = None;
                let uncaptured = inserter.resolve_session_policy(&changed, None);
                assert_eq!(
                    uncaptured.allow_streaming,
                    changed.windows_insertion_mode == WindowsInsertionMode::SendInput,
                );
                assert_eq!(
                    uncaptured.composition_input,
                    changed.windows_composition_input
                        && changed.windows_insertion_mode == WindowsInsertionMode::Tsf,
                );
            }
        }
    }

    #[test]
    fn following_cursor_disables_recording_time_tsf_composition() {
        let preferences = crate::types::UserPreferences {
            windows_insertion_mode: WindowsInsertionMode::Tsf,
            windows_composition_input: true,
            insert_at_current_cursor: true,
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        let inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
        let policy = inserter.resolve_session_policy(&preferences, None);
        assert!(!policy.composition_input);
    }

    #[test]
    fn deferred_native_options_keep_the_capture_snapshot_and_original_terminal() {
        let captured = crate::types::UserPreferences {
            macos_newline_mode: MacosNewlineMode::Auto,
            windows_insertion_mode: WindowsInsertionMode::Tsf,
            windows_sendinput_newline_mode: WindowsSendInputNewlineMode::ShiftEnter,
            windows_composition_input: true,
            insert_at_current_cursor: false,
            allow_non_tsf_insertion_fallback: false,
            restore_clipboard_after_paste: false,
            paste_shortcut: PasteShortcut::ShiftInsert,
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        let frozen = FrozenNativeInsertionParams::from_preferences(
            &captured,
            Some("Terminal (com.apple.Terminal)"),
        );
        let mut inserter = NativeTextInserter::new(app_handle_slot(), backend_slot());
        inserter.frozen_params = Some(frozen.clone());
        let mut later = DictationContext::default();
        later.insertion.macos_newline_mode = MacosNewlineMode::ShiftReturn;
        later.insertion.windows_insertion_mode = WindowsInsertionMode::Paste;
        later.insertion.windows_sendinput_newline_mode = WindowsSendInputNewlineMode::CrLf;
        later.insertion.composition_input = false;
        later.insertion.insert_at_current_cursor = true;
        later.insertion.allow_non_tsf_fallback = true;
        later.insertion.restore_clipboard_after_paste = true;
        later.insertion.paste_shortcut = PasteShortcut::CtrlV;
        let deferred = inserter.native_params(&later);
        assert_eq!(deferred, frozen);
        assert_eq!(deferred.macos_newline_mode, MacosNewlineMode::LineFeed);
        inserter.frozen_params = None;
        let uncaptured = inserter.native_params(&later);
        assert_eq!(
            uncaptured,
            FrozenNativeInsertionParams::from_context(&later)
        );
        assert_ne!(uncaptured, frozen);
    }
}

impl NativeTextInserter {
    fn capture_bound_target(
        &self,
        session_id: Option<SessionId>,
        preferences: Option<&crate::types::UserPreferences>,
    ) -> Option<CapturedTextTarget> {
        let current = if preferences.is_none() {
            self.backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .map(|backend| backend.get_preferences())
        } else {
            None
        };
        let preferences = preferences.or(current.as_ref());
        let follow_cursor =
            session_id.is_some() && preferences.is_some_and(|prefs| prefs.insert_at_current_cursor);
        let context_target =
            if follow_cursor && !preferences.is_some_and(|prefs| prefs.cursor_context_enabled) {
                crate::selection::SelectionInsertionTarget::foreground_app_only()
            } else {
                crate::selection::capture_selection_insertion_target()
            };
        let insertion_target = if follow_cursor {
            context_target.for_live_delivery()
        } else {
            context_target.clone()
        };
        let front_app = crate::selection::front_app_for_target(&context_target);
        let frozen = preferences.map(|prefs| {
            FrozenNativeInsertionParams::from_preferences(prefs, front_app.as_deref())
        });
        let references = session_id
            .filter(|_| {
                follow_cursor
                    || crate::selection::selection_insertion_target_is_captured(&insertion_target)
            })
            .map(crate::dictation_references::bind_target);
        let ime_target = insertion_target.ime_submit_target();
        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target),
                references,
                frozen_params: frozen,
                ime_target,
                ..self.clone()
            }),
            host_context: Arc::new(NativeHostContextAdapter::for_target(
                context_target,
                self.backend.clone(),
            )),
        })
    }
}
impl CoreTextInserter for NativeTextInserter {
    fn resolve_session_policy(
        &self,
        preferences: &crate::types::UserPreferences,
        _front_app: Option<&str>,
    ) -> openless_core::InsertionSessionPolicy {
        {
            use openless_core::shared_types::WindowsInsertionMode;
            let mode = self
                .frozen_params
                .as_ref()
                .map_or(preferences.windows_insertion_mode, |params| {
                    params.windows_insertion_mode
                });
            let composition = self
                .frozen_params
                .as_ref()
                .map_or(preferences.windows_composition_input, |params| {
                    params.windows_composition_input
                });
            let insert_at_current_cursor = self
                .frozen_params
                .as_ref()
                .map_or(preferences.insert_at_current_cursor, |params| {
                    params.insert_at_current_cursor
                });
            openless_core::InsertionSessionPolicy {
                allow_streaming: mode == WindowsInsertionMode::SendInput,
                composition_input: composition
                    && mode == WindowsInsertionMode::Tsf
                    && !insert_at_current_cursor,
            }
        }
    }

    fn dictation_references(
        &self,
        session_id: SessionId,
    ) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
    }
    fn enrich_dictation_text(
        &self,
        session_id: SessionId,
        text: String,
        duration_ms: u64,
    ) -> String {
        crate::dictation_references::enrich(session_id, text, duration_ms)
    }
    fn defer_preparation_until_stop(&self) -> bool {
        true
    }
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        self.capture_bound_target(None, None)
    }
    fn capture_target_for_session(&self, session_id: SessionId) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), None)
    }
    fn capture_target_with_preferences(
        &self,
        session_id: SessionId,
        preferences: &crate::types::UserPreferences,
    ) -> Option<CapturedTextTarget> {
        self.capture_bound_target(Some(session_id), Some(preferences))
    }

    fn begin(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let app = Arc::clone(&self.app);
        let insertion_target = self.insertion_target.clone();
        let references = self.references.clone();
        let frozen_params = self.native_params(&context);
        let ime_target = self.ime_target;
        Box::pin(async move {
            let insertion_target = insertion_target.unwrap_or_else(|| {
                if frozen_params.insert_at_current_cursor {
                    Default::default()
                } else {
                    crate::selection::capture_selection_insertion_target()
                }
            });
            let ime_target = ime_target.or_else(|| insertion_target.ime_submit_target());
            if let Some(handle) = app.lock().as_ref() {
                if let Some(state) = desktop_host::placement(handle) {
                    state.remember_target(session_id, insertion_target.clone());
                }
            }
            let _ = app;
            let initial_position = insertion_target.dictation_position();
            let session = Arc::new(NativeTextInsertionSession {
                session_id,
                _references: references,
                context,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),
                explicitly_cancelled: Arc::new(AtomicBool::new(false)),
                whole_text_inserted_cleanly: Arc::new(AtomicBool::new(false)),
                return_sent: Arc::new(AtomicBool::new(false)),
                post_insert_input_epoch: Arc::new(Mutex::new(None)),
                post_insert_cursor_target: Arc::new(Mutex::new(None)),
                uncertain_outcome: Arc::new(Mutex::new(None)),
                streaming_state: Arc::new(Mutex::new(WindowsStreamingState::new(initial_position))),
                ime_target,
                composition: Arc::new(WindowsComposition::new()),
            });
            if session.context.insertion.composition_input
                && !session.frozen_params.insert_at_current_cursor
                && !crate::dictation_references::active(session_id)
            {
                log::info!(
                    "[core-adapter] TSF composition enabled mode={:?} target={:?} stable_transcription={}",
                    session.frozen_params.windows_insertion_mode,
                    session.ime_target,
                    session.context.recording.transcribe_after_stop,
                );
                match session.update_composition_text(String::new()).await {
                    Ok(()) => {
                        log::info!("[core-adapter] TSF composition context primed");
                    }
                    Err(error) if error.code == BackendErrorCode::OutcomeUnknown => {
                        log::warn!(
                            "[core-adapter] TSF composition prime had unknown outcome: {error}"
                        );
                        return Err(error);
                    }
                    Err(error) => {
                        log::warn!(
                            "[core-adapter] could not prime TSF composition context: {error}"
                        );
                    }
                }
            } else {
                log::info!(
                    "[core-adapter] TSF composition disabled mode={:?} stable_transcription={}",
                    session.frozen_params.windows_insertion_mode,
                    session.context.recording.transcribe_after_stop,
                );
            }
            Ok(session as Arc<dyn TextInsertionSession>)
        })
    }
}

struct WindowsStreamingState {
    bound_target: Option<crate::selection::SelectionInsertionTarget>,
    input_epoch: Option<u64>,
    tracker: openless_windows::target_position::StreamingPositionTracker,
    stopped: bool,
    preempted: bool,
}

impl WindowsStreamingState {
    fn new(initial_position: Option<(u64, u64)>) -> Self {
        Self {
            bound_target: None,
            input_epoch: None,
            tracker: openless_windows::target_position::StreamingPositionTracker::new(
                initial_position,
            ),
            stopped: false,
            preempted: false,
        }
    }
}

type ReturnTarget = (crate::selection::SelectionInsertionTarget, u64);

#[derive(Clone)]
struct NativeTextInsertionSession {
    _references: Option<Arc<crate::dictation_references::TargetLease>>,
    session_id: SessionId,
    context: Arc<DictationContext>,
    insertion_target: crate::selection::SelectionInsertionTarget,
    frozen_params: FrozenNativeInsertionParams,
    finished: Arc<AtomicBool>,
    explicitly_cancelled: Arc<AtomicBool>,
    whole_text_inserted_cleanly: Arc<AtomicBool>,
    return_sent: Arc<AtomicBool>,
    post_insert_input_epoch: Arc<Mutex<Option<u64>>>,
    post_insert_cursor_target: Arc<Mutex<Option<ReturnTarget>>>,
    uncertain_outcome: Arc<Mutex<Option<BackendError>>>,
    streaming_state: Arc<Mutex<WindowsStreamingState>>,
    ime_target: Option<crate::insertion::windows_ime_ipc::ImeSubmitTarget>,
    composition: Arc<WindowsComposition>,
}

static NEXT_COMPOSITION_OWNER: AtomicU32 = AtomicU32::new(0);

static COMPOSITION_OWNER_START: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

fn composition_process_instance_id() -> u32 {
    *COMPOSITION_OWNER_START.get_or_init(|| (uuid::Uuid::new_v4().as_u128() as u32).max(1))
}

fn next_composition_owner() -> u32 {
    let start = composition_process_instance_id();
    let sequence = NEXT_COMPOSITION_OWNER.fetch_add(1, Ordering::Relaxed);
    start.wrapping_add(sequence).max(1)
}

#[derive(Default)]
struct WindowsComposition {
    owner: u32,
    attempted: AtomicBool,
    succeeded: AtomicBool,
    broken: AtomicBool,
    conflicted: AtomicBool,
    cleanup_required: AtomicBool,
}

impl WindowsComposition {
    fn new() -> Self {
        Self {
            owner: next_composition_owner(),
            ..Self::default()
        }
    }
}

fn composition_dispatch_allowed(
    op: openless_windows::ime_protocol::ImeSubmitOp,
    active: bool,
    cleanup_pending: bool,
    session_ready: impl Fn() -> bool,
    verify_target: impl FnOnce(bool) -> bool,
) -> bool {
    use openless_windows::ime_protocol::ImeSubmitOp;

    // Owner-scoped cleanup must still reach the original IME after cancellation
    // or focus loss. IPC checks the recipient process and thread on every try.
    if op == ImeSubmitOp::Cancel {
        return cleanup_pending;
    }
    session_ready() && verify_target(!active) && session_ready()
}

enum WindowsCompositionSubmitResult {
    Status(crate::types::InsertStatus),
    NotDispatched,
    DefiniteFailure(BackendError),
    CompositionConflict(BackendError),
    CompositionRecoveryRequired(BackendError),
}

impl NativeTextInsertionSession {
    fn is_cancelled(&self) -> bool {
        self.explicitly_cancelled.load(Ordering::Acquire)
            || crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target)
    }

    fn uncertain_outcome(&self) -> Option<BackendError> {
        self.uncertain_outcome.lock().clone()
    }

    fn record_uncertain_outcome(&self, error: BackendError) -> BackendError {
        let mut slot = self.uncertain_outcome.lock();
        if let Some(existing) = slot.as_ref() {
            return existing.clone();
        }
        *slot = Some(error.clone());
        error
    }

    fn cancelled_error(message: &'static str) -> BackendError {
        BackendError::new(BackendErrorCode::Cancelled, message)
    }

    fn target_check_error(
        check: openless_windows::target_position::DictationTargetCheck,
    ) -> BackendError {
        use openless_windows::target_position::DictationTargetCheck;

        match check {
            DictationTargetCheck::Cancelled => {
                Self::cancelled_error("dictation was cancelled before text insertion")
            }
            DictationTargetCheck::PositionChanged => BackendError::new(
                BackendErrorCode::Platform,
                "original text insertion cursor or selection changed",
            )
            .target_unavailable(),
            DictationTargetCheck::Unwritable => BackendError::new(
                BackendErrorCode::Platform,
                "focused text target is read-only or a password field",
            )
            .target_unavailable(),
            DictationTargetCheck::TargetChanged
            | DictationTargetCheck::Unavailable
            | DictationTargetCheck::Valid => BackendError::new(
                BackendErrorCode::Platform,
                "original text insertion target is unavailable",
            )
            .target_unavailable(),
        }
    }

    fn composition_in_use(&self) -> bool {
        self.composition.attempted.load(Ordering::Acquire)
    }

    fn composition_conflicted(&self) -> bool {
        self.composition.conflicted.load(Ordering::Acquire)
    }

    fn composition_cleanup_required(&self) -> bool {
        self.composition.cleanup_required.load(Ordering::Acquire)
    }

    fn composition_conflict_error() -> BackendError {
        BackendError::new(
            BackendErrorCode::Platform,
            "another dictation owns a live TSF composition",
        )
    }

    async fn resolve_delivery_target(
        &self,
    ) -> Result<
        crate::selection::SelectionInsertionTarget,
        openless_windows::target_position::DictationTargetCheck,
    > {
        use openless_windows::target_position::DictationTargetCheck;

        if self.is_cancelled() {
            return Err(DictationTargetCheck::Cancelled);
        }
        let target = self.insertion_target.clone();
        let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
        let explicitly_cancelled = Arc::clone(&self.explicitly_cancelled);
        runtime::spawn_blocking(move || {
            resolve_delivery_target_blocking(
                insert_at_current_cursor,
                &target,
                &explicitly_cancelled,
            )
        })
        .await
        .unwrap_or(Err(DictationTargetCheck::Unavailable))
    }

    async fn verify_composition_target(
        &self,
        require_initial_position: bool,
    ) -> Result<(), BackendError> {
        use openless_windows::target_position::DictationTargetCheck;

        if self.is_cancelled() {
            return Err(Self::cancelled_error(
                "dictation was cancelled before TSF composition",
            ));
        }
        let target = self.insertion_target.clone();
        let explicitly_cancelled = Arc::clone(&self.explicitly_cancelled);
        let check = runtime::spawn_blocking(move || {
            let cancelled = explicitly_cancelled.load(Ordering::Acquire);
            if require_initial_position {
                crate::selection::verify_dictation_target(&target, cancelled)
            } else {
                crate::selection::verify_dictation_target_ignoring_position(&target, cancelled)
            }
        })
        .await
        .unwrap_or(DictationTargetCheck::Unavailable);
        if check.is_valid() {
            Ok(())
        } else {
            Err(Self::target_check_error(check))
        }
    }

    async fn handle_target_rejection(
        &self,
        check: openless_windows::target_position::DictationTargetCheck,
        tsf_strict_no_fallback: bool,
        text: String,
    ) -> Result<InsertOutcome, BackendError> {
        use openless_windows::target_position::{target_rejection_disposition, FallbackDisposition};

        let prior_output_or_unknown = self.uncertain_outcome().is_some()
            || self.streaming_state.lock().tracker.has_dispatched();
        match target_rejection_disposition(
            check,
            tsf_strict_no_fallback
                || self.frozen_params.restore_clipboard_after_paste
                || check == openless_windows::target_position::DictationTargetCheck::Unwritable,
            prior_output_or_unknown,
        ) {
            FallbackDisposition::ReturnOutcomeUnknown => {
                Err(self.uncertain_outcome().unwrap_or_else(|| {
                    self.record_uncertain_outcome(BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        "partial text may already have been written; refusing duplicate fallback",
                    ))
                }))
            }
            FallbackDisposition::ReturnCancelled => Err(Self::cancelled_error(
                "dictation was cancelled before text insertion",
            )),
            FallbackDisposition::ReturnTargetUnavailable => Err(Self::target_check_error(check)),
            FallbackDisposition::CopyTranscriptOnly => {
                if self.is_cancelled() {
                    return Err(Self::cancelled_error(
                        "dictation was cancelled before clipboard fallback",
                    ));
                }
                self.copy_fallback(text).await
            }
        }
    }

    async fn submit_composition_outcome_for_target(
        &self,
        op: openless_windows::ime_protocol::ImeSubmitOp,
        text: String,
        target: Option<crate::insertion::windows_ime_ipc::ImeSubmitTarget>,
        allow_same_process_fallback: bool,
    ) -> Result<WindowsCompositionSubmitResult, BackendError> {
        let request = crate::insertion::windows_ime_ipc::ImeSubmitRequest {
            session_id: self.session_id.to_string(),
            text,
            target,
            op,
            composition_owner: self.composition.owner,
            composition_process_id: composition_process_instance_id(),
            allow_same_process_fallback,
        };
        use openless_windows::ime_protocol::ImeSubmitOp;
        use openless_windows::target_position::{input_epoch_matches, DictationTargetCheck};

        let epoch = openless_core::dictation_references::observed_input_epoch();
        let session = self.clone();
        let active = self.composition.succeeded.load(Ordering::Acquire);
        let result = crate::insertion::windows_ime_session::submit_guarded(request, move || {
            composition_dispatch_allowed(
                op,
                active,
                session.composition.owner != 0
                    && !session.composition_conflicted()
                    && (session.composition_in_use() || session.composition_cleanup_required()),
                || {
                    !session.is_cancelled()
                        && (op != ImeSubmitOp::Update || !session.finished.load(Ordering::Acquire))
                        && !session.composition_conflicted()
                        && session.uncertain_outcome().is_none()
                        && session.composition.succeeded.load(Ordering::Acquire) == active
                        && input_epoch_matches(
                            epoch,
                            openless_core::dictation_references::observed_input_epoch(),
                        )
                },
                |initial| {
                    let target = &session.insertion_target;
                    if initial {
                        crate::selection::verify_dictation_target(target, false).is_valid()
                    } else {
                        crate::selection::verify_dictation_target_ignoring_position(target, false)
                            .is_valid()
                    }
                },
            )
        })
        .await;
        match result {
            Err(crate::insertion::windows_ime_session::WindowsImeSessionError::TargetChanged) => {
                let error = Self::target_check_error(if self.is_cancelled() {
                    DictationTargetCheck::Cancelled
                } else {
                    DictationTargetCheck::TargetChanged
                });
                if op == ImeSubmitOp::Update {
                    Ok(WindowsCompositionSubmitResult::DefiniteFailure(error))
                } else {
                    Err(error)
                }
            }
            Ok(status) => Ok(WindowsCompositionSubmitResult::Status(status)),
            Err(error) if error.is_busy() => {
                Err(BackendError::new(BackendErrorCode::Busy, error.to_string()))
            }
            Err(error) if error.is_outcome_unknown() => Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                error.to_string(),
            )),
            Err(error) if error.is_not_dispatched() => {
                Ok(WindowsCompositionSubmitResult::NotDispatched)
            }
            Err(error) if error.is_composition_conflict() => {
                Ok(WindowsCompositionSubmitResult::CompositionConflict(
                    BackendError::new(BackendErrorCode::Platform, error.to_string()),
                ))
            }
            Err(error) if error.is_composition_recovery_required() => {
                Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(
                    BackendError::new(BackendErrorCode::Platform, error.to_string()),
                ))
            }
            Err(error) if error.is_target_unavailable() => {
                Ok(WindowsCompositionSubmitResult::DefiniteFailure(
                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                        .target_unavailable(),
                ))
            }
            Err(error) => Ok(WindowsCompositionSubmitResult::DefiniteFailure(
                BackendError::new(BackendErrorCode::Platform, error.to_string()),
            )),
        }
    }

    async fn submit_composition_outcome(
        &self,
        op: openless_windows::ime_protocol::ImeSubmitOp,
        text: String,
        allow_same_process_fallback: bool,
    ) -> Result<WindowsCompositionSubmitResult, BackendError> {
        self.submit_composition_outcome_for_target(
            op,
            text,
            self.ime_target,
            allow_same_process_fallback,
        )
        .await
    }

    async fn submit_composition(
        &self,
        op: openless_windows::ime_protocol::ImeSubmitOp,
        text: String,
    ) -> Result<crate::types::InsertStatus, BackendError> {
        match self.submit_composition_outcome(op, text, false).await {
            Ok(WindowsCompositionSubmitResult::Status(status)) => Ok(status),
            Ok(WindowsCompositionSubmitResult::NotDispatched) => {
                Ok(crate::types::InsertStatus::Failed)
            }
            Ok(WindowsCompositionSubmitResult::CompositionConflict(error)) => {
                self.composition.conflicted.store(true, Ordering::Release);
                Err(error)
            }
            Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(error)) => {
                self.composition
                    .cleanup_required
                    .store(true, Ordering::Release);
                Err(error)
            }
            Ok(WindowsCompositionSubmitResult::DefiniteFailure(_)) => {
                Ok(crate::types::InsertStatus::Failed)
            }
            Err(error) => {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    return Err(self.record_uncertain_outcome(error));
                }
                if matches!(
                    error.code,
                    BackendErrorCode::Cancelled | BackendErrorCode::Platform
                ) {
                    self.clear_composition(false).await?;
                }
                Err(error)
            }
        }
    }

    async fn clear_composition(
        &self,
        allow_same_process_fallback: bool,
    ) -> Result<(), BackendError> {
        self.clear_composition_for_target(self.ime_target, allow_same_process_fallback)
            .await
    }

    async fn clear_composition_for_target(
        &self,
        target: Option<crate::insertion::windows_ime_ipc::ImeSubmitTarget>,
        allow_same_process_fallback: bool,
    ) -> Result<(), BackendError> {
        let outcome = match self
            .submit_composition_outcome_for_target(
                openless_windows::ime_protocol::ImeSubmitOp::Cancel,
                String::new(),
                target,
                allow_same_process_fallback,
            )
            .await
        {
            Ok(outcome) => outcome,
            Err(error) => {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    return Err(self.record_uncertain_outcome(error));
                }
                return Err(error);
            }
        };
        match outcome {
            WindowsCompositionSubmitResult::Status(crate::types::InsertStatus::Inserted) => {
                self.composition.attempted.store(false, Ordering::Release);
                self.composition.succeeded.store(false, Ordering::Release);
                self.composition.broken.store(false, Ordering::Release);
                self.composition.conflicted.store(false, Ordering::Release);
                self.composition
                    .cleanup_required
                    .store(false, Ordering::Release);
                Ok(())
            }
            WindowsCompositionSubmitResult::NotDispatched
            | WindowsCompositionSubmitResult::Status(_) => Err(BackendError::new(
                BackendErrorCode::Platform,
                "the host refused to clear the live composition",
            )),
            WindowsCompositionSubmitResult::CompositionConflict(error) => {
                self.composition.conflicted.store(true, Ordering::Release);
                Err(error)
            }
            WindowsCompositionSubmitResult::CompositionRecoveryRequired(error)
            | WindowsCompositionSubmitResult::DefiniteFailure(error) => Err(error),
        }
    }

    async fn update_composition_text(&self, text: String) -> Result<(), BackendError> {
        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }
        if let Some(error) = self.uncertain_outcome() {
            return Err(error);
        }
        if self.finished.load(Ordering::Acquire) || self.is_cancelled() {
            return Err(Self::cancelled_error("text insertion session is closed"));
        }
        if self.composition.broken.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "the previous TSF composition submit failed",
            ));
        }
        if self.composition_conflicted() {
            return Err(Self::composition_conflict_error());
        }
        if self.frozen_params.windows_insertion_mode
            != openless_core::shared_types::WindowsInsertionMode::Tsf
            || self.frozen_params.insert_at_current_cursor
        {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "composition display requires target-bound TSF insertion",
            ));
        }

        let mut recovered = false;
        loop {
            if self.finished.load(Ordering::Acquire) || self.is_cancelled() {
                return Err(Self::cancelled_error("text insertion session is closed"));
            }
            let had_succeeded = self.composition.succeeded.load(Ordering::Acquire);
            // Never activate or restore the original window. Before starting a
            // composition (prime or first update), require exact initial caret
            // and selection; once live, verify focus/control/editability without
            // comparing against the pre-composition caret offset.
            self.verify_composition_target(!had_succeeded).await?;

            self.composition.attempted.store(true, Ordering::Release);
            match self
                .submit_composition_outcome(
                    openless_windows::ime_protocol::ImeSubmitOp::Update,
                    text.clone(),
                    false,
                )
                .await
            {
                Ok(WindowsCompositionSubmitResult::Status(
                    crate::types::InsertStatus::Inserted,
                )) => {
                    self.composition.succeeded.store(true, Ordering::Release);
                    return Ok(());
                }
                Ok(WindowsCompositionSubmitResult::Status(_)) => {
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "the host refused the composition update",
                    ));
                }
                Ok(WindowsCompositionSubmitResult::CompositionRecoveryRequired(_)) => {
                    self.composition
                        .cleanup_required
                        .store(true, Ordering::Release);
                    if recovered {
                        self.composition.broken.store(true, Ordering::Release);
                        return Err(BackendError::new(
                            BackendErrorCode::Platform,
                            "the host still owns an abandoned TSF composition after recovery",
                        ));
                    }
                    self.clear_composition(true).await?;
                    recovered = true;
                }
                Ok(WindowsCompositionSubmitResult::NotDispatched) => {
                    self.composition
                        .attempted
                        .store(had_succeeded, Ordering::Release);
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "the host rejected the composition before dispatch",
                    ));
                }
                Ok(WindowsCompositionSubmitResult::DefiniteFailure(error)) => {
                    if !had_succeeded {
                        self.composition.attempted.store(false, Ordering::Release);
                    }
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(error);
                }
                Ok(WindowsCompositionSubmitResult::CompositionConflict(error)) => {
                    self.composition.attempted.store(false, Ordering::Release);
                    self.composition.succeeded.store(false, Ordering::Release);
                    self.composition.conflicted.store(true, Ordering::Release);
                    self.composition.broken.store(true, Ordering::Release);
                    return Err(error);
                }
                Err(error) if error.code == BackendErrorCode::Busy => {
                    // Preflight never created a composition. A warm-up that
                    // met a busy client must still allow a plain final commit.
                    self.composition
                        .attempted
                        .store(had_succeeded, Ordering::Release);
                    return Err(error);
                }
                Err(error) => {
                    self.composition.broken.store(true, Ordering::Release);
                    if error.code == BackendErrorCode::OutcomeUnknown {
                        return Err(self.record_uncertain_outcome(error));
                    }
                    return Err(error);
                }
            }
        }
    }

    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        use openless_windows::text_input::{GuardedSendInputResult, GuardedSendInputStopReason};
        use openless_windows::target_position::{
            input_epoch_matches, DictationTargetCheck, StreamingNewlineAdvance,
        };

        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }
        if let Some(error) = self.uncertain_outcome() {
            return Err(error);
        }
        if self.finished.load(Ordering::Acquire) || self.is_cancelled() {
            return Err(Self::cancelled_error("text insertion session is closed"));
        }
        if self.composition_in_use() {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "streaming insertion is disabled while a composition is open",
            ));
        }
        if text.is_empty() {
            return Ok(InsertWriteResult { written_chars: 0 });
        }

        let newline_mode = self.frozen_params.windows_sendinput_newline_mode;
        let insert_at_current_cursor = self.frozen_params.insert_at_current_cursor;
        let captured_target = self.insertion_target.clone();
        let finished = Arc::clone(&self.finished);
        let explicitly_cancelled = Arc::clone(&self.explicitly_cancelled);
        let streaming_state = Arc::clone(&self.streaming_state);
        let uncertain_outcome = Arc::clone(&self.uncertain_outcome);

        runtime::spawn_blocking(move || {
            let mut stream = streaming_state.lock();
            let record_unknown = |message: &str| {
                let error = BackendError::new(BackendErrorCode::OutcomeUnknown, message);
                let mut slot = uncertain_outcome.lock();
                if let Some(existing) = slot.as_ref() {
                    existing.clone()
                } else {
                    *slot = Some(error.clone());
                    error
                }
            };
            let is_cancelled = || {
                finished.load(Ordering::Acquire)
                    || explicitly_cancelled.load(Ordering::Acquire)
                    || crate::selection::selection_insertion_target_is_cancelled(&captured_target)
            };

            if let Some(existing) = uncertain_outcome.lock().clone() {
                stream.stopped = true;
                return Err(existing);
            }
            if is_cancelled() {
                stream.stopped = true;
                return Err(Self::cancelled_error("text insertion session is closed"));
            }
            if stream.stopped {
                return if stream.tracker.has_dispatched() {
                    Err(record_unknown(
                        "streaming text insertion stopped after a partial write; check the target field before retrying",
                    ))
                } else {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "streaming text insertion already stopped",
                    )
                    .target_unavailable())
                };
            }

            if stream.bound_target.is_none() {
                let bound = match resolve_delivery_target_blocking(
                    insert_at_current_cursor,
                    &captured_target,
                    &explicitly_cancelled,
                ) {
                    Ok(target) => target,
                    Err(check) => {
                        stream.stopped = true;
                        return Err(Self::target_check_error(check));
                    }
                };
                stream.tracker = openless_windows::target_position::StreamingPositionTracker::new(
                    bound.dictation_position(),
                );
                stream.input_epoch =
                    openless_core::dictation_references::observed_input_epoch();
                stream.bound_target = Some(bound);
            } else {
                let expected_epoch = stream.input_epoch;
                let current_epoch = openless_core::dictation_references::observed_input_epoch();
                if !input_epoch_matches(expected_epoch, current_epoch) {
                    stream.stopped = true;
                    stream.preempted = true;
                    return if stream.tracker.has_dispatched() {
                        Err(record_unknown(
                            "user input occurred during streaming insertion; stopped to avoid corrupting the field",
                        ))
                    } else {
                        Err(BackendError::new(
                            BackendErrorCode::Platform,
                            "user input preempted streaming insertion",
                        )
                        .target_unavailable())
                    };
                }
                let bound = stream
                    .bound_target
                    .clone()
                    .expect("checked stream.bound_target.is_some()");
                let check = crate::selection::verify_dictation_target_with_position(
                    &bound,
                    is_cancelled(),
                    &mut stream.tracker,
                );
                if !check.is_valid() {
                    stream.stopped = true;
                    return if check == DictationTargetCheck::Cancelled {
                        Err(Self::cancelled_error("text insertion session was cancelled"))
                    } else if stream.tracker.has_dispatched() {
                        Err(record_unknown(
                            "target focus or caret changed during streaming insertion; stopped without repeating",
                        ))
                    } else {
                        Err(Self::target_check_error(check))
                    };
                }
            }

            let active_target = stream
                .bound_target
                .clone()
                .expect("stream target must be bound before typing");
            let expected_epoch = stream.input_epoch;
            let had_dispatched_before = stream.tracker.has_dispatched();
            let newline_advance = match newline_mode {
                openless_core::shared_types::WindowsSendInputNewlineMode::CrLf => {
                    StreamingNewlineAdvance::CrLf
                }
                openless_core::shared_types::WindowsSendInputNewlineMode::Enter
                | openless_core::shared_types::WindowsSendInputNewlineMode::ShiftEnter => {
                    StreamingNewlineAdvance::EditorEnter
                }
            };

            let send_result = openless_windows::text_input::type_unicode_chunk_guarded(
                &text,
                newline_mode,
                || {
                    if is_cancelled() {
                        return Err(GuardedSendInputStopReason::Cancelled);
                    }
                    if !input_epoch_matches(
                        expected_epoch,
                        openless_core::dictation_references::observed_input_epoch(),
                    ) {
                        return Err(GuardedSendInputStopReason::InputPreempted);
                    }
                    if !crate::selection::dictation_window_focus_is_current(&active_target, false) {
                        return Err(GuardedSendInputStopReason::TargetChanged);
                    }
                    Ok(())
                },
                || {
                    if is_cancelled() {
                        return Err(GuardedSendInputStopReason::Cancelled);
                    }
                    if !input_epoch_matches(
                        expected_epoch,
                        openless_core::dictation_references::observed_input_epoch(),
                    ) {
                        return Err(GuardedSendInputStopReason::InputPreempted);
                    }
                    match crate::selection::verify_dictation_target_ignoring_position(
                        &active_target,
                        false,
                    ) {
                        DictationTargetCheck::Valid => Ok(()),
                        DictationTargetCheck::Cancelled => {
                            Err(GuardedSendInputStopReason::Cancelled)
                        }
                        _ => Err(GuardedSendInputStopReason::TargetChanged),
                    }
                },
            );

            match send_result {
                GuardedSendInputResult::Completed { typed_chars } => {
                    stream.tracker.record_sent(&text, newline_advance);
                    Ok(InsertWriteResult {
                        written_chars: typed_chars,
                    })
                }
                GuardedSendInputResult::StoppedBeforeAnyInput(reason) => {
                    stream.stopped = true;
                    if reason == GuardedSendInputStopReason::InputPreempted {
                        stream.preempted = true;
                    }
                    if reason == GuardedSendInputStopReason::Cancelled {
                        return Err(Self::cancelled_error("text insertion session was cancelled"));
                    }
                    if had_dispatched_before {
                        return Err(record_unknown(
                            "streaming insertion stopped after earlier text was already written; check the target field before retrying",
                        ));
                    }
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        match reason {
                            GuardedSendInputStopReason::InputPreempted => {
                                "user input preempted streaming insertion"
                            }
                            GuardedSendInputStopReason::TargetChanged => {
                                "original text insertion target changed"
                            }
                            GuardedSendInputStopReason::SendFailed => {
                                "Windows SendInput failed before typing any characters"
                            }
                            GuardedSendInputStopReason::Cancelled => unreachable!(),
                        },
                    )
                    .target_unavailable())
                }
                GuardedSendInputResult::InterruptedAfterPartial {
                    typed_chars,
                    reason,
                } => {
                    stream.stopped = true;
                    if reason == GuardedSendInputStopReason::InputPreempted {
                        stream.preempted = true;
                    }
                    let sent_prefix: String = text.chars().take(typed_chars).collect();
                    stream.tracker.record_sent(&sent_prefix, newline_advance);
                    Err(record_unknown(
                        "streaming insertion stopped after writing a partial prefix; check the target field before retrying",
                    ))
                }
            }
        })
        .await
        .map_err(|error| {
            self.record_uncertain_outcome(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                format!("desktop streaming insertion task stopped with unknown outcome: {error}"),
            ))
        })?
    }

    async fn insert_final(&self, text: String) -> Result<InsertOutcome, BackendError> {
        use openless_windows::target_position::{input_epoch_matches, DictationTargetCheck};

        if let Some(error) = self.uncertain_outcome() {
            return Err(error);
        }
        if self.streaming_state.lock().tracker.has_dispatched() {
            return Err(self.record_uncertain_outcome(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "partial streaming text was already written; refusing duplicate final delivery",
            )));
        }
        if self.is_cancelled() {
            if self.composition_in_use() || self.composition_cleanup_required() {
                let allow_same_process_fallback = self.composition_cleanup_required();
                self.clear_composition(allow_same_process_fallback).await?;
            }
            return Err(Self::cancelled_error(
                "dictation was cancelled before text insertion",
            ));
        }

        let tsf_strict_no_fallback = self.frozen_params.windows_insertion_mode
            == openless_core::shared_types::WindowsInsertionMode::Tsf
            && !self.frozen_params.allow_non_tsf_fallback;

        if self.streaming_state.lock().preempted {
            return self
                .handle_target_rejection(
                    DictationTargetCheck::TargetChanged,
                    tsf_strict_no_fallback,
                    text,
                )
                .await;
        }

        {
            let parts = crate::dictation_references::delivery_plan(self.session_id, &text);
            if parts.iter().any(|part| {
                matches!(
                    part,
                    openless_core::dictation_references::DeliveryPart::Image { .. }
                )
            }) {
                let active_target = match self.resolve_delivery_target().await {
                    Ok(target) => target,
                    Err(check) => return Err(Self::target_check_error(check)),
                };
                let parts = crate::insertion::material_delivery::prepare(parts, || Ok(()))?
                    .expect("image delivery plan checked above");
                let restore = self.frozen_params.restore_clipboard_after_paste;
                let shortcut = self.frozen_params.paste_shortcut;
                let explicitly_cancelled = Arc::clone(&self.explicitly_cancelled);
                return runtime::spawn_blocking(move || {
                    if explicitly_cancelled.load(Ordering::Acquire)
                        || crate::selection::selection_insertion_target_is_cancelled(&active_target)
                    {
                        return Err(Self::cancelled_error(
                            "dictation was cancelled before material delivery",
                        ));
                    }
                    let initial_check = crate::selection::verify_dictation_target(
                        &active_target,
                        explicitly_cancelled.load(Ordering::Acquire),
                    );
                    if !initial_check.is_valid() {
                        return Err(Self::target_check_error(initial_check));
                    }
                    // Initial non-empty selection is verified above; TargetContinuity
                    // requires a collapsed caret when tracking expected offsets.
                    let expected_position = active_target
                        .dictation_position()
                        .filter(|&(_, len)| len == 0);
                    let continuity = crate::insertion::material_delivery::TargetContinuity::new(
                        expected_position,
                        || {
                            !explicitly_cancelled.load(Ordering::Acquire)
                                && crate::selection::material_insertion_target_is_current(
                                    &active_target,
                                )
                        },
                        crate::host_document::focused_input_position,
                        openless_core::dictation_references::observed_input_epoch,
                    );
                    map_insert_status(
                        crate::insertion::TextInserter::new()
                            .insert_materials(&parts, restore, shortcut, continuity),
                    )
                })
                .await
                .map_err(|error| {
                    self.record_uncertain_outcome(BackendError::new(
                        BackendErrorCode::OutcomeUnknown,
                        error.to_string(),
                    ))
                })?;
            }
        }
        let mut delivery_params = self.frozen_params.clone();
        let mut skip_tsf = false;
        {
            if self.composition_conflicted() {
                return Err(Self::composition_conflict_error());
            }
            if self.composition_in_use() {
                if text.is_empty() {
                    self.clear_composition(false).await?;
                    return Ok(InsertOutcome::Inserted);
                }
                let initial = !self.composition.succeeded.load(Ordering::Acquire);
                if let Err(error) = self.verify_composition_target(initial).await {
                    self.clear_composition(false).await?;
                    if error.code == BackendErrorCode::Cancelled {
                        return Err(error);
                    }
                    if self.frozen_params.allow_non_tsf_fallback
                        && !self.frozen_params.restore_clipboard_after_paste
                    {
                        return self.copy_fallback(text).await;
                    }
                    return Err(error);
                }
                let status = self
                    .submit_composition(
                        openless_windows::ime_protocol::ImeSubmitOp::Finish,
                        text.clone(),
                    )
                    .await?;
                if status == crate::types::InsertStatus::Inserted {
                    self.composition.attempted.store(false, Ordering::Release);
                    self.composition.succeeded.store(false, Ordering::Release);
                    return map_insert_status(status);
                }
                self.clear_composition(false).await?;
                if !self.frozen_params.allow_non_tsf_fallback {
                    return map_insert_status(status);
                }
                delivery_params.windows_insertion_mode =
                    openless_core::shared_types::WindowsInsertionMode::Paste;
            } else if self.composition.broken.load(Ordering::Acquire) {
                if !self.frozen_params.allow_non_tsf_fallback {
                    return Err(BackendError::new(
                        BackendErrorCode::Platform,
                        "TSF composition could not be established on the captured target thread",
                    ));
                }
                // Preserve TSF's long/multiline paste policy without another TSF attempt.
                skip_tsf = true;
            }
        }

        let active_target = match self.resolve_delivery_target().await {
            Ok(target) => target,
            Err(check) => {
                return self
                    .handle_target_rejection(check, tsf_strict_no_fallback, text)
                    .await;
            }
        };
        let write_epoch = openless_core::dictation_references::observed_input_epoch();

        let tsf_receipt = if !skip_tsf
            && delivery_params.windows_insertion_mode
                == openless_core::shared_types::WindowsInsertionMode::Tsf
        {
            // A TSF receipt confirms delivery. Only EM_GETSEL has known UTF-16 units.
            let tsf_position = active_target
                .dictation_position()
                .and_then(|(start, _)| start.checked_add(text.encode_utf16().count() as u64));
            let active_ime_target = if self.frozen_params.insert_at_current_cursor {
                active_target.ime_submit_target()
            } else {
                self.ime_target
                    .or_else(|| active_target.ime_submit_target())
            };
            let request = crate::insertion::windows_ime_ipc::ImeSubmitRequest::plain_commit(
                self.session_id.to_string(),
                text.clone(),
                active_ime_target,
                composition_process_instance_id(),
            );
            use crate::insertion::windows_ime_session::WindowsImeSessionError;
            let mut recovered = false;
            let status = loop {
                let target = active_target.clone();
                let cancelled = Arc::clone(&self.explicitly_cancelled);
                let result = crate::insertion::windows_ime_session::submit_guarded(
                    request.clone(),
                    move || {
                        crate::selection::dictation_destination_is_current(&target)
                            && !cancelled.load(Ordering::Acquire)
                            && input_epoch_matches(
                                write_epoch,
                                openless_core::dictation_references::observed_input_epoch(),
                            )
                    },
                )
                .await;
                match result {
                    Err(WindowsImeSessionError::TargetChanged) => {
                        return Err(Self::target_check_error(if self.is_cancelled() {
                            DictationTargetCheck::Cancelled
                        } else {
                            DictationTargetCheck::TargetChanged
                        }));
                    }
                    Ok(status) => break status,
                    Err(error) if error.is_busy() => {
                        return Err(BackendError::new(BackendErrorCode::Busy, error.to_string()));
                    }
                    Err(error) if error.is_outcome_unknown() => {
                        log::warn!("[core-adapter] TSF outcome is unknown: {error}");
                        return Err(self.record_uncertain_outcome(BackendError::new(
                            BackendErrorCode::OutcomeUnknown,
                            error.to_string(),
                        )));
                    }
                    Err(error) if error.is_composition_conflict() => {
                        self.composition.conflicted.store(true, Ordering::Release);
                        return Err(BackendError::new(
                            BackendErrorCode::Platform,
                            error.to_string(),
                        ));
                    }
                    Err(error) if error.is_composition_recovery_required() => {
                        if recovered {
                            self.composition
                                .cleanup_required
                                .store(true, Ordering::Release);
                            self.composition.conflicted.store(true, Ordering::Release);
                            return Err(BackendError::new(
                                BackendErrorCode::Platform,
                                "the prior TSF composition could not be recovered",
                            ));
                        }
                        self.composition
                            .cleanup_required
                            .store(true, Ordering::Release);
                        self.clear_composition_for_target(active_ime_target, true)
                            .await?;
                        let recheck_target = active_target.clone();
                        let recheck_cancelled = Arc::clone(&self.explicitly_cancelled);
                        let recheck = runtime::spawn_blocking(move || {
                            crate::selection::verify_dictation_target(
                                &recheck_target,
                                recheck_cancelled.load(Ordering::Acquire),
                            )
                        })
                        .await
                        .unwrap_or(DictationTargetCheck::Unavailable);
                        if !recheck.is_valid() {
                            return self
                                .handle_target_rejection(recheck, tsf_strict_no_fallback, text)
                                .await;
                        }
                        if !input_epoch_matches(
                            write_epoch,
                            openless_core::dictation_references::observed_input_epoch(),
                        ) {
                            return self
                                .handle_target_rejection(
                                    DictationTargetCheck::TargetChanged,
                                    tsf_strict_no_fallback,
                                    text,
                                )
                                .await;
                        }
                        recovered = true;
                    }
                    Err(error) => {
                        log::warn!("[core-adapter] TSF submit failed: {error}");
                        break crate::types::InsertStatus::Failed;
                    }
                }
            };
            if status == crate::types::InsertStatus::Failed
                && delivery_params.allow_non_tsf_fallback
            {
                None
            } else {
                Some((map_insert_status(status)?, tsf_position))
            }
        } else {
            None
        };

        let (outcome, return_position) = if let Some(receipt) = tsf_receipt {
            receipt
        } else {
            if let Some(error) = self.uncertain_outcome() {
                return Err(error);
            }
            let target = active_target.clone();
            let explicitly_cancelled = Arc::clone(&self.explicitly_cancelled);
            runtime::spawn_blocking(move || {
                windows_checked_delivery(
                    &delivery_params,
                    &target,
                    &explicitly_cancelled,
                    write_epoch,
                    &text,
                )
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::OutcomeUnknown, error.to_string()))
            .and_then(|result| result)
            .map_err(|error| {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    self.record_uncertain_outcome(error)
                } else {
                    error
                }
            })?
        };

        if self.frozen_params.auto_enter_after_insert
            && !self.is_cancelled()
            && can_arm_post_insert_return(
                outcome,
                write_epoch,
                openless_core::dictation_references::observed_input_epoch(),
            )
        {
            let Some(position) = return_position else {
                return Ok(outcome);
            };
            *self.post_insert_input_epoch.lock() = write_epoch;
            *self.post_insert_cursor_target.lock() = Some((active_target, position));
            self.whole_text_inserted_cleanly
                .store(true, Ordering::Release);
        }
        Ok(outcome)
    }

    async fn copy_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if let Some(error) = self.uncertain_outcome() {
            return Err(error);
        }
        runtime::spawn_blocking(move || {
            map_insert_status(crate::insertion::TextInserter::new().copy_fallback(&text))
        })
        .await
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Internal,
                format!("join desktop clipboard fallback task: {error}"),
            )
        })?
    }

    async fn restore_platform_state(&self) -> Result<(), BackendError> {
        Ok(())
    }
}

impl TextInsertionSession for NativeTextInsertionSession {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        !self.composition_conflicted()
            && (self.composition_in_use() || self.composition_cleanup_required())
    }

    fn supports_streaming(&self) -> bool {
        {
            true
        }
    }

    fn supports_zero_typed_final_fallback(&self) -> bool {
        true
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        if self.finished.load(Ordering::Acquire) || self.is_cancelled() {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ))
            });
        }
        let session = self.clone();
        Box::pin(async move { session.write_chunk(text).await })
    }

    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.update_composition_text(text).await })
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move { session.copy_fallback(text).await.map(|_| ()) })
    }

    fn finish(
        &self,
        final_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                if session.finished.swap(true, Ordering::AcqRel) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "text insertion session is already closed",
                    ));
                }
                let result = if let Some(error) = session.uncertain_outcome() {
                    Err(error)
                } else if final_text.is_empty()
                    && !session.composition_in_use()
                    && !session.composition_conflicted()
                {
                    if session.is_cancelled() {
                        Err(Self::cancelled_error(
                            "text insertion session was cancelled before completion",
                        ))
                    } else if session.streaming_state.lock().tracker.has_dispatched() {
                        Ok(InsertOutcome::PasteSent)
                    } else {
                        Ok(InsertOutcome::Inserted)
                    }
                } else {
                    session.insert_final(final_text).await
                };
                if let Err(error) = session.restore_platform_state().await {
                    log::warn!(
                        "[core-adapter] restore input state after insertion failed: {error}"
                    );
                }
                if result
                    .as_ref()
                    .is_err_and(|error| error.code != BackendErrorCode::OutcomeUnknown)
                {
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }

    fn request_cancel(&self) {
        self.explicitly_cancelled.store(true, Ordering::Release);
        self.insertion_target
            .cancelled
            .store(true, Ordering::Release);
    }

    fn send_return_after_insert(&self) -> BoxFuture<'static, Result<bool, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            if session.is_cancelled()
                || session.uncertain_outcome().is_some()
                || !session.frozen_params.auto_enter_after_insert
                || !session.whole_text_inserted_cleanly.load(Ordering::Acquire)
                || session.composition_in_use()
                || session.return_sent.swap(true, Ordering::AcqRel)
            {
                return Ok(false);
            }
            let expected_epoch = *session.post_insert_input_epoch.lock();
            if !openless_windows::target_position::post_insert_epoch_matches(
                expected_epoch,
                openless_core::dictation_references::observed_input_epoch(),
            ) {
                log::info!(
                    "[core-adapter] skipping Windows post-insert Return because user input occurred or input monitor is unavailable"
                );
                return Ok(false);
            }
            let Some((post_target, position)) = session.post_insert_cursor_target.lock().clone()
            else {
                return Ok(false);
            };
            let tsf = session.frozen_params.windows_insertion_mode
                == openless_core::shared_types::WindowsInsertionMode::Tsf;
            let cancelled = Arc::clone(&session.explicitly_cancelled);
            let uncertain_outcome = Arc::clone(&session.uncertain_outcome);
            runtime::spawn_blocking(move || {
                if cancelled.load(Ordering::Acquire)
                    || crate::selection::selection_insertion_target_is_cancelled(&post_target)
                    || !openless_windows::target_position::post_insert_epoch_matches(
                        expected_epoch,
                        openless_core::dictation_references::observed_input_epoch(),
                    )
                {
                    return Ok(false);
                }
                match crate::insertion::native::send_return(|| {
                    crate::selection::post_insert_target_is_current(&post_target, position)
                        && (!tsf
                            || crate::host_document::focused_edit_position() == Some((position, 0)))
                        && !cancelled.load(Ordering::Acquire)
                        && openless_windows::target_position::post_insert_epoch_matches(
                            expected_epoch,
                            openless_core::dictation_references::observed_input_epoch(),
                        )
                        && crate::selection::dictation_window_focus_is_current(&post_target, false)
                }) {
                    Ok(()) => Ok(true),
                    Err(crate::insertion::clipboard_delivery::DispatchError::NotSent) => {
                        log::info!(
                            "[core-adapter] Windows post-insert Return skipped before dispatch"
                        );
                        Ok(false)
                    }
                    Err(crate::insertion::clipboard_delivery::DispatchError::OutcomeUnknown) => {
                        log::warn!(
                            "[core-adapter] Windows post-insert Return dispatch outcome is unknown"
                        );
                        let mut slot = uncertain_outcome.lock();
                        if slot.is_none() {
                            *slot = Some(BackendError::new(
                                BackendErrorCode::OutcomeUnknown,
                                "Windows post-insert Return dispatch outcome is unknown",
                            ));
                        }
                        Ok(false)
                    }
                }
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join Windows post-insert Return task: {error}"),
                )
            })?
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                session.explicitly_cancelled.store(true, Ordering::Release);
                session
                    .insertion_target
                    .cancelled
                    .store(true, Ordering::Release);
                session.streaming_state.lock().stopped = true;
                if session.finished.swap(true, Ordering::AcqRel) {
                    return Ok(());
                }
                let result = async {
                    {
                        if session.composition_in_use() || session.composition_cleanup_required() {
                            let allow_same_process_fallback =
                                session.composition_cleanup_required();
                            session
                                .clear_composition(allow_same_process_fallback)
                                .await?;
                        }
                    }
                    session.restore_platform_state().await
                }
                .await;
                if result
                    .as_ref()
                    .is_err_and(|error| error.code != BackendErrorCode::OutcomeUnknown)
                {
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }
}

const WINDOWS_LONG_FALLBACK_PASTE_THRESHOLD: usize = 120;

fn resolve_delivery_target_blocking(
    insert_at_current_cursor: bool,
    captured_target: &crate::selection::SelectionInsertionTarget,
    explicitly_cancelled: &AtomicBool,
) -> Result<
    crate::selection::SelectionInsertionTarget,
    openless_windows::target_position::DictationTargetCheck,
> {
    use openless_windows::target_position::DictationTargetCheck;

    if explicitly_cancelled.load(Ordering::Acquire)
        || crate::selection::selection_insertion_target_is_cancelled(captured_target)
    {
        return Err(DictationTargetCheck::Cancelled);
    }
    if insert_at_current_cursor {
        return crate::selection::capture_live_cursor_dictation_target(
            &captured_target.cancelled,
            explicitly_cancelled,
        );
    }
    let check = crate::selection::verify_dictation_target(
        captured_target,
        explicitly_cancelled.load(Ordering::Acquire),
    );
    if check.is_valid() {
        Ok(captured_target.clone())
    } else {
        Err(check)
    }
}

fn can_arm_post_insert_return(
    outcome: InsertOutcome,
    write_epoch: Option<u64>,
    current_epoch: Option<u64>,
) -> bool {
    outcome == InsertOutcome::Inserted
        && openless_windows::target_position::post_insert_epoch_matches(write_epoch, current_epoch)
}

fn interpret_paste_delivery(
    result: crate::insertion::clipboard_delivery::PasteDeliveryResult,
    active_target: &crate::selection::SelectionInsertionTarget,
    explicitly_cancelled: &AtomicBool,
) -> Result<InsertOutcome, BackendError> {
    if result.status == crate::types::InsertStatus::Inserted {
        return Ok(InsertOutcome::Inserted);
    }
    if result.status == crate::types::InsertStatus::PasteSent {
        if result.dispatch_confirmed {
            return Ok(InsertOutcome::PasteSent);
        }
        return Err(BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            "Windows paste dispatch outcome is unknown; check the target field before retrying",
        ));
    }
    if result.status == crate::types::InsertStatus::NotRequested
        && (explicitly_cancelled.load(Ordering::Acquire)
            || crate::selection::selection_insertion_target_is_cancelled(active_target))
    {
        return Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "dictation was cancelled before paste delivery",
        ));
    }
    map_insert_status(result.status)
}

fn windows_clipboard_paste_guarded(
    params: &FrozenNativeInsertionParams,
    active_target: &crate::selection::SelectionInsertionTarget,
    explicitly_cancelled: &AtomicBool,
    write_epoch: Option<u64>,
    text: &str,
) -> Result<InsertOutcome, BackendError> {
    let inserter = crate::insertion::TextInserter::new();
    // The transaction itself reports CopiedFallback when it still owns
    // the paste. A rejected write must never be retried as a blind copy.
    let result = inserter.insert_guarded_with_certainty(
        text,
        params.restore_clipboard_after_paste,
        params.paste_shortcut,
        None,
        || {
            !explicitly_cancelled.load(Ordering::Acquire)
                && openless_windows::target_position::input_epoch_matches(
                    write_epoch,
                    openless_core::dictation_references::observed_input_epoch(),
                )
                && crate::selection::dictation_destination_is_current(active_target)
        },
    );
    interpret_paste_delivery(result, active_target, explicitly_cancelled)
}

fn windows_checked_delivery(
    params: &FrozenNativeInsertionParams,
    target: &crate::selection::SelectionInsertionTarget,
    cancelled: &AtomicBool,
    epoch: Option<u64>,
    text: &str,
) -> Result<(InsertOutcome, Option<u64>), BackendError> {
    // These bounded snapshots live only for this write, independently of edit learning.
    let (delivery, caret) = crate::host_document::insert_with_delivery_check(
        target,
        text,
        || {
            !cancelled.load(Ordering::Acquire)
                && !crate::selection::selection_insertion_target_is_cancelled(target)
                && openless_windows::target_position::input_epoch_matches(
                    epoch,
                    openless_core::dictation_references::observed_input_epoch(),
                )
        },
        || {
            let result = if params.windows_insertion_mode
                == openless_core::shared_types::WindowsInsertionMode::Paste
            {
                windows_clipboard_paste_guarded(params, target, cancelled, epoch, text)
            } else {
                windows_whole_text_sendinput_or_paste(params, target, cancelled, epoch, text)
            };
            let verify = needs_editor_receipt(&result);
            (result, verify)
        },
    );
    verified_delivery_outcome(delivery, caret)
}

fn needs_editor_receipt(delivery: &Result<InsertOutcome, BackendError>) -> bool {
    match delivery {
        Ok(outcome) => *outcome == InsertOutcome::PasteSent,
        Err(error) => error.code == BackendErrorCode::OutcomeUnknown,
    }
}

fn verified_delivery_outcome(
    delivery: Result<InsertOutcome, BackendError>,
    caret: Option<u64>,
) -> Result<(InsertOutcome, Option<u64>), BackendError> {
    if caret.is_some() && needs_editor_receipt(&delivery) {
        return Ok((InsertOutcome::Inserted, caret));
    }
    delivery.map(|outcome| (outcome, None))
}

// A refused automatic insertion must not become an unsolicited permanent
// copy when the user asked us to leave their clipboard unchanged.
fn windows_prewrite_rejection(
    check: openless_windows::target_position::DictationTargetCheck,
    restore: bool,
    copy: impl FnOnce() -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    use openless_windows::target_position::DictationTargetCheck;
    if restore
        || matches!(
            check,
            DictationTargetCheck::Cancelled | DictationTargetCheck::Unwritable
        )
    {
        Err(NativeTextInsertionSession::target_check_error(check))
    } else {
        copy()
    }
}

fn windows_whole_text_sendinput_or_paste(
    params: &FrozenNativeInsertionParams,
    active_target: &crate::selection::SelectionInsertionTarget,
    explicitly_cancelled: &AtomicBool,
    write_epoch: Option<u64>,
    text: &str,
) -> Result<InsertOutcome, BackendError> {
    use openless_windows::target_position::{input_epoch_matches, DictationTargetCheck};
    use openless_windows::text_input::GuardedSendInputStopReason;

    let rejected = |check| {
        windows_prewrite_rejection(check, params.restore_clipboard_after_paste, || {
            map_insert_status(crate::insertion::TextInserter::new().copy_fallback(text))
        })
    };
    let check_prewrite = || -> Result<(), DictationTargetCheck> {
        if explicitly_cancelled.load(Ordering::Acquire)
            || crate::selection::selection_insertion_target_is_cancelled(active_target)
        {
            return Err(DictationTargetCheck::Cancelled);
        }
        if !input_epoch_matches(
            write_epoch,
            openless_core::dictation_references::observed_input_epoch(),
        ) {
            return Err(DictationTargetCheck::TargetChanged);
        }
        let check = crate::selection::verify_dictation_target(
            active_target,
            explicitly_cancelled.load(Ordering::Acquire),
        );
        if check.is_valid() {
            Ok(())
        } else {
            Err(check)
        }
    };

    if params.windows_insertion_mode == openless_core::shared_types::WindowsInsertionMode::Tsf
        && params.allow_non_tsf_fallback
        && (text.chars().count() >= WINDOWS_LONG_FALLBACK_PASTE_THRESHOLD || text.contains('\n'))
    {
        if let Err(check) = check_prewrite() {
            return rejected(check);
        }
        log::info!(
            "[core-adapter] Windows TSF failed on long/multiline text ({} chars); using guarded clipboard paste fallback",
            text.chars().count()
        );
        return windows_clipboard_paste_guarded(
            params,
            active_target,
            explicitly_cancelled,
            write_epoch,
            text,
        );
    }

    if let Err(check) = check_prewrite() {
        return rejected(check);
    }

    let send_result = openless_windows::text_input::type_unicode_chunk_guarded(
        text,
        params.windows_sendinput_newline_mode,
        || {
            if explicitly_cancelled.load(Ordering::Acquire)
                || crate::selection::selection_insertion_target_is_cancelled(active_target)
            {
                return Err(GuardedSendInputStopReason::Cancelled);
            }
            if !input_epoch_matches(
                write_epoch,
                openless_core::dictation_references::observed_input_epoch(),
            ) {
                return Err(GuardedSendInputStopReason::InputPreempted);
            }
            if !crate::selection::dictation_window_focus_is_current(active_target, false) {
                return Err(GuardedSendInputStopReason::TargetChanged);
            }
            Ok(())
        },
        || {
            if explicitly_cancelled.load(Ordering::Acquire)
                || crate::selection::selection_insertion_target_is_cancelled(active_target)
            {
                return Err(GuardedSendInputStopReason::Cancelled);
            }
            if !input_epoch_matches(
                write_epoch,
                openless_core::dictation_references::observed_input_epoch(),
            ) {
                return Err(GuardedSendInputStopReason::InputPreempted);
            }
            match crate::selection::verify_dictation_target_ignoring_position(active_target, false)
            {
                DictationTargetCheck::Valid => Ok(()),
                DictationTargetCheck::Cancelled => Err(GuardedSendInputStopReason::Cancelled),
                _ => Err(GuardedSendInputStopReason::TargetChanged),
            }
        },
    );

    interpret_sendinput_delivery(send_result, |reason| match reason {
        GuardedSendInputStopReason::Cancelled => Err(BackendError::new(
            BackendErrorCode::Cancelled,
            "dictation was cancelled before SendInput delivery",
        )),
        GuardedSendInputStopReason::TargetChanged | GuardedSendInputStopReason::InputPreempted => {
            rejected(DictationTargetCheck::TargetChanged)
        }
        GuardedSendInputStopReason::SendFailed => {
            if !params.allow_non_tsf_fallback {
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "Windows SendInput failed before typing any characters",
                ));
            }
            if let Err(check) = check_prewrite() {
                return rejected(check);
            }
            windows_clipboard_paste_guarded(
                params,
                active_target,
                explicitly_cancelled,
                write_epoch,
                text,
            )
        }
    })
}

fn interpret_sendinput_delivery(
    send_result: openless_windows::text_input::GuardedSendInputResult,
    before_any_input: impl FnOnce(
        openless_windows::text_input::GuardedSendInputStopReason,
    ) -> Result<InsertOutcome, BackendError>,
) -> Result<InsertOutcome, BackendError> {
    use openless_windows::text_input::GuardedSendInputResult;

    match send_result {
        // SendInput acknowledges queued events even when the editor rejects every character.
        GuardedSendInputResult::Completed { .. } => Ok(InsertOutcome::PasteSent),
        GuardedSendInputResult::StoppedBeforeAnyInput(reason) => before_any_input(reason),
        GuardedSendInputResult::InterruptedAfterPartial { typed_chars, .. } => {
            log::warn!(
                "[core-adapter] Windows SendInput stopped after {typed_chars} chars; refusing duplicate fallback"
            );
            Err(BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "Windows SendInput stopped before all characters were sent; check the target field before retrying",
            ))
        }
    }
}

#[derive(Default)]
struct NativeHostContextAdapter {
    target: Option<crate::selection::SelectionInsertionTarget>,
}

impl NativeHostContextAdapter {
    fn for_target(
        target: crate::selection::SelectionInsertionTarget,
        backend: BackendSlot,
    ) -> Self {
        let _ = backend;
        Self {
            target: Some(target),
        }
    }
}

impl openless_core::HostContextAdapter for NativeHostContextAdapter {
    fn target_identity(&self) -> Option<openless_core::host_document::target::HostTargetIdentity> {
        crate::selection::target_identity(self.target.as_ref()?)
    }

    fn validate_target(
        &self,
    ) -> BoxFuture<'static, openless_core::host_document::target::HostTargetValidation> {
        let target = self.target.clone();
        Box::pin(async move {
            use openless_core::host_document::target::HostTargetValidation;
            let Some(target) = target else {
                return HostTargetValidation::Unavailable;
            };
            runtime::spawn_blocking(move || crate::selection::validate_target(&target))
                .await
                .unwrap_or(HostTargetValidation::Unavailable)
        })
    }

    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        crate::selection::input_app_for_target(self.target.as_ref()?)
    }

    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let target = self.target.clone();

        Box::pin(async move {
            let front_app = match target.as_ref() {
                Some(target) => crate::selection::front_app_for_target(target),
                None => crate::selection::current_front_app(),
            };

            let cursor_context = if include_cursor {
                let started = std::time::Instant::now();
                let window = match target {
                    Some(target) => {
                        crate::host_document::read_around_cursor_for_target(
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                            target,
                        )
                        .await
                    }
                    None => {
                        crate::host_document::read_around_cursor(
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                        )
                        .await
                    }
                };

                match &window {
                    Some(window) => log::info!(
                        "[cursor-context] status=ok chars_before={} chars_after={} elapsed_ms={}",
                        window.before().chars().count(),
                        window.after().chars().count(),
                        started.elapsed().as_millis(),
                    ),
                    None => log::info!(
                        "[cursor-context] status=none elapsed_ms={}",
                        started.elapsed().as_millis(),
                    ),
                }
                window.map(|window| {
                    let before = window.text.chars().take(window.cursor).collect::<String>();
                    let after = window.text.chars().skip(window.cursor).collect::<String>();
                    openless_core::prompts::cursor_context_input(&before, &after)
                })
            } else {
                None
            };
            Ok(openless_core::HostContextCapture {
                front_app,
                cursor_context,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_windows_delivery_does_not_overwrite_a_protected_clipboard() {
        use openless_windows::target_position::DictationTargetCheck::*;
        for check in [
            PositionChanged,
            TargetChanged,
            Unavailable,
            Unwritable,
            Cancelled,
        ] {
            let result = windows_prewrite_rejection(check, true, || panic!("protected clipboard"));
            assert!(result.is_err());
        }
        for check in [Cancelled, Unwritable] {
            assert!(windows_prewrite_rejection(check, false, || panic!("not eligible")).is_err());
        }
        assert_eq!(
            windows_prewrite_rejection(TargetChanged, false, || Ok(InsertOutcome::CopiedFallback))
                .unwrap(),
            InsertOutcome::CopiedFallback
        );
    }

    #[test]
    fn busy_composition_rechecks_cancellation_and_focus_before_resending() {
        use openless_windows::ime_protocol::{submit_when_ready, ImeSubmitOp, IME_STATUS_BUSY};
        use std::cell::Cell;

        for (op, active) in [
            (ImeSubmitOp::Update, false),
            (ImeSubmitOp::Update, true),
            (ImeSubmitOp::Finish, true),
        ] {
            for cancel in [true, false] {
                let retried = Cell::new(false);
                let mut sends = 0;
                let result = submit_when_ready(
                    || {
                        if !composition_dispatch_allowed(
                            op,
                            active,
                            true,
                            || !cancel || !retried.get(),
                            |initial| {
                                assert_eq!(initial, !active);
                                cancel || !retried.get()
                            },
                        ) {
                            return Err(());
                        }
                        sends += 1;
                        Ok(IME_STATUS_BUSY)
                    },
                    || !retried.replace(true),
                );
                assert_eq!(result, Err(()));
                assert_eq!(sends, 1);
            }
        }
    }

    #[test]
    fn cancellation_during_target_check_blocks_finish_but_allows_owner_cleanup() {
        use openless_windows::ime_protocol::ImeSubmitOp;
        use std::cell::Cell;

        let cancelled = Cell::new(false);
        assert!(!composition_dispatch_allowed(
            ImeSubmitOp::Finish,
            true,
            true,
            || !cancelled.get(),
            |initial| {
                assert!(!initial);
                cancelled.set(true);
                true
            },
        ));
        assert!(composition_dispatch_allowed(
            ImeSubmitOp::Cancel,
            true,
            true,
            || !cancelled.get(),
            |_| panic!("cleanup must not follow the new focus"),
        ));
        assert!(!composition_dispatch_allowed(
            ImeSubmitOp::Cancel,
            false,
            false,
            || true,
            |_| true,
        ));
    }

    #[test]
    fn dispatch_alone_cannot_submit_an_existing_draft_even_with_an_idle_input_monitor() {
        use crate::insertion::clipboard_delivery::PasteDeliveryResult;
        use openless_windows::text_input::{GuardedSendInputResult, GuardedSendInputStopReason};

        let epoch = Some(7);
        let no_fallback = |_| -> Result<InsertOutcome, BackendError> {
            panic!("must not resend or copy after dispatch")
        };
        let sent = interpret_sendinput_delivery(
            GuardedSendInputResult::Completed { typed_chars: 4 },
            no_fallback,
        )
        .unwrap();
        assert_eq!(sent, InsertOutcome::PasteSent);
        assert!(!can_arm_post_insert_return(sent, epoch, epoch));
        let partial = interpret_sendinput_delivery(
            GuardedSendInputResult::InterruptedAfterPartial {
                typed_chars: 1,
                reason: GuardedSendInputStopReason::TargetChanged,
            },
            no_fallback,
        )
        .unwrap_err();
        assert_eq!(partial.code, BackendErrorCode::OutcomeUnknown);

        let paste = |dispatch_confirmed| {
            interpret_paste_delivery(
                PasteDeliveryResult {
                    status: crate::types::InsertStatus::PasteSent,
                    dispatch_confirmed,
                },
                &crate::selection::SelectionInsertionTarget::default(),
                &AtomicBool::new(false),
            )
        };
        let dispatched = paste(true).unwrap();
        assert_eq!(dispatched, InsertOutcome::PasteSent);
        assert!(!can_arm_post_insert_return(dispatched, epoch, epoch));
        assert_eq!(
            paste(false).unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
        assert_eq!(
            verified_delivery_outcome(Ok(sent), None).unwrap(),
            (sent, None)
        );
        assert_eq!(
            verified_delivery_outcome(Ok(InsertOutcome::CopiedFallback), Some(4)).unwrap(),
            (InsertOutcome::CopiedFallback, None)
        );
        assert_eq!(
            verified_delivery_outcome(Err(partial), None)
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
        let cancelled = BackendError::new(BackendErrorCode::Cancelled, "cancelled");
        assert_eq!(
            verified_delivery_outcome(Err(cancelled), Some(4))
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        let (confirmed, caret) = verified_delivery_outcome(Ok(sent), Some(4)).unwrap();
        assert_eq!(caret, Some(4));
        assert_eq!(confirmed, InsertOutcome::Inserted);
        assert!(can_arm_post_insert_return(confirmed, epoch, epoch));
        assert!(!can_arm_post_insert_return(confirmed, epoch, Some(8)));
        assert!(!can_arm_post_insert_return(confirmed, None, None));
    }

    #[test]
    fn foundry_notices_publish_before_transcription_finishes_and_stop_after_release() {
        use crate::asr::local::foundry_runtime::FoundryFallbackNotice;
        crate::filesystem::install();
        let directory =
            std::env::temp_dir().join(format!("openless-foundry-notice-{}", uuid::Uuid::new_v4()));
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: directory.clone(),
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let slot = backend_slot();
        *slot.lock() = Some(Arc::downgrade(&backend));
        let session_id = SessionId::new();
        let released = Arc::new(AtomicBool::new(false));
        let callback = foundry_transcription_notices(slot, session_id, Arc::clone(&released));
        let mut events = backend.subscribe();
        for notice in [
            FoundryFallbackNotice::SwitchingToCpu,
            FoundryFallbackNotice::DownloadingCpu,
        ] {
            callback(notice);
            let event = events
                .try_recv()
                .expect("native notice must reach the UI while transcription is still pending");
            assert_eq!(event.session_id, Some(session_id));
            assert!(matches!(event.kind,
                openless_core::BackendEventKind::Notification(ref payload)
                    if payload.message == notice.message()));
        }
        released.store(true, Ordering::Release);
        callback(FoundryFallbackNotice::DownloadingCpu);
        assert_eq!(
            events.try_recv().unwrap_err(),
            openless_core::EventRecvError::Empty
        );
        drop(backend);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn local_asr_keep_loaded_delay_distinguishes_immediate_finite_and_forever() {
        assert_eq!(
            super::local_asr_release_delay(0),
            Some(std::time::Duration::ZERO)
        );
        assert_eq!(
            super::local_asr_release_delay(300),
            Some(std::time::Duration::from_secs(300))
        );
        assert_eq!(
            super::local_asr_release_delay(openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS),
            None
        );
    }

    #[tokio::test]
    async fn windows_preload_requires_the_requested_model_to_be_prepared() {
        use openless_core::{LocalAsrRuntime, LocalAsrTarget, ModelRuntimeAdapter};

        let adapter = NativeLocalAsrRuntimeAdapter::new(NativeAsrDependencies::new(
            Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
            Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
        ));
        for runtime in [LocalAsrRuntime::Foundry, LocalAsrRuntime::SherpaOnnx] {
            let target = LocalAsrTarget::parse(runtime, runtime.default_model()).unwrap();
            let error = adapter
                .preload(target, PathBuf::new(), runtime.provider_id().to_string())
                .await
                .unwrap_err();
            assert_eq!(error.code, BackendErrorCode::InvalidState);
        }
    }

    #[tokio::test]
    async fn windows_scheduled_release_invalidation_is_runtime_scoped() {
        use openless_core::{LocalAsrRuntime, ModelRuntimeAdapter};

        let adapter = NativeLocalAsrRuntimeAdapter::new(NativeAsrDependencies::new(
            Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
            Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
        ));
        let stale_foundry_generation = adapter.native.foundry_generation.load(Ordering::Acquire);
        adapter.invalidate_scheduled_release(LocalAsrRuntime::Foundry);
        assert_eq!(adapter.native.foundry_generation.load(Ordering::Acquire), 1);
        assert_eq!(adapter.native.sherpa_generation.load(Ordering::Acquire), 0);
        assert!(!adapter
            .native
            .foundry
            .release_if_generation(
                adapter.native.foundry_generation.as_ref(),
                stale_foundry_generation,
            )
            .await
            .unwrap());
        adapter.invalidate_scheduled_release(LocalAsrRuntime::SherpaOnnx);
        assert_eq!(adapter.native.foundry_generation.load(Ordering::Acquire), 1);
        assert_eq!(adapter.native.sherpa_generation.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn windows_foundry_storage_rebind_applies_without_restart() {
        use openless_core::{LocalAsrRuntime, ModelRuntimeAdapter, StorageRebind};

        let adapter = NativeLocalAsrRuntimeAdapter::new(NativeAsrDependencies::new(
            Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
            Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
        ));
        let rebind = adapter
            .rebind_storage(PathBuf::from("models"))
            .await
            .unwrap();
        assert_eq!(rebind, StorageRebind::Applied);
        assert!(!adapter.restart_required(LocalAsrRuntime::Foundry));
    }
}
