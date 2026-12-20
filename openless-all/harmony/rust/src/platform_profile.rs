use super::*;

impl HostProfiles {
    pub fn harmony() -> PlatformProfile {
        Self::mobile(PlatformCapabilities {
            platform: "harmony".into(),
            supports_ime_input: true,
            supports_in_app_dictation: true,
            ..PlatformCapabilities::default()
        })
    }
}
