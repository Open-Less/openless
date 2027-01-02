use crate::{
    Revision,
    assist::AssistError,
    credentials::CredentialError,
    dictation::{AudioError, HostError},
    history::HistoryError,
    lifecycle::{MigrationError, PlatformError, UpdateError},
    marketplace::{MarketplaceAuthError, MarketplaceError},
    providers::{LocalModelError, ProviderError},
    remote::RemoteError,
    sync::SyncError,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnsupportedVersion,
    InvalidRequest,
    Conflict { current: Revision },
    PermissionDenied,
    Unavailable,
    Unsupported,
}

/// Errors can be replayed. No raw transport responses, private data or host handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationError {
    DeliveryUnknown,
    Conflict { current: Revision },
    Cancelled,
    Unavailable,
    InvalidInput,
    Credentials(CredentialError),
    Provider(ProviderError),
    LocalModel(LocalModelError),
    Audio(AudioError),
    Document(HostError),
    History(HistoryError),
    Assist(AssistError),
    Remote(RemoteError),
    Sync(SyncError),
    Marketplace(MarketplaceError),
    SignIn(MarketplaceAuthError),
    Migration(MigrationError),
    Platform(PlatformError),
    Update(UpdateError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryError {
    Unavailable,
    Unsupported,
    InvalidQuery,
    ExpiredCursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionError {
    ResnapshotRequired,
    Unavailable,
}
