//! Only the official broker can choose the GitHub client ID. GitHub device
//! tokens are exchanged immediately and never become DAV or Marketplace keys.
use super::*;
use engine::{AuthBroker, OfficialAuthBrokerClient};
use reqwest::{Client, Request};
use serde::Deserialize;

pub(super) trait Provider: Send + Sync {
    fn app_id(&self) -> BoxFuture<'_, Result<String, SyncError>>;
    fn request(&self, request: Request) -> BoxFuture<'_, Result<Zeroizing<Vec<u8>>, SyncError>>;
    fn exchange(&self, token: Zeroizing<String>) -> BoxFuture<'_, Result<AuthSession, SyncError>>;
    fn logout(&self, session: AuthSession) -> BoxFuture<'_, Result<(), SyncError>>;
}
pub(super) struct Official {
    github: Client,
    broker: OfficialAuthBrokerClient,
}
impl Official {
    pub(super) fn new() -> Result<Self, SyncError> {
        let github = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| SyncError::Offline)?;
        Ok(Self {
            github,
            broker: OfficialAuthBrokerClient::new().map_err(error)?,
        })
    }
}
impl Provider for Official {
    fn app_id(&self) -> BoxFuture<'_, Result<String, SyncError>> {
        Box::pin(async {
            Ok(self
                .broker
                .capabilities()
                .await
                .map_err(error)?
                .github_client_id)
        })
    }
    fn request(&self, request: Request) -> BoxFuture<'_, Result<Zeroizing<Vec<u8>>, SyncError>> {
        Box::pin(async move {
            let mut response = self
                .github
                .execute(request)
                .await
                .map_err(|_| SyncError::Offline)?;
            if !response.status().is_success() {
                return Err(error(engine::Fault::Status(response.status().as_u16())));
            }
            let mut data = Zeroizing::new(Vec::new());
            while let Some(chunk) = response.chunk().await.map_err(|_| SyncError::Offline)? {
                if chunk.len() > 64 * 1024 - data.len() {
                    return Err(SyncError::Limit);
                }
                data.extend(chunk);
            }
            Ok(data)
        })
    }
    fn exchange(&self, token: Zeroizing<String>) -> BoxFuture<'_, Result<AuthSession, SyncError>> {
        Box::pin(async move { self.broker.github(token, None).await.map_err(error) })
    }
    fn logout(&self, session: AuthSession) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move { self.broker.logout(&session).await.map_err(error) })
    }
}

fn request(builder: reqwest::RequestBuilder) -> Result<Request, SyncError> {
    builder
        .header("Accept", "application/json")
        .header("User-Agent", "OpenLess")
        .header("Cache-Control", "no-store")
        .build()
        .map_err(|_| SyncError::InvalidData)
}

#[derive(Deserialize)]
struct Code<'a> {
    verification_uri: &'a str,
    device_code: &'a str,
    user_code: &'a str,
    expires_in: u64,
    interval: Option<u64>,
}
#[derive(Deserialize)]
struct Token<'a> {
    access_token: Option<&'a str>,
    error: Option<&'a str>,
    interval: Option<u64>,
}
#[derive(Deserialize)]
struct User {
    login: String,
}

