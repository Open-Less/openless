use super::*;
use credentials::CredentialRef;
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Plan {
    email: &'static str,
    model: &'static str,
    name: &'static str,
}
impl Plan {
    fn account(self, credential: CredentialRef, name: &str) -> OperationOutput {
        OperationOutput::ProviderAccount(AccountResult::SignedIn {
            credential,
            email: self.email.into(),
            models: vec![ProviderModel {
                id: ProviderModelId(self.model.into()),
                name: name.into(),
                roles: vec![ProviderRole::LanguageModel],
            }],
        })
    }
}

/// The browser request, unpublished grants and published channel have independent lives.
#[derive(Default)]
pub struct Accounts {
    next: Option<Plan>,
    pending: HashMap<ChannelId, (OperationId, Plan)>,
    staged: HashMap<CredentialRef, Plan>,
    published: HashMap<ChannelId, (CredentialRef, Plan)>,
    pub fail_save: bool,
}
impl Accounts {
    pub fn switch_plan(&mut self) {
        self.next = Some(Plan {
            email: "second@example.invalid",
            model: "model-2",
            name: "Second model",
        });
    }
    pub fn staged_count(&self) -> usize {
        self.staged.len()
    }
    pub fn begin(&mut self, channel: ChannelId, id: OperationId) -> OperationOutput {
        let plan = self.next.take().unwrap_or(Plan {
            email: "sample@example.invalid",
            model: "model-1",
            name: "Plan model",
        });
        self.pending.insert(channel, (id, plan));
        OperationOutput::ProviderAccount(AccountResult::Browser(
            "https://example.invalid/login".into(),
        ))
    }
    pub fn cancel(&mut self, id: OperationId) {
        self.pending.retain(|_, (owner, _)| *owner != id)
    }
    pub fn finish(
        &mut self,
        channel: ChannelId,
        id: OperationId,
    ) -> Result<OperationOutput, OperationError> {
        let (_, plan) = self
            .pending
            .remove(&channel)
            .ok_or(OperationError::Cancelled)?;
        let key = CredentialRef::provider_generation(channel, Generation(id.0));
        self.staged.insert(key.clone(), plan);
        Ok(plan.account(key, plan.name))
    }
    pub fn discard(&mut self, key: &CredentialRef) {
        self.staged.remove(key);
    }
    pub fn sign_out(&mut self, channel: ChannelId) {
        self.pending.remove(&channel);
        self.staged
            .retain(|key, _| key.account_channel() != Some(channel));
        self.published.remove(&channel);
    }
    pub fn account(&self, channel: ChannelId) -> OperationOutput {
        match self.published.get(&channel) {
            Some((key, plan)) => plan.account(key.clone(), "Updated model"),
            None => OperationOutput::ProviderAccount(AccountResult::SignedOut { revoked: false }),
        }
    }
    pub fn save(&mut self, channel: &Channel) -> Result<(), OperationError> {
        let ChannelTarget::Cloud(c) = &channel.target else {
            return Ok(());
        };
        if !c.service.is_oauth() {
            return Ok(());
        }
        let expired = OperationError::Provider(ProviderError::Authentication);
        let key = c.credential.as_ref().ok_or(expired)?;
        if key.account_channel() != Some(channel.id) {
            return Err(expired);
        }
        let plan = self
            .staged
            .remove(key)
            .or_else(|| {
                self.published
                    .get(&channel.id)
                    .filter(|(id, _)| id == key)
                    .map(|(_, plan)| *plan)
            })
            .ok_or(expired)?;
        if std::mem::take(&mut self.fail_save) {
            return Err(OperationError::Conflict {
                current: Revision(20),
            });
        }
        if c.model.as_ref().is_none_or(|m| m.0 != plan.model) {
            return Err(OperationError::InvalidInput);
        }
        self.published.insert(channel.id, (key.clone(), plan));
        Ok(())
    }
}
