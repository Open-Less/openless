use std::time::Duration;

use openless_credentials_contract::CredentialRef;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderModelId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMirrorId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudChannel {
    pub service: ServiceId,
    /// Optional service endpoint with no embedded credentials.
    pub endpoint: Option<String>,
    pub model: Option<ProviderModelId>,
    pub credential: Option<CredentialRef>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderCommand {
    SaveConfiguration(ProviderConfiguration),
    Probe(ChannelId),
    ListModels(ChannelId),
    ChangeLocalModel(LocalModelChange),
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
    pub id: LocalModelId,
    pub name: String,
    pub version: String,
    pub languages: Vec<LanguageTag>,
    pub download_size: Option<u64>,
    pub mirrors: Vec<ModelMirror>,
    pub installed: Option<InstalledModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelCatalogPage {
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
