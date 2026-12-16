//! Additional destinations require per-channel consent on this device. Preserve
//! the original ordering for a recording, but never start another attempt after
//! settings or credentials changed while it was in flight.
//!
//! ASR backups work in both directions between the cloud and this device: a
//! local engine can stand in for a failed cloud channel, and an approved cloud
//! channel can stand in for a failed local engine. Either way the backup only
//! starts after the primary failed, never alongside it.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::cloud_providers::{SHARED_CLOUD_ASR_PROVIDER_TYPES, SHARED_CLOUD_LLM_PROVIDER_TYPES};
use crate::credentials::{
    first_enabled_channel, ChannelKind, ChannelSummary, CredentialStore, ProviderSlot,
};
use crate::dictation_context::{DictationAudioSource, DictationContext, ProviderInvocation};
use crate::errors::{BackendError, BackendErrorCode};
use crate::shared_types::{BackupChannel, PipelineMode, UserPreferences};

/// On-device ASR engines that can take part in a backup chain, as the primary
/// or as an approved backup. Experimental engines stay out.
const LOCAL_BACKUP_ASR_PROVIDER_TYPES: &[&str] = &[
    "local-qwen3",
    "local-qwen3-mlx",
    "local-qwen3-c",
    "local-whisper",
    "apple-whisper",
    "foundry-local",
    "foundry-whisper",
    "foundry-local-whisper",
    "sherpa-onnx",
    "sherpa-onnx-local",
];

/// Whether `provider_type` is an on-device ASR engine that may take part in a
/// backup chain. Hosts use it to offer local engines in their backup pickers.
pub fn is_local_backup_asr(provider_type: &str) -> bool {
    LOCAL_BACKUP_ASR_PROVIDER_TYPES.contains(&provider_type)
}

fn backup_capable_asr(provider_type: &str) -> bool {
    SHARED_CLOUD_ASR_PROVIDER_TYPES.contains(&provider_type) || is_local_backup_asr(provider_type)
}

fn backup_capable_llm(provider_type: &str) -> bool {
    SHARED_CLOUD_LLM_PROVIDER_TYPES.contains(&provider_type)
}

/// Whether an ASR failure of `provider_type` should move on to the next
/// approved channel. Cloud channels report their failures as Provider errors;
/// local engines also fail on the device itself (model missing or not loaded,
/// runtime error), which is as much a reason to try the next channel. A
/// cancelled session, a rejected input or a missing permission never is.
pub(crate) fn asr_failure_allows_backup(provider_type: &str, error: &BackendError) -> bool {
    error.code == BackendErrorCode::Provider
        || (is_local_backup_asr(provider_type)
            && !matches!(
                error.code,
                BackendErrorCode::Cancelled
                    | BackendErrorCode::InvalidArgument
                    | BackendErrorCode::PermissionDenied
            ))
}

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
            && backup_capable_asr(&self.asr.provider_type)
    }

    /// Whether `error` from the primary ASR may hand the recording to the
    /// approved backups (see asr_failure_allows_backup).
    pub(crate) fn asr_error_allows_backup(&self, error: &BackendError) -> bool {
        asr_failure_allows_backup(&self.asr.provider_type, error)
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
        let primary_is_local = is_local_backup_asr(&context.asr.provider_type);
        for provider in &mut asr {
            provider.prompt = context.asr.prompt.clone();
            if is_local_backup_asr(&provider.provider_type) {
                // A local backup uses the model, language and keep-loaded time
                // the user picked for that engine, as a manual switch would.
                crate::dictation_context::apply_local_asr_preferences(preferences, provider);
            } else if !primary_is_local {
                provider.language = context.asr.language.clone();
            }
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
    let (slot, supported): (_, fn(&str) -> bool) = match kind {
        ChannelKind::Asr => (ProviderSlot::Asr, backup_capable_asr),
        ChannelKind::Llm => (ProviderSlot::Llm, backup_capable_llm),
    };
    if approved.is_empty()
        || !supported(&primary.provider_type)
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
    supported: fn(&str) -> bool,
    approved: &[BackupChannel],
) -> bool {
    channel.enabled
        && channel.id != primary.provider_id
        && supported(&channel.provider_type)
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
            allowed(&channel, &primary, backup_capable_asr, &approvals)
        };
        assert!(eligible("second", "whisper", true));
        assert!(!eligible("second", "whisper", false));
        assert!(!eligible("second", "groq", true));
        assert!(!eligible("first", "whisper", true));
        assert!(!eligible("unknown", "whisper", true));
        // An approved local engine can back up a cloud primary; an unapproved
        // or disabled one cannot, and experimental engines never can.
        assert!(eligible("local", "sherpa-onnx-local", true));
        assert!(!eligible("local", "sherpa-onnx-local", false));
        assert!(!eligible("local", "foundry-local-whisper", true));
        assert!(!eligible("local", "experimental-textstream", true));
    }

    #[test]
    fn a_local_primary_can_fall_back_to_an_approved_cloud_channel() {
        let primary = ProviderInvocation::new("local", "foundry-local-whisper");
        let approvals = [allow("cloud", "openai-compatible")];
        let cloud = ChannelSummary {
            id: "cloud".into(),
            name: String::new(),
            provider_type: "openai-compatible".into(),
            enabled: true,
            order: 1,
            last_test: None,
        };
        assert!(allowed(&cloud, &primary, backup_capable_asr, &approvals));
        assert!(!allowed(&cloud, &primary, backup_capable_asr, &[]));
    }

    #[test]
    fn local_failures_hand_over_but_cancellations_and_rejections_do_not() {
        let error = |code| BackendError::new(code, "failure");
        for code in [
            BackendErrorCode::Platform,
            BackendErrorCode::Internal,
            BackendErrorCode::InvalidState,
            BackendErrorCode::Unsupported,
            BackendErrorCode::Provider,
        ] {
            assert!(asr_failure_allows_backup("sherpa-onnx-local", &error(code)));
        }
        for code in [
            BackendErrorCode::Cancelled,
            BackendErrorCode::InvalidArgument,
            BackendErrorCode::PermissionDenied,
        ] {
            assert!(!asr_failure_allows_backup(
                "foundry-local-whisper",
                &error(code)
            ));
        }
        // Cloud channels keep handing over only on provider failures.
        assert!(asr_failure_allows_backup(
            "whisper",
            &error(BackendErrorCode::Provider)
        ));
        assert!(!asr_failure_allows_backup(
            "whisper",
            &error(BackendErrorCode::Platform)
        ));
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
    fn failover_does_not_expand_experimental_or_auxiliary_routes() {
        let local = DictationContext {
            asr: ProviderInvocation::new("primary", "sherpa-onnx-local"),
            failover: Plan::for_test(vec![ProviderInvocation::for_provider("whisper")], vec![]),
            ..DictationContext::default()
        };
        assert!(local.can_retry_asr());
        let mut context = DictationContext {
            asr: ProviderInvocation::new("primary", "experimental-textstream"),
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
