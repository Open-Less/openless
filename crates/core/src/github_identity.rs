//! Shared device-flow login. Only the account owner may clear its credential.
mod avatar;
pub mod login;

pub use crate::credential_accounts::MARKETPLACE_GITHUB_TOKEN_ACCOUNT;
use crate::credentials::{CredentialKey, CredentialNamespace, CredentialStore, SecretValue};
use crate::domains::{MarketplaceAuthStatus, OAuthDeviceFlow, OAuthPollResult};
use crate::{BackendError, BackendErrorCode, PreferencesStore};
use futures_util::future::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[derive(Debug, Clone)]
pub struct GithubIdentityConfig {
    pub github_client_id: String,
    pub github_device_code_url: reqwest::Url,
    pub github_access_token_url: reqwest::Url,
    pub github_user_url: reqwest::Url,
}

impl Default for GithubIdentityConfig {
    fn default() -> Self {
        let parse = |url: &str| reqwest::Url::parse(url).expect("valid GitHub URL");
        let github_client_id = std::env::var("GITHUB_OAUTH_CLIENT_ID")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Ov23liyv3nEucG7oMHNE".into());

        Self {
            github_client_id,
            github_device_code_url: parse("https://github.com/login/device/code"),
            github_access_token_url: parse("https://github.com/login/oauth/access_token"),
            github_user_url: parse("https://api.github.com/user"),
        }
    }
}
#[derive(Clone)]
struct SecretDeviceCode(String);

impl std::fmt::Debug for SecretDeviceCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretDeviceCode([REDACTED])")
    }
}

#[derive(Clone)]
struct ActiveDeviceFlow {
    flow_id: String,
    generation: u64,
    device_code: SecretDeviceCode,
    expires_at: Instant,
    interval: Duration,
    last_poll_at: Option<Instant>,
}

#[derive(Clone)]
struct DevicePollLease {
    flow_id: String,
    generation: u64,
    device_code: SecretDeviceCode,
}

enum PollPermit {
    Ready(DevicePollLease),
    TooSoon,
    Invalid(&'static str),
}

#[derive(Default)]
struct DeviceFlowRegistry {
    generation: u64,
    active: Option<ActiveDeviceFlow>,
}

const OAUTH_FLOW_DENIED: &str = "GitHub authorization was denied";
const OAUTH_FLOW_CANCELLED: &str = "OAuth 登录已取消，请重新发起登录";
const OAUTH_FLOW_EXPIRED: &str = "OAuth 设备码已过期，请重新发起登录";

impl DeviceFlowRegistry {
    fn begin_start(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.active = None;
        self.generation
    }

    fn activate(
        &mut self,
        generation: u64,
        flow_id: String,
        device_code: SecretDeviceCode,
        expires_at: Instant,
        interval: Duration,
    ) -> Result<(), BackendError> {
        if generation != self.generation {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                OAUTH_FLOW_CANCELLED,
            ));
        }
        self.active = Some(ActiveDeviceFlow {
            flow_id,
            generation,
            device_code,
            expires_at,
            interval,
            last_poll_at: None,
        });
        Ok(())
    }

    fn invalidate_generation(&mut self, generation: u64) {
        if self.generation == generation {
            self.generation = self.generation.wrapping_add(1);
            self.active = None;
        }
    }

    fn cancel(&mut self, flow_id: Option<&str>) {
        let matches = match (flow_id, self.active.as_ref()) {
            (Some(expected), Some(active)) => active.flow_id == expected,
            (Some(_), None) => false,
            (None, _) => true,
        };
        if matches {
            self.generation = self.generation.wrapping_add(1);
            self.active = None;
        }
    }

    fn poll_permit(&mut self, flow_id: &str, now: Instant) -> PollPermit {
        let Some(active) = self.active.as_mut() else {
            return PollPermit::Invalid(OAUTH_FLOW_CANCELLED);
        };
        if active.flow_id != flow_id {
            return PollPermit::Invalid(OAUTH_FLOW_CANCELLED);
        }
        if now >= active.expires_at {
            self.generation = self.generation.wrapping_add(1);
            self.active = None;
            return PollPermit::Invalid(OAUTH_FLOW_EXPIRED);
        }
        if active
            .last_poll_at
            .is_some_and(|last| now.saturating_duration_since(last) < active.interval)
        {
            return PollPermit::TooSoon;
        }
        active.last_poll_at = Some(now);
        PollPermit::Ready(DevicePollLease {
            flow_id: active.flow_id.clone(),
            generation: active.generation,
            device_code: active.device_code.clone(),
        })
    }

    fn lease_is_active(&mut self, lease: &DevicePollLease, now: Instant) -> bool {
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        if now >= active.expires_at {
            self.generation = self.generation.wrapping_add(1);
            self.active = None;
            return false;
        }
        active.generation == lease.generation && active.flow_id == lease.flow_id
    }

    fn apply_slow_down(&mut self, lease: &DevicePollLease, now: Instant) -> bool {
        if !self.lease_is_active(lease, now) {
            return false;
        }
        if let Some(active) = self.active.as_mut() {
            active.interval = active.interval.saturating_add(Duration::from_secs(5));
        }
        true
    }

    fn consume(&mut self, lease: &DevicePollLease) {
        debug_assert!(self.active.as_ref().is_some_and(|active| {
            active.flow_id == lease.flow_id && active.generation == lease.generation
        }));
        self.generation = self.generation.wrapping_add(1);
        self.active = None;
    }
}

