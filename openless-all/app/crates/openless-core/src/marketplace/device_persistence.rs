//! Opt-in encrypted device authorization recovery. Nothing secret crosses host IPC.
use super::*;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;
pub(crate) const PENDING_ACCOUNT: &str = "github.device_flow";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFlow {
    version: u32,
    client_id: String,
    device_endpoint: String,
    token_endpoint: String,
    user_endpoint: String,
    flow_id: String,
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_at_ms: i64,
    interval: u64,
    pending_token: Option<String>,
}
impl Drop for StoredFlow {
    fn drop(&mut self) {
        self.device_code.zeroize();
        if let Some(t) = &mut self.pending_token {
            t.zeroize();
        }
    }
}
impl MarketplaceService {
    fn pending_flow_key() -> Result<CredentialKey, BackendError> {
        CredentialKey::new(CredentialNamespace::Application, None, PENDING_ACCOUNT)
    }
    pub(super) async fn persist_device_flow(&self) -> Result<(), BackendError> {
        let _persist = self.device_persist_gate.lock().await;
        self.persist_device_flow_locked().await
    }
    pub(super) async fn persist_device_flow_locked(&self) -> Result<(), BackendError> {
        if !self.credential_store.supports_device_flow_persistence() {
            return Ok(());
        }
        let stored = self
            .device_flows
            .lock()
            .await
            .active
            .as_ref()
            .map(|a| StoredFlow {
                version: 1,
                client_id: self.config.github_client_id.clone(),
                device_endpoint: self.config.github_device_code_url.to_string(),
                token_endpoint: self.config.github_access_token_url.to_string(),
                user_endpoint: self.config.github_user_url.to_string(),
                flow_id: a.flow_id.clone(),
                device_code: a.device_code.0.clone(),
                user_code: a.public.user_code.clone(),
                verification_uri: a.public.verification_uri.clone(),
                expires_at_ms: a.expires_at_ms,
                interval: a.interval.as_secs(),
                pending_token: a
                    .pending_token
                    .as_ref()
                    .map(|t| t.expose_secret().to_owned()),
            });
        let key = Self::pending_flow_key()?;
        if let Some(stored) = stored {
            let bytes = serde_json::to_string(&stored).map_err(|_| {
                BackendError::new(BackendErrorCode::Persistence, "oauth_session_encode_failed")
            })?;
            self.credential_store
                .write(key, SecretValue::new(bytes))
                .await
        } else {
            self.credential_store.remove(key).await
        }
    }
    pub(super) async fn restore_device_flow(
        &self,
    ) -> Result<Option<OAuthDeviceFlow>, BackendError> {
        let _persist = self.device_persist_gate.lock().await;
        if !self.credential_store.supports_device_flow_persistence() {
            return Ok(None);
        }
        let now = chrono::Utc::now().timestamp_millis();
        {
            let mut flows = self.device_flows.lock().await;
            if let Some(a) = flows.active.as_ref() {
                if a.expires_at_ms > now && a.expires_at > Instant::now() {
                    let mut public = a.public.clone();
                    public.interval_secs = a.interval.as_secs();
                    public.expires_in_secs = ((a.expires_at_ms - now) as u64).div_ceil(1000);
                    return Ok(Some(public));
                }
                flows.cancel(None);
            }
        }
        let Some(bytes) = self
            .credential_store
            .read(Self::pending_flow_key()?)
            .await?
        else {
            return Ok(None);
        };
        let record = serde_json::from_str::<StoredFlow>(bytes.expose_secret());
        let valid = record.as_ref().is_ok_and(|r| {
            r.version == 1
                && r.client_id == self.config.github_client_id
                && r.device_endpoint == self.config.github_device_code_url.as_str()
                && r.token_endpoint == self.config.github_access_token_url.as_str()
                && r.user_endpoint == self.config.github_user_url.as_str()
                && r.expires_at_ms > now
                && r.expires_at_ms - now <= 1800_000
                && (1..=300).contains(&r.interval)
                && !r.device_code.is_empty()
                && r.device_code.len() <= 4096
                && !r.flow_id.is_empty()
                && r.flow_id.len() <= 128
                && !r.user_code.is_empty()
                && r.user_code.len() <= 128
                && r.verification_uri == "https://github.com/login/device"
                && r.pending_token
                    .as_ref()
                    .is_none_or(|t| !t.is_empty() && t.len() <= 65536)
        });
        if !valid {
            self.credential_store
                .remove(Self::pending_flow_key()?)
                .await?;
            return Ok(None);
        }
        let mut r = record.unwrap();
        // If the process died after committing the account but before deleting
        // its pending record, retain the real account and discard this ticket.
        if !self.auth_tombstoned.load(Ordering::Acquire)
            && self
                .credential_store
                .read(Self::token_key()?)
                .await?
                .is_some()
        {
            self.credential_store
                .remove(Self::pending_flow_key()?)
                .await?;
            return Ok(None);
        }
        let remaining = ((r.expires_at_ms - now) as u64).div_ceil(1000);
        let public = OAuthDeviceFlow {
            flow_id: r.flow_id.clone(),
            user_code: r.user_code.clone(),
            verification_uri: r.verification_uri.clone(),
            expires_in_secs: remaining,
            interval_secs: r.interval,
        };
        let mut flows = self.device_flows.lock().await;
        let generation = flows.begin_start();
        flows.activate(
            generation,
            r.flow_id.clone(),
            SecretDeviceCode(std::mem::take(&mut r.device_code)),
            Instant::now() + Duration::from_millis((r.expires_at_ms - now) as u64),
            Duration::from_secs(r.interval),
            public.clone(),
            r.expires_at_ms,
        )?;
        let a = flows.active.as_mut().unwrap();
        // On cold start conservatively wait a complete interval; never hammer GitHub.
        a.last_poll_at = Some(Instant::now());
        a.pending_token = r.pending_token.take().map(SecretValue::new);
        Ok(Some(public))
    }
}
