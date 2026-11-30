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

pub(crate) fn backend_dependencies(
    app: AppHandleSlot,
    backend: BackendSlot,
    preferences: Arc<openless_core::PreferencesStore>,
    usage_recorder: Option<Arc<openless_core::usage_ledger::UsageRecorder>>,
    hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
    qa_host_context: Arc<crate::qa_adapter::TauriQaHostContext>,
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

    {
        // File-only, idempotent retirement. Do this before Core migrates old roots.
        if let Some(store) = model_store.as_ref().filter(|_| !crate::build_identity::DEV) {
            let mut roots = vec![store.models_root_dir()];
            if let Ok(root) = crate::persistence::default_models_root() {
                roots.push(root);
            }
            roots.sort();
            roots.dedup();
            for root in roots {
                if let Err(error) = store.retire_macos_local_models(&root) {
                    log::error!("[local-asr-retirement] cleanup will retry next startup: {error}");
                }
            }
        }
        if let Err(error) = crate::persistence::CredentialsVault::retire_macos_local_asr() {
            log::error!("[local-asr-retirement] credential migration will retry: {error}");
        }
    }
    let credential_store: Arc<dyn openless_core::CredentialStore> = Arc::new(
        crate::commands::SystemCredentialStore::new(model_store.clone()),
    );
    let warm_hub = warm_capture_hub();

    let local_asr_runtime = Arc::new(TauriLocalAsrRuntimeAdapter);
    let transcription = Arc::new(openless_core::TranscriptionRouter::default());
    let experimental_asr = model_store.as_ref().and_then(|store| {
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
                        log::warn!("[experimental-asr] credential status refresh failed: {error}");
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

    // Foundry is Windows-only; Sherpa runs wherever sherpa-onnx is linked
    // (Windows and arm64 Android — see build.rs).

    transcription
        .register(
            crate::asr::apple_speech::PROVIDER_ID,
            Arc::new(crate::asr::apple_speech::AppleSpeechTranscriptionEngine),
        )
        .expect("Apple system speech provider ID");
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
        .with_local_startup_spawner(Arc::clone(&task_spawner)),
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

    {
        let runtime = Arc::new(TauriRemoteInputRuntimeAdapter::new(Arc::clone(&app)));
        dependencies.services.remote_input = Arc::new(
            openless_core::RemoteInputService::new(runtime, 8443, "zh-CN")
                .expect("built-in remote input defaults are valid"),
        );
    }
    dependencies.services.platform = Arc::new(TauriPlatformApi::new(
        Arc::clone(&app),
        hotkey_status,
        Arc::clone(&backend),
    ));
    dependencies.services.host_context = Arc::new(TauriHostContextAdapter::default());
    dependencies.services.edit_observation = Arc::new(TauriEditObservationAdapter {
        app: Arc::clone(&app),
        watcher: Mutex::new(None),
    });
    dependencies.services.experimental_asr = experimental_asr;
    dependencies.local_asr_runtime = Some(local_asr_runtime);

    {
        dependencies.selection_runtime =
            Some(Arc::new(TauriSelectionRuntime::new(Arc::clone(&app))));
        dependencies.selection_polisher = Some(polisher);
    }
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

struct TauriLocalAsrRuntimeAdapter;

impl openless_core::ModelRuntimeAdapter for TauriLocalAsrRuntimeAdapter {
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

#[derive(Clone)]
struct TauriSelectionTarget {
    target: crate::selection::SelectionInsertionTarget,
    preview: bool,
}

trait SelectionPlatformBridge: Send + Sync {
    fn capture(
        &self,
    ) -> Result<
        (
            openless_core::SelectionCapture,
            crate::selection::SelectionInsertionTarget,
        ),
        BackendError,
    >;
    fn protect_original(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        text: &str,
    ) -> Result<(), BackendError> {
        crate::selection::protect_selection_original(target, text).map_err(|_| {
            BackendError::new(BackendErrorCode::Platform, "selectionOriginalCopyFailed")
        })
    }
    fn apply(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        source_text: &str,
        replacement_text: &str,
        reactivate: bool,
    ) -> Result<InsertOutcome, BackendError>;
    fn revert(
        &self,
        _target: &crate::selection::SelectionInsertionTarget,
    ) -> Result<InsertOutcome, BackendError> {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "selection replacement cannot be reverted by this platform adapter",
        ))
    }
}

struct NativeSelectionPlatformBridge;

impl SelectionPlatformBridge for NativeSelectionPlatformBridge {
    fn capture(
        &self,
    ) -> Result<
        (
            openless_core::SelectionCapture,
            crate::selection::SelectionInsertionTarget,
        ),
        BackendError,
    > {
        let (selection, target) = crate::selection::resolve_selection_workspace_capture();
        let selection = selection.ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selectionPolishNoSelection",
            )
        })?;
        // A head/tail stand-in must never become the source of a paste. The
        // final validation also compares against the full live selection, but
        // refusing here avoids sending the omitted middle's absence to the model.
        if selection.omits_middle {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selectionPolishSelectionTooLong",
            ));
        }
        if !crate::selection::selection_insertion_target_is_captured(&target) {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "selectionPolishTargetUnavailable",
            ));
        }
        Ok((
            openless_core::SelectionCapture {
                text: selection.text,
                source_app: selection.source_app,
            },
            target,
        ))
    }

    fn apply(
        &self,
        target: &crate::selection::SelectionInsertionTarget,
        source_text: &str,
        replacement_text: &str,
        reactivate: bool,
    ) -> Result<InsertOutcome, BackendError> {
        if reactivate && !crate::selection::reactivate_selection_insertion_target(target) {
            return crate::selection::selection_result_fallback(target, replacement_text);
        }
        let validation = crate::selection::validate_selection_insertion_target(target, source_text);
        if validation.error_code().is_some() {
            return crate::selection::selection_result_fallback(target, replacement_text);
        }
        crate::selection::insert_selection_result(target, source_text, replacement_text)
    }
}

struct TauriSelectionSlot {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    ready: Option<TauriSelectionTarget>,
}

struct TauriSelectionCaptureReservation {
    targets: Arc<Mutex<HashMap<SessionId, TauriSelectionSlot>>>,
    session_id: SessionId,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    armed: bool,
}

impl Drop for TauriSelectionCaptureReservation {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut targets = self.targets.lock();
        if targets
            .get(&self.session_id)
            .is_some_and(|slot| slot.generation == self.generation)
        {
            if let Some(slot) = targets.remove(&self.session_id) {
                slot.cancelled.store(true, Ordering::Release);
            }
        }
    }
}

struct TauriSelectionRuntime {
    bridge: Arc<dyn SelectionPlatformBridge>,
    targets: Arc<Mutex<HashMap<SessionId, TauriSelectionSlot>>>,
    next_capture_generation: AtomicU64,
}

impl TauriSelectionRuntime {
    fn new(_app: AppHandleSlot) -> Self {
        Self::with_bridge(Arc::new(NativeSelectionPlatformBridge))
    }

