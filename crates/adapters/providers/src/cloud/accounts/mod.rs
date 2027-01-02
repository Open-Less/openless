//! Credentials granted to this OpenLess installation. Both account presets use the
//! public Responses endpoint and authorize each channel independently.
mod browser;
mod issuer;
mod legacy;
mod store;

use super::*;
use openless_credentials_contract::{CredentialRef, SecureItems};
use openless_values::ChannelId;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, OnceCell};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const RESOURCE: &str = "https://api.openai.com/v1";
const ISSUER: &str = "https://auth.openai.com";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct Tokens {
    access: String,
    refresh: String,
    expires_at: u64,
}

#[derive(Serialize, Deserialize)]
struct Registration {
    subject: String,
    client_id: String,
    email: String,
    tokens: Option<Tokens>,
}

#[derive(Default)]
struct Channel {
    epoch: u64,
    pending: Option<(browser::Pending, CredentialRef)>,
    // A newer callback can complete while the editor is still cancelling it.
    // Only the owner of a returned handle may publish or discard that draft.
    drafts: HashMap<CredentialRef, Registration>,
}

pub(super) struct Accounts {
    client: Client,
    issuer: String,
    resource: String,
    identity: String,
    items: Arc<dyn SecureItems>,
    host: OnceCell<String>,
    channels: Mutex<HashMap<ChannelId, Arc<Mutex<Channel>>>>,
}

impl Cloud {
    /// Use the same bundle identity and secure-item adapter as storage migration.
    pub fn with_accounts(mut self, identity: &str, items: Arc<dyn SecureItems>) -> Self {
        self.accounts = Some(Arc::new(Accounts {
            client: self.client.clone(),
            issuer: ISSUER.into(),
            resource: RESOURCE.into(),
            identity: identity.into(),
            items,
            host: OnceCell::new(),
            channels: Mutex::new(HashMap::new()),
        }));
        self
    }

    #[cfg(test)]
    pub(super) fn test_issuer(&mut self, origin: String) {
        let accounts = Arc::get_mut(self.accounts.as_mut().unwrap()).unwrap();
        accounts.resource = format!("{origin}/v1");
        accounts.issuer = origin;
    }
}

impl Accounts {
    async fn channel(&self, id: ChannelId) -> Arc<Mutex<Channel>> {
        self.channels.lock().await.entry(id).or_default().clone()
    }

    pub(super) async fn apply(
        self: &Arc<Self>,
        id: ChannelId,
        action: AccountAction,
    ) -> Result<AccountResult, ProviderError> {
        let lane = self.channel(id).await;
        let mut channel = lane.lock().await;
        let reference = match &action {
            AccountAction::InspectSaved(key)
            | AccountAction::SignOutSaved(key)
            | AccountAction::Discard(key)
            | AccountAction::BeginSaved(key) => {
                if key.account_channel() != Some(id) {
                    return Err(Authentication);
                }
                key.clone()
            }
            _ => CredentialRef::provider_account(id),
        };
        match action {
            AccountAction::Begin | AccountAction::BeginSaved(_) => {
                let existing = self.load(&reference).await?;
                let host = self.host.get_or_try_init(|| self.host_id()).await?;
                let (pending, link) =
                    browser::Pending::start(&self.issuer, host, existing.as_ref()).await?;
                channel.epoch = channel.epoch.wrapping_add(1);
                channel.pending = Some((pending, reference));
                Ok(AccountResult::Browser(link))
            }
            AccountAction::Finish => {
                let epoch = channel.epoch;
                let (mut pending, previous) = channel.pending.take().ok_or(InvalidConfiguration)?;
                drop(channel);
                let code = pending.accept().await?;
                let mut candidate = Grant::new(self, self.exchange(&pending, &code).await?);
                let registration = candidate.registration.as_mut().ok_or(Authentication)?;
                if let Some(prior) = self.load(&previous).await?
                    && (prior.subject != registration.subject
                        || prior.client_id != registration.client_id)
                {
                    return Err(Authentication);
                }
                // Validate and list models before publishing anything to protected storage.
                let token = self.current(None, registration).await?;
                let models = self.models(&token).await?;
                let credential = CredentialRef::provider_generation(
                    id,
                    openless_values::Generation(getrandom::u64().map_err(|_| ServiceUnavailable)?),
                );
                let email = registration.email.clone();
                channel = lane.lock().await;
                if channel.epoch != epoch {
                    return Err(Cancelled);
                }
                channel.drafts.insert(
                    credential.clone(),
                    candidate.registration.take().ok_or(Authentication)?,
                );
                Ok(AccountResult::SignedIn {
                    credential,
                    email,
                    models,
                })
            }
            AccountAction::Discard(_) => {
                if reference == CredentialRef::provider_account(id) {
                    return Err(InvalidConfiguration);
                }
                let draft = if let Some(staged) = channel.drafts.remove(&reference) {
                    Some(staged)
                } else {
                    let sealed = self.load(&reference).await?;
                    if sealed.is_some() {
                        self.retire(&reference).await?;
                    }
                    sealed
                };
                let mut revoked = true;
                if let Some(saved) = draft
                    && let Some(tokens) = saved.tokens
                {
                    revoked = timeout_revocation(self, &saved.client_id, &tokens).await;
                }
                Ok(AccountResult::SignedOut { revoked })
            }
            AccountAction::SignOut | AccountAction::SignOutSaved(_) => {
                channel.epoch = channel.epoch.wrapping_add(1);
                channel.pending = None;
                for (_, draft) in channel.drafts.drain() {
                    drop(Grant::new(self, draft));
                }
                let mut revoked = true;
                if let Some(mut saved) = self.load(&reference).await?
                    && let Some(tokens) = saved.tokens.take()
                {
                    self.save(&reference, &saved).await?;
                    revoked = timeout_revocation(self, &saved.client_id, &tokens).await;
                }
                Ok(AccountResult::SignedOut { revoked })
            }
            AccountAction::Inspect | AccountAction::InspectSaved(_) => {
                let Some(mut saved) = self.load(&reference).await?.filter(|s| s.tokens.is_some())
                else {
                    return Ok(AccountResult::SignedOut { revoked: true });
                };
                let token = self.current(Some(&reference), &mut saved).await?;
                let models = self.models(&token).await?;
                Ok(AccountResult::SignedIn {
                    credential: reference,
                    email: saved.email,
                    models,
                })
            }
        }
    }

