//! A transient secret is never the user's current key. Only a successful
//! configuration commit can retain a staged generation.
use super::*;
use OperationError::Credentials;
use openless_credentials_contract::{CredentialRef, SecretPurpose};

fn reference(c: &Channel) -> Option<&CredentialRef> {
    match &c.target {
        ChannelTarget::Cloud(target) => target.credential.as_ref(),
        _ => None,
    }
}
impl Core {
    pub(super) async fn account_action(
        &self,
        id: ChannelId,
        action: AccountAction,
    ) -> ResultOf<AccountAction> {
        let config = self.configuration().await?;
        let saved = config
            .channels
            .iter()
            .find(|c| c.id == id)
            .and_then(reference)
            .filter(|key| key.account_channel() == Some(id));
        if let AccountAction::Discard(key) = &action
            && saved == Some(key)
        {
            return Err(InvalidInput);
        }
        let Some(key) = saved.cloned() else {
            return Ok(action);
        };
        Ok(match action {
            AccountAction::Inspect => AccountAction::InspectSaved(key),
            AccountAction::SignOut => AccountAction::SignOutSaved(key),
            AccountAction::Begin => AccountAction::BeginSaved(key),
            action => action,
        })
    }
    pub(super) async fn commit_channels(&self, job: &Job, cfg: ProviderConfiguration) -> ResultOf {
        let _guard = self.provider_writer.lock().await;
        let current = self.configuration().await?;
        let mut grants = vec![];
        for c in &cfg.channels {
            openless_domain_providers::validate_binding(&current, c).map_err(|_| InvalidInput)?;
            if let Some(key) = reference(c)
                && key.account_channel() == Some(c.id)
                && !current
                    .channels
                    .iter()
                    .any(|old| reference(old) == Some(key))
            {
                grants.push((c.id, key.clone()));
            }
        }
        let result = async {
            if current.revision != cfg.revision {
                return Err(OperationError::Conflict {
                    current: current.revision,
                });
            }
            for (_, key) in &grants {
                job.check()?;
                self.ports
                    .inference
                    .transport
                    .seal_account(key.clone())
                    .await
                    .map_err(Provider)?;
            }
            job.commit()?;
            self.ports
                .storage
                .channels
                .save(cfg)
                .await
                .map_err(configuration)?;
            Ok(())
        }
        .await;
        if result.is_err() {
            for (id, key) in grants {
                let _ = self
                    .ports
                    .inference
                    .transport
                    .account(id, AccountAction::Discard(key))
                    .await;
            }
        }
        result?;
        self.changed(Feature::Providers);
        if let Err(error) = self.refresh_settings().await {
            self.startup_error(error)
        }
        Ok(())
    }
    pub async fn draft(
        &self,
        job: &Job,
        action: DraftAction,
        revision: Revision,
        mut channel: Channel,
        secret: Option<ProviderSecret>,
    ) -> Outcome {
        let mut cfg = self.current_config(revision).await?;
        let staged = match &mut channel.target {
            ChannelTarget::Cloud(target) => {
                if channel.name.trim().is_empty() {
                    channel.name = target.service.0.clone()
                }
                if target.service.0.trim().is_empty() {
                    return Err(InvalidInput);
                }
                if secret.is_none()
                    && !target.service.is_oauth()
                    && let Some(key) = target.credential.as_ref()
                    && !cfg
                        .channels
                        .iter()
                        .any(|saved| saved.id == channel.id && reference(saved) == Some(key))
                {
                    return Err(InvalidInput);
                }
                if target.service.0 == "volcengine"
                    && let Some(value) = secret.as_ref()
                {
                    target.advanced.volc_dual_auth =
                        matches!(value, ProviderSecret::Volcengine { .. });
                }
                let endpoint = connection(channel.role, target);
                if let Err(e) = resolve(&endpoint)
                    && !matches!(e, ValidationError::MissingCredential)
                {
                    return Err(Provider(e.into()));
                }
                if let Some(secret) = secret {
                    if target.service.is_oauth() {
                        return Err(InvalidInput);
                    }
                    let input = self
                        .ports
                        .inference
                        .transport
                        .encode_secret(secret)
                        .map_err(Provider)?;
                    job.check()?;
                    let key = self
                        .ports
                        .storage
                        .credentials
                        .stage(SecretPurpose::Provider(channel.id), input)
                        .await
                        .map_err(Credentials)?;
                    target.credential = Some(key.clone());
                    Some(key)
                } else {
                    None
                }
            }
            ChannelTarget::LocalAsr { model } => {
                if secret.is_some()
                    || model.0.trim().is_empty()
                    || channel.role != ProviderRole::Asr
                {
                    return Err(InvalidInput);
                }
                if channel.name.trim().is_empty() {
                    channel.name = model.0.clone()
                }
                None
            }
        };
        let result = async {
            job.check()?;
            openless_domain_providers::validate_binding(&cfg, &channel)
                .map_err(|_| InvalidInput)?;
            match action {
                DraftAction::Probe => job.wait(self.probe(&channel)).await??,
                DraftAction::ListModels => return self.channel_models(job, &channel).await,
                DraftAction::Save => {
                    if let Some(old) = cfg.channels.iter_mut().find(|c| c.id == channel.id) {
                        *old = channel
                    } else {
                        cfg.channels.push(channel)
                    }
                    openless_domain_providers::assign_pending(&mut cfg).map_err(configuration)?;
                    self.commit_channels(job, cfg).await?;
                }
            }
            Ok(OperationOutput::Completed)
        }
        .await;
        if (result.is_err() || action != DraftAction::Save)
            && let Some(key) = staged
        {
            self.ports
                .storage
                .credentials
                .remove(key)
                .await
                .map_err(Credentials)?;
        }
        result
    }
}
