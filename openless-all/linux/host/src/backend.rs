#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
use std::sync::Arc;

use futures_util::future::BoxFuture;

use openless_core::{
    AudioRecorder, BackendConfig, BackendDependencies, BackendError, BackendErrorCode,
    BackendRepositories, BackendServices, CredentialStore, DictationEngine, DictationEngineRouter,
    MarketplaceConfig, OpenLessBackend, PipelineDictationEngine, PlatformCapabilities,
    PlatformProfile, PolishFailurePolicy, ProviderService, SettingsRuntime,
    SharedAuxiliaryTextPolisher, SharedCloudTextPolisher, SharedCloudTranscriptionEngine,
    SharedOmniDictationEngine, TextInserter, TextPolisher, TextPolisherRouter, TranscriptionEngine,
    TranscriptionRouter, SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES,
    SHARED_OMNI_PROVIDER_TYPES,
};

use crate::qa::LinuxQaRuntime;
use crate::{
    Fcitx5TextInserter, LinuxCapabilitySnapshot, LinuxCpalRecorder, LinuxCredentialStore,
    LinuxHostActions, LinuxPlatformApi, LinuxSelectionRuntime, LinuxSettingsRuntime,
};

#[path = "../../../app/hosts/filesystem.rs"]
mod filesystem;

/// Keep Linux preference, shortcut, ASR and activity rules independent of the
/// build target and of temporary desktop/Fcitx5 availability. Only capabilities
/// describe the current session; disabling QA's profile rule would discard its
/// saved binding during preference decoding, sync restore and settings rebases.
pub fn linux_platform_profile(capabilities: PlatformCapabilities) -> PlatformProfile {
    let mut profile = PlatformProfile::linux().with_capabilities(capabilities);
    profile.local_asr_storage_namespace = crate::INSTALL_DIRECTORY.into();
    profile
}

/// Conservative, deterministic profile for headless hosts and fixtures. Live
/// hosts pass their detected capabilities to [`linux_platform_profile`] after
/// desktop integrations have started.
pub fn default_linux_platform_profile() -> PlatformProfile {
    linux_platform_profile(
        LinuxCapabilitySnapshot::from_environment(None, None, false, false).capabilities,
    )
}

pub struct LinuxBackendRuntime {
    pub backend: Arc<OpenLessBackend>,
    pub host_actions: Arc<LinuxHostActions>,
    pub settings_runtime: Arc<dyn SettingsRuntime>,
}

/// Own the executor handle, not the executor. cpal and native teardown may call
/// Core from plain OS threads; they must enqueue on the already-running host
/// runtime even though those threads have no Tokio thread-local context.
struct LinuxTaskSpawner(tokio::runtime::Handle);

impl LinuxTaskSpawner {
    fn capture_current() -> Result<Self, BackendError> {
        tokio::runtime::Handle::try_current().map(Self).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Linux backend construction requires an entered host Tokio runtime or an explicit TaskSpawner",
            )
        })
    }
}

impl openless_core::TaskSpawner for LinuxTaskSpawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        self.0.spawn(task);
    }
}

/// Assemble the non-UI Linux runtime from shared provider Interfaces.
///
/// The UI team only supplies a repaint callback and consumes the returned
/// backend/actions. Recorder, insertion, credentials and core pipeline
/// ownership remain outside the UI.
pub struct LinuxBackendBuilder {
    config: BackendConfig,
    transcription: Arc<dyn TranscriptionEngine>,
    polisher: Arc<dyn TextPolisher>,
    auxiliary_polisher: Option<Arc<dyn TextPolisher>>,
    recorder: Option<Arc<dyn AudioRecorder>>,
    text_inserter: Option<Arc<dyn TextInserter>>,
    credential_store: Option<Arc<dyn CredentialStore>>,
    marketplace_config: Option<MarketplaceConfig>,
    services: Option<BackendServices>,
    host_actions: Option<Arc<LinuxHostActions>>,
    settings_runtime: Option<Arc<dyn SettingsRuntime>>,
    polish_failure_policy: PolishFailurePolicy,
    task_spawner: Option<Arc<dyn openless_core::TaskSpawner>>,
    local_asr_runtime: Option<Arc<crate::local_asr::LinuxLocalAsrRuntime>>,
}

impl LinuxBackendBuilder {
    /// Assemble the production Linux host with the cloud provider
    /// implementations and credential routing owned by shared core.
    ///
    /// The Linux host layer supplies only [`BackendConfig`]. It does not select
    /// protocol implementations or read credential accounts. Call inside the
    /// host's Tokio runtime (or a scoped `Handle::enter`) so native callbacks can
    /// retain that executor; this factory never creates a second runtime.
    pub fn from_shared_providers(config: BackendConfig) -> Result<Self, BackendError> {
        Self::from_shared_providers_with_usage_listener(config, || {})
    }

