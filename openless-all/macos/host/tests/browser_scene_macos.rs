//! Verify native scene admission without a GUI session or Accessibility grant.
#![allow(dead_code)]
#[path = "../src/ax.rs"]
mod ax;
use openless_desktop_host::browser_scene::observation;
#[path = "../src/browser_scene/macos.rs"]
mod native_scene;

#[test]
fn missing_metadata_grant_skips_native_reads() {
    let result = unsafe {
        native_scene::enrich(
            1,
            openless_core::input_scene::BrowserFamily::Safari,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            openless_core::browser_scene::SceneAuthorization {
                app_metadata: false,
                browser_metadata: false,
                selected_text: false,
                epoch: 0,
            },
            true,
            || panic!("no native focus verification before authorization"),
        )
    };
    assert!(result.is_none());
}
