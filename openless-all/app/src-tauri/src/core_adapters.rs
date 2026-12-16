//! Thin Tauri implementations of the framework-independent core ports.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::BoxFuture;
use openless_core::{
    ActiveRecording, AudioConsumer as CoreAudioConsumer, AudioRecorder, AudioRecorderRouter,
    BackendError, BackendErrorCode, CaptureStartRequest, CapturedTextTarget, DictationContext,
    DictationEngine, EditObservationAdapter, EditObservationSink, ExternalAudioRecorder,
    HostAction, HostActions, InsertOutcome, InsertWriteResult, PendingAudioCapture,
    RecordingArchive, RecordingProgressSink, SessionId, TextInserter as CoreTextInserter,
    TextInsertionSession, TextPolisher, TextStreamChunk, TextStreamSink, TranscriptOutput,
    TranscriptionEngine, TranscriptionSession, VoiceActivationCommand, VoiceActivationConfig,
    VoiceActivationError, VoiceActivationPhase, VoiceActivationSignal, VoiceActivationStopReason,
    VoiceCommandRecognizer, VoiceDictationHandoff, VoiceDictationHandoffRequest,
};
use parking_lot::Mutex;
use tauri::{AppHandle, Emitter, Manager};

use crate::recorder::{
    warm_capture_hub, AudioConsumer as LegacyAudioConsumer, AudioConsumerFanout, Recorder,
    RecorderError, StagedRecorder, WarmActiveCapture, WarmCaptureHub, WarmStagedRecorder,
    STAGED_CAPTURE_MAX_BYTES,
};

pub(crate) type AppHandleSlot = Arc<Mutex<Option<AppHandle>>>;

pub(crate) fn app_handle_slot() -> AppHandleSlot {
    Arc::new(Mutex::new(None))
}

/// Late-bound Core backend shared with adapters that are constructed before
/// `OpenLessBackend::new` returns. The weak reference keeps Core ownership
/// explicit without making an adapter query Tauri managed state through
/// `AppHandle` or creating a backend/adapter reference cycle.
pub(crate) type BackendSlot = Arc<Mutex<Option<std::sync::Weak<openless_core::OpenLessBackend>>>>;

pub(crate) fn backend_slot() -> BackendSlot {
    Arc::new(Mutex::new(None))
}

fn publish_archive_recording_fault(
    backend: &BackendSlot,
    session_id: SessionId,
    progress: &Arc<dyn RecordingProgressSink>,
    message: String,
) {
    let error = BackendError::new(BackendErrorCode::Persistence, message);
    let _ = progress.publish(openless_core::RecordingEvent::Fatal(error.clone()));
    let backend = backend.lock().clone();
    // Never join the audio worker from its own level callback. Core owns the
    // asynchronous stop, ASR cancellation, history and admission cleanup.
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = backend.and_then(|weak| weak.upgrade()) {
            if let Err(error) = backend.report_recording_fault(session_id, error).await {
                if error.code != BackendErrorCode::InvalidState {
                    log::warn!("[recordings] archive fault cleanup failed: {error}");
                }
            }
        }
    });
}

/// Native audio callbacks and resource destructors do not inherit Tokio's
/// thread-local context. Always enqueue on Tauri's shared executor instead of
/// asking the callback thread for a runtime and silently losing its cleanup.
struct TauriTaskSpawner;

impl openless_core::TaskSpawner for TauriTaskSpawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        tauri::async_runtime::spawn(task);
    }
}

#[derive(Clone)]
pub(crate) struct NativeAsrDependencies {
    foundry: Arc<crate::asr::local::FoundryLocalRuntime>,
    sherpa: Arc<crate::asr::local::SherpaOnnxRuntime>,
    #[cfg(local_asr_sherpa)]
    foundry_generation: Arc<AtomicU64>,
    #[cfg(local_asr_sherpa)]
    sherpa_generation: Arc<AtomicU64>,
}

impl NativeAsrDependencies {
    #[cfg(local_asr_sherpa)]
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

    #[cfg(not(local_asr_sherpa))]
    pub(crate) fn new() -> Self {
        Self {
            foundry: Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
            sherpa: Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
        }
    }
}

pub(crate) fn backend_dependencies(
    app: AppHandleSlot,
    backend: BackendSlot,
    native_asr_dependencies: NativeAsrDependencies,
    preferences: Arc<openless_core::PreferencesStore>,
    usage_recorder: Option<Arc<openless_core::usage_ledger::UsageRecorder>>,
    hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
    qa_host_context: Arc<crate::qa_adapter::QaHostContext>,
) -> openless_core::BackendDependencies {
    // The Tauri host owns the Tokio executor used by shared core providers.
    // Keep this spawner explicit so core never falls back to constructing a
    // runtime during cancellation or background cleanup.
    let task_spawner: Arc<dyn openless_core::TaskSpawner> = Arc::new(TauriTaskSpawner);
    let model_store = crate::persistence::models_root()
        .ok()
        .and_then(|root| openless_core::ModelStoreConfig::new(root).ok())
        .and_then(|config| openless_core::ModelStore::new(config).ok())
        .map(Arc::new);
    let credential_store: Arc<dyn openless_core::CredentialStore> = Arc::new(
        crate::commands::SystemCredentialStore::new(model_store.clone()),
    );
    let warm_hub = warm_capture_hub();
    let local_asr_runtime = Arc::new(TauriLocalAsrRuntimeAdapter::new(
        native_asr_dependencies.clone(),
    ));
    let transcription = Arc::new(openless_core::TranscriptionRouter::default());
    let experimental_asr = model_store
        .as_ref()
        .filter(|_| cfg!(target_os = "macos"))
        .and_then(|store| {
            let runtime = crate::asr::local::experimental::ExperimentalNativeRuntime::new();
            let path = crate::persistence::data_dir()
                .ok()?
                .join("experimental-asr.json");
            let service = match openless_core::experimental_asr::ExperimentalAsrService::new(
                Arc::clone(store),
                Arc::clone(&credential_store),
                runtime.clone(),
                Arc::clone(&task_spawner),
                path,
            ) {
                Ok(service) => service,
                Err(error) => {
                    log::error!("[experimental-asr] cannot load settings: {error}");
                    return None;
                }
            };
            let engine: Arc<dyn TranscriptionEngine> = Arc::new(
                crate::asr::local::experimental::ExperimentalTranscriptionEngine {
                    models: Arc::clone(&service),
                    runtime,
                },
            );
            for model in openless_core::experimental_asr::ExperimentalAsrModel::ALL {
                transcription
                    .register(model.provider_type(), Arc::clone(&engine))
                    .expect("experimental provider ID");
            }
            let channel_backend = Arc::clone(&backend);
            service.set_channel_change_handler(Arc::new(move || {
                let backend = channel_backend
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade);
                Box::pin(async move {
                    if let Some(backend) = backend {
                        if let Err(error) = backend.refresh_and_publish_credentials().await {
                            log::warn!(
                                "[experimental-asr] credential status refresh failed: {error}"
                            );
                        }
                    }
                })
            }));
            service.resume();
            Some(service)
        });
    let production_asr: Arc<dyn TranscriptionEngine> = Arc::new(
        openless_core::SharedCloudTranscriptionEngine::with_task_spawner(
            Arc::clone(&credential_store),
            Arc::clone(&task_spawner),
        ),
    );
    for provider_type in openless_core::SHARED_CLOUD_ASR_PROVIDER_TYPES {
        transcription
            .register(*provider_type, Arc::clone(&production_asr))
            .expect("built-in ASR provider ids are non-empty");
    }
    #[cfg(local_asr_sherpa)]
    let native_asr: Arc<dyn TranscriptionEngine> = Arc::new(TauriNativeTranscriptionEngine::new(
        native_asr_dependencies,
        model_store.clone(),
        Arc::clone(&backend),
    ));
    #[cfg(not(local_asr_sherpa))]
    let _ = native_asr_dependencies;
    // Foundry is Windows-only; Sherpa runs wherever sherpa-onnx is linked
    // (Windows and arm64 Android — see build.rs).
    #[cfg(local_asr_sherpa)]
    for provider_type in [crate::asr::local::sherpa::PROVIDER_ID, "sherpa-onnx"] {
        transcription
            .register(provider_type, Arc::clone(&native_asr))
            .expect("native ASR provider ids are non-empty");
    }
    let polisher = Arc::new(openless_core::TextPolisherRouter::default());
    let production_polisher =
        openless_core::SharedCloudTextPolisher::new(Arc::clone(&credential_store));
    let production_polisher: Arc<dyn TextPolisher> = Arc::new(match &usage_recorder {
        Some(recorder) => production_polisher.with_usage_recorder(Arc::clone(recorder)),
        None => production_polisher,
    });
    for provider_type in openless_core::SHARED_CLOUD_LLM_PROVIDER_TYPES {
        polisher
            .register(*provider_type, Arc::clone(&production_polisher))
            .expect("built-in LLM provider ids are non-empty");
    }
    let polisher: Arc<dyn TextPolisher> = polisher;
    let auxiliary_transcription: Arc<dyn TranscriptionEngine> = transcription.clone();
    // Explicitly supported provider probes share the dictation router.
    let provider_native_transcription: Arc<dyn TranscriptionEngine> = transcription.clone();
    let auxiliary_polisher: Arc<dyn TextPolisher> =
        Arc::new(openless_core::SharedAuxiliaryTextPolisher::new(
            Arc::clone(&credential_store),
            Arc::clone(&polisher),
        ));
    let host_recorder: Arc<dyn AudioRecorder> = Arc::new(TauriAudioRecorder {
        app: Arc::clone(&app),
        backend: Arc::clone(&backend),
        warm_hub,
    });
    let external = match crate::persistence::data_dir() {
        Ok(directory) => {
            ExternalAudioRecorder::with_recordings_directory(directory.join("recordings"))
        }
        Err(error) => {
            log::warn!("[remote-input] 无法定位录音目录：{error}");
            ExternalAudioRecorder::default()
        }
    };
    let recorder: Arc<dyn AudioRecorder> = Arc::new(AudioRecorderRouter::new(
        Arc::clone(&host_recorder),
        external,
    ));
    let traditional = Arc::new(
        openless_core::PipelineDictationEngine::new(
            Arc::clone(&recorder),
            transcription,
            Arc::clone(&polisher),
        )
        .with_local_startup_spawner(Arc::clone(&task_spawner))
        .with_async_startup_spawner(Arc::clone(&task_spawner)),
    );
    let dictation = Arc::new(openless_core::DictationEngineRouter::new(traditional));
    let production_omni: Arc<dyn DictationEngine> =
        Arc::new(openless_core::SharedOmniDictationEngine::with_task_spawner(
            Arc::clone(&credential_store),
            recorder,
            Arc::clone(&task_spawner),
        ));
    for provider_type in openless_core::SHARED_OMNI_PROVIDER_TYPES {
        dictation
            .register_omni(*provider_type, Arc::clone(&production_omni))
            .expect("built-in Omni provider ids are non-empty");
    }
    let mut dependencies = openless_core::BackendDependencies::unsupported();
    dependencies.services.usage_recorder = usage_recorder;
    if let Some(model_store) = model_store.clone() {
        dependencies.services.configure_model_store(model_store);
    }
    dependencies
        .services
        .configure_auxiliary_runtime(auxiliary_polisher, auxiliary_transcription);
    dependencies.services.provider = Arc::new(
        openless_core::ProviderService::new(
            Arc::clone(&credential_store),
            Arc::clone(&task_spawner),
        )
        .with_native_transcription(provider_native_transcription),
    );
    // Retired desktop agent features use Core's unavailable process adapter.
    dependencies.qa_runtime = Some(Arc::new(crate::qa_adapter::TauriQaRuntimeAdapter::new(
        Arc::clone(&app),
        Arc::clone(&backend),
        Arc::clone(&credential_store),
        Arc::clone(&qa_host_context),
    )));
    dependencies.services.platform =
        Arc::new(TauriPlatformApi::new(
            Arc::clone(&app), hotkey_status, Arc::clone(&backend),
        ));
    dependencies.services.host_context = Arc::new(TauriHostContextAdapter::default());
    dependencies.services.edit_observation = Arc::new(TauriEditObservationAdapter {
        app: Arc::clone(&app),
        watcher: Mutex::new(None),
    });
    dependencies.services.experimental_asr = experimental_asr;
    dependencies.local_asr_runtime = Some(local_asr_runtime);
    dependencies.text_inserter = Arc::new(TauriTextInserter::new(Arc::clone(&app), backend));
    dependencies.host_actions = Arc::new(TauriHostActions::new(app, qa_host_context));
    dependencies.dictation_engine = dictation;
    dependencies.credential_store = credential_store;
    dependencies.task_spawner = task_spawner;
    dependencies
}

