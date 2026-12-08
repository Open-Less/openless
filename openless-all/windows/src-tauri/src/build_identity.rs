//! Installation namespaces are fixed in the binary, independent of launch environment.
#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;
use host_profiles::HostProfileFactories as _;
pub(crate) const DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");
pub(crate) const BUNDLE_ID: &str = env!("OPENLESS_BUILD_BUNDLE_ID");
pub(crate) const SIWC_SERVICE: &str = concat!(env!("OPENLESS_BUILD_BUNDLE_ID"), ".siwc");

// Temporary product hold. Keep native window, shortcut and request gates aligned.
/// Legacy local engines that the Windows runtime cannot execute.
const UNSUPPORTED_LEGACY_ASR_PROVIDERS: &[&str] = &[
    "local-qwen3",
    "local-qwen3-mlx",
    "local-qwen3-c",
    "local-whisper",
    "apple-whisper",
];

pub(crate) fn is_unsupported_legacy_asr_provider(provider: &str) -> bool {
    openless_core::credentials::is_retired_asr_provider(provider, UNSUPPORTED_LEGACY_ASR_PROVIDERS)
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
    let mut profile = openless_core::PlatformProfile::windows();
    profile.local_asr_storage_namespace = DIRECTORY.into();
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
