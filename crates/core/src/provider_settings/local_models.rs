//! Local model availability, selection and status from the installed ASR services.
use super::DesktopPlatform;
use crate::{
    experimental_asr::{ExperimentalAsrModel, ExperimentalAsrPhase, ExperimentalAsrStatus},
    BackendError, BackendErrorCode, LocalAsrActivationRequest, LocalAsrMirror, LocalAsrModel,
    LocalAsrModelCard, LocalAsrRemoteInfo, LocalAsrRuntime as Runtime, LocalAsrRuntimeStatus,
    LocalAsrSettings, LocalAsrStorageSettings, LocalAsrTarget, LocalAsrTestResult, OpenLessBackend,
    SherpaPhase, UserPreferences,
};
use std::borrow::Cow;

#[derive(PartialEq, Eq)]
pub struct CatalogPreferences {
    local_asr_mirror: String,
    local_asr_keep_loaded_secs: u32,
    local_asr_models_base_dir: String,
    foundry_local_asr_model: String,
    foundry_local_runtime_source: String,
    foundry_local_asr_language_hint: String,
    foundry_local_asr_keep_loaded_secs: u32,
    sherpa_onnx_model: String,
    sherpa_onnx_language_hint: String,
    sherpa_onnx_keep_loaded_secs: u32,
    local_asr_fallback_enabled: bool,
}

impl From<&UserPreferences> for CatalogPreferences {
    fn from(p: &UserPreferences) -> Self {
        Self {
            local_asr_mirror: p.local_asr_mirror.clone(),
            local_asr_keep_loaded_secs: p.local_asr_keep_loaded_secs,
            local_asr_models_base_dir: p.local_asr_models_base_dir.clone(),
            foundry_local_asr_model: p.foundry_local_asr_model.clone(),
            foundry_local_runtime_source: p.foundry_local_runtime_source.clone(),
            foundry_local_asr_language_hint: p.foundry_local_asr_language_hint.clone(),
            foundry_local_asr_keep_loaded_secs: p.foundry_local_asr_keep_loaded_secs,
            sherpa_onnx_model: p.sherpa_onnx_model.clone(),
            sherpa_onnx_language_hint: p.sherpa_onnx_language_hint.clone(),
            sherpa_onnx_keep_loaded_secs: p.sherpa_onnx_keep_loaded_secs,
            local_asr_fallback_enabled: p.local_asr_fallback_enabled,
        }
    }
}

#[derive(Default)]
pub struct Catalog {
    pub engines: Vec<Engine>,
    pub experimental: Vec<ExperimentalAsrStatus>,
    pub storage: Option<LocalAsrStorageSettings>,
}

