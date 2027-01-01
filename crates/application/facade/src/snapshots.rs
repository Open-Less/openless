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

pub enum SnapshotRequest {
    Lifecycle,
    Dictation,
    Providers,
    LocalModels(PageRequest),
    Knowledge,
    History,
    Records(HistoryQuery),
    Usage(UsageQuery),
    Activity(Vec<TimeRange>),
    Assist,
    Remote,
    Sync,
    Marketplace,
}

pub struct Snapshot {
    pub version: ContractVersion,
    pub revision: Revision,
    pub cursor: EventCursor,
    pub projection: Projection,
}

pub enum Projection {
    Lifecycle(LifecycleState),
    Dictation(DictationState),
    Providers(ProviderState),
    LocalModels(LocalModelCatalogPage),
    Knowledge(KnowledgeState),
    History(HistoryState),
    Records(Page<DictationRecord>),
    Usage(Page<UsageEntry>),
    Activity(Vec<ActivityBucket>),
    Assist(AssistState),
    Remote(RemoteState),
    Sync(SyncState),
    Marketplace(MarketplaceState),
}
