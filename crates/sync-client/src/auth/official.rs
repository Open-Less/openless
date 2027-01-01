use super::{valid_id, AuthBroker, AuthSession, Capabilities, SessionInfo, MAX_RESPONSE};
use crate::{Fault, Result};
use reqwest::{header, redirect, Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use zeroize::Zeroizing;

/// Dedicated transport with a fixed HTTPS destination. No configurable origin,
/// cookies, redirects, or implicit authorization shared with WebDAV.
pub struct OfficialAuthBrokerClient {
    client: Client,
    origin: String,
}

impl OfficialAuthBrokerClient {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Self::builder()
                .https_only(true)
                .build()
                .map_err(|_| Fault::Offline)?,
            origin: super::OFFICIAL_ORIGIN.into(),
        })
    }

    fn builder() -> reqwest::ClientBuilder {
        Client::builder()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
    }

    /// Test fixtures only. Supply a bare HTTP origin, e.g. http://127.0.0.1:8790.
    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_loopback_origin(origin: &str) -> Result<Self> {
        let origin = origin.strip_suffix('/').unwrap_or(origin);
        if !crate::webdav::loopback_origin(origin) {
            return Err(Fault::Format);
        }
        Ok(Self {
            client: Self::builder()
                .no_proxy()
                .build()
                .map_err(|_| Fault::Offline)?,
            origin: origin.into(),
        })
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}/auth/sync/{path}", self.origin)
    }

    fn session_bearer<'a>(&self, session: &'a AuthSession) -> Result<&'a str> {
        if session.origin()? != self.origin {
            return Err(Fault::Integrity);
        }
        session.bearer()
    }

    async fn send(request: RequestBuilder) -> Result<Zeroizing<Vec<u8>>> {
        let mut response = request
            .header(header::ACCEPT, "application/json")
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .map_err(|_| Fault::Offline)?;
        if !matches!(
            response.status(),
            StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT
        ) {
            return Err(Fault::Status(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_RESPONSE as u64)
        {
            return Err(Fault::Limit);
        }
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| Fault::Offline)? {
            if chunk.len() > MAX_RESPONSE - bytes.len() {
                return Err(Fault::Limit);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

impl AuthBroker for OfficialAuthBrokerClient {
    async fn capabilities(&self) -> Result<Capabilities> {
        let bytes = Self::send(self.client.get(self.endpoint("capabilities"))).await?;
        let caps: Capabilities = serde_json::from_slice(&bytes).map_err(|_| Fault::Format)?;
        if caps.protocol != "openless-webdav-e2ee-v1"
            || caps.dav_base_path != "/dav/"
            || caps.max_object_bytes == 0
            || caps.token_ttl_seconds == 0
            || caps.github_client_id.is_empty()
            || !caps
                .auth_methods
                .iter()
                .any(|method| matches!(method.as_str(), "github_token" | "github"))
        {
            return Err(Fault::Format);
        }
        Ok(caps)
    }

    async fn github(
        &self,
        github_access_token: Zeroizing<String>,
        device_label_hash: Option<&str>,
    ) -> Result<AuthSession> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Login<'a> {
            github_access_token: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            device_label_hash: Option<&'a str>,
        }
        if !(1..=4096).contains(&github_access_token.len())
            || !github_access_token.bytes().all(|c| c.is_ascii_graphic())
            || device_label_hash.is_some_and(|s| !valid_id(s))
        {
            return Err(Fault::Format);
        }
        let request = self.client.post(self.endpoint("github")).json(&Login {
            github_access_token: &github_access_token,
            device_label_hash,
        });
        let bytes = Self::send(request).await?;
        let session = AuthSession::from_broker_response(&bytes)?;
        if session.origin()? != self.origin
            || session.token.as_str() == github_access_token.as_str()
        {
            return Err(Fault::Integrity);
        }
        Ok(session)
    }

    async fn sessions(&self, current: &AuthSession) -> Result<Vec<SessionInfo>> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum List {
            Bare(Vec<SessionInfo>),
            Wrapped { sessions: Vec<SessionInfo> },
        }
        let request = self
            .client
            .get(self.endpoint("sessions"))
            .bearer_auth(self.session_bearer(current)?);
        let bytes = Self::send(request).await?;
        let sessions = match serde_json::from_slice(&bytes).map_err(|_| Fault::Format)? {
            List::Bare(sessions) | List::Wrapped { sessions } => sessions,
        };
        if sessions.iter().any(|s| !valid_id(&s.session_id)) {
            return Err(Fault::Format);
        }
        Ok(sessions)
    }

    async fn revoke(&self, current: &AuthSession, session_id: &str) -> Result<()> {
        if !valid_id(session_id) {
            return Err(Fault::Format);
        }
        let request = self
            .client
            .delete(self.endpoint(&format!("sessions/{session_id}")))
            .bearer_auth(self.session_bearer(current)?);
        Self::send(request).await?;
        Ok(())
    }

    async fn logout(&self, current: &AuthSession) -> Result<()> {
        let request = self
            .client
            .delete(self.endpoint("session"))
            .bearer_auth(self.session_bearer(current)?);
        Self::send(request).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