fn local_asr_backend_error(code: BackendErrorCode, error: impl std::fmt::Display) -> BackendError {
    BackendError::new(code, error.to_string())
}

struct TauriLocalAsrRuntimeAdapter {
    native: NativeAsrDependencies,
    foundry_rebind_pending: Arc<AtomicBool>,
}

impl TauriLocalAsrRuntimeAdapter {
    fn new(native: NativeAsrDependencies) -> Self {
        Self {
            native,
            foundry_rebind_pending: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl openless_core::ModelRuntimeAdapter for TauriLocalAsrRuntimeAdapter {
    fn engine_available(&self, runtime: openless_core::LocalAsrRuntime) -> bool {
        match runtime {
            openless_core::LocalAsrRuntime::Generic => false,
            openless_core::LocalAsrRuntime::Foundry => cfg!(target_os = "windows"),
            openless_core::LocalAsrRuntime::SherpaOnnx => cfg!(local_asr_sherpa),
        }
    }

    fn supports_model(&self, target: &openless_core::LocalAsrTarget) -> bool {
        self.engine_available(target.runtime)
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
            let _ = (target, source, progress);
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Foundry is only available on Windows",
                ))
            })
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
        #[cfg(local_asr_sherpa)]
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
        #[cfg(local_asr_sherpa)]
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
        #[cfg(local_asr_sherpa)]
        {
            match target.runtime {
                openless_core::LocalAsrRuntime::SherpaOnnx => {
                    let sherpa = Arc::clone(&self.native.sherpa);
                    Box::pin(test_sherpa_model(target, model_dir, provider_type, sherpa))
                }
                openless_core::LocalAsrRuntime::Foundry => {
                    {
                        let _ = (target, model_dir, provider_type);
                        Box::pin(async {
                            Err(BackendError::new(
                                BackendErrorCode::Unsupported,
                                "Foundry Local Whisper is not available on this platform",
                            ))
                        })
                    }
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
        #[cfg(not(local_asr_sherpa))]
        {
            let _ = (target, model_dir, provider_type);
            Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "native local ASR is not available on this platform",
                ))
            })
        }
    }

    fn invalidate_route(&self, runtime: openless_core::LocalAsrRuntime) {
        if runtime == openless_core::LocalAsrRuntime::Foundry {
            self.native.foundry.invalidate_route();
        }
    }

    #[cfg(local_asr_sherpa)]
    fn invalidate_scheduled_release(&self, runtime: openless_core::LocalAsrRuntime) {
        match runtime {
            openless_core::LocalAsrRuntime::Foundry => &self.native.foundry_generation,
            openless_core::LocalAsrRuntime::SherpaOnnx => &self.native.sherpa_generation,
            openless_core::LocalAsrRuntime::Generic => return,
        }
        .fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(local_asr_sherpa)]
const LOCAL_ASR_TEST_WAV: &[u8] = include_bytes!("../../shared/local-asr/local-asr-test.wav");

#[cfg(local_asr_sherpa)]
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

impl TauriLocalAsrRuntimeAdapter {
    fn preload_for_lease(
        &self,
        target: openless_core::LocalAsrTarget,
        model_dir: PathBuf,
        provider_type: String,
        _activation_generation: Option<u64>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        #[cfg(local_asr_sherpa)]
        let foundry = Arc::clone(&self.native.foundry);
        #[cfg(local_asr_sherpa)]
        let sherpa = Arc::clone(&self.native.sherpa);
        Box::pin(async move {
            if target.runtime != openless_core::LocalAsrRuntime::Generic {
                // On Windows prepare already finished loading; the unified preload phase only
                // verifies the receipt. preload can also be called standalone, so the really
                // loaded alias must be checked — never fake success, and never overturn a
                // successful prepare with Unsupported like the old implementation did.
                #[cfg(local_asr_sherpa)]
                {
                    let ready = match target.runtime {
                        // Foundry is Windows-only; nothing is ever loaded for it elsewhere.
                        openless_core::LocalAsrRuntime::Foundry => {
                            let _ = &foundry;
                            false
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
                #[cfg(not(local_asr_sherpa))]
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "Foundry and Sherpa are not available on this platform",
                    ));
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

#[derive(Clone)]
struct TauriSelectionTarget {
    target: crate::selection::SelectionInsertionTarget,
    preview: bool,
}

struct TauriPlatformApi {
    app: AppHandleSlot,
    hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
    backend: BackendSlot,
}

impl TauriPlatformApi {
    fn new(
        app: AppHandleSlot,
        hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
        backend: BackendSlot,
    ) -> Self {
        Self { app, hotkey_status, backend }
    }

    fn app_handle(&self) -> Result<AppHandle, BackendError> {
        self.app.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Tauri app handle is not available",
            )
        })
    }
}

fn map_permission_state(
    status: crate::permissions::PermissionStatus,
) -> openless_core::PermissionState {
    match status {
        crate::permissions::PermissionStatus::Granted => openless_core::PermissionState::Granted,
        crate::permissions::PermissionStatus::Denied => openless_core::PermissionState::Denied,
        crate::permissions::PermissionStatus::NotDetermined => {
            openless_core::PermissionState::Unknown
        }
        crate::permissions::PermissionStatus::Restricted => {
            openless_core::PermissionState::Restricted
        }
        crate::permissions::PermissionStatus::NotApplicable => {
            openless_core::PermissionState::Unsupported
        }
        crate::permissions::PermissionStatus::NoDevice => openless_core::PermissionState::NoDevice,
    }
}

impl openless_core::PlatformApi for TauriPlatformApi {
    fn capabilities(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PlatformCapabilities, BackendError>> {
        let capabilities = self.backend.lock().as_ref()
            .and_then(std::sync::Weak::upgrade)
            .map(|backend| backend.platform_capabilities().clone())
            .unwrap_or_else(crate::build_identity::platform_capabilities);
        Box::pin(async move { Ok(capabilities) })
    }

    fn microphone_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<openless_core::MicrophoneDevice>, BackendError>> {
        Box::pin(async move {
            {
                Ok(Vec::new())
            }
        })
    }

    fn microphone_permission(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        Box::pin(async {
            Ok(openless_core::PermissionSnapshot {
                microphone: map_permission_state(crate::permissions::check_microphone()),
                accessibility: map_permission_state(crate::permissions::check_accessibility()),
            })
        })
    }

    fn accessibility_permission(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        // Windows microphone checks open a temporary native input stream. The UI queries
        // both permissions concurrently, so querying the microphone here would open a
        // second stream solely to discard its result in check_accessibility_permission.
        Box::pin(async {
            Ok(openless_core::PermissionSnapshot {
                microphone: openless_core::PermissionState::Unknown,
                accessibility: map_permission_state(crate::permissions::check_accessibility()),
            })
        })
    }

    fn request_microphone_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let app = self.app_handle();
        Box::pin(async move {
            let app = app?;
            let _ = crate::request_microphone_from_foreground(&app);
            Ok(())
        })
    }

    fn request_accessibility_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            let _ = crate::permissions::request_accessibility();
            Ok(())
        })
    }

    fn hotkey_status(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::HotkeyStatus, BackendError>> {
        {
            Box::pin(async {
                Ok(openless_core::HotkeyStatus {
                    adapter: crate::types::HotkeyAdapterKind::Unavailable,
                    state: crate::types::HotkeyStatusState::Failed,
                    message: Some("移动端不支持全局热键".into()),
                    last_error: Some(crate::types::HotkeyInstallError {
                        code: "unavailable".into(),
                        message: "Global hotkeys are not available on mobile".into(),
                    }),
                })
            })
        }
    }
}

#[cfg(local_asr_sherpa)]
struct TauriNativeTranscriptionEngine {
    dependencies: NativeAsrDependencies,
    model_store: Option<Arc<openless_core::ModelStore>>,
    #[cfg(local_asr_sherpa)]
    backend: BackendSlot,
}

#[cfg(local_asr_sherpa)]
impl TauriNativeTranscriptionEngine {
    fn new(
        dependencies: NativeAsrDependencies,
        model_store: Option<Arc<openless_core::ModelStore>>,
        _backend: BackendSlot,
    ) -> Self {
        Self {
            dependencies,
            model_store,
            #[cfg(local_asr_sherpa)]
            backend: _backend,
        }
    }
}

#[cfg(local_asr_sherpa)]
#[derive(Clone)]
enum TauriNativeTranscriptionSessionKind {
    #[cfg(local_asr_sherpa)]
    Foundry {
        provider: Arc<crate::asr::local::FoundryLocalWhisperAsr>,
        runtime: Arc<crate::asr::local::FoundryLocalRuntime>,
    },
    #[cfg(local_asr_sherpa)]
    Sherpa {
        provider: Arc<crate::asr::local::SherpaOnnxAsr>,
        runtime: Arc<crate::asr::local::SherpaOnnxRuntime>,
    },
}

#[cfg(local_asr_sherpa)]
#[derive(Clone)]
struct TauriNativeTranscriptionSession {
    kind: TauriNativeTranscriptionSessionKind,
    asr_call_label: openless_core::AsrCallLabel,
    #[cfg(local_asr_sherpa)]
    backend: BackendSlot,
    #[cfg(local_asr_sherpa)]
    session_id: SessionId,
    #[cfg(local_asr_sherpa)]
    generation: u64,
    #[cfg(local_asr_sherpa)]
    current_generation: Arc<AtomicU64>,
    keep_loaded_secs: u32,
    released: Arc<AtomicBool>,
}

#[cfg(local_asr_sherpa)]
enum NativeStartReleaseRuntime {
    Foundry(Arc<crate::asr::local::FoundryLocalRuntime>),
    Sherpa(Arc<crate::asr::local::SherpaOnnxRuntime>),
}

#[cfg(local_asr_sherpa)]
struct NativeStartReleaseGuard {
    runtime: NativeStartReleaseRuntime,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    armed: bool,
}

#[cfg(local_asr_sherpa)]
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

#[cfg(local_asr_sherpa)]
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

#[cfg(local_asr_sherpa)]
impl TranscriptionEngine for TauriNativeTranscriptionEngine {
    fn start(
        &self,
        _session_id: SessionId,
        context: Arc<DictationContext>,
        partials: Arc<dyn TextStreamSink>,
    ) -> BoxFuture<'static, Result<Arc<dyn TranscriptionSession>, BackendError>> {
        // The two Windows runtimes count generations independently; switching to Sherpa must not
        // permanently invalidate Foundry's release. Settings-page prepare/release also shares
        // these generations: an old session must not unload a newly enabled model.
        #[cfg(local_asr_sherpa)]
        let current_generation = Arc::clone(
            if context.asr.provider_type == openless_core::LocalAsrRuntime::Foundry.provider_id() {
                &self.dependencies.foundry_generation
            } else {
                &self.dependencies.sherpa_generation
            },
        );
        let keep_loaded_secs = context.asr.keep_loaded_secs.unwrap_or(0);

