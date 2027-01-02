mod drafts;
mod inference;
use crate::{Core, Job, Outcome, ResultOf, facade::*, next, stream};
use OperationError::{InvalidInput, LocalModel as LocalError, Provider};
pub(super) use inference::Reply;
use openless_domain_providers::{ValidationError, resolve};
use openless_providers_contract::*;

pub(super) fn configuration(e: ChannelStoreError) -> OperationError {
    match e {
        ChannelStoreError::Conflict { current } => OperationError::Conflict { current },
        ChannelStoreError::InvalidConfiguration => Provider(ProviderError::InvalidConfiguration),
        ChannelStoreError::Unavailable => OperationError::Unavailable,
    }
}
pub(super) fn channel(config: &ProviderConfiguration, id: ChannelId) -> ResultOf<&Channel> {
    config
        .channels
        .iter()
        .find(|c| c.id == id)
        .ok_or(InvalidInput)
}
fn connection(role: ProviderRole, channel: &CloudChannel) -> ProviderConnection {
    ProviderConnection {
        role,
        channel: channel.clone(),
    }
}
impl Core {
    pub async fn configuration(&self) -> ResultOf<ProviderConfiguration> {
        self.ports
            .storage
            .channels
            .load()
            .await
            .map_err(configuration)
    }
    pub async fn installed(&self, id: &LocalModelId) -> Result<InstalledModel, LocalModelError> {
        self.model(id)
            .await?
            .installed
            .ok_or(LocalModelError::NotFound)
    }
    async fn model(&self, id: &LocalModelId) -> Result<LocalModel, LocalModelError> {
        let mut request = PageRequest {
            after: None,
            limit: 64.try_into().unwrap(),
        };
        loop {
            let page = self.ports.inference.models.browse(request).await?.models;
            if let Some(m) = page.items.into_iter().find(|m| m.id == *id) {
                return Ok(m);
            }
            request = PageRequest {
                after: Some(page.next.ok_or(LocalModelError::RuntimeUnavailable)?),
                limit: 64.try_into().unwrap(),
            };
        }
    }
    pub async fn lease(&self, id: &LocalModelId) -> Result<Box<dyn RuntimeLease>, LocalModelError> {
        self.ports
            .inference
            .local
            .acquire(self.installed(id).await?)
            .await
    }
    pub async fn probe(&self, c: &Channel) -> ResultOf {
        match &c.target {
            ChannelTarget::Cloud(cloud) => self
                .ports
                .inference
                .transport
                .probe(connection(c.role, cloud))
                .await
                .map_err(Provider),
            ChannelTarget::LocalAsr { model } => {
                self.lease(model).await.map(drop).map_err(LocalError)
            }
        }
    }
    // Onboarding can authenticate before a channel exists in ChannelStore.
    // Keep the browser URL, account identity and model list off the journal.
    async fn provider_account(
        &self,
        job: &Job,
        channel: ChannelId,
        action: AccountAction,
    ) -> Outcome {
        // Re-check a discard after any publication already in flight. The
        // asynchronous login exchange itself never holds the writer.
        let _guard = if matches!(action, AccountAction::Discard(_)) {
            Some(self.provider_writer.lock().await)
        } else {
            None
        };
        let action = self.account_action(channel, action).await?;
        let changed = matches!(
            action,
            AccountAction::SignOut | AccountAction::SignOutSaved(_)
        );
        let finish = matches!(action, AccountAction::Finish);
        let result = job
            .wait(self.ports.inference.transport.account(channel, action))
            .await?
            .map_err(Provider)?;
        if finish
            && let AccountResult::SignedIn { credential, .. } = &result
            && job.commit().is_err()
        {
            let _ = self
                .ports
                .inference
                .transport
                .account(channel, AccountAction::Discard(credential.clone()))
                .await;
            return Err(OperationError::Cancelled);
        }
        if changed {
            self.changed(Feature::Providers)
        }
        Ok(OperationOutput::ProviderAccount(result))
    }
    async fn current_config(&self, expected: Revision) -> ResultOf<ProviderConfiguration> {
        let cfg = self.configuration().await?;
        if cfg.revision != expected {
            return Err(OperationError::Conflict {
                current: cfg.revision,
            });
        }
        Ok(cfg)
    }

