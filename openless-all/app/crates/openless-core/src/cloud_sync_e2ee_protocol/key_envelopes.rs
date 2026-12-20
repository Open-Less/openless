#![allow(dead_code)]

//! Versioned key-envelope metadata for the post-v1 sync migration.
//!
//! This module deliberately defines the envelope contract without activating a
//! new cryptographic implementation. Existing v1 snapshots remain the only
//! decryptable wire format until a reviewed device-enrollment and recovery
//! protocol is selected. The envelope schema gives that future protocol one
//! owner for device identity, lifecycle, AAD binding, and compatibility.

use super::{types::*, Error, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(crate) const KEY_ENVELOPE_SCHEMA_VERSION: u32 = 1;
pub(crate) const KEY_ENVELOPE_AAD_DOMAIN: &str = "openless-cloud-sync-key-envelope";
pub(crate) const MAX_ENVELOPE_DEVICES: usize = 128;
pub(crate) const MAX_ENVELOPE_CIPHERTEXT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_ENVELOPE_PUBLIC_KEY_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeviceLifecycle {
    Active,
    Revoked,
    Retired,
    RecoveryOnly,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DeviceIdentity {
    pub(crate) device_id: String,
    pub(crate) key_id: UuidV4,
    /// Algorithm identifier only. The envelope layer does not activate an
    /// algorithm until its implementation and enrollment protocol are reviewed.
    pub(crate) algorithm: String,
    pub(crate) public_key: String,
    pub(crate) created_at: String,
    pub(crate) state: DeviceLifecycle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) revoked_at: Option<String>,
}

impl DeviceIdentity {
    fn validate(&self) -> Result<()> {
        bounded_text(&self.device_id, 1, 128, "device id")?;
        bounded_text(&self.algorithm, 1, 128, "device key algorithm")?;
        validate_timestamp(&self.created_at)?;
        let public_key = decode_base64(&self.public_key, MAX_ENVELOPE_PUBLIC_KEY_BYTES)?;
        if public_key.is_empty() {
            return Err(Error::InvalidWire("empty device public key"));
        }
        match (self.state, &self.revoked_at) {
            (DeviceLifecycle::Revoked, Some(value)) => validate_timestamp(value),
            (DeviceLifecycle::Revoked, None) => Err(Error::InvalidWire("revoked device timestamp")),
            (_, Some(_)) => Err(Error::InvalidWire("unexpected device revocation timestamp")),
            (_, None) => Ok(()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DeviceKeyEnvelope {
    pub(crate) device_id: String,
    pub(crate) device_key_id: UuidV4,
    pub(crate) algorithm: String,
    pub(crate) nonce: Nonce,
    pub(crate) ciphertext: String,
    pub(crate) ciphertext_sha256: Sha256Digest,
    pub(crate) aad_sha256: Sha256Digest,
}

impl DeviceKeyEnvelope {
    fn validate(
        &self,
        vault_id: &UuidV4,
        content_key_id: &UuidV4,
        revision: Revision,
        identity: &DeviceIdentity,
    ) -> Result<()> {
        if self.device_id != identity.device_id || self.device_key_id != identity.key_id {
            return Err(Error::ContextMismatch);
        }
        if self.algorithm != identity.algorithm {
            return Err(Error::ContextMismatch);
        }
        let ciphertext = decode_base64(&self.ciphertext, MAX_ENVELOPE_CIPHERTEXT_BYTES)?;
        if ciphertext.len() < 16 || Sha256Digest::of(&ciphertext) != self.ciphertext_sha256 {
            return Err(Error::InvalidWire("device envelope ciphertext"));
        }
        let aad = envelope_aad(
            vault_id,
            content_key_id,
            revision,
            &self.device_id,
            &self.device_key_id,
            &self.algorithm,
        )?;
        if Sha256Digest::of(&aad) != self.aad_sha256 {
            return Err(Error::ContextMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RecoveryKeyEnvelope {
    /// The recovery envelope currently reuses the existing v1 password suite
    /// as a compatibility mechanism. It is not a new PQC construction.
    pub(crate) algorithm: String,
    pub(crate) kdf: Kdf,
    pub(crate) nonce: Nonce,
    pub(crate) ciphertext: String,
    pub(crate) ciphertext_sha256: Sha256Digest,
    pub(crate) aad_sha256: Sha256Digest,
}

impl RecoveryKeyEnvelope {
    fn validate(
        &self,
        vault_id: &UuidV4,
        content_key_id: &UuidV4,
        revision: Revision,
    ) -> Result<()> {
        if self.algorithm != CRYPTO_PROFILE {
            return Err(Error::UnsupportedProtocol);
        }
        self.kdf.validate()?;
        let ciphertext = decode_base64(&self.ciphertext, MAX_ENVELOPE_CIPHERTEXT_BYTES)?;
        if ciphertext.len() < 16 || Sha256Digest::of(&ciphertext) != self.ciphertext_sha256 {
            return Err(Error::InvalidWire("recovery envelope ciphertext"));
        }
        let aad = recovery_aad(vault_id, content_key_id, revision, &self.algorithm)?;
        if Sha256Digest::of(&aad) != self.aad_sha256 {
            return Err(Error::ContextMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct KeyEnvelopeSet {
    pub(crate) schema_version: u32,
    pub(crate) vault_id: UuidV4,
    pub(crate) content_key_id: UuidV4,
    pub(crate) revision: Revision,
    pub(crate) devices: Vec<DeviceIdentity>,
    pub(crate) device_envelopes: Vec<DeviceKeyEnvelope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recovery: Option<RecoveryKeyEnvelope>,
}

impl KeyEnvelopeSet {
    /// Validate the future envelope schema without decrypting or selecting an
    /// algorithm. Callers must not treat structural validation as proof that a
    /// device enrollment or key agreement is supported.
    pub(crate) fn validate_structure(&self) -> Result<()> {
        if self.schema_version != KEY_ENVELOPE_SCHEMA_VERSION
            || self.revision.get() == 0
            || self.devices.is_empty()
            || self.devices.len() > MAX_ENVELOPE_DEVICES
            || self.device_envelopes.len() > self.devices.len()
        {
            return Err(Error::UnsupportedProtocol);
        }
        let mut device_ids = HashSet::new();
        let mut key_ids = HashSet::new();
        for device in &self.devices {
            device.validate()?;
            if !device_ids.insert(device.device_id.as_str())
                || !key_ids.insert(device.key_id.as_str())
            {
                return Err(Error::InvalidWire("duplicate device identity"));
            }
        }
        let identities: std::collections::HashMap<_, _> = self
            .devices
            .iter()
            .map(|device| (device.device_id.as_str(), device))
            .collect();
        let mut envelope_ids = HashSet::new();
        for envelope in &self.device_envelopes {
            if !envelope_ids.insert(envelope.device_id.as_str()) {
                return Err(Error::InvalidWire("duplicate device envelope"));
            }
            let identity = identities
                .get(envelope.device_id.as_str())
                .ok_or(Error::ContextMismatch)?;
            envelope.validate(
                &self.vault_id,
                &self.content_key_id,
                self.revision,
                identity,
            )?;
        }
        for device in &self.devices {
            if device.state == DeviceLifecycle::Active
                && !envelope_ids.contains(device.device_id.as_str())
            {
                return Err(Error::InvalidWire("active device envelope missing"));
            }
        }
        if let Some(recovery) = &self.recovery {
            recovery.validate(&self.vault_id, &self.content_key_id, self.revision)?;
        }
        Ok(())
    }
}

pub(crate) fn envelope_aad(
    vault_id: &UuidV4,
    content_key_id: &UuidV4,
    revision: Revision,
    device_id: &str,
    device_key_id: &UuidV4,
    algorithm: &str,
) -> Result<Vec<u8>> {
    bounded_text(device_id, 1, 128, "device id")?;
    bounded_text(algorithm, 1, 128, "device key algorithm")?;
    serde_json::to_vec(&serde_json::json!([
        KEY_ENVELOPE_AAD_DOMAIN,
        KEY_ENVELOPE_SCHEMA_VERSION,
        vault_id.as_str(),
        content_key_id.as_str(),
        revision.as_str(),
        device_id,
        device_key_id.as_str(),
        algorithm,
    ]))
    .map_err(|_| Error::InvalidWire("key envelope aad"))
}

fn recovery_aad(
    vault_id: &UuidV4,
    content_key_id: &UuidV4,
    revision: Revision,
    algorithm: &str,
) -> Result<Vec<u8>> {
    bounded_text(algorithm, 1, 128, "recovery algorithm")?;
    serde_json::to_vec(&serde_json::json!([
        KEY_ENVELOPE_AAD_DOMAIN,
        KEY_ENVELOPE_SCHEMA_VERSION,
        "recovery",
        vault_id.as_str(),
        content_key_id.as_str(),
        revision.as_str(),
        algorithm,
    ]))
    .map_err(|_| Error::InvalidWire("recovery envelope aad"))
}

fn bounded_text(value: &str, min: usize, max: usize, field: &'static str) -> Result<()> {
    if !(min..=max).contains(&value.len()) || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Error::InvalidWire(field));
    }
    Ok(())
}

fn decode_base64(value: &str, max: usize) -> Result<Vec<u8>> {
    if value.is_empty() || value.len() > max.div_ceil(3) * 4 {
        return Err(Error::InvalidWire("key envelope base64"));
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| Error::InvalidWire("key envelope base64"))?;
    if bytes.is_empty() || bytes.len() > max || URL_SAFE_NO_PAD.encode(&bytes) != value {
        return Err(Error::InvalidWire("key envelope base64"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (UuidV4, UuidV4, UuidV4) {
        (
            UuidV4::random().unwrap(),
            UuidV4::random().unwrap(),
            UuidV4::random().unwrap(),
        )
    }

    fn valid_set() -> KeyEnvelopeSet {
        let (vault_id, content_key_id, device_key_id) = ids();
        let device_id = "device-a".to_string();
        let algorithm = "x25519mlkem768-envelope-v1".to_string();
        let ciphertext = URL_SAFE_NO_PAD.encode([7_u8; 32]);
        let aad = envelope_aad(
            &vault_id,
            &content_key_id,
            Revision::new(3),
            &device_id,
            &device_key_id,
            &algorithm,
        )
        .unwrap();
        KeyEnvelopeSet {
            schema_version: KEY_ENVELOPE_SCHEMA_VERSION,
            vault_id,
            content_key_id,
            revision: Revision::new(3),
            devices: vec![DeviceIdentity {
                device_id: device_id.clone(),
                key_id: device_key_id.clone(),
                algorithm: algorithm.clone(),
                public_key: URL_SAFE_NO_PAD.encode([1_u8; 32]),
                created_at: "2026-12-20T00:00:00Z".into(),
                state: DeviceLifecycle::Active,
                revoked_at: None,
            }],
            device_envelopes: vec![DeviceKeyEnvelope {
                device_id,
                device_key_id,
                algorithm,
                nonce: Nonce::new([2_u8; 24]),
                ciphertext: ciphertext.clone(),
                ciphertext_sha256: Sha256Digest::of(&[7_u8; 32]),
                aad_sha256: Sha256Digest::of(&aad),
            }],
            recovery: None,
        }
    }

    #[test]
    fn envelope_structure_round_trips_without_activating_a_cipher_suite() {
        let set = valid_set();
        set.validate_structure().unwrap();
        let bytes = serde_json::to_vec(&set).unwrap();
        let decoded: KeyEnvelopeSet = serde_json::from_slice(&bytes).unwrap();
        decoded.validate_structure().unwrap();
    }

    #[test]
    fn envelope_aad_tampering_is_rejected() {
        let mut set = valid_set();
        set.device_envelopes[0].device_id = "device-b".into();
        assert!(matches!(
            set.validate_structure(),
            Err(Error::ContextMismatch)
        ));
    }

    #[test]
    fn duplicate_devices_and_revocation_state_fail_closed() {
        let mut duplicate = valid_set();
        duplicate.devices.push(duplicate.devices[0].clone());
        assert!(matches!(
            duplicate.validate_structure(),
            Err(Error::InvalidWire("duplicate device identity"))
        ));

        let mut revoked = valid_set();
        revoked.devices[0].state = DeviceLifecycle::Revoked;
        assert!(matches!(
            revoked.validate_structure(),
            Err(Error::InvalidWire("revoked device timestamp"))
        ));

        let mut missing = valid_set();
        missing.device_envelopes.clear();
        assert!(matches!(
            missing.validate_structure(),
            Err(Error::InvalidWire("active device envelope missing"))
        ));
    }
}