    pub fn from_shared_providers_with_usage_listener(
        mut config: BackendConfig,
        on_usage_changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, BackendError> {
        let task_spawner: Arc<dyn openless_core::TaskSpawner> =
            Arc::new(LinuxTaskSpawner::capture_current()?);
        filesystem::install();
        config.platform_profile.capabilities.supports_local_asr = crate::local_asr::AVAILABLE;
        config.platform_profile.capabilities.supports_local_qwen3_mlx = false;
        let usage_recorder = match openless_core::usage_ledger::UsageLedger::at_data_dir(&config.data_dir).and_then(|ledger| openless_core::usage_ledger::UsageRecorder::start_with_change_listener(
            Arc::new(ledger), on_usage_changed,
        )) {
            Ok(recorder) => Some(Arc::new(recorder)),
            Err(error) => {
                log::warn!("service usage unavailable: {error}");
                None
            }
        };
        // Resolve before touching stores: missing executor is a construction
        // error, not a reason to create credentials/directories then lose work.
        let store = LinuxCredentialStore::open(&config.data_dir)?;
        // Only a host that supplies a home directory opts into reading legacy
        // credentials. Data-only builders and integration tests leave it unset;
        // their isolation must also hold when linked against a production lib.
        if let Some(home_dir) = config.home_dir.clone() {
            let migration_store = store.clone();
            std::thread::Builder::new().name("openless-legacy-migration".into()).spawn(move || {
            if let Err(error) = migration_store.migrate_legacy(&home_dir) {
                // A locked/unavailable Secret Service is not a reason to block
                // construction: the migration marker remains unset, so unlocking
                // and restarting retries the original sources. Log only the
                // classification, never a provider/keyring message that might
                // contain secret values.
                log::warn!(
                    "Legacy credential migration is incomplete ({:?}); unlock the credential vault and restart to retry. Original credentials were retained.",
                    error.code
                );
            }
            }).map_err(|_| BackendError::new(openless_core::BackendErrorCode::Internal, "Cannot start credential migration worker"))?;
        }
        let credential_store: Arc<dyn CredentialStore> = Arc::new(store.clone());

        let transcription = Arc::new(TranscriptionRouter::default());
        let cloud_transcription: Arc<dyn TranscriptionEngine> =
            Arc::new(SharedCloudTranscriptionEngine::with_task_spawner(
                Arc::clone(&credential_store),
                Arc::clone(&task_spawner),
            ));
        for provider_type in SHARED_CLOUD_ASR_PROVIDER_TYPES {
            transcription.register(*provider_type, Arc::clone(&cloud_transcription))?;
        }
        let local_asr = Arc::new(crate::local_asr::LinuxLocalAsrRuntime::new(
            config.data_dir.clone(), config.data_dir.join("models"),
        ));
        if crate::local_asr::AVAILABLE {
            for provider in ["sherpa-onnx", "sherpa-onnx-local"] {
                transcription.register(provider, local_asr.clone())?;
            }
        }
        let polisher = Arc::new(TextPolisherRouter::default());
        let production_polisher = SharedCloudTextPolisher::new(Arc::clone(&credential_store));
        let cloud_polisher: Arc<dyn TextPolisher> = Arc::new(match &usage_recorder {
            Some(recorder) => production_polisher.with_usage_recorder(Arc::clone(recorder)),
            None => production_polisher,
        });
        for provider_type in SHARED_CLOUD_LLM_PROVIDER_TYPES {
            polisher.register(*provider_type, Arc::clone(&cloud_polisher))?;
        }
        let polisher: Arc<dyn TextPolisher> = polisher;
        let auxiliary_polisher: Arc<dyn TextPolisher> = Arc::new(SharedAuxiliaryTextPolisher::new(
            Arc::clone(&credential_store),
            Arc::clone(&polisher),
        ));

        let mut services = BackendServices::unsupported();
        services.usage_recorder = usage_recorder;
        services.provider = Arc::new(ProviderService::new(
            Arc::clone(&credential_store),
            Arc::clone(&task_spawner),
        ));

        // 光标上下文与自动学词共用 fcitx5 的 surrounding text；这两条 adapter
        // 不注入的话 Core 用的是 Noop（等于两个功能都不存在）。
        services.host_context = Arc::new(crate::host_context::LinuxHostContextAdapter::default());
        services.edit_observation =
            Arc::new(crate::host_context::LinuxEditObservationAdapter::default());

        Ok(Self::new(config, transcription, polisher)
            .with_local_asr_runtime(local_asr)
            .with_task_spawner(task_spawner)
            .with_auxiliary_polisher(auxiliary_polisher)
            .with_credential_store(credential_store)
            .with_services(services)
            // 加密云同步是 Marketplace 的可选扩展：不装这个配置，Core 里
            // `encrypted_sync` 永远是 None，界面上任何同步动作都会得到
            // `service_unavailable`（用户看到「同步暂不可用」）。
            // Tauri 在 coordinator.rs 里也是这么接的，两边保持一致。
            .with_marketplace_config(MarketplaceConfig::production().with_encrypted_sync(
                openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
                    // 自建源是运行时偏好；这里固定本地加密存储的身份，
                    // 换服务器不会改变本地保险库标识。
                    service_origin:
                        openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
                    app_version: env!("CARGO_PKG_VERSION").into(),
                },
            ))
            .with_settings_runtime(Arc::new(LinuxSettingsRuntime::new(store))))
    }

