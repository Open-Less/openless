//! Apply committed desktop settings off the render thread. Callers re-read
//! Core after a burst of changes so an older audio configuration cannot
//! outlive a newer one.

use openless_core::{
    net, AudioProcessingConfig, BackendError, ChannelKind, OpenLessBackend, UserPreferences,
    VoiceActivationConfig,
};
use std::future::Future;

#[derive(Debug, Clone, PartialEq, Eq)]
struct AudioSettings {
    voice: VoiceActivationConfig,
    linked: bool,
    standby: bool,
    processing: AudioProcessingConfig,
}

impl AudioSettings {
    fn from_preferences(prefs: &UserPreferences) -> Self {
        Self {
            voice: VoiceActivationConfig::from_preferences(prefs, 0),
            linked: prefs.voice_activation_hotkey_linked,
            standby: prefs.low_latency_dictation_enabled,
            processing: AudioProcessingConfig {
                enhancement_enabled: prefs.audio_enhancement_enabled,
                echo_cancellation_enabled: prefs.echo_cancellation_enabled,
                dsp: prefs.audio_dsp,
            },
        }
    }

    fn needs_voice_reconfigure(&self, next: &Self) -> bool {
        (self.voice.enabled || next.voice.enabled)
            && (self.voice != next.voice || self.linked != next.linked)
    }
}

type ConfigureStandby = fn(bool, Option<String>, AudioProcessingConfig);

#[derive(Default)]
pub struct LiveSettings {
    thinking: Option<bool>,
    audio: Option<AudioSettings>,
    configure_standby: Option<ConfigureStandby>,
}

impl LiveSettings {
    pub fn with_standby(configure: ConfigureStandby) -> Self {
        Self {
            configure_standby: Some(configure),
            ..Self::default()
        }
    }

    pub async fn apply(&mut self, core: &OpenLessBackend, prefs: &UserPreferences) {
        if net::use_system_proxy() != prefs.use_system_proxy {
            net::set_use_system_proxy(prefs.use_system_proxy);
        }
        if let Some(configure) = self.configure_standby {
            self.configure_audio(core, AudioSettings::from_preferences(prefs), configure)
                .await;
        }
        self.apply_thinking(prefs.llm_thinking_enabled, || {
            core.invalidate_channel_tests(ChannelKind::Llm)
        })
        .await;
    }

    async fn configure_audio(
        &mut self,
        core: &OpenLessBackend,
        next: AudioSettings,
        configure: ConfigureStandby,
    ) {
        if self.audio.as_ref() == Some(&next) {
            return;
        }
        // Startup already configured voice activation. Changes to standby or
        // processing alone must preserve the active hotkey generation.
        if self
            .audio
            .as_ref()
            .is_some_and(|old| old.needs_voice_reconfigure(&next))
        {
            if let Err(error) = core.configure_voice_activation().await {
                log::warn!("Cannot configure voice activation: {:?}", error.code);
            }
        }
        let device = next.voice.microphone_device_name.clone();
        let standby = next.standby;
        let processing = next.processing;
        match tokio::task::spawn_blocking(move || configure(standby, device, processing)).await {
            Ok(()) => self.audio = Some(next),
            Err(error) => log::error!("Cannot configure microphone standby: {error}"),
        }
    }

    async fn apply_thinking<I, IFut>(&mut self, thinking: bool, invalidate: I)
    where
        I: FnOnce() -> IFut,
        IFut: Future<Output = Result<(), BackendError>>,
    {
        if self.thinking.is_some_and(|last| last != thinking) {
            if let Err(error) = invalidate().await {
                log::warn!("Failed to invalidate model checks: {:?}", error.code);
                return;
            }
        }
        self.thinking = Some(thinking);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::BackendErrorCode;

    #[tokio::test]
    async fn failed_invalidation_does_not_commit_the_new_setting() {
        let mut live = LiveSettings::default();
        live.apply_thinking(false, || async { panic!("initial state") })
            .await;
        live.apply_thinking(true, || async {
            Err(BackendError::new(BackendErrorCode::Platform, "transient"))
        })
        .await;
        assert_eq!(live.thinking, Some(false));
        live.apply_thinking(true, || async { Ok(()) }).await;
        assert_eq!(live.thinking, Some(true));
        live.apply_thinking(true, || async { panic!("unchanged") })
            .await;
    }

    #[test]
    fn audio_only_changes_preserve_the_voice_generation() {
        let prefs = UserPreferences {
            voice_activation_enabled: true,
            ..UserPreferences::default()
        };
        let active = AudioSettings::from_preferences(&prefs);
        let mut changed = active.clone();
        changed.standby = !active.standby;
        changed.processing.echo_cancellation_enabled = !active.processing.echo_cancellation_enabled;
        assert_ne!(active, changed);
        assert!(!active.needs_voice_reconfigure(&changed));
        changed.linked = !active.linked;
        assert!(active.needs_voice_reconfigure(&changed));
        changed.voice.enabled = false;
        assert!(active.needs_voice_reconfigure(&changed));
        let mut other_disabled = changed.clone();
        other_disabled.linked = !changed.linked;
        assert!(!changed.needs_voice_reconfigure(&other_disabled));
    }
}
