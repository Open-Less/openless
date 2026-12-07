//! Production native keyboard dispatch and pure gesture tests, without Tauri/model runtimes.
#![allow(dead_code)]
#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;
mod types {
    pub use openless_core::shared_types::{
        HotkeyAdapterKind, HotkeyBinding, HotkeyCapability, HotkeyInstallError, HotkeyMode,
        HotkeyTrigger, ShortcutBinding,
    };
}

#[path = "../src/shortcut_binding.rs"]
mod shortcut_binding;

mod macos_dictation_key {
    pub const PRIMARY: &str = "MacDictationKey";
}

mod selection {
    // Selection capture is unrelated to keyboard classification in this test harness.
    pub fn prefetch_selection_workspace_capture() {}
}

extern crate self as tauri;

pub mod async_runtime {
    pub use tokio::spawn;
}

#[path = "support/translation_ask_host.rs"]
mod ask_window;
// Other platforms retain the stock route; no window/device runtime is needed.

mod unicode_keystroke {
    pub fn is_secure_input_enabled() -> bool {
        false
    }
}
mod host_document {
    pub mod macos {
        pub fn record_learning_key(_: i64, _: u64, _: bool) {}
    }
}
use openless_macos_lib::combo_hotkey;
mod build_identity {
    // Exercise the Ask keyboard route in this harness while Ask Anything is
    // temporarily held back in production builds; tests without an active
    // Desktop runtime still revert to the stock route via `RUNTIME.get()`.
    pub(crate) fn ask_anything_available() -> bool {
        true
    }

    // Mirror the host profile without linking the crate-private module.
    pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
        crate::host_profiles::HostProfiles::macos(false)
    }
}
#[path = "../src/hotkey.rs"]
mod hotkey;
#[path = "../src/side_aware_combo.rs"]
mod side_aware_combo;
use openless_tauri_shared::capsule::capsule_style_menu;

#[tokio::test]
async fn skip_auto_style_held_recording_key_uses_real_ask_keyboard_route() {
    let _guard = side_aware_combo::TEST_MONITOR_LOCK.lock().await;
    let desktop = std::sync::Arc::new(ask_window::Desktop::default());
    ask_window::install_test_runtime(&desktop);
    ask_window::hotkey::set_binding(
        &types::ShortcutBinding {
            primary: "RightOption".into(),
            modifiers: vec![],
        },
        types::HotkeyMode::Hold,
    );
    hotkey::platform::tests::skip_auto_style_mac_held_ask_controller();
    // Drop desktop: subsequent cases revert to the stock route.
}

#[test]
fn style_menu_native_callback_preserves_key_pairs_across_open_close_and_cancel() {
    hotkey::platform::tests::style_menu_real_callback_preserves_key_pairs_across_open_close_and_cancel();
}
