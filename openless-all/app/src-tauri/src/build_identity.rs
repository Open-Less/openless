//! Installation namespaces are fixed in the binary, independent of launch environment.
#[path = "../../hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
pub(crate) const DIRECTORY: &str = "OpenLess";
pub(crate) const BUNDLE_ID: &str = "com.openless.app";
pub(crate) const SIWC_SERVICE: &str = "com.openless.app.siwc";

/// Only the legacy macOS adapter applies this retirement policy.
pub(crate) const RETIRED_ASR_PROVIDERS: &[&str] = &[
    "local-qwen3",
    "local-qwen3-mlx",
    "local-qwen3-c",
    "local-whisper",
    "apple-whisper",
];

pub(crate) fn is_retired_asr_provider(provider: &str) -> bool {
    openless_core::credentials::is_retired_asr_provider(provider, RETIRED_ASR_PROVIDERS)
}

pub(crate) fn ask_anything_available() -> bool {
    ask_anything_available_for_version(
        env!("CARGO_PKG_VERSION_PRE"),
        env!("CARGO_PKG_VERSION")
            .split_once('+')
            .map_or("", |(_, build)| build),
    )
}

pub(crate) fn ask_anything_available_for_version(_prerelease: &str, _build: &str) -> bool {
    false
}

pub(crate) fn platform_capabilities() -> openless_core::PlatformCapabilities {
    platform_profile().capabilities
}

pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
    #[cfg(target_os = "macos")]
    let profile = openless_core::PlatformProfile::macos(false);
    #[cfg(target_os = "windows")]
    let profile = openless_core::PlatformProfile::windows();
    #[cfg(target_os = "android")]
    let profile = openless_core::PlatformProfile::android(cfg!(target_arch = "aarch64"));
    #[cfg(target_os = "ios")]
    let profile = openless_core::PlatformProfile::ios();
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "android", target_os = "ios")))]
    let profile = openless_core::PlatformProfile::linux();
    profile
}

#[cfg(test)]
mod tests {
    #[test]
    fn ask_anything_is_temporarily_disabled_in_every_channel() {
        for (prerelease, build) in [
            ("dev.noask.1", ""), ("Beta.2", "build.noask.20261123"),
            ("", ""), ("Dev.1", ""), ("dev.1", ""), ("Beta.2", "build.20261123"),
        ] {
            assert!(!super::ask_anything_available_for_version(prerelease, build));
        }
    }
}
