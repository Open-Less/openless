//! Offline recovery and user-confirmed enrollment. The root is never serialized.
use crate::{
    json, require,
    vault::{decode, seed, Address, Device, Secret, Signed, SUITE},
    Epoch, Fault, Pin, Result,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub type DeviceIdentity = Device;

/// Keep only as long as needed to create or recover a vault. Back up the
/// checksummed phrase separately from enrolled devices and their credentials.
pub struct RecoveryRoot {
    seed: Secret,
    device: Device,
}

impl RecoveryRoot {
    pub fn generate() -> Result<Self> {
        Self::from_seed(seed()?)
    }
    fn from_seed(seed: Secret) -> Result<Self> {
        let device = Device::from_seed(&seed)?;
        Ok(Self { seed, device })
    }
    pub fn device(&self) -> &Device {
        &self.device
    }
    pub fn address(&self) -> Result<Address> {
        Address::from_root(self.device.public())
    }

    /// Eight groups of four bytes and a ninth group for the SHA-256 checksum.
    pub fn phrase(&self) -> Zeroizing<String> {
        let mut phrase = Zeroizing::new(String::with_capacity(80));
        let checksum = Sha256::digest(self.seed.as_ref());
        let digits = b"0123456789ABCDEF";
        for (i, &byte) in self.seed.iter().chain(&checksum[..4]).enumerate() {
            if i != 0 && i % 4 == 0 {
                phrase.push('-');
            }
            phrase.push(digits[usize::from(byte >> 4)] as char);
            phrase.push(digits[usize::from(byte & 15)] as char);
        }
        phrase
    }

    pub fn from_phrase(phrase: &str) -> Result<Self> {
        require(phrase.is_ascii() && phrase.len() <= 160, Fault::Format)?;
        let mut digits = phrase
            .chars()
            .filter(|c| *c != '-' && !c.is_ascii_whitespace());
        let mut bytes = Zeroizing::new([0u8; 36]);
        let mut nibble = || {
            digits
                .next()
                .and_then(|d| d.to_digit(16))
                .ok_or(Fault::Format)
        };
        for byte in bytes.iter_mut() {
            *byte = ((nibble()? << 4) | nibble()?) as u8;
        }
        require(digits.next().is_none(), Fault::Format)?;
        require(
            Sha256::digest(&bytes[..32])[..4] == bytes[32..],
            Fault::Integrity,
        )?;
        Self::from_seed(Zeroizing::new(crate::vault::fixed(&bytes[..32])?))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    signer: String,
    subject: String,
    pin: Pin,
}

/// Transport this receipt on the trusted pairing channel. Independently
/// verify that the downloaded tip descends from the returned pin.
#[derive(Clone, Serialize, Deserialize)]
pub struct ApprovalReceipt(Signed<Approval>);

impl ApprovalReceipt {
    pub fn issue(addr: &Address, actor: &Device, subject: &str, pin: &Pin) -> Result<Self> {
        require(
            pin.height > 0 && decode(&pin.digest)?.len() == 32,
            Fault::Format,
        )?;
        let approval = Approval {
            signer: actor.id.clone(),
            subject: subject.to_owned(),
            pin: pin.clone(),
        };
        Ok(Self(Signed::issue(
            actor,
            &json(&(SUITE, "approval", addr))?,
            approval,
        )?))
    }

    pub fn subject(&self) -> &str {
        &self.0.body.subject
    }

    /// Unverified hint. Only use for establishing trust after verification.
    pub fn pin(&self) -> &Pin {
        &self.0.body.pin
    }

    pub fn verify(&self, addr: &Address, epoch: &Epoch, subject: &str) -> Result<Pin> {
        require(self.subject() == subject, Fault::Integrity)?;
        epoch.member(subject)?;
        epoch.member(&self.0.body.signer)?;
        self.verify_anchor(addr, epoch)
    }

    /// An offline backup can predate revocation of the approved device or its
    /// approver. Use the authenticated membership history for this checkpoint.
    pub fn verify_anchor(&self, addr: &Address, epoch: &Epoch) -> Result<Pin> {
        epoch.check_address(addr)?;
        let signer = epoch.historical_member(&self.0.body.signer)?;
        epoch.historical_member(self.subject())?;
        self.0.verify(signer, &json(&(SUITE, "approval", addr))?)?;
        require(
            self.pin().height > 0 && decode(&self.pin().digest)?.len() == 32,
            Fault::Format,
        )?;
        Ok(self.pin().clone())
    }
}