        #[cfg(local_asr_sherpa)]
        let foundry = Arc::clone(&self.dependencies.foundry);
        #[cfg(local_asr_sherpa)]
        let backend = Arc::clone(&self.backend);
        #[cfg(local_asr_sherpa)]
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
            #[cfg(local_asr_sherpa)]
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
                        TauriNativeTranscriptionSessionKind::Foundry {
                            // Foundry is never registered off Windows (see backend_dependencies);
                            // the non-Windows constructor only keeps this branch compiling there.
                            provider: Arc::new(crate::asr::local::FoundryLocalWhisperAsr::new(
                                model.clone(),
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
                        TauriNativeTranscriptionSessionKind::Sherpa {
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

            #[cfg(local_asr_sherpa)]
            let _ = partials;

            let asr_call_label =
                openless_core::AsrCallLabel::new(context.asr.provider_type.clone(), label_model);

            let session = Arc::new(TauriNativeTranscriptionSession {
                kind,
                asr_call_label,
                #[cfg(local_asr_sherpa)]
                backend,
                #[cfg(local_asr_sherpa)]
                session_id: _session_id,
                #[cfg(local_asr_sherpa)]
                generation,
                #[cfg(local_asr_sherpa)]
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

#[cfg(local_asr_sherpa)]
impl CoreAudioConsumer for TauriNativeTranscriptionSession {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        match &self.kind {
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Foundry { provider, .. } => {
                LegacyAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Sherpa { provider, .. } => {
                LegacyAudioConsumer::consume_pcm_chunk(provider.as_ref(), pcm);
            }
        }
    }
}

#[cfg(local_asr_sherpa)]
impl TranscriptionSession for TauriNativeTranscriptionSession {
    fn asr_call_label(&self) -> Option<openless_core::AsrCallLabel> {
        Some(self.asr_call_label.clone())
    }

    fn finish(&self) -> BoxFuture<'static, Result<TranscriptOutput, BackendError>> {
        #[cfg(local_asr_sherpa)]
        use crate::asr::local::foundry_runtime as foundry;

        let session = self.clone();
        let kind = self.kind.clone();
        Box::pin(async move {
            #[cfg(local_asr_sherpa)]
            let mut recovery = None;
            // Don't arrange the release before each branch's `?`: all results flow through this
            // one point. cancel and finish may run concurrently; `released` guarantees resource
            // teardown is arranged only once, and an old generation can't clear a new session.
            let result = async {
            let output = match kind {
                #[cfg(local_asr_sherpa)]
                TauriNativeTranscriptionSessionKind::Foundry { provider, .. } => {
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
                            let message = "Foundry is only available on Windows";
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
                #[cfg(local_asr_sherpa)]
                TauriNativeTranscriptionSessionKind::Sherpa { provider, .. } => {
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
            #[cfg(local_asr_sherpa)]
            session.release_native(result.is_err(), recovery);
            result
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            session.cancel_native();
            #[cfg(local_asr_sherpa)]
            session.release_native(true, None);
            Ok(())
        })
    }
}

#[cfg(local_asr_sherpa)]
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

#[cfg(local_asr_sherpa)]
impl TauriNativeTranscriptionSession {
    fn cancel_native(&self) {
        match &self.kind {
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Foundry { provider, .. } => provider.cancel(),
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Sherpa { provider, .. } => provider.cancel(),
        }
    }

    fn release_native(
        &self,
        discard: bool,
        #[cfg(local_asr_sherpa)] recovery: Option<
            crate::asr::local::foundry_runtime::FoundryPrimaryRecoveryToken,
        >,
    ) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        match &self.kind {
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Foundry { runtime, .. } => {
                schedule_foundry_release(
                    Arc::clone(runtime),
                    recovery,
                    self.keep_loaded_secs,
                    self.generation,
                    Arc::clone(&self.current_generation),
                );
            }
            #[cfg(local_asr_sherpa)]
            TauriNativeTranscriptionSessionKind::Sherpa { runtime, .. } => {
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

#[cfg(any(local_asr_sherpa, test))]
fn local_asr_release_delay(keep_loaded_secs: u32) -> Option<std::time::Duration> {
    (keep_loaded_secs != openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS)
        .then(|| std::time::Duration::from_secs(keep_loaded_secs as u64))
}

#[cfg(local_asr_sherpa)]
fn schedule_foundry_release(
    runtime: Arc<crate::asr::local::FoundryLocalRuntime>,
    recovery: Option<crate::asr::local::foundry_runtime::FoundryPrimaryRecoveryToken>,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
) {
    // Foundry only runs on Windows; elsewhere there is never a loaded Foundry model to release.
    let _ = (
        runtime,
        recovery,
        keep_loaded_secs,
        generation,
        current_generation,
    );
}

#[cfg(local_asr_sherpa)]
fn schedule_sherpa_release(
    runtime: Arc<crate::asr::local::SherpaOnnxRuntime>,
    keep_loaded_secs: u32,
    generation: u64,
    current_generation: Arc<AtomicU64>,
) {
    let Some(delay) = local_asr_release_delay(keep_loaded_secs) else {
        return;
    };
    tauri::async_runtime::spawn(async move {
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

#[cfg(local_asr_sherpa)]
fn map_native_asr_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::Provider,
        format!("native ASR provider failed: {error}"),
    )
}

pub(crate) struct TauriAudioRecorder {
    app: AppHandleSlot,
    backend: BackendSlot,
    warm_hub: Arc<WarmCaptureHub>,
}

struct AudioConsumerBridge {
    inner: Arc<dyn CoreAudioConsumer>,
}

impl LegacyAudioConsumer for AudioConsumerBridge {
    fn consume_pcm_chunk(&self, pcm: &[u8]) {
        self.inner.consume_pcm_chunk(pcm);
    }
}

enum TauriStagedCapture {
    Cold(StagedRecorder),
    Warm(WarmStagedRecorder),
}

impl TauriStagedCapture {
    fn is_cold(&self) -> bool {
        matches!(self, Self::Cold(_))
    }
}

fn release_cold_capture_and_resume(warm_hub: &WarmCaptureHub) {
    warm_hub.end_cold_capture();
    warm_hub.resume_after_cold_capture();
}

struct ColdCaptureReservation {
    warm_hub: Arc<WarmCaptureHub>,
    resume_warm_hub: bool,
    active: bool,
}

impl ColdCaptureReservation {
    fn new(warm_hub: Arc<WarmCaptureHub>, resume_warm_hub: bool) -> Self {
        Self {
            warm_hub,
            resume_warm_hub,
            active: true,
        }
    }

    fn release(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.warm_hub.end_cold_capture();
        if self.resume_warm_hub {
            self.warm_hub.resume_after_cold_capture();
        }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for ColdCaptureReservation {
    fn drop(&mut self) {
        self.release();
    }
}

enum TauriCommittedCapture {
    Cold {
        recorder: Recorder,
        runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
        archive_active: bool,
        reconfigure_voice_activation: bool,
    },
    Warm {
        capture: WarmActiveCapture,
        runtime_errors: std::sync::mpsc::Receiver<RecorderError>,
        archive_active: bool,
    },
}

impl TauriStagedCapture {
    fn commit(
        self,
        consumer: Arc<dyn LegacyAudioConsumer>,
        level_handler: Arc<dyn Fn(f32) + Send + Sync>,
        archives: crate::recorder::ArchiveTargets,
        processing: openless_core::AudioProcessingConfig,
    ) -> Result<TauriCommittedCapture, RecorderError> {
        match self {
            Self::Cold(staged) => {
                let (recorder, runtime_errors, archive_active) =
                    staged.commit(consumer, level_handler, archives)?;
                Ok(TauriCommittedCapture::Cold {
                    recorder,
                    runtime_errors,
                    archive_active,
                    reconfigure_voice_activation: false,
                })
            }
            Self::Warm(staged) => {
                let fallback_device = staged.fallback_device_name();
                let fallback_hub = staged.capture_hub();
                let fallback_consumer = Arc::clone(&consumer);
                let fallback_level_handler = Arc::clone(&level_handler);
                let fallback_archives = archives.clone();
                match staged.commit(consumer, level_handler, archives) {
                    Ok((capture, runtime_errors, archive_active)) => {
                        Ok(TauriCommittedCapture::Warm {
                            capture,
                            runtime_errors,
                            archive_active,
                        })
                    }
                    Err(error)
                        if matches!(
                            &error,
                            RecorderError::EngineFailed(message)
                                if message == "warm provisional capture was not armed"
                        ) =>
                    {
                        let finish_consumer = fallback_hub.activation_consumer_for_capture();
                        fallback_hub.begin_cold_capture_and_suspend()?;
                        let cold = match Recorder::start_staged_with_processing(
                            fallback_device,
                            STAGED_CAPTURE_MAX_BYTES,
                            processing,
                        ) {
                            Ok(cold) => cold,
                            Err(error) => {
                                release_cold_capture_and_resume(&fallback_hub);
                                return Err(error);
                            }
                        };
                        let (recorder, runtime_errors, archive_active) = match cold.commit(
                            finish_consumer
                                .map(|finish| {
                                    AudioConsumerFanout::new(vec![
                                        Arc::clone(&fallback_consumer),
                                        finish,
                                    ])
                                        as Arc<dyn LegacyAudioConsumer>
                                })
                                .unwrap_or(fallback_consumer),
                            fallback_level_handler,
                            fallback_archives,
                        ) {
                            Ok(committed) => committed,
                            Err(error) => {
                                release_cold_capture_and_resume(&fallback_hub);
                                return Err(error);
                            }
                        };
                        Ok(TauriCommittedCapture::Cold {
                            recorder,
                            runtime_errors,
                            archive_active,
                            reconfigure_voice_activation: true,
                        })
                    }
                    Err(error) => Err(error),
                }
            }
        }
    }

    fn discard(self) -> Result<(), RecorderError> {
        match self {
            Self::Cold(staged) => staged.discard(),
            Self::Warm(staged) => staged.discard(),
        }
    }
}

struct TauriPendingAudioCapture {
    app: AppHandleSlot,
    backend: BackendSlot,
    warm_hub: Arc<WarmCaptureHub>,
    staged: Option<TauriStagedCapture>,
    cold_capture_reservation: Option<ColdCaptureReservation>,
}

struct TauriActiveRecording {
    reference_lease: Option<crate::dictation_references::RecordingLease>,
    recorder: Option<Recorder>,
    warm_capture: Option<WarmActiveCapture>,
    cold_capture_hub: Option<Arc<WarmCaptureHub>>,
    resume_warm_hub: Option<Arc<WarmCaptureHub>>,
    backend: BackendSlot,
    reconfigure_voice_activation: bool,
    archive: Option<Arc<TauriRecordingArchive>>,
    _mute: Option<crate::audio_mute::AudioMuteGuard>,
}

impl PendingAudioCapture for TauriPendingAudioCapture {
    fn commit(
        self: Box<Self>,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn CoreAudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let TauriPendingAudioCapture {
            app,
            backend,
            warm_hub,
            staged,
            cold_capture_reservation,
        } = *self;
        let Some(staged) = staged else {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "provisional Tauri recorder was already consumed",
                ))
            });
        };
        let cold_capture = staged.is_cold();
        let has_cold_capture_reservation = cold_capture_reservation.is_some();
        Box::pin(async move {
            let permanent_archive = matches!(
                context.output_target,
                openless_core::DictationOutputTarget::QuickNote
                    | openless_core::DictationOutputTarget::Undecided
            );
            let archive_path = context
                .recording
                .archive_enabled
                .then(|| {
                    if permanent_archive {
                        crate::persistence::quick_note_recording_path_for_session(
                            &session_id.to_string(),
                        )
                    } else {
                        crate::persistence::recording_path_for_session(&session_id.to_string())
                    }
                })
                .transpose();
            let recording_plan = context.recording.clone();
            let fault_progress = Arc::clone(&progress);
            let warm_hub_for_join = Arc::clone(&warm_hub);
            let backend_for_recording = Arc::clone(&backend);
            let joined = tauri::async_runtime::spawn_blocking(move || {
                let reference_lease = backend_for_recording.lock().as_ref().and_then(std::sync::Weak::upgrade)
                    .filter(|_| matches!(context.output_target, openless_core::DictationOutputTarget::ForegroundApp | openless_core::DictationOutputTarget::Undecided))
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let mut cold_capture_reservation = cold_capture_reservation;
                let archive_path = archive_path
                    .map_err(|error| {
                        log::warn!("[recordings] archive unavailable; capture continues: {error}")
                    })
                    .ok()
                    .flatten();
                let archive_lease = archive_path
                    .as_deref()
                    .map(crate::persistence::acquire_recording_archive_lease);
                let archives = crate::recorder::ArchiveTargets {
                    processed: archive_path.clone(),
                    raw: (recording_plan.archive_raw && archive_path.is_some())
                        .then(|| {
                            archive_path
                                .as_ref()
                                .map(|path| path.with_extension("raw.wav"))
                        })
                        .flatten(),
                    write_processed: recording_plan.archive_processed,
                };
                let archive_status_slot: Arc<Mutex<Option<crate::recorder::WavArchiveStatus>>> =
                    Arc::new(Mutex::new(None));
                let status_for_levels = Arc::clone(&archive_status_slot);
                let fault_reported = AtomicBool::new(false);
                let archive_fault_backend = Arc::clone(&backend_for_recording);
                let started_at = Instant::now();
                let level_progress = Arc::clone(&progress);
                let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
                    let archive_error = status_for_levels
                        .lock()
                        .as_ref()
                        .and_then(|status| status.error());
                    if let Some(error) = archive_error {
                        if !fault_reported.swap(true, Ordering::AcqRel) {
                            publish_archive_recording_fault(
                                &archive_fault_backend,
                                session_id,
                                &level_progress,
                                error,
                            );
                        }
                    }
                    let _ = level_progress
                        .publish_level(started_at.elapsed().as_millis() as u64, level);
                });
                let consumer: Arc<dyn LegacyAudioConsumer> =
                    Arc::new(AudioConsumerBridge { inner: consumer });
                let mute = recording_plan
                    .mute_during_recording
                    .then(crate::audio_mute::AudioMuteGuard::activate)
                    .and_then(|result| {
                        result
                            .map_err(|error| {
                                log::warn!(
                                    "[audio-mute] failed to mute output; capture continues: {error}"
                                )
                            })
                            .ok()
                    });
                let committed = {
                    let commit = || {
                        staged
                            .commit(
                                consumer,
                                level_handler,
                                archives.clone(),
                                recording_plan.audio_processing,
                            )
                            .map_err(map_recorder_error)
                    };
                    {
                        commit()
                    }
                };
                let committed = match committed {
                    Ok(committed) => committed,
                    Err(error) => {
                        drop(mute);
                        if let Some(reservation) = cold_capture_reservation.as_mut() {
                            reservation.release();
                        }
                        return Err(error);
                    }
                };
                let (
                    recorder,
                    warm_capture,
                    cold_capture_hub,
                    runtime_errors,
                    archive_active,
                    resume_warm_hub,
                    reconfigure_voice_activation,
                ) = match committed {
                    TauriCommittedCapture::Cold {
                        recorder,
                        runtime_errors,
                        archive_active,
                        reconfigure_voice_activation,
                    } => (
                        Some(recorder),
                        None,
                        Some(Arc::clone(&warm_hub)),
                        Some(runtime_errors),
                        archive_active,
                        Some(Arc::clone(&warm_hub)),
                        reconfigure_voice_activation,
                    ),
                    TauriCommittedCapture::Warm {
                        capture,
                        runtime_errors,
                        archive_active,
                    } => (
                        None,
                        Some(capture),
                        None,
                        Some(runtime_errors),
                        archive_active,
                        None,
                        false,
                    ),
                };
                let archive_status = recorder
                    .as_ref()
                    .and_then(Recorder::archive_status)
                    .or_else(|| {
                        warm_capture
                            .as_ref()
                            .and_then(WarmActiveCapture::archive_status)
                    });
                *archive_status_slot.lock() = archive_status.clone();
                if recording_plan.archive_required && !archive_active {
                    if let Some(recorder) = recorder {
                        recorder.stop();
                    }
                    if let Some(capture) = warm_capture {
                        capture.stop();
                    }
                    if let Some(reservation) = cold_capture_reservation.as_mut() {
                        reservation.release();
                    } else if let Some(cold_capture_hub) = cold_capture_hub.as_ref() {
                        cold_capture_hub.end_cold_capture();
                        if let Some(warm_hub) = resume_warm_hub.as_ref() {
                            warm_hub.resume_after_cold_capture();
                        }
                    }
                    if let Some(path) = &archive_path {
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "速记录音文件无法创建，已阻止开始录音以避免丢失内容",
                    ));
                }
                if let Some(reservation) = cold_capture_reservation.as_mut() {
                    reservation.disarm();
                }
                if recording_plan.archive_enabled {
                    let retention_days = recording_plan.retention_days;
                    let max_entries = recording_plan.max_entries;
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Err(error) =
                            crate::persistence::prune_recordings(retention_days, max_entries)
                        {
                            log::warn!("[recordings] prune after promoted capture failed: {error:#}");
                        }
                    });
                }
                let recording = Box::new(TauriActiveRecording {
                    reference_lease,
                    recorder,
                    warm_capture,
                    cold_capture_hub,
                    resume_warm_hub,
                    backend: Arc::clone(&backend_for_recording),
                    reconfigure_voice_activation,
                    archive: archive_path.zip(archive_lease).map(|(path, lease)| {
                        Arc::new(TauriRecordingArchive::new(
                            path,
                            archive_active,
                            archive_status,
                            lease,
                        ))
                    }),
                    _mute: mute,
                }) as Box<dyn ActiveRecording>;
                Ok((recording, runtime_errors))
            });
            let (recording, runtime_errors) = match joined.await {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => return Err(error),
                Err(error) => {
                    if cold_capture && !has_cold_capture_reservation {
                        release_cold_capture_and_resume(&warm_hub_for_join);
                    }
                    return Err(BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join promoted Tauri recorder task: {error}"),
                    ));
                }
            };
            if let Some(runtime_errors) = runtime_errors {
                tauri::async_runtime::spawn(async move {
                    let runtime_error =
                        tauri::async_runtime::spawn_blocking(move || runtime_errors.recv()).await;
                    let Ok(Ok(runtime_error)) = runtime_error else {
                        return;
                    };
                    let error = map_recorder_error(runtime_error);
                    let _ =
                        fault_progress.publish(openless_core::RecordingEvent::Fatal(error.clone()));
                    let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
                    if let Some(backend) = backend {
                        if let Err(report_error) =
                            backend.report_recording_fault(session_id, error).await
                        {
                            if report_error.code != BackendErrorCode::InvalidState {
                                log::warn!(
                                    "[recorder] report promoted runtime fault failed: {report_error}"
                                );
                            }
                        }
                    }
                });
            }
            let _ = app;
            Ok(recording)
        })
    }

    fn discard(self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        let TauriPendingAudioCapture {
            staged,
            cold_capture_reservation,
            ..
        } = *self;
        Box::pin(async move {
            let Some(staged) = staged else {
                if let Some(reservation) = cold_capture_reservation {
                    drop(reservation);
                }
                return Ok(());
            };
            let result = match tauri::async_runtime::spawn_blocking(move || {
                let result = staged.discard().map_err(map_recorder_error);
                if let Some(mut reservation) = cold_capture_reservation {
                    reservation.release();
                }
                result
            })
            .await
            {
                Ok(result) => result,
                Err(error) => Err(BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join provisional Tauri recorder discard task: {error}"),
                )),
            };
            result
        })
    }
}

struct TauriRecordingArchive {
    path: Arc<Mutex<PathBuf>>,
    available: Arc<AtomicBool>,
    status: Option<crate::recorder::WavArchiveStatus>,
    lease: Arc<Mutex<Option<crate::persistence::RecordingArchiveLease>>>,
}

impl TauriRecordingArchive {
    fn new(
        path: PathBuf,
        available: bool,
        status: Option<crate::recorder::WavArchiveStatus>,
        lease: crate::persistence::RecordingArchiveLease,
    ) -> Self {
        Self {
            path: Arc::new(Mutex::new(path)),
            available: Arc::new(AtomicBool::new(available)),
            status,
            lease: Arc::new(Mutex::new(Some(lease))),
        }
    }

    fn invalidate_if_empty(&self) {
        if !self.available.load(Ordering::Acquire) {
            return;
        }
        let empty = self
            .status
            .as_ref()
            .is_some_and(|status| status.written_bytes() == 0);
        if empty {
            let path = self.path.lock().clone();
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("raw.wav"));
            self.available.store(false, Ordering::Release);
            *self.lease.lock() = None;
        }
    }

    fn checked_archive_path(&self) -> Result<PathBuf, BackendError> {
        if let Some(error) = self.write_error() {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                format!("recording archive write failed: {error}"),
            ));
        }
        if !self.available.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Persistence,
                "longRecordingArchiveIncomplete",
            ));
        }
        Ok(self.path.lock().clone())
    }
}