pub struct Engine {
    pub settings: LocalAsrSettings,
    pub status: Option<LocalAsrRuntimeStatus>,
    pub models: Vec<LocalAsrModel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    RuntimeOnly,
    DefaultProvider,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Fetch,
    Cancel,
    Prepare,
    Test,
    Clean,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeCommand {
    CancelPrepare,
    Release,
    Preload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installation {
    Downloading,
    Installed,
    Missing {
        partial: bool,
        requires_prepare: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryAction {
    Remove,
    Wait,
    Cancel,
    Prepare,
    Retry,
}

impl DesktopPlatform {
    pub fn experimental_models(self) -> bool {
        self == Self::MacOs
    }

    fn model_runtimes(self) -> &'static [Runtime] {
        match self {
            Self::MacOs => &[],
            Self::Windows => &[Runtime::SherpaOnnx, Runtime::Foundry, Runtime::Generic],
            Self::Linux => &[Runtime::SherpaOnnx, Runtime::Generic],
        }
    }
}

impl Catalog {
    pub fn mirror_for(&self, runtime: Runtime) -> Option<LocalAsrMirror> {
        self.engines
            .iter()
            .find(|e| e.settings.runtime == runtime)
            .map(|e| e.settings.mirror)
    }

    pub fn update_status(&mut self, status: &LocalAsrRuntimeStatus) -> bool {
        let Some(engine) = self
            .engines
            .iter_mut()
            .find(|e| e.settings.runtime == status.runtime)
        else {
            return false;
        };
        engine.status = Some(status.clone());
        true
    }

    pub fn installed_for(
        &self,
        provider: &str,
    ) -> Option<impl Iterator<Item = (&LocalAsrModel, bool)>> {
        let engine = self.engines.iter().find(|e| {
            e.settings.provider_id == provider || e.settings.runtime.provider_id() == provider
        })?;
        Some(
            engine
                .models
                .iter()
                .filter(|m| m.installed)
                .map(move |m| (m, engine.is_active(m))),
        )
    }

    pub fn has_pending_operations(&self) -> bool {
        use ExperimentalAsrPhase::*;
        self.experimental
            .iter()
            .any(|item| matches!(item.phase, Downloading | Preparing | Removing))
    }

    pub fn ready_for_guidance(&self) -> Vec<ExperimentalAsrModel> {
        self.experimental
            .iter()
            .filter(|item| item.phase == ExperimentalAsrPhase::Ready && item.needs_guidance)
            .map(|item| item.model)
            .collect()
    }

    pub fn experimental_status(
        &self,
        model: ExperimentalAsrModel,
    ) -> Cow<'_, ExperimentalAsrStatus> {
        if let Some(status) = self.experimental.iter().find(|s| s.model == model) {
            return Cow::Borrowed(status);
        }
        Cow::Owned(ExperimentalAsrStatus {
            model,
            enabled: false,
            available: false,
            phase: ExperimentalAsrPhase::Disabled,
            unavailable_reason: None,
            downloaded_bytes: 0,
            total_bytes: model.files().iter().map(|file| file.size_bytes).sum(),
            channel_id: None,
            needs_guidance: false,
            error: None,
        })
    }
}

impl Engine {
    pub fn is_active(&self, model: &LocalAsrModel) -> bool {
        self.settings.active_model == model.target.model_id()
    }
}

impl LocalAsrModel {
    pub fn in_library(&self) -> bool {
        self.installed || self.downloaded_bytes > 0
    }
    pub fn installation(&self, downloading: bool) -> Installation {
        if downloading {
            Installation::Downloading
        } else if self.installed {
            Installation::Installed
        } else {
            Installation::Missing {
                partial: self.downloaded_bytes > 0,
                requires_prepare: self.target.runtime == Runtime::Foundry,
            }
        }
    }
}

impl LocalAsrRuntimeStatus {
    pub fn command(&self) -> RuntimeCommand {
        if self.operation.is_some() {
            RuntimeCommand::CancelPrepare
        } else if self.loaded {
            RuntimeCommand::Release
        } else {
            RuntimeCommand::Preload
        }
    }
}

impl Runtime {
    pub fn language_hints(self) -> &'static [&'static str] {
        match self {
            Self::Generic => &[],
            Self::Foundry => &["", "zh", "en"],
            Self::SherpaOnnx => &["", "zh", "en", "ja", "ko", "yue"],
        }
    }
}

impl ExperimentalAsrStatus {
    pub fn can_toggle(&self) -> bool {
        self.phase != ExperimentalAsrPhase::Removing && (self.available || self.enabled)
    }
    pub fn has_removable_files(&self) -> bool {
        !self.enabled && self.downloaded_bytes > 0
    }
    pub fn in_progress(&self) -> bool {
        matches!(
            self.phase,
            ExperimentalAsrPhase::Downloading | ExperimentalAsrPhase::Preparing
        ) || self.downloaded_bytes > 0 && self.downloaded_bytes < self.total_bytes
    }
}

impl SherpaPhase {
    pub fn library_action(self) -> LibraryAction {
        match self {
            Self::Ready => LibraryAction::Remove,
            Self::Loading => LibraryAction::Wait,
            Self::Checking | Self::Downloading | Self::Verifying | Self::Extracting => {
                LibraryAction::Cancel
            }
            Self::Error | Self::Cancelled => LibraryAction::Retry,
            Self::Idle | Self::Removed => LibraryAction::Prepare,
        }
    }
}

impl OpenLessBackend {
    pub async fn local_model_catalog(
        &self,
        platform: DesktopPlatform,
    ) -> Result<Catalog, BackendError> {
        let mut catalog = Catalog::default();
        if platform.experimental_models() {
            if let Some(api) = self.services().experimental_asr.clone() {
                let result = tokio::task::spawn_blocking(move || api.status())
                    .await
                    .map_err(|error| {
                        BackendError::new(BackendErrorCode::Internal, error.to_string())
                    })?;
                catalog.experimental = result?;
            }
            return Ok(catalog);
        }
        let api = &self.services().local_asr;
        catalog.storage = api.storage_settings().await.ok();
        // A missing runtime or status must not hide other usable models.
        for &runtime in platform.model_runtimes() {
            let (settings, models, status) = tokio::join!(
                api.settings(runtime),
                api.list_models(runtime),
                api.runtime_status(runtime)
            );
            let (Ok(settings), Ok(models)) = (settings, models) else {
                continue;
            };
            if !models.is_empty() {
                catalog.engines.push(Engine {
                    settings,
                    models,
                    status: status.ok(),
                });
            }
        }
        Ok(catalog)
    }

