//! Host-provided dependencies. Adapter-private prerequisites (e.g. secure items and
//! the replica journal) are injected when the host constructs the corresponding adapter.
use openless_assist_contract as assist;
use openless_credentials_contract as credentials;
use openless_dictation_contract as dictation;
use openless_history_contract as history;
use openless_knowledge_contract as knowledge;
use openless_lifecycle_contract as lifecycle;
use openless_marketplace_contract as marketplace;
use openless_providers_contract as providers;
use openless_remote_contract as remote;
use openless_sync_contract as sync;
use std::sync::Arc;

pub struct CorePorts {
    pub storage: StoragePorts,
    pub inference: InferencePorts,
    pub dictation: DictationPorts,
    pub assistance: AssistancePorts,
    pub lifecycle: LifecyclePorts,
    pub exchange: ExchangePorts,
}

pub struct StoragePorts {
    pub migration: Arc<dyn lifecycle::Migration>,
    pub preferences: Arc<dyn lifecycle::PreferenceStore>,
    pub credentials: Arc<dyn credentials::CredentialVault>,
    pub channels: Arc<dyn providers::ChannelStore>,
    pub knowledge: Arc<dyn knowledge::KnowledgeStore>,
    pub history: Arc<dyn history::HistoryStore>,
    pub recordings: Arc<dyn history::RecordingStore>,
}

pub struct InferencePorts {
    pub transport: Arc<dyn providers::ProviderTransport>,
    pub models: Arc<dyn providers::LocalModelCatalog>,
    pub local: Arc<dyn providers::LocalAsrRuntime>,
}

pub struct DictationPorts {
    pub effects: Arc<dyn dictation::CaptureEffects>,
    pub microphone: Arc<dyn dictation::AudioCapture>,
    pub reference: Arc<dyn dictation::EchoReference>,
    pub playback: Arc<dyn dictation::AudioPlayback>,
    pub hotkeys: Arc<dyn dictation::HotkeySource>,
    pub document: Arc<dyn dictation::HostDocument>,
    pub delivery: Arc<dyn dictation::TextDelivery>,
    pub clipboard: Arc<dyn dictation::Clipboard>,
    pub foreground: Arc<dyn dictation::ForegroundContext>,
}

pub struct AssistancePorts {
    pub attachments: Arc<dyn assist::AttachmentSource>,
    pub search: Arc<dyn assist::SearchProvider>,
    pub execution: Arc<dyn assist::ActionExecutor>,
    pub health: Arc<dyn assist::McpHealth>,
    pub remote: Arc<dyn remote::RemoteTransport>,
    pub pairing: Arc<dyn remote::PairingAuthenticator>,
}

pub struct LifecyclePorts {
    pub diagnostics: Arc<dyn lifecycle::Diagnostics>,
    pub clock: Arc<dyn lifecycle::Clock>,
    pub permissions: Arc<dyn lifecycle::PermissionManager>,
    pub startup: Arc<dyn lifecycle::StartupRegistration>,
    pub windows: Arc<dyn lifecycle::WindowControl>,
    pub tray: Arc<dyn lifecycle::TrayControl>,
    pub notifications: Arc<dyn lifecycle::NotificationSink>,
    pub instance: Arc<dyn lifecycle::InstanceControl>,
    pub updates: Arc<dyn lifecycle::UpdateSource>,
    pub installer: Arc<dyn lifecycle::UpdateInstaller>,
}

pub struct ExchangePorts {
    pub sync_settings: Arc<dyn sync::SyncPreferences>,
    pub sync: Arc<dyn sync::SyncEnginePort>,
    pub styles: Arc<dyn knowledge::StyleExchange>,
    pub marketplace: Arc<dyn marketplace::Marketplace>,
    pub login: Arc<dyn marketplace::MarketplaceAuth>,
}

// Check dynamic dispatch at compile time, including ports used only during host wiring.
const _: fn() = || {
    fn require_shared<T: ?Sized + Send + Sync>() {}
    require_shared::<dyn crate::CoreFacade>();
    require_shared::<dyn credentials::SecureItems>();
    require_shared::<dyn credentials::LegacyCredentialImport>();
    require_shared::<dyn lifecycle::DirectoryLayout>();
    require_shared::<dyn lifecycle::ApplicationIdentity>();
    require_shared::<dyn sync::SyncData>();
    require_shared::<dyn sync::SyncJournal>();
    require_shared::<dyn sync::SyncEnginePort>();
    require_shared::<dyn providers::ProviderTransport>();
    require_shared::<dyn providers::RuntimeLease>();
    require_shared::<dyn dictation::AudioCapture>();
    require_shared::<dyn dictation::TextDelivery>();
    require_shared::<dyn marketplace::Marketplace>();
};
