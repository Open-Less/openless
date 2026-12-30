use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;

use crate::credentials::CredentialStore;
use crate::domains::BackendServices;
use crate::errors::BackendError;
use crate::platform_profile::PlatformProfile;
use crate::ports::{DictationEngine, HostActions, TextInserter, TextPolisher};
use crate::shared_types::PlatformCapabilities;

/// Per keyboard actor, not a voice or global provider setting. These switches
/// admit optional workers only: dictionary/correction, online weights, personal
/// bigrams and style routing keep their own policy and storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImeModelLayers {
    /// Async candidate scoring; absent scores keep the local baseline.
    pub l2_nnlm: bool,
    /// Explicit local generation claims only, never a cloud fallback.
    pub l3_slm: bool,
}

impl Default for ImeModelLayers {
    fn default() -> Self {
        Self {
            l2_nnlm: true,
            l3_slm: false,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandwritingSettings {
    pub handwriting_overlap_multi_char: bool,
    pub handwriting_horizontal_multi_char: bool,
    pub handwriting_show_rare_pinyin: bool,
}

pub trait Clock: Send + Sync {
    fn now_utc(&self) -> chrono::DateTime<chrono::Utc>;
    fn today_local(&self) -> chrono::NaiveDate;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }

    fn today_local(&self) -> chrono::NaiveDate {
        chrono::Local::now().date_naive()
    }
}

#[derive(Debug, Clone)]
pub struct BackendConfig {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    /// Host-resolved home/workspace fallback used by Core workdir policy.
    pub home_dir: Option<PathBuf>,
    pub resource_dir: Option<PathBuf>,
    pub platform_profile: PlatformProfile,
    pub locale: String,
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self::for_profile(PlatformProfile::portable())
    }
}

impl BackendConfig {
    pub fn platform_capabilities(&self) -> &PlatformCapabilities {
        &self.platform_profile.capabilities
    }

    pub fn for_profile(platform_profile: PlatformProfile) -> Self {
        Self {
            data_dir: PathBuf::new(),
            cache_dir: PathBuf::new(),
            home_dir: None,
            resource_dir: None,
            platform_profile,
            locale: "en-US".to_string(),
        }
    }
}

/// Host convergence hook invoked during a journalled sync restore.
pub trait RestoreRuntimeEffects: Send + Sync {
    fn apply_target(
        &self,
        target: crate::shared_types::UserPreferences,
    ) -> BoxFuture<'static, Result<(), BackendError>>;
}

pub trait TaskSpawner: Send + Sync {
    fn spawn(&self, task: BoxFuture<'static, ()>);
}

pub struct BackendDependencies {
    pub host_actions: Arc<dyn HostActions>,
    pub text_inserter: Arc<dyn TextInserter>,
    pub dictation_engine: Arc<dyn DictationEngine>,
    pub task_spawner: Arc<dyn TaskSpawner>,
    pub credential_store: Arc<dyn CredentialStore>,
    pub voice_activation_runtime: Option<Arc<dyn crate::ports::VoiceActivationRuntime>>,
    pub services: BackendServices,
    pub local_asr_runtime: Option<Arc<dyn crate::local_asr_service::ModelRuntimeAdapter>>,
    pub marketplace_config: Option<crate::marketplace::MarketplaceConfig>,
    pub selection_runtime: Option<Arc<dyn crate::domains::SelectionRuntimeAdapter>>,
    pub selection_polisher: Option<Arc<dyn TextPolisher>>,
    pub qa_runtime: Option<Arc<dyn crate::domains::QaRuntimeAdapter>>,
}

impl BackendDependencies {
    /// Dependency set for data-only hosts where runtime actions return `Unsupported`.
    pub fn unsupported() -> Self {
        Self {
            host_actions: Arc::new(crate::ports::NoopHostActions),
            text_inserter: Arc::new(crate::ports::UnsupportedTextInserter),
            dictation_engine: Arc::new(UnsupportedDictationEngine),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(crate::credentials::UnsupportedCredentialStore),
            voice_activation_runtime: None,
            services: BackendServices::unsupported(),
            local_asr_runtime: None,
            marketplace_config: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
        }
    }
}

impl std::fmt::Debug for BackendDependencies {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BackendDependencies")
            .finish_non_exhaustive()
    }
}

pub struct TokioTaskSpawner;

impl TaskSpawner for TokioTaskSpawner {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(task);
            }
            Err(_) => {
                log::warn!("task spawner called without a host Tokio runtime");
            }
        }
    }
}

pub struct UnsupportedDictationEngine;

impl DictationEngine for UnsupportedDictationEngine {
    fn prepare_transcription(
        self: Arc<Self>,
        _session_id: crate::types::SessionId,
        _context: Arc<crate::dictation_context::DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn crate::ports::PreparedTranscription>, BackendError>>
    {
        Box::pin(async {
            Err(BackendError::new(
                crate::errors::BackendErrorCode::Unsupported,
                "dictation engine is not configured",
            ))
        })
    }

    fn start(
        &self,
        _session_id: crate::types::SessionId,
        _context: Arc<crate::dictation_context::DictationContext>,
        _progress: Arc<dyn crate::ports::EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async {
            Err(BackendError::new(
                crate::errors::BackendErrorCode::Unsupported,
                "dictation engine is not configured",
            ))
        })
    }

    fn finish(
        &self,
        _session_id: crate::types::SessionId,
        _progress: Arc<dyn crate::ports::EngineProgressSink>,
    ) -> BoxFuture<'static, Result<crate::ports::EngineResult, crate::ports::EngineFailure>> {
        Box::pin(async {
            Err(crate::ports::EngineFailure::from(BackendError::new(
                crate::errors::BackendErrorCode::Unsupported,
                "dictation engine is not configured",
            )))
        })
    }

    fn cancel(
        &self,
        _session_id: crate::types::SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Ok(()) })
    }
}
