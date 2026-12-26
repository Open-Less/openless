//! Adapter between GitHub device authorization and the sync identity port.
use futures_util::future::BoxFuture;
use openless_sync_client::types::{Account, GithubId};

use super::{
    dto::{EncryptedSyncSignIn, EncryptedSyncSignInResult, SyncAccount},
    error,
    service::GithubIdentity,
    SyncAccountProvider, SyncResult, VerifiedSyncAccount,
};
use crate::{
    domains::{MarketplaceApi, OAuthPollResult},
    marketplace::MarketplaceService,
    BackendError, SecretValue,
};

impl GithubIdentity for MarketplaceService {
    fn current_token(&self) -> BoxFuture<'_, SyncResult<SecretValue>> {
        Box::pin(self.read_access_token())
    }

    fn verified_session(&self) -> BoxFuture<'_, SyncResult<(SecretValue, Account)>> {
        Box::pin(async move {
            let (token, identity) = self.fetch_github_identity().await?;
            let github_id = GithubId::parse(&identity.github_id.to_string())
                .map_err(|_| error("sign_in_required"))?;
            Ok((
                token,
                Account {
                    github_id,
                    login: identity.login,
                },
            ))
        })
    }

    fn begin(&self) -> BoxFuture<'_, SyncResult<EncryptedSyncSignIn>> {
        Box::pin(async move {
            let flow = self
                .start_device_flow()
                .await
                .map_err(|_| error("sign_in_required"))?;
            if flow.verification_uri != "https://github.com/login/device" {
                return Err(error("invalid_response"));
            }
            let expires = jiff::Timestamp::now()
                .checked_add(jiff::SignedDuration::from_secs(
                    i64::try_from(flow.expires_in_secs).map_err(|_| error("invalid_response"))?,
                ))
                .map_err(|_| error("invalid_response"))?;
            Ok(EncryptedSyncSignIn {
                authorization_session_id: flow.flow_id,
                user_code: flow.user_code,
                verification_uri: flow.verification_uri,
                expires_at: crate::timestamps::utc_text(expires),
                interval_seconds: flow.interval_secs,
            })
        })
    }

    fn poll(&self, session: String) -> BoxFuture<'_, SyncResult<EncryptedSyncSignInResult>> {
        Box::pin(async move {
            match self
                .poll_device_flow(session)
                .await
                .map_err(|_| error("sign_in_required"))?
            {
                OAuthPollResult::Authorized { .. } => {
                    let (_, account) = self
                        .verified_session()
                        .await
                        .map_err(|_| error("sign_in_required"))?;
                    Ok(EncryptedSyncSignInResult::SignedIn {
                        account: SyncAccount {
                            github_id: account.github_id.as_str().into(),
                            login: account.login,
                        },
                    })
                }
                OAuthPollResult::Pending => {
                    Ok(EncryptedSyncSignInResult::Pending { slow_down: false })
                }
                OAuthPollResult::SlowDown => {
                    Ok(EncryptedSyncSignInResult::Pending { slow_down: true })
                }
                OAuthPollResult::Error { message }
                    if message == "OAuth 设备码已过期，请重新发起登录" =>
                {
                    Ok(EncryptedSyncSignInResult::Expired)
                }
                OAuthPollResult::Error { message }
                    if message.contains("拒绝")
                        || message.contains("取消")
                        || message.to_ascii_lowercase().contains("denied")
                        || message.to_ascii_lowercase().contains("cancel") =>
                {
                    Ok(EncryptedSyncSignInResult::Denied)
                }
                OAuthPollResult::Error { .. } => Err(error("sign_in_required")),
            }
        })
    }

    fn cancel(&self, session: String) -> BoxFuture<'_, SyncResult<()>> {
        self.cancel_device_flow(Some(session))
    }

    fn sign_out(&self) -> BoxFuture<'_, SyncResult<()>> {
        self.invalidate_authentication();
        self.logout()
    }
}

impl MarketplaceService {
    pub async fn verified_sync_account(&self) -> Result<VerifiedSyncAccount, BackendError> {
        let (_, account) = self.verified_session().await?;
        Ok(VerifiedSyncAccount {
            github_id: account.github_id.as_str().into(),
        })
    }
}
impl SyncAccountProvider for MarketplaceService {
    fn verified_sync_account(&self) -> BoxFuture<'_, Result<VerifiedSyncAccount, BackendError>> {
        Box::pin(MarketplaceService::verified_sync_account(self))
    }
}
