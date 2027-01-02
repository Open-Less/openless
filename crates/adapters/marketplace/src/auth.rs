use super::*;
use DeviceAuthorizationStatus as Status;
use MarketplaceAuthError as Error;
use reqwest::header;
use serde::Deserialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const CLIENT_ID: &str = "Ov23liyv3nEucG7oMHNE";
const MAX_BODY: usize = 64 * 1024;

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    flow: Option<Flow>,
    session: Option<MarketplaceSession>,
}
struct Flow {
    code: Zeroizing<String>,
    next: Instant,
    expires: Instant,
    interval: Duration,
}
impl State {
    fn active(&mut self, id: DeviceFlowId) -> Result<&mut Flow, Error> {
        if self.generation != id.0 {
            return Err(Error::InvalidFlow);
        }
        self.flow.as_mut().ok_or(Error::InvalidFlow)
    }
    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.flow = None;
    }
}

fn auth_error(e: MarketplaceError) -> Error {
    match e {
        MarketplaceError::RateLimited { retry_after } => Error::RateLimited { retry_after },
        MarketplaceError::ServiceUnavailable => Error::ServiceUnavailable,
        MarketplaceError::AuthenticationRequired => Error::CredentialUnavailable,
        _ => Error::InvalidResponse,
    }
}
fn valid_token(token: &str) -> bool {
    (1..=4096).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}
fn secret(bytes: ProtectedValue) -> Result<Zeroizing<String>, Error> {
    let token = Zeroizing::new(
        String::from_utf8(bytes.0.into_vec()).map_err(|_| Error::CredentialUnavailable)?,
    );
    if !valid_token(&token) {
        return Err(Error::CredentialUnavailable);
    }
    Ok(token)
}
#[derive(Deserialize)]
struct Challenge {
    verification_uri: String,
    user_code: String,
    device_code: String,
    interval: u64,
    expires_in: u64,
}
#[derive(Deserialize)]
struct Exchange<'a> {
    access_token: Option<&'a str>,
    error: Option<&'a str>,
}