    async fn models(&self, token: &str) -> Result<Vec<ProviderModel>, ProviderError> {
        let response = self
            .client
            .get(format!("{}/models", self.resource))
            .bearer_auth(token)
            .send()
            .await
            .map_err(network)?;
        account_models(&body(response).await?)
    }

    pub(super) async fn seal(&self, reference: CredentialRef) -> Result<(), ProviderError> {
        let id = reference.account_channel().ok_or(Authentication)?;
        let lane = self.channel(id).await;
        let mut channel = lane.lock().await;
        let draft = channel.drafts.get(&reference).ok_or(Authentication)?;
        self.save(&reference, draft).await?;
        channel.drafts.remove(&reference);
        Ok(())
    }

    async fn current(
        &self,
        reference: Option<&CredentialRef>,
        saved: &mut Registration,
    ) -> Result<Zeroizing<String>, ProviderError> {
        let tokens = saved.tokens.as_ref().ok_or(Authentication)?;
        if now().saturating_add(60) >= tokens.expires_at {
            let refreshed = self.refresh(&saved.client_id, tokens).await?;
            saved.tokens = Some(refreshed);
            if let Some(key) = reference {
                self.save(key, saved).await?;
            }
        }
        Ok(Zeroizing::new(
            saved.tokens.as_ref().ok_or(Authentication)?.access.clone(),
        ))
    }

    pub(super) async fn authorize(
        &self,
        reference: CredentialRef,
    ) -> Result<(String, HeaderValue), ProviderError> {
        let id = reference.account_channel().ok_or(Authentication)?;
        let lane = self.channel(id).await;
        let _guard = lane.lock().await;
        let mut session = self.load(&reference).await?.ok_or(Authentication)?;
        let token = self.current(Some(&reference), &mut session).await?;
        let header = bearer(token.as_bytes())?;
        Ok((self.resource.clone(), header))
    }
}

async fn timeout_revocation(accounts: &Accounts, client: &str, tokens: &Tokens) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_secs(15), accounts.revoke(client, tokens)).await,
        Ok(Ok(true))
    )
}

pub(super) fn account_models(data: &[u8]) -> Result<Vec<ProviderModel>, ProviderError> {
    let response: serde_json::Value = serde_json::from_slice(data).map_err(|_| InvalidResponse)?;
    response["models"]
        .as_array()
        .ok_or(InvalidResponse)?
        .iter()
        .filter(|m| m["visibility"] == "list")
        .map(|model| {
            let slug = model["slug"]
                .as_str()
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                .ok_or(InvalidResponse)?;
            Ok(ProviderModel {
                id: ProviderModelId(slug.into()),
                name: model["display_name"].as_str().unwrap_or(slug).into(),
                roles: vec![ProviderRole::LanguageModel],
            })
        })
        .collect()
}

// Revocation outlives a caller dropping the login future while model listing is in flight.
struct Grant {
    owner: Arc<Accounts>,
    registration: Option<Registration>,
}
impl Grant {
    fn new(owner: &Arc<Accounts>, registration: Registration) -> Self {
        Self {
            owner: owner.clone(),
            registration: Some(registration),
        }
    }
}
impl Drop for Grant {
    fn drop(&mut self) {
        if let Some(mut grant) = self.registration.take()
            && let Some(tokens) = grant.tokens.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let owner = self.owner.clone();
            runtime.spawn(async move {
                timeout_revocation(&owner, &grant.client_id, &tokens).await;
            });
        }
    }
}