impl RecordingArchive for TauriRecordingArchive {
    fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    fn pcm_byte_len(&self) -> BoxFuture<'static, Result<u64, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            tauri::async_runtime::spawn_blocking(move || {
                let _lease = lease;
                let mut file = std::fs::File::open(&path).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("read dictation archive header: {error}"),
                    )
                })?;
                openless_core::audio::canonical_archive_pcm_len(&mut file)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("join dictation archive header task: {error}"),
                )
            })?
        })
    }

    fn write_error(&self) -> Option<String> {
        self.status.as_ref().and_then(|status| status.error())
    }

    fn read_pcm_range(
        &self,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            tauri::async_runtime::spawn_blocking(move || {
                let _lease = lease;
                let mut file = std::fs::File::open(&path).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("read recording PCM range: {error}"),
                    )
                })?;
                openless_core::audio::read_canonical_archive_pcm_range(&mut file, offset, len)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("join recording PCM range task: {error}"),
                )
            })?
        })
    }

    fn read_pcm(&self) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let checked = self.checked_archive_path();
        Box::pin(async move {
            let path = checked?;
            let lease = crate::persistence::acquire_recording_archive_lease(&path);
            let wav = tokio::fs::read(&path).await.map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("read dictation recording archive: {error}"),
                )
            })?;
            drop(lease);
            openless_core::audio::decode_dictation_wav(&wav).map(ToOwned::to_owned)
        })
    }

    fn discard(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.path.lock().clone();
        let available = Arc::clone(&self.available);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            if !available.load(Ordering::Acquire) {
                *lease.lock() = None;
                return Ok(());
            }
            match tokio::fs::remove_file(&path).await {
                Ok(()) => {
                    available.store(false, Ordering::Release);
                    *lease.lock() = None;
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    available.store(false, Ordering::Release);
                    *lease.lock() = None;
                    Ok(())
                }
                Err(error) => {
                    log::warn!(
                        "[core-adapter] 清理成功口述的归档录音失败 {}: {error}",
                        path.display()
                    );
                    Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("discard dictation recording archive: {error}"),
                    ))
                }
            }
        })
    }

    fn promote_to_quick_note(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = Arc::clone(&self.path);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            let current = path.lock().clone();
            let Some(file_name) = current.file_name().map(|name| name.to_owned()) else {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "quick-note archive has no file name",
                ));
            };
            let target = crate::persistence::quick_note_recordings_root()
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Persistence, error.to_string())
                })?
                .join(file_name);
            if current == target {
                return Ok(());
            }
            let target_lease = crate::persistence::acquire_recording_archive_lease(&target);
            tokio::fs::rename(&current, &target)
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("promote quick-note recording archive: {error}"),
                    )
                })?;
            *path.lock() = target;
            *lease.lock() = Some(target_lease);
            Ok(())
        })
    }

    fn demote_to_ordinary_recording(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = Arc::clone(&self.path);
        let lease = Arc::clone(&self.lease);
        Box::pin(async move {
            let current = path.lock().clone();
            let Some(file_name) = current.file_name().map(|name| name.to_owned()) else {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "recording archive has no file name",
                ));
            };
            let target = crate::persistence::recordings_root()
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Persistence, error.to_string())
                })?
                .join(file_name);
            if current == target {
                return Ok(());
            }
            let target_lease = crate::persistence::acquire_recording_archive_lease(&target);
            tokio::fs::rename(&current, &target)
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("move recording archive to ordinary storage: {error}"),
                    )
                })?;
            *path.lock() = target;
            *lease.lock() = Some(target_lease);
            Ok(())
        })
    }
}

