//! Password normalization, epoch keys, authenticated framing and local journals.

use super::{types::*, Error, Result};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chacha20poly1305::{
    aead::{AeadInOut, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use std::fmt;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

pub struct NormalizedPassword(Zeroizing<String>);
impl fmt::Debug for NormalizedPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NormalizedPassword([REDACTED])")
    }
}
impl NormalizedPassword {
    /// NFC only: neither trim nor case-fold changes the password sent to the KDF.
    pub fn new(input: SecretInput) -> Result<Self> {
        if input.expose().len() > 4096 {
            return Err(Error::WeakPassword);
        }
        let mut text = Zeroizing::new(String::with_capacity(512));
        let mut count = 0;
        for character in input.expose().nfc() {
            count += 1;
            if count > 128 || text.len() + character.len_utf8() > 512 {
                return Err(Error::WeakPassword);
            }
            text.push(character);
        }
        if !(12..=128).contains(&count)
            || !text.bytes().any(|c| c.is_ascii_lowercase())
            || !text.bytes().any(|c| c.is_ascii_uppercase())
            || !text.bytes().any(|c| c.is_ascii_digit())
        {
            return Err(Error::WeakPassword);
        }
        Ok(Self(text))
    }
    /// Validate new/changed password strength against local password policy.
    pub fn validate_new(&self) -> Result<()> {
        let lower = Zeroizing::new(self.0.to_ascii_lowercase());
        let signature = Zeroizing::new(
            lower
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>(),
        );
        let weak = [
            "password",
            "qwerty",
            "12345678",
            "abcdefgh",
            "abcdefg",
            "letmein",
            "welcome",
            "administrator",
        ];
        if weak.iter().any(|word| signature.contains(word)) {
            return Err(Error::WeakPassword);
        }
        let mapped = Zeroizing::new(
            lower
                .chars()
                .map(|c| match c {
                    '@' | '4' => 'a',
                    '0' => 'o',
                    '$' | '5' => 's',
                    '3' => 'e',
                    _ => c,
                })
                .collect::<String>(),
        );
        if mapped.contains("password") || mapped.contains("qwerty") {
            return Err(Error::WeakPassword);
        }
        let chars = Zeroizing::new(lower.chars().collect::<Vec<char>>());
        let unique = chars
            .iter()
            .enumerate()
            .filter(|(i, c)| !chars[..*i].contains(c))
            .count();
        if unique < 4
            || (1..=8.min(chars.len() / 3)).any(|period| {
                chars
                    .iter()
                    .enumerate()
                    .all(|(i, c)| *c == chars[i % period])
            })
        {
            return Err(Error::WeakPassword);
        }
        Ok(())
    }
    pub fn confirmed_new(input: SecretInput, confirmation: SecretInput) -> Result<Self> {
        let password = Self::new(input)?;
        let confirmation = Self::new(confirmation)?;
        if password.0.as_bytes() != confirmation.0.as_bytes() {
            return Err(Error::PasswordConfirmationMismatch);
        }
        password.validate_new()?;
        Ok(password)
    }
}

/// Non-serializable derived symmetric key.
pub struct DerivedKey(Zeroizing<[u8; 32]>);
impl DerivedKey {
    pub fn from_secret_bytes(bytes: Zeroizing<[u8; 32]>) -> Self {
        Self(bytes)
    }
    pub fn expose_bytes(&self) -> &[u8; 32] {
        &self.0
    }
    pub fn copy_secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(*self.0)
    }
}
impl fmt::Debug for DerivedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DerivedKey([REDACTED])")
    }
}

pub fn derive_key(password: &NormalizedPassword, kdf: &Kdf) -> Result<DerivedKey> {
    kdf.validate()?;
    let params = Params::new(65_536, 3, 4, Some(32)).map_err(|_| Error::UnsupportedProtocol)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0; 32]);
    let mut memory = Zeroizing::new(vec![Block::default(); 65_536]);
    argon
        .hash_password_into_with_memory(
            password.0.as_bytes(),
            kdf.salt.bytes(),
            key.as_mut(),
            &mut memory[..],
        )
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    Ok(DerivedKey(key))
}