    /// Assemble a custom/test host with explicitly supplied provider engines.
    /// Production Linux host code should use [`Self::from_shared_providers`].
    pub fn new(
        config: BackendConfig,
        transcription: Arc<dyn TranscriptionEngine>,
        polisher: Arc<dyn TextPolisher>,
    ) -> Self {
        Self {
            config,
            transcription,
            polisher,
            auxiliary_polisher: None,
            recorder: None,
            text_inserter: None,
            credential_store: None,
            marketplace_config: None,
            services: None,
            host_actions: None,
            settings_runtime: None,
            polish_failure_policy: PolishFailurePolicy::UseRawText,
            task_spawner: None,
            local_asr_runtime: None,
        }
    }

    fn with_local_asr_runtime(mut self, runtime: Arc<crate::local_asr::LinuxLocalAsrRuntime>) -> Self {
        self.local_asr_runtime = Some(runtime);
        self
    }

    /// Custom hosts built outside Tokio must supply an executor that accepts
    /// calls from arbitrary native threads and remains alive through shutdown.
    pub fn with_task_spawner(mut self, task_spawner: Arc<dyn openless_core::TaskSpawner>) -> Self {
        self.task_spawner = Some(task_spawner);
        self
    }

    pub fn with_recorder(mut self, recorder: Arc<dyn AudioRecorder>) -> Self {
        self.recorder = Some(recorder);
        self
    }

    pub fn with_auxiliary_polisher(mut self, polisher: Arc<dyn TextPolisher>) -> Self {
        self.auxiliary_polisher = Some(polisher);
        self
    }

    pub fn with_text_inserter(mut self, inserter: Arc<dyn TextInserter>) -> Self {
        self.text_inserter = Some(inserter);
        self
    }

    pub fn with_credential_store(mut self, store: Arc<dyn CredentialStore>) -> Self {
        self.credential_store = Some(store);
        self
    }

    fn with_marketplace_config(mut self, config: MarketplaceConfig) -> Self {
        self.marketplace_config = Some(config);
        self
    }

    pub fn with_host_actions(mut self, actions: Arc<LinuxHostActions>) -> Self {
        self.host_actions = Some(actions);
        self
    }

    pub fn with_services(mut self, services: BackendServices) -> Self {
        self.services = Some(services);
        self
    }

    pub fn with_settings_runtime(mut self, runtime: Arc<dyn SettingsRuntime>) -> Self {
        self.settings_runtime = Some(runtime);
        self
    }

    pub fn with_polish_failure_policy(mut self, policy: PolishFailurePolicy) -> Self {
        self.polish_failure_policy = policy;
        self
    }

