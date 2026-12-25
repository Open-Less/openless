//! Assemble the shared repositories and inject platform adapters once per backend.

use super::*;

/// Repository bundle shared by every host-facing facade in one process.
///
/// The host and Core must use the same
/// instances; opening the same JSON files twice would create divergent
/// in-memory snapshots even though the paths are identical.
#[derive(Clone)]
pub struct BackendRepositories {
    pub preferences: Arc<PreferencesStore>,
    pub history: Arc<HistoryStore>,
    pub activity: Arc<ActivityStore>,
    pub expression_profile: crate::expression_observation::SharedExpressionProfile,
    pub vocabulary: Arc<DictionaryStore>,
    pub correction_rules: Arc<CorrectionRuleStore>,
    pub style_packs: Arc<StylePackStore>,
}

impl BackendRepositories {
    pub fn open(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_with_profile(data_dir, profile)
    }

    pub fn open_with_profile(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_stores(data_dir, profile, false)
    }

    /// A desktop installation must surface an unreadable store rather than
    /// silently editing a temporary replacement.
    pub fn open_persistent(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_stores(data_dir, profile, true)
    }

    fn open_stores(
        data_dir: &std::path::Path,
        profile: &crate::PlatformProfile,
        persistent: bool,
    ) -> Result<Self, BackendError> {
        let preferences = Arc::new(PreferencesStore::at_data_dir_with_profile(
            data_dir, profile,
        )?);
        let mut preference_snapshot = preferences.get();
        let style_packs = Arc::new(
            match StylePackStore::at_data_dir_with_preferences(data_dir, &preference_snapshot) {
                Ok(store) => store,
                Err(error) if persistent => return Err(error),
                Err(_) => StylePackStore::in_memory(),
            },
        );
        let activity = Arc::new(
            match ActivityStore::at_data_dir_with_apps_file(data_dir, &profile.activity_apps_file) {
                Ok(store) => store,
                Err(error) if persistent => return Err(error),
                Err(_) => ActivityStore::in_memory(profile),
            },
        );
        if !crate::cloud_sync_e2ee_store::gate::recovery_pending_for_path(
            &data_dir.join("preferences.json"),
        ) && sync_style_pack_preferences(&mut preference_snapshot, &style_packs.list()?)
        {
            preferences.set(preference_snapshot)?;
        }
        Ok(Self {
            preferences,
            history: Arc::new(HistoryStore::at_data_dir(data_dir)),
            activity,
            expression_profile:
                crate::expression_observation::open_shared_expression_profile_at_data_dir(data_dir),
            vocabulary: Arc::new(DictionaryStore::at_data_dir(data_dir)),
            correction_rules: Arc::new(CorrectionRuleStore::at_data_dir(data_dir)),
            style_packs,
        })
    }
}

impl OpenLessBackend {
    /// Construct an explicitly unavailable Core so the native shell can show
    /// its startup error instead of panicking before any window is visible.
    /// This path never opens the user's files or a credential store.
    pub fn blocked_startup(config: BackendConfig, error: BackendError) -> Self {
        let isolated_path =
            std::env::temp_dir().join(format!("openless-startup-blocked-{}", uuid::Uuid::new_v4()));
        Self::blocked_startup_at(config, error, isolated_path)
    }

    pub(in crate::api) fn blocked_startup_at(
        mut config: BackendConfig,
        error: BackendError,
        isolated_path: std::path::PathBuf,
    ) -> Self {
        // A blocked backend must not touch either the failed data path or this placeholder.
        config.data_dir = isolated_path;
        let repositories = BackendRepositories {
            preferences: Arc::new(PreferencesStore::in_memory_with_profile(
                &config.platform_profile,
            )),
            history: Arc::new(HistoryStore::at_path(std::path::PathBuf::new())),
            activity: Arc::new(ActivityStore::in_memory(&config.platform_profile)),
            expression_profile: Arc::new(Mutex::new(None)),
            vocabulary: Arc::new(DictionaryStore::at_path(std::path::PathBuf::new())),
            correction_rules: Arc::new(CorrectionRuleStore::at_path(std::path::PathBuf::new())),
            style_packs: Arc::new(StylePackStore::in_memory()),
        };
        let denied = error.clone();
        let guard: crate::domains::RuntimeRestoreGuard = Arc::new(move || Err(denied.clone()));
        // The constructor binds the runtime guard for every runtime entry point.
        // Supply the blocked guard during construction so it is not replaced after
        // the OnceLock-based bindings have already been initialized.
        let mut backend = Self::new_with_repositories_and_clock_and_restore_guard(
            config,
            BackendDependencies::unsupported(),
            repositories,
            Arc::new(SystemClock),
            Some(Arc::clone(&guard)),
        )
        .expect("memory-only blocked backend is constructible");
        backend.startup_error = Some(error);
        backend
    }