    fn with_bridge(bridge: Arc<dyn SelectionPlatformBridge>) -> Self {
        Self {
            bridge,
            targets: Arc::new(Mutex::new(HashMap::new())),
            next_capture_generation: AtomicU64::new(1),
        }
    }
    fn capture_with_authorization(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        authorization: Option<openless_core::SelectionCaptureAuthorization>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        if supplied_text.is_some() {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "Tauri selection capture does not accept injected text",
                ))
            });
        }
        let bridge = Arc::clone(&self.bridge);
        // Reserve before returning the future: pending/unpolled capture is
        // already cancellable, and can never publish over a later generation.
        let mut reservation = {
            let mut targets = self.targets.lock();
            // Core revokes A before making cancellation/B visible. Check under
            // the same lock that serializes A/B reservation, before touching B.
            // An unlocked "still active" check before this section is not enough.
            if authorization
                .as_ref()
                .is_some_and(|authority| !authority.allows(session_id))
            {
                return Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture revoked",
                    ))
                });
            }
            if targets.contains_key(&session_id) {
                return Box::pin(async {
                    Err(BackendError::new(
                        BackendErrorCode::Busy,
                        "selection target is already reserved for this session",
                    ))
                });
            }
            let generation = match self.next_capture_generation.fetch_update(
                Ordering::Relaxed,
                Ordering::Relaxed,
                |generation| generation.checked_add(1),
            ) {
                Ok(generation) => generation,
                Err(_) => {
                    return Box::pin(async {
                        Err(BackendError::new(
                            BackendErrorCode::Internal,
                            "selection capture generation exhausted",
                        ))
                    })
                }
            };
            for slot in targets.values() {
                slot.cancelled.store(true, Ordering::Release);
            }
            targets.clear();
            let cancelled = Arc::new(AtomicBool::new(false));
            targets.insert(
                session_id,
                TauriSelectionSlot {
                    generation,
                    cancelled: Arc::clone(&cancelled),
                    ready: None,
                },
            );
            TauriSelectionCaptureReservation {
                targets: Arc::clone(&self.targets),
                session_id,
                generation,
                armed: true,
                cancelled,
            }
        };
        Box::pin(async move {
            if reservation.cancelled.load(Ordering::Acquire)
                || authorization
                    .as_ref()
                    .is_some_and(|authority| !authority.allows(session_id))
            {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture expired",
                ));
            }
            let cancelled = Arc::clone(&reservation.cancelled);
            let worker_authorization = authorization.clone();
            let (capture, mut target) = tauri::async_runtime::spawn_blocking(move || {
                if cancelled.load(Ordering::Acquire)
                    || worker_authorization
                        .as_ref()
                        .is_some_and(|authority| !authority.allows(session_id))
                {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection capture expired",
                    ));
                }
                bridge.capture()
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))??;
            let mut targets = reservation.targets.lock();
            let slot = targets.get_mut(&session_id).filter(|slot| {
                slot.generation == reservation.generation
                    && !slot.cancelled.load(Ordering::Acquire)
                    && authorization
                        .as_ref()
                        .is_none_or(|authority| authority.allows(session_id))
            });
            let Some(slot) = slot else {
                target.cancelled.store(true, Ordering::Release);
                drop(targets);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture expired",
                ));
            };
            if target.cancelled.load(Ordering::Acquire) {
                drop(targets);
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection capture cancelled",
                ));
            }
            target.cancelled = Arc::clone(&slot.cancelled);
            slot.ready = Some(TauriSelectionTarget {
                target,
                preview: false,
            });
            drop(targets);
            reservation.armed = false;
            Ok(capture)
        })
    }
}

impl openless_core::SelectionRuntimeAdapter for TauriSelectionRuntime {
    fn capture(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, None)
    }

    fn capture_authorized(
        &self,
        session_id: SessionId,
        supplied_text: Option<String>,
        authorization: openless_core::SelectionCaptureAuthorization,
    ) -> BoxFuture<'static, Result<openless_core::SelectionCapture, BackendError>> {
        self.capture_with_authorization(session_id, supplied_text, Some(authorization))
    }

    fn protect_original(
        &self,
        session_id: SessionId,
        text: String,
    ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let target = self
            .targets
            .lock()
            .get(&session_id)
            .and_then(|slot| slot.ready.as_ref())
            .map(|target| target.target.clone());
        Box::pin(async move {
            let target = target.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection target is no longer active",
                )
            })?;
            tauri::async_runtime::spawn_blocking(move || {
                if target.cancelled.load(Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection session cancelled",
                    ));
                }
                bridge.protect_original(&target, &text)?;
                let revision = *target.original_clipboard.lock();
                Ok(revision)
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?
        })
    }

    fn apply(
        &self,
        session_id: SessionId,
        source_text: String,
        replacement_text: String,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let target = targets
                .lock()
                .get(&session_id)
                .and_then(|slot| slot.ready.clone())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            tauri::async_runtime::spawn_blocking(move || {
                if target.target.cancelled.load(Ordering::Acquire) {
                    return Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection session cancelled",
                    ));
                }
                bridge.apply(
                    &target.target,
                    &source_text,
                    &replacement_text,
                    target.preview,
                )
            })
            .await
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?
        })
    }

    fn prepare_preview(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let mut targets = targets.lock();
            let target = targets
                .get_mut(&session_id)
                .and_then(|slot| slot.ready.as_mut())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            target.preview = true;
            Ok(())
        })
    }

    fn revert(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let bridge = Arc::clone(&self.bridge);
        let targets = Arc::clone(&self.targets);
        Box::pin(async move {
            let target = targets
                .lock()
                .get(&session_id)
                .and_then(|slot| slot.ready.clone())
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Cancelled,
                        "selection target is no longer active",
                    )
                })?;
            if target.target.cancelled.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "selection session cancelled",
                ));
            }
            bridge.revert(&target.target)
        })
    }

    fn cancel(&self, session_id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        // Invalidate immediately, even when the caller has not polled cancel's
        // completion future or the native capture/protection worker is queued.
        if let Some(slot) = self.targets.lock().remove(&session_id) {
            slot.cancelled.store(true, Ordering::Release);
        }
        Box::pin(async { Ok(()) })
    }
}

struct TauriRemoteInputRuntimeAdapter {
    app: AppHandleSlot,
    server: Arc<tokio::sync::Mutex<Option<crate::remote_server::RemoteServerHandle>>>,
}

impl TauriRemoteInputRuntimeAdapter {
    fn new(app: AppHandleSlot) -> Self {
        Self {
            app,
            server: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    fn app_handle(&self) -> Result<AppHandle, BackendError> {
        self.app.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Tauri app handle is not available",
            )
        })
    }

    fn backend(&self) -> Result<Arc<openless_core::OpenLessBackend>, BackendError> {
        let app = self.app_handle()?;
        app.try_state::<Arc<openless_core::OpenLessBackend>>()
            .map(|backend| Arc::clone(&*backend))
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "core backend state is unavailable",
                )
            })
    }
}

impl openless_core::RemoteInputRuntimeAdapter for TauriRemoteInputRuntimeAdapter {
    fn load_pairing_pin(
        &self,
    ) -> BoxFuture<'static, Result<Option<openless_core::SecretValue>, BackendError>> {
        let app = self.app_handle();
        Box::pin(async move {
            let app = app?;
            crate::remote_server::load_or_create_pin(&app)
                .map(openless_core::SecretValue::new)
                .map(Some)
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("persist pairing PIN failed: {error}"),
                    )
                })
        })
    }

    fn persist_pairing_pin(
        &self,
        pin: openless_core::SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let app = self.app_handle();
        Box::pin(async move {
            crate::remote_server::save_pin(&app?, pin.expose_secret()).map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("persist pairing PIN failed: {error}"),
                )
            })
        })
    }

    fn start_server(
        &self,
        config: openless_core::RemoteInputServerConfig,
    ) -> BoxFuture<'static, Result<openless_core::RemoteInputServerBinding, BackendError>> {
        let app = self.app_handle();
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            let app = app?;
            let backend = app
                .try_state::<Arc<openless_core::OpenLessBackend>>()
                .map(|backend| Arc::clone(&*backend))
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "core backend state is unavailable",
                    )
                })?;
            let handle = crate::remote_server::start(crate::remote_server::RemoteServerConfig {
                port: config.port,
                backend,
                app,
            })
            .await
            .map_err(|message| BackendError::new(BackendErrorCode::Platform, message))?;
            let binding = openless_core::RemoteInputServerBinding {
                port: handle.bound_port,
                urls: crate::remote_server::access_urls(handle.bound_port),
                urls_stale: false,
                ca_fingerprint_sha256: Some(handle.ca_fingerprint_sha256.clone()),
            };
            *server.lock().await = Some(handle);
            Ok(binding)
        })
    }

    fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            if let Some(handle) = server.lock().await.take() {
                handle.shutdown().await;
            }
            Ok(())
        })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        Box::pin(async {
            Ok(crate::remote_server::local_lan_ipv4s()
                .iter()
                .map(ToString::to_string)
                .collect())
        })
    }

    fn start_audio_session(
        &self,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<openless_core::SessionId, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            let backend = backend?;
            if !backend.snapshot().running {
                backend.start().await?;
            }
            backend
                .start_external_dictation_with_options(openless_core::DictationStartOptions {
                    insert_text,
                    ..openless_core::DictationStartOptions::default()
                })
                .await
        })
    }

    fn feed_audio(
        &self,
        session_id: openless_core::SessionId,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.feed_external_pcm(session_id, &pcm_s16le) })
    }

    fn stop_audio_session(
        &self,
        session_id: openless_core::SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .stop_dictation_session(session_id)
                .await
                .map(|_| ())
        })
    }

    fn cancel_audio_session(
        &self,
        session_id: openless_core::SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.cancel_dictation(Some(session_id)).await })
    }

    fn read_audio_history(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<Option<openless_core::DictationSession>, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            Ok(backend?
                .list_history()?
                .into_iter()
                .find(|entry| entry.id == session_id.to_string()))
        })
    }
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
        Self {
            app,
            hotkey_status,
            backend,
        }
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
        let capabilities = self
            .backend
            .lock()
            .as_ref()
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
                let devices =
                    tauri::async_runtime::spawn_blocking(crate::recorder::list_input_devices)
                        .await
                        .map_err(map_tauri_error)?
                        .map_err(map_recorder_error)?;
                Ok(devices
                    .into_iter()
                    .map(|device| openless_core::MicrophoneDevice {
                        id: device.name.clone(),
                        name: device.name,
                        is_default: device.is_default,
                    })
                    .collect())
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
            let hotkey_status = Arc::clone(&self.hotkey_status);
            Box::pin(async move { Ok(hotkey_status.lock().clone()) })
        }
    }
}

