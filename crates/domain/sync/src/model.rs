use openless_credentials_contract::{CredentialRef, ProtectedInput, ProtectedValue};
use openless_values::WallTimestamp;
use openless_values::{DeviceId, Generation, Revision, SequenceNo};
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Core,
    History,
    Credentials,
}

pub type Scopes = BTreeSet<Scope>;

/// Unparsed addresses never enter snapshots, diagnostic output or storage.
pub enum DestinationInput {
    Official,
    WebDav {
        address: ProtectedInput,
        account: CredentialRef,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Official,
    /// Validated HTTPS endpoint without user info, query, fragment or embedded secrets.
    WebDav {
        endpoint: String,
        account: CredentialRef,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncConfig {
    pub destination: Destination,
    pub scopes: Scopes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisclosureProposal {
    /// Changes whenever the destination, scopes or disclosure text changes.
    pub revision: Revision,
    pub disclosure: Revision,
    pub config: SyncConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consent(pub DisclosureProposal);

pub enum SyncSettings {
    Disconnected,
    Pending(DisclosureProposal),
    Accepted(Consent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictSummary {
    pub id: ConflictId,
    pub scope: Scope,
    pub reviewed: Generation,
    pub candidates: Vec<CandidateId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncFlowId(pub u64);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncAccount {
    pub username: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncDevice {
    pub id: DeviceId,
    pub fingerprint: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncDetails {
    pub binding: Option<SyncBinding>,
    pub account: Option<SyncAccount>,
    pub config: Option<SyncConfig>,
    pub current_device: Option<DeviceId>,
    pub devices: Vec<SyncDevice>,
    pub vault_fingerprint: Option<String>,
    pub device_fingerprint: Option<String>,
    pub pending_changes: u64,
    pub conflict_count: u64,
    pub last_synced_at: Option<WallTimestamp>,
    pub login_required: bool,
    pub locked: bool,
    pub passphrase_required: bool,
    pub cleanup_pending: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncSignIn {
    Begin,
    Poll(SyncFlowId),
    Cancel(SyncFlowId),
    SignOut,
}
pub struct SyncAuthorization {
    pub flow: SyncFlowId,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at: WallTimestamp,
    pub poll_after: Duration,
}
pub enum SyncSignInStatus {
    Verification(SyncAuthorization),
    Pending { poll_after: Duration },
    Authorized(SyncAccount),
    Denied,
    Expired,
    Cancelled,
    SignedOut,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebDavTestId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncBinding {
    pub revision: Revision,
    pub generation: Generation,
}

/// Single-use authority for the explicitly reconnected service. Not printable.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReconnectToken(pub [u8; 16]);

pub enum SyncCommand {
    DiscardRecovery(ReconnectToken),
    SignIn(SyncSignIn),
    TestWebDav {
        endpoint: String,
        username: Option<String>,
        secret: ProtectedInput,
    },
    ConnectWebDav {
        test: WebDavTestId,
        scopes: Scopes,
    },
    DiscardWebDav(WebDavTestId),

    ConfigureWebDav {
        endpoint: String,
        username: Option<String>,
        secret: ProtectedInput,
        scopes: Scopes,
    },
    Configure {
        destination: DestinationInput,
        scopes: Scopes,
    },
    AcceptDisclosure {
        proposal: Revision,
    },
    Perform(SyncOperation),
    Disconnect,
}

/// An opaque, issuer-scoped acknowledgment. Deliberately not printable.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RecoveryReceipt(pub [u8; 16]);

pub enum SyncOperation {
    CheckRecovery {
        binding: SyncBinding,
        phrase: ProtectedInput,
        receipt: Option<ProtectedInput>,
        passphrase: Option<ProtectedInput>,
    },
    CompleteRecovery(ReconnectToken),
    CreateWithPassphrase(ProtectedInput),
    Invitation,
    Pair {
        address: ProtectedInput,
        pin: ProtectedInput,
    },
    DeviceReceipt(DeviceId),
    EnrollWithPassphrase {
        receipt: ProtectedInput,
        passphrase: ProtectedInput,
    },
    RecoverWithReceipt {
        phrase: ProtectedInput,
        receipt: Option<ProtectedInput>,
        passphrase: Option<ProtectedInput>,
    },
    Unlock(ProtectedInput),
    Lock,
    ChangePassphrase {
        old: Option<ProtectedInput>,
        new: Option<ProtectedInput>,
    },
    Rotate,

    ResumeRecovery,
    AcknowledgeRecovery(RecoveryReceipt),
    Create,
    Synchronize,
    RequestPairing,
    Approve {
        request: ProtectedInput,
        fingerprint: String,
    },
    Enroll(ProtectedInput),
    Recover(ProtectedInput),
    Revoke(DeviceId),
    Resolve {
        conflict: ConflictId,
        reviewed: Generation,
        choice: CandidateId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncState {
    Disconnected,
    AwaitingDisclosure(DisclosureProposal),
    Ready {
        recovery_pending: bool,
        consent: Consent,
        devices: Vec<DeviceId>,
    },
    Synchronizing(Consent),
    Conflict(Vec<ConflictSummary>),
    Paused(SyncError),
}

/// Private results go only to the initiating caller. Never put them into a replayable stream.
pub enum SyncOutcome {
    RecoveryChecked {
        token: ReconnectToken,
        /// Lifetime from successful verification and local reset.
        valid_for: Duration,
    },
    Invitation {
        address: ProtectedValue,
        pin: ProtectedValue,
    },
    PairingRequest {
        request: ProtectedValue,
        fingerprint: String,
    },

    Updated(SyncState),
    Pairing(ProtectedValue),
    RecoveryPhrase(ProtectedValue, RecoveryReceipt),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    ConsentRequired,
    Authentication,
    Integrity,
    Revoked,
    Rollback,
    Missing,
    Conflict,
    Busy,
    Unsupported,
    InvalidData,
    Limit,
    Storage,
    Offline,
    Cancelled,
}

// Local replica storage. These bytes are opaque to persistence and never client projections.
pub struct Binding {
    pub vault: String,
    /// Persist the complete engine identity independently of any client-local handle.
    pub device_identity: String,
}

pub struct RecordKey {
    pub scope: Scope,
    pub id: String,
}

pub enum Candidate {
    Value(ProtectedValue),
    Deleted,
}

pub struct ReplicaRecord {
    pub key: RecordKey,
    pub versions: Vec<Candidate>,
}

pub enum Scan {
    Pending,
    Checkpoint,
}

pub struct Anchor {
    pub validator: String,
    pub checkpoint: Box<[u8]>,
    pub complete: Scopes,
}

pub struct Publication {
    pub expected: Option<String>,
    pub cut: SequenceNo,
    pub scopes: Scopes,
    pub head: Box<[u8]>,
    pub objects: BTreeSet<String>,
    pub uploaded: BTreeSet<String>,
    /// Opaque engine payload, including immutable files and control flags.
    pub intent: Box<[u8]>,
}

pub enum JournalChange {
    Freeze(Publication),
    ConfirmUpload { head: Box<[u8]>, object: String },
    DiscardUnpublished,
}

pub enum Settlement {
    Pulled,
    Published,
    LostRace,
}

/// Supplied by the sync adapter so the store can merge inside its transaction
/// without depending on the protocol or duplicating its merge rules.
pub type MergeVersions =
    fn(Option<&[Candidate]>, &[Candidate], &[Candidate]) -> Result<Vec<Candidate>, SyncError>;

pub enum ReplicaChange {
    BeginPull,
    Stage(Vec<ReplicaRecord>),
    Settle {
        anchor: Anchor,
        settlement: Settlement,
        merge: MergeVersions,
    },
    Resolve {
        reviewed: ReplicaRecord,
        choice: Candidate,
    },
    /// Same reset, conditional on both the replica generation and settings revision.
    DisconnectReviewed(Revision),
    /// Remove the sync binding, checkpoints and journal while retaining all user records.
    Disconnect,
}

pub struct ReplicaHead {
    pub last_synced_at: Option<WallTimestamp>,
    pub generation: Generation,
    pub anchor: Option<Anchor>,
    pub pending_through: SequenceNo,
}
