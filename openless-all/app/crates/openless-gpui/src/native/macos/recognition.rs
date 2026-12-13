fn local_asr_backend_error(code: BackendErrorCode, error: impl std::fmt::Display) -> BackendError {
    BackendError::new(code, error.to_string())
}

struct DesktopLocalAsrRuntimeAdapter;

impl openless_core::ModelRuntimeAdapter for DesktopLocalAsrRuntimeAdapter {
    fn download_native_model(
        &self,
        _: openless_core::LocalAsrTarget,
        _: openless_core::FoundryRuntimeSource,
        _: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Foundry is only available on Windows",
            ))
        })
    }

    fn inspect_native_models(
        &self,
        targets: Vec<openless_core::LocalAsrTarget>,
    ) -> BoxFuture<'static, Result<Vec<openless_core::NativeModelState>, BackendError>> {
        Box::pin(async move {
            Ok(targets
                .into_iter()
                .filter(|t| t.runtime == openless_core::LocalAsrRuntime::Foundry)
                .map(|target| openless_core::NativeModelState {
                    target,
                    installed: false,
                    size_bytes: None,
                    display_name: None,
                })
                .collect())
        })
    }

    fn native_model_dir(
        &self,
        target: openless_core::LocalAsrTarget,
        fallback: PathBuf,
    ) -> BoxFuture<'static, Result<PathBuf, BackendError>> {
        Box::pin(async move {
            if target.runtime == openless_core::LocalAsrRuntime::Foundry {
                return Err(foundry_unavailable(&target));
            }
            Ok(fallback)
        })
    }

    fn delete_native_model(
        &self,
        target: openless_core::LocalAsrTarget,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move { Err(foundry_unavailable(&target)) })
    }

    fn runtime_status(
        &self,
        settings: openless_core::LocalAsrSettings,
        _: PathBuf,
    ) -> BoxFuture<'static, Result<openless_core::LocalAsrRuntimeStatus, BackendError>> {
        Box::pin(async move {
            let foundry = settings.runtime == openless_core::LocalAsrRuntime::Foundry;
            Ok(openless_core::LocalAsrRuntimeStatus {
                runtime: settings.runtime,
                provider_id: settings.provider_id,
                active_model: settings.active_model,
                keep_loaded_secs: settings.keep_loaded_secs,
                runtime_source: foundry.then(|| settings.runtime_source.unwrap_or_default()),
                error: foundry.then(|| "Foundry Local Whisper is only available on Windows".into()),
                available: false,
                loaded: false,
                restart_required: false,
                model_id: None,
                endpoint: None,
                operation: None,
                last_error: None,
                last_prepare_ms: None,
                last_transcribe_ms: None,
                last_audio_ms: None,
            })
        })
    }

    fn cancel_prepare(
        &self,
        runtime: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            if runtime == openless_core::LocalAsrRuntime::Generic {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "generic local ASR preload has no separate prepare cancellation",
                ));
            }
            Ok(())
        })
    }

    fn prepare(
        &self,
        target: openless_core::LocalAsrTarget,
        _: openless_core::FoundryRuntimeSource,
        _: PathBuf,
        _: openless_core::ModelPrepareProgressSink,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        Box::pin(async move {
            match target.runtime {
                openless_core::LocalAsrRuntime::Foundry => Err(foundry_unavailable(&target)),
                openless_core::LocalAsrRuntime::SherpaOnnx => Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Sherpa-ONNX dictation is unavailable on macOS",
                )),
                openless_core::LocalAsrRuntime::Generic => Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Legacy local ASR has been retired",
                )),
            }
        })
    }

    fn release(
        &self,
        _: openless_core::LocalAsrRuntime,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}

fn foundry_unavailable(target: &openless_core::LocalAsrTarget) -> BackendError {
    BackendError::new(
        BackendErrorCode::Platform,
        format!(
            "Foundry Local Whisper is only available on Windows: {}",
            target.model_id()
        ),
    )
}