fn local_asr_release_delay(keep_loaded_secs: u32) -> Option<std::time::Duration> {
    (keep_loaded_secs != openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS)
        .then(|| std::time::Duration::from_secs(keep_loaded_secs as u64))
}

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

            let monitor_app = app.lock().clone();
            let warm_hub_for_join = Arc::clone(&warm_hub);
            let backend_for_recording = Arc::clone(&backend);
            let joined = tauri::async_runtime::spawn_blocking(move || {
                let reference_lease = backend_for_recording
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .filter(|_| {
                        matches!(
                            context.output_target,
                            openless_core::DictationOutputTarget::ForegroundApp
                                | openless_core::DictationOutputTarget::Undecided
                        )
                    })
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let mut cold_capture_reservation = cold_capture_reservation;
                let archive_path = archive_path
                    .map_err(|error| {
                        log::warn!("[recordings] archive unavailable; capture continues: {error}")
                    })
                    .ok()
                    .flatten();
                // 调试录音：主档案写处理后（或只勾处理前时写原始），需要对照时
                // 同目录再存一份 `<session>.raw.wav`。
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
                        if let Some(app) = monitor_app {
                            let state = app.state::<crate::commands::MicrophoneMonitorState>();
                            let _operation = state.operation.lock();
                            if let Some(preview) = state.recorder.lock().take() {
                                preview.stop();
                            }
                            warm_hub.end_preview();
                            commit()
                        } else {
                            commit()
                        }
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
                    if let Err(error) = crate::persistence::prune_recordings(
                        recording_plan.retention_days,
                        recording_plan.max_entries,
                    ) {
                        log::warn!("[recordings] prune after promoted capture failed: {error:#}");
                    }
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
                if let Some(cold_capture_hub) = cold_capture_hub {
                    cold_capture_hub.end_cold_capture();
                }
                if !has_warm_capture {
                    if let Some(warm_hub) = resume_warm_hub {
                        warm_hub.resume_after_cold_capture();
                    }
                }
                if let Some(references) = references {
                    references.finish();
                }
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
                    if let Err(error) = backend.configure_voice_activation().await {
                        log::warn!(
                            "[voice-activation] reconfigure after warm fallback release failed: {error}"
                        );
                    }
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
        if request.low_latency {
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
            .clamp(2, 16_000);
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
                "provisional native capture is only enabled for Windows desktop",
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

            {
                if let Some(app) = app.lock().clone() {
                    let state = app.state::<crate::commands::MicrophoneMonitorState>();
                    let _operation = state.operation.lock();
                    let preview = state.recorder.lock().take();
                    if let Some(preview) = preview {
                        preview.stop();
                    }
                }
                warm_hub.end_preview();
            }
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
                if prune_recordings_before_capture {
                    if let Err(error) = crate::persistence::prune_recordings(
                        recording_plan.retention_days,
                        recording_plan.max_entries,
                    ) {
                        log::warn!("[recordings] prune before capture failed: {error:#}");
                    }
                }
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
                let recorder_archive_path = archive_path.clone();
                let reference_lease = backend_for_recording
                    .lock()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                    .filter(|_| {
                        context.output_target == openless_core::DictationOutputTarget::ForegroundApp
                    })
                    .and_then(|backend| crate::dictation_references::start(session_id, &backend));
                let start_result = Recorder::start_with_processing(
                    microphone,
                    consumer,
                    level_handler,
                    recorder_archive_path,
                    recording_plan.audio_processing,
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

type MacLiveCapture = Arc<
    Mutex<
        Option<
            tauri::async_runtime::JoinHandle<Result<crate::host_document::LiveComposition, String>>,
        >,
    >,
>;

/// Native options belong to the target captured at the recording edge, even
/// when Core defers preparing insertion until the recording stops.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrozenNativeInsertionParams {
    macos_newline_mode: openless_core::shared_types::MacosNewlineMode,
    windows_insertion_mode: openless_core::shared_types::WindowsInsertionMode,
    windows_sendinput_newline_mode: openless_core::shared_types::WindowsSendInputNewlineMode,
    windows_composition_input: bool,
    allow_non_tsf_fallback: bool,
    android_insert_strategy: openless_core::shared_types::AndroidInsertStrategy,
    restore_clipboard_after_paste: bool,
    paste_shortcut: openless_core::shared_types::PasteShortcut,
}

impl FrozenNativeInsertionParams {
    fn retains_cleanup_on_terminal_error(&self) -> bool {
        false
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

    live_capture: Option<MacLiveCapture>,
}

#[derive(Default)]
pub(crate) struct VocabPlacementState {
    deliveries: Mutex<
        crate::vocab_card_placement::TargetHandoff<
            SessionId,
            crate::host_document::DeliveredInsertion,
        >,
    >,
    targets: Mutex<
        crate::vocab_card_placement::TargetHandoff<
            SessionId,
            crate::selection::SelectionInsertionTarget,
        >,
    >,
    anchors: Mutex<crate::vocab_card_placement::AnchorRegistry>,
    observed_targets: Mutex<Vec<(u64, crate::selection::SelectionInsertionTarget)>>,
}

fn learning_is_enabled(backend: &BackendSlot) -> bool {
    let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
    backend.is_some_and(|backend| {
        let preferences = backend.get_preferences();
        preferences.vocabulary_learning_enabled
    })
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
        self.observed_targets
            .lock()
            .iter()
            .find(|(key, _)| *key == id)
            .is_some_and(|(_, target)| {
                {
                    crate::host_document::macos::with_frozen_target_read(target, |_| Ok(())).is_ok()
                }
            })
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
        {
            let app = self.app.lock().clone();
            let state = app
                .as_ref()
                .and_then(|app| app.try_state::<VocabPlacementState>());
            let delivery = sink
                .session_id()
                .and_then(|session| state.as_ref()?.deliveries.lock().take(session))
                .filter(|delivery| delivery.matches(&typed_text));
            let id = sink.observation_id();
            if let (Some(state), Some(id), Some(delivery)) = (state.as_ref(), id, delivery.as_ref())
            {
                state.begin(id, Some(&delivery.target));
            }
            drop(state);
            *self.watcher.lock() = delivery.and_then(|delivery| {
                crate::host_document::watch_delivered_edits(
                    delivery,
                    sink.observation_duration(),
                    move |edit| sink.publish_vocabulary_only(edit),
                    move || {
                        if let (Some(app), Some(id)) = (app.as_ref(), id) {
                            if let Some(state) = app.try_state::<VocabPlacementState>() {
                                state.anchors.lock().invalidate(id);
                                state.observed_targets.lock().retain(|(key, _)| *key != id);
                            }
                        }
                    },
                )
            });
            return Ok(());
        }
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

            live_capture: None,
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
            let expected = false;
            assert_eq!(
                params.retains_cleanup_on_terminal_error(),
                expected,
                "{mode:?}"
            );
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
                    ..Default::default()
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
                assert_eq!(policy.allow_streaming, true,);
                assert_eq!(policy.composition_input, false,);
                inserter.frozen_params = None;
                let uncaptured = inserter.resolve_session_policy(&changed, None);
                assert_eq!(uncaptured.allow_streaming, true,);
                assert_eq!(uncaptured.composition_input, false,);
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
            ..Default::default()
        };
        let frozen = FrozenNativeInsertionParams::from_preferences(
            &captured,
            Some("Terminal (com.apple.Terminal)"),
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
        assert_eq!(
            uncaptured,
            FrozenNativeInsertionParams::from_context(&later)
        );
        assert_ne!(uncaptured, frozen);
    }
}

/// Switch ABC only for actual streaming input. A TIS failure is a platform capability
/// downgrade and must not block a one-shot paste that doesn't need TIS; Core reads the
/// supports_streaming receipt and keeps exclusive control of the reconciliation policy.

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

/// Worker creation follows an already completed TIS switch. Roll back that
/// switch on startup failure, retaining the original error if rollback fails.

async fn start_worker_restoring_on_error<P, W, F>(
    previous: P,
    start: impl FnOnce() -> Result<W, BackendError>,
    restore: impl FnOnce(P) -> F,
) -> Result<(P, W), BackendError>
where
    F: std::future::Future<Output = Result<(), BackendError>>,
{
    match start() {
        Ok(worker) => Ok((previous, worker)),
        Err(error) => {
            if let Err(restore_error) = restore(previous).await {
                log::warn!("[core-adapter] restore input source after worker startup failed: {restore_error}");
            }
            Err(error)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacInsertionCompletion {
    Finished(InsertOutcome),
    Cancelled,
}

/// TIS restoration belongs to the terminal effect, never to an individual
/// caller's future. Repeated finish/cancel callers join the same result.

#[derive(Default)]
struct MacInsertionTerminal {
    started: AtomicBool,
    result: std::sync::OnceLock<Result<MacInsertionCompletion, BackendError>>,
    ready: tokio::sync::Notify,
}

impl MacInsertionTerminal {
    fn settle(&self, result: Result<MacInsertionCompletion, BackendError>) {
        if self.result.set(result).is_ok() {
            self.ready.notify_waiters();
        }
    }

    async fn join_or_spawn<F>(
        self: &Arc<Self>,
        effect: impl FnOnce() -> F + Send + 'static,
        spawn: impl FnOnce(BoxFuture<'static, ()>),
    ) -> Result<MacInsertionCompletion, BackendError>
    where
        F: std::future::Future<Output = Result<MacInsertionCompletion, BackendError>>
            + Send
            + 'static,
    {
        if self
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let guard = MacInsertionTerminalGuard(Arc::clone(self));
            spawn(Box::pin(async move {
                guard.settle(effect().await);
            }));
        }
        loop {
            let notified = self.ready.notified();
            if let Some(result) = self.result.get() {
                return result.clone();
            }
            notified.await;
        }
    }
}

struct MacInsertionTerminalGuard(Arc<MacInsertionTerminal>);

impl MacInsertionTerminalGuard {
    fn settle(&self, result: Result<MacInsertionCompletion, BackendError>) {
        self.0.settle(result);
    }
}

impl Drop for MacInsertionTerminalGuard {
    fn drop(&mut self) {
        self.0.settle(Err(BackendError::new(
            BackendErrorCode::Internal,
            "macOS insertion finalization did not complete",
        )));
    }
}

/// Preserve the existing written-text outcome on TIS restoration failure, but
/// always restore after a failed delivery barrier as well. A barrier error must
/// not cause a second insertion of text that may already have been posted.

async fn finish_mac_insertion_after_barrier<B, E, R>(
    barrier: B,
    effect: impl FnOnce() -> E,
    restore: impl FnOnce() -> R,
) -> Result<MacInsertionCompletion, BackendError>
where
    B: std::future::Future<Output = Result<(), BackendError>>,
    E: std::future::Future<Output = Result<MacInsertionCompletion, BackendError>>,
    R: std::future::Future<Output = Result<(), BackendError>>,
{
    let result = match barrier.await {
        Ok(()) => effect().await,
        Err(error) => Err(error),
    };
    if let Err(error) = restore().await {
        log::warn!("[core-adapter] restore input state after insertion failed: {error}");
        if matches!(result, Ok(MacInsertionCompletion::Cancelled)) {
            return Err(error);
        }
    }
    result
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
            self.backend
                .lock()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .map(|backend| freeze(&backend.get_preferences()))
        });
        if crate::selection::selection_insertion_target_is_captured(&insertion_target) {
            if let Some(id) = session_id {
                crate::dictation_references::bind_target(id);
            }
        }

        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                insertion_target: Some(insertion_target.clone()),
                frozen_params: frozen,

                live_capture: None,

                ..self.clone()
            }),
            host_context: Arc::new(TauriHostContextAdapter::for_target(
                insertion_target,
                self.backend.clone(),
            )),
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
        let backend = Arc::clone(&self.backend);
        let insertion_target = self.insertion_target.clone();
        let frozen_params = self.native_params(&context);

        let live_capture = self.live_capture.clone();

        Box::pin(async move {
            // Keep the stable capture-time target while preparing native resources
            // only when this session owns Core's ordered finalization.
            let insertion_target = insertion_target
                .unwrap_or_else(crate::selection::capture_selection_insertion_target);

            let learning_start = if context.insertion.enabled && context.insertion.observe_edits {
                let target = insertion_target.clone();
                let backend = backend.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if !learning_is_enabled(&backend) {
                        return None;
                    }
                    let start = crate::host_document::macos::prepare_edit_delivery(&target);
                    if learning_is_enabled(&backend) {
                        start
                    } else {
                        None
                    }
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };

            let learning_posted = learning_start.as_ref().map(|_| String::new());

            let (app_handle, mut previous_input_source, streaming_ready) = {
                let app_handle = app.lock().clone().ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::InvalidState,
                        "Tauri AppHandle is not bound yet",
                    )
                })?;
                let (previous, streaming_ready) = prepare_streaming_input_source(
                    context.insertion.streaming
                        && !crate::dictation_references::active(session_id)
                        && context.uses_llm_polisher()
                        && !context.insertion.composition_input
                        && openless_core::streaming_insert::streaming_insert_eligible(
                        context.insertion.streaming,
                        context.polish.translation_active,
                        context.polish.chinese_script_preference
                            == openless_core::shared_types::ChineseScriptPreference::Traditional,
                        !context.insertion.allow_streaming,
                    ),
                    || crate::unicode_keystroke::switch_to_ascii(&app_handle),
                )
                .await;
                (app_handle, previous, streaming_ready)
            };

            let cancel_requested = Arc::new(AtomicBool::new(false));

            let streaming_worker = if streaming_ready {
                let (previous, worker) = start_worker_restoring_on_error(
                    previous_input_source,
                    || {
                        crate::macos_streaming_input::MacStreamingInput::spawn(
                            insertion_target.clone(),
                            frozen_params.macos_newline_mode,
                            Arc::clone(&cancel_requested),
                        )
                    },
                    |previous| {
                        let app_handle = &app_handle;
                        async move {
                            crate::unicode_keystroke::restore_input_source(app_handle, previous)
                                .await
                                .map_err(|error| {
                                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                                })
                        }
                    },
                )
                .await?;
                previous_input_source = previous;
                // Keep ABC asserted for every batch: reactivating the target
                // can make macOS re-apply the document's CJK input source.
                crate::unicode_keystroke::set_streaming_ascii_guard(Some(app_handle.clone()));
                Some(worker)
            } else {
                None
            };

            let live_composition = if context.insertion.composition_input
                && context.insertion.enabled
                && !crate::dictation_references::active(session_id)
            {
                let capture = live_capture.and_then(|capture| capture.lock().take());
                match capture {
                    Some(capture) => capture.await.ok().and_then(Result::ok),
                    None => None,
                }
            } else {
                None
            };
            let session = Arc::new(TauriTextInsertionSession {
                session_id,
                backend,
                context,
                insertion_target,
                frozen_params,
                finished: Arc::new(AtomicBool::new(false)),

                learning_start: Arc::new(Mutex::new(learning_start)),

                learning_posted: Arc::new(Mutex::new(learning_posted)),

                app: app_handle,

                previous_input_source: Arc::new(Mutex::new(previous_input_source)),

                streaming_ready,

                streaming_worker,

                cancel_requested,

                terminal: Arc::new(MacInsertionTerminal::default()),

                live_composition: Arc::new(Mutex::new(live_composition)),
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

    learning_start: Arc<Mutex<Option<crate::host_document::LearningStart>>>,

    learning_posted: Arc<Mutex<Option<String>>>,

    app: AppHandle,

    previous_input_source: Arc<Mutex<Option<crate::unicode_keystroke::PreviousInputSource>>>,

    streaming_ready: bool,

    streaming_worker: Option<crate::macos_streaming_input::MacStreamingInput>,

    cancel_requested: Arc<AtomicBool>,

    terminal: Arc<MacInsertionTerminal>,

    live_composition: Arc<Mutex<Option<crate::host_document::LiveComposition>>>,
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
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "materials require ordered final delivery",
            ));
        }

        {
            // A write future may have been created before a terminal caller
            // sealed the session but only polled afterwards.
            if self.finished.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "text insertion session is closed",
                ));
            }
            let worker = self.streaming_worker.as_ref().ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Unsupported,
                    "macOS streaming insertion is unavailable",
                )
            })?;
            let result = worker.write(text.clone()).await;
            if let Ok(result) = &result {
                let mut posted = self.learning_posted.lock();
                if let Some(body) = posted.as_mut() {
                    body.extend(text.chars().take(result.written_chars));
                    if body.encode_utf16().count()
                        > openless_core::host_document::RangeObservation::MAX_INSERTION_UTF16
                    {
                        *posted = None;
                    }
                }
            } else {
                *self.learning_posted.lock() = None;
            }
            result
        }
    }

    async fn insert_final(&self, text: String) -> Result<InsertOutcome, BackendError> {
        {
            let parts = crate::dictation_references::delivery_plan(self.session_id, &text);
            if let Some(parts) = crate::insertion::material_delivery::prepare(parts, || {
                self.restore_insertion_target()
            })? {
                let target = self.insertion_target.clone();
                let restore = self.frozen_params.restore_clipboard_after_paste;
                let shortcut = self.frozen_params.paste_shortcut;
                return tauri::async_runtime::spawn_blocking(move || {
                    if crate::selection::selection_insertion_target_is_cancelled(&target) {
                        return Err(BackendError::new(
                            BackendErrorCode::Cancelled,
                            "dictation was cancelled before material delivery",
                        ));
                    }
                    if !crate::selection::material_insertion_target_is_current(&target) {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidState,
                            "original material target changed",
                        )
                        .target_unavailable());
                    }
                    let continuity = crate::insertion::material_delivery::TargetContinuity::new(
                        crate::host_document::focused_input_position(),
                        || crate::selection::material_insertion_target_is_current(&target),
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
                    BackendError::new(BackendErrorCode::Internal, error.to_string())
                })?;
            }
        }

        if let Err(error) = self.restore_insertion_target() {
            // When the original target is unavailable, copy only — never paste or send keystrokes to the current focus.

            {
                log::warn!("[core-adapter] copying transcript to clipboard: {error}");
                return self.copy_fallback(text).await;
            }
        }

        {
            let restore = self.frozen_params.restore_clipboard_after_paste;
            let shortcut = self.frozen_params.paste_shortcut;
            tauri::async_runtime::spawn_blocking(move || {
                // Stable ordinary paste treats successful dispatch as delivery on macOS.
                // Keep the shared clipboard lease and restore protection for every app path.
                let status = crate::insertion::TextInserter::new().insert(&text, restore, shortcut);

                let status = if status == crate::types::InsertStatus::PasteSent {
                    crate::types::InsertStatus::Inserted
                } else {
                    status
                };
                map_insert_status(status)
            })
            .await
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    format!("join Tauri insertion task: {error}"),
                )
            })?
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
        {
            // Drop the guard first or it would fight the restore below.
            crate::unicode_keystroke::set_streaming_ascii_guard::<tauri::Wry>(None);
            let previous_input_source = self.previous_input_source.lock().take();
            crate::unicode_keystroke::restore_input_source(&self.app, previous_input_source)
                .await
                .map_err(|error| {
                    BackendError::new(BackendErrorCode::Platform, error.to_string())
                })?;
        }
        Ok(())
    }

    async fn publish_learning_delivery(&self, suffix: &str) {
        let start = self.learning_start.lock().take();
        let posted = self.learning_posted.lock().take();
        let (Some(start), Some(mut posted)) = (start, posted) else {
            return;
        };
        if self.cancel_requested.load(Ordering::Acquire) || !learning_is_enabled(&self.backend) {
            return;
        }
        posted.push_str(suffix);
        let target = self.insertion_target.clone();
        let backend = self.backend.clone();
        let cancelled = self.cancel_requested.clone();
        let delivered = tauri::async_runtime::spawn_blocking(move || {
            if cancelled.load(Ordering::Acquire) || !learning_is_enabled(&backend) {
                return None;
            }
            let delivery =
                crate::host_document::macos::complete_edit_delivery(target, start, posted);
            if cancelled.load(Ordering::Acquire) || !learning_is_enabled(&backend) {
                None
            } else {
                delivery
            }
        })
        .await
        .ok()
        .flatten();
        if let Some(delivery) = delivered {
            if let Some(state) = self.app.try_state::<VocabPlacementState>() {
                state.deliveries.lock().remember(self.session_id, delivery);
            }
        }
    }

    async fn finalize_mac(
        self,
        final_text: Option<String>,
    ) -> Result<MacInsertionCompletion, BackendError> {
        self.finished.store(true, Ordering::Release);
        if final_text.is_none() {
            // Separate from the normal finished latch: normal finish must not
            // cancel Write commands already accepted by the worker's queue.
            self.cancel_requested.store(true, Ordering::Release);
        }
        let terminal = Arc::clone(&self.terminal);
        terminal
            .join_or_spawn(
                move || async move {
                    let worker = self.streaming_worker.clone();
                    let session = &self;
                    let learning_suffix = final_text.clone();
                    let result = finish_mac_insertion_after_barrier(
                        async move {
                            match worker {
                                Some(worker) => worker.finish().await,
                                None => Ok(()),
                            }
                        },
                        move || async move {
                            if session.cancel_requested.load(Ordering::Acquire) {
                                return Ok(MacInsertionCompletion::Cancelled);
                            }
                            finish_mac_final_text(final_text, |text| session.insert_final(text))
                                .await
                        },
                        || session.restore_platform_state(),
                    )
                    .await;
                    if matches!(
                        &result,
                        Ok(MacInsertionCompletion::Finished(InsertOutcome::Inserted))
                    ) {
                        if let Some(suffix) = learning_suffix {
                            session.publish_learning_delivery(&suffix).await;
                        }
                    }
                    result
                },
                |task| {
                    tauri::async_runtime::spawn(task);
                },
            )
            .await
    }
}