#[derive(Clone)]
pub(crate) struct GithubIdentity {
    config: GithubIdentityConfig,
    credential_store: Arc<dyn CredentialStore>,
    preferences: Arc<PreferencesStore>,
    auth_tombstoned: Arc<AtomicBool>,
    device_flows: Arc<tokio::sync::Mutex<DeviceFlowRegistry>>,
}
impl GithubIdentity {
    pub(crate) fn new(
        config: GithubIdentityConfig,
        credential_store: Arc<dyn CredentialStore>,
        preferences: Arc<PreferencesStore>,
    ) -> Self {
        Self {
            config,
            credential_store,
            preferences,
            auth_tombstoned: Arc::default(),
            device_flows: Arc::default(),
        }
    }
    pub(crate) async fn send_with_retry<F>(
        &self,
        make: F,
    ) -> Result<reqwest::Response, BackendError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        const MAX_ATTEMPTS: u32 = 10;
        let mut attempt = 0;
        loop {
            attempt += 1;
            match make().send().await {
                Ok(response) => return Ok(response),
                Err(error) if error.is_connect() && attempt < MAX_ATTEMPTS => {
                    let backoff = (150u64 * 2u64.pow((attempt - 1).min(3))).min(900);
                    tokio::time::sleep(Duration::from_millis(backoff)).await;
                }
                Err(_) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "GitHub request failed",
                    ))
                }
            }
        }
    }

    fn token_key() -> Result<CredentialKey, BackendError> {
        CredentialKey::new(
            CredentialNamespace::Marketplace,
            None,
            MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
        )
    }

    pub(crate) fn authentication_required() -> BackendError {
        BackendError::new(
            BackendErrorCode::PermissionDenied,
            "marketplace_auth_required: GitHub sign-in expired or is missing; sign in again",
        )
    }

    pub(crate) async fn read_access_token(&self) -> Result<SecretValue, BackendError> {
        if self.auth_tombstoned.load(Ordering::Acquire) {
            return Err(Self::authentication_required());
        }
        self.credential_store
            .read(Self::token_key()?)
            .await?
            .ok_or_else(Self::authentication_required)
    }

    pub(crate) async fn fetch_github_identity(
        &self,
    ) -> Result<(SecretValue, crate::domains::VerifiedGithubIdentity), BackendError> {
        use futures_util::StreamExt;
        let token = self.read_access_token().await?;
        let response = crate::net::credential_http_for_url(self.config.github_user_url.as_str())
            .get(self.config.github_user_url.clone())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "OpenLess")
            .timeout(Duration::from_secs(15))
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "github_verification_unreachable",
                )
            })?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(Self::authentication_required());
        }
        if !status.is_success() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("github_verification_http_{status}"),
            ));
        }
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "github_verification_read_failed",
                )
            })?;
            if bytes.len().saturating_add(chunk.len()) > 16 * 1024 {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "github_verification_response_too_large",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        #[derive(serde::Deserialize)]
        struct User {
            id: u64,
            login: String,
        }
        let user: User = serde_json::from_slice(&bytes).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Provider,
                "github_verification_malformed_response",
            )
        })?;
        if user.id == 0
            || user.login.trim().is_empty()
            || user.login.len() > 128
            || self.read_access_token().await? != token
        {
            return Err(Self::authentication_required());
        }
        Ok((
            token,
            crate::domains::VerifiedGithubIdentity {
                github_id: user.id,
                login: user.login,
            },
        ))
    }

    async fn verify_github_identity_impl(
        &self,
    ) -> Result<crate::domains::VerifiedGithubIdentity, BackendError> {
        Ok(self.fetch_github_identity().await?.1)
    }

    pub(crate) async fn clear_authentication(&self) -> Result<(), BackendError> {
        self.auth_tombstoned.store(true, Ordering::Release);
        let remove_result = self.credential_store.remove(Self::token_key()?).await;
        let preferences_result = self.preferences.update(|preferences| {
            preferences.marketplace_dev_login.clear();
        });
        remove_result.and(preferences_result)
    }

    async fn start_device_flow_impl(&self) -> Result<OAuthDeviceFlow, BackendError> {
        let generation = self.device_flows.lock().await.begin_start();
        let result = async {
            let response = self
                .send_with_retry(|| {
                    crate::net::credential_http_for_url(self.config.github_device_code_url.as_str())
                        .post(self.config.github_device_code_url.clone())
                        .header("Accept", "application/json")
                        .timeout(Duration::from_secs(15))
                        .form(&[
                            ("client_id", self.config.github_client_id.as_str()),
                            ("scope", "read:user"),
                        ])
                })
                .await?;
            let status = response.status();
            if status.is_redirection() {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "GitHub device flow rejected redirect",
                ));
            }
            if !status.is_success() {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    format!("GitHub device flow HTTP {status}"),
                ));
            }
            let body: serde_json::Value = response.json().await.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "GitHub device flow returned a malformed response",
                )
            })?;
            let required = |name: &str| {
                body[name]
                    .as_str()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Provider,
                            format!("GitHub device flow response is missing {name}"),
                        )
                    })
            };
            let device_code = SecretDeviceCode(required("device_code")?);
            let user_code = required("user_code")?;
            let verification_uri = required("verification_uri")?;
            let verification_url = reqwest::Url::parse(&verification_uri).map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "GitHub device flow returned an invalid verification URI",
                )
            })?;
            if verification_url.scheme() != "https" {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "GitHub device flow requires an HTTPS verification URI",
                ));
            }
            let interval_secs = body["interval"].as_u64().unwrap_or(5);
            let expires_in_secs = body["expires_in"]
                .as_u64()
                .filter(|value| *value > 0)
                .ok_or_else(|| {
                    BackendError::new(
                        BackendErrorCode::Provider,
                        "GitHub device flow returned an invalid expiry",
                    )
                })?;
            if interval_secs == 0 {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    "GitHub device flow returned an invalid poll interval",
                ));
            }
            let flow_id = uuid::Uuid::new_v4().to_string();
            self.device_flows.lock().await.activate(
                generation,
                flow_id.clone(),
                device_code,
                Instant::now() + Duration::from_secs(expires_in_secs),
                Duration::from_secs(interval_secs),
            )?;
            Ok(OAuthDeviceFlow {
                flow_id,
                user_code,
                verification_uri,
                expires_in_secs,
                interval_secs,
            })
        }
        .await;
        if result.is_err() {
            self.device_flows
                .lock()
                .await
                .invalidate_generation(generation);
        }
        result
    }

    async fn poll_device_flow_impl(
        &self,
        flow_id: String,
    ) -> Result<OAuthPollResult, BackendError> {
        let lease = match self
            .device_flows
            .lock()
            .await
            .poll_permit(&flow_id, Instant::now())
        {
            PollPermit::Ready(lease) => lease,
            PollPermit::TooSoon => return Ok(OAuthPollResult::Pending),
            PollPermit::Invalid(message) => {
                return Ok(OAuthPollResult::Error {
                    message: message.into(),
                })
            }
        };
        let token_response = self
            .send_with_retry(|| {
                crate::net::credential_http_for_url(self.config.github_access_token_url.as_str())
                    .post(self.config.github_access_token_url.clone())
                    .header("Accept", "application/json")
                    .timeout(Duration::from_secs(15))
                    .form(&[
                        ("client_id", self.config.github_client_id.as_str()),
                        ("device_code", lease.device_code.0.as_str()),
                        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ])
            })
            .await?;
        let token_status = token_response.status();
        if token_status.is_redirection() {
            self.device_flows.lock().await.cancel(Some(&flow_id));
            return Ok(OAuthPollResult::Error {
                message: "GitHub token exchange rejected redirect".into(),
            });
        }
        if !token_status.is_success() {
            self.device_flows.lock().await.cancel(Some(&flow_id));
            return Ok(OAuthPollResult::Error {
                message: format!("GitHub token exchange HTTP {token_status}"),
            });
        }
        let body: serde_json::Value = match token_response.json().await {
            Ok(body) => body,
            Err(_) => {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                return Ok(OAuthPollResult::Error {
                    message: "GitHub token exchange returned a malformed response".into(),
                });
            }
        };
        if !self
            .device_flows
            .lock()
            .await
            .lease_is_active(&lease, Instant::now())
        {
            return Ok(OAuthPollResult::Error {
                message: OAUTH_FLOW_CANCELLED.into(),
            });
        }

        if let Some(token) = body["access_token"]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let access_token = SecretValue::new(token);
            let user_response = self
                .send_with_retry(|| {
                    crate::net::credential_http_for_url(self.config.github_user_url.as_str())
                        .get(self.config.github_user_url.clone())
                        .header("Accept", "application/vnd.github+json")
                        .timeout(Duration::from_secs(15))
                        .bearer_auth(access_token.expose_secret())
                })
                .await?;
            let user_status = user_response.status();
            if user_status.is_redirection() {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                return Ok(OAuthPollResult::Error {
                    message: "GitHub user verification rejected redirect".into(),
                });
            }
            if !user_status.is_success() {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                return Ok(OAuthPollResult::Error {
                    message: format!("GitHub user verification HTTP {user_status}"),
                });
            }
            let user_body: serde_json::Value = match user_response.json().await {
                Ok(body) => body,
                Err(_) => {
                    self.device_flows.lock().await.cancel(Some(&flow_id));
                    return Ok(OAuthPollResult::Error {
                        message: "GitHub user verification returned a malformed response".into(),
                    });
                }
            };
            let login = user_body["login"]
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let Some(login) = login else {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                return Ok(OAuthPollResult::Error {
                    message: "GitHub user verification returned no login".into(),
                });
            };

            {
                let mut flows = self.device_flows.lock().await;
                if !flows.lease_is_active(&lease, Instant::now()) {
                    return Ok(OAuthPollResult::Error {
                        message: OAUTH_FLOW_CANCELLED.into(),
                    });
                }
            }
            if self
                .credential_store
                .write(Self::token_key()?, access_token)
                .await
                .is_err()
            {
                return Ok(OAuthPollResult::Error {
                    message: "save Marketplace credential failed".into(),
                });
            }
            let mut flows = self.device_flows.lock().await;
            if !flows.lease_is_active(&lease, Instant::now()) {
                return Ok(OAuthPollResult::Error {
                    message: OAUTH_FLOW_CANCELLED.into(),
                });
            }
            self.auth_tombstoned.store(false, Ordering::Release);
            if let Err(err) = self.preferences.update(|preferences| {
                preferences.marketplace_dev_login = login.clone();
            }) {
                log::warn!(
                    "[marketplace] failed to persist developer login: {}",
                    err.message
                );
            }
            flows.consume(&lease);
            return Ok(OAuthPollResult::Authorized { login });
        }

        match body["error"].as_str().unwrap_or("") {
            "authorization_pending" => Ok(OAuthPollResult::Pending),
            "slow_down" => {
                if self
                    .device_flows
                    .lock()
                    .await
                    .apply_slow_down(&lease, Instant::now())
                {
                    Ok(OAuthPollResult::SlowDown)
                } else {
                    Ok(OAuthPollResult::Error {
                        message: OAUTH_FLOW_CANCELLED.into(),
                    })
                }
            }
            "expired_token" => {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                Ok(OAuthPollResult::Error {
                    message: OAUTH_FLOW_EXPIRED.into(),
                })
            }
            "access_denied" => {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                Ok(OAuthPollResult::Error {
                    message: OAUTH_FLOW_DENIED.into(),
                })
            }
            _ => {
                self.device_flows.lock().await.cancel(Some(&flow_id));
                Ok(OAuthPollResult::Error {
                    message: "GitHub token exchange returned a malformed response".into(),
                })
            }
        }
    }
    pub(crate) fn auth_status(
        &self,
    ) -> BoxFuture<'static, Result<MarketplaceAuthStatus, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if this.auth_tombstoned.load(Ordering::Acquire) {
                return Ok(MarketplaceAuthStatus { signed_in: false });
            }
            let signed_in = this
                .credential_store
                .read(Self::token_key()?)
                .await?
                .is_some();
            Ok(MarketplaceAuthStatus { signed_in })
        })
    }

    pub(crate) fn start_device_flow(
        &self,
    ) -> BoxFuture<'static, Result<OAuthDeviceFlow, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.start_device_flow_impl().await })
    }

    pub(crate) fn poll_device_flow(
        &self,
        flow_id: String,
    ) -> BoxFuture<'static, Result<OAuthPollResult, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.poll_device_flow_impl(flow_id).await })
    }

    pub(crate) fn cancel_device_flow(
        &self,
        flow_id: Option<String>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            this.device_flows.lock().await.cancel(flow_id.as_deref());
            Ok(())
        })
    }

    pub(crate) fn logout(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.clear_authentication().await })
    }

    pub(crate) fn verify_github_identity(
        &self,
    ) -> BoxFuture<'static, Result<crate::domains::VerifiedGithubIdentity, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.verify_github_identity_impl().await })
    }
}
