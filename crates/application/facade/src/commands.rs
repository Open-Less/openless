use crate::{
    BoxFuture, ContractVersion, OperationError, OperationId, Page,
    assist::AssistCommand,
    credentials::{CredentialRef, ProtectedInput, ProtectedValue, SecretPurpose},
    dictation::DictationCommand,
    history::HistoryCommand,
    knowledge::KnowledgeCommand,
    lifecycle::LifecycleCommand,
    marketplace::{DeviceAuthorization, MarketplaceCommand, MarketplaceListing},
    providers::{ProviderCommand, ProviderModel},
    remote::RemoteCommand,
    sync::SyncCommand,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RequestId(pub u64);

pub struct CommandEnvelope {
    pub version: ContractVersion,
    pub request: RequestId,
    pub command: Command,
}

pub enum Command {
    Dictation(DictationCommand),
    Providers(ProviderCommand),
    StoreCredential {
        purpose: SecretPurpose,
        input: ProtectedInput,
    },
    RemoveCredential(CredentialRef),
    Knowledge(KnowledgeCommand),
    History(HistoryCommand),
    Assist(AssistCommand),
    Remote(RemoteCommand),
    Sync(SyncCommand),
    Marketplace(MarketplaceCommand),
    Lifecycle(LifecycleCommand),
    Cancel(OperationId),
}

pub struct AcceptedOperation {
    pub id: OperationId,
    /// Only the submitting client receives this result. Dropping it detaches that
    /// consumer without cancelling work or publishing the result to event subscribers.
    pub result: BoxFuture<'static, Result<OperationOutput, OperationError>>,
}

pub enum OperationOutput {
    Completed,
    Credential(CredentialRef),
    ProviderModels(Vec<ProviderModel>),
    ExportedStyle(Vec<u8>),
    SignIn(DeviceAuthorization),
    Listings(Page<MarketplaceListing>),
    Listing(MarketplaceListing),
    Pairing(ProtectedValue),
    RecoveryPhrase(ProtectedValue),
}
