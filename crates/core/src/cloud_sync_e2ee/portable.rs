//! Independent portable snapshots. The caller supplies a stable, non-secret target identity.
use super::{error, protocol_error, SyncResult};
use crate::cloud_sync_e2ee_documents::{
    validate_sync_documents, DocumentKey, DocumentSet, Revision, ValidatedSyncDocuments,
};
use openless_sync_client::{
    crypto::{derive_key, open_local, seal_local, DerivedKey, NormalizedPassword},
    types::{Kdf, Salt, UuidV4, CONTROL_BODY_LIMIT, HTTP_BODY_LIMIT},
};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

mod edits;
pub(crate) use edits::LocalEdits;
mod reconcile;
#[cfg(test)]
use reconcile::merge;
pub(crate) use reconcile::{plan, Decision, Plan};
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Image {
    pub vault_id: String,
    pub key_id: String,
    pub revision: Revision,
    pub operation_id: String,
    pub documents: DocumentSet,
    pub stamps: Stamps,
    pub kdf: Kdf,
}

// Zero explicitly means unknown. Never substitute the time of a sync request.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamps(Vec<(DocumentKey, i64)>);

impl Drop for Stamps {
    fn drop(&mut self) {
        for (key, time) in &mut self.0 {
            key.id.zeroize();
            time.zeroize();
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u8,
    vault_id: String,
    key_id: String,
    revision: Revision,
    operation_id: String,
    kdf: Kdf,
}

impl Header {
    fn check(&self) -> SyncResult<()> {
        if self.version != 1 || self.revision.get() == 0 {
            return Err(error("unsupported_protocol"));
        }
        for id in [&self.vault_id, &self.key_id, &self.operation_id] {
            UuidV4::parse(id).map_err(protocol_error)?;
        }
        self.kdf.validate().map_err(protocol_error)
    }
}

impl Image {
    fn header(&self) -> Header {
        Header {
            version: 1,
            vault_id: self.vault_id.clone(),
            key_id: self.key_id.clone(),
            revision: self.revision,
            operation_id: self.operation_id.clone(),
            kdf: self.kdf.clone(),
        }
    }

    pub(crate) fn project(&self, projected: DocumentSet) -> SyncResult<Image> {
        self.checked()?;
        let keys = reconcile::entries(&projected);
        let mut image = self.clone();
        image.stamps.0.retain(|(key, _)| keys.contains_key(key));
        image.documents = projected;
        image.checked()?;
        Ok(image)
    }

    pub(crate) fn checked(&self) -> SyncResult<ValidatedSyncDocuments> {
        self.header().check()?;
        let validated = validate_sync_documents(self.documents.clone(), self.revision)
            .map_err(|_| error("invalid_response"))?;
        if validated.documents() != &self.documents
            || !reconcile::entries(&self.documents)
                .keys()
                .eq(self.stamps.0.iter().map(|(k, _)| k))
            || self.stamps.0.iter().any(|(_, t)| *t < 0)
        {
            return Err(error("invalid_response"));
        }
        Ok(validated)
    }
}

fn random_id() -> SyncResult<String> {
    Ok(UuidV4::random()
        .map_err(protocol_error)?
        .as_str()
        .to_owned())
}

pub(crate) fn create(
    password: &NormalizedPassword,
    documents: DocumentSet,
    _now_ms: i64,
) -> SyncResult<(Image, DerivedKey)> {
    password.validate_new().map_err(protocol_error)?;
    let revision = Revision::new(1);
    let validated =
        validate_sync_documents(documents, revision).map_err(|_| error("invalid_response"))?;
    let documents = validated.documents().clone();
    // Creation is a snapshot, not evidence of an edit on each existing item.
    let stamps = Stamps(
        reconcile::entries(&documents)
            .into_keys()
            .map(|k| (k, 0))
            .collect(),
    );
    let kdf = Kdf::fixed(Salt::random().map_err(protocol_error)?);
    let key = derive_key(password, &kdf).map_err(protocol_error)?;
    Ok((
        Image {
            vault_id: random_id()?,
            key_id: random_id()?,
            operation_id: random_id()?,
            revision,
            documents,
            stamps,
            kdf,
        },
        key,
    ))
}

pub(crate) fn next(remote: &Image, documents: DocumentSet, stamps: Stamps) -> SyncResult<Image> {
    let image = Image {
        vault_id: remote.vault_id.clone(),
        key_id: remote.key_id.clone(),
        operation_id: random_id()?,
        revision: remote.revision.checked_next().map_err(protocol_error)?,
        kdf: remote.kdf.clone(),
        documents,
        stamps,
    };
    image.checked()?;
    Ok(image)
}

fn aad(identity: &str, header: &[u8]) -> SyncResult<Vec<u8>> {
    if identity.trim().is_empty() || identity.len() > 4096 || header.len() > 2048 {
        return Err(error("invalid_response"));
    }
    let mut bytes = b"openless/portable/v1\0".to_vec();
    bytes.extend_from_slice(&(identity.len() as u32).to_be_bytes());
    bytes.extend_from_slice(identity.as_bytes());
    bytes.extend_from_slice(header);
    Ok(bytes)
}

pub(crate) fn seal(identity: &str, image: &Image, key: &DerivedKey) -> SyncResult<Vec<u8>> {
    image.checked()?;
    let mut wire = serde_json::to_vec(&image.header()).map_err(|_| error("invalid_response"))?;
    let context = aad(identity, &wire)?;
    let docs = image.documents.to_secret_json().map_err(protocol_error)?;
    let stamps =
        Zeroizing::new(serde_json::to_vec(&image.stamps).map_err(|_| error("invalid_response"))?);
    let size = stamps.len() + 1 + docs.len();
    if size > HTTP_BODY_LIMIT - CONTROL_BODY_LIMIT {
        return Err(error("payload_too_large"));
    }
    let mut plaintext = Zeroizing::new(Vec::with_capacity(size));
    plaintext.extend_from_slice(&stamps);
    plaintext.push(b'\n');
    plaintext.extend_from_slice(&docs);
    wire.push(b'\n');
    wire.extend(seal_local(key, &context, &plaintext).map_err(protocol_error)?);
    Ok(wire)
}

struct Envelope<'a> {
    header: Header,
    context: Vec<u8>,
    ciphertext: &'a [u8],
}

impl<'a> Envelope<'a> {
    fn parse(identity: &str, bytes: &'a [u8]) -> SyncResult<Self> {
        if bytes.len() > HTTP_BODY_LIMIT {
            return Err(error("payload_too_large"));
        }
        let end = bytes
            .iter()
            .take(2049)
            .position(|b| *b == b'\n')
            .ok_or_else(|| error("invalid_response"))?;
        let context = aad(identity, &bytes[..end])?;
        let header: Header =
            serde_json::from_slice(&bytes[..end]).map_err(|_| error("invalid_response"))?;
        header.check()?;
        let ciphertext = &bytes[end + 1..];
        if ciphertext.len() < 40 {
            return Err(error("invalid_response"));
        }
        Ok(Self {
            header,
            context,
            ciphertext,
        })
    }

