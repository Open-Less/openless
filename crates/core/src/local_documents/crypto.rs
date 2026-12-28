//! Device-local authenticated envelopes. Keep the original AAD and magic for interrupted restores.
use super::{DocumentError as Error, DocumentResult as Result};
use chacha20poly1305::{
    aead::{AeadInOut, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use std::fmt;
use zeroize::Zeroizing;
/// Non-serializable derived symmetric key.
pub struct DerivedKey(Zeroizing<[u8; 32]>);
impl DerivedKey {
    pub fn from_secret_bytes(bytes: Zeroizing<[u8; 32]>) -> Self {
        Self(bytes)
    }
    pub fn expose_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
impl fmt::Debug for DerivedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DerivedKey([REDACTED])")
    }
}

pub const MAX_LOCAL_PLAINTEXT_BYTES: usize = 40 * 1024 * 1024;
const LOCAL_ENVELOPE_MAGIC: &[u8] = b"OL-E2EE-JOURNAL\x01";

fn local_aad(scope: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if scope.is_empty() || scope.len() > 8192 {
        return Err(Error::InvalidDocument);
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(64 + scope.len()));
    bytes.extend_from_slice(b"openless-cloud-sync\0local-journal\0v1\0");
    bytes.extend_from_slice(&(scope.len() as u32).to_be_bytes());
    bytes.extend_from_slice(scope);
    Ok(bytes)
}

/// Seal a local-only journal payload with canonical scope AAD.
pub fn seal_local(key: &DerivedKey, scope_aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    if plaintext.len() > MAX_LOCAL_PLAINTEXT_BYTES {
        return Err(Error::PayloadTooLarge);
    }
    let associated = local_aad(scope_aad)?;
    let mut nonce = [0_u8; 24];
    getrandom::fill(&mut nonce).map_err(|_| Error::Locked)?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(plaintext.len() + 16));
    buffer.extend_from_slice(plaintext);
    XChaCha20Poly1305::new(key.expose_bytes().into())
        .encrypt_in_place((&nonce).into(), &associated, &mut *buffer)
        .map_err(|_| Error::Locked)?;
    let mut envelope = Vec::with_capacity(LOCAL_ENVELOPE_MAGIC.len() + 24 + buffer.len());
    envelope.extend_from_slice(LOCAL_ENVELOPE_MAGIC);
    envelope.extend_from_slice(&nonce);
    envelope.extend_from_slice(&buffer);
    Ok(envelope)
}

pub fn open_local(
    key: &DerivedKey,
    scope_aad: &[u8],
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    let prefix = LOCAL_ENVELOPE_MAGIC.len() + 24;
    if envelope.len() < prefix + 16
        || envelope.len() > prefix + 16 + MAX_LOCAL_PLAINTEXT_BYTES
        || !envelope.starts_with(LOCAL_ENVELOPE_MAGIC)
    {
        return Err(Error::Locked);
    }
    let associated = local_aad(scope_aad)?;
    let nonce: &XNonce = envelope[LOCAL_ENVELOPE_MAGIC.len()..prefix]
        .try_into()
        .map_err(|_| Error::Locked)?;
    let mut buffer = Zeroizing::new(envelope[prefix..].to_vec());
    XChaCha20Poly1305::new(key.expose_bytes().into())
        .decrypt_in_place(nonce, &associated, &mut *buffer)
        .map_err(|_| Error::Locked)?;
    Ok(buffer)
}
