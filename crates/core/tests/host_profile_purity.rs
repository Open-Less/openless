use openless_core::{app_style_routing::InputApp, input_scene, PlatformProfile};
use openless_host_profiles::HostProfiles;

#[test]
fn constructing_host_profiles_does_not_register_process_policy() {
    let safari = InputApp::macos("com.apple.Safari", None).unwrap();
    assert!(input_scene::recognize(&safari).is_none());

    let check = |platform: &str, _profile: PlatformProfile| {
        assert!(
            input_scene::recognize(&safari).is_none(),
            "constructing the {platform} profile installed a process policy"
        );
    };
    check("macOS", HostProfiles::macos(false));
    check("macOS Dev", HostProfiles::macos(true));
    check("Windows", HostProfiles::windows());
    check("Linux", HostProfiles::linux());
    check("Android", HostProfiles::android(false));
    check("Android with local ASR", HostProfiles::android(true));
    check("iOS", HostProfiles::ios());
    check("Harmony", HostProfiles::harmony());
}
