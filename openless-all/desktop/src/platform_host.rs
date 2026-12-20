#[cfg_attr(
    target_os = "macos",
    path = "../../macos/host/src/activity_app_icons.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../windows/host/src/activity_app_icons.rs"
)]
pub(crate) mod activity_app_icons;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/asr/mod.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/asr/mod.rs")]
pub(crate) mod asr;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/audio_mute.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/audio_mute.rs")]
pub(crate) mod audio_mute;
#[cfg_attr(
    target_os = "macos",
    path = "../../macos/host/src/host_document/mod.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../windows/host/src/host_document/mod.rs"
)]
pub(crate) mod host_document;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/hotkey.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/hotkey.rs")]
pub(crate) mod hotkey;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/insertion.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/insertion.rs")]
pub(crate) mod insertion;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/issue1266_debug.rs")]
#[cfg_attr(
    target_os = "windows",
    path = "../../windows/host/src/issue1266_debug.rs"
)]
pub(crate) mod issue1266_debug;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/permissions.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/permissions.rs")]
pub(crate) mod permissions;
#[cfg_attr(target_os = "macos", path = "../../macos/host/src/selection.rs")]
#[cfg_attr(target_os = "windows", path = "../../windows/host/src/selection.rs")]
pub(crate) mod selection;
#[cfg_attr(
    target_os = "macos",
    path = "../../macos/host/src/unicode_keystroke.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../windows/host/src/unicode_keystroke.rs"
)]
pub(crate) mod unicode_keystroke;

#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/ax.rs"]
pub(crate) mod ax;
#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/browser_scene/mod.rs"]
pub(crate) mod browser_scene;
#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/event_tap.rs"]
pub(crate) mod event_tap;
#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/macos_dictation_key.rs"]
pub(crate) mod macos_dictation_key;
#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/macos_mic_mode.rs"]
pub(crate) mod macos_mic_mode;
#[cfg(target_os = "macos")]
#[path = "../../macos/host/src/macos_streaming_input.rs"]
pub(crate) mod macos_streaming_input;

#[cfg(target_os = "windows")]
#[path = "../../windows/host/src/windows_ime_ipc.rs"]
pub(crate) mod windows_ime_ipc;
#[cfg(windows)]
#[path = "../../windows/host/src/windows_ime_profile.rs"]
pub(crate) mod windows_ime_profile;
#[cfg(target_os = "windows")]
#[path = "../../windows/host/src/windows_ime_protocol.rs"]
pub(crate) mod windows_ime_protocol;
#[cfg(target_os = "windows")]
#[path = "../../windows/host/src/windows_ime_session.rs"]
pub(crate) mod windows_ime_session;