    pub fn build(self) -> Result<LinuxBackendRuntime, BackendError> {
        filesystem::install();
        let task_spawner = match self.task_spawner {
            Some(spawner) => spawner,
            None => Arc::new(LinuxTaskSpawner::capture_current()?),
        };
        let repositories = BackendRepositories::open_with_profile(
            &self.config.data_dir,
            &self.config.platform_profile,
        )?;
        crate::dictation_references::initialize(&self.config.data_dir);
        let recordings_dir = self.config.data_dir.join("recordings");
        let recorder = self.recorder.unwrap_or_else(|| {
            Arc::new(LinuxCpalRecorder::with_recordings_dir(None, recordings_dir))
                as Arc<dyn AudioRecorder>
        });
        let text_inserter = self
            .text_inserter
            .unwrap_or_else(|| Arc::new(Fcitx5TextInserter::new(false)) as Arc<dyn TextInserter>);
        let (credential_store, default_settings_runtime): (
            Arc<dyn CredentialStore>,
            Arc<dyn SettingsRuntime>,
        ) = match self.credential_store {
            Some(store) => (store, Arc::new(LinuxSettingsRuntime::hotkeys_only())),
            None => {
                let store = LinuxCredentialStore::open(&self.config.data_dir)?;
                (
                    Arc::new(store.clone()),
                    Arc::new(LinuxSettingsRuntime::new(store)),
                )
            }
        };
        let settings_runtime = self.settings_runtime.unwrap_or(default_settings_runtime);
        let mut services = self.services.unwrap_or_else(BackendServices::unsupported);
        services.platform = Arc::new(LinuxPlatformApi::new(self.config.platform_capabilities().clone()));
        let host_actions = self
            .host_actions
            .unwrap_or_else(|| Arc::new(LinuxHostActions::default()));
        let selection_polisher = Arc::clone(&self.polisher);
        let auxiliary_polisher = self
            .auxiliary_polisher
            .unwrap_or_else(|| Arc::clone(&self.polisher));
        services.configure_auxiliary_runtime(auxiliary_polisher, Arc::clone(&self.transcription));
        let traditional: Arc<dyn DictationEngine> = Arc::new(
            PipelineDictationEngine::new(Arc::clone(&recorder), self.transcription, self.polisher)
                .with_polish_failure_policy(self.polish_failure_policy)
                .with_local_startup_spawner(Arc::clone(&task_spawner)),
        );
        let dictation_engine = Arc::new(DictationEngineRouter::new(traditional));
        let omni: Arc<dyn DictationEngine> =
            Arc::new(SharedOmniDictationEngine::with_task_spawner(
                Arc::clone(&credential_store),
                recorder,
                Arc::clone(&task_spawner),
            ));
        for provider_type in SHARED_OMNI_PROVIDER_TYPES {
            dictation_engine.register_omni(*provider_type, Arc::clone(&omni))?;
        }
        let backend_slot = crate::qa::backend_slot();
        let qa_runtime = Arc::new(LinuxQaRuntime::new(
            Arc::clone(&backend_slot),
            Arc::clone(&credential_store),
        ));
        let remote_runtime = Arc::new(crate::remote_input::LinuxRemoteInputRuntime::new(
            Arc::clone(&backend_slot),
            Arc::clone(&credential_store),
            self.config.data_dir.clone(),
        ));
        services.remote_input = Arc::new(openless_core::RemoteInputService::new(
            remote_runtime,
            8443,
            crate::remote_input::remote_input_locale(&self.config.locale),
        )?);
        let local_asr_runtime = self.local_asr_runtime.unwrap_or_else(|| Arc::new(
            crate::local_asr::LinuxLocalAsrRuntime::new(
                self.config.data_dir.clone(), self.config.data_dir.join("models"),
            ),
        ));
        let base = repositories.preferences.get().local_asr_models_base_dir;
        let root = std::path::Path::new(&base);
        let models_root = if root.is_absolute() {
            root.join(crate::INSTALL_DIRECTORY).join("models")
        } else {
            self.config.data_dir.join("models")
        };
        local_asr_runtime.set_initial_models_root(models_root.clone());
        services.configure_model_store(Arc::new(openless_core::ModelStore::new(
            openless_core::ModelStoreConfig::new(models_root)?,
        )?));
        let backend = Arc::new(OpenLessBackend::new_with_repositories(
            self.config,
            BackendDependencies {
                host_actions: host_actions.clone(),
                text_inserter,
                dictation_engine,
                task_spawner,
                credential_store,
                voice_activation_runtime: None,
                services,
                local_asr_runtime: Some(local_asr_runtime),
                marketplace_config: self.marketplace_config,
                selection_runtime: Some(Arc::new(LinuxSelectionRuntime::new())),
                selection_polisher: Some(selection_polisher),
                qa_runtime: Some(qa_runtime),
            },
            repositories,
        )?);
        crate::qa::bind_backend(&backend_slot, &backend);
        crate::dictation_references::bind_backend(&backend);
        Ok(LinuxBackendRuntime {
            backend,
            host_actions,
            settings_runtime,
        })
    }
}

#[cfg(test)]
mod tests {
    use openless_core::testing::{
        FixtureAudioRecorder, FixtureTextInserter, FixtureTextPolisher, FixtureTranscriptionEngine,
    };
    use openless_core::{
        BackendErrorCode, InMemoryCredentialStore, InsertOutcome, ProviderKind, ProviderRequest,
    };

    use super::*;