impl ActiveRecording for TauriActiveRecording {
    fn archive(&self) -> Option<Arc<dyn RecordingArchive>> {
        self.archive
            .as_ref()
            .map(|archive| archive.clone() as Arc<dyn RecordingArchive>)
    }

    fn stop(mut self: Box<Self>) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let references = self.reference_lease.take().and_then(|lease| lease.stop());
            use crate::issue1266_debug::{Event, Facts, Kind, Operation, Outcome, Probe};
            let operation = Operation::new(Probe::P5);
            let _scope = operation.scope();
            operation.record(
                Event::Requested,
                Outcome::Observed,
                Facts {
                    kind: Kind::ActiveRecording,
                    ..Facts::default()
                },
            );
            let recorder = self.recorder.take();
            let warm_capture = self.warm_capture.take();
            let archive = self.archive.clone();
            let cold_capture_hub = self.cold_capture_hub.take();
            let resume_warm_hub = self.resume_warm_hub.take();
            let backend = Arc::clone(&self.backend);
            let reconfigure_voice_activation = self.reconfigure_voice_activation;
            if recorder.is_none() && warm_capture.is_none() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Tauri recorder was already stopped",
                ));
            }
            let stop_result = tauri::async_runtime::spawn_blocking(move || {
                operation.mark(Event::Entered);
                if let Some(recorder) = recorder {
                    recorder.stop();
                }
                let has_warm_capture = warm_capture.is_some();
                if let Some(warm_capture) = warm_capture {
                    warm_capture.stop();
                }
                if let Some(archive) = archive {
                    archive.invalidate_if_empty();
                }
                if let Some(cold_capture_hub) = cold_capture_hub {
                    cold_capture_hub.end_cold_capture();
                }
                if !has_warm_capture {
                    if let Some(warm_hub) = resume_warm_hub {
                        warm_hub.resume_after_cold_capture();
                    }
                }
                if let Some(references) = references { references.finish(); }
                operation.record(Event::Returned, Outcome::Returned, Facts::default());
                Ok(())
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join Tauri recorder stop task: {error}"),
                )
            })?;
            operation.mark(Event::AckReceived);
            if reconfigure_voice_activation {
                let backend = {
                    let slot = backend.lock();
                    slot.as_ref().and_then(std::sync::Weak::upgrade)
                };
                if let Some(backend) = backend {
                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = backend.configure_voice_activation().await {
                            log::warn!(
                                "[voice-activation] reconfigure after warm fallback release failed: {error}"
                            );
                        }
                    });
                }
            }
            stop_result
        })
    }
}

/// Archiving and system output muting keep 1.x best-effort semantics: an unwritable directory,
/// no default speaker, or a failed macOS volume script does not mean the input microphone is
/// unusable. Warn on each failure and disable only the failed auxiliary item, letting the later
/// `Recorder::start` report the real capture error; a successful mute guard stays owned by the
/// recording resources.
fn prepare_recording_options<M>(
    archive_path: Result<Option<PathBuf>, impl std::fmt::Display>,
    mute_enabled: bool,
    activate_mute: impl FnOnce() -> Result<M, String>,
) -> (Option<PathBuf>, Option<M>) {
    let archive_path = archive_path
        .map_err(|error| log::warn!("[recordings] archive unavailable; capture continues: {error}"))
        .ok()
        .flatten();
    let mute = mute_enabled.then(activate_mute).and_then(|result| {
        result
            .map_err(|error| {
                log::warn!("[audio-mute] failed to mute output; capture continues: {error}")
            })
            .ok()
    });
    (archive_path, mute)
}

impl TauriAudioRecorder {
    fn arm_capture_after_preview(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        self.warm_hub.end_preview();
        if cfg!(target_os = "windows") && request.low_latency {
            if let Ok(staged) = self.warm_hub.arm(
                request.press_id,
                request.microphone_device_name.clone(),
                request.audio_processing,
            ) {
                log::info!(
                    "[audio-startup] press={} mode=warm_hub arm_done_us={}",
                    request.press_id,
                    request.pressed_at.elapsed().as_micros()
                );
                return Ok(Box::new(TauriPendingAudioCapture {
                    app: Arc::clone(&self.app),
                    backend: Arc::clone(&self.backend),
                    warm_hub: Arc::clone(&self.warm_hub),
                    staged: Some(TauriStagedCapture::Warm(staged)),
                    cold_capture_reservation: None,
                }));
            }
            log::warn!("[recorder] warm capture unavailable; falling back to press-time staging");
        }
        if !request.low_latency {
            self.warm_hub
                .begin_cold_capture_and_suspend()
                .map_err(map_recorder_error)?;
        } else {
            self.warm_hub
                .begin_cold_capture()
                .map_err(map_recorder_error)?;
        }
        let max_buffer_bytes = (request.pre_roll_ms as usize)
            .saturating_mul(32)
            .clamp(64_000, 128_000);
        let staged = match Recorder::start_staged_with_processing(
            request.microphone_device_name,
            max_buffer_bytes,
            request.audio_processing,
        ) {
            Ok(staged) => staged,
            Err(error) => {
                release_cold_capture_and_resume(&self.warm_hub);
                return Err(map_recorder_error(error));
            }
        };
        log::info!(
            "[audio-startup] press={} capture={} mode=cold arm_done_us={}",
            request.press_id,
            staged.capture_id(),
            request.pressed_at.elapsed().as_micros()
        );
        Ok(Box::new(TauriPendingAudioCapture {
            app: Arc::clone(&self.app),
            backend: Arc::clone(&self.backend),
            warm_hub: Arc::clone(&self.warm_hub),
            staged: Some(TauriStagedCapture::Cold(staged)),
            cold_capture_reservation: Some(ColdCaptureReservation::new(
                Arc::clone(&self.warm_hub),
                !request.low_latency,
            )),
        }))
    }
}

impl AudioRecorder for TauriAudioRecorder {
    fn arm_capture(
        &self,
        request: CaptureStartRequest,
    ) -> Result<Box<dyn PendingAudioCapture>, BackendError> {
        {
            let _ = request;
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "provisional native capture is only enabled for desktop",
            ));
        }
    }

    fn start(
        &self,
        session_id: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn CoreAudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let app = Arc::clone(&self.app);
        let backend = Arc::clone(&self.backend);
        let warm_hub = Arc::clone(&self.warm_hub);
        Box::pin(async move {
            warm_hub.begin_cold_capture().map_err(map_recorder_error)?;
            warm_hub.suspend_for_cold_capture();
            let resume_warm_hub = Arc::clone(&warm_hub);
            let permanent_archive = matches!(
                context.output_target,
                openless_core::DictationOutputTarget::QuickNote
                    | openless_core::DictationOutputTarget::Undecided
            );
            // Undecided Android captures use the permanent quick-note spool
            // until the terminal tap/gesture classifies the session.
            let archive_path = context
                .recording
                .archive_enabled
                .then(|| {
                    if permanent_archive {
                        crate::persistence::quick_note_recording_path_for_session(
                            &session_id.to_string(),
                        )
                    } else {
                        crate::persistence::recording_path_for_session(&session_id.to_string())
                    }
                })
                .transpose();
            let microphone = context.recording.microphone_device_name.clone();
            let recording_plan = context.recording.clone();
            let prune_recordings_before_capture = recording_plan.archive_enabled
                && (!recording_plan.archive_required
                    || context.output_target == openless_core::DictationOutputTarget::Undecided);
            let fault_progress = Arc::clone(&progress);
            let worker_resume_warm_hub = Arc::clone(&resume_warm_hub);
            let backend_for_recording = Arc::clone(&backend);
            let joined = tauri::async_runtime::spawn_blocking(move || {
                let (archive_path, mute) = prepare_recording_options(
                    archive_path,
                    recording_plan.mute_during_recording,
                    crate::audio_mute::AudioMuteGuard::activate,
                );
                let archive_lease = archive_path
                    .as_deref()
                    .map(crate::persistence::acquire_recording_archive_lease);
                let archive_status_slot: Arc<Mutex<Option<crate::recorder::WavArchiveStatus>>> =
                    Arc::new(Mutex::new(None));
                let status_for_levels = Arc::clone(&archive_status_slot);
                let fault_reported = AtomicBool::new(false);
                let archive_fault_backend = Arc::clone(&backend_for_recording);
                let started_at = Instant::now();
                let level_progress = Arc::clone(&progress);
                let level_handler: Arc<dyn Fn(f32) + Send + Sync> = Arc::new(move |level| {
                    let archive_error = status_for_levels
                        .lock()
                        .as_ref()
                        .and_then(|status| status.error());
                    if let Some(error) = archive_error {
                        if !fault_reported.swap(true, Ordering::AcqRel) {
                            publish_archive_recording_fault(
                                &archive_fault_backend,
                                session_id,
                                &level_progress,
                                error,
                            );
                        }
                    }
                    let _ = level_progress
                        .publish_level(started_at.elapsed().as_millis() as u64, level);
                });
                let consumer: Arc<dyn LegacyAudioConsumer> =
                    Arc::new(AudioConsumerBridge { inner: consumer });
                let archives = crate::recorder::ArchiveTargets {
                    processed: archive_path.clone(),
                    raw: (recording_plan.archive_raw && archive_path.is_some())
                        .then(|| {
                            archive_path
                                .as_ref()
                                .map(|path| path.with_extension("raw.wav"))
                        })
                        .flatten(),
                    write_processed: recording_plan.archive_processed,
                };
                let reference_lease = backend_for_recording.lock().as_ref().and_then(std::sync::Weak::upgrade)
                    .filter(|_| context.output_target == openless_core::DictationOutputTarget::ForegroundApp)
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let start_result = Recorder::start_with_archive_targets(
                    microphone,
                    consumer,
                    level_handler,
                    archives,
                    recording_plan.audio_processing,
                    None,
                );
                let (recorder, runtime_errors, archive_active) = match start_result {
                    Ok(started) => started,
                    Err(error) => {
                        // Recorder::start may create the WAV before the native
                        // stream fails. No archive handle is returned on this
                        // path, so remove that partial file here.
                        if let Some(path) = &archive_path {
                            let _ = std::fs::remove_file(path);
                        }
                        worker_resume_warm_hub.end_cold_capture();
                        worker_resume_warm_hub.resume_after_cold_capture();
                        return Err(map_recorder_error(error));
                    }
                };
                if recording_plan.archive_required && !archive_active {
                    recorder.stop();
                    if let Some(path) = &archive_path {
                        let _ = std::fs::remove_file(path);
                    }
                    worker_resume_warm_hub.end_cold_capture();
                    worker_resume_warm_hub.resume_after_cold_capture();
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "速记录音文件无法创建，已阻止开始录音以避免丢失内容",
                    ));
                }
                let archive_status = recorder.archive_status();
                *archive_status_slot.lock() = archive_status.clone();
                if prune_recordings_before_capture {
                    if let Err(error) = crate::persistence::prune_recordings(
                        recording_plan.retention_days,
                        recording_plan.max_entries,
                    ) {
                        log::warn!("[recordings] prune after capture failed: {error:#}");
                    }
                }
                let recording = Box::new(TauriActiveRecording {
                    reference_lease,
                    recorder: Some(recorder),
                    warm_capture: None,
                    cold_capture_hub: Some(Arc::clone(&warm_hub)),
                    resume_warm_hub: Some(worker_resume_warm_hub),
                    backend: Arc::clone(&backend_for_recording),
                    reconfigure_voice_activation: true,
                    archive: archive_path.zip(archive_lease).map(|(path, lease)| {
                        Arc::new(TauriRecordingArchive::new(
                            path,
                            archive_active,
                            archive_status,
                            lease,
                        ))
                    }),
                    _mute: mute,
                }) as Box<dyn ActiveRecording>;
                Ok((recording, runtime_errors))
            })
            .await;
            let inner = match joined {
                Ok(inner) => inner,
                Err(error) => {
                    resume_warm_hub.end_cold_capture();
                    resume_warm_hub.resume_after_cold_capture();
                    return Err(BackendError::new(
                        BackendErrorCode::Internal,
                        format!("join Tauri recorder start task: {error}"),
                    ));
                }
            }?;
            let (recording, runtime_errors) = inner;
            tauri::async_runtime::spawn(async move {
                let runtime_error =
                    tauri::async_runtime::spawn_blocking(move || runtime_errors.recv()).await;
                let Ok(Ok(runtime_error)) = runtime_error else {
                    return;
                };
                let error = map_recorder_error(runtime_error);
                let _ = fault_progress.publish(openless_core::RecordingEvent::Fatal(error.clone()));
                let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
                if let Some(backend) = backend {
                    if let Err(report_error) =
                        backend.report_recording_fault(session_id, error).await
                    {
                        if report_error.code != BackendErrorCode::InvalidState {
                            log::warn!("[recorder] report runtime fault failed: {report_error}");
                        }
                    }
                }
            });
            Ok(recording)
        })
    }
}

