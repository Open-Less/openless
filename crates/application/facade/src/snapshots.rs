use crate::{
    ContractVersion, EventCursor, Page, PageRequest, Revision,
    assist::AssistState,
    dictation::DictationState,
    history::{
        ActivityBucket, DictationRecord, HistoryQuery, HistoryState, TimeRange, UsageEntry,
        UsageQuery,
    },
    knowledge::KnowledgeState,
    lifecycle::LifecycleState,
    marketplace::MarketplaceState,
    providers::{LocalModelCatalogPage, ProviderState},
    remote::RemoteState,
    sync::SyncState,
};

#[derive(Clone)]
pub enum SnapshotRequest {
    UnsavedDictations,
    RecordMaterials {
        record: crate::RecordId,
        expected_revision: Revision,
    },
    DictationActivity,
    Standby,
    RemoteService,
    Startup,
    ProcessingChannels,
    Overview,
    Preferences,
    Report(TimeRange),
    UsageReport {
        time: TimeRange,
        purpose: Option<crate::history::UsagePurpose>,
    },
    Permissions,
    Guide,
    Microphones,
    ProviderCatalog,
    Lifecycle,
    Dictation,
    Providers,
    LocalModels(PageRequest),
    Knowledge,
    StyleRuntime {
        instruction: String,
        mode: Option<crate::knowledge::StyleMode>,
        output_language: Option<crate::LanguageTag>,
    },
    Expression,
    History,
    Records(HistoryQuery),
    Usage(UsageQuery),
    Activity(Vec<TimeRange>),
    Assist,
    Remote,
    Sync,
    SyncDetails,
    Marketplace,
}

pub struct Snapshot {
    pub version: ContractVersion,
    pub revision: Revision,
    pub cursor: EventCursor,
    pub projection: Projection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupNotice {
    /// The retained Settings request. Reporting errors never changes this identity.
    pub generation: crate::Generation,
    pub open_settings: bool,
    /// Acknowledge this error batch independently of Settings navigation.
    pub error_generation: crate::Generation,
    pub errors: Vec<crate::OperationError>,
}

impl Default for StartupNotice {
    fn default() -> Self {
        Self {
            generation: crate::Generation(0),
            open_settings: false,
            error_generation: crate::Generation(0),
            errors: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DictationActivity {
    pub session: Option<crate::SessionId>,
    pub pending: Vec<crate::SessionId>,
    pub references: Vec<crate::dictation::MaterialKind>,
    pub notice: Option<crate::dictation::MaterialNotice>,
    pub translating: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsavedDictation {
    pub session: crate::SessionId,
    pub remaining: std::time::Duration,
    pub reason: crate::OperationError,
    pub has_original: bool,
    pub can_copy: bool,
}
pub enum Projection {
    UnsavedDictations(Vec<UnsavedDictation>),
    RecordMaterials {
        record: crate::RecordId,
        revision: Revision,
        items: Vec<crate::history::HistoryMaterial>,
    },
    DictationActivity(DictationActivity),
    Standby(crate::dictation::StandbyState),
    RemoteService(crate::remote::RemoteService),
    Startup(StartupNotice),
    ProcessingChannels {
        recognition: Vec<crate::ChannelId>,
        polish: Vec<crate::ChannelId>,
    },
    Overview {
        total: u64,
        recognition_ready: bool,
        polish_ready: bool,
    },
    Preferences(crate::lifecycle::SavedPreferences),
    Report(crate::history::Report),
    Permissions(
        Vec<(
            crate::lifecycle::Permission,
            crate::lifecycle::PermissionStatus,
        )>,
    ),
    Guide(crate::lifecycle::GuideState),
    Microphones(Vec<crate::dictation::Microphone>),
    ProviderCatalog(Vec<crate::providers::Descriptor>),
    Lifecycle(LifecycleState),
    Dictation(DictationState),
    Providers(ProviderState),
    LocalModels(LocalModelCatalogPage),
    Knowledge(KnowledgeState),
    StyleRuntime(crate::knowledge::StyleRuntimePreview),
    Expression(Vec<crate::knowledge::ExpressionDirection>),
    History(HistoryState),
    Records(Page<DictationRecord>),
    Usage(Page<UsageEntry>),
    Activity(Vec<ActivityBucket>),
    Assist(AssistState),
    Remote(RemoteState),
    Sync(SyncState),
    SyncDetails(crate::sync::SyncDetails),
    Marketplace(MarketplaceState),
}