impl Client {
    async fn verify(&self, token: &str) -> Result<MarketplaceAccount, Error> {
        #[derive(Deserialize)]
        struct User {
            id: u64,
            login: String,
        }
        let request = self
            .requests
            .get("https://api.github.com/user")
            .header(header::ACCEPT, "application/vnd.github+json")
            .bearer_auth(token);
        let bytes = self.send(request, MAX_BODY).await.map_err(auth_error)?;
        let user: User = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)?;
        if user.id == 0 || user.login.trim().is_empty() || user.login.chars().any(char::is_control)
        {
            return Err(Error::InvalidResponse);
        }
        Ok(MarketplaceAccount {
            id: MarketplaceAccountId(user.id.to_string()),
            username: user.login,
        })
    }
    pub(super) async fn token(
        &self,
        key: &CredentialRef,
    ) -> Result<Zeroizing<String>, MarketplaceError> {
        if key != &self.credential {
            return Err(MarketplaceError::AuthenticationRequired);
        }
        let value = self
            .vault
            .resolve(key.clone())
            .await
            .map_err(|_| MarketplaceError::AuthenticationRequired)?;
        secret(value).map_err(|_| MarketplaceError::AuthenticationRequired)
    }
    pub(super) async fn rejected(&self, token: &str) {
        let mut state = self.auth.lock().await;
        if self
            .token(&self.credential)
            .await
            .is_ok_and(|t| t.as_str() == token)
        {
            state.session = None;
            let _ = self.vault.remove(self.credential.clone()).await;
        }
    }
    async fn poll(&self, id: DeviceFlowId) -> Result<Status, Error> {
        let _permit = self.poll.lock().await;
        let code = {
            let mut state = self.auth.lock().await;
            let flow = state.active(id)?;
            let now = Instant::now();
            if now >= flow.expires {
                state.invalidate();
                return Ok(Status::Expired);
            }
            if now < flow.next {
                return Ok(Status::Pending {
                    poll_after: flow.next - now,
                });
            }
            flow.next = now + flow.interval;
            flow.code.clone()
        };
        let request = self
            .requests
            .post("https://github.com/login/oauth/access_token")
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", CLIENT_ID),
                ("device_code", code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ]);
        let response = self.send(request, MAX_BODY).await.map_err(auth_error)?;
        let exchange: Exchange =
            serde_json::from_slice(&response).map_err(|_| Error::InvalidResponse)?;
        let mut state = self.auth.lock().await;
        let flow = state.active(id)?;
        if Instant::now() >= flow.expires {
            state.invalidate();
            return Ok(Status::Expired);
        }
        match (exchange.access_token, exchange.error) {
            (None, Some("slow_down" | "authorization_pending")) => {
                if exchange.error == Some("slow_down") {
                    flow.interval += Duration::from_secs(5)
                }
                flow.next = Instant::now() + flow.interval;
                Ok(Status::Pending {
                    poll_after: flow.interval,
                })
            }
            (None, Some("expired_token")) => {
                state.invalidate();
                Ok(Status::Expired)
            }
            (None, Some("access_denied")) => {
                state.invalidate();
                Ok(Status::Denied)
            }
            (Some(token), None) if valid_token(token) => {
                drop(state);
                let account = self.verify(token).await?;
                let mut state = self.auth.lock().await;
                if Instant::now() >= state.active(id)?.expires {
                    state.invalidate();
                    return Ok(Status::Expired);
                }
                let credential = self
                    .vault
                    .store(
                        SecretPurpose::Marketplace,
                        ProtectedInput(token.as_bytes().into()),
                    )
                    .await
                    .map_err(|_| Error::CredentialUnavailable)?;
                state.invalidate();
                if credential != self.credential {
                    return Err(Error::CredentialUnavailable);
                }
                let session = MarketplaceSession {
                    account,
                    credential,
                };
                state.session = Some(session.clone());
                Ok(Status::Authorized(session))
            }
            _ => {
                state.invalidate();
                Err(Error::InvalidResponse)
            }
        }
    }
}
impl MarketplaceAuth for Client {
    fn begin_sign_in(&self) -> BoxFuture<'_, Result<DeviceAuthorization, Error>> {
        Box::pin(async move {
            let generation = {
                let mut state = self.auth.lock().await;
                state.invalidate();
                state.generation
            };
            let request = self
                .requests
                .post("https://github.com/login/device/code")
                .header(header::ACCEPT, "application/json")
                .form(&[("client_id", CLIENT_ID), ("scope", "read:user")]);
            let bytes = self.send(request, MAX_BODY).await.map_err(auth_error)?;
            let c: Challenge =
                serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)?;
            if c.verification_uri != "https://github.com/login/device"
                || !valid_token(&c.device_code)
                || !valid_token(&c.user_code)
                || !(1..=60).contains(&c.interval)
                || !(1..=3600).contains(&c.expires_in)
            {
                return Err(Error::InvalidResponse);
            }
            let now = Instant::now();
            let interval = Duration::from_secs(c.interval);
            let ttl = Duration::from_secs(c.expires_in);
            let wall = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::ServiceUnavailable)?;
            let mut state = self.auth.lock().await;
            if state.generation != generation {
                return Err(Error::InvalidFlow);
            }
            state.flow = Some(Flow {
                code: Zeroizing::new(c.device_code),
                next: now + interval,
                expires: now + ttl,
                interval,
            });
            Ok(DeviceAuthorization {
                flow: DeviceFlowId(generation),
                user_code: c.user_code,
                verification_uri: c.verification_uri,
                expires_at: WallTimestamp((wall + ttl).as_millis() as i64),
                poll_after: interval,
            })
        })
    }
    fn poll_sign_in(&self, id: DeviceFlowId) -> BoxFuture<'_, Result<Status, Error>> {
        Box::pin(self.poll(id))
    }
    fn cancel_sign_in(&self, id: DeviceFlowId) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let mut state = self.auth.lock().await;
            state.active(id)?;
            state.invalidate();
            Ok(())
        })
    }
    fn session(&self) -> BoxFuture<'_, Result<Option<MarketplaceSession>, Error>> {
        Box::pin(async move {
            let generation = {
                let state = self.auth.lock().await;
                if state.session.is_some() {
                    return Ok(state.session.clone());
                }
                state.generation
            };
            let token = match self.vault.resolve(self.credential.clone()).await {
                Ok(v) => secret(v)?,
                Err(CredentialError::Missing) => return Ok(None),
                Err(_) => return Err(Error::CredentialUnavailable),
            };
            let account = match self.verify(&token).await {
                Err(Error::CredentialUnavailable) => {
                    self.rejected(&token).await;
                    return Ok(None);
                }
                result => result?,
            };
            let mut state = self.auth.lock().await;
            if generation == state.generation {
                state.session = Some(MarketplaceSession {
                    account,
                    credential: self.credential.clone(),
                })
            }
            Ok(state.session.clone())
        })
    }
    fn sign_out(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let mut state = self.auth.lock().await;
            state.invalidate();
            state.session = None;
            match self.vault.remove(self.credential.clone()).await {
                Ok(()) | Err(CredentialError::Missing) => Ok(()),
                _ => Err(Error::CredentialUnavailable),
            }
        })
    }
}
