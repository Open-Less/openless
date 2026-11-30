//! Run the production mouse monitor without loading Tauri's ASR native DLLs.
mod types {
    pub use openless_core::shared_types::ShortcutBinding;
}

mod shortcut_binding {
    pub use openless_core::binding_requires_mouse_hook;
}

#[allow(dead_code)]
#[path = "../src/combo_events.rs"]
mod combo_hotkey;

#[allow(dead_code)]
#[path = "../src/mouse_dictation.rs"]
mod mouse_dictation;