/// Core passes only the undelivered suffix here; an empty suffix is already delivered.
/// Final delivery must not probe AX composition support or replace earlier streamed text.

async fn finish_mac_final_text<F>(
    text: Option<String>,
    insert: impl FnOnce(String) -> F,
) -> Result<MacInsertionCompletion, BackendError>
where
    F: std::future::Future<Output = Result<InsertOutcome, BackendError>>,
{
    match text {
        Some(text) if !text.is_empty() => insert(text).await.map(MacInsertionCompletion::Finished),
        Some(_) => Ok(MacInsertionCompletion::Finished(InsertOutcome::Inserted)),
        None => Ok(MacInsertionCompletion::Cancelled),
    }
}

fn replace_live_composition(
    slot: &mut Option<crate::host_document::LiveComposition>,
    text: &str,
) -> Result<(), String> {
    replace_unwritten_target(
        slot,
        text,
        crate::host_document::LiveComposition::capture,
        |live, value| live.replace(value),
        |live| live.has_written(),
    )
}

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
            self.streaming_ready
        }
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

    fn update_composition(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            if session.finished.load(Ordering::Acquire) {
                return Err(BackendError::new(
                    BackendErrorCode::Cancelled,
                    "live input is closed",
                ));
            }
            tauri::async_runtime::spawn_blocking(move || {
                let mut live = session.live_composition.lock();
                match replace_live_composition(&mut live, &text) {
                    Err(_) if live.as_ref().is_none_or(|target| !target.has_written()) => Ok(()),
                    result => result,
                }
            })
            .await
            .map_err(|e| BackendError::new(BackendErrorCode::Platform, e.to_string()))?
            .map_err(|e| BackendError::new(BackendErrorCode::Platform, e))
        })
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
                match session.finalize_mac(Some(final_text)).await? {
                    MacInsertionCompletion::Finished(outcome) => Ok(outcome),
                    MacInsertionCompletion::Cancelled => Err(BackendError::new(
                        BackendErrorCode::Cancelled,
                        "text insertion session was cancelled before completion",
                    )),
                }
            }
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            {
                session.finalize_mac(None).await.map(|_| ())
            }
        })
    }
}

