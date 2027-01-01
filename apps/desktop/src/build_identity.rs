#[cfg(target_os = "macos")]
pub(crate) use openless_host_profiles::platform_policy::newline_policy;
use openless_host_profiles::HostProfiles;
pub(crate) const DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");
pub(crate) const BUNDLE_ID: &str = env!("OPENLESS_BUILD_BUNDLE_ID");
pub(crate) const SIWC_SERVICE: &str = concat!(env!("OPENLESS_BUILD_BUNDLE_ID"), ".siwc");

#[cfg(windows)]
pub(crate) fn is_verification() -> bool {
    BUNDLE_ID.starts_with("com.openless.verify.")
}

pub(crate) use openless_core::provider_settings::RETIRED_ASR_PROVIDERS;

pub(crate) fn is_retired_asr_provider(provider: &str) -> bool {
    openless_core::credentials::is_retired_asr_provider(provider, RETIRED_ASR_PROVIDERS)
}

pub(crate) fn platform_capabilities() -> openless_core::PlatformCapabilities {
    platform_profile().capabilities
}

pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
    #[cfg(target_os = "macos")]
    let mut profile = HostProfiles::macos(false);
    #[cfg(windows)]
    let mut profile = HostProfiles::windows();
    profile.local_asr_storage_namespace = DIRECTORY.into();
    profile
}
