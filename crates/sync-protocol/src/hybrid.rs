//! Epoch-bound key separation and dual authentication for the V2 envelope.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hkdf::SimpleHkdf;
use ml_dsa::{Keypair, MlDsa65, Signer, Verifier};
use sha3::{Digest, Sha3_256};
use x_wing::{DecapsulationKeyRejectNonContrib, Decapsulator, TryDecapsulate};
use zeroize::Zeroizing;

use crate::{crypto::DerivedKey, types::*, Error, Result};

pub(crate) struct Epoch {
    recipient: DecapsulationKeyRejectNonContrib,
    ml_dsa: ml_dsa::SigningKey<MlDsa65>,
    ed25519: ed25519_dalek::SigningKey,
}

fn expand(prk: &SimpleHkdf<Sha3_256>, info: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    prk.expand(info, bytes.as_mut())
        .map_err(|_| Error::UnsupportedProtocol)?;
    Ok(bytes)
}

impl Epoch {
    pub(crate) fn derive(root: &DerivedKey, envelope: &SnapshotUpload) -> Result<Self> {
        let salt = serde_json::to_vec(&(
            "openless-cloud-sync",
            PROTOCOL_VERSION,
            "epoch",
            &envelope.owner_github_id,
            &envelope.vault_id,
            &envelope.key_id,
            &envelope.kdf.salt,
        ))
        .map_err(|_| Error::InvalidWire("epoch"))?;
        let epoch = SimpleHkdf::<Sha3_256>::new(Some(&salt), root.expose_bytes());
        let kem = expand(&epoch, b"openless/v2/x-wing")?;
        let ml_seed = expand(&epoch, b"openless/v2/ml-dsa-65")?;
        let ed_seed = expand(&epoch, b"openless/v2/ed25519")?;
        Ok(Self {
            recipient: DecapsulationKeyRejectNonContrib::from(*kem),
            ml_dsa: ml_dsa::SigningKey::from_seed((&*ml_seed).into()),
            ed25519: ed25519_dalek::SigningKey::from_bytes(&ed_seed),
        })
    }

    pub(crate) fn encapsulate(
        &self,
        envelope: &mut SnapshotUpload,
    ) -> Result<Zeroizing<x_wing::SharedKey>> {
        // Draw all 64 uniformly random bytes here so OS entropy failure is
        // propagated as a recoverable error rather than panicking in the KEM.
        let mut coins = Zeroizing::new([0u8; x_wing::ENCAPSULATION_RANDOMNESS_SIZE]);
        getrandom::fill(coins.as_mut()).map_err(|_| Error::RandomUnavailable)?;
        let (ciphertext, secret) = self
            .recipient
            .encapsulation_key()
            .encapsulate_deterministic((&*coins).into());
        envelope.kem_ciphertext = URL_SAFE_NO_PAD.encode(ciphertext);
        Ok(Zeroizing::new(secret))
    }

    pub(crate) fn decapsulate(
        &self,
        envelope: &SnapshotUpload,
    ) -> Result<Zeroizing<x_wing::SharedKey>> {
        let encoded = EncodedBytes::<{ x_wing::CIPHERTEXT_SIZE }>::parse(&envelope.kem_ciphertext)?;
        self.recipient
            .try_decapsulate(encoded.bytes().into())
            .map(Zeroizing::new)
            .map_err(|_| Error::InvalidPasswordOrCiphertext)
    }

    pub(crate) fn sign(&self, envelope: &mut SnapshotUpload, aad: &[u8]) -> Result<()> {
        let message = signature_message(envelope, aad);
        let ml: ml_dsa::Signature<MlDsa65> = self
            .ml_dsa
            .try_sign(&message)
            .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
        let ed: ed25519_dalek::Signature = self
            .ed25519
            .try_sign(&message)
            .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
        envelope.ml_dsa_signature = URL_SAFE_NO_PAD.encode(ml.encode());
        envelope.ed25519_signature = URL_SAFE_NO_PAD.encode(ed.to_bytes());
        Ok(())
    }

    pub(crate) fn verify(&self, envelope: &SnapshotUpload, aad: &[u8]) -> Result<()> {
        let message = signature_message(envelope, aad);
        let ed = EncodedBytes::<64>::parse(&envelope.ed25519_signature)?;
        self.ed25519
            .verifying_key()
            .verify_strict(&message, &ed25519_dalek::Signature::from_bytes(ed.bytes()))
            .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
        let ml = EncodedBytes::<3309>::parse(&envelope.ml_dsa_signature)?;
        let signature = ml_dsa::Signature::<MlDsa65>::try_from(ml.bytes().as_slice())
            .map_err(|_| Error::InvalidPasswordOrCiphertext)?;
        self.ml_dsa
            .verifying_key()
            .verify(&message, &signature)
            .map_err(|_| Error::InvalidPasswordOrCiphertext)
    }
}

pub(crate) fn message_key(shared: &x_wing::SharedKey, aad: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let salt = Sha3_256::digest(aad);
    let prk = SimpleHkdf::<Sha3_256>::new(Some(&salt), shared);
    expand(&prk, b"openless/v2/payload")
}

fn signature_message(envelope: &SnapshotUpload, aad: &[u8]) -> [u8; 32] {
    Sha3_256::new()
        .chain_update(b"openless/v2/signature\0")
        .chain_update(aad)
        .chain_update(envelope.ciphertext_sha256.as_hex())
        .finalize()
        .into()
}
