//! Additional destinations require per-channel consent on this device. Preserve
//! the original ordering for a recording, but never start another attempt after
//! settings or credentials changed while it was in flight.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::cloud_providers::{SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES};
use crate::credentials::{
    first_enabled_channel, ChannelKind, ChannelSummary, CredentialStore, ProviderSlot,
};
use crate::dictation_context::{DictationAudioSource, DictationContext, ProviderInvocation};
use crate::shared_types::{BackupChannel, PipelineMode, UserPreferences};

#[derive(Debug, Clone)]
struct Revisions {
    saved: (u64, u64),
    settings: Arc<AtomicU64>,
    credentials: Arc<AtomicU64>,
}

impl PartialEq for Revisions {
    fn eq(&self, other: &Self) -> bool {
        self.saved == other.saved
            && Arc::ptr_eq(&self.settings, &other.settings)
            && Arc::ptr_eq(&self.credentials, &other.credentials)
    }
}
impl Eq for Revisions {}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) asr: Vec<ProviderInvocation>,
    pub(crate) llm: Vec<ProviderInvocation>,
    revisions: Option<Revisions>,
}

pub(crate) fn eligible(context: &DictationContext) -> bool {
    context.pipeline_mode == PipelineMode::Traditional
        && context.audio_source == DictationAudioSource::Microphone
        && context.is_plain_dictation_output()
}

impl DictationContext {
    pub(crate) fn can_retry_asr(&self) -> bool {
        !self.failover.asr.is_empty()
            && self.failover.valid()
            && eligible(self)
            && SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&self.asr.provider_type.as_str())
    }

    pub(crate) fn can_retry_polish(&self) -> bool {
        !self.failover.llm.is_empty()
            && self.failover.valid()
            && eligible(self)
            && self.llm.provider_type != "lmstudio"
            && SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&self.llm.provider_type.as_str())
    }
}

