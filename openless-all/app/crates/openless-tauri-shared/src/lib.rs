//! Desktop host support shared across OpenLess frontends.

pub mod ask_window;
pub mod asr_local;
pub mod browser_scene;
pub mod capsule;
pub mod coordinator;
pub mod endpoint_security;
pub mod external_url;
pub mod global_hotkey_runtime;
pub mod insertion;
pub mod native_audio_cue;
pub mod persistence;
pub mod recorder;
pub mod remote_server;
pub mod selection;
pub mod shift_translation;
pub mod shortcut_binding;
pub mod style_zip_transfer;
pub mod update_source;
pub mod vocab_card_placement;

#[path = "../../../hosts/profiles/mod.rs"]
mod host_profiles;
