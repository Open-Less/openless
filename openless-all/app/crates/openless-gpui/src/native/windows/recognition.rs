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

fn local_asr_backend_error(code: BackendErrorCode, error: impl std::fmt::Display) -> BackendError {
    BackendError::new(code, error.to_string())
}

struct DesktopLocalAsrRuntimeAdapter {
    native: NativeAsrDependencies,
    foundry_rebind_pending: Arc<AtomicBool>,
}

impl DesktopLocalAsrRuntimeAdapter {
    fn new(native: NativeAsrDependencies) -> Self {
        Self {
            native,
            foundry_rebind_pending: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl openless_core::ModelRuntimeAdapter for DesktopLocalAsrRuntimeAdapter {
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
                crate::asr::local::sherpa_engine::prepare()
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
            return self.native.foundry.restart_required()
                || self.foundry_rebind_pending.load(Ordering::Acquire);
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
        {
            let foundry = Arc::clone(&self.native.foundry);
            let rebind_pending = Arc::clone(&self.foundry_rebind_pending);
            return Box::pin(async move {
                if target.runtime != openless_core::LocalAsrRuntime::Foundry {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "native download is only available for Foundry",
                    ));
                }
                if rebind_pending.load(Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        "Foundry storage changed; restart is required",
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
            });
        }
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
        let restart_required = self.native.foundry.storage_configuration_locked();
        self.foundry_rebind_pending
            .store(restart_required, Ordering::Release);
        Box::pin(async move {
            Ok(if restart_required {
                openless_core::StorageRebind::RestartRequired
            } else {
                openless_core::StorageRebind::Applied
            })
        })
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
        let foundry_rebind_pending = Arc::clone(&self.foundry_rebind_pending);
        Box::pin(async move {
            let loaded = match target.runtime {
                openless_core::LocalAsrRuntime::Foundry => {
                    if foundry_rebind_pending.load(Ordering::Acquire) {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "Foundry storage changed; restart is required",
                        ));
                    }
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
                crate::asr::local::sherpa_engine::cancel();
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

const LOCAL_ASR_TEST_WAV: &[u8] =
    include_bytes!("../../../../../../windows/src-tauri/assets/local-asr-test.wav");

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
    LegacyAudioConsumer::consume_pcm_chunk(&provider, &pcm);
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
        LegacyAudioConsumer::consume_pcm_chunk(&provider, &pcm);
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

impl DesktopLocalAsrRuntimeAdapter {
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
                // On Windows prepare already finished loading; the unified preload phase only
                // verifies the receipt. preload can also be called standalone, so the really
                // loaded alias must be checked — never fake success, and never overturn a
                // successful prepare with Unsupported like the old implementation did.
                {
                    let ready = match target.runtime {
                        openless_core::LocalAsrRuntime::Foundry => {
                            foundry.is_loaded_for(target.model_id())
                        }
                        // Foundry is Windows-only; nothing is ever loaded for it elsewhere.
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

struct DesktopVoiceActivationRuntime {
    backend: BackendSlot,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    model_store: Option<Arc<openless_core::ModelStore>>,
    warm_hub: Arc<WarmCaptureHub>,
    preferences: Arc<openless_core::PreferencesStore>,
}

impl DesktopVoiceActivationRuntime {
    fn new(
        backend: BackendSlot,
        sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
        model_store: Option<Arc<openless_core::ModelStore>>,
        warm_hub: Arc<WarmCaptureHub>,
        preferences: Arc<openless_core::PreferencesStore>,
    ) -> Self {
        Self {
            backend,
            sherpa,
            model_store,
            warm_hub,
            preferences,
        }
    }
}

impl openless_core::VoiceActivationRuntime for DesktopVoiceActivationRuntime {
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
                    Some(Arc::clone(wake_asr) as Arc<dyn LegacyAudioConsumer>),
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
            let handle = DesktopVoiceActivationHandle {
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

struct DesktopVoiceActivationHandle {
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

impl openless_core::VoiceActivationHandle for DesktopVoiceActivationHandle {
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
                    Some(Arc::clone(&asr) as Arc<dyn LegacyAudioConsumer>),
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
                capture: Box::new(DesktopPendingAudioCapture {
                    backend,
                    warm_hub,
                    staged: Some(DesktopStagedCapture::Warm(staged)),
                    cold_capture_reservation: None,
                }),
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
        // The two Windows runtimes count generations independently; switching to Sherpa must not
        // permanently invalidate Foundry's release. Settings-page prepare/release also shares
        // these generations: an old session must not unload a newly enabled model.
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
                            // Foundry is never registered off Windows (see backend_dependencies);
                            // the non-Windows constructor only keeps this branch compiling there.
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
            // A dropped native start future is cleaned by NativeStartReleaseGuard. Once the
            // session exists, its finish/cancel path owns the same generation and release.
            start_release_guard.disarm();
            Ok(session as Arc<dyn TranscriptionSession>)
        })
    }
}

impl CoreAudioConsumer for NativeTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        match &self.kind {
            NativeTranscriptionSessionKind::Foundry { provider, .. } => {
                LegacyAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
            NativeTranscriptionSessionKind::Sherpa { provider, .. } => {
                LegacyAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
        }
    }

    fn finish_segment(&self) {
        match &self.kind {
            NativeTranscriptionSessionKind::Foundry { provider, .. } => {
                LegacyAudioConsumer::finish_segment(provider.as_ref());
            }
            NativeTranscriptionSessionKind::Sherpa { provider, .. } => {
                LegacyAudioConsumer::finish_segment(provider.as_ref());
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
            // Don't arrange the release before each branch's `?`: all results flow through this
            // one point. cancel and finish may run concurrently; `released` guarantees resource
            // teardown is arranged only once, and an old generation can't clear a new session.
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
        // Feed directly into the same Core event stream: a first CPU download can take very
        // long, so the notice can't wait for finish to return. The callback holds only a Weak
        // Backend; finish/failure/cancel share the `released` teardown.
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
    // Foundry only runs on Windows; elsewhere there is never a loaded Foundry model to release.
    executor().spawn(async move {
        if current_generation.load(Ordering::Acquire) != generation {
            return;
        }
        if let Some(recovery) = recovery.as_ref() {
            if keep_loaded_secs > 0 {
                if !runtime
                    .restore_primary_for_keep_alive(recovery)
                    .await
                    .unwrap_or(false)
                {
                    return;
                }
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
    executor().spawn(async move {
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
