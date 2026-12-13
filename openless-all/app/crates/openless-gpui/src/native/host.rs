pub(crate) use openless_core::{net, polish, shared_types as types};
pub(crate) use openless_tauri_shared::{
    capsule::capsule_style_menu, global_hotkey_runtime, vocab_card_placement,
};

#[cfg(target_os = "windows")]
#[path = "../../../../../windows/src-tauri/src"]
mod platform {
    pub(crate) mod audio_mute;
    pub(crate) mod build_identity;
    pub(crate) mod combo_hotkey;
    pub(crate) mod dictation_references;
    pub(crate) mod host_document;
    pub(crate) mod hotkey;
    pub(crate) mod insertion;
    pub(crate) mod mouse_dictation;
    pub(crate) mod persistence;
    pub(crate) mod recorder;
    pub(crate) mod selection;
    pub(crate) mod shortcut_binding;
    pub(crate) mod side_aware_combo;
    pub(crate) mod windows_ime_ipc;
    pub(crate) mod windows_ime_protocol;
    pub(crate) mod windows_ime_session;
}

#[cfg(target_os = "macos")]
#[path = "../../../../../macos/src-tauri/src"]
mod platform {
    pub(crate) mod audio_mute;
    pub(crate) mod browser_scene;
    pub(crate) mod build_identity;
    pub(crate) mod combo_hotkey;
    pub(crate) mod dictation_references;
    pub(crate) mod host_document;
    pub(crate) mod hotkey;
    pub(crate) mod insertion;
    pub(crate) mod macos_dictation_key;
    pub(crate) mod macos_mic_mode;
    pub(crate) mod macos_streaming_input;
    pub(crate) mod mouse_dictation;
    pub(crate) mod persistence;
    pub(crate) mod recorder;
    pub(crate) mod selection;
    pub(crate) mod shortcut_binding;
    pub(crate) mod side_aware_combo;
}

pub(crate) use platform::*;
#[cfg(target_os = "windows")]
#[path = "windows/activity_app_icons.rs"]
pub(crate) mod activity_app_icons;
#[cfg(target_os = "windows")]
#[path = "windows/asr.rs"]
pub(crate) mod asr;
#[cfg(target_os = "macos")]
#[path = "macos/asr.rs"]
pub(crate) mod asr;
#[cfg(target_os = "windows")]
#[path = "windows/permissions.rs"]
pub(crate) mod permissions;
#[cfg(target_os = "macos")]
#[path = "macos/permissions.rs"]
pub(crate) mod permissions;
#[cfg(target_os = "windows")]
#[path = "windows/unicode_keystroke.rs"]
pub(crate) mod unicode_keystroke;
#[cfg(target_os = "macos")]
#[path = "macos/unicode_keystroke.rs"]
pub(crate) mod unicode_keystroke;