fn map_recorder_error(error: RecorderError) -> BackendError {
    log::error!("[recorder] capture failed: {error}");
    let code = match error {
        RecorderError::PermissionDenied => BackendErrorCode::PermissionDenied,
        RecorderError::NoInputDevice | RecorderError::EngineFailed(_) => BackendErrorCode::Platform,
    };
    BackendError::new(code, error.user_message())
}

/// Native options belong to the target captured at the recording edge, even
/// when Core defers preparing insertion until the recording stops.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenNativeInsertionParams {
    macos_newline_mode: openless_core::shared_types::MacosNewlineMode,
    windows_insertion_mode: openless_core::shared_types::WindowsInsertionMode,
    windows_sendinput_newline_mode: openless_core::shared_types::WindowsSendInputNewlineMode,
    windows_composition_input: bool,
    insert_at_current_cursor: bool,
    allow_non_tsf_fallback: bool,
    android_insert_strategy: openless_core::shared_types::AndroidInsertStrategy,
    restore_clipboard_after_paste: bool,
    paste_shortcut: openless_core::shared_types::PasteShortcut,
}

impl FrozenNativeInsertionParams {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        cfg!(target_os = "windows")
    }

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
            allow_non_tsf_fallback: preferences.allow_non_tsf_insertion_fallback,
            android_insert_strategy: preferences.android_insert_strategy,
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
            allow_non_tsf_fallback: context.insertion.allow_non_tsf_fallback,
            android_insert_strategy: context.insertion.android_insert_strategy,
            restore_clipboard_after_paste: context.insertion.restore_clipboard_after_paste,
            paste_shortcut: context.insertion.paste_shortcut,
        }
    }
}

#[derive(Clone)]
pub(crate) struct TauriTextInserter {
    app: AppHandleSlot,
    backend: BackendSlot,
    insertion_target: Option<crate::selection::SelectionInsertionTarget>,
    frozen_params: Option<FrozenNativeInsertionParams>,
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

    pub(crate) fn snapshot(&self, id: u64) -> Option<crate::vocab_card_placement::AnchorSnapshot> {
        self.anchors.lock().get(id)
    }

    pub(crate) fn retain(&self, ids: &[u64]) {
        self.anchors.lock().retain(ids);
    }
}

struct TauriEditObservationAdapter {
    app: AppHandleSlot,
    watcher: Mutex<Option<crate::host_document::EditWatcher>>,
}

impl EditObservationAdapter for TauriEditObservationAdapter {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        let app = self.app.lock().clone();
        let state = app
            .as_ref()
            .and_then(|app| app.try_state::<VocabPlacementState>());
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
                    if let Some(state) = app.try_state::<VocabPlacementState>() {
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
                    if let Some(state) = app.try_state::<VocabPlacementState>() {
                        state.anchors.lock().invalidate(id);
                    }
                }
            },
        );
        Ok(())
    }

    fn disarm(&self) {
        if let Some(app) = self.app.lock().as_ref() {
            if let Some(state) = app.try_state::<VocabPlacementState>() {
                state.anchors.lock().stop();
            }
        }
        *self.watcher.lock() = None;
    }
}

impl TauriTextInserter {
    fn new(app: AppHandleSlot, backend: BackendSlot) -> Self {
        Self {
            app,
            backend,
            insertion_target: None,
            frozen_params: None,
        }
    }

    fn native_params(&self, context: &DictationContext) -> FrozenNativeInsertionParams {
        self.frozen_params
            .clone()
            .unwrap_or_else(|| FrozenNativeInsertionParams::from_context(context))
    }
}

#[cfg(test)]
mod frozen_native_insertion_tests {
    use super::*;
    use openless_core::shared_types::{
        AndroidInsertStrategy, MacosNewlineMode, PasteShortcut, WindowsInsertionMode,
        WindowsSendInputNewlineMode,
    };

    #[test]
    fn cleanup_retention_covers_all_native_insertion_modes() {
        for mode in [
            WindowsInsertionMode::Tsf,
            WindowsInsertionMode::SendInput,
            WindowsInsertionMode::Paste,
        ] {
            let mut context = DictationContext::default();
            context.insertion.windows_insertion_mode = mode;
            let params = FrozenNativeInsertionParams::from_context(&context);
            let expected = cfg!(target_os = "windows");
            assert_eq!(params.retains_cleanup_on_terminal_error(), expected, "{mode:?}");
            {
                let mut inserter = TauriTextInserter::new(app_handle_slot(), backend_slot());
                inserter.insertion_target = Some(Default::default());
                let session = tauri::async_runtime::block_on(
                    inserter.begin(SessionId::new(), Arc::new(context)),
                ).unwrap();
                assert_eq!(session.retains_cleanup_on_terminal_error(), expected, "{mode:?}");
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
                    ..openless_core::UserPreferences::default_for_profile(
                        &crate::build_identity::platform_profile(),
                    )
                };
                let mut inserter = TauriTextInserter::new(app_handle_slot(), backend_slot());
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
                    !cfg!(target_os = "windows") || mode == WindowsInsertionMode::SendInput,
                );
                assert_eq!(
                    policy.composition_input,
                    cfg!(target_os = "windows") && composition && mode == WindowsInsertionMode::Tsf,
                );
                inserter.frozen_params = None;
                let uncaptured = inserter.resolve_session_policy(&changed, None);
                assert_eq!(
                    uncaptured.allow_streaming,
                    !cfg!(target_os = "windows")
                        || changed.windows_insertion_mode == WindowsInsertionMode::SendInput,
                );
                assert_eq!(
                    uncaptured.composition_input,
                    cfg!(target_os = "windows") && changed.windows_composition_input
                        && changed.windows_insertion_mode == WindowsInsertionMode::Tsf,
                );
            }
        }
    }

    #[test]
    fn deferred_native_options_keep_the_capture_snapshot_and_original_terminal() {
        let captured = crate::types::UserPreferences {
            macos_newline_mode: MacosNewlineMode::Auto,
            windows_insertion_mode: WindowsInsertionMode::Tsf,
            windows_sendinput_newline_mode: WindowsSendInputNewlineMode::ShiftEnter,
            windows_composition_input: true,
            allow_non_tsf_insertion_fallback: false,
            android_insert_strategy: AndroidInsertStrategy::Ime,
            restore_clipboard_after_paste: false,
            paste_shortcut: PasteShortcut::ShiftInsert,
            ..openless_core::UserPreferences::default_for_profile(
                &crate::build_identity::platform_profile(),
            )
        };
        let frozen = FrozenNativeInsertionParams::from_preferences(
            &captured, Some("Terminal (com.apple.Terminal)"),
        );
        let mut inserter = TauriTextInserter::new(app_handle_slot(), backend_slot());
        inserter.frozen_params = Some(frozen.clone());
        let mut later = DictationContext::default();
        later.insertion.macos_newline_mode = MacosNewlineMode::ShiftReturn;
        later.insertion.windows_insertion_mode = WindowsInsertionMode::Paste;
        later.insertion.windows_sendinput_newline_mode = WindowsSendInputNewlineMode::CrLf;
        later.insertion.composition_input = false;
        later.insertion.allow_non_tsf_fallback = true;
        later.insertion.android_insert_strategy = AndroidInsertStrategy::Accessibility;
        later.insertion.restore_clipboard_after_paste = true;
        later.insertion.paste_shortcut = PasteShortcut::CtrlV;
        let deferred = inserter.native_params(&later);
        assert_eq!(deferred, frozen);
        assert_eq!(deferred.macos_newline_mode, MacosNewlineMode::LineFeed);
        inserter.frozen_params = None;
        let uncaptured = inserter.native_params(&later);
        assert_eq!(uncaptured, FrozenNativeInsertionParams::from_context(&later));
        assert_ne!(uncaptured, frozen);
    }
}

/// Switch ABC only for actual streaming input. A TIS failure is a platform capability
/// downgrade and must not block a one-shot paste that doesn't need TIS; Core reads the
/// supports_streaming receipt and keeps exclusive control of the reconciliation policy.
#[cfg(test)]
async fn prepare_streaming_input_source<T: Default, E: std::fmt::Display, F>(
    streaming: bool,
    switch: impl FnOnce() -> F,
) -> (T, bool)
where
    F: std::future::Future<Output = Result<T, E>>,
{
    if !streaming {
        return (T::default(), false);
    }
    match switch().await {
        Ok(previous) => (previous, true),
        Err(error) => {
            log::warn!(
                "[core-adapter] ASCII input source unavailable; use one-shot insertion: {error}"
            );
            (T::default(), false)
        }
    }
}

