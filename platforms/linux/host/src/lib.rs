pub const INSTALL_DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");

pub mod ask_target;
mod audio;
pub mod notifications;
pub mod portal_context;
pub mod activation;
pub mod sandbox_secret;
mod commit_epoch;
pub mod foreign_toplevel;
pub mod ibus;
pub mod remote_desktop;
pub mod session_lifecycle;
mod audio_cue;
mod audio_player;
mod backend;
pub mod local_asr;
mod capabilities;
pub mod permissions;
mod credentials;
#[cfg(target_os = "linux")]
mod systemd_credentials;
#[cfg(target_os = "linux")]
mod secret_backend;
#[cfg(target_os = "linux")]
mod passive_secret;
#[cfg(target_os = "linux")]
mod session_bus;
mod desktop;
mod clipboard;
pub mod dictation_references;
mod fcitx5;
#[cfg(target_os = "linux")]
mod active_window;
#[cfg(target_os = "linux")]
mod clipboard_fallback;
#[cfg(target_os = "linux")]
mod portal_picker;
#[cfg(target_os = "linux")]
mod text_access;
#[cfg(any(target_os = "linux", test))]
mod insertion_receipt;
#[cfg(target_os = "linux")]
mod native_insertion;
#[cfg(target_os = "linux")]
mod global_shortcuts;
#[cfg(target_os = "linux")]
mod x11_hotkeys;
#[cfg(target_os = "linux")]
pub use active_window::{active_app_metadata, detect_active_input_app, detect_active_program, window_inventory, ActiveApp};
#[cfg(target_os = "linux")]
pub use clipboard_fallback::{
    clipboard_candidates, clipboard_tool_present, copy_to_system_clipboard, read_primary_selection, ClipboardBackend,
};
#[cfg(target_os = "linux")]
pub use portal_picker::{decode_file_uri, pick_via_portal, PortalPickerError, PortalPickerMode};
#[cfg(target_os = "linux")]
pub use global_shortcuts::GlobalShortcuts;
#[cfg(target_os = "linux")]
pub use x11_hotkeys::{should_enable_x11_fallback, X11HotkeyListener};
#[cfg(target_os = "linux")]
pub use text_access::{EditableField, EditableSelection, TextAccess};
#[cfg(target_os = "linux")]
pub use native_insertion::LinuxTextInserter;
mod host_actions;
mod host_context;
mod hotkeys;
mod i18n;
pub mod linux_access;
mod logging;
#[cfg(test)]
mod preference_patch;
mod qa;
mod recordings;
mod remote_input;
mod resources;
mod selection;
mod settings;
mod siwc;
mod tray;
pub mod update_check;

pub use audio::LinuxCpalRecorder;
#[cfg(target_os = "linux")]
pub use audio::{list_loopback_devices, start_reference_capture, MicrophoneMonitor, ReferenceCapture};
pub use audio_cue::{play_cue_start, play_cue_stop, play_terminal_cue, TerminalCue};
#[cfg(target_os = "linux")]
pub use audio_cue::CueTone;
pub use audio_player::ClipPlayer;
pub use backend::{
    default_linux_platform_profile, install_host_ports, linux_platform_profile,
    LinuxBackendBuilder, LinuxBackendRuntime,
};
pub use capabilities::{
    LinuxCapabilitySnapshot, LinuxDesktopSession, LinuxDiscovery, LinuxPlatformApi, LinuxPlatformState,
};
pub use permissions::{open_permission_settings_async, SettingsLaunchOutcome};
pub use credentials::LinuxCredentialStore;
pub use desktop::{
    atomic_save, notify, notify_replacing, NotificationHandle, open_external, open_local_file, validate_save_path, AutostartManager,
    DesktopError, Notification,
};
#[cfg(target_os = "linux")]
pub use fcitx5::{prepare_fcitx5, plugin_diagnostics, shortcut_capture_lease};
pub use fcitx5::{
    available as fcitx5_available, owner as fcitx5_owner, commit_text as fcitx5_commit_text,
    copy_to_clipboard as fcitx5_copy_to_clipboard,
    ensure_plugin_installed as ensure_fcitx5_plugin_installed, reload_fcitx5_if_plugin_updated,
    reload_running_fcitx5, selection_text as fcitx5_selection_text,
    set_recording_enter_finish as fcitx5_set_recording_enter_finish,
    surrounding_text as fcitx5_surrounding_text,
    Fcitx5TextInserter, FcitxPluginInstallPlan, FcitxPluginStatus, SurroundingText,
};
pub use host_actions::LinuxHostActions;

pub use hotkeys::{Fcitx5HotkeyListener, LinuxHotkeyEvent};

pub use i18n::{
    fmt_catalog as fmt_l10n, provider_error_text, tr_catalog as tr_l10n, Lang, LocalePref, LANGS,
};
pub use logging::{
    export_error_log, export_error_logs, init_file_logger, level_name, log_path, read_log_level,
    write_log_level,
};
pub use openless_core::contract::*;
pub use recordings::{read_recording_wav, recording_path, recording_pcm, RecordingError};
pub use resources::{
    LinuxPackageKind, LinuxResourceLayout, LinuxResourceResolver, FCITX_PLUGIN_CONFIG,
    FCITX_PLUGIN_LIBRARY,
};
pub use selection::LinuxSelectionRuntime;
pub use settings::{
    is_bare_modifier_binding, shortcut_display_label, shortcut_to_raw, Fcitx5HotkeyApplyStatus,
    LinuxSettingsEffects, LinuxSettingsRuntime,
};
pub use tray::{LinuxTray, TrayCommand, TrayError, TrayMicrophone, TrayStyle};
