//! Apply committed settings off the render thread. Re-read Core after a burst of
//! changes so an old audio configuration cannot outlive a newer one.
use openless_core::{net, ChannelKind, OpenLessBackend, UserPreferences};

#[derive(Default)]
pub(crate) struct LiveSettings {
    thinking: Option<bool>,
    #[cfg(windows)]
    audio: Option<AudioSettings>,
}

impl LiveSettings {
    pub(crate) async fn apply(&mut self, core: &OpenLessBackend, prefs: &UserPreferences) {
        if net::use_system_proxy() != prefs.use_system_proxy {
            net::set_use_system_proxy(prefs.use_system_proxy);
        }
        #[cfg(windows)]
        self.configure_audio(core, prefs).await;
        if self
            .thinking
            .is_some_and(|last| last != prefs.llm_thinking_enabled)
        {
            if let Err(error) = core.invalidate_channel_tests(ChannelKind::Llm).await {
                log::warn!("Failed to invalidate model checks: {:?}", error.code);
                return;
            }
        }
        self.thinking = Some(prefs.llm_thinking_enabled);
    }
}

#[cfg(windows)]
#[derive(PartialEq, Eq)]
struct AudioSettings {
    voice: openless_core::VoiceActivationConfig,
    linked: bool,
    standby: bool,
    processing: openless_core::AudioProcessingConfig,
}

#[cfg(windows)]
impl LiveSettings {
    async fn configure_audio(&mut self, core: &OpenLessBackend, prefs: &UserPreferences) {
        let next = AudioSettings {
            voice: openless_core::VoiceActivationConfig::from_preferences(prefs, 0),
            linked: prefs.voice_activation_hotkey_linked,
            standby: prefs.low_latency_dictation_enabled,
            processing: openless_core::AudioProcessingConfig {
                enhancement_enabled: prefs.audio_enhancement_enabled,
                echo_cancellation_enabled: prefs.echo_cancellation_enabled,
                dsp: prefs.audio_dsp,
            },
        };
        if self.audio.as_ref() == Some(&next) {
            return;
        }
        // Startup already configured the voice recognizer. A standby or DSP
        // change alone should not restart it or reset its hotkey generation.
        if self.audio.as_ref().is_some_and(|old| {
            (old.voice.enabled || next.voice.enabled)
                && (old.voice != next.voice || old.linked != next.linked)
        }) {
            if let Err(error) = core.configure_voice_activation().await {
                log::warn!("Cannot configure voice activation: {:?}", error.code);
            }
        }
        let device = next.voice.microphone_device_name.clone();
        let standby = next.standby;
        let processing = next.processing;
        if let Err(error) = tokio::task::spawn_blocking(move || {
            let hub = crate::recorder::warm_capture_hub();
            hub.configure(standby || hub.activation_is_active(), device, processing);
        })
        .await
        {
            log::error!("Cannot configure microphone standby: {error}");
            return;
        }
        self.audio = Some(next);
    }
}