    #[test]
    fn session_capabilities_preserve_linux_hotkey_shortcut_asr_and_activity_rules() {
        let baseline = PlatformProfile::linux();
        for (wayland, x11, session) in [
            (None, Some(":0"), crate::LinuxDesktopSession::X11),
            (
                Some("wayland-0"),
                Some(":0"),
                crate::LinuxDesktopSession::Wayland,
            ),
            (None, None, crate::LinuxDesktopSession::Headless),
            (Some("  "), Some(""), crate::LinuxDesktopSession::Headless),
        ] {
            for fcitx5_ready in [false, true] {
                for tray_available in [false, true] {
                    let snapshot = LinuxCapabilitySnapshot::from_environment(
                        wayland,
                        x11,
                        fcitx5_ready,
                        tray_available,
                    );
                    let profile = linux_platform_profile(snapshot.capabilities.clone());
                    let desktop = session != crate::LinuxDesktopSession::Headless;
                    assert_eq!(snapshot.session, session);
                    assert_eq!(profile.capabilities, snapshot.capabilities);
                    assert_eq!(profile.capabilities.platform, "linux");
                    assert_eq!(
                        profile.capabilities.supports_overlay,
                        session == crate::LinuxDesktopSession::X11
                    );
                    assert_eq!(
                        profile.capabilities.supports_tray,
                        desktop && tray_available
                    );
                    assert_eq!(
                        profile.capabilities.supports_desktop_hotkey,
                        desktop && fcitx5_ready
                    );
                    assert_eq!(
                        profile.capabilities.supports_ime_input,
                        desktop && fcitx5_ready
                    );
                    assert_eq!(
                        profile.capabilities.supports_local_asr,
                        crate::local_asr::AVAILABLE
                    );
                    assert!(!profile.capabilities.supports_local_qwen3_mlx);
                    assert!(!profile.capabilities.supports_auto_update);
                    // The Linux web/Qt coordinator is present on desktop;
                    // AT-SPI target availability remains a separate runtime gate.
                    assert_eq!(profile.capabilities.supports_voice_edit, desktop);
                    assert_eq!(profile.hotkeys, baseline.hotkeys);
                    assert!(profile.hotkeys.supports_qa_hotkey);
                    assert_eq!(profile.default_asr_provider, baseline.default_asr_provider);
                    assert_eq!(
                        profile.supports_sherpa_fallback,
                        baseline.supports_sherpa_fallback
                    );
                    assert_eq!(profile.activity_apps_file, baseline.activity_apps_file);
                    assert_eq!(
                        profile.front_app_label_has_bundle_id,
                        baseline.front_app_label_has_bundle_id
                    );
                    assert_eq!(
                        profile.local_asr_storage_namespace,
                        baseline.local_asr_storage_namespace
                    );
                    assert_eq!(
                        profile.deprecated_preference_keys,
                        baseline.deprecated_preference_keys
                    );
                    assert_eq!(
                        profile.preference_extensions,
                        baseline.preference_extensions
                    );
                    let rules = profile.shortcut_rules.as_ref();
                    let expected = baseline.shortcut_rules.as_ref();
                    assert_eq!(rules.cmd_maps_to_ctrl(), expected.cmd_maps_to_ctrl());
                    assert_eq!(
                        rules.supports_trigger("MacDictationKey"),
                        expected.supports_trigger("MacDictationKey")
                    );
                    assert_eq!(
                        rules.rejects_single_modifier_skip_auto_style(),
                        expected.rejects_single_modifier_skip_auto_style()
                    );
                    assert_eq!(rules.legacy_fn_key_code(), expected.legacy_fn_key_code());
                    assert_eq!(rules.cmd_display_label(), expected.cmd_display_label());
                    assert_eq!(rules.alt_display_label(), expected.alt_display_label());
                    assert_eq!(
                        rules.app_shortcut_modifiers(),
                        expected.app_shortcut_modifiers()
                    );
                }
            }
        }
        let headless = default_linux_platform_profile();
        assert_eq!(
            headless.capabilities,
            LinuxCapabilitySnapshot::from_environment(None, None, false, false).capabilities
        );
        assert_eq!(headless.hotkeys, baseline.hotkeys);
    }

