//! Official sign-in is an optional composition step. A user-provided directory
//! is constructed directly and never receives an OAuth credential or this port.
mod official;
pub use official::OfficialAuthBrokerClient;

use crate::{webdav::HttpWebDavDirectory, Fault, Result};
use serde::{Deserialize, Serialize};
use std::{future::Future, time::SystemTime};
use zeroize::Zeroizing;

const MAX_RESPONSE: usize = 64 * 1024;
const OFFICIAL_ORIGIN: &str = "https://apic.openless.top";
pub(crate) fn valid_broker_origin(origin: &str) -> bool {
    #[cfg(any(test, feature = "test-loopback"))]
    if crate::webdav::loopback_origin(origin) {
        return true;
    }
    origin == OFFICIAL_ORIGIN
}

/// Sign in using the existing GitHub OAuth flow. Only a broker-issued bearer may
/// be used for subsequent session management and official DAV requests.
pub trait AuthBroker: Send + Sync {
    fn capabilities(&self) -> impl Future<Output = Result<Capabilities>> + Send;
    fn github(
        &self,
        github_access_token: Zeroizing<String>,
        device_label_hash: Option<&str>,
    ) -> impl Future<Output = Result<AuthSession>> + Send;
    fn sessions(
        &self,
        current: &AuthSession,
    ) -> impl Future<Output = Result<Vec<SessionInfo>>> + Send;
    fn revoke(
        &self,
        current: &AuthSession,
        session_id: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn logout(&self, current: &AuthSession) -> impl Future<Output = Result<()>> + Send;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub protocol: String,
    pub dav_base_path: String,
    pub auth_methods: Vec<String>,
    pub github_client_id: String,
    pub max_object_bytes: u64,
    pub token_ttl_seconds: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    #[serde(alias = "session_id")]
    pub session_id: String,
    #[serde(alias = "created_at")]
    pub created_at: Option<i64>,
    #[serde(alias = "device_label_hash")]
    pub device_label_hash: Option<String>,
    #[serde(alias = "expires_at")]
    pub expires_at: i64,
}

/// Session credentials have no Debug or Serialize implementation. Export explicitly only
/// for the operating system's protected credential store.
pub struct AuthSession {
    session_id: String,
    tenant_id: String,
    expires_at: i64,
    token: Zeroizing<String>,
    dav_root_url: String,
}

fn valid_id(value: &str) -> bool {
    (1..=256).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

impl AuthSession {
    /// Validate the exact origin, tenant and expiry before accepting credentials.
    pub fn from_broker_response(bytes: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Grant<'a> {
            #[serde(alias = "session_id")]
            session_id: String,
            tenant_id: String,
            expires_at: i64,
            dav_root_url: String,
            access_token: &'a str,
        }
        if bytes.len() > MAX_RESPONSE {
            return Err(Fault::Limit);
        }
        let grant: Grant<'_> = serde_json::from_slice(bytes).map_err(|_| Fault::Format)?;
        let (origin, tail) = grant
            .dav_root_url
            .split_once("/dav/")
            .ok_or(Fault::Integrity)?;
        if !valid_id(&grant.session_id)
            || !valid_id(&grant.tenant_id)
            || grant.tenant_id.len() > 128
            || !(1..=256).contains(&grant.access_token.len())
            || !grant
                .access_token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._~+/=".contains(&c))
            || !valid_broker_origin(origin)
            || (!tail.is_empty() && tail != format!("{}/", grant.tenant_id))
        {
            return Err(Fault::Integrity);
        }
        let session = Self {
            session_id: grant.session_id,
            tenant_id: grant.tenant_id,
            expires_at: grant.expires_at,
            token: Zeroizing::new(grant.access_token.to_owned()),
            dav_root_url: grant.dav_root_url,
        };
        session.bearer()?;
        Ok(session)
    }

    /// Contains the live bearer in plaintext. Write directly to protected storage, never logs.
    /// Restore with `AuthSession::from_broker_response(export.as_bytes())`.
    pub fn protected_export(&self) -> Result<Zeroizing<String>> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Export<'a> {
            #[serde(rename = "session_id")]
            session_id: &'a str,
            tenant_id: &'a str,
            expires_at: i64,
            dav_root_url: &'a str,
            access_token: &'a str,
        }
        serde_json::to_string(&Export {
            session_id: &self.session_id,
            tenant_id: &self.tenant_id,
            expires_at: self.expires_at,
            dav_root_url: &self.dav_root_url,
            access_token: self.bearer()?,
        })
        .map(Zeroizing::new)
        .map_err(|_| Fault::Format)
    }

    fn origin(&self) -> Result<&str> {
        self.dav_root_url
            .split_once("/dav/")
            .map(|(origin, _)| origin)
            .ok_or(Fault::Integrity)
    }

    fn bearer(&self) -> Result<&str> {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Fault::State)?;
        if self.expires_at <= now.as_secs() as i64 {
            return Err(Fault::State);
        }
        Ok(&self.token)
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn tenant_id(&self) -> &str {
        &self.tenant_id
    }

    pub fn expires_at(&self) -> i64 {
        self.expires_at
    }

    /// Bind the bearer to the broker's own tenant, never a caller-provided URL.
    pub fn directory(&self, vault: &str) -> Result<HttpWebDavDirectory> {
        let base = format!("{}/dav/{}/", self.origin()?, self.tenant_id);
        HttpWebDavDirectory::bearer(&base, vault, self.bearer()?)
    }
}
