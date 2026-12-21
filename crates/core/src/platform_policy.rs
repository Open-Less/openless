//! Host-owned interpretation of legacy native identities and settings.
//! Install before constructing repositories. Like the filesystem port, this
//! immutable process-wide adapter cannot change underneath active sessions.
use crate::{
    app_catalog::CatalogClient,
    app_style_routing::InputApp,
    input_scene::ApplicationRule,
    settings::WindowsKeyboardRuntimeTarget,
    shared_types::{MacosNewlineMode, UserPreferences},
};
use std::sync::{Arc, OnceLock};

pub trait PlatformPolicy: Send + Sync {
    fn application_rules(&self) -> &'static [ApplicationRule];
    fn recognize(&self, app: &InputApp) -> Option<&'static ApplicationRule>;
    fn catalog_matches(&self, client: &CatalogClient, app: &InputApp) -> bool;
    fn insertion_newline(
        &self,
        configured: MacosNewlineMode,
        front_app: Option<&str>,
    ) -> MacosNewlineMode;
    fn keyboard_target(&self, preferences: &UserPreferences) -> WindowsKeyboardRuntimeTarget;
}
static POLICY: OnceLock<Arc<dyn PlatformPolicy>> = OnceLock::new();
pub fn install(policy: Arc<dyn PlatformPolicy>) -> Result<(), Arc<dyn PlatformPolicy>> {
    POLICY.set(policy)
}

#[cfg(not(any(test, feature = "test-filesystem")))]
struct DataOnlyPolicy;
#[cfg(not(any(test, feature = "test-filesystem")))]
impl PlatformPolicy for DataOnlyPolicy {
    fn application_rules(&self) -> &'static [ApplicationRule] {
        &[]
    }
    fn recognize(&self, _: &InputApp) -> Option<&'static ApplicationRule> {
        None
    }
    fn catalog_matches(&self, _: &CatalogClient, _: &InputApp) -> bool {
        false
    }
    fn insertion_newline(&self, configured: MacosNewlineMode, _: Option<&str>) -> MacosNewlineMode {
        configured
    }
    fn keyboard_target(&self, _: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
        WindowsKeyboardRuntimeTarget {
            tsf_selected: false,
            openless_language_profile_enabled: true,
        }
    }
}
pub(crate) fn policy() -> &'static dyn PlatformPolicy {
    if let Some(policy) = POLICY.get() {
        return policy.as_ref();
    }
    #[cfg(any(test, feature = "test-filesystem"))]
    {
        &test_policy::HostPlatformPolicy
    }
    #[cfg(not(any(test, feature = "test-filesystem")))]
    {
        &DataOnlyPolicy
    }
}
#[cfg(test)]
use crate::host_profiles::platform_policy as test_policy;
#[cfg(all(not(test), feature = "test-filesystem"))]
#[path = "../../../platforms/shared/platform_policy.rs"]
mod test_policy;
