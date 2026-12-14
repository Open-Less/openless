//! Native speech ports share the desktop process lifetime and its Tokio executor.

#![cfg(any(windows, target_os = "macos"))]

#[cfg_attr(
    windows,
    path = "../../../../../windows/src-tauri/src/ask_window/pdf_limits.rs"
)]
#[cfg_attr(
    target_os = "macos",
    path = "../../../../../macos/src-tauri/src/ask_window/pdf_limits.rs"
)]
mod pdf_limits;
pub use pdf_limits::install_pdf_worker_limits;
mod ask_window;
mod hotkeys;
pub use hotkeys::{pause_shortcuts, start_hotkeys, Hotkeys, ShortcutCapture};
mod credentials;
mod host;
pub mod login;
mod platform_api;
pub mod voice_edit;
pub(crate) use self::host::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Instant;
use tokio::runtime::Handle;

use crate::recorder::{
    warm_capture_hub, AudioConsumer as LegacyAudioConsumer, AudioConsumerFanout, Recorder,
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
    TextStreamChunk, TextStreamSink, TranscriptOutput, TranscriptionEngine, TranscriptionSession,
    VoiceActivationCommand, VoiceActivationConfig, VoiceActivationError, VoiceActivationPhase,
    VoiceActivationSignal, VoiceActivationStopReason, VoiceCommandRecognizer,
    VoiceDictationHandoff, VoiceDictationHandoffRequest,
};
use parking_lot::Mutex;

pub(crate) type BackendSlot = Arc<Mutex<Option<std::sync::Weak<openless_core::OpenLessBackend>>>>;

pub(crate) fn backend_slot() -> BackendSlot {
    Arc::new(Mutex::new(None))
}

static EXECUTOR: OnceLock<Handle> = OnceLock::new();

// Native audio callbacks and Drop can run on threads outside Tokio.
fn executor() -> &'static Handle {
    EXECUTOR.get().expect("native backend must be opened first")
}

struct DesktopTaskSpawner;
impl openless_core::TaskSpawner for DesktopTaskSpawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        executor().spawn(task);
    }
}

pub const INSTALL_ID: &str = env!("OPENLESS_BUILD_BUNDLE_ID");
pub const INSTALL_DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");

#[cfg(target_os = "macos")]
pub fn accessibility_granted() -> bool {
    permissions::check_accessibility() == openless_core::PermissionState::Granted
}

pub fn import_official_credentials() -> anyhow::Result<usize> {
    #[cfg(target_os = "macos")]
    {
        persistence::import_production_credentials()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(0)
    }
}

pub fn data_dir() -> anyhow::Result<PathBuf> {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(persistence::init_platform_hooks);
    persistence::data_dir()
}

