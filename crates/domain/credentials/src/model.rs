use openless_values::{ChannelId, Generation};

/// Stable logical identity. It carries no keychain material.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CredentialRef(pub String);

impl CredentialRef {
    /// A generation can be selected only by the owner of its logical slot.
    pub fn slot(&self) -> &str {
        self.0
            .rsplit_once('#')
            .filter(|(_, tag)| tag.len() == 32 && tag.bytes().all(|b| b.is_ascii_hexdigit()))
            .map_or(&self.0, |(name, _)| name)
    }

    /// OAuth sessions are device-local, distinct from exportable API key slots.
    pub fn provider_account(channel: ChannelId) -> Self {
        Self(format!("oauth/{}", channel.0))
    }

    pub fn provider_generation(channel: ChannelId, generation: Generation) -> Self {
        Self(format!("oauth/{}/{}", channel.0, generation.0))
    }
    pub fn account_channel(&self) -> Option<ChannelId> {
        let value = self.0.strip_prefix("oauth/")?;
        let mut parts = value.split('/');
        let id = ChannelId(parts.next()?.parse().ok()?);
        let expected = if let Some(generation) = parts.next() {
            Self::provider_generation(id, Generation(generation.parse().ok()?))
        } else {
            Self::provider_account(id)
        };
        (self == &expected).then_some(id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretPurpose {
    Provider(ChannelId),
    SyncAccount,
    SearchProvider,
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
