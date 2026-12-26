//! Phone-initiated remote IME. Hosts keep each identity's PKCS#8 in secure
//! storage, share one protocol across listeners and dispatch only received frames.
//! QR JSON contains a bearer secret. Never log it or accept a replacement server
//! key from service discovery. Timestamps are Unix seconds, keys are lowercase hex.
mod store;
mod transport;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    net::IpAddr,
    time::{SystemTime, UNIX_EPOCH},
};
pub use store::{PairedDevice, PairingStore};
pub use transport::{Identity, Phone, RemoteInputProtocol, Session};

pub const MDNS_SERVICE: &str = "_openless-remote._tcp.local.";
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn check_device(id: &str, name: &str) -> Result<()> {
    for value in [id, name] {
        ensure!(
            !value.trim().is_empty() && value.len() <= 128 && !value.contains(char::is_control),
            "invalid device metadata"
        );
    }
    Ok(())
}
fn usable(ip: &IpAddr) -> bool {
    let ip = ip.to_canonical();
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !matches!(ip,IpAddr::V4(v) if v.is_broadcast())
}

#[derive(Serialize, Deserialize)]
pub struct PairingPayload {
    pub version: u8,
    pub device_id: String,
    pub device_name: String,
    pub port: u16,
    pub ips: Vec<IpAddr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface_fingerprint: Option<String>,
    pub mdns_service: String,
    /// DER SubjectPublicKeyInfo for the TLS raw public key (RFC 7250).
    pub server_public_key: String,
    pub token: String,
    pub expires_at: u64,
}
impl PairingPayload {
    fn validate(&self) -> Result<()> {
        check_device(&self.device_id, &self.device_name)?;
        ensure!(
            self.version == 1 && self.mdns_service == MDNS_SERVICE && self.port != 0,
            "invalid service"
        );
        ensure!(
            !self.ips.is_empty() && self.ips.iter().all(usable),
            "invalid LAN addresses"
        );
        ensure!(
            self.expires_at > now()?
                && self.token.len() == 64
                && self.token.bytes().all(|b| b.is_ascii_hexdigit()),
            "expired or malformed token"
        );
        let key = hex::decode(&self.server_public_key)?;
        ensure!(
            key.len() == 44
                && key.starts_with(&[0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0]),
            "invalid Ed25519 SPKI"
        );
        Ok(())
    }
    pub fn encode(&self) -> Result<String> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
    pub fn decode(qr: &str) -> Result<Self> {
        let payload: Self = serde_json::from_str(qr)?;
        payload.validate()?;
        Ok(payload)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "text")]
pub enum Frame {
    CommitText(String),
    Preedit(String),
    ClipboardSync(String),
    Heartbeat,
}