impl TauriTextInserter {
    fn capture_bound_target(
        &self,
        session_id: Option<SessionId>,
        preferences: Option<&crate::types::UserPreferences>,
    ) -> Option<CapturedTextTarget> {
        let insertion_target = crate::selection::capture_selection_insertion_target();
        let front_app = crate::selection::front_app_for_target(&insertion_target);
        let freeze = |prefs: &crate::types::UserPreferences| {
            FrozenNativeInsertionParams::from_preferences(prefs, front_app.as_deref())
        };
        let frozen = preferences.map(freeze).or_else(|| {
            self.backend.lock().as_ref().and_then(std::sync::Weak::upgrade)
                .map(|backend| freeze(&backend.get_preferences()))
        });
        if crate::selection::selection_insertion_target_is_captured(&insertion_target) {
            if let Some(id) = session_id { crate::dictation_references::bind_target(id); }
        }
        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target.clone()),
                frozen_params: frozen,
                ..self.clone()
            }),
            host_context: Arc::new(TauriHostContextAdapter::for_target(insertion_target, self.backend.clone())),
        })
    }
}
impl CoreTextInserter for TauriTextInserter {
    fn resolve_session_policy(
        &self,
        preferences: &crate::types::UserPreferences,
        _front_app: Option<&str>,
    ) -> openless_core::InsertionSessionPolicy {
        {
            let _ = preferences;
            openless_core::InsertionSessionPolicy {
                allow_streaming: true,
                composition_input: false,
            }
        }
    }

    fn dictation_references(&self, session_id: SessionId) -> Vec<openless_core::dictation_references::Reference> {
        crate::dictation_references::references(session_id)
    }
    fn enrich_dictation_text(&self, session_id: SessionId, text: String, duration_ms: u64) -> String {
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
        let backend = Arc::clone(&self.backend);
        let insertion_target = self.insertion_target.clone();
        let frozen_params = self.native_params(&context);
        Box::pin(async move {
            // Keep the stable capture-time target while preparing native resources
            // only when this session owns Core's ordered finalization.
            let insertion_target = insertion_target
                .unwrap_or_else(crate::selection::capture_selection_insertion_target);
            let _ = app;
            let session = Arc::new(TauriTextInsertionSession {
                session_id,
                backend,
                context,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),
            });
            Ok(session as Arc<dyn TextInsertionSession>)
        })
    }
}

#[derive(Clone)]
struct TauriTextInsertionSession {
    session_id: SessionId,
    backend: BackendSlot,
    context: Arc<DictationContext>,
    insertion_target: crate::selection::SelectionInsertionTarget,
    frozen_params: FrozenNativeInsertionParams,
    finished: Arc<AtomicBool>,
}

impl TauriTextInsertionSession {

    fn composition_in_use(&self) -> bool {
        false
    }

    fn composition_conflicted(&self) -> bool {
        false
    }

    fn composition_cleanup_required(&self) -> bool {
        false
    }

    fn restore_insertion_target(&self) -> Result<(), BackendError> {
        if self.frozen_params.insert_at_current_cursor {
            if crate::selection::selection_insertion_target_is_cancelled(&self.insertion_target) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "dictation was cancelled before text insertion",
                ));
            }
            return Ok(());
        }
        crate::selection::reactivate_dictation_insertion_target(&self.insertion_target)
            .then_some(())
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    "original text insertion target is unavailable",
                )
            })
    }

    async fn write_chunk(&self, text: String) -> Result<InsertWriteResult, BackendError> {
        if crate::dictation_references::active(self.session_id) {
            return Err(BackendError::new(BackendErrorCode::Unsupported, "materials require ordered final delivery"));
        }
        self.restore_insertion_target()?;
        {
            let _ = text;
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "streaming insertion is unavailable on this platform",
            ))
        }
    }

    async fn insert_final(&self, text: String) -> Result<InsertOutcome, BackendError> {
        if let Err(error) = self.restore_insertion_target() {
            // When the original target is unavailable, only paste if the exact same top-level
            // Windows window is still foreground; otherwise copy only without sending keystrokes.
            return Err(error);
        }
        {
            return map_insert_status(crate::android::android_insert_with_strategy(
                &crate::insertion::TextInserter::new(),
                &text,
                self.frozen_params.android_insert_strategy,
            ));
        }
    }

    async fn copy_fallback(&self, text: String) -> Result<InsertOutcome, BackendError> {
        tauri::async_runtime::spawn_blocking(move || {
            map_insert_status(crate::insertion::TextInserter::new().copy_fallback(&text))
        })
        .await
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Internal,
                format!("join Tauri clipboard fallback task: {error}"),
            )
        })?
    }

    async fn restore_platform_state(&self) -> Result<(), BackendError> {
        Ok(())
    }

}

#[cfg(test)]
fn replace_unwritten_target<T>(
    slot: &mut Option<T>,
    text: &str,
    capture: impl FnOnce() -> Result<T, String>,
    mut replace: impl FnMut(&mut T, &str) -> Result<(), String>,
    written: impl Fn(&T) -> bool,
) -> Result<(), String> {
    if let Some(live) = slot.as_mut() {
        match replace(live, text) {
            Ok(()) => return Ok(()),
            Err(error) if written(live) => return Err(error),
            Err(_) => *slot = None,
        }
    }
    let mut live = capture()?;
    let result = replace(&mut live, text);
    *slot = Some(live);
    result
}

impl TextInsertionSession for TauriTextInsertionSession {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        self.frozen_params.retains_cleanup_on_terminal_error()
    }

    fn supports_streaming(&self) -> bool {
        {
            cfg!(target_os = "windows")
        }
    }

    fn supports_zero_typed_final_fallback(&self) -> bool {
        cfg!(any(target_os = "windows", target_os = "macos"))
    }

    fn write(&self, text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        if self.finished.load(Ordering::Acquire) {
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
                // An empty final text still has to clear a live composition.
                let result = if final_text.is_empty()
                    && !session.composition_in_use()
                    && !session.composition_conflicted()
                {
                    Ok(InsertOutcome::Inserted)
                } else {
                    session.insert_final(final_text).await
                };
                if let Err(error) = session.restore_platform_state().await {
                    // A failed input-source restore cannot undo text already inserted. Keep the
                    // real delivery outcome — historically a false failure prompted retries that
                    // duplicated text; log the restore error regardless of insertion success.
                    log::warn!(
                        "[core-adapter] restore input state after insertion failed: {error}"
                    );
                }
                if result.is_err() {
                    // Keep the session cancellable so a failed or uncertain composition finish
                    // can still clear native TSF state before the registry entry is removed.
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                if session.finished.swap(true, Ordering::AcqRel) {
                    return Ok(());
                }
                let result = async {
                    session.restore_platform_state().await
                }
                .await;
                if result.is_err() {
                    // Keep a failed cancellation retryable so a transient native cleanup or
                    // platform restore failure cannot strand the composition permanently.
                    session.finished.store(false, Ordering::Release);
                }
                result
            }
        })
    }
}

fn map_insert_status(status: crate::types::InsertStatus) -> Result<InsertOutcome, BackendError> {
    match status {
        crate::types::InsertStatus::Inserted => Ok(InsertOutcome::Inserted),
        crate::types::InsertStatus::PasteSent => Ok(InsertOutcome::PasteSent),
        crate::types::InsertStatus::CopiedFallback => Ok(InsertOutcome::CopiedFallback),
        crate::types::InsertStatus::Failed | crate::types::InsertStatus::NotRequested => Err(
            BackendError::new(BackendErrorCode::Platform, "Tauri text insertion failed"),
        ),
    }
}

#[derive(Default)]
struct TauriHostContextAdapter {
    target: Option<crate::selection::SelectionInsertionTarget>,
}

impl TauriHostContextAdapter {
    fn for_target(target: crate::selection::SelectionInsertionTarget, backend: BackendSlot) -> Self {
        let _ = backend;
        Self {
            target: Some(target),
        }
    }
}

impl openless_core::HostContextAdapter for TauriHostContextAdapter {

    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let target = self.target.clone();

        Box::pin(async move {
            let front_app = match target.as_ref() {
                Some(target) => crate::selection::front_app_for_target(target),
                None => crate::coordinator::capture_frontmost_app(),
            };

            // macOS text is read only through the structured frozen-owner
            // method. Failure must not retry via a freshly focused element.
            let cursor_context = if include_cursor {
                let started = std::time::Instant::now();
                let window = match target {
                    Some(target) => {
                        {
                            let _ = target;
                            crate::host_document::read_around_cursor(
                                crate::host_document::DEFAULT_BUDGET_CHARS,
                            )
                            .await
                        }
                    }
                    None => {
                        crate::host_document::read_around_cursor(
                            crate::host_document::DEFAULT_BUDGET_CHARS,
                        )
                        .await
                    }
                };

                // Metadata only — never the document body (design doc §18/§19). Do not include
                // the foreground window title here; Windows titles can contain document paths,
                // URLs, subjects, customer names, or account identifiers.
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

pub(crate) struct TauriHostActions {
    app: AppHandleSlot,
    qa_context: Arc<crate::qa_adapter::QaHostContext>,
}

impl TauriHostActions {
    pub(crate) fn new(
        app: AppHandleSlot,
        qa_context: Arc<crate::qa_adapter::QaHostContext>,
    ) -> Self {
        Self { app, qa_context }
    }

    fn app(&self) -> Result<AppHandle, BackendError> {
        self.app.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Tauri AppHandle is not bound yet",
            )
        })
    }
}

impl HostActions for TauriHostActions {
    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        let app = self.app()?;
        match action {
            HostAction::ShowMain | HostAction::FocusMain => crate::show_main_window(&app),
            HostAction::ShowDictationFeedback | HostAction::HideDictationFeedback => {}
            HostAction::ShowSelectionPreview => {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Selection polish preview is unavailable",
                ));
            }
            HostAction::HideSelectionPreview => {}
            HostAction::ShowQa => {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Ask is unavailable",
                ));
            }
            HostAction::HideQa => {
                self.qa_context.set_voice_surface_active(false);
                self.qa_context.clear();
            }
            HostAction::ShowLessComputer => {
                return Err(BackendError::new(BackendErrorCode::Unsupported, "Desktop tool unavailable on Android"));
            }
            HostAction::OpenExternalUrl(url) => {
                use tauri_plugin_shell::ShellExt;
                app.shell().open(url, None).map_err(map_tauri_error)?;
            }
            HostAction::OpenSystemSettings(page) => {
                crate::commands::open_system_settings(page)
                    .map_err(|message| BackendError::new(BackendErrorCode::Platform, message))?;
            }
            HostAction::RequestRestart => {
                app.restart();
            }
            HostAction::Notify(message) => {
                app.emit("core:notification", message)
                    .map_err(map_tauri_error)?;
            }
        }
        Ok(())
    }
}

