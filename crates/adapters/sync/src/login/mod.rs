use super::*;
use engine::auth::AuthSession;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
mod github;

struct Challenge {
    id: SyncFlowId,
    client: String,
    code: Zeroizing<String>,
    interval: Duration,
    next: Instant,
    expires: Instant,
    staged: Option<Ticket>,
}
struct Ticket {
    session: AuthSession,
    user: SyncAccount,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored<'a> {
    #[serde(rename = "session_id", alias = "sessionId")]
    session_id: &'a str,
    tenant_id: &'a str,
    expires_at: i64,
    access_token: &'a str,
    dav_root_url: &'a str,
    username: Option<&'a str>,
}
impl Ticket {
    fn encode(&self) -> Result<ProtectedInput, SyncError> {
        let raw = self.session.protected_export().map_err(error)?;
        let mut grant: Stored = serde_json::from_str(&raw).map_err(|_| SyncError::Integrity)?;
        grant.username = Some(&self.user.username);
        let bytes = serde_json::to_vec(&grant).map_err(|_| SyncError::InvalidData)?;
        Ok(ProtectedInput(bytes.into()))
    }
    fn read(raw: &[u8]) -> Result<Self, SyncError> {
        let session =
            AuthSession::from_broker_response(raw).map_err(|_| SyncError::Authentication)?;
        let grant: Stored = serde_json::from_slice(raw).map_err(|_| SyncError::Integrity)?;
        let username = grant.username.unwrap_or_default().to_owned();
        Ok(Self {
            session,
            user: SyncAccount { username },
        })
    }
}

pub(super) struct Login {
    credentials: Arc<dyn CredentialVault>,
    account: CredentialRef,
    service: Arc<dyn github::Provider>,
    requests: reqwest::Client,
    flow: Mutex<Option<Challenge>>,
    busy: Mutex<()>,
}
impl Login {
    pub(super) fn new(
        credentials: Arc<dyn CredentialVault>,
        account: CredentialRef,
    ) -> Result<Self, SyncError> {
        Self::with_provider(credentials, account, Arc::new(github::Official::new()?))
    }
    fn with_provider(
        credentials: Arc<dyn CredentialVault>,
        account: CredentialRef,
        service: Arc<dyn github::Provider>,
    ) -> Result<Self, SyncError> {
        let requests = reqwest::Client::builder()
            .build()
            .map_err(|_| SyncError::Offline)?;
        Ok(Self {
            credentials,
            account,
            service,
            requests,
            flow: Mutex::default(),
            busy: Mutex::default(),
        })
    }
    async fn raw(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SyncError> {
        match self.credentials.resolve(self.account.clone()).await {
            Ok(value) => Ok(Some(Zeroizing::new(value.0.into_vec()))),
            Err(CredentialError::Missing) => Ok(None),
            Err(_) => Err(SyncError::Storage),
        }
    }
    pub(super) async fn account(&self) -> Result<Option<SyncAccount>, SyncError> {
        let Some(raw) = self.raw().await? else {
            return Ok(None);
        };
        match Ticket::read(&raw) {
            Ok(ticket) => Ok(Some(ticket.user)),
            Err(SyncError::Authentication) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub(super) async fn session(&self) -> Result<AuthSession, SyncError> {
        let raw = self.raw().await?.ok_or(SyncError::Authentication)?;
        Ok(Ticket::read(&raw)?.session)
    }
    async fn discard(&self, id: Option<SyncFlowId>) -> Result<(), SyncError> {
        let stale = self
            .flow
            .lock()
            .await
            .take_if(|f| id.is_none_or(|id| id == f.id));
        if stale.is_none() && id.is_some() {
            return Err(SyncError::Cancelled);
        }
        if let Some(ticket) = stale.and_then(|flow| flow.staged) {
            self.service.logout(ticket.session).await?;
        }
        Ok(())
    }
    pub(super) async fn act(&self, action: SyncSignIn) -> Result<SyncSignInStatus, SyncError> {
        match action {
            SyncSignIn::Begin => self.begin().await,
            SyncSignIn::Poll(id) => self.poll(id).await,
            SyncSignIn::Cancel(id) => {
                self.discard(Some(id)).await?;
                Ok(SyncSignInStatus::Cancelled)
            }
            SyncSignIn::SignOut => {
                self.disconnect(true).await?;
                Ok(SyncSignInStatus::SignedOut)
            }
        }
    }

    // A completed poll alone has no authority to change a keychain item.
    pub(super) async fn confirm(
        &self,
        id: SyncFlowId,
        owner: Option<String>,
    ) -> Result<(), SyncError> {
        let mut guard = self.flow.lock().await;
        let active = guard
            .as_ref()
            .filter(|p| p.id == id && p.expires > Instant::now())
            .ok_or(SyncError::Cancelled)?;
        let ticket = active.staged.as_ref().ok_or(SyncError::Conflict)?;
        if owner.is_some_and(|v| v != format!("official/{}", ticket.session.tenant_id())) {
            return Err(SyncError::Authentication);
        }
        if let Some(raw) = self.raw().await? {
            let prior: Stored = serde_json::from_slice(&raw).map_err(|_| SyncError::Conflict)?;
            if prior.tenant_id != ticket.session.tenant_id() {
                return Err(SyncError::Conflict);
            }
        }
        let key = self
            .credentials
            .store(SecretPurpose::SyncAccount, ticket.encode()?)
            .await
            .map_err(|_| SyncError::Storage)?;
        if key != self.account {
            return Err(SyncError::Storage);
        }
        guard.take();
        Ok(())
    }
    pub(super) async fn disconnect(&self, logout: bool) -> Result<(), SyncError> {
        let _guard = self.busy.lock().await;
        let discarded = self.discard(None).await;
        let session = {
            let _serialized = self.flow.lock().await;
            let Some(raw) = self.raw().await? else {
                return Ok(());
            };
            let session = Ticket::read(&raw).ok().map(|ticket| ticket.session);
            if logout && session.is_none() && serde_json::from_slice::<Stored>(&raw).is_err() {
                // Never treat a user-entered WebDAV account as an OAuth session.
                return Err(SyncError::Conflict);
            }
            match self.credentials.remove(self.account.clone()).await {
                Ok(()) | Err(CredentialError::Missing) => (),
                _ => return Err(SyncError::Storage),
            }
            session
        };
        if logout && let Some(session) = session {
            self.service.logout(session).await?;
        }
        discarded
    }
}

#[cfg(test)]
mod tests;