impl Login {
    pub(super) async fn begin(&self) -> Result<SyncSignInStatus, SyncError> {
        let _guard = self.busy.try_lock().map_err(|_| SyncError::Busy)?;
        self.discard(None).await?;
        let client = self.service.app_id().await?;
        if !(1..=256).contains(&client.len())
            || !client
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(SyncError::Integrity);
        }
        let call = request(
            self.requests
                .post("https://github.com/login/device/code")
                .form(&[("client_id", client.as_str()), ("scope", "read:user")]),
        )?;
        let bytes = self.service.request(call).await?;
        let code: Code = serde_json::from_slice(&bytes).map_err(|_| SyncError::InvalidData)?;
        if code.verification_uri != "https://github.com/login/device"
            || !(1..=64).contains(&code.user_code.len())
            || !code
                .user_code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !(1..=1024).contains(&code.device_code.len())
            || !(1..=1800).contains(&code.expires_in)
        {
            return Err(SyncError::Integrity);
        }
        let interval = Duration::from_secs(code.interval.unwrap_or(5).clamp(1, code.expires_in));
        let started = Instant::now();
        let flow = SyncFlowId(uuid::Uuid::new_v4().as_u128() as u64);
        let mut expires_at = details::now()?;
        expires_at.0 += code.expires_in as i64 * 1000;
        *self.flow.lock().await = Some(Challenge {
            id: flow,
            client,
            code: Zeroizing::new(code.device_code.to_owned()),
            next: started + interval,
            interval,
            expires: started + Duration::from_secs(code.expires_in),
            staged: None,
        });
        Ok(SyncSignInStatus::Verification(SyncAuthorization {
            flow,
            user_code: code.user_code.to_owned(),
            verification_uri: code.verification_uri.to_owned(),
            expires_at,
            poll_after: interval,
        }))
    }

    async fn active(&self, id: SyncFlowId) -> Result<(), SyncError> {
        if self
            .flow
            .lock()
            .await
            .as_ref()
            .is_some_and(|f| f.id == id && f.expires > Instant::now())
        {
            Ok(())
        } else {
            Err(SyncError::Cancelled)
        }
    }
    pub(super) async fn poll(&self, id: SyncFlowId) -> Result<SyncSignInStatus, SyncError> {
        use SyncSignInStatus::*;
        let _guard = self.busy.try_lock().map_err(|_| SyncError::Busy)?;
        let request_data = {
            let mut guard = self.flow.lock().await;
            let flow = guard
                .as_mut()
                .filter(|f| f.id == id)
                .ok_or(SyncError::Cancelled)?;
            let now = Instant::now();
            if now >= flow.expires {
                guard.take();
                return Ok(Expired);
            }
            if let Some(ticket) = &flow.staged {
                return Ok(Authorized(ticket.user.clone()));
            }
            if now < flow.next {
                return Ok(Pending {
                    poll_after: flow.next - now,
                });
            }
            flow.next = now + flow.interval;
            request(
                self.requests
                    .post("https://github.com/login/oauth/access_token")
                    .form(&[
                        ("client_id", flow.client.as_str()),
                        ("device_code", flow.code.as_str()),
                        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ]),
            )?
        };
        let bytes = self.service.request(request_data).await?;
        let response: Token = serde_json::from_slice(&bytes).map_err(|_| SyncError::InvalidData)?;
        if let Some(code) = response.error {
            let mut guard = self.flow.lock().await;
            let flow = guard
                .as_mut()
                .filter(|f| f.id == id)
                .ok_or(SyncError::Cancelled)?;
            match code {
                "authorization_pending" | "slow_down" => {
                    if code == "slow_down" {
                        let retry = flow.interval.as_secs() + 5;
                        flow.interval = Duration::from_secs(
                            response.interval.unwrap_or(retry).max(retry).min(1800),
                        );
                    }
                    flow.next = Instant::now() + flow.interval;
                    return Ok(Pending {
                        poll_after: flow.interval,
                    });
                }
                "expired_token" => {
                    guard.take();
                    return Ok(Expired);
                }
                "access_denied" => {
                    guard.take();
                    return Ok(Denied);
                }
                _ => {
                    guard.take();
                    return Err(SyncError::Authentication);
                }
            }
        }
        let token = response
            .access_token
            .filter(|s| (1..=4096).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or(SyncError::Authentication)?;
        self.active(id).await?;
        let user = request(
            self.requests
                .get("https://api.github.com/user")
                .bearer_auth(token),
        )?;
        let profile = self.service.request(user).await?;
        let user: User = serde_json::from_slice(&profile).map_err(|_| SyncError::InvalidData)?;
        if user.login.is_empty()
            || user.login.len() > 39
            || !user
                .login
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(SyncError::Integrity);
        }
        self.active(id).await?;
        let session = self.service.exchange(Zeroizing::new(token.into())).await?;
        let account = SyncAccount {
            username: user.login,
        };
        let mut guard = self.flow.lock().await;
        let Some(flow) = guard
            .as_mut()
            .filter(|f| f.id == id && f.expires > Instant::now())
        else {
            drop(guard);
            let _ = self.service.logout(session).await;
            return Err(SyncError::Cancelled);
        };
        flow.staged = Some(Ticket {
            session,
            user: account.clone(),
        });
        Ok(Authorized(account))
    }
}
