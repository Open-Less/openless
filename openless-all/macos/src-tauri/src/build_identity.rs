//! Installation namespaces are fixed in the binary, independent of launch environment.
pub(crate) const DEV: bool = cfg!(feature = "dev-build");
pub(crate) const DIRECTORY: &str = if DEV { "OpenLess Dev" } else { "OpenLess" };
pub(crate) const BUNDLE_ID: &str = if DEV {
    "com.openless.app.dev"
} else {
    "com.openless.app"
};
pub(crate) const SIWC_SERVICE: &str = if DEV {
    "com.openless.app.dev.siwc"
} else {
    "com.openless.app.siwc"
};
pub(crate) const UPDATES_ENABLED: bool = !DEV;

// Temporary product hold. Keep native window, shortcut and request gates aligned.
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
    let mut profile = openless_core::PlatformProfile::macos(DEV);
    profile.capabilities.supports_auto_update &= UPDATES_ENABLED;
    profile
}

#[cfg(test)]
mod tests {
    #[test]
    fn ask_anything_is_temporarily_disabled_in_every_channel() {
        for (prerelease, build) in [
            ("dev.noask.1", ""),
            ("Beta.2", "build.noask.20261123"),
            ("", ""),
            ("Dev.1", ""),
            ("dev.1", ""),
            ("Beta.2", "build.20261123"),
        ] {
            assert!(!super::ask_anything_available_for_version(
                prerelease, build
            ));
        }
    }
}
