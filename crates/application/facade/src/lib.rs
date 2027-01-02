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
        AccountResult, Auth, BailianProtocol, Channel, ChannelTarget, CloudChannel, Descriptor,
        DraftAction, HotwordRequest, HotwordTrace, InstalledModel, LocalModel,
        LocalModelCatalogPage, LocalModelChange, LocalModelDetails, LocalModelError,
        LocalModelEvent, LocalModelFile, LocalModelId, LocalModelTest, ModelCard, ModelMirror,
        ModelMirrorId, Pipeline, ProviderCommand, ProviderConfiguration, ProviderControls,
        ProviderError, ProviderModel, ProviderModelId, ProviderOptions, ProviderRole,
        ProviderSecret, ProviderState, RealtimeAuthMode, RealtimeEffort, RealtimeOptions,
        RequestFormat, ServiceId, ServiceTier, Thinking, TraceControl, WAKE_MODEL_ID,
    };
}
pub mod dictation {
    pub use openless_dictation_contract::{
        Activation, AecMode, AudioError, DeliveryOutcome, DictationCommand, DictationState,
        DictationTarget, DspSettings, DspStage, EQUALIZER_PRESETS, EditReceipt, Gesture, HostError,
        InsertionMode, InsertionSettings, Key, MaterialKind, MaterialNotice, Microphone,
        NewlineMode, NoiseAlgorithm, PasteShortcut, Script, Shortcut, Side, StandbyState,
        StyleTarget, TargetReceipt, TranscriptUpdate,
    };
}
pub mod knowledge {
    pub use openless_knowledge_contract::{
        ApplicationId, CorrectionId, CorrectionRule, ExpressionDirection, ExpressionFeature,
        KnowledgeChange, KnowledgeCommand, KnowledgeCommit, KnowledgeState, KnowledgeSuggestion,
        RoutingCategory, StyleBundle, StyleDestination, StyleDocument, StyleExample, StyleMetadata,
        StyleMode, StylePack, StyleRoutingRule, StyleRuleId, StyleRuntimePreview, SuggestedChange,
        SuggestionId, VocabularyEntry, VocabularyId, VocabularyPreset, VocabularyPresetId,
    };
}
pub mod history {
    pub use openless_history_contract::{
        ActivityBucket, CacheInputAccounting, CacheStatus, DeliveryStatus, DictationRecord,
        HistoryCommand, HistoryError, HistoryMaterial, HistoryQuery, HistoryState, PipelineStage,
        RecordPipeline, RecordSource, RecordingRetention, Report, ReprocessMode, TimeRange, Usage,
        UsageEntry, UsageProvenance, UsagePurpose, UsageQuery, UsageRole,
    };
}
pub mod assist {
    pub use openless_assist_contract::{
        Action, ActionProposal, AssistCommand, AssistError, AssistState, Change, Prompt, Risk,
        SearchHit, SearchService, SearchSettings, SelectionPreview, SelectionTask, Turn, VoiceTask,
    };
}
pub mod remote {
    pub use openless_remote_contract::{
        RemoteCommand, RemoteConfig, RemoteDevice, RemoteError, RemoteMode, RemoteService,
        RemoteSession, RemoteState,
    };
}
pub mod lifecycle {
    pub use openless_lifecycle_contract::{
        AUTO_ENTER_MAX_MS, Appearance, CaptureSettings, CliIntent, DesktopSettings, Diagnostic,
        DiagnosticResult, DisplayTarget, FontFamily, Fonts, GuideAction, GuideMove, GuideState,
        GuideStep, HISTORY_MAX, HISTORY_MIN, HotkeyAction, LifecycleCommand, LifecycleState,
        MAX_STRATEGY_BYTES, MigrationError, Onboarding, Permission, PermissionStatus,
        PlatformError, Preferences, ReadingWidth, RegistrationStatus, SavedPreferences,
        ScrollbarVisibility, SettingsEffect, SettingsPlan, SetupService, SuggestionPosition,
        Typography, UpdateChannel, UpdateError, UpdateState, VocabularyLearningSettings,
        strategy_prompt,
    };
}
pub mod sync {
    pub use openless_sync_contract::{
        CandidateId, ConflictId, ConflictSummary, Consent, Destination, DestinationInput,
        DisclosureProposal, ReconnectToken, RecoveryReceipt, Scope, Scopes, SyncAccount,
        SyncAuthorization, SyncBinding, SyncCommand, SyncConfig, SyncDetails, SyncDevice,
        SyncError, SyncFlowId, SyncOperation, SyncSignIn, SyncSignInStatus, SyncState,
        WebDavTestId,
    };
}
pub mod marketplace {
    pub use openless_marketplace_contract::{
        DeviceAuthorization, DeviceFlowId, ListingId, ListingMetadata, ListingReview, ListingScope,
        ListingSort, MarketplaceAccount, MarketplaceAccountId, MarketplaceAuthError,
        MarketplaceCommand, MarketplaceError, MarketplaceListing, MarketplaceQuery,
        MarketplaceState, SignInStatus,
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