    async fn save_channels(&self, job: &Job, cfg: ProviderConfiguration) -> ResultOf {
        self.commit_channels(job, cfg).await
    }
    async fn channel_models(&self, job: &Job, c: &Channel) -> Outcome {
        let models = match &c.target {
            ChannelTarget::Cloud(endpoint) => job
                .wait(
                    self.ports
                        .inference
                        .transport
                        .list_models(connection(c.role, endpoint)),
                )
                .await?
                .map_err(Provider)?,
            ChannelTarget::LocalAsr { .. } => {
                let mut after = None;
                let mut models = vec![];
                loop {
                    let page = job
                        .wait(self.ports.inference.models.browse(PageRequest {
                            after,
                            limit: 64.try_into().unwrap(),
                        }))
                        .await?
                        .map_err(LocalError)?
                        .models;
                    models.extend(page.items.into_iter().map(|m| ProviderModel {
                        id: ProviderModelId(m.id.0),
                        name: m.name,
                        roles: vec![ProviderRole::Asr],
                    }));
                    after = page.next;
                    if after.is_none() {
                        break;
                    }
                }
                models
            }
        };
        Ok(OperationOutput::ProviderModels(models))
    }
    pub async fn providers(&self, job: &Job, command: ProviderCommand) -> Outcome {
        use ProviderCommand::*;
        match command {
            HotwordTrace(action) => {
                job.commit()?;
                let value = self
                    .ports
                    .inference
                    .transport
                    .hotword_trace(action)
                    .map_err(Provider)?;
                return Ok(OperationOutput::HotwordTrace(value));
            }
            DiscardSignIn(key) => {
                return self
                    .provider_account(
                        job,
                        key.account_channel().ok_or(InvalidInput)?,
                        AccountAction::Discard(key),
                    )
                    .await;
            }
            BeginSignIn(id) => return self.provider_account(job, id, AccountAction::Begin).await,
            FinishSignIn(id) => return self.provider_account(job, id, AccountAction::Finish).await,
            Account(id) => return self.provider_account(job, id, AccountAction::Inspect).await,
            SignOut(id) => return self.provider_account(job, id, AccountAction::SignOut).await,
            MoveChannel {
                expected_revision,
                channel,
                target,
            } => {
                let mut cfg = self.current_config(expected_revision).await?;
                openless_domain_providers::move_channel(&mut cfg, channel, target)
                    .map_err(|_| InvalidInput)?;
                self.save_channels(job, cfg).await?;
            }
            ActivateLocal {
                expected_revision,
                model,
            } => {
                let mut cfg = self.current_config(expected_revision).await?;
                let local = self.model(&model).await.map_err(LocalError)?;
                let installed = local
                    .installed
                    .ok_or(LocalError(LocalModelError::NotFound))?;
                job.wait(self.ports.inference.local.acquire(installed))
                    .await?
                    .map_err(LocalError)?;
                openless_domain_providers::activate_local(
                    &mut cfg,
                    model,
                    local.name,
                    ChannelId(self.id().0),
                )
                .map_err(configuration)?;
                self.save_channels(job, cfg).await?;
            }
            SaveConfiguration(mut cfg) => {
                openless_domain_providers::assign_pending(&mut cfg).map_err(configuration)?;
                let mut ids = std::collections::HashSet::new();
                for c in &mut cfg.channels {
                    if c.name.trim().is_empty() {
                        c.name = match &c.target {
                            ChannelTarget::Cloud(t) => t.service.0.clone(),
                            ChannelTarget::LocalAsr { model } => model.0.clone(),
                        };
                    }
                    if !ids.insert(c.id) || c.name.trim().is_empty() {
                        return Err(Provider(ProviderError::InvalidConfiguration));
                    }
                    match &c.target {
                        ChannelTarget::Cloud(cloud) => {
                            let endpoint = connection(c.role, cloud);
                            if let Err(
                                ValidationError::UnsafeEndpoint
                                | ValidationError::InvalidConfiguration,
                            ) = resolve(&endpoint)
                            {
                                return Err(Provider(ProviderError::InvalidConfiguration));
                            }
                        }
                        ChannelTarget::LocalAsr { model } => {
                            if c.role != ProviderRole::Asr || model.0.trim().is_empty() {
                                return Err(Provider(ProviderError::InvalidConfiguration));
                            }
                        }
                    }
                }
                self.save_channels(job, cfg).await?;
            }
            Probe(id) => {
                let cfg = self.configuration().await?;
                job.wait(self.probe(channel(&cfg, id)?)).await??;
            }
            ListModels(id) => {
                let cfg = self.configuration().await?;
                let c = channel(&cfg, id)?;
                return self.channel_models(job, c).await;
            }
            InspectLocal(id) => {
                let value = job
                    .wait(self.ports.inference.models.inspect(id.clone()))
                    .await?
                    .map_err(LocalError)?;
                if value.model != id {
                    return Err(LocalError(LocalModelError::StaleGeneration));
                }
                return Ok(OperationOutput::LocalModelDetails(value));
            }
            TestLocal(installed) => {
                let value = job
                    .wait(self.ports.inference.models.test(installed.clone()))
                    .await?
                    .map_err(LocalError)?;
                if value.model != installed {
                    return Err(LocalError(LocalModelError::StaleGeneration));
                }
                return Ok(OperationOutput::LocalModelTest(value));
            }
            ChangeLocalModel(change) => {
                let wake =
                    matches!(&change,LocalModelChange::Install{model,..} if model.0==WAKE_MODEL_ID);
                let mut progress = self.ports.inference.models.change(change);
                loop {
                    let update = job
                        .wait(next(&mut progress))
                        .await?
                        .ok_or(LocalError(LocalModelError::SourceUnavailable))?
                        .map_err(LocalError)?;
                    let complete = matches!(update, LocalModelEvent::Complete);
                    self.events.emit(EventPayload::ModelProgress {
                        operation: job.id,
                        update,
                    });
                    if complete {
                        break;
                    }
                }
                self.changed(Feature::Providers);
                if wake {
                    self.speech
                        .send(job, crate::dictation::Input::WakeModelReady)
                        .await?;
                }
            }
            Speak {
                text,
                voice,
                language,
            } => {
                let cfg = self.configuration().await?;
                let work = ProviderWork::Synthesize {
                    text,
                    voice,
                    language,
                };
                let reply = job
                    .wait(self.infer(&cfg, work, |_| {}))
                    .await?
                    .map_err(Provider)?;
                self.usage(reply.usage).await?;
                let audio = stream(futures_util::stream::iter(reply.audio.into_iter().map(Ok)));
                job.wait(self.ports.dictation.playback.play(job.id, audio))
                    .await?
                    .map_err(OperationError::Audio)?;
            }
        }
        Ok(OperationOutput::Completed)
    }
}
