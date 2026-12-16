use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct FoundryNativeModelState {
    pub alias: String,
    pub cached: bool,
    pub size_bytes: Option<u64>,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundryFallbackNotice {
    SwitchingToCpu,
    DownloadingCpu,
}

impl FoundryFallbackNotice {
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::SwitchingToCpu => "检测到 GPU 识别异常，正在切换 CPU…",
            Self::DownloadingCpu => "正在下载 CPU 模型，首次使用可能较慢…",
        }
    }
}

pub(crate) type FoundryFallbackNoticeCallback =
    Arc<dyn Fn(FoundryFallbackNotice) + Send + Sync + 'static>;

/// In-process generation epoch for a Foundry ASR route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FoundryRouteEpoch(u64);

#[derive(Debug, Clone, Default)]
pub(crate) struct FoundryTranscriptionOutcome {
    pub texts: Vec<String>,
    pub used_cpu_fallback: bool,
    pub gpu_model_id: Option<String>,
    pub cpu_model_id: Option<String>,
    pub primary_recovery: Option<FoundryPrimaryRecoveryToken>,
}

/// Route-bound token for restoring the primary variant after CPU fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundryPrimaryRecoveryToken {
    alias: String,
    primary_model_id: String,
    route_epoch: FoundryRouteEpoch,
}

impl FoundryPrimaryRecoveryToken {
    pub(crate) fn new(
        alias: impl Into<String>,
        primary_model_id: impl Into<String>,
        route_epoch: FoundryRouteEpoch,
    ) -> Self {
        Self {
            alias: alias.into(),
            primary_model_id: primary_model_id.into(),
            route_epoch,
        }
    }

    pub(crate) const fn route_epoch(&self) -> FoundryRouteEpoch {
        self.route_epoch
    }
}

/// Runtime lease for a single recording's temporary CPU fallback model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FoundryTemporaryCpuFallbackLease(u64);

#[derive(Debug, thiserror::Error)]
#[error("Foundry CUDA CPU fallback failed; gpu_error={gpu_error}; cpu_error={cpu_error}")]
pub(crate) struct FoundryCpuFallbackTerminalError {
    gpu_error: String,
    cpu_error: String,
}

pub(crate) fn is_terminal_foundry_fallback_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<FoundryCpuFallbackTerminalError>()
            .is_some()
    })
}

pub struct FoundryLocalRuntime;

impl Default for FoundryLocalRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl FoundryLocalRuntime {
    pub fn new() -> Self {
        Self
    }

    pub async fn status_snapshot(
        &self,
        active_model: &str,
        runtime_source: &str,
    ) -> super::foundry::FoundryRuntimeStatus {
        let mut status = super::foundry::FoundryRuntimeStatus::unavailable(
            active_model.to_string(),
            "Foundry Local Whisper is only available on Windows",
        );
        status.runtime_source = super::foundry_native::normalize_runtime_source_str(runtime_source);
        status
    }

    pub async fn ensure_loaded(
        &self,
        alias: &str,
        _runtime_source: &str,
    ) -> anyhow::Result<String> {
        anyhow::bail!("Foundry Local Whisper is only available on Windows: {alias}");
    }

    pub async fn ensure_loaded_with_progress<F>(
        &self,
        alias: &str,
        _runtime_source: &str,
        _progress: F,
    ) -> anyhow::Result<String>
    where
        F: Fn(super::foundry::FoundryPrepareProgressPayload) + Send + Sync + 'static,
    {
        anyhow::bail!("Foundry Local Whisper is only available on Windows: {alias}");
    }

    pub fn request_cancel_prepare(&self) {}

    pub(crate) fn begin_route(&self) -> FoundryRouteEpoch {
        FoundryRouteEpoch(0)
    }

    pub fn invalidate_route(&self) {}

    pub(crate) async fn transcribe_audio_files(
        &self,
        _route_epoch: FoundryRouteEpoch,
        alias: &str,
        _runtime_source: &str,
        _language_hint: Option<&str>,
        _audio_paths: &[std::path::PathBuf],
        _audio_timeout: std::time::Duration,
        _notices: FoundryFallbackNoticeCallback,
    ) -> anyhow::Result<FoundryTranscriptionOutcome> {
        anyhow::bail!("Foundry Local Whisper is only available on Windows: {alias}");
    }

    pub async fn release_now(&self) -> anyhow::Result<()> {
        Ok(())
    }

    pub async fn release_temporary_cpu_fallback(
        &self,
        _lease: FoundryTemporaryCpuFallbackLease,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    pub fn storage_configuration_locked(&self) -> bool {
        false
    }

    pub async fn model_dir_for_alias(&self, alias: &str) -> anyhow::Result<std::path::PathBuf> {
        anyhow::bail!("Foundry Local Whisper is only available on Windows: {alias}");
    }

    pub async fn inspect_models(
        &self,
        aliases: &[String],
    ) -> anyhow::Result<Vec<FoundryNativeModelState>> {
        Ok(aliases
            .iter()
            .map(|alias| FoundryNativeModelState {
                alias: alias.clone(),
                cached: false,
                size_bytes: None,
                display_name: None,
            })
            .collect())
    }

    pub async fn delete_model(&self, alias: &str) -> anyhow::Result<()> {
        anyhow::bail!("Foundry Local Whisper is only available on Windows: {alias}");
    }
}

#[cfg(test)]
mod tests {
    use super::FoundryLocalRuntime;

    #[tokio::test]
    async fn new_runtime_reports_native_audio_status_shape() {
        let runtime = FoundryLocalRuntime::new();
        let status = runtime.status_snapshot("whisper-small", "auto").await;

        assert_eq!(status.provider_id, crate::asr::local::foundry::PROVIDER_ID);
        assert_eq!(status.active_model, "whisper-small");
        assert_eq!(status.loaded_model_id, None);
        assert_eq!(status.endpoint, None);
        if status.available {
            assert_eq!(status.error, None);
        } else {
            assert!(status.error.is_some());
        }
    }

    #[tokio::test]
    async fn new_runtime_release_now_has_real_async_unload_contract() {
        let runtime = FoundryLocalRuntime::new();

        runtime.release_now().await.unwrap();

        let status = runtime.status_snapshot("whisper-small", "auto").await;
        assert_eq!(status.loaded_model_id, None);
    }
}
