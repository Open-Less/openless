use std::time::Duration;

use openless_credentials_contract::{CredentialRef, ProtectedInput};

/// Submitted to the provider adapter for protected, service-specific encoding.
pub enum ProviderSecret {
    ApiKey(ProtectedInput),
    Volcengine {
        app_key: ProtectedInput,
        access_key: ProtectedInput,
        resource_id: Option<String>,
    },
    TencentCloud {
        app_id: String,
        secret_id: ProtectedInput,
        secret_key: ProtectedInput,
    },
    Xfyun {
        app_id: String,
        api_key: ProtectedInput,
    },
}
use openless_values::{
    AudioFrame, BoxStream, ChannelId, Generation, LanguageTag, LocationId, NormalizedPcm, Page,
    Revision,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderRole {
    Asr,
    LanguageModel,
    Omni,
    DeepSeekUnified,
    Tts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipeline {
    Traditional,
    Multimodal,
    DeepSeekUnified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceId(pub String);

impl ServiceId {
    pub fn is_oauth(&self) -> bool {
        matches!(self.0.as_str(), "codex_oauth" | "chatgpt_siwc")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderModelId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMirrorId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudChannel {
    pub advanced: crate::ProviderOptions,
    pub service: ServiceId,
    /// Optional service endpoint with no embedded credentials.
    pub endpoint: Option<String>,
    pub model: Option<ProviderModelId>,
    pub credential: Option<CredentialRef>,
}

impl CloudChannel {
    pub fn bailian_protocol(&self) -> crate::BailianProtocol {
        use crate::BailianProtocol::*;
        if self.service.0 != "bailian" {
            return Auto;
        }
        if self.advanced.bailian_protocol != Auto {
            return self.advanced.bailian_protocol;
        }
        let name = self
            .model
            .as_ref()
            .map_or("qwen3-asr-flash", |v| v.0.as_str());
        if name.contains("filetrans") || matches!(name, "paraformer-v2" | "fun-asr") {
            AsyncTranscription
        } else if name.contains("realtime") || name.contains("streaming") {
            if name.starts_with("qwen") {
                QwenRealtime
            } else {
                DashscopeRealtime
            }
        } else if name.starts_with("qwen3-asr-flash") {
            QwenMultimodal
        } else {
            Multimodal
        }
    }
    pub fn supports_live(&self) -> bool {
        if self.service.0 == "bailian" {
            return matches!(
                self.bailian_protocol(),
                crate::BailianProtocol::DashscopeRealtime | crate::BailianProtocol::QwenRealtime
            );
        }
        matches!(
            self.service.0.as_str(),
            "volcengine"
                | "iflytek"
                | "xfyun"
                | "tencent-cloud"
                | "bailian-qwen3-realtime"
                | "openai-realtime"
                | "dashscope-realtime"
                | "dashscope-realtime-legacy"
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftAction {
    Probe,
    ListModels,
    Save,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelTarget {
    Cloud(CloudChannel),
    LocalAsr { model: LocalModelId },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub role: ProviderRole,
    pub target: ChannelTarget,
    pub enabled: bool,
    /// Smaller values have higher priority within the role.
    pub priority: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConfiguration {
    pub revision: Revision,
    pub pipeline: Pipeline,
    pub local_asr_backup: bool,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderState {
    pub configuration: ProviderConfiguration,
    pub model_location: Option<LocationId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceControl {
    Start,
    Read(Generation),
    Stop(Generation),
}

/// Caller-private, transient diagnostic values. Never place these on the event stream.
#[derive(Clone)]
pub struct HotwordRequest {
    pub service: ServiceId,
    pub candidate_count: usize,
    pub sent: Vec<String>,
}
#[derive(Clone)]
pub struct HotwordTrace {
    pub generation: Generation,
    pub requests: Vec<HotwordRequest>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderCommand {
    HotwordTrace(TraceControl),
    MoveChannel {
        expected_revision: Revision,
        channel: ChannelId,
        target: ChannelId,
    },
    ActivateLocal {
        expected_revision: Revision,
        model: LocalModelId,
    },
    DiscardSignIn(CredentialRef),
    BeginSignIn(ChannelId),
    FinishSignIn(ChannelId),
    Account(ChannelId),
    SignOut(ChannelId),
    Speak {
        text: String,
        voice: Option<String>,
        language: Option<LanguageTag>,
    },
    SaveConfiguration(ProviderConfiguration),
    Probe(ChannelId),
    ListModels(ChannelId),
    ChangeLocalModel(LocalModelChange),
    InspectLocal(LocalModelId),
    TestLocal(InstalledModel),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelStoreError {
    Conflict { current: Revision },
    InvalidConfiguration,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderModel {
    pub id: ProviderModelId,
    pub name: String,
    pub roles: Vec<ProviderRole>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountAction {
    BeginSaved(CredentialRef),
    InspectSaved(CredentialRef),
    SignOutSaved(CredentialRef),
    Discard(CredentialRef),
    Begin,
    Finish,
    Inspect,
    SignOut,
}

/// The submitting client alone receives the authorization link or account details.
pub enum AccountResult {
    Browser(String),
    SignedIn {
        credential: CredentialRef,
        email: String,
        models: Vec<ProviderModel>,
    },
    SignedOut {
        revoked: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConnection {
    pub role: ProviderRole,
    pub channel: CloudChannel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderError {
    InvalidConfiguration,
    Authentication,
    InsufficientBalance,
    QuotaExceeded,
    ServiceNotActivated,
    RateLimited { retry_after: Option<Duration> },
    Timeout,
    Offline,
    Unsupported,
    ServiceUnavailable,
    InvalidResponse,
    AudioInterrupted,
    Cancelled,
}

pub enum RecognitionAudio {
    Complete(NormalizedPcm),
    Live(BoxStream<'static, Result<AudioFrame, ProviderError>>),
}

pub struct RecognitionRequest {
    pub audio: RecognitionAudio,
    pub language: Option<LanguageTag>,
    pub vocabulary: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRole {
    System,
    User,
    Assistant,
}

pub enum ProviderContent {
    Text(String),
    Audio(NormalizedPcm),
    Attachment {
        name: String,
        media_type: String,
        bytes: Vec<u8>,
    },
}

pub struct ProviderMessage {
    pub role: MessageRole,
    pub content: Vec<ProviderContent>,
}

pub enum ProviderWork {
    Recognize(RecognitionRequest),
    Generate {
        messages: Vec<ProviderMessage>,
        output_language: Option<LanguageTag>,
    },
    Synthesize {
        text: String,
        voice: Option<String>,
        language: Option<LanguageTag>,
    },
}

pub struct ProviderRequest {
    pub connection: ProviderConnection,
    pub work: ProviderWork,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextUpdate {
    pub segment: u32,
    /// Complete text for this segment, replacing its previous provisional update.
    pub text: String,
    pub status: TextStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStatus {
    Provisional,
    Final,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderUsage {
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub input_audio: Option<Duration>,
    pub output_audio: Option<Duration>,
}

pub enum ProviderEvent {
    Text(TextUpdate),
    Audio(AudioFrame),
    Usage(ProviderUsage),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModel {
    pub family: String,
    pub id: LocalModelId,
    pub name: String,
    pub version: String,
    pub languages: Vec<LanguageTag>,
    pub download_size: Option<u64>,
    pub mirrors: Vec<ModelMirror>,
    pub installed: Option<InstalledModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelDetails {
    pub model: LocalModelId,
    pub repository: Option<String>,
    pub card: Option<ModelCard>,
    pub files: Vec<LocalModelFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelCard {
    pub description: String,
    pub downloads: u64,
    pub likes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelFile {
    /// Relative to a verified installation, never a user directory.
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelTest {
    pub model: InstalledModel,
    pub audio_ms: u64,
    pub load_ms: u64,
    pub transcribe_ms: u64,
    pub backend: String,
    pub expected_text: String,
    pub transcribed_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelCatalogPage {
    pub default_location: LocationId,
    pub location: LocationId,
    pub models: Page<LocalModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMirror {
    pub id: ModelMirrorId,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledModel {
    pub id: LocalModelId,
    pub generation: Generation,
    pub location: LocationId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelChange {
    Install {
        model: LocalModelId,
        mirror: Option<ModelMirrorId>,
    },
    Remove(InstalledModel),
    Relocate {
        destination: LocationId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelEvent {
    Downloading {
        received_bytes: u64,
        total_bytes: Option<u64>,
    },
    Verifying,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalModelError {
    NotFound,
    StaleGeneration,
    InUse,
    SourceUnavailable,
    InvalidPackage,
    IntegrityFailure,
    StorageUnavailable,
    InsufficientSpace,
    RuntimeUnavailable,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Local,
    ApiKey,
    Optional,
    OAuth,
    Volcengine,
    Xfyun,
    TencentCloud,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub service: &'static str,
    pub role: ProviderRole,
    pub auth: Auth,
    pub endpoint: Option<&'static str>,
    pub model: Option<&'static str>,
}

impl Descriptor {
    pub fn supports_cloud(&self) -> bool {
        self.auth != Auth::Local
    }
}
