mod types {
    pub use openless_core::shared_types::ShortcutBinding;
}

mod shortcut_binding {
    pub use openless_core::binding_requires_mouse_hook;
}

#[allow(dead_code)]
#[path = "../../src/mobile_stubs/combo_hotkey.rs"]
mod combo_hotkey;

#[allow(dead_code)]

#[allow(dead_code)]
#[path = "../../src/mouse_dictation.rs"]
mod mouse_dictation;