    fn decrypt(self, key: &DerivedKey) -> SyncResult<Image> {
        let plaintext = open_local(key, &self.context, self.ciphertext).map_err(protocol_error)?;
        let end = plaintext
            .iter()
            .position(|b| *b == b'\n')
            .ok_or_else(|| error("invalid_response"))?;
        let documents =
            DocumentSet::from_json_bytes(&plaintext[end + 1..]).map_err(protocol_error)?;
        let stamps =
            serde_json::from_slice(&plaintext[..end]).map_err(|_| error("invalid_response"))?;
        let image = Image {
            vault_id: self.header.vault_id,
            key_id: self.header.key_id,
            revision: self.header.revision,
            operation_id: self.header.operation_id,
            kdf: self.header.kdf,
            documents,
            stamps,
        };
        image.checked()?;
        Ok(image)
    }
}

pub(crate) fn unlock(
    identity: &str,
    bytes: &[u8],
    password: &NormalizedPassword,
) -> SyncResult<(Image, DerivedKey)> {
    let envelope = Envelope::parse(identity, bytes)?;
    let key = derive_key(password, &envelope.header.kdf).map_err(protocol_error)?;
    Ok((envelope.decrypt(&key)?, key))
}

pub(crate) fn open(identity: &str, bytes: &[u8], key: &DerivedKey) -> SyncResult<Image> {
    Envelope::parse(identity, bytes)?.decrypt(key)
}