#[derive(Clone, Debug)]
pub struct EncryptContext {
    pub owner_github_id: GithubId,
    pub vault_id: UuidV4,
    pub key_id: UuidV4,
    pub base_revision: Revision,
    pub operation_id: UuidV4,
    pub kind: UploadKind,
    pub kdf: Kdf,
}
impl EncryptContext {
    pub fn validate(&self) -> Result<()> {
        self.kdf.validate()?;
        self.base_revision.checked_next().map(|_| ())
    }
}

/// Canonical ASCII array. Numeric identifiers and revisions are decimal
/// strings. A null parent denotes a complete checkpoint.
pub fn aad(s: &SnapshotUpload) -> Result<Vec<u8>> {
    s.kdf.validate()?;
    if s.protocol_version != PROTOCOL_VERSION
        || s.payload_schema_version != 1
        || s.crypto_profile != CRYPTO_PROFILE
        || s.aead != AEAD_NAME
        || s.codec != CODEC_NAME
    {
        return Err(Error::UnsupportedProtocol);
    }
    serde_json::to_vec(&serde_json::json!([
        "openless-cloud-sync",
        PROTOCOL_VERSION,
        "snapshot",
        s.owner_github_id,
        s.vault_id,
        s.key_id,
        s.base_revision,
        s.revision,
        s.operation_id,
        s.kind.as_str(),
        s.payload_schema_version,
        CRYPTO_PROFILE,
        s.kdf.name,
        s.kdf.version,
        s.kdf.memory_kib,
        s.kdf.iterations,
        s.kdf.parallelism,
        s.kdf.salt,
        AEAD_NAME,
        CODEC_NAME,
        s.nonce,
        s.kem_ciphertext,
        s.parent_sha256
    ]))
    .map_err(|_| Error::InvalidWire("aad"))
}

pub fn seal(
    plaintext: &[u8],
    context: &EncryptContext,
    root: &DerivedKey,
    parent: Option<Sha256Digest>,
) -> Result<SnapshotUpload> {
    context.validate()?;
    let length = padded_length(plaintext.len())?;
    if parent.is_some() && length + 16 > MAX_DELTA_CIPHERTEXT_BYTES {
        return Err(Error::PayloadTooLarge);
    }
    let mut frame = Zeroizing::new(Vec::with_capacity(length + 16));
    frame.resize(length, 0);
    frame[..4].copy_from_slice(&(plaintext.len() as u32).to_be_bytes());
    frame[4..4 + plaintext.len()].copy_from_slice(plaintext);
    getrandom::fill(&mut frame[4 + plaintext.len()..]).map_err(|_| Error::RandomUnavailable)?;
    let mut envelope = SnapshotUpload {
        protocol_version: PROTOCOL_VERSION,
        payload_schema_version: 1,
        owner_github_id: context.owner_github_id.clone(),
        vault_id: context.vault_id.clone(),
        key_id: context.key_id.clone(),
        base_revision: context.base_revision,
        revision: context.base_revision.checked_next()?,
        operation_id: context.operation_id.clone(),
        kind: context.kind,
        crypto_profile: CRYPTO_PROFILE.into(),
        kdf: context.kdf.clone(),
        aead: AEAD_NAME.into(),
        codec: CODEC_NAME.into(),
        nonce: Nonce::random()?,
        parent_sha256: parent,
        kem_ciphertext: String::new(),
        ml_dsa_signature: String::new(),
        ed25519_signature: String::new(),
        ciphertext: String::new(),
        ciphertext_sha256: Sha256Digest::of(&[]),
    };
    let epoch = crate::hybrid::Epoch::derive(root, &envelope)?;
    let shared = epoch.encapsulate(&mut envelope)?;
    let associated = aad(&envelope)?;
    let key = crate::hybrid::message_key(&shared, &associated)?;
    XChaCha20Poly1305::new((&*key).into())
        .encrypt_in_place(envelope.nonce.bytes().into(), &associated, &mut *frame)
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    envelope.ciphertext_sha256 = Sha256Digest::of(&frame);
    envelope.ciphertext = URL_SAFE_NO_PAD.encode(&frame);
    epoch.sign(&mut envelope, &associated)?;
    envelope.validate_header()?;
    Ok(envelope)
}

