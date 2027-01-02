use super::*;
use engine::protocol::vault;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
struct Identity<'a> {
    pending: Option<&'a str>,
    address: engine::Address,
    endpoint: Option<(String, String)>,
}
fn endpoint(dest: &Destination) -> Option<(String, String)> {
    match dest {
        Destination::Official => None,
        Destination::WebDav { endpoint, account } => Some((endpoint.clone(), account.0.clone())),
    }
}
pub(crate) struct Device {
    pub address: engine::Address,
    pub keys: engine::DeviceIdentity,
    pub pending: Option<Pending>,
}
// Only the OS vault retains the pending backup between interrupted genesis attempts.
// Once the tip settles, replace it with the device-only credential before returning.
pub(crate) struct Pending {
    phrase: Zeroizing<String>,
    credential: Zeroizing<Vec<u8>>,
}
impl Pending {
    pub fn root(&self) -> Result<engine::RecoveryRoot, SyncError> {
        engine::RecoveryRoot::from_phrase(&self.phrase).map_err(protocol_error)
    }
    pub async fn finish(
        mut self,
        vault: &dyn CredentialVault,
        key: &CredentialRef,
    ) -> Result<SyncOutcome, SyncError> {
        store(vault, key, std::mem::take(&mut *self.credential)).await?;
        Ok(SyncOutcome::RecoveryPhrase(ProtectedValue(
            std::mem::take(&mut *self.phrase).into_bytes().into(),
        )))
    }
}
fn encode(seed: &vault::Secret, identity: &Identity<'_>) -> Result<Vec<u8>, SyncError> {
    let mut raw = Vec::with_capacity(
        1024 + identity
            .endpoint
            .as_ref()
            .map_or(0, |(url, key)| url.len() + key.len()),
    );
    raw.extend_from_slice(&**seed);
    serde_json::to_writer(&mut raw, identity).map_err(|_| SyncError::InvalidData)?;
    Ok(raw)
}
async fn store(
    vault: &dyn CredentialVault,
    key: &CredentialRef,
    raw: Vec<u8>,
) -> Result<(), SyncError> {
    let stored = vault
        .store(SecretPurpose::SyncDevice, ProtectedInput(raw.into()))
        .await
        .map_err(|_| SyncError::Storage)?;
    if stored != *key {
        return Err(SyncError::Storage);
    }
    Ok(())
}
impl Device {
    pub async fn load(
        vault: &dyn CredentialVault,
        key: &CredentialRef,
        dest: &Destination,
    ) -> Result<Option<Self>, SyncError> {
        let raw = match vault.resolve(key.clone()).await {
            Ok(v) => Zeroizing::new(v.0.into_vec()),
            Err(CredentialError::Missing) => return Ok(None),
            Err(_) => return Err(SyncError::Storage),
        };
        let (seed, bytes) = raw.split_at_checked(32).ok_or(SyncError::Integrity)?;
        let mut identity: Identity =
            serde_json::from_slice(bytes).map_err(|_| SyncError::Integrity)?;
        if identity.endpoint != endpoint(dest) {
            return Err(SyncError::Conflict);
        }
        let seed = Zeroizing::new(vault::fixed(seed).map_err(|_| SyncError::Integrity)?);
        let keys = engine::DeviceIdentity::from_seed(&seed).map_err(protocol_error)?;
        let pending = if let Some(phrase) = identity.pending.take() {
            Some(Pending {
                phrase: Zeroizing::new(phrase.to_owned()),
                credential: Zeroizing::new(encode(&seed, &identity)?),
            })
        } else {
            None
        };
        Ok(Some(Self {
            address: identity.address,
            keys,
            pending,
        }))
    }
    pub async fn create(
        vault: &dyn CredentialVault,
        key: &CredentialRef,
        dest: &Destination,
        address: engine::Address,
        backup: Option<Zeroizing<String>>,
    ) -> Result<Self, SyncError> {
        let seed = vault::seed().map_err(protocol_error)?;
        let keys = engine::DeviceIdentity::from_seed(&seed).map_err(protocol_error)?;
        let mut identity = Identity {
            address: address.clone(),
            endpoint: endpoint(dest),
            pending: backup.as_ref().map(|s| s.as_str()),
        };
        store(vault, key, encode(&seed, &identity)?).await?;
        identity.pending = None;
        let credential = Zeroizing::new(encode(&seed, &identity)?);
        let pending = backup.map(|phrase| Pending { phrase, credential });
        Ok(Self {
            address,
            keys,
            pending,
        })
    }
}
// Client handles are stable across reorderings. Never choose a member on a collision.
pub(crate) fn members<'a>(
    ids: impl Iterator<Item = &'a str>,
) -> Result<std::collections::BTreeMap<DeviceId, &'a str>, SyncError> {
    let mut entries = std::collections::BTreeMap::new();
    for id in ids {
        let raw = vault::decode(id).map_err(protocol_error)?;
        let bytes = raw.first_chunk::<8>().ok_or(SyncError::Integrity)?;
        if entries
            .insert(DeviceId(u64::from_be_bytes(*bytes)), id)
            .is_some()
        {
            return Err(SyncError::Integrity);
        }
    }
    Ok(entries)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Invitation {
    pub address: engine::Address,
    pub pin: engine::Pin,
}
impl Invitation {
    pub fn validate(&self) -> Result<(), SyncError> {
        for (field, size) in [
            (&self.address.root, 32),
            (&self.address.vault, 16),
            (&self.address.tip, 16),
            (&self.pin.digest, 32),
        ] {
            if vault::decode(field).map_err(protocol_error)?.len() != size {
                return Err(SyncError::InvalidData);
            }
        }
        if self.pin.height == 0 {
            return Err(SyncError::InvalidData);
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub fingerprint: String,
    pub proof: engine::Request,
}
pub(crate) fn private(t: &impl Serialize) -> Result<SyncOutcome, SyncError> {
    let bytes = serde_json::to_vec(t).map_err(|_| SyncError::InvalidData)?;
    Ok(SyncOutcome::Pairing(ProtectedValue(bytes.into())))
}
pub(crate) fn parse<T: serde::de::DeserializeOwned>(v: &ProtectedInput) -> Result<T, SyncError> {
    if v.0.len() > 64 * 1024 {
        return Err(SyncError::Limit);
    }
    serde_json::from_slice(&v.0).map_err(|_| SyncError::InvalidData)
}
