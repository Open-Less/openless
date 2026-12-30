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

struct AndroidRestoreRuntimeEffects {
    backend: std::sync::Weak<OpenLessBackend>,
}

impl openless_core::config::RestoreRuntimeEffects for AndroidRestoreRuntimeEffects {
    fn apply_target(
        &self,
        target: openless_core::UserPreferences,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let weak = self.backend.clone();
        Box::pin(async move {
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            if let Some(backend) = weak.upgrade() {
                backend.reset_restored_runtime_preferences();
            }
            Ok(())
        })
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
    crate::host_profiles::platform_policy::install()?;
    openless_adapters_storage::filesystem::install();
    // Core owns preference salvage, style synchronization and recovery fences.
    // Reuse this exact store in Core.new rather than reopening/potentially writing
    // a second PreferencesStore just to choose the model directory.
    let repositories = BackendRepositories::open(&config.data_dir, &config.platform_profile)?;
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
    deps.github_identity = Default::default();
    deps.mobile_product_whitelist = true;
    deps.marketplace_config = Some(openless_core::MarketplaceConfig::production());
    deps.task_spawner = spawner.clone();
    deps.host_actions = Arc::new(CaptureFeedback(capture.clone()));
    deps.credential_store = credentials.clone();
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
    backend.bind_restore_runtime_effects(Arc::new(AndroidRestoreRuntimeEffects {
        backend: Arc::downgrade(&backend),
    }))?;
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
        let prefs = openless_core::UserPreferences {
            local_asr_models_base_dir: custom.to_string_lossy().into_owned(),
            ..Default::default()
        };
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
