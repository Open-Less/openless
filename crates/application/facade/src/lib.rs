//! The desktop and mobile client contract. A client can inject a fake without a host or executor.
//!
//! ```
//! use openless_facade::*;
//! use std::task::{Context, Poll, Waker};
//! struct Offline;
//! impl CoreFacade for Offline {
//!     fn submit(&self, _: CommandEnvelope) -> BoxFuture<'_, Result<AcceptedOperation, CommandError>> {
//!         Box::pin(async { Err(CommandError::Unavailable) })
//!     }
//!     fn snapshot(&self, _: SnapshotRequest) -> BoxFuture<'_, Result<Snapshot, QueryError>> {
//!         Box::pin(async { Err(QueryError::Unavailable) })
//!     }
//!     fn subscribe(&self, _: EventCursor) -> BoxFuture<'_, Result<EventStream, SubscriptionError>> {
//!         Box::pin(async { Err(SubscriptionError::ResnapshotRequired) })
//!     }
//! }
//! let client: &dyn CoreFacade = &Offline;
//! let mut cx = Context::from_waker(Waker::noop());
//! let cursor = EventCursor { epoch: 1, sequence: SequenceNo(42) };
//! let mut subscription = client.subscribe(cursor);
//! assert!(matches!(subscription.as_mut().poll(&mut cx),
//!     Poll::Ready(Err(SubscriptionError::ResnapshotRequired))));
//! ```

mod commands;
mod errors;
mod events;
mod snapshots;

pub use commands::*;
pub use errors::*;
pub use events::*;
pub use snapshots::*;

pub use openless_values::{
    BoxFuture, BoxStream, ChannelId, DeviceId, Generation, LanguageTag, LocationId, MonotonicTick,
    OperationId, Page, PageCursor, PageRequest, RecordId, RecordingId, Revision, SequenceNo,
    SessionId, Stream, StyleId, WallTimestamp,
};

// Expose the models needed to construct commands and interpret results, keeping outbound
// ports private to host composition.
pub mod credentials {
    pub use openless_credentials_contract::{
        CredentialError, CredentialRef, ProtectedInput, ProtectedValue, SecretPurpose,
    };
}
pub mod providers {
    pub use openless_providers_contract::{
        Channel, ChannelTarget, CloudChannel, InstalledModel, LocalModel, LocalModelCatalogPage,
        LocalModelChange, LocalModelError, LocalModelEvent, LocalModelId, ModelMirror,
        ModelMirrorId, Pipeline, ProviderCommand, ProviderConfiguration, ProviderError,
        ProviderModel, ProviderModelId, ProviderRole, ProviderState, ServiceId,
    };
}
pub mod dictation {
    pub use openless_dictation_contract::{
        Activation, AudioError, DeliveryOutcome, DictationCommand, DictationState, DictationTarget,
        EditReceipt, Gesture, HostError, Key, Shortcut, Side, StyleTarget, TargetReceipt,
        TranscriptUpdate,
    };
}
pub mod knowledge {
    pub use openless_knowledge_contract::{
        ApplicationId, CorrectionId, CorrectionRule, KnowledgeChange, KnowledgeCommand,
        KnowledgeCommit, KnowledgeState, KnowledgeSuggestion, StyleDestination, StyleDocument,
        StyleExample, StylePack, StyleRoutingRule, StyleRuleId, SuggestedChange, SuggestionId,
        VocabularyEntry, VocabularyId, VocabularyPreset, VocabularyPresetId,
    };
}
pub mod history {
    pub use openless_history_contract::{
        ActivityBucket, DictationRecord, HistoryCommand, HistoryError, HistoryQuery, HistoryState,
        RecordingRetention, ReprocessMode, TimeRange, UsageEntry, UsageQuery,
    };
}
pub mod assist {
    pub use openless_assist_contract::{
        Action, ActionProposal, AssistCommand, AssistError, AssistState, Change, Prompt, Risk,
        SearchHit, SelectionPreview, SelectionTask, Turn,
    };
}
pub mod remote {
    pub use openless_remote_contract::{RemoteCommand, RemoteError, RemoteSession, RemoteState};
}
pub mod lifecycle {
    pub use openless_lifecycle_contract::{
        CliIntent, LifecycleCommand, LifecycleState, MigrationError, Onboarding, Permission,
        PermissionStatus, PlatformError, Preferences, RegistrationStatus, SavedPreferences,
        SettingsEffect, SettingsPlan, UpdateError, UpdateState,
    };
}
pub mod sync {
    pub use openless_sync_contract::{
        CandidateId, ConflictId, ConflictSummary, Consent, Destination, DestinationInput,
        DisclosureProposal, Scope, Scopes, SyncCommand, SyncConfig, SyncError, SyncOperation,
        SyncState,
    };
}
pub mod marketplace {
    pub use openless_marketplace_contract::{
        DeviceAuthorization, DeviceFlowId, ListingId, ListingMetadata, ListingScope, ListingSort,
        MarketplaceAccount, MarketplaceAccountId, MarketplaceAuthError, MarketplaceCommand,
        MarketplaceError, MarketplaceListing, MarketplaceQuery, MarketplaceState,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractVersion {
    V1,
}

pub trait CoreFacade: Send + Sync {
    /// Acceptance assigns an operation identity. Cancel through Command::Cancel.
    fn submit(
        &self,
        command: CommandEnvelope,
    ) -> BoxFuture<'_, Result<AcceptedOperation, CommandError>>;
    /// Returns a projection and its event cursor from a consistent revision.
    fn snapshot(&self, request: SnapshotRequest) -> BoxFuture<'_, Result<Snapshot, QueryError>>;
    /// Resume strictly after the supplied cursor. A gap requires a fresh snapshot.
    fn subscribe(
        &self,
        after: EventCursor,
    ) -> BoxFuture<'_, Result<EventStream, SubscriptionError>>;
}
