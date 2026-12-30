//! Account lifecycle, including credential refresh after an external sign-in.
use super::*;
use crate::{
    deepseek_suite::{DeepSeekSuiteConfig, CONFIG_ACCOUNT},
    shared_types::PipelineMode,
    siwc::{SiwcError, SiwcLaunch, SiwcStatus},
};

pub type PipelinePatch = [(&'static str, serde_json::Value); 2];

pub enum PipelineChange {
    Ready(PipelinePatch),
    PrepareSuite,
}

fn pipeline_patch(mode: PipelineMode) -> PipelinePatch {
    [
        ("/pipelineMode", serde_json::json!(mode)),
        ("/multimodalPipelineEnabled", true.into()),
    ]
}

pub fn pipeline_change(mode: PipelineMode) -> PipelineChange {
    match mode {
        PipelineMode::Deepseek => PipelineChange::PrepareSuite,
        PipelineMode::Traditional | PipelineMode::Multimodal => {
            PipelineChange::Ready(pipeline_patch(mode))
        }
    }
}

#[derive(Clone, Debug)]
pub enum AccountAction {
    Login,
    Add,
    EnableUsage,
    Cancel,
    Select(String),
    Disconnect,
    Acknowledge,
    RetryUsage,
}

pub struct AccountChange {
    pub status: SiwcStatus,
    pub launch: Option<SiwcLaunch>,
    pub revocation_unconfirmed: bool,
}

impl SiwcStatus {
    pub fn is_authorizing(&self) -> bool {
        self.state == "authorizing"
    }
}

fn official(value: &str) -> bool {
    value.trim().is_empty()
        || url::Url::parse(value.trim()).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("api.deepseek.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && matches!(url.path().trim_end_matches('/'), "" | "/v1")
        })
}

impl OpenLessBackend {
    pub async fn poll_siwc_status(&self, id: &str) -> Result<SiwcStatus, BackendError> {
        let service = self.siwc_for_channel(id).await?;
        let status = service.status(id).await.map_err(SiwcError::into_backend)?;
        if !status.is_authorizing() {
            self.refresh_and_publish_credentials().await?;
        }
        Ok(status)
    }

    pub async fn change_siwc_account(
        &self,
        id: String,
        action: AccountAction,
    ) -> Result<AccountChange, BackendError> {
        use AccountAction::*;
        let api = self.siwc_for_channel(&id).await?;
        if matches!(action, Login | Add | EnableUsage | Select(_) | Disconnect) {
            self.invalidate_channel_test(Kind::Llm, id.clone()).await?;
        }
        let mut launch = None;
        let mut revocation_unconfirmed = false;
        match action {
            Login | Add | EnableUsage => {
                launch = Some(
                    self.begin_siwc_sign_in(
                        id.clone(),
                        matches!(action, Add),
                        matches!(action, EnableUsage),
                    )
                    .await?,
                )
            }
            Cancel => api
                .cancel_sign_in(&id)
                .await
                .map_err(SiwcError::into_backend)?,
            Select(account) => api
                .select_account(id.clone(), account)
                .await
                .map_err(SiwcError::into_backend)?,
            Disconnect => {
                revocation_unconfirmed = !api
                    .disconnect(&id)
                    .await
                    .map_err(SiwcError::into_backend)?
                    .remote_revoked
            }
            Acknowledge => api
                .acknowledge_welcome(id.clone())
                .await
                .map_err(SiwcError::into_backend)?,
            RetryUsage => api
                .retry_usage(id.clone())
                .await
                .map_err(SiwcError::into_backend)?,
        }
        let status = api.status(&id).await.map_err(SiwcError::into_backend)?;
        self.refresh_and_publish_credentials().await?;
        Ok(AccountChange {
            status,
            launch,
            revocation_unconfirmed,
        })
    }

    pub async fn prepare_deepseek_pipeline(&self) -> Result<PipelinePatch, BackendError> {
        self.ensure_deepseek_suite().await?;
        Ok(pipeline_patch(PipelineMode::Deepseek))
    }

    async fn ensure_deepseek_suite(&self) -> Result<(), BackendError> {
        if let Some(raw) = read(self, None, CONFIG_ACCOUNT).await? {
            DeepSeekSuiteConfig::parse(raw.expose_secret())?;
            return Ok(());
        }
        let mut channels = self.list_channels(Kind::Llm).await?;
        channels.sort_by_key(|channel| channel.order);
        for channel in channels
            .into_iter()
            .filter(|c| c.enabled && c.provider_type == "deepseek")
        {
            let id = Some(channel.id.as_str());
            let endpoint = read(self, id, credentials::LLM_ENDPOINT_ACCOUNT)
                .await?
                .map(SecretValue::into_exposed)
                .unwrap_or_default();
            if !official(&endpoint) {
                continue;
            }
            let Some(key) = read(self, id, credentials::LLM_API_KEY_ACCOUNT)
                .await?
                .filter(|s| !s.expose_secret().trim().is_empty())
            else {
                continue;
            };
            if !self
                .list_channels(Kind::Llm)
                .await?
                .iter()
                .any(|c| c.enabled && c.id == channel.id && c.provider_type == "deepseek")
                || read(self, id, credentials::LLM_ENDPOINT_ACCOUNT)
                    .await?
                    .as_ref()
                    .map_or("", SecretValue::expose_secret)
                    != endpoint
            {
                continue;
            }
            if read(self, None, CONFIG_ACCOUNT).await?.is_none() {
                let value = DeepSeekSuiteConfig {
                    api_key: key.expose_secret().trim().into(),
                    ..Default::default()
                };
                let document = serde_json::to_string(&value).map_err(|_| {
                    BackendError::new(
                        BackendErrorCode::Internal,
                        "Failed to encode suite settings",
                    )
                })?;
                write(self, None, CONFIG_ACCOUNT, document).await?;
            }
            break;
        }
        Ok(())
    }
}
