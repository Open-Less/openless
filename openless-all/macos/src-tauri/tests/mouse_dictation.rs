//! Exercise the mouse gesture state machine with the host event types.
mod types {
    pub use openless_core::shared_types::ShortcutBinding;
}

mod shortcut_binding {
    pub use openless_core::binding_requires_mouse_hook;
}

use openless_macos_lib::combo_hotkey;

#[allow(dead_code)]
#[path = "../src/mouse_dictation.rs"]
mod mouse_dictation;