impl Plan {
    pub(crate) async fn freeze(
        store: &Arc<dyn CredentialStore>,
        preferences: &UserPreferences,
        context: &DictationContext,
        saved: (u64, u64),
        settings: Arc<AtomicU64>,
        credentials: Arc<AtomicU64>,
    ) -> Self {
        let (mut asr, llm) = tokio::join!(
            routes(
                store,
                ChannelKind::Asr,
                &context.asr,
                &preferences.asr_failover_channels
            ),
            routes(
                store,
                ChannelKind::Llm,
                &context.llm,
                &preferences.llm_failover_channels
            ),
        );
        for provider in &mut asr {
            provider.prompt = context.asr.prompt.clone();
            provider.language = context.asr.language.clone();
        }
        Self {
            asr,
            llm,
            revisions: Some(Revisions {
                saved,
                settings,
                credentials,
            }),
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.revisions.as_ref().is_some_and(|rev| {
            rev.saved
                == (
                    rev.settings.load(Ordering::Acquire),
                    rev.credentials.load(Ordering::Acquire),
                )
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(asr: Vec<ProviderInvocation>, llm: Vec<ProviderInvocation>) -> Self {
        Self {
            asr,
            llm,
            revisions: Some(Revisions {
                saved: (0, 0),
                settings: Arc::default(),
                credentials: Arc::default(),
            }),
        }
    }
}

async fn routes(
    store: &Arc<dyn CredentialStore>,
    kind: ChannelKind,
    primary: &ProviderInvocation,
    approved: &[BackupChannel],
) -> Vec<ProviderInvocation> {
    let (slot, supported) = match kind {
        ChannelKind::Asr => (ProviderSlot::Asr, SHARED_CLOUD_ASR_PROVIDER_TYPES),
        ChannelKind::Llm => (ProviderSlot::Llm, SHARED_CLOUD_LLM_PROVIDER_TYPES),
    };
    if approved.is_empty()
        || !supported.contains(&primary.provider_type.as_str())
        || primary.provider_type == "lmstudio"
    {
        return vec![];
    }
    let Ok(mut channels) = store.list_channels(kind).await else {
        return vec![];
    };
    if !first_enabled_channel(&channels)
        .is_some_and(|c| c.id == primary.provider_id && c.provider_type == primary.provider_type)
    {
        return vec![];
    }
    channels.sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
    let mut result = Vec::new();
    for c in channels {
        if !allowed(&c, primary, supported, approved) {
            continue;
        }
        // Never inherit the primary model, endpoint or authentication.
        if let Ok(route) =
            crate::provider_resolution::channel_invocation(store, slot, c.id, c.provider_type).await
        {
            result.push(route);
        }
    }
    result
}

fn allowed(
    channel: &ChannelSummary,
    primary: &ProviderInvocation,
    supported: &[&str],
    approved: &[BackupChannel],
) -> bool {
    channel.enabled
        && channel.id != primary.provider_id
        && supported.contains(&channel.provider_type.as_str())
        && approved
            .iter()
            .any(|a| a.id == channel.id && a.provider_type == channel.provider_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allow(id: &str, provider: &str) -> BackupChannel {
        BackupChannel {
            id: id.into(),
            provider_type: provider.into(),
        }
    }

    #[test]
    fn only_enabled_and_explicitly_approved_alternatives_are_candidates() {
        let primary = ProviderInvocation::new("first", "whisper");
        let approvals = [
            allow("first", "whisper"),
            allow("second", "whisper"),
            allow("local", "sherpa-onnx-local"),
        ];
        let eligible = |id: &str, protocol: &str, enabled| {
            let channel = ChannelSummary {
                id: id.into(),
                name: String::new(),
                provider_type: protocol.into(),
                enabled,
                order: 1,
                last_test: None,
            };
            allowed(
                &channel,
                &primary,
                SHARED_CLOUD_ASR_PROVIDER_TYPES,
                &approvals,
            )
        };
        assert!(eligible("second", "whisper", true));
        assert!(!eligible("second", "whisper", false));
        assert!(!eligible("second", "groq", true));
        assert!(!eligible("first", "whisper", true));
        assert!(!eligible("unknown", "whisper", true));
        assert!(!eligible("local", "sherpa-onnx-local", true));
    }

    #[test]
    fn failover_settings_are_local_and_old_preferences_remain_opted_out() {
        use crate::cloud_sync_e2ee_documents::registry::{preference_field, PreferenceClass};
        let old: UserPreferences = serde_json::from_str("{}").unwrap();
        assert!(old.asr_failover_channels.is_empty() && old.llm_failover_channels.is_empty());
        for field in ["asrFailoverChannels", "llmFailoverChannels"] {
            assert_eq!(
                preference_field(field).unwrap().class,
                PreferenceClass::Excluded
            );
        }
        let mut updated = old;
        updated.asr_failover_channels = vec![allow("asr", "whisper")];
        let loaded: UserPreferences =
            serde_json::from_value(serde_json::to_value(&updated).unwrap()).unwrap();
        assert_eq!(loaded.asr_failover_channels, updated.asr_failover_channels);
        assert!(loaded.llm_failover_channels.is_empty());
    }

    #[test]
    fn failover_does_not_expand_local_or_auxiliary_routes() {
        let mut context = DictationContext {
            asr: ProviderInvocation::new("primary", "sherpa-onnx-local"),
            llm: ProviderInvocation::new("local", "lmstudio"),
            failover: Plan::for_test(
                vec![ProviderInvocation::for_provider("whisper")],
                vec![ProviderInvocation::for_provider("openai")],
            ),
            ..DictationContext::default()
        };
        assert!(!context.can_retry_asr() && !context.can_retry_polish());
        context.asr = ProviderInvocation::for_provider("groq");
        context.llm = ProviderInvocation::for_provider("ark");
        assert!(context.can_retry_asr() && context.can_retry_polish());
        for target in [
            crate::DictationOutputTarget::Qa,
            crate::DictationOutputTarget::VoiceEdit,
            crate::DictationOutputTarget::CloudNote,
            crate::DictationOutputTarget::AskComposer,
        ] {
            let next = context.with_output_target(target);
            assert!(!next.can_retry_asr() && !next.can_retry_polish());
        }
        context.audio_source = DictationAudioSource::External;
        assert!(!context.can_retry_asr() && !context.can_retry_polish());
        context.audio_source = DictationAudioSource::Microphone;
        context.pipeline_mode = PipelineMode::Multimodal;
        assert!(!context.can_retry_asr() && !context.can_retry_polish());
    }
}
