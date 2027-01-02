use crate::{ValidationError, resolve};
use openless_providers_contract::*;
use openless_values::Revision;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Recognize,
    Generate,
    Synthesize,
}

impl Stage {
    pub fn role(self, pipeline: Pipeline) -> ProviderRole {
        match (pipeline, self) {
            (Pipeline::DeepSeekUnified, _) => ProviderRole::DeepSeekUnified,
            (_, Self::Synthesize) => ProviderRole::Tts,
            (Pipeline::Multimodal, _) => ProviderRole::Omni,
            (_, Self::Recognize) => ProviderRole::Asr,
            (_, Self::Generate) => ProviderRole::LanguageModel,
        }
    }
}

pub struct Route<'a> {
    revision: Revision,
    current: &'a Channel,
    remaining: std::vec::IntoIter<&'a Channel>,
}

impl<'a> Route<'a> {
    pub fn new(cfg: &'a ProviderConfiguration, stage: Stage) -> Result<Self, ProviderError> {
        let role = stage.role(cfg.pipeline);
        let mut ids = HashSet::new();
        if cfg.channels.iter().any(|c| !ids.insert(c.id)) {
            return Err(ProviderError::InvalidConfiguration);
        }
        let mut candidates: Vec<_> = cfg
            .channels
            .iter()
            .filter(|c| c.enabled && c.role == role)
            .collect();
        candidates.sort_by_key(|c| c.priority);
        let mut available = Vec::new();
        let mut first_unavailable = None;
        for (index, channel) in candidates.into_iter().enumerate() {
            if index > 0
                && !cfg.local_asr_backup
                && matches!(channel.target, ChannelTarget::LocalAsr { .. })
            {
                continue;
            }
            match &channel.target {
                ChannelTarget::LocalAsr { model }
                    if role == ProviderRole::Asr && !model.0.trim().is_empty() => {}
                ChannelTarget::LocalAsr { .. } => return Err(ProviderError::InvalidConfiguration),
                ChannelTarget::Cloud(cloud) => {
                    let suite = role == ProviderRole::DeepSeekUnified;
                    let reused = cfg.channels.iter().any(|other| {
                        let other_suite = other.role == ProviderRole::DeepSeekUnified;
                        suite != other_suite
                            && matches!(&other.target,
                            ChannelTarget::Cloud(c) if c.credential == cloud.credential)
                    });
                    if cloud.credential.is_some() && reused {
                        return Err(ProviderError::InvalidConfiguration);
                    }
                    let target = ProviderConnection {
                        role,
                        channel: cloud.clone(),
                    };
                    match resolve(&target) {
                        Ok(_) => {}
                        Err(
                            error @ (ValidationError::Unsupported
                            | ValidationError::MissingCredential),
                        ) => {
                            first_unavailable.get_or_insert(ProviderError::from(error));
                            continue;
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            available.push(channel);
        }
        let mut remaining = available.into_iter();
        Ok(Self {
            revision: cfg.revision,
            current: remaining
                .next()
                .ok_or_else(|| first_unavailable.unwrap_or(ProviderError::InvalidConfiguration))?,
            remaining,
        })
    }
    pub fn current(&self) -> &'a Channel {
        self.current
    }
    /// Consume the attempt so a late error cannot trigger a second retry.
    pub fn retry(mut self, error: ProviderError, current_revision: Revision) -> Option<Self> {
        if current_revision != self.revision
            || matches!(
                error,
                ProviderError::Cancelled
                    | ProviderError::AudioInterrupted
                    | ProviderError::InvalidConfiguration
            )
        {
            return None;
        }
        self.current = self.remaining.next()?;
        Some(self)
    }
}
