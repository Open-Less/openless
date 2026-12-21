#[path = "../../../platforms/shared/profiles/mod.rs"]
mod host_profiles;
#[cfg(target_os = "macos")]
pub(crate) use host_profiles::platform_policy::newline_policy;
use host_profiles::HostProfileFactories as _;
pub(crate) const DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");
pub(crate) const BUNDLE_ID: &str = env!("OPENLESS_BUILD_BUNDLE_ID");
pub(crate) const SIWC_SERVICE: &str = concat!(env!("OPENLESS_BUILD_BUNDLE_ID"), ".siwc");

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

pub(crate) fn platform_capabilities() -> openless_core::PlatformCapabilities {
    platform_profile().capabilities
}

pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
    #[cfg(target_os = "macos")]
    let mut profile = openless_core::PlatformProfile::macos(false);
    #[cfg(windows)]
    let mut profile = openless_core::PlatformProfile::windows();
    profile.local_asr_storage_namespace = DIRECTORY.into();
    profile
}