fn map_tauri_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, error.to_string())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn archive_fault_from_audio_thread_releases_capture_and_admission() {
        struct Progress(std::sync::atomic::AtomicUsize);
        impl RecordingProgressSink for Progress {
            fn publish_level(&self, _: u64, _: f32) -> Result<(), BackendError> {
                Ok(())
            }
            fn publish(&self, event: openless_core::RecordingEvent) -> Result<(), BackendError> {
                assert!(matches!(event, openless_core::RecordingEvent::Fatal(_)));
                self.0.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
        }
        struct Host;
        impl HostActions for Host {
            fn request(&self, _: HostAction) -> Result<(), BackendError> {
                Ok(())
            }
        }
        let directory =
            std::env::temp_dir().join(format!("openless-archive-fault-{}", uuid::Uuid::new_v4()));
        let engine = Arc::new(openless_core::testing::FixtureDictationEngine::successful(
            "", "",
        ));
        let mut dependencies = openless_core::BackendDependencies::unsupported();
        dependencies.dictation_engine = engine.clone();
        dependencies.host_actions = Arc::new(Host);
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: directory.clone(),
                    ..Default::default()
                },
                dependencies,
            )
            .unwrap(),
        );
        backend.start().await.unwrap();
        let id = backend
            .start_dictation_with_options(openless_core::DictationStartOptions {
                insert_text: false,
                ..Default::default()
            })
            .await
            .unwrap();
        let slot = backend_slot();
        *slot.lock() = Some(Arc::downgrade(&backend));
        let progress = Arc::new(Progress(std::sync::atomic::AtomicUsize::new(0)));
        let sink: Arc<dyn RecordingProgressSink> = progress.clone();
        // A native worker has no inherited Tokio runtime and must never block on cleanup.
        std::thread::spawn(move || {
            publish_archive_recording_fault(&slot, id, &sink, "disk write failed".into())
        })
        .join()
        .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while backend.snapshot().dictation.session_id.is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(progress.0.load(Ordering::Acquire), 1);
        assert!(engine
            .actions()
            .contains(&openless_core::testing::FixtureEngineAction::Cancel(id)));
        assert_eq!(
            backend.list_history().unwrap()[0].error_code.as_deref(),
            Some("recordingFailed")
        );
        let next = backend
            .start_dictation_with_options(openless_core::DictationStartOptions {
                insert_text: false,
                ..Default::default()
            })
            .await
            .unwrap();
        backend.cancel_dictation(Some(next)).await.unwrap();
        drop(backend);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn tauri_recording_archive_validates_bounds_headers_and_releases_lease_on_discard() {
        use openless_core::RecordingArchive;
        use std::io::Write;

        let dir =
            std::env::temp_dir().join(format!("openless-tauri-archive-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.wav");
        let valid_wav = openless_core::audio::encode_dictation_wav(&[1, 2, 3, 4, 5, 6]).unwrap();
        std::fs::write(&path, &valid_wav).unwrap();

        let status = crate::recorder::WavArchiveStatus::default();
        let lease = crate::persistence::acquire_recording_archive_lease(&path);
        let archive = Arc::new(TauriRecordingArchive::new(
            path.clone(),
            true,
            Some(status),
            lease,
        ));
        assert!(crate::persistence::is_recording_archive_leased(&path));
        assert_eq!(archive.pcm_byte_len().await.unwrap(), 6);
        assert_eq!(
            archive.read_pcm_range(2, 4).await.unwrap(),
            vec![3, 4, 5, 6]
        );
        assert_eq!(archive.read_pcm().await.unwrap(), vec![1, 2, 3, 4, 5, 6]);

        assert!(archive.read_pcm_range(1, 2).await.is_err());
        assert!(archive.read_pcm_range(0, 3).await.is_err());
        assert!(archive.read_pcm_range(4, 4).await.is_err());

        {
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            file.write_all(&[0, 0]).unwrap();
        }
        assert!(archive.pcm_byte_len().await.is_err());
        assert!(archive.read_pcm_range(0, 4).await.is_err());
        assert!(archive.read_pcm().await.is_err());

        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(46)
            .unwrap();
        assert!(archive.pcm_byte_len().await.is_err());
        assert!(archive.read_pcm_range(0, 2).await.is_err());

        let mut bad_fmt = valid_wav.clone();
        bad_fmt[24..28].copy_from_slice(&8_000u32.to_le_bytes());
        std::fs::write(&path, &bad_fmt).unwrap();
        assert!(archive.pcm_byte_len().await.is_err());
        assert!(archive.read_pcm_range(0, 4).await.is_err());
        assert!(archive.read_pcm().await.is_err());

        std::fs::write(&path, &valid_wav).unwrap();
        archive.discard().await.unwrap();
        assert!(!archive.is_available());
        assert!(!path.exists());
        assert!(!crate::persistence::is_recording_archive_leased(&path));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn tauri_recording_archive_fails_closed_when_write_error_latched() {
        use openless_core::RecordingArchive;

        let dir = std::env::temp_dir().join(format!(
            "openless-tauri-archive-err-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("faulty.wav");
        std::fs::write(
            &path,
            openless_core::audio::encode_dictation_wav(&[1, 2, 3, 4]).unwrap(),
        )
        .unwrap();

        let status = crate::recorder::WavArchiveStatus::default();
        let lease = crate::persistence::acquire_recording_archive_lease(&path);
        let archive = TauriRecordingArchive::new(path.clone(), true, Some(status.clone()), lease);
        status.record_error("disk full");

        assert_eq!(archive.write_error().as_deref(), Some("disk full"));
        assert!(archive.pcm_byte_len().await.is_err());
        assert!(archive.read_pcm_range(0, 4).await.is_err());
        assert!(archive.read_pcm().await.is_err());

        archive.discard().await.unwrap();
        assert!(!crate::persistence::is_recording_archive_leased(&path));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn live_input_retargets_only_before_any_write() {
        #[derive(Debug)]
        struct Target {
            written: bool,
            current: bool,
        }
        let mut slot = Some(Target {
            written: false,
            current: false,
        });
        let capture = || {
            Ok(Target {
                written: false,
                current: true,
            })
        };
        let replace = |target: &mut Target, _: &str| {
            if !target.current {
                return Err("target changed".into());
            }
            target.written = true;
            Ok(())
        };
        let written = |target: &Target| target.written;
        super::replace_unwritten_target(&mut slot, "text", capture, replace, written).unwrap();
        assert!(slot.as_ref().unwrap().written);
        slot.as_mut().unwrap().current = false;
        let result = super::replace_unwritten_target(
            &mut slot,
            "more",
            || panic!("a written target must never be replaced"),
            replace,
            written,
        );
        assert_eq!(result.unwrap_err(), "target changed");
    }

    #[test]
    fn live_input_keeps_target_when_write_outcome_is_uncertain() {
        let mut slot = None;
        let result = super::replace_unwritten_target(
            &mut slot,
            "text",
            || Ok(false),
            |written, _| {
                *written = true;
                Err("verification failed".into())
            },
            |written| *written,
        );
        assert_eq!(result.unwrap_err(), "verification failed");
        assert_eq!(slot, Some(true));
    }

    use super::*;

    #[test]
    fn optional_recording_preparation_failure_keeps_microphone_options_usable() {
        // Replace only the filesystem/output-mute boundaries here; don't start a real microphone
        // or change system volume. Both 1.x preparations are allowed to fail, and their results
        // must still be handed to Recorder::start.
        let mut options = Vec::new();
        for (archive_fails, mute_fails) in [(true, false), (false, true), (true, true)] {
            let archive_result = if archive_fails {
                Err("recordings directory cannot be created")
            } else {
                Ok(Some(PathBuf::from("fixture.wav")))
            };
            let (archive, mute) = prepare_recording_options(archive_result, true, || {
                if mute_fails {
                    Err("default render endpoint is unavailable".to_string())
                } else {
                    Ok(())
                }
            });
            options.push((archive.is_some(), mute.is_some()));
        }
        assert_eq!(
            options,
            vec![(false, true), (true, false), (false, false)],
            "optional effects must not prevent capture"
        );
    }

    #[test]
    fn optional_recording_preparation_preserves_guard_ownership_and_disabled_behavior() {
        struct MuteGuard(Arc<AtomicU64>);
        impl Drop for MuteGuard {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let restored = Arc::new(AtomicU64::new(0));
        let path = PathBuf::from("fixture.wav");
        let (archive, mute) =
            prepare_recording_options(Ok::<_, String>(Some(path.clone())), true, || {
                Ok(MuteGuard(Arc::clone(&restored)))
            });
        assert_eq!(archive, Some(path.clone()));
        assert_eq!(restored.load(Ordering::SeqCst), 0);
        // A successful guard must be handed to the recording resources, not restore the volume early at the end of preparation.
        drop(mute);
        assert_eq!(restored.load(Ordering::SeqCst), 1);
        let (archive, mute) =
            prepare_recording_options(Ok::<_, String>(None), false, || -> Result<(), String> {
                panic!("disabled muting must not call the platform")
            });
        assert!(archive.is_none());
        assert!(mute.is_none());
        let (archive, mute) = prepare_recording_options(
            Ok::<_, String>(Some(path.clone())),
            false,
            || -> Result<(), String> { panic!("disabled muting must not call the platform") },
        );
        assert_eq!(archive, Some(path));
        assert!(mute.is_none());
    }

    #[test]
    fn native_callback_tasks_run_on_the_tauri_host_runtime() {
        use openless_core::TaskSpawner;

        // The application executor is alive, but cpal callbacks and native
        // destructors run on ordinary OS threads without Tokio's thread-local
        // context. Test that boundary instead of calling spawn inside tokio::test.
        let _host_runtime = tauri::async_runtime::handle();
        let (completed, completion) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err());
            TauriTaskSpawner.spawn(Box::pin(async move {
                // A timer also proves the task has the host's runtime services,
                // not merely a manually polled future on the callback thread.
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                completed.send(()).unwrap();
            }));
        })
        .join()
        .unwrap();
        assert_eq!(
            completion.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(()),
            "native audio/cancellation work must not be dropped outside Tokio threads"
        );
    }

    struct IgnoreTextStreamSink;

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
    async fn input_source_preparation_skips_one_shot_and_degrades_on_tis_failure() {
        let (previous, streaming) = prepare_streaming_input_source(false, || async {
            panic!("one-shot insertion must not access TIS");
            #[allow(unreachable_code)]
            Ok::<Option<u8>, &str>(Some(1))
        })
        .await;
        assert_eq!(previous, None);
        assert!(!streaming);
        let (previous, streaming) = prepare_streaming_input_source(true, || async {
            Err::<Option<u8>, _>("TIS select failed")
        })
        .await;
        assert_eq!(previous, None);
        assert!(!streaming);
        assert_eq!(
            prepare_streaming_input_source(true, || async { Ok::<_, &str>(Some(7_u8)) }).await,
            (Some(7), true)
        );
    }

    impl TextStreamSink for IgnoreTextStreamSink {
        fn publish(&self, _chunk: TextStreamChunk) -> Result<(), BackendError> {
            Ok(())
        }
    }

    #[test]
    fn insertion_status_mapping_preserves_fallback_and_failure_semantics() {
        assert_eq!(
            map_insert_status(crate::types::InsertStatus::Inserted).unwrap(),
            InsertOutcome::Inserted
        );
        assert_eq!(
            map_insert_status(crate::types::InsertStatus::CopiedFallback).unwrap(),
            InsertOutcome::CopiedFallback
        );
        assert_eq!(
            map_insert_status(crate::types::InsertStatus::PasteSent).unwrap(),
            InsertOutcome::PasteSent
        );
        assert_eq!(
            map_insert_status(crate::types::InsertStatus::Failed)
                .unwrap_err()
                .code,
            BackendErrorCode::Platform
        );
    }

    #[test]
    fn platform_permission_mapping_preserves_every_legacy_state() {
        let cases = [
            (
                crate::permissions::PermissionStatus::Granted,
                openless_core::PermissionState::Granted,
            ),
            (
                crate::permissions::PermissionStatus::Denied,
                openless_core::PermissionState::Denied,
            ),
            (
                crate::permissions::PermissionStatus::NotDetermined,
                openless_core::PermissionState::Unknown,
            ),
            (
                crate::permissions::PermissionStatus::Restricted,
                openless_core::PermissionState::Restricted,
            ),
            (
                crate::permissions::PermissionStatus::NotApplicable,
                openless_core::PermissionState::Unsupported,
            ),
            (
                crate::permissions::PermissionStatus::NoDevice,
                openless_core::PermissionState::NoDevice,
            ),
        ];

        for (legacy, core) in cases {
            assert_eq!(map_permission_state(legacy), core);
        }
    }

}
