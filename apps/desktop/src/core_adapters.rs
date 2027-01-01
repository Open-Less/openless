use crate::desktop_host::{self, runtime, AppHandle, WindowActions};
use crate::recorder::{
    warm_capture_hub, AudioConsumer as NativeAudioConsumer, AudioConsumerFanout, Recorder,
    RecorderError, StagedRecorder, WarmActiveCapture, WarmCaptureHub, WarmStagedRecorder,
    STAGED_CAPTURE_MAX_BYTES,
};
use futures_util::future::BoxFuture;
use openless_core::{
    ActiveRecording, AudioConsumer as CoreAudioConsumer, AudioRecorder, AudioRecorderRouter,
    BackendError, BackendErrorCode, CaptureStartRequest, CapturedTextTarget, DictationContext,
    DictationEngine, EditObservationAdapter, EditObservationSink, ExternalAudioRecorder,
    InsertOutcome, InsertWriteResult, PendingAudioCapture, RecordingArchive, RecordingProgressSink,
    SessionId, TextInserter as CoreTextInserter, TextInsertionSession, TextPolisher,
    TranscriptionEngine,
};
use parking_lot::Mutex;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

mod capture;
#[cfg_attr(target_os = "macos", path = "core_adapters/macos.rs")]
#[cfg_attr(windows, path = "core_adapters/windows.rs")]
mod native;
mod selection_runtime;
mod services;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use native::finish_live_fixture_twice;
#[cfg(windows)]
pub(crate) use native::VocabPlacementState;
use selection_runtime::NativeSelectionRuntime;
use services::{NativePlatformApi, NativeRemoteInputRuntimeAdapter};

pub(crate) type AppHandleSlot = Arc<Mutex<Option<AppHandle>>>;

pub(crate) fn app_handle_slot() -> AppHandleSlot {
    Arc::new(Mutex::new(None))
}

pub(crate) type BackendSlot = Arc<Mutex<Option<std::sync::Weak<openless_core::OpenLessBackend>>>>;

pub(crate) fn backend_slot() -> BackendSlot {
    Arc::new(Mutex::new(None))
}

struct NativeTaskSpawner;

impl openless_core::TaskSpawner for NativeTaskSpawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        runtime::spawn(task);
    }
}

pub(crate) fn backend_dependencies(
    app: AppHandleSlot,
    backend: BackendSlot,
    preferences: Arc<openless_core::PreferencesStore>,
    model_base: &str,
    usage_recorder: Option<Arc<openless_core::usage_ledger::UsageRecorder>>,
    hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
    clipboard: crate::insertion::Clipboard,
) -> openless_core::BackendDependencies {
    let task_spawner: Arc<dyn openless_core::TaskSpawner> = Arc::new(NativeTaskSpawner);
    let model_store = crate::persistence::models_root_for_base_dir(Some(model_base))
        .and_then(|root| {
            let config = openless_core::ModelStoreConfig::new(root)?;
            Ok(Arc::new(openless_core::ModelStore::new(config)?))
        })
        .inspect_err(|error| log::warn!("[models] Selected storage is unavailable: {error:#}"))
        .ok();

    #[cfg(target_os = "macos")]
    native::retire_models(model_store.as_deref());
    let credential_store: Arc<dyn openless_core::CredentialStore> =
        Arc::new(crate::credential_store::SystemCredentialStore::new(
            model_store.clone(),
            task_spawner.clone(),
        ));
    let mut dependencies = openless_core::BackendDependencies::unsupported();
    dependencies.task_spawner = task_spawner.clone();
    dependencies.credential_store = credential_store.clone();
    let transcription = Arc::new(openless_core::TranscriptionRouter::default());
    native::install(
        &mut dependencies,
        &app,
        &backend,
        &transcription,
        model_store.clone(),
        Arc::clone(&preferences),
        clipboard.clone(),
    );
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
    let provider_native_transcription: Arc<dyn TranscriptionEngine> = transcription.clone();
    let auxiliary_polisher: Arc<dyn TextPolisher> =
        Arc::new(openless_core::SharedAuxiliaryTextPolisher::new(
            Arc::clone(&credential_store),
            Arc::clone(&polisher),
        ));
    let host_recorder: Arc<dyn AudioRecorder> = Arc::new(capture::NativeAudioRecorder {
        references: Arc::clone(&clipboard.references),
        app: Arc::clone(&app),
        backend: Arc::clone(&backend),
        warm_hub: warm_capture_hub(),
    });
    let external = match crate::persistence::data_dir() {
        Ok(directory) => {
            ExternalAudioRecorder::with_recordings_directory(directory.join("recordings"))
        }
        Err(error) => {
            log::warn!("[remote-input] Recording directory unavailable: {error}");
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
    let qa_backend = Arc::clone(&backend);
    dependencies.qa_runtime = Some(Arc::new(openless_desktop_host::qa::DesktopQaRuntime::new(
        move || qa_backend.lock().as_ref()?.upgrade(),
        Arc::clone(&credential_store),
        openless_desktop_host::qa::Targets::Prebound,
    )));

    {
        let runtime = Arc::new(NativeRemoteInputRuntimeAdapter::new(Arc::clone(&app)));
        dependencies.services.remote_input = Arc::new(
            openless_core::RemoteInputService::new(runtime, 8443, "zh-CN")
                .expect("built-in remote input defaults are valid"),
        );
    }
    dependencies.services.platform = Arc::new(NativePlatformApi::new(
        Arc::clone(&app),
        hotkey_status,
        Arc::clone(&backend),
    ));
    dependencies.selection_runtime = Some(Arc::new(NativeSelectionRuntime::new(
        preferences,
        clipboard,
    )));
    dependencies.selection_polisher = Some(polisher);
    dependencies.host_actions = Arc::new(WindowActions::new(app));
    dependencies.dictation_engine = dictation;
    dependencies
}

fn platform_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, error.to_string())
}