    pub async fn select_local_model(
        &self,
        target: LocalAsrTarget,
        selection: Selection,
    ) -> Result<(), BackendError> {
        match selection {
            Selection::DefaultProvider => self
                .activate_local_asr(LocalAsrActivationRequest {
                    provider_id: target.runtime.provider_id().into(),
                    target,
                })
                .await
                .map(|_| ()),
            Selection::RuntimeOnly => self.services().local_asr.set_active_model(target).await,
        }
    }

    pub async fn local_model_details(
        &self,
        target: LocalAsrTarget,
        mirror: Option<LocalAsrMirror>,
    ) -> (Option<LocalAsrRemoteInfo>, Option<LocalAsrModelCard>) {
        let api = &self.services().local_asr;
        let (info, card) = tokio::join!(
            api.remote_info(target.clone(), mirror),
            api.model_card(target, mirror)
        );
        (info.ok(), card.ok())
    }

    pub async fn run_local_model_operation(
        &self,
        target: LocalAsrTarget,
        mirror: Option<LocalAsrMirror>,
        action: Operation,
    ) -> Result<Option<LocalAsrTestResult>, BackendError> {
        let api = &self.services().local_asr;
        match action {
            Operation::Fetch => api.start_download(target, mirror).await?,
            Operation::Cancel => api.cancel_download(target).await?,
            Operation::Prepare => {
                api.prepare(target).await?;
            }
            Operation::Test => return Ok(Some(api.test_model(target).await?)),
            Operation::Clean => api.cleanup_incomplete(target).await?,
            Operation::Remove => api.delete_model(target).await?,
        }
        Ok(None)
    }

    pub async fn control_local_runtime(
        &self,
        runtime: Runtime,
        action: RuntimeCommand,
    ) -> Result<(), BackendError> {
        let api = &self.services().local_asr;
        match action {
            RuntimeCommand::CancelPrepare => api.cancel_prepare(runtime).await,
            RuntimeCommand::Release => api.release(runtime).await,
            RuntimeCommand::Preload => api.preload(runtime).await,
        }
    }

