use super::*;

impl HostProfiles {
    pub fn android(supports_local_asr: bool) -> PlatformProfile {
        let mut profile = Self::mobile(PlatformCapabilities {
            platform: "android".into(),
            supports_local_asr,
            supports_overlay: true,
            supports_in_app_dictation: true,
            supports_auto_update: true,
            supports_voice_edit: true,
            ..PlatformCapabilities::default()
        });
        profile.supports_sherpa_fallback = supports_local_asr;
        profile
    }
}