    #[test]
    fn qa_binding_survives_repository_reopen_sync_and_runtime_target_in_every_session() {
        use openless_core::cloud_sync_e2ee_documents::{
            export_snapshot, ui_preferences, DeviceProfileRecord, DocumentKind, ExportSnapshot,
            Revision, SecretJson, SourceDevice,
        };
        use openless_core::{
            HotkeyRuntimeTarget, PreferencesStore, ShortcutBinding, UserPreferences,
        };

        let binding = ShortcutBinding {
            primary: "F9".into(),
            modifiers: vec!["ctrl".into()],
        };
        for (wayland, x11) in [
            (None, Some(":0")),
            (Some("wayland-0"), Some(":0")),
            (None, None),
        ] {
            for fcitx5_ready in [false, true] {
                let profile = linux_platform_profile(
                    LinuxCapabilitySnapshot::from_environment(wayland, x11, fcitx5_ready, false)
                        .capabilities,
                );
                let data_dir = std::env::temp_dir()
                    .join(format!("openless-linux-profile-{}", uuid::Uuid::new_v4()));
                let repositories =
                    BackendRepositories::open_with_profile(&data_dir, &profile).unwrap();
                let preferences = Arc::clone(&repositories.preferences);
                let mut saved = preferences.get();
                assert!(
                    saved.qa_hotkey.is_some(),
                    "Linux defaults apply on every build target"
                );
                saved.qa_hotkey = Some(binding.clone());
                preferences.set(saved).unwrap();
                // Reopen the same data-directory store as BackendRepositories,
                // not the separate database owned by the standalone file API.
                let reopened =
                    PreferencesStore::at_data_dir_with_profile(&data_dir, &profile).unwrap();
                let loaded = reopened.get();
                assert_eq!(loaded.qa_hotkey, Some(binding.clone()));
                let backend = OpenLessBackend::new_with_repositories(
                    BackendConfig {
                        data_dir: data_dir.clone(),
                        ..BackendConfig::for_profile(profile.clone())
                    },
                    BackendDependencies::unsupported(),
                    repositories,
                )
                .unwrap();
                for selected in [
                    preferences.platform_profile(),
                    reopened.platform_profile(),
                    backend.platform_profile(),
                ] {
                    assert_eq!(selected.capabilities, profile.capabilities);
                    assert_eq!(selected.hotkeys, profile.hotkeys);
                    assert_eq!(
                        HotkeyRuntimeTarget::from_preferences(&loaded, selected).qa,
                        Some(binding.clone())
                    );
                }
                assert_eq!(
                    crate::patch_preferences(&loaded, &Default::default())
                        .unwrap()
                        .qa_hotkey,
                    loaded.qa_hotkey
                );

                // Exercise the device-profile sync wire with the loaded binding,
                // then decode it using the same profile as local persistence.
                let mut sync_preferences = serde_json::json!({});
                sync_preferences[concat!("qa", "Hotkey")] =
                    serde_json::to_value(&loaded).unwrap()[concat!("qa", "Hotkey")].clone();
                let exported = export_snapshot(ExportSnapshot {
                    source_device: SourceDevice {
                        id: "linux-profile-test".into(),
                        os: "linux".into(),
                        arch: "x86_64".into(),
                        app_version: "1.0.0".into(),
                    },
                    exported_at: "2026-11-30T00:00:00Z".into(),
                    generation: Revision::new(1),
                    base_revision: Revision::new(0),
                    preferences: SecretJson::new(sync_preferences),
                    ui_preferences: ui_preferences("en", "medium"),
                    channels: Vec::new(),
                    provider_credentials: Vec::new(),
                    dictionary: Vec::new(),
                    vocabulary_presets: Vec::new(),
                    corrections: Vec::new(),
                    style_packs: Vec::new(),
                    history: Vec::new(),
                    activity: Vec::new(),
                    window_positions: Vec::new(),
                    retained_documents: Vec::new(),
                    tombstones: Vec::new(),
                })
                .unwrap();
                let device = exported
                    .documents
                    .documents()
                    .documents
                    .iter()
                    .find(|document| document.kind == DocumentKind::DeviceProfile)
                    .unwrap();
                let synced: DeviceProfileRecord =
                    serde_json::from_value(device.value.clone()).unwrap();
                let restored = UserPreferences::decode_value_with_profile(
                    synced.preferences.into_value(),
                    &profile,
                )
                .unwrap();
                assert_eq!(restored.qa_hotkey, loaded.qa_hotkey);
                drop(backend);
                drop(preferences);
                drop(reopened);
                std::fs::remove_dir_all(data_dir).unwrap();
            }
        }
    }