    pub async fn prepare_sherpa_library(&self) -> Result<(), BackendError> {
        self.ensure_runtime_ready()?;
        let library = self.services().local_asr.sherpa_library().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::Unsupported,
                "Local inference is unavailable",
            )
        })?;
        library.prepare().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        testing::TestDataDir, BackendConfig, BackendDependencies, InMemoryCredentialStore,
        ModelRuntimeAdapter, NativeModelState,
    };
    use futures_util::future::BoxFuture;
    use std::sync::Arc;

    struct LocalRuntime;

    impl ModelRuntimeAdapter for LocalRuntime {
        fn engine_available(&self, _: Runtime) -> bool {
            true
        }

        fn inspect_native_models(
            &self,
            targets: Vec<LocalAsrTarget>,
        ) -> BoxFuture<'static, Result<Vec<NativeModelState>, BackendError>> {
            Box::pin(async move {
                Ok(targets
                    .into_iter()
                    .map(|target| NativeModelState {
                        installed: target.model_id() == "whisper-medium",
                        target,
                        size_bytes: Some(500),
                        display_name: None,
                    })
                    .collect())
            })
        }

        fn release(&self, _: Runtime) -> BoxFuture<'static, Result<(), BackendError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn backend(dir: &TestDataDir) -> OpenLessBackend {
        let mut deps = BackendDependencies::unsupported();
        deps.credential_store = Arc::new(InMemoryCredentialStore::default());
        deps.local_asr_runtime = Some(Arc::new(LocalRuntime));
        OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.path().to_owned(),
                ..Default::default()
            },
            deps,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn selection_and_default_provider_activation_are_distinct() {
        let dir = TestDataDir::new("model-selection");
        let core = backend(&dir);
        let previous = core.get_preferences().active_asr_provider;
        let target = LocalAsrTarget::parse(Runtime::Foundry, "whisper-medium").unwrap();
        core.select_local_model(target.clone(), Selection::RuntimeOnly)
            .await
            .unwrap();
        assert_eq!(core.get_preferences().active_asr_provider, previous);
        let catalog = core
            .local_model_catalog(DesktopPlatform::Windows)
            .await
            .unwrap();
        let selected = catalog
            .installed_for(Runtime::Foundry.provider_id())
            .unwrap()
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0.target, target);
        assert!(selected[0].1);
        core.select_local_model(target, Selection::DefaultProvider)
            .await
            .unwrap();
        assert_eq!(
            core.get_preferences().active_asr_provider,
            Runtime::Foundry.provider_id()
        );
        assert!(core
            .local_model_catalog(DesktopPlatform::Linux)
            .await
            .unwrap()
            .installed_for(Runtime::Foundry.provider_id())
            .is_none());
    }

    #[tokio::test]
    async fn catalog_includes_runtime_settings_when_native_status_is_unavailable() {
        let dir = TestDataDir::new("model-storage");
        let core = backend(&dir);
        let service = &core.services().local_asr;
        let external = dir.path().join("external");
        crate::fs_ops::create_dir_all(&external).unwrap();
        let before = CatalogPreferences::from(&core.get_preferences());
        let status = service
            .set_models_base_dir(Some(external.clone()))
            .await
            .unwrap();
        assert!(!status.is_default);
        service
            .set_language_hint(Runtime::SherpaOnnx, "JA".into())
            .await
            .unwrap();
        service
            .set_keep_loaded_secs(Runtime::SherpaOnnx, 300)
            .await
            .unwrap();
        assert!(before != CatalogPreferences::from(&core.get_preferences()));
        let catalog = core
            .local_model_catalog(DesktopPlatform::Linux)
            .await
            .unwrap();
        assert_eq!(catalog.storage.unwrap().models_base_dir, Some(external));
        let engine = catalog
            .engines
            .iter()
            .find(|e| e.settings.runtime == Runtime::SherpaOnnx)
            .unwrap();
        assert_eq!(engine.settings.language_hint.as_deref(), Some("ja"));
        assert_eq!(engine.settings.keep_loaded_secs, 300);
        assert!(engine.status.is_none());
        assert!(service.set_models_base_dir(None).await.unwrap().is_default);
        assert!(core
            .local_model_catalog(DesktopPlatform::MacOs)
            .await
            .unwrap()
            .storage
            .is_none());
    }

    #[test]
    fn experimental_status_distinguishes_access_removal_and_guidance() {
        use ExperimentalAsrPhase::*;
        let mut catalog = Catalog::default();
        let mut status = catalog
            .experimental_status(ExperimentalAsrModel::SenseVoice)
            .into_owned();
        assert!(!status.can_toggle());
        status.enabled = true;
        status.phase = Ready;
        status.needs_guidance = true;
        status.downloaded_bytes = 2;
        assert!(status.can_toggle());
        assert!(!status.has_removable_files());
        catalog.experimental.push(status);
        assert_eq!(
            catalog.ready_for_guidance(),
            [ExperimentalAsrModel::SenseVoice]
        );
        catalog.experimental[0].phase = Removing;
        catalog.experimental[0].enabled = false;
        assert!(catalog.ready_for_guidance().is_empty());
        assert!(catalog.has_pending_operations());
        assert!(!catalog.experimental[0].can_toggle());
        assert!(catalog.experimental[0].has_removable_files());
        assert!(catalog.experimental[0].in_progress());
        catalog.experimental[0].phase = Disabled;
        catalog.experimental[0].available = true;
        assert!(catalog.experimental[0].can_toggle());
        assert!(!catalog.has_pending_operations());
    }
}
