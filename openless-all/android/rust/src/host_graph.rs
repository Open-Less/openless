//! One repository opening and one native provider/model/recorder dependency graph.
//! Construction performs no recognition, microphone start or provider request.
use crate::{asr, capture_host::CaptureHost};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendRepositories, CredentialStore,
    ModelRuntimeAdapter, ModelStore, OpenLessBackend, ProviderService, TaskSpawner,
};
use std::sync::Arc;

struct CaptureFeedback(Arc<CaptureHost>);
impl openless_core::HostActions for CaptureFeedback {
    fn request(&self, action: openless_core::HostAction) -> Result<(), BackendError> {
        match action {
            openless_core::HostAction::ShowDictationFeedback => self.0.feedback_request(true),
            openless_core::HostAction::HideDictationFeedback => self.0.feedback_request(false),
            _ => Err(BackendError::new(
                openless_core::BackendErrorCode::Unsupported,
                "native platform action is not connected",
            )),
        }
    }
}

pub struct NativeGraph {
    pub backend: Arc<OpenLessBackend>,
    pub capture: Arc<CaptureHost>,
    pub models: Arc<ModelStore>,
    pub model_runtime: Arc<dyn ModelRuntimeAdapter>,
}

pub fn construct(
    config: BackendConfig,
    credentials: Arc<dyn CredentialStore>,
    spawner: Arc<dyn TaskSpawner>,
) -> Result<NativeGraph, BackendError> {
    // Core owns preference salvage, style synchronization and recovery fences.
    // Reuse this exact store in Core.new rather than reopening/potentially writing
    // a second PreferencesStore just to choose the model directory.
    let data_dir = config.data_dir.clone();
    let repositories = BackendRepositories::open_with_profile(&config.data_dir, &config.platform_profile)?;
    // Android exposes text-history count and debug-audio duration as separate policies.
    repositories.history.use_count_only_retention();
    let preferences = repositories.preferences.get();
    let ports = asr::build(
        credentials.clone(),
        spawner.clone(),
        config.data_dir.clone(),
        Some(preferences.local_asr_models_base_dir.clone()),
    )?;
    let capture = CaptureHost::new(spawner.clone());
    let recorder = capture.recorder(config.data_dir.clone());
    let mut deps = BackendDependencies::unsupported();
    deps.task_spawner = spawner.clone();
    deps.host_actions = Arc::new(CaptureFeedback(capture.clone()));
    deps.credential_store = credentials.clone();
    deps.marketplace_config = Some(openless_core::MarketplaceConfig::production().with_encrypted_sync(
        openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
            service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
        },
    ));
    deps.dictation_engine = ports.dictation_engine(recorder)?;
    deps.text_inserter = crate::insertion::make_inserter();
    deps.local_asr_runtime = Some(ports.local_asr_runtime.clone());
    deps.services
        .configure_model_store(ports.model_store.clone());
    deps.services.configure_auxiliary_runtime(
        ports.auxiliary_polisher.clone(),
        ports.transcription.clone(),
    );
    deps.services.provider = Arc::new(
        ProviderService::new(credentials, spawner)
            .with_native_transcription(ports.transcription.clone()),
    );
    // Platform feedback, insertion and other unported effects stay explicitly
    // Unsupported. Attaching engines is not permission to enable a UI control.
    let backend = Arc::new(OpenLessBackend::new_with_repositories(
        config,
        deps,
        repositories,
    )?);
    // Core refuses every restore without this hook, before any journal/write.
    // Bind before backend.start so startup recovery has the same real runtime.
    backend.bind_restore_runtime_effects(Arc::new(crate::restore_runtime::AndroidRestoreEffects::new(
        &backend, ports.model_store.clone(), data_dir,
    )))?;
    capture.attach_backend(Arc::downgrade(&backend))?;
    Ok(NativeGraph {
        backend,
        capture,
        models: ports.model_store,
        model_runtime: ports.local_asr_runtime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn graph_uses_saved_custom_model_root_without_opening_a_microphone() {
        let root = std::env::temp_dir().join(format!(
            "native-host-graph-{}",
            openless_core::SessionId::new()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let custom = root.join("chosen-model-base");
        let mut prefs = openless_core::UserPreferences::default();
        prefs.local_asr_models_base_dir = custom.to_string_lossy().into_owned();
        std::fs::write(
            root.join("preferences.json"),
            serde_json::to_vec(&prefs).unwrap(),
        )
        .unwrap();
        let graph = construct(
            BackendConfig {
                data_dir: root.clone(),
                cache_dir: root.join("cache"),
                ..BackendConfig::for_profile(
                    crate::platform_profile().with_capabilities(Default::default()),
                )
            },
            Arc::new(openless_core::credentials::InMemoryCredentialStore::default()),
            Arc::new(openless_core::TokioTaskSpawner),
        )
        .unwrap();
        assert_eq!(
            graph.models.models_root_dir(),
            custom.join("OpenLess/models")
        );
        assert!(graph.backend.snapshot().dictation.session_id.is_none());
        let effects = Arc::new(crate::restore_runtime::AndroidRestoreEffects::new(&graph.backend,graph.models.clone(),root.clone()));
        // The production graph, not just Core fixtures, must bind admission.
        assert!(graph.backend.bind_restore_runtime_effects(effects.clone()).is_err());
        openless_core::config::RestoreRuntimeEffects::apply_target(effects.as_ref(),graph.backend.get_preferences()).await.unwrap();
        let mut changed=graph.backend.get_preferences();
        changed.local_asr_models_base_dir=root.join("do-not-move-models").to_string_lossy().into_owned();
        assert!(openless_core::config::RestoreRuntimeEffects::apply_target(effects.as_ref(),changed).await.is_err());
        assert_eq!(graph.models.models_root_dir(),custom.join("OpenLess/models"));
        assert!(graph.backend.snapshot().dictation.session_id.is_none());
        assert!(!graph
            .model_runtime
            .engine_available(openless_core::LocalAsrRuntime::Foundry));
        drop(graph);
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("native-host-graph-"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
