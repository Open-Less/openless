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
    CopyUnsaved {
        session: crate::SessionId,
        original: bool,
    },
    ConfigureSearch {
        expected_revision: crate::Revision,
        settings: crate::assist::SearchSettings,
        secret: Option<ProtectedInput>,
    },
    ChannelDraft {
        action: crate::providers::DraftAction,
        expected_revision: crate::Revision,
        channel: crate::providers::Channel,
        secret: Option<crate::providers::ProviderSecret>,
    },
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
    GenerateRemotePin,
    Remote(RemoteCommand),
    Sync(SyncCommand),
    Marketplace(MarketplaceCommand),
    Lifecycle(LifecycleCommand),
    /// Retire only the matching admitted Ask request while its operation
    /// receipt is still in flight. Does not reserve a future request ID.
    CancelAsk(RequestId),
    Cancel(OperationId),
}

pub struct AcceptedOperation {
    pub id: OperationId,
    /// Only the submitting client receives this result. Dropping it detaches that
    /// consumer without cancelling work or publishing the result to event subscribers.
    pub result: BoxFuture<'static, Result<OperationOutput, OperationError>>,
}

pub enum OperationOutput {
    MaterialPreview(ProtectedValue),
    LocalModelDetails(crate::providers::LocalModelDetails),
    LocalModelTest(crate::providers::LocalModelTest),
    ListingDetail {
        listing: MarketplaceListing,
        prompt: String,
    },
    Avatar(Vec<u8>),
    SyncSignIn(crate::sync::SyncSignInStatus),
    WebDavTested(crate::sync::WebDavTestId),
    Invitation {
        address: ProtectedValue,
        pin: ProtectedValue,
    },
    PairingRequest {
        request: ProtectedValue,
        fingerprint: String,
    },
    HotwordTrace(Option<crate::providers::HotwordTrace>),
    Diagnostic(crate::lifecycle::DiagnosticResult),
    Recording(Vec<u8>),
    Reprocessed(crate::history::DictationRecord),
    Completed,
    Credential(CredentialRef),
    ProviderModels(Vec<ProviderModel>),
    ProviderAccount(crate::providers::AccountResult),
    ExportedStyle(Vec<u8>),
    SignIn(DeviceAuthorization),
    SignInStatus(crate::marketplace::SignInStatus),
    Listings(Page<MarketplaceListing>),
    Listing(MarketplaceListing),
    RemotePin(ProtectedValue, crate::Generation),
    Pairing(ProtectedValue),
    RecoveryChecked {
        token: crate::sync::ReconnectToken,
        expires_at: crate::MonotonicTick,
    },
    RecoveryPhrase(ProtectedValue, crate::sync::RecoveryReceipt),
}