pub fn open(
    data_dir: &std::path::Path,
    actions: Arc<dyn openless_core::HostActions>,
) -> anyhow::Result<Arc<openless_core::OpenLessBackend>> {
    let handle = Handle::try_current()?;
    anyhow::ensure!(
        data_dir == self::data_dir()?,
        "desktop stores and credentials require the installed data directory"
    );
    anyhow::ensure!(
        EXECUTOR.get_or_init(|| handle.clone()).id() == handle.id(),
        "audio callbacks require the original application runtime"
    );
    static AUDIO_INIT: std::sync::Once = std::sync::Once::new();
    AUDIO_INIT.call_once(recorder::init_platform_hooks);
    let config = openless_core::BackendConfig {
        cache_dir: data_dir.join("cache"),
        data_dir: data_dir.to_owned(),
        home_dir: std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from),
        resource_dir: None,
        platform_profile: build_identity::platform_profile(),
        locale: std::env::var("LANG")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "en-US".into()),
    };
    // Keep the recovery barrier registered until Core has adopted it.
    let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(data_dir)?;
    let history = persistence::HistoryStore::new()?;
    let prefs = persistence::PreferencesStore::new()?;
    let recovering = gate.recovery_required()?;
    if !recovering {
        net::set_use_system_proxy(prefs.get().use_system_proxy);
    }
    let repositories = openless_core::BackendRepositories {
        history: history.core(),
        preferences: prefs.core(),
        style_packs: persistence::StylePackStore::new(&prefs)?.core(),
        vocabulary: persistence::DictionaryStore::new()?.core(),
        correction_rules: persistence::CorrectionRuleStore::new()?.core(),
        activity: persistence::ActivityStore::load()?.core(),
        expression_profile:
            openless_core::expression_observation::open_shared_expression_profile_at_data_dir(
                data_dir,
            ),
    };
    use openless_core::usage_ledger::{UsageLedger, UsageRecorder};
    let usage_recorder = UsageLedger::at_data_dir(data_dir)
        .and_then(|ledger| UsageRecorder::start(Arc::new(ledger)))
        .map_err(|error| log::warn!("service usage unavailable: {error}"))
        .ok()
        .map(Arc::new);
    let backend = backend_slot();
    let task_spawner: Arc<dyn openless_core::TaskSpawner> = Arc::new(DesktopTaskSpawner);
    let model_store = persistence::models_root()
        .and_then(|root| {
            let config = openless_core::ModelStoreConfig::new(root)?;
            Ok(Arc::new(openless_core::ModelStore::new(config)?))
        })
        .map_err(|error| log::warn!("local models unavailable: {error}"))
        .ok();
    #[cfg(target_os = "macos")]
    if !recovering {
        // File-only, idempotent retirement. Do this before Core migrates old roots.
        if let Some(store) = model_store.as_ref() {
            let mut roots = vec![store.models_root_dir()];
            if let Ok(root) = crate::persistence::default_models_root() {
                roots.push(root);
            }
            roots.sort();
            roots.dedup();
            for root in roots {
                if let Err(error) = store.retire_generic_local_models(&root) {
                    log::error!("[local-asr-retirement] cleanup will retry next startup: {error}");
                }
            }
        }
        if let Err(error) = crate::persistence::CredentialsVault::retire_macos_local_asr() {
            log::error!("[local-asr-retirement] credential migration will retry: {error}");
        }
    }
    let credential_store: Arc<dyn openless_core::CredentialStore> =
        Arc::new(credentials::SystemCredentialStore::new(model_store.clone()));
    let warm_hub = warm_capture_hub();

    let transcription = Arc::new(openless_core::TranscriptionRouter::default());
    #[cfg(target_os = "macos")]
    let local_asr_runtime = Arc::new(DesktopLocalAsrRuntimeAdapter);
    #[cfg(target_os = "macos")]
    let experimental_asr = model_store.as_ref().and_then(|store| {
        let runtime = crate::asr::local::experimental::ExperimentalNativeRuntime::new();
        let path = data_dir.join("experimental-asr.json");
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

        Some(service)
    });
    #[cfg(target_os = "macos")]
    transcription
        .register(
            crate::asr::apple_speech::PROVIDER_ID,
            Arc::new(crate::asr::apple_speech::AppleSpeechTranscriptionEngine),
        )
        .expect("Apple system speech provider ID");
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
    #[cfg(windows)]
    let (local_asr_runtime, voice_activation_runtime) = {
        let preferences = Arc::clone(&repositories.preferences);
        let native_asr_dependencies = NativeAsrDependencies::new(
            Arc::new(asr::local::FoundryLocalRuntime::new()),
            Arc::new(asr::local::SherpaOnnxRuntime::new()),
        );
        let voice_activation_runtime = Arc::new(DesktopVoiceActivationRuntime::new(
            Arc::clone(&backend),
            Arc::clone(&native_asr_dependencies.sherpa),
            model_store.clone(),
            Arc::clone(&warm_hub),
            Arc::clone(&preferences),
        ));
        let local_asr_runtime = Arc::new(DesktopLocalAsrRuntimeAdapter::new(
            native_asr_dependencies.clone(),
        ));
        let native_asr: Arc<dyn TranscriptionEngine> = Arc::new(NativeTranscriptionEngine::new(
            native_asr_dependencies,
            model_store.clone(),
            Arc::clone(&backend),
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
        (local_asr_runtime, voice_activation_runtime)
    };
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
    let host_recorder: Arc<dyn AudioRecorder> = Arc::new(DesktopAudioRecorder {
        backend: Arc::clone(&backend),
        warm_hub: Arc::clone(&warm_hub),
    });
    let external = ExternalAudioRecorder::with_recordings_directory(data_dir.join("recordings"));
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
    dependencies.host_actions = actions;
    dependencies.services.usage_recorder = usage_recorder;
    if let Some(model_store) = model_store.clone() {
        dependencies.services.configure_model_store(model_store);
    }
    #[cfg(windows)]
    {
        dependencies.voice_activation_runtime =
            Some(voice_activation_runtime as Arc<dyn openless_core::VoiceActivationRuntime>);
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

    dependencies.services.platform = Arc::new(platform_api::Platform);
    dependencies.services.host_context = Arc::new(DesktopHostContextAdapter::default());
    let placement = Arc::new(EditTargets::default());
    dependencies.services.edit_observation = Arc::new(DesktopEditObservationAdapter {
        placement: Arc::clone(&placement),
        watcher: Mutex::new(None),
    });
    #[cfg(target_os = "macos")]
    {
        dependencies.services.experimental_asr = experimental_asr.clone();
    }
    dependencies.local_asr_runtime = Some(local_asr_runtime);
    dependencies.selection_runtime = Some(Arc::new(DesktopSelectionRuntime::new()));
    dependencies.selection_polisher = Some(polisher);
    dependencies.text_inserter =
        Arc::new(DesktopTextInserter::new(placement, Arc::clone(&backend)));
    dependencies.dictation_engine = dictation;
    dependencies.credential_store = credential_store;
    dependencies.task_spawner = task_spawner;
    dependencies.marketplace_config = Some(
        openless_core::MarketplaceConfig::production().with_encrypted_sync(
            openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
                service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            },
        ),
    );
    let core = Arc::new(openless_core::OpenLessBackend::new_with_repositories(
        config,
        dependencies,
        repositories,
    )?);
    *backend.lock() = Some(Arc::downgrade(&core));
    if !recovering {
        #[cfg(target_os = "macos")]
        if let Some(service) = experimental_asr {
            service.resume();
        }
        #[cfg(windows)]
        {
            let preferences = prefs.core();
            let prefs = preferences.get();
            warm_hub.set_capture_paused(
                0,
                prefs.voice_activation_enabled && prefs.voice_activation_hotkey_linked,
            );
            CaptureSettings::from(&prefs).apply(&warm_hub);
        }
    }
    Ok(core)
}

#[cfg(windows)]
#[derive(PartialEq)]
struct CaptureSettings {
    low_latency: bool,
    linked: bool,
    voice: VoiceActivationConfig,
    processing: openless_core::AudioProcessingConfig,
}

#[cfg(windows)]
impl From<&openless_core::UserPreferences> for CaptureSettings {
    fn from(prefs: &openless_core::UserPreferences) -> Self {
        Self {
            low_latency: prefs.low_latency_dictation_enabled,
            linked: prefs.voice_activation_hotkey_linked,
            voice: VoiceActivationConfig {
                enabled: prefs.voice_activation_enabled,
                wake_enabled: prefs.voice_activation_wake_enabled,
                finish_enabled: prefs.voice_activation_finish_enabled,
                wake_phrase: prefs.voice_activation_wake_phrase.clone(),
                finish_phrase: prefs.voice_activation_finish_phrase.clone(),
                timeout_enabled: prefs.voice_activation_timeout_enabled,
                timeout_seconds: prefs.voice_activation_timeout_seconds,
                microphone_device_name: (!prefs.microphone_device_name.trim().is_empty())
                    .then(|| prefs.microphone_device_name.clone()),
                activation_generation: 0,
            },
            processing: openless_core::AudioProcessingConfig {
                enhancement_enabled: prefs.audio_enhancement_enabled,
                echo_cancellation_enabled: prefs.echo_cancellation_enabled,
                dsp: prefs.audio_dsp,
            },
        }
    }
}

#[cfg(windows)]
impl CaptureSettings {
    fn apply(&self, hub: &WarmCaptureHub) {
        // Opt-in alone (missing model or finish-only mode) must not open the mic.
        let listening = self.voice.enabled && hub.activation_is_active();
        hub.configure(
            recorder::warm_capture_enabled(self.low_latency, listening),
            self.voice.microphone_device_name.clone(),
            self.processing,
        );
    }
}

/// Serialize device changes off the UI thread. Each notification requests the
/// latest committed settings, including updates received during a reconfigure.
#[cfg(windows)]
pub fn capture_settings_worker(
    backend: Arc<openless_core::OpenLessBackend>,
    report: impl Fn(String) + Send + 'static,
) -> tokio::sync::watch::Sender<()> {
    let (notify, mut changes) = tokio::sync::watch::channel(());
    let mut previous = Some(CaptureSettings::from(&backend.get_preferences()));
    executor().spawn(async move {
        while changes.changed().await.is_ok() {
            let next = CaptureSettings::from(&backend.get_preferences());
            if previous.as_ref() == Some(&next) {
                continue;
            }
            if previous.as_ref().is_none_or(|old| {
                next.linked != old.linked
                    || (next.voice != old.voice && (next.voice.enabled || old.voice.enabled))
            }) {
                // Core owns the linked hotkey's live requested state and pause
                // revision. Replaying startup's revision zero would be stale.
                if let Err(error) = backend.configure_voice_activation().await {
                    report(error.to_string());
                }
            }
            let core = Arc::clone(&backend);
            match tokio::task::spawn_blocking(move || {
                // The listener may have taken time to restart. Skip a superseded
                // device; its notification will be handled on the next pass.
                if next != CaptureSettings::from(&core.get_preferences()) {
                    return None;
                }
                next.apply(&warm_capture_hub());
                Some(next)
            })
            .await
            {
                Ok(applied) => previous = applied,
                Err(error) => {
                    previous = None;
                    report(error.to_string());
                }
            }
        }
    });
    notify
}

include!("capture.rs");
include!("selection_runtime.rs");
#[cfg(windows)]
include!("windows/recognition.rs");
#[cfg(windows)]
include!("windows/delivery.rs");
#[cfg(target_os = "macos")]
include!("macos/recognition.rs");
#[cfg(target_os = "macos")]
include!("macos/delivery.rs");

type EditTargets =
    Mutex<vocab_card_placement::TargetHandoff<SessionId, selection::SelectionInsertionTarget>>;

struct DesktopEditObservationAdapter {
    placement: Arc<EditTargets>,
    watcher: Mutex<Option<host_document::EditWatcher>>,
}

impl EditObservationAdapter for DesktopEditObservationAdapter {
    fn arm(&self, text: String, sink: Arc<dyn EditObservationSink>) -> Result<(), BackendError> {
        let target = sink
            .session_id()
            .and_then(|id| self.placement.lock().take(id));
        *self.watcher.lock() = host_document::watch_for_edits(
            text,
            sink.observation_duration(),
            target,
            move |edit, _| sink.publish(edit),
            || {},
        );
        Ok(())
    }

    fn disarm(&self) {
        *self.watcher.lock() = None;
    }
}

fn guarded_copy(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
) -> Result<InsertOutcome, BackendError> {
    crate::insertion::copy_text_to_clipboard_guarded(text, || {
        !crate::selection::selection_insertion_target_is_cancelled(target)
    })
    .map(|_| InsertOutcome::CopiedFallback)
    .map_err(|error| BackendError::new(BackendErrorCode::Platform, error))
}