    #[test]
    fn builder_requires_an_executor_before_opening_stores() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-executor-required-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let config = BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        };
        let error = LinuxBackendBuilder::from_shared_providers(config.clone())
            .err()
            .expect("production construction outside the runtime must fail explicitly");
        assert_eq!(error.code, BackendErrorCode::InvalidState);
        let custom = || {
            LinuxBackendBuilder::new(
                config.clone(),
                Arc::new(FixtureTranscriptionEngine::successful("unused", 0)),
                Arc::new(FixtureTextPolisher::successful("unused")),
            )
        };
        let error = custom()
            .build()
            .err()
            .expect("custom default construction must not silently choose a thread-local spawner");
        assert_eq!(error.code, BackendErrorCode::InvalidState);
        assert!(
            !data_dir.exists(),
            "executor errors precede persistence effects"
        );

        // A host may construct synchronously if it explicitly supplies its own
        // existing runtime handle. Keeping the Runtime here models host lifetime;
        // the adapter itself never creates or owns an executor.
        let executor = tokio::runtime::Runtime::new().unwrap();
        let backend = custom()
            .with_task_spawner(Arc::new(LinuxTaskSpawner(executor.handle().clone())))
            .build()
            .unwrap();
        assert!(!backend.backend.snapshot().running);
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[tokio::test]
    async fn production_usage_ledger_is_available_and_notifies_without_polling() {
        let data_dir = std::env::temp_dir().join(format!("openless-usage-{}", uuid::Uuid::new_v4()));
        let (send, receive) = std::sync::mpsc::channel();
        let builder = LinuxBackendBuilder::from_shared_providers_with_usage_listener(
            BackendConfig { data_dir: data_dir.clone(), ..BackendConfig::for_profile(default_linux_platform_profile()) },
            move || { let _ = send.send(()); },
        ).unwrap();
        let recorder = builder.services.as_ref().unwrap().usage_recorder.as_ref().unwrap().clone();
        assert!(recorder.snapshot().unwrap().0.is_empty());
        recorder.clear().unwrap();
        receive.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(openless_core::store::database_path(&data_dir).is_file());
        drop(builder);
        drop(recorder);
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[tokio::test]
    async fn native_callback_tasks_use_the_production_builder_runtime() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-native-task-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let builder = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        })
        .unwrap();
        let spawner = Arc::clone(builder.task_spawner.as_ref().unwrap());
        let (completed, completion) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err());
            spawner.spawn(Box::pin(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                let _ = completed.send(());
            }));
        })
        .join()
        .unwrap();
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), completion).await;
        let _ = std::fs::remove_dir_all(data_dir);
        assert_eq!(
            result,
            Ok(Ok(())),
            "cpal/native cleanup callbacks must reach the existing host executor"
        );
    }

    #[tokio::test]
    async fn shared_provider_builder_requires_no_ui_or_provider_factory() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-shared-provider-builder-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let profile = linux_platform_profile(
            LinuxCapabilitySnapshot::from_environment(Some("wayland-0"), Some(":0"), true, false)
                .capabilities,
        );
        let runtime = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(profile.clone())
        })
        .unwrap()
        .with_recorder(Arc::new(FixtureAudioRecorder::new(Vec::new(), Vec::new())))
        .with_text_inserter(Arc::new(FixtureTextInserter::with_outcome(
            InsertOutcome::Inserted,
        )))
        .build()
        .unwrap();

        assert!(!runtime.backend.snapshot().running);
        assert_eq!(
            runtime.backend.platform_profile().capabilities,
            profile.capabilities
        );
        assert_eq!(runtime.backend.platform_profile().hotkeys, profile.hotkeys);
        assert_eq!(
            runtime
                .backend
                .services()
                .platform
                .capabilities()
                .await
                .unwrap(),
            profile.capabilities
        );
        assert_eq!(
            runtime.backend.get_preferences().qa_hotkey,
            openless_core::UserPreferences::default_for_profile(&profile).qa_hotkey
        );
        assert!(!data_dir.join("credential-metadata.json").exists());
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[tokio::test]
    async fn shared_provider_builder_registers_the_core_marketplace_service() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-marketplace-builder-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let builder = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        })
        .unwrap();

        assert!(builder.marketplace_config.is_some());
        let _ = std::fs::remove_dir_all(data_dir);
    }

    /// 加密云同步必须由宿主显式装配。漏掉 `with_encrypted_sync` 时 Core 的
    /// `encrypted_sync` 是 `None`，界面每个同步动作都返回 `service_unavailable`，
    /// 用户只能看到「暂不可用」——这正是之前那块卡片「用不了」的原因。
    #[tokio::test]
    async fn shared_provider_builder_wires_encrypted_cloud_sync() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-encrypted-sync-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let runtime = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        })
        .unwrap()
        .with_recorder(Arc::new(FixtureAudioRecorder::new(Vec::new(), Vec::new())))
        .with_text_inserter(Arc::new(FixtureTextInserter::with_outcome(
            InsertOutcome::Inserted,
        )))
        .build()
        .unwrap();

        let status = runtime
            .backend
            .cloud_sync_e2ee_status()
            .expect("encrypted sync must be constructed by the production builder");
        assert!(!status.enabled, "a fresh data dir starts disabled");
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[tokio::test]
    async fn shared_provider_factory_does_not_fall_back_to_unsupported() -> Result<(), BackendError>
    {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-provider-factory-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let runtime = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        })?
        .build()?;

        let error = runtime
            .backend
            .services()
            .provider
            .list_models(ProviderRequest {
                kind: ProviderKind::Llm,
                thinking_enabled: false,
                channel_id: None,
            })
            .await
            .expect_err("an unconfigured provider should fail explicitly");
        assert_ne!(error.code, BackendErrorCode::Unsupported);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[tokio::test]
    async fn builder_runs_the_shared_pipeline_without_ui_or_tauri() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-builder-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        // The shared engine now rejects captures below 100ms. Keep this
        // pipeline fixture valid while preserving the exact PCM assertion.
        let fixture_pcm = [1, 0, 2, 0].repeat(1600);
        let recorder = FixtureAudioRecorder::new(vec![fixture_pcm.clone()], vec![(200, 0.5)]);
        let transcription = FixtureTranscriptionEngine::successful("fixture raw", 200);
        let credentials = Arc::new(InMemoryCredentialStore::default());
        credentials
            .write(
                openless_core::CredentialKey::new(
                    openless_core::CredentialNamespace::Llm,
                    Some("ark".to_string()),
                    "ark.api_key",
                )
                .unwrap(),
                openless_core::SecretValue::new("fixture-key"),
            )
            .await
            .unwrap();
        let runtime = LinuxBackendBuilder::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                ..BackendConfig::for_profile(default_linux_platform_profile())
            },
            Arc::new(transcription.clone()),
            Arc::new(FixtureTextPolisher::successful("fixture polished")),
        )
        .with_recorder(Arc::new(recorder.clone()))
        .with_text_inserter(Arc::new(FixtureTextInserter::with_outcome(
            InsertOutcome::Inserted,
        )))
        .with_credential_store(credentials)
        .build()
        .unwrap();

        runtime.backend.start().await.unwrap();
        runtime.backend.start_dictation().await.unwrap();
        let result = runtime.backend.stop_dictation().await.unwrap();
        assert_eq!(result.raw_text, "fixture raw");
        assert_eq!(result.polished_text, "fixture polished");
        assert_eq!(transcription.pcm(), fixture_pcm);
        assert_eq!(recorder.stop_count(), 1);
        runtime.backend.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn production_builder_wires_qa_and_https_remote_input() -> Result<(), BackendError> {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-domain-builder-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let credentials = Arc::new(InMemoryCredentialStore::default());
        let runtime = LinuxBackendBuilder::new(
            BackendConfig {
                data_dir: data_dir.clone(),
                locale: "en-US".into(),
                ..BackendConfig::for_profile(default_linux_platform_profile())
            },
            Arc::new(FixtureTranscriptionEngine::successful("question", 20)),
            Arc::new(FixtureTextPolisher::successful("answer")),
        )
        .with_recorder(Arc::new(FixtureAudioRecorder::new(
            vec![vec![1, 0, 2, 0]],
            vec![(20, 0.5)],
        )))
        .with_text_inserter(Arc::new(FixtureTextInserter::with_outcome(
            InsertOutcome::Inserted,
        )))
        .with_credential_store(credentials)
        .build()?;
        runtime.backend.start().await?;

        let qa = &runtime.backend.services().qa;
        if !crate::ASK_ANYTHING_AVAILABLE {
            for result in [
                qa.show().await,
                qa.toggle_recording().await,
                qa.start_question().await,
                qa.submit_text("question".into()).await,
                qa.submit_text_in_context("question".into(), None).await,
            ] {
                assert_eq!(result.unwrap_err().code, BackendErrorCode::Unsupported);
            }
            assert_eq!(qa.snapshot().await?.phase, openless_core::QaPhase::Idle);
            qa.set_edit_instruction_mode(true).await?;
            assert_eq!(
                qa.set_edit_instruction_mode(false).await.unwrap_err().code,
                BackendErrorCode::Unsupported,
            );
        }
        qa.show().await?;
        qa.toggle_recording().await?;
        assert_eq!(
            runtime.backend.services().qa.snapshot().await?.phase,
            openless_core::QaPhase::Recording
        );
        runtime.backend.services().qa.cancel(None).await?;

        let probe = std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?;
        let port = probe
            .local_addr()
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))?
            .port();
        drop(probe);
        runtime
            .backend
            .services()
            .remote_input
            .configure(openless_core::RemoteInputConfig {
                enabled: true,
                port,
            })
            .await?;
        assert!(runtime.backend.services().remote_input.status()?.running);
        runtime
            .backend
            .services()
            .remote_input
            .configure(openless_core::RemoteInputConfig {
                enabled: false,
                port,
            })
            .await?;

        runtime.backend.shutdown().await?;
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[tokio::test]
    async fn shared_provider_build_wires_local_model_service_and_runtime() {
        let data_dir = std::env::temp_dir().join(format!(
            "openless-linux-local-asr-unsupported-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let runtime = LinuxBackendBuilder::from_shared_providers(BackendConfig {
            data_dir: data_dir.clone(),
            ..BackendConfig::for_profile(default_linux_platform_profile())
        })
        .unwrap()
        .build()
        .unwrap();

        let services = runtime.backend.services();
        let capabilities = services.platform.capabilities().await.unwrap();
        assert_eq!(capabilities.supports_local_asr, crate::local_asr::AVAILABLE);
        assert!(!capabilities.supports_local_qwen3_mlx);
        let api = &services.local_asr;
        for (engine, available) in [
            (openless_core::LocalAsrRuntime::Generic, false),
            (openless_core::LocalAsrRuntime::Foundry, false),
            (openless_core::LocalAsrRuntime::SherpaOnnx, crate::local_asr::AVAILABLE),
        ] {
            let status = api.runtime_status(engine).await.unwrap();
            assert_eq!(status.available, available);
            assert!(!status.loaded);
            let models = api.list_models(engine).await.unwrap();
            if available { assert!(!models.is_empty()); }
        }
        assert!(api.storage_settings().await.unwrap().models_root_dir.is_absolute());
        runtime.backend.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(data_dir);
    }
}