/// The caller binds the tip to the authenticated account and a fresh metadata
/// revision. Every predecessor must additionally match the signed child link.
pub fn open(
    envelope: &SnapshotUpload,
    owner: &GithubId,
    root: &DerivedKey,
) -> Result<Zeroizing<Vec<u8>>> {
    if owner != &envelope.owner_github_id {
        return Err(Error::AccountMismatch);
    }
    let mut frame = Zeroizing::new(envelope.decoded_ciphertext()?);
    let associated = aad(envelope)?;
    let epoch = crate::hybrid::Epoch::derive(root, envelope)?;
    epoch.verify(envelope, &associated)?;
    let shared = epoch.decapsulate(envelope)?;
    let key = crate::hybrid::message_key(&shared, &associated)?;
    XChaCha20Poly1305::new((&*key).into())
        .decrypt_in_place(envelope.nonce.bytes().into(), &associated, &mut *frame)
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    Ok(Zeroizing::new(decode_frame(&frame)?.to_vec()))
}

fn padded_length(json_len: usize) -> Result<usize> {
    if json_len == 0 || json_len > MAX_PLAINTEXT_JSON_BYTES {
        return Err(Error::PayloadTooLarge);
    }
    let len = (json_len + 4).div_ceil(PAD_BLOCK_BYTES) * PAD_BLOCK_BYTES;
    if len > MAX_PADDED_BYTES {
        return Err(Error::PayloadTooLarge);
    }
    Ok(len)
}

fn decode_frame(frame: &[u8]) -> Result<&[u8]> {
    if frame.len() < PAD_BLOCK_BYTES
        || frame.len() > MAX_PADDED_BYTES
        || !frame.len().is_multiple_of(PAD_BLOCK_BYTES)
    {
        return Err(Error::InvalidPasswordOrCiphertext);
    }
    let count = u32::from_be_bytes(
        frame[..4]
            .try_into()
            .map_err(|_| Error::InvalidPasswordOrCiphertext)?,
    ) as usize;
    if count > MAX_PLAINTEXT_JSON_BYTES
        || count == 0
        || count > frame.len() - 4
        || padded_length(count)? != frame.len()
    {
        return Err(Error::InvalidPasswordOrCiphertext);
    }
    Ok(&frame[4..4 + count])
}

pub const MAX_LOCAL_PLAINTEXT_BYTES: usize = 40 * 1024 * 1024;
const LOCAL_ENVELOPE_MAGIC: &[u8] = b"OL-E2EE-JOURNAL\x01";

fn local_aad(scope: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if scope.is_empty() || scope.len() > CONTROL_BODY_LIMIT {
        return Err(Error::InvalidWire("local journal scope"));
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
    let nonce = Nonce::random()?;
    let mut buffer = Zeroizing::new(Vec::with_capacity(plaintext.len() + 16));
    buffer.extend_from_slice(plaintext);
    XChaCha20Poly1305::new(key.expose_bytes().into())
        .encrypt_in_place(nonce.bytes().into(), &associated, &mut *buffer)
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    let mut envelope = Vec::with_capacity(LOCAL_ENVELOPE_MAGIC.len() + 24 + buffer.len());
    envelope.extend_from_slice(LOCAL_ENVELOPE_MAGIC);
    envelope.extend_from_slice(nonce.bytes());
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
        return Err(Error::InvalidPasswordOrCiphertext);
    }
    let associated = local_aad(scope_aad)?;
    let nonce: &XNonce = envelope[LOCAL_ENVELOPE_MAGIC.len()..prefix]
        .try_into()
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    let mut buffer = Zeroizing::new(envelope[prefix..].to_vec());
    XChaCha20Poly1305::new(key.expose_bytes().into())
        .decrypt_in_place(nonce, &associated, &mut *buffer)
        .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests;
