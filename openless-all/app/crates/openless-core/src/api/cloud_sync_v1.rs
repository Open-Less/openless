use super::*;

impl OpenLessBackend {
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

    pub fn platform_profile(&self) -> &crate::PlatformProfile {
        &self.config.platform_profile
    }

    pub fn platform_capabilities(&self) -> &crate::PlatformCapabilities {
        self.config.platform_capabilities()
    }

    pub fn config(&self) -> &BackendConfig {
        &self.config
    }

    /// Return the versioned domain interfaces used by non-Tauri hosts.
    ///
    /// Each service is an independently replaceable port.  A missing adapter
    /// returns `BackendErrorCode::Unsupported`; callers never need to inspect
    /// the concrete implementation.
    pub fn services(&self) -> &crate::domains::BackendServices {
        &self.deps.services
    }

    #[cfg(feature = "ask-attachments")]
    pub fn create_standalone_ask(
        &self,
        context: Arc<dyn crate::ask::ContextProvider>,
        assistant_context: Arc<dyn crate::assistant_api::AssistantContextProvider>,
        attachments: Arc<dyn crate::ask::AttachmentReader>,
    ) -> crate::ask::StandaloneQaService {
        use crate::ask::{AskUsagePersistence, ConfiguredAskModels, StandaloneQaDependencies};
        let models = Arc::new(ConfiguredAskModels::new(
            self.deps.credential_store.clone(),
            self.preferences.clone(),
        ));
        let search = Arc::new(crate::ask_search::WebSearchTool::new(
            self.deps.credential_store.clone(),
        ));
        let usage = self
            .deps
            .services
            .usage_recorder
            .clone()
            .map(|recorder| AskUsagePersistence {
                recorder,
                clock: self.clock.clone(),
            });
        let assistant = Arc::new(crate::assistant::PersonalAssistant::new(
            crate::assistant::AssistantDependencies {
                models: models.clone(),
                context: assistant_context,
                search: search.clone(),
                usage: usage.as_ref().map(|usage| AskUsagePersistence {
                    recorder: usage.recorder.clone(),
                    clock: usage.clock.clone(),
                }),
            },
        ));
        crate::ask::StandaloneQaService::new(StandaloneQaDependencies {
            assistant,
            models,
            context,
            search,
            attachments,
            spawner: self.deps.task_spawner.clone(),
            history: self.deps.services.qa.ask_history_sink(),
            usage,
        })
    }

    pub(super) fn cloud_sync_service(&self) -> Result<&crate::cloud_sync::CloudSyncService, BackendError> {
        self.cloud_sync.as_ref().ok_or_else(|| {
            BackendError::new(BackendErrorCode::Unsupported, "官方云同步服务尚未配置。")
        })
    }

    /// Read cloud metadata without returning private snapshot contents or GitHub credentials to a UI.
    pub async fn cloud_sync_status(&self) -> Result<crate::CloudSyncStatus, BackendError> {
        self.cloud_sync_service()?.status().await
    }

    pub async fn cloud_sync_upload(
        &self,
        base_revision: u64,
        ui_preferences: crate::CloudSyncUiPreferences,
    ) -> Result<crate::CloudSyncStatus, BackendError> {
        self.cloud_sync_service()?
            .upload(base_revision, ui_preferences)
            .await
    }

    /// The caller must obtain the user's confirmation before replacing local portable data.
    pub async fn cloud_sync_restore(&self) -> Result<crate::CloudSyncRestoreResult, BackendError> {
        let restored = self.cloud_sync_service()?.restore().await?;
        self.publish_preferences_changed();
        self.publish_vocabulary_changed();
        self.publish_style_packs_changed();
        Ok(restored)
    }

    pub async fn cloud_sync_delete(
        &self,
        base_revision: u64,
    ) -> Result<crate::CloudSyncStatus, BackendError> {
        self.cloud_sync_service()?.delete(base_revision).await
    }
}
