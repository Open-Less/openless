use openless_values::ChannelId;

/// Stable logical identity. It carries no keychain material.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialRef(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretPurpose {
    Provider(ChannelId),
    SyncAccount,
    SyncDevice,
    Marketplace,
    RemotePairing,
}

/// A single-use input. Never include the content in diagnostics or projections.
///
/// ```compile_fail,E0277
/// use openless_credentials_contract::ProtectedInput;
/// fn log(secret: ProtectedInput) { println!("{secret:?}"); }
/// ```
pub struct ProtectedInput(pub Box<[u8]>);

/// Values returned to a trusted consumer are distinct from user submissions.
pub struct ProtectedValue(pub Box<[u8]>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemKey {
    pub namespace: String,
    pub account: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdoptionOutcome {
    Adopted(CredentialRef),
    PreservedExisting(CredentialRef),
    MissingSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialError {
    Missing,
    Locked,
    PermissionDenied,
    Conflict,
    Unavailable,
}
