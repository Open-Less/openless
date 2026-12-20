use super::*;

impl HostProfiles {
    pub fn ios() -> PlatformProfile {
        Self::mobile(PlatformCapabilities {
            platform: "ios".into(),
            supports_ime_input: true,
            supports_local_asr: true,
            supports_in_app_dictation: true,
            ..PlatformCapabilities::default()
        })
    }
}