#[cfg(test)]
mod mac_insertion_lifecycle_tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires the consented P6 original-editor fixture and Accessibility; no model"]
    async fn real_host_document_capture_uses_the_frozen_original_range_and_live_opt_in() {
        use openless_core::HostContextAdapter;
        assert!(
            std::env::var("OPENLESS_P6_CONTROLLED_EDITOR").as_deref() == Ok("1"),
            "open the dedicated editor fixture described in p6-context-acceptance.md"
        );
        let data = tempfile::tempdir().unwrap();
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: data.path().into(),
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let mut prefs = backend.get_preferences();
        prefs.cursor_context_enabled = true;
        backend
            .update_settings(
                prefs.clone(),
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        let slot = backend_slot();
        *slot.lock() = Some(Arc::downgrade(&backend));
        let target = crate::selection::capture_selection_insertion_target();
        let host = TauriHostContextAdapter::for_target(target, slot);
        let document = host
            .capture_document_context()
            .await
            .expect("controlled AX context unavailable");
        // Boolean assertions never print a real editor's text on failure.
        assert!(document.before.ends_with("P6_BEFORE "));
        assert!(document.selection == "P6_SELECTED");
        assert!(document.after.strip_prefix(" P6_AFTER").is_some());
        prefs.cursor_context_enabled = false;
        backend
            .update_settings(
                prefs,
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        assert!(host.capture_document_context().await.is_none());
    }

    fn spawn(task: BoxFuture<'static, ()>) {
        tokio::spawn(task);
    }

    #[tokio::test]
    async fn final_text_uses_normal_delivery() {
        let calls = Mutex::new(Vec::new());
        let result = finish_mac_final_text(Some("final text".to_string()), |text| async {
            calls.lock().push(text);
            Ok(InsertOutcome::Inserted)
        })
        .await
        .unwrap();
        assert_eq!(
            result,
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(*calls.lock(), ["final text"]);
    }

    #[tokio::test]
    async fn fully_streamed_text_finishes_without_an_ax_probe_or_second_insertion() {
        let result = finish_mac_final_text(Some(String::new()), |_| async {
            panic!("already delivered text must not invoke insertion or clipboard fallback")
        })
        .await
        .unwrap();
        assert_eq!(
            result,
            MacInsertionCompletion::Finished(InsertOutcome::Inserted)
        );
        assert_eq!(
            finish_mac_final_text(None, |_| async {
                panic!("cancelled text must not invoke insertion")
            })
            .await
            .unwrap(),
            MacInsertionCompletion::Cancelled
        );
    }

    #[tokio::test]
    async fn worker_start_failure_restores_the_previous_source_once() {
        let restored = Arc::new(Mutex::new(Vec::new()));
        let error = BackendError::new(BackendErrorCode::Platform, "worker unavailable");
        let result = start_worker_restoring_on_error(
            7,
            || Err::<(), _>(error.clone()),
            |token| {
                let restored = &restored;
                async move {
                    restored.lock().push(token);
                    Ok(())
                }
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*restored.lock(), [7]);
        assert_eq!(
            start_worker_restoring_on_error(
                8,
                || Ok(9),
                |_| async {
                    panic!("successful startup must retain the source for terminal cleanup")
                }
            )
            .await
            .unwrap(),
            (8, 9)
        );
    }

    #[tokio::test]
    async fn failed_barrier_skips_insertion_but_still_restores() {
        let actions = Mutex::new(Vec::new());
        let error = BackendError::new(BackendErrorCode::Internal, "worker stopped");
        let result = finish_mac_insertion_after_barrier(
            async {
                actions.lock().push("barrier");
                Err(error.clone())
            },
            || async { panic!("uncertain posted input must not be inserted again") },
            || async {
                actions.lock().push("restore");
                Ok(())
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*actions.lock(), ["barrier", "restore"]);
    }

    #[tokio::test]
    async fn failed_final_insertion_still_restores_and_preserves_its_error() {
        let actions = Mutex::new(Vec::new());
        let error = BackendError::new(BackendErrorCode::Platform, "target unavailable");
        let result = finish_mac_insertion_after_barrier(
            async {
                actions.lock().push("barrier");
                Ok(())
            },
            || async {
                actions.lock().push("insert");
                Err(error.clone())
            },
            || async {
                actions.lock().push("restore");
                Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "TIS unavailable",
                ))
            },
        )
        .await;
        assert_eq!(result.unwrap_err(), error);
        assert_eq!(*actions.lock(), ["barrier", "insert", "restore"]);
    }

    #[tokio::test]
    async fn restoration_error_keeps_written_outcome_but_is_reported_on_cancel() {
        let error = BackendError::new(BackendErrorCode::Platform, "TIS unavailable");
        let completed = MacInsertionCompletion::Finished(InsertOutcome::Inserted);
        assert_eq!(
            finish_mac_insertion_after_barrier(
                async { Ok(()) },
                || async { Ok(completed) },
                || async { Err(error.clone()) },
            )
            .await
            .unwrap(),
            completed
        );
        assert_eq!(
            finish_mac_insertion_after_barrier(
                async { Ok(()) },
                || async { Ok(MacInsertionCompletion::Cancelled) },
                || async { Err(error.clone()) },
            )
            .await
            .unwrap_err(),
            error
        );
    }

    async fn assert_terminal_join(completion: MacInsertionCompletion, drop_first: bool) {
        let terminal = Arc::new(MacInsertionTerminal::default());
        let actions = Arc::new(Mutex::new(Vec::new()));
        let entered = Arc::new(tokio::sync::Semaphore::new(0));
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let observed = Arc::clone(&actions);
        let start = Arc::clone(&entered);
        let gate = Arc::clone(&release);
        let mut first = Box::pin(terminal.join_or_spawn(
            move || async move {
                let observed = &observed;
                finish_mac_insertion_after_barrier(
                    async {
                        observed.lock().push("barrier started");
                        start.add_permits(1);
                        gate.acquire().await.unwrap().forget();
                        observed.lock().push("barrier drained");
                        Ok(())
                    },
                    || async {
                        observed.lock().push("effect");
                        Ok(completion)
                    },
                    || async {
                        observed.lock().push("source restored");
                        Ok(())
                    },
                )
                .await
            },
            spawn,
        ));
        assert!(futures_util::poll!(first.as_mut()).is_pending());
        entered.acquire().await.unwrap().forget();
        assert_eq!(*actions.lock(), ["barrier started"]);
        let mut second = std::pin::pin!(terminal.join_or_spawn(
            || async { panic!("duplicate terminal call must not repeat effects") },
            spawn,
        ));
        assert!(futures_util::poll!(second.as_mut()).is_pending());
        let first = if drop_first {
            drop(first);
            None
        } else {
            Some(first)
        };
        release.add_permits(1);
        assert_eq!(second.await.unwrap(), completion);
        if let Some(first) = first {
            assert_eq!(first.await.unwrap(), completion);
        }
        assert_eq!(
            *actions.lock(),
            [
                "barrier started",
                "barrier drained",
                "effect",
                "source restored"
            ]
        );
    }

    #[tokio::test]
    async fn repeated_finish_and_cancel_wait_for_the_same_terminal_barrier() {
        for completion in [
            MacInsertionCompletion::Finished(InsertOutcome::Inserted),
            MacInsertionCompletion::Cancelled,
        ] {
            assert_terminal_join(completion, false).await;
        }
    }

    #[tokio::test]
    async fn dropping_the_initial_terminal_future_does_not_skip_restore() {
        for completion in [
            MacInsertionCompletion::Finished(InsertOutcome::Inserted),
            MacInsertionCompletion::Cancelled,
        ] {
            assert_terminal_join(completion, true).await;
        }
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

    document_range: Option<(u64, u64)>,

    backend: BackendSlot,
}

impl TauriHostContextAdapter {
    fn for_target(
        target: crate::selection::SelectionInsertionTarget,
        backend: BackendSlot,
    ) -> Self {
        let document_range = crate::selection::target_identity(&target)
            .and_then(|identity| identity.selection)
            .filter(|range| range.unit == openless_core::host_document::target::HostTextUnit::Utf16)
            .map(|range| (range.start, range.length));
        Self {
            target: Some(target),

            document_range,

            backend,
        }
    }
}

impl openless_core::HostContextAdapter for TauriHostContextAdapter {
    fn capture_document_context(
        &self,
    ) -> BoxFuture<'static, Option<openless_core::host_document::CursorContext>> {
        let target = self.target.clone();
        let range = self.document_range;
        let backend = self.backend.clone();
        Box::pin(async move {
            let (target, range) = (target?, range?);
            tokio::time::timeout(
                std::time::Duration::from_millis(900),
                tauri::async_runtime::spawn_blocking(move || {
                    let allowed = || {
                        let backend = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
                        backend
                            .is_some_and(|backend| backend.get_preferences().cursor_context_enabled)
                    };
                    if !allowed() {
                        return None;
                    }
                    let context = crate::host_document::macos::capture_document_context(
                        &target,
                        range,
                        crate::host_document::DEFAULT_BUDGET_CHARS,
                    );
                    if allowed() {
                        context
                    } else {
                        None
                    }
                }),
            )
            .await
            .ok()?
            .ok()
            .flatten()
        })
    }

    fn capture_input_location(&self) -> BoxFuture<'static, Option<String>> {
        let target = self.target.clone();
        Box::pin(async move {
            let target = target?;
            tauri::async_runtime::spawn_blocking(move || {
                crate::browser_scene::input_kind(&target)?
                    .location()
                    .map(str::to_owned)
            })
            .await
            .ok()
            .flatten()
        })
    }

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
            tauri::async_runtime::spawn_blocking(move || crate::selection::validate_target(&target))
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
                None => crate::coordinator::capture_frontmost_app(),
            };

            // macOS text is read only through the structured frozen-owner
            // method. Failure must not retry via a freshly focused element.

            let cursor_context = {
                let _ = include_cursor;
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
    qa_context: Arc<crate::qa_adapter::TauriQaHostContext>,
}

impl TauriHostActions {
    pub(crate) fn new(
        app: AppHandleSlot,
        qa_context: Arc<crate::qa_adapter::TauriQaHostContext>,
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
                crate::show_less_computer_window(&app).map_err(map_tauri_error)?;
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
                crate::prepare_for_restart();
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

    #[test]
    #[ignore = "requires the foreground disposable native-live-input-fixture app"]
    fn live_input_captures_late_focused_native_editor() {
        let (_, bundle) = crate::selection::current_front_app_parts();
        assert_eq!(bundle.as_deref(), Some("org.openless.live-input-fixture"));
        let mut slot = None;
        super::replace_live_composition(&mut slot, "实时原文").unwrap();
        let mut live = slot.expect("captured live editor");
        assert!(live.has_written());
        live.cancel().unwrap();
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

    #[derive(Default)]
    struct TestSelectionPlatformBridge {
        capture_calls: std::sync::atomic::AtomicUsize,
        apply_calls: Mutex<Vec<(String, String, bool)>>,
        revert_calls: Mutex<usize>,
        protect_calls: Mutex<Vec<String>>,
        capture_pause: Mutex<Option<(Arc<tokio::sync::Notify>, std::sync::mpsc::Receiver<()>)>>,
    }

    impl SelectionPlatformBridge for TestSelectionPlatformBridge {
        fn capture(
            &self,
        ) -> Result<
            (
                openless_core::SelectionCapture,
                crate::selection::SelectionInsertionTarget,
            ),
            BackendError,
        > {
            self.capture_calls
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let pause = self.capture_pause.lock().take();
            if let Some((entered, release)) = pause {
                entered.notify_one();
                release
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::Platform,
                            "fixture capture release timed out",
                        )
                    })?;
            }
            Ok((
                openless_core::SelectionCapture {
                    text: "source".to_string(),
                    source_app: Some("Editor".to_string()),
                },
                crate::selection::SelectionInsertionTarget::default(),
            ))
        }

        fn protect_original(
            &self,
            target: &crate::selection::SelectionInsertionTarget,
            text: &str,
        ) -> Result<(), BackendError> {
            assert!(!target.cancelled.load(Ordering::Acquire));
            self.protect_calls.lock().push(text.to_string());
            *target.original_clipboard.lock() = Some(1);
            Ok(())
        }

        fn apply(
            &self,
            _target: &crate::selection::SelectionInsertionTarget,
            source_text: &str,
            replacement_text: &str,
            reactivate: bool,
        ) -> Result<InsertOutcome, BackendError> {
            self.apply_calls.lock().push((
                source_text.to_string(),
                replacement_text.to_string(),
                reactivate,
            ));
            Ok(InsertOutcome::Inserted)
        }

        fn revert(
            &self,
            _target: &crate::selection::SelectionInsertionTarget,
        ) -> Result<InsertOutcome, BackendError> {
            *self.revert_calls.lock() += 1;
            Ok(InsertOutcome::Inserted)
        }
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

    #[tokio::test]
    async fn legacy_runtime_rejects_prepare_and_preload_without_any_engine() {
        use openless_core::{LocalAsrRuntime, LocalAsrTarget, ModelRuntimeAdapter};
        let adapter = TauriLocalAsrRuntimeAdapter;
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b").unwrap();
        let error = adapter
            .prepare(
                target.clone(),
                openless_core::FoundryRuntimeSource::Auto,
                PathBuf::new(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
        let error = adapter
            .preload(target, PathBuf::new(), "local-qwen3-c".into())
            .await
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Unsupported);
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

    #[tokio::test]
    async fn cancelled_selection_target_rejects_an_unpolled_apply() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();

        let pending_apply = openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            session_id,
            "source".to_string(),
            "replacement".to_string(),
        );
        openless_core::SelectionRuntimeAdapter::cancel(&runtime, session_id)
            .await
            .unwrap();

        let error = pending_apply.await.unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(bridge.apply_calls.lock().is_empty());
    }

    #[tokio::test]
    async fn direct_selection_apply_does_not_reactivate_the_capture_target() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();

        openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            session_id,
            "source".to_string(),
            "replacement".to_string(),
        )
        .await
        .unwrap();

        assert_eq!(
            bridge.apply_calls.lock().as_slice(),
            &[("source".to_string(), "replacement".to_string(), false)]
        );
    }

    #[tokio::test]
    async fn a_new_selection_capture_invalidates_the_previous_target() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let previous_session = SessionId::new();
        let current_session = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, previous_session, None)
            .await
            .unwrap();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, current_session, None)
            .await
            .unwrap();

        let error = openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            previous_session,
            "source".to_string(),
            "stale replacement".to_string(),
        )
        .await
        .unwrap_err();

        assert_eq!(error.code, BackendErrorCode::Cancelled);
        assert!(bridge.apply_calls.lock().is_empty());
    }

    #[tokio::test]
    async fn preview_selection_apply_reactivates_the_capture_target() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();
        openless_core::SelectionRuntimeAdapter::prepare_preview(&runtime, session_id)
            .await
            .unwrap();

        openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            session_id,
            "source".to_string(),
            "replacement".to_string(),
        )
        .await
        .unwrap();

        assert_eq!(
            bridge.apply_calls.lock().as_slice(),
            &[("source".to_string(), "replacement".to_string(), true)]
        );
    }

    #[tokio::test]
    async fn cancelled_selection_target_rejects_apply_and_revert() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();
        openless_core::SelectionRuntimeAdapter::cancel(&runtime, session_id)
            .await
            .unwrap();

        let apply_error = openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            session_id,
            "source".to_string(),
            "replacement".to_string(),
        )
        .await
        .unwrap_err();
        let revert_error = openless_core::SelectionRuntimeAdapter::revert(&runtime, session_id)
            .await
            .unwrap_err();

        assert_eq!(apply_error.code, BackendErrorCode::Cancelled);
        assert_eq!(revert_error.code, BackendErrorCode::Cancelled);
        assert!(bridge.apply_calls.lock().is_empty());
        assert_eq!(*bridge.revert_calls.lock(), 0);
    }

    #[tokio::test]
    async fn duplicate_selection_capture_does_not_replace_the_original_target() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();

        let error = openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap_err();
        openless_core::SelectionRuntimeAdapter::apply(
            &runtime,
            session_id,
            "source".to_string(),
            "replacement".to_string(),
        )
        .await
        .expect("the original target should remain active");

        assert_eq!(error.code, BackendErrorCode::Busy);
        assert_eq!(
            bridge
                .capture_calls
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );
        assert_eq!(bridge.apply_calls.lock().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn cancelled_core_begin_cannot_arrive_after_b_and_replace_its_reservation() {
        use openless_core::{
            SelectionCapture, SelectionCaptureAuthorization, SelectionPhase,
            SelectionPolishOutputMode, SelectionPolishRequest, SelectionRuntimeAdapter,
        };
        // Pause before the real adapter sees A. Pausing bridge.capture would
        // already have reserved A and would miss the Core -> host admission gap.
        struct BeforeHost {
            runtime: Arc<TauriSelectionRuntime>,
            pause: Mutex<Option<(Arc<tokio::sync::Notify>, std::sync::mpsc::Receiver<()>)>>,
        }
        impl SelectionRuntimeAdapter for BeforeHost {
            fn capture(
                &self,
                id: SessionId,
                text: Option<String>,
            ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
                self.runtime.capture(id, text)
            }
            fn capture_authorized(
                &self,
                id: SessionId,
                text: Option<String>,
                admission: SelectionCaptureAuthorization,
            ) -> BoxFuture<'static, Result<SelectionCapture, BackendError>> {
                let pause = self.pause.lock().take();
                if let Some((entered, release)) = pause {
                    entered.notify_one();
                    if release
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .is_err()
                    {
                        return Box::pin(async {
                            Err(BackendError::new(
                                BackendErrorCode::Internal,
                                "fixture admission timeout",
                            ))
                        });
                    }
                }
                self.runtime.capture_authorized(id, text, admission)
            }
            fn protect_original(
                &self,
                id: SessionId,
                text: String,
            ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
                self.runtime.protect_original(id, text)
            }
            fn prepare_preview(
                &self,
                id: SessionId,
            ) -> BoxFuture<'static, Result<(), BackendError>> {
                self.runtime.prepare_preview(id)
            }
            fn apply(
                &self,
                id: SessionId,
                source: String,
                replacement: String,
            ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
                self.runtime.apply(id, source, replacement)
            }
            fn revert(
                &self,
                id: SessionId,
            ) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
                self.runtime.revert(id)
            }
            fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
                self.runtime.cancel(id)
            }
        }

        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = Arc::new(TauriSelectionRuntime::with_bridge(bridge.clone()));
        let entered = Arc::new(tokio::sync::Notify::new());
        let (release, released) = std::sync::mpsc::channel();
        let adapter = Arc::new(BeforeHost {
            runtime: runtime.clone(),
            pause: Mutex::new(Some((entered.clone(), released))),
        });
        let directory = tempfile::tempdir().unwrap();
        let mut dependencies = openless_core::BackendDependencies::unsupported();
        dependencies.selection_runtime = Some(adapter);
        dependencies.selection_polisher = Some(Arc::new(
            openless_core::testing::FixtureTextPolisher::successful("B result"),
        ));
        dependencies.host_actions = Arc::new(openless_core::NoopHostActions);
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: directory.path().to_path_buf(),
                    ..Default::default()
                },
                dependencies,
            )
            .unwrap(),
        );
        let mut preferences = backend.get_preferences();
        preferences.selection_polish_output_mode = SelectionPolishOutputMode::PreviewConfirm;
        backend
            .update_settings(
                preferences,
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        backend.start().await.unwrap();
        let mut events = backend.subscribe();
        let selection = backend.services().selection.clone();
        let a = tokio::spawn(async move {
            selection
                .begin_polish(SelectionPolishRequest {
                    selected_text: None,
                    mode: openless_core::PolishMode::Light,
                    instruction: None,
                })
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), entered.notified())
            .await
            .unwrap();
        // Core is accessible while an arbitrary adapter callback is blocked:
        // no Core state lock is held across that callback.
        let snapshot_a = backend.services().selection.snapshot().await.unwrap();
        let a_id = snapshot_a.session_id.unwrap();
        assert_eq!(snapshot_a.phase, SelectionPhase::Capturing);
        let mut published_a = false;
        while let Ok(event) = events.try_recv() {
            if let openless_core::BackendEventKind::SelectionStateChanged(snapshot) = event.kind {
                published_a |= snapshot.session_id == Some(a_id)
                    && snapshot.phase == SelectionPhase::Capturing;
            }
        }
        assert!(published_a);
        assert!(
            runtime.targets.lock().is_empty(),
            "A has not reached host reservation"
        );
        backend
            .services()
            .selection
            .cancel(Some(a_id))
            .await
            .unwrap();

        let b_id = backend
            .services()
            .selection
            .begin_polish(SelectionPolishRequest {
                selected_text: None,
                mode: openless_core::PolishMode::Light,
                instruction: None,
            })
            .await
            .unwrap();
        assert_ne!(a_id, b_id);
        assert!(runtime.targets.lock().get(&b_id).unwrap().ready.is_some());
        // Only now let the cancelled A actually call the real host adapter.
        release.send(()).unwrap();
        assert_eq!(
            tokio::time::timeout(std::time::Duration::from_secs(2), a)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        assert!(runtime.targets.lock().get(&b_id).is_some_and(|slot| {
            slot.ready.is_some() && !slot.cancelled.load(Ordering::Acquire)
        }));
        assert_eq!(
            runtime.next_capture_generation.load(Ordering::Relaxed),
            2,
            "revoked A must not even allocate another host generation"
        );
        assert_eq!(bridge.capture_calls.load(Ordering::Acquire), 1);
        assert_eq!(bridge.protect_calls.lock().as_slice(), ["source"]);
        let before = backend.list_history().unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].id, b_id.to_string());
        assert_eq!(before[0].raw_transcript, "source");
        assert_eq!(before[0].final_text, "B result");
        backend
            .services()
            .selection
            .confirm(b_id, None)
            .await
            .unwrap();
        assert!(backend
            .services()
            .selection
            .confirm(b_id, None)
            .await
            .is_err());
        assert_eq!(
            bridge.apply_calls.lock().as_slice(),
            [("source".to_string(), "B result".to_string(), true)]
        );
        let history = backend.list_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].raw_transcript, before[0].raw_transcript);
        assert_eq!(history[0].final_text, before[0].final_text);
        backend.shutdown().await.unwrap();
        drop(backend);
        drop(directory);
    }

    #[tokio::test]
    async fn cancelled_late_selection_capture_cannot_overwrite_the_new_session() {
        use openless_core::SelectionRuntimeAdapter;
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let entered = Arc::new(tokio::sync::Notify::new());
        let (release, released) = std::sync::mpsc::channel();
        *bridge.capture_pause.lock() = Some((entered.clone(), released));
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let a = SessionId::new();
        let b = SessionId::new();
        let pending_a = tokio::spawn(runtime.capture(a, None));
        tokio::time::timeout(std::time::Duration::from_secs(2), entered.notified())
            .await
            .unwrap();
        let unpolled_cancel = runtime.cancel(a);
        runtime.capture(b, None).await.unwrap();
        release.send(()).unwrap();
        let error = tokio::time::timeout(std::time::Duration::from_secs(2), pending_a)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Cancelled);
        unpolled_cancel.await.unwrap();
        runtime
            .protect_original(b, "B original".into())
            .await
            .unwrap();
        runtime
            .apply(b, "source".into(), "B result".into())
            .await
            .unwrap();
        assert_eq!(bridge.protect_calls.lock().as_slice(), ["B original"]);
        assert_eq!(
            bridge.apply_calls.lock().as_slice(),
            [("source".to_string(), "B result".to_string(), false)]
        );
        assert_eq!(
            runtime
                .protect_original(a, "late A".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
    }

    #[tokio::test]
    async fn selection_protection_missing_pending_or_cancelled_never_reaches_the_bridge() {
        use openless_core::SelectionRuntimeAdapter;
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let missing = SessionId::new();
        assert_eq!(
            runtime
                .protect_original(missing, "missing".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        let pending = runtime.capture(missing, None);
        assert_eq!(
            runtime
                .protect_original(missing, "pending".into())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Cancelled
        );
        let pending_cancel = runtime.cancel(missing);
        assert_eq!(pending.await.unwrap_err().code, BackendErrorCode::Cancelled);
        pending_cancel.await.unwrap();
        assert_eq!(bridge.capture_calls.load(Ordering::Acquire), 0);
        runtime.capture(missing, None).await.unwrap();
        let queued_copy = runtime.protect_original(missing, "cancelled".into());
        // Invalidation cannot depend on polling the completion future.
        let unpolled_cancel = runtime.cancel(missing);
        assert_eq!(
            queued_copy.await.unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        unpolled_cancel.await.unwrap();
        assert!(bridge.protect_calls.lock().is_empty());
    }

    #[tokio::test]
    async fn dropping_an_old_capture_reservation_does_not_discard_a_new_target() {
        use openless_core::SelectionRuntimeAdapter;
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let a = runtime.capture(SessionId::new(), None);
        let b = SessionId::new();
        runtime.capture(b, None).await.unwrap();
        drop(a);
        runtime
            .apply(b, "source".into(), "new result".into())
            .await
            .unwrap();
        assert_eq!(bridge.apply_calls.lock().len(), 1);
        assert_eq!(bridge.capture_calls.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn selection_revert_is_delegated_once_to_the_platform_bridge() {
        let bridge = Arc::new(TestSelectionPlatformBridge::default());
        let runtime = TauriSelectionRuntime::with_bridge(bridge.clone());
        let session_id = SessionId::new();
        openless_core::SelectionRuntimeAdapter::capture(&runtime, session_id, None)
            .await
            .unwrap();

        let outcome = openless_core::SelectionRuntimeAdapter::revert(&runtime, session_id)
            .await
            .unwrap();

        assert_eq!(outcome, InsertOutcome::Inserted);
        assert_eq!(*bridge.revert_calls.lock(), 1);
    }
}
