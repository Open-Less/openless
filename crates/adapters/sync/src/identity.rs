use super::*;
use engine::protocol::vault;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
struct Identity<'a> {
    pending: Option<&'a str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receipt: Option<Issuance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    address: engine::Address,
    endpoint: Option<(String, String)>,
}
pub(super) fn owner(raw: &[u8]) -> Result<Option<String>, SyncError> {
    let bytes = raw.get(32..).ok_or(SyncError::Integrity)?;
    let identity: Identity = serde_json::from_slice(bytes).map_err(|_| SyncError::Integrity)?;
    Ok(identity.owner)
}
fn endpoint(dest: &Destination) -> Option<(String, String)> {
    match dest {
        Destination::Official => None,
        Destination::WebDav { endpoint, account } => {
            Some((endpoint.clone(), account.slot().to_owned()))
        }
    }
}
pub(crate) struct Device {
    pub owner: Option<String>,
    pub address: engine::Address,
    pub keys: engine::DeviceIdentity,
    pub pending: Option<Pending>,
}
// Only the OS vault retains the pending backup between interrupted genesis attempts.
// Keep that backup protected until the client acknowledges the exact issuance.
// Issuance is local state. It never participates in replication.
#[derive(Serialize, Deserialize)]
struct Issuance {
    nonce: [u8; 16],
    revision: u64,
    account: Option<String>,
}
impl Issuance {
    fn for_consent(consent: &Consent, nonce: [u8; 16]) -> Self {
        Self {
            nonce,
            revision: consent.0.revision.0,
            account: match &consent.0.config.destination {
                Destination::WebDav { account, .. } => Some(account.0.clone()),
                Destination::Official => None,
            },
        }
    }
}
pub(crate) struct Pending {
    phrase: Zeroizing<String>,
    credential: Zeroizing<Vec<u8>>,
    receipt: Option<Issuance>,
}
impl Pending {
    pub fn root(&self) -> Result<engine::RecoveryRoot, SyncError> {
        engine::RecoveryRoot::from_phrase(&self.phrase).map_err(protocol_error)
    }
    pub fn issued(&self) -> bool {
        self.receipt.is_some()
    }
    pub async fn acknowledge(
        mut self,
        store: &DeviceStore,
        consent: &Consent,
        receipt: RecoveryReceipt,
    ) -> Result<(), SyncError> {
        let Some(actual) = &self.receipt else {
            return Err(SyncError::Missing);
        };
        let expected = Issuance::for_consent(consent, receipt.0);
        if actual.nonce != expected.nonce
            || actual.revision != expected.revision
            || actual.account != expected.account
        {
            return Err(SyncError::Conflict);
        }
        store.update(std::mem::take(&mut *self.credential)).await
    }
    pub async fn issue(
        mut self,
        consent: &Consent,
        store: &DeviceStore,
    ) -> Result<SyncOutcome, SyncError> {
        let nonce = uuid::Uuid::new_v4().into_bytes();
        let (seed, bytes) = self
            .credential
            .split_at_checked(32)
            .ok_or(SyncError::Integrity)?;
        let seed = Zeroizing::new(vault::fixed(seed).map_err(|_| SyncError::Integrity)?);
        let mut identity: Identity =
            serde_json::from_slice(bytes).map_err(|_| SyncError::Integrity)?;
        identity.pending = Some(self.phrase.as_str());
        identity.receipt = Some(Issuance::for_consent(consent, nonce));
        store.update(encode(&seed, &identity)?).await?;
        Ok(SyncOutcome::RecoveryPhrase(
            ProtectedValue(std::mem::take(&mut *self.phrase).into_bytes().into()),
            RecoveryReceipt(nonce),
        ))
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
impl Device {
    pub async fn load(store: &DeviceStore, dest: &Destination) -> Result<Option<Self>, SyncError> {
        let Some(raw) = store.read().await? else {
            return Ok(None);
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
                receipt: identity.receipt.take(),
                credential: Zeroizing::new(encode(&seed, &identity)?),
            })
        } else {
            None
        };
        Ok(Some(Self {
            owner: identity.owner,
            address: identity.address,
            keys,
            pending,
        }))
    }
    pub async fn create(
        store: &DeviceStore,
        dest: &Destination,
        address: engine::Address,
        backup: Option<Zeroizing<String>>,
        pass: Option<ProtectedInput>,
        owner: Option<String>,
    ) -> Result<Self, SyncError> {
        let seed = vault::seed().map_err(protocol_error)?;
        let keys = engine::DeviceIdentity::from_seed(&seed).map_err(protocol_error)?;
        let mut identity = Identity {
            owner: owner.clone(),
            address: address.clone(),
            receipt: None,
            endpoint: endpoint(dest),
            pending: backup.as_ref().map(|s| s.as_str()),
        };
        store
            .create(encode(&seed, &identity)?, address.vault.clone(), pass)
            .await?;
        identity.pending = None;
        let credential = Zeroizing::new(encode(&seed, &identity)?);
        let pending = backup.map(|phrase| Pending {
            phrase,
            credential,
            receipt: None,
        });
        Ok(Self {
            owner,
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
pub(crate) fn value(t: &impl Serialize) -> Result<ProtectedValue, SyncError> {
    let bytes = serde_json::to_vec(t).map_err(|_| SyncError::InvalidData)?;
    Ok(ProtectedValue(bytes.into()))
}
pub(crate) fn private(t: &impl Serialize) -> Result<SyncOutcome, SyncError> {
    Ok(SyncOutcome::Pairing(value(t)?))
}
pub(crate) fn parse<T: serde::de::DeserializeOwned>(v: &ProtectedInput) -> Result<T, SyncError> {
    if v.0.len() > 64 * 1024 {
        return Err(SyncError::Limit);
    }
    serde_json::from_slice(&v.0).map_err(|_| SyncError::InvalidData)
}