    pub fn new(config: BackendConfig, deps: BackendDependencies) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        let repositories =
            BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile)?;
        Self::new_with_repositories_and_clock(config, deps, repositories, Arc::new(SystemClock))
    }

    pub fn new_with_clock(
        config: BackendConfig,
        deps: BackendDependencies,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        let repositories =
            BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile)?;
        Self::new_with_repositories_and_clock(config, deps, repositories, clock)
    }

    pub fn new_with_repositories(
        config: BackendConfig,
        deps: BackendDependencies,
        repositories: BackendRepositories,
    ) -> Result<Self, BackendError> {
        Self::new_with_repositories_and_clock(config, deps, repositories, Arc::new(SystemClock))
    }

    pub fn new_with_repositories_and_clock(
        config: BackendConfig,
        deps: BackendDependencies,
        repositories: BackendRepositories,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, BackendError> {
        Self::new_with_repositories_and_clock_and_restore_guard(
            config,
            deps,
            repositories,
            clock,
            None,
        )
    }

    fn new_with_repositories_and_clock_and_restore_guard(
        mut config: BackendConfig,
        mut deps: BackendDependencies,
        repositories: BackendRepositories,
        clock: Arc<dyn Clock>,
        restore_guard: Option<crate::domains::RuntimeRestoreGuard>,
    ) -> Result<Self, BackendError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "data directory is required",
            ));
        }
        // Both lists determine which extension names the settings decoder accepts.
        let store_profile = repositories.preferences.platform_profile();
        config
            .platform_profile
            .preference_extensions
            .clone_from(&store_profile.preference_extensions);
        config
            .platform_profile
            .deprecated_preference_keys
            .clone_from(&store_profile.deprecated_preference_keys);
        let config = Arc::new(config);
        let app_styles = if restore_guard.is_some() {
            AppStyleStore::in_memory()
        } else {
            AppStyleStore::open_with_profile(
                &config.data_dir,
                deps.marketplace_config
                    .as_ref()
                    .map(|config| config.base_url.clone()),
                &config.platform_profile,
            )
        };
        let events = Arc::new(EventBus::new(256));
        // Retention and time-range queries must use the backend's clock.
        repositories.history.attach_clock(Arc::clone(&clock));
        let preferences_revision = Arc::new(AtomicU64::new(0));
        let style_pack_revision = Arc::new(AtomicU64::new(0));
        let history_revision = Arc::new(AtomicU64::new(0));
        let vocabulary_revision = Arc::new(AtomicU64::new(0));
        let settings_write_gate = Arc::new(Mutex::new(()));
        deps.services.less_computer.bind_testing_features(
            Arc::clone(&repositories.preferences),
            Arc::clone(&settings_write_gate),
        );
        let voice_sessions = Arc::clone(&deps.services.voice_sessions);
        let runtime_start_work = Arc::new(crate::voice_session::RuntimeActivityGate::default());
        deps.services.selection_voice =
            Arc::new(crate::selection_voice_service::SelectionVoiceService::new(
                Arc::clone(&config),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.history),
                Arc::clone(&history_revision),
                Arc::clone(&clock),
                Arc::clone(&repositories.vocabulary),
                Arc::clone(&vocabulary_revision),
                Arc::clone(&repositories.correction_rules),
                Arc::clone(&repositories.activity),
                Arc::clone(&deps.credential_store),
                Arc::clone(&repositories.style_packs),
                deps.selection_polisher.clone(),
                Arc::clone(&voice_sessions),
                deps.selection_runtime.clone(),
            ));
        if let Some(process) = deps.services.take_coding_agent_process() {
            let runner = Arc::new(crate::coding_agent::CodingAgentRunner::new(Arc::clone(
                &process,
            )));
            deps.services.less_computer.bind_runner(Arc::clone(&runner));
            deps.services.coding_agent = Arc::new(crate::coding_agent::CodingAgentService::new(
                runner,
                process,
                Arc::clone(&deps.services.less_computer),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&repositories.preferences),
                Arc::clone(&settings_write_gate),
            ));
        }
        if let Some(runtime) = deps.local_asr_runtime.take() {
            let model_store = match deps.services.model_store.clone() {
                Some(store) => store,
                None => {
                    let store = Arc::new(crate::model_store::ModelStore::new(
                        crate::model_store::ModelStoreConfig::new(config.data_dir.join("models"))?,
                    )?);
                    deps.services.configure_model_store(Arc::clone(&store));
                    store
                }
            };
            let legacy_root = config.data_dir.join("models");
            model_store.migrate_legacy_root(&legacy_root)?;
            let current_root = model_store.models_root_dir();
            if current_root != legacy_root {
                model_store.migrate_legacy_root(&current_root)?;
            }
            let model_events = BackendEventPublisher::new(Arc::clone(&events));
            model_store.set_progress_sink(Arc::new(
                move |progress: crate::ModelDownloadProgress| {
                    model_events.publish(
                        None,
                        BackendEventKind::LocalAsrDownloadProgress(
                            crate::events::LocalAsrDownloadProgress {
                                runtime: match progress.runtime {
                                    crate::LocalAsrRuntime::Generic => {
                                        crate::events::LocalAsrRuntimeKind::Generic
                                    }
                                    crate::LocalAsrRuntime::Foundry => {
                                        crate::events::LocalAsrRuntimeKind::Foundry
                                    }
                                    crate::LocalAsrRuntime::SherpaOnnx => {
                                        crate::events::LocalAsrRuntimeKind::SherpaOnnx
                                    }
                                },
                                model_id: progress.model_id,
                                file: progress.file,
                                file_index: progress.file_index,
                                file_count: progress.file_count,
                                bytes_downloaded: progress.bytes_downloaded,
                                bytes_total: progress.bytes_total,
                                phase: match progress.phase {
                                    crate::ModelDownloadPhase::Started => {
                                        crate::events::LocalAsrDownloadPhase::Started
                                    }
                                    crate::ModelDownloadPhase::Progress => {
                                        crate::events::LocalAsrDownloadPhase::Progress
                                    }
                                    crate::ModelDownloadPhase::Finished => {
                                        crate::events::LocalAsrDownloadPhase::Finished
                                    }
                                    crate::ModelDownloadPhase::Cancelled => {
                                        crate::events::LocalAsrDownloadPhase::Cancelled
                                    }
                                    crate::ModelDownloadPhase::Failed => {
                                        crate::events::LocalAsrDownloadPhase::Failed
                                    }
                                },
                                error: progress.error,
                            },
                        ),
                    );
                },
            ));
            deps.services.local_asr = Arc::new(
                crate::local_asr_service::LocalAsrService::new(
                    Arc::clone(&repositories.preferences),
                    runtime,
                    model_store,
                    config.data_dir.join("models"),
                    BackendEventPublisher::new(Arc::clone(&events)),
                    Arc::clone(&preferences_revision),
                    Arc::clone(&deps.credential_store),
                )
                .with_storage_namespace(&config.platform_profile.local_asr_storage_namespace)?,
            );
        }
        let mut encrypted_sync = None;
        let mut encrypted_sync_store = None;
        if let Some(mut marketplace_config) = deps.marketplace_config.take() {
            let github_client_id = marketplace_config.github_client_id.clone();
            let sync_config = marketplace_config.encrypted_sync_config.take();
            let mobile_product_whitelist = marketplace_config.mobile_product_whitelist;
            let marketplace = Arc::new(crate::marketplace::MarketplaceService::new(
                marketplace_config,
                Arc::clone(&deps.credential_store),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.style_packs),
                BackendEventPublisher::new(Arc::clone(&events)),
                Arc::clone(&style_pack_revision),
            )?);
            deps.services.marketplace = marketplace.clone();
            if let Some(sync_config) = sync_config {
                match crate::cloud_sync_e2ee::build(
                    sync_config,
                    mobile_product_whitelist,
                    &config.data_dir,
                    repositories.clone(),
                    Arc::clone(&deps.credential_store),
                    Arc::clone(&marketplace),
                    github_client_id,
                    BackendEventPublisher::new(Arc::clone(&events)),
                    Arc::clone(&deps.task_spawner),
                ) {
                    Ok((service, store)) => {
                        encrypted_sync = Some(service);
                        encrypted_sync_store = Some(store);
                    }
                    Err(error) if error.code == BackendErrorCode::Unsupported => {
                        return Err(error);
                    }
                    Err(error) => {
                        log::warn!(
                            "[core] encrypted sync unavailable at startup ({:?}); continuing without blocking local runtime",
                            error.code
                        );
                    }
                }
            }
        }
        let local_migration_store = if restore_guard.is_some() {
            // Blocked startup must not depend on filesystem or credential availability.
            None
        } else if let Some(store) = &encrypted_sync_store {
            Some(Arc::clone(store))
        } else {
            match crate::cloud_sync_e2ee::build_local_store(
                &config.data_dir,
                repositories.clone(),
                Arc::clone(&deps.credential_store),
                env!("CARGO_PKG_VERSION").into(),
                Arc::clone(&deps.task_spawner),
            ) {
                Ok(store) => Some(store),
                Err(error) => {
                    log::warn!(
                        "[core] local sync store unavailable at startup ({:?}); continuing without blocking local runtime",
                        error.code
                    );
                    None
                }
            }
        };
        match (
            deps.selection_runtime.take(),
            deps.selection_polisher.take(),
        ) {
            (Some(runtime), Some(polisher)) => {
                deps.services.selection =
                    Arc::new(crate::selection_service::SelectionService::new(
                        crate::selection_service::SelectionServiceDependencies {
                            config: Arc::clone(&config),
                            preferences: Arc::clone(&repositories.preferences),
                            style_packs: Arc::clone(&repositories.style_packs),
                            runtime,
                            polisher,
                            host_actions: Arc::clone(&deps.host_actions),
                            events: BackendEventPublisher::new(Arc::clone(&events)),
                            history: Arc::clone(&repositories.history),
                            history_revision: Arc::clone(&history_revision),
                            clock: Arc::clone(&clock),
                            vocabulary: Arc::clone(&repositories.vocabulary),
                            vocabulary_revision: Arc::clone(&vocabulary_revision),
                            correction_rules: Arc::clone(&repositories.correction_rules),
                            activity: Arc::clone(&repositories.activity),
                            credential_store: Arc::clone(&deps.credential_store),
                        },
                    ));
            }
            (None, None) => {}
            _ => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection runtime and polisher must be configured together",
                ));
            }
        }
        if let Some(runtime) = deps.qa_runtime.take() {
            deps.services.qa = Arc::new(crate::qa_service::QaService::new_with_persistence(
                runtime,
                Arc::clone(&deps.host_actions),
                crate::qa_service::QaPersistence::new(
                    Arc::clone(&config),
                    Arc::clone(&repositories.preferences),
                    Arc::clone(&repositories.history),
                    Arc::clone(&history_revision),
                    Arc::clone(&clock),
                ),
                Arc::clone(&deps.services.selection_voice),
                Arc::clone(&voice_sessions),
            ));
        }
        deps.services
            .selection_voice
            .bind_qa(Arc::downgrade(&deps.services.qa));
        if let Some((polisher, transcription)) = deps.services.take_auxiliary_runtime() {
            deps.services.auxiliary = Arc::new(crate::auxiliary::AuxiliaryService::new(
                Arc::clone(&config),
                Arc::clone(&repositories.preferences),
                Arc::clone(&repositories.style_packs),
                Arc::clone(&repositories.vocabulary),
                Arc::clone(&deps.credential_store),
                polisher,
                transcription,
                Arc::clone(&deps.task_spawner),
            ));
        }
        deps.services
            .qa
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        deps.services
            .less_computer
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        deps.services
            .remote_input
            .bind_event_publisher(BackendEventPublisher::new(Arc::clone(&events)));
        {
            let guard: crate::domains::RuntimeRestoreGuard = if let Some(guard) = restore_guard {
                guard
            } else if let Some(store) = &local_migration_store {
                let weak_store = Arc::downgrade(store);
                Arc::new(move || {
                    let store = weak_store.upgrade().ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "runtime restore source is unavailable",
                        )
                    })?;
                    store.ensure_runtime_available().map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::Busy,
                            "encrypted sync restore must finish before starting runtime work",
                        )
                    })
                })
            } else {
                // Sync store could not initialize (e.g. broken encrypted-sync/ directory);
                // no atomic restore can run, so never block local dictation/runtime.
                Arc::new(|| Ok(()))
            };
            voice_sessions.bind_restore_guard(Arc::clone(&guard))?;
            runtime_start_work.bind(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .qa
                .bind_runtime_restore_guard(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .selection
                .bind_runtime_restore_guard(Arc::clone(&guard), Arc::clone(&deps.task_spawner))?;
            deps.services
                .selection_voice
                .bind_runtime_restore_guard(guard, Arc::clone(&deps.task_spawner))?;
            let voice = Arc::downgrade(&voice_sessions);
            let starts = Arc::downgrade(&runtime_start_work);
            let qa = Arc::downgrade(&deps.services.qa);
            let selection = Arc::downgrade(&deps.services.selection);
            let selection_voice = Arc::downgrade(&deps.services.selection_voice);
            // Each probe releases its lock before the next one. Starts check
            // Store's already-raised flag while holding the matching lock.
            // Both directions are weak, so neither binding owns the backend.
            if let Some(store) = &local_migration_store {
                store
                    .bind_runtime_idle_probe(Arc::new(move || {
                        voice
                            .upgrade()
                            .is_some_and(|gate| gate.runtime_restore_idle())
                            && starts
                                .upgrade()
                                .is_some_and(|gate| gate.runtime_restore_idle())
                            && qa
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                            && selection
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                            && selection_voice
                                .upgrade()
                                .is_some_and(|service| service.runtime_restore_idle())
                    }))
                    .map_err(|_| {
                        BackendError::new(
                            BackendErrorCode::InvalidState,
                            "failed to bind encrypted sync runtime barrier",
                        )
                    })?;
            }
        }
        Ok(Self {
            config,
            startup_error: None,
            deps,
            clock,
            events,
            state: Arc::new(RwLock::new(MutableState {
                running: false,
                dictation: DictationStateSnapshot::default(),
                processing_dictations: HashMap::new(),
                dictation_context: None,
                dictation_start_output_target: None,
                dictation_translation_requested: None,
                dictation_style_selection: None,
                dictation_style_epoch: 0,
                dictation_style_picker_enabled: repositories
                    .preferences
                    .get()
                    .skip_auto_style_picker_enabled,
                dictation_style_needs_update: false,
                dictation_destination_changed: false,
                credentials: CredentialsStatus::default(),
                transcripts: HashMap::new(),
                recording_fault_cleanup: None,
                silence_monitor: None,
            })),
            phase_changed: Arc::new(tokio::sync::Notify::new()),
            hotkey: Mutex::new(crate::hotkey_interpreter::HotkeyInterpreter::default()),
            hotkey_dispatch_gate: tokio::sync::Mutex::new(()),
            pending_audio_captures: Arc::new(Mutex::new(HashMap::new())),
            less_computer_hotkey_press_at: Mutex::new(None),
            vocabulary: repositories.vocabulary,
            correction_rules: repositories.correction_rules,
            vocabulary_revision,
            history: repositories.history,
            history_revision,
            main_dictation_trace: Default::default(),
            activity: repositories.activity,
            expression_profile: repositories.expression_profile,
            style_packs: repositories.style_packs,
            style_pack_revision,
            app_styles,
            preferences: repositories.preferences,
            preferences_revision,
            dictation_provider_warmth: Mutex::new(None),
            provider_credentials_revision: Default::default(),
            settings_write_gate,
            local_asr_channel_gate: tokio::sync::Mutex::new(()),
            dictation_delivery_queue: Default::default(),
            capture_stopping_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            pending_persistence_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            persistence_drained: Arc::new(tokio::sync::Notify::new()),
            encrypted_sync,
            encrypted_sync_store,
            local_migration_store,
            history_learning: Mutex::new(Default::default()),
            pending_corrections: Arc::new(Mutex::new(Vec::new())),
            edit_observation_generation: Arc::new(AtomicU64::new(0)),
            text_insertions: Arc::new(Mutex::new(HashMap::new())),
            voice_sessions,
            runtime_start_work,
            less_computer_voice_controls: Arc::new(Mutex::new(HashMap::new())),
            voice_activation_handle: Arc::new(Mutex::new(None)),
            voice_activation_generation: Arc::new(AtomicU64::new(0)),
            voice_activation_handoff_generation: AtomicU64::new(0),
            voice_activation_configure_gate: tokio::sync::Mutex::new(()),
            voice_activation_link: Mutex::new(
                crate::voice_activation_hotkey::VoiceActivationLink::default(),
            ),
            backend_lifecycle_gate: tokio::sync::Mutex::new(()),
            backend_shutdown_requested: AtomicBool::new(false),
            voice_activation_session: Arc::new(Mutex::new(None)),
        })
    }

    pub fn repositories(&self) -> BackendRepositories {
        BackendRepositories {
            preferences: Arc::clone(&self.preferences),
            history: Arc::clone(&self.history),
            activity: Arc::clone(&self.activity),
            expression_profile: Arc::clone(&self.expression_profile),
            vocabulary: Arc::clone(&self.vocabulary),
            correction_rules: Arc::clone(&self.correction_rules),
            style_packs: Arc::clone(&self.style_packs),
        }
    }
}
