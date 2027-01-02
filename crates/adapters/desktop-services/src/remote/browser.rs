//! Only a successful PIN exchange upgrades an opaque browser cookie to a credential.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hyper::{HeaderMap, header};
use openless_credentials_contract::{CredentialError, ItemKey, ProtectedValue};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::OffsetDateTime;
use zeroize::Zeroizing;

const COOKIE: &str = "__Host-ol_remote_device";
const LIFETIME: i64 = 30 * 24 * 60 * 60;
const CAP: usize = 32;

#[derive(Clone, Copy)]
pub(super) struct Browser {
    digest: [u8; 32],
    expires: i64,
}

impl Browser {
    fn new(value: &str, expires: i64) -> Self {
        Self {
            digest: Sha256::digest(value.as_bytes()).into(),
            expires,
        }
    }

    pub fn id(self) -> DeviceId {
        DeviceId(u64::from_be_bytes(self.digest[..8].try_into().unwrap()))
    }

    pub fn device(self) -> RemoteDevice {
        RemoteDevice {
            id: self.id(),
            name: "Web".into(),
        }
    }

    pub fn valid(&self) -> bool {
        self.expires > OffsetDateTime::now_utc().unix_timestamp()
    }

    pub fn trusted(&self, saved: &[Self]) -> bool {
        saved
            .iter()
            .any(|entry| entry.valid() && bool::from(entry.digest.ct_eq(&self.digest)))
    }

    pub fn handshake(headers: &HeaderMap, saved: &[Self]) -> (Self, Option<header::HeaderValue>) {
        let mut values = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|h| h.to_str().ok())
            .flat_map(|line| line.split(';'))
            .filter_map(|s| s.trim().split_once('='))
            .filter_map(|(k, v)| (k == COOKIE).then_some(v));
        let expires = OffsetDateTime::now_utc().unix_timestamp() + LIFETIME;
        if let Some(value) = values.next()
            && values.next().is_none()
            && value.len() == 64
        {
            let browser = Self::new(value, expires);
            if browser.trusted(saved) {
                return (browser, None);
            }
        }
        // Never adopt a client-selected value as a new credential.
        let random: [u8; 32] = rand::random();
        let token = Zeroizing::new(format!("{:x}", Sha256::digest(random)));
        let mut cookie = header::HeaderValue::from_str(&format!(
            "{COOKIE}={}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={LIFETIME}",
            token.as_str()
        ))
        .unwrap();
        cookie.set_sensitive(true);
        (Self::new(&token, expires), Some(cookie))
    }

    pub fn remember(self, saved: &mut Vec<Self>) {
        saved.retain(|entry| entry.valid() && entry.id() != self.id());
        saved.insert(0, self);
        saved.truncate(CAP);
    }

    fn key(namespace: &str) -> ItemKey {
        ItemKey {
            namespace: namespace.into(),
            account: "remote-browsers-v1".into(),
        }
    }

    pub async fn load((items, namespace): &Identity) -> Result<Vec<Self>, RemoteError> {
        let bytes = match items.read(Self::key(namespace)).await {
            Ok(bytes) => bytes,
            Err(CredentialError::Missing) => return Ok(vec![]),
            Err(_) => return Err(AuthenticationUnavailable),
        };
        let entries: Vec<(String, i64)> =
            serde_json::from_slice(&bytes.0).map_err(|_| AuthenticationUnavailable)?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        entries
            .into_iter()
            .filter(|(_, expires)| *expires > now && *expires <= now + LIFETIME)
            .take(CAP)
            .map(|(encoded, expires)| {
                let digest = STANDARD
                    .decode(encoded)
                    .map_err(|_| AuthenticationUnavailable)?
                    .try_into()
                    .map_err(|_| AuthenticationUnavailable)?;
                Ok(Self { digest, expires })
            })
            .collect()
    }

    pub async fn save((items, namespace): &Identity, saved: Vec<Self>) -> Result<(), RemoteError> {
        let entries: Vec<_> = saved
            .iter()
            .map(|b| (STANDARD.encode(b.digest), b.expires))
            .collect();
        let data = serde_json::to_vec(&entries).map_err(|_| AuthenticationUnavailable)?;
        items
            .write(
                Self::key(namespace),
                ProtectedValue(data.into_boxed_slice()),
            )
            .await
            .map_err(|_| AuthenticationUnavailable)
    }
}
