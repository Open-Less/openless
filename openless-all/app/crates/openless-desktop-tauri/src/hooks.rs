//! Platform hook traits bridging the shared Tauri desktop layer to
//! OS-specific host crates (`openless-macos` and `openless-windows`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendEvent, CapsulePayload, OpenLessBackend, SessionId, UserPreferences,
    VoiceActivationStateSnapshot, VoiceEditSnapshot,
};
use openless_tauri_shared::capsule::capsule_style_menu;
use openless_tauri_shared::shortcut_binding::ShortcutPlatformPolicy;
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, WebviewWindow, Window};

pub const ASK_WINDOW_LABEL: &str = "ask-anything";
pub const QA_EVENT_TARGET: &str = "qa";

pub type AppHandleSlot = Arc<Mutex<Option<AppHandle>>>;
pub type BackendSlot = Arc<Mutex<Option<Weak<OpenLessBackend>>>>;

pub fn app_handle_slot() -> AppHandleSlot {
    Arc::new(Mutex::new(None))
}

pub fn backend_slot() -> BackendSlot {
    Arc::new(Mutex::new(None))
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    Restricted,
    /// The current platform has no such permission (e.g. Accessibility on Windows).
    NotApplicable,
    /// No usable microphone input device right now (not a permission problem).
    NoDevice,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapsuleSnapshot {
    #[serde(flatten)]
    pub payload: CapsulePayload,
    pub transcript: String,
    pub sequence: u64,
    pub revision: u64,
    pub payload_revision: u64,
}

/// Platform atomic PIN persistence for LAN remote input.
pub trait PinPersistence: Send + Sync + 'static {
    fn load_or_create_pin_at_path(
        &self,
        path: &Path,
        generate_pin: fn() -> String,
    ) -> std::io::Result<String>;
    fn persist_pin_atomically(&self, path: &Path, pin: &str) -> std::io::Result<()>;
}

/// Narrow coordinator interface consumed by `tauri_events` and shared Tauri commands.
/// Both `macos::coordinator::Coordinator` and `windows::coordinator::Coordinator`
/// implement this trait and register `Arc<dyn DesktopCoordinatorOps>` in Tauri state.
pub trait DesktopCoordinatorOps: Send + Sync + 'static {
    fn backend(&self) -> Arc<OpenLessBackend>;
    fn lock_settings_host(&self) -> parking_lot::MutexGuard<'_, ()>;
    fn apply_hotkey_runtime_change(
        &self,
        change: &openless_core::SettingsValueChange<openless_core::HotkeyRuntimeTarget>,
    ) -> Result<(), String>;
    fn dictation_shortcut_is_busy(&self) -> bool {
        false
    }
    fn try_update_native_dictation_binding(&self) -> Result<(), String>;
    fn hotkey_capability(&self) -> openless_core::shared_types::HotkeyCapability;
    fn set_shortcut_recording_active(&self, active: bool) -> bool;

    fn record_backend_event(&self, event: &BackendEvent);
    fn present_core_capsule(&self, payload: CapsulePayload);
    fn present_core_capsule_if_current(
        &self,
        payload: CapsulePayload,
        expected_epoch: Option<u64>,
    ) -> Option<u64>;
    fn present_voice_activation_feedback(&self, state: &VoiceActivationStateSnapshot);
    fn reset_voice_activation_feedback(&self);
    fn refresh_vocab_suggestion_presentation(&self, has_pending: bool);
    fn show_core_insert_fallback(&self, text: String, reason: &str);
    fn selection_voice_accepts_level(&self, session_id: &str) -> bool;
    fn selection_voice_owns_capsule(&self) -> bool;
    fn sync_capsule_style_from_preferences(&self);
    fn refresh_native_capsule_theme(&self);
    fn set_qa_voice_active(&self, active: bool);

    // Capsule & dictation commands.
    fn capsule_snapshot(&self) -> Option<CapsuleSnapshot>;
    fn set_capsule_transcript_visible(&self, visible: bool) -> Result<(), String>;
    fn set_capsule_picker_menu(
        &self,
        label: String,
        session_id: SessionId,
        open: bool,
        style: bool,
        request_id: Option<String>,
        menu_id: Option<String>,
    ) -> BoxFuture<'_, Result<Option<capsule_style_menu::Owner>, String>>;
    fn stop_less_computer_recording(&self) -> BoxFuture<'_, Result<bool, String>>;
    fn cancel_active_voice(&self) -> BoxFuture<'_, ()>;
    fn handle_window_hotkey_event(
        &self,
        event_type: String,
        key: String,
        code: String,
        repeat: bool,
    ) -> BoxFuture<'_, Result<(), String>>;
    #[cfg(debug_assertions)]
    fn inject_hotkey_click_for_dev(&self) -> BoxFuture<'_, Result<(), String>>;

    // Less Computer / QA panel commands.
    fn dismiss_less_computer(&self) -> BoxFuture<'_, Result<(), String>>;
    fn spawn_host_task(&self, fut: BoxFuture<'static, ()>);
    fn start_less_computer_voice_from_panel(
        &self,
        mode: openless_core::LessComputerVoiceMode,
    ) -> BoxFuture<'_, Result<(), String>>;
    fn stop_less_computer_voice_from_panel(&self, session_id: SessionId) -> Result<(), String>;
    fn cancel_less_computer_voice_from_panel(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'_, Result<(), String>>;
    fn cancel_less_computer_task(&self) -> BoxFuture<'_, Result<(), String>>;
    fn show_less_computer(&self) -> Result<(), String>;

    // Insert fallback card commands.
    fn dismiss_insert_fallback_card(&self);
    fn report_insert_fallback_card_height(
        &self,
        presentation_id: u64,
        height: f64,
    ) -> Result<(), String>;

    // Voice Edit host + session operations.
    fn show_voice_edit(&self) -> Result<(), String>;
    fn hide_voice_edit(&self);
    fn voice_edit_session_can_close(&self, id: Option<SessionId>) -> Result<(), String>;
    fn voice_edit_session_snapshot(&self) -> Option<VoiceEditSnapshot>;
    fn start_voice_edit_session(&self) -> BoxFuture<'_, Result<VoiceEditSnapshot, String>>;
    fn finish_voice_edit_dictation(
        &self,
        id: SessionId,
    ) -> BoxFuture<'_, Result<VoiceEditSnapshot, String>>;
    fn start_voice_edit_instruction(
        &self,
        id: SessionId,
    ) -> BoxFuture<'_, Result<VoiceEditSnapshot, String>>;
    fn finish_voice_edit_instruction(
        &self,
        id: SessionId,
    ) -> BoxFuture<'_, Result<VoiceEditSnapshot, String>>;
    fn commit_voice_edit_session(
        &self,
        id: SessionId,
    ) -> BoxFuture<'_, Result<VoiceEditSnapshot, String>>;
    fn cancel_voice_edit_session(
        &self,
        id: Option<SessionId>,
    ) -> BoxFuture<'_, Result<Option<VoiceEditSnapshot>, String>>;
}

/// Platform host hooks invoked by shared desktop Tauri modules.
pub trait DesktopHostHooks: Send + Sync + 'static {
    /// Host crate version (`env!("CARGO_PKG_VERSION")`), never `openless-desktop-tauri`'s `0.1.0`.
    fn app_version(&self) -> &'static str;
    fn shortcut_policy(&self) -> ShortcutPlatformPolicy;
    fn open_path_in_file_manager(&self, path: &Path) -> Result<(), String>;
    fn refresh_tray_microphone_menu(&self, app: &AppHandle) -> Result<(), String>;
    fn log_dir_path(&self) -> PathBuf;
    fn capture_frontmost_app(&self) -> Option<String>;
    fn copy_text_to_clipboard(&self, text: &str) -> Result<(), String>;
    fn retire_dictation_references(&self, session_id: SessionId);
    fn hide_less_computer_surface(&self, app: &AppHandle);
    fn show_main_window(&self, app: &AppHandle);

    fn on_startup_preferences(&self, _prefs: &UserPreferences) {}
    fn apply_windows_keyboard(
        &self,
        _target: &openless_core::WindowsKeyboardRuntimeTarget,
    ) -> Result<(), String> {
        Ok(())
    }
    fn sync_low_latency_capture(&self, _prefs: &UserPreferences) {}
    fn windows_ime_status(&self) -> openless_core::shared_types::WindowsImeStatus {
        openless_core::shared_types::WindowsImeStatus {
            state: openless_core::shared_types::WindowsImeInstallState::NotWindows,
            using_tsf_backend: false,
            message: "Windows TSF IME backend is only available on Windows".into(),
            dll_path: None,
        }
    }
    fn native_dictation_primary(&self) -> Option<&'static str> {
        None
    }
    fn focus_chat_panel_keyboard(&self, window: &Window) -> Result<(), String> {
        window.set_focus().map_err(|e| e.to_string())
    }
    fn voice_edit_open_on_blocking_pool(&self) -> bool {
        false
    }
    fn refresh_voice_activation_after_sherpa_download(&self) -> bool {
        false
    }
    fn ask_capsule_action(
        &self,
        _window: &WebviewWindow,
        _session_id: Option<&str>,
        _cancel: bool,
    ) -> bool {
        false
    }
    fn activity_app_icons(
        &self,
        _app: AppHandle,
        _names: Vec<String>,
        _recorded_apps: Vec<(String, String)>,
    ) -> BoxFuture<'static, BTreeMap<String, String>> {
        Box::pin(async { BTreeMap::new() })
    }
    fn input_app_icons(
        &self,
        _app: AppHandle,
        _apps: Vec<openless_core::app_style_routing::InputApp>,
    ) -> BoxFuture<'static, BTreeMap<String, String>> {
        Box::pin(async { BTreeMap::new() })
    }

    // Credentials / local ASR policy hooks.
    fn siwc_service(&self) -> Option<Arc<openless_core::siwc::SiwcService>> {
        None
    }
    fn is_unsupported_asr_provider(&self, _provider: &str) -> bool {
        false
    }

    fn reject_retired_macos_asr_in_directory(&self) -> bool {
        false
    }
    fn apple_speech_supported(&self) -> bool {
        false
    }
    fn foundry_local_supported(&self) -> bool {
        false
    }
    fn sherpa_local_supported(&self) -> bool {
        false
    }
    fn experimental_asr_available(
        &self,
        _model: openless_core::experimental_asr::ExperimentalAsrModel,
    ) -> bool {
        false
    }

    // Permissions / external URL hooks.
    fn open_external_url(&self, url: &str) -> Result<(), String> {
        openless_tauri_shared::external_url::open_external_url(url, |_| {
            Err("native external URL fallback is unavailable".to_string())
        })
    }
    fn before_request_accessibility(&self) {}
    fn open_system_settings(&self, _pane: &str) -> Result<(), String> {
        Err("desktop host hooks are not initialized".to_string())
    }
}

struct DefaultDesktopHostHooks;

impl DesktopHostHooks for DefaultDesktopHostHooks {
    fn app_version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn shortcut_policy(&self) -> ShortcutPlatformPolicy {
        ShortcutPlatformPolicy::macos("MacDictationKey")
    }

    fn open_path_in_file_manager(&self, _path: &Path) -> Result<(), String> {
        Err("desktop host hooks are not initialized".to_string())
    }

    fn refresh_tray_microphone_menu(&self, _app: &AppHandle) -> Result<(), String> {
        Ok(())
    }

    fn log_dir_path(&self) -> PathBuf {
        std::env::temp_dir()
    }

    fn capture_frontmost_app(&self) -> Option<String> {
        None
    }

    fn copy_text_to_clipboard(&self, _text: &str) -> Result<(), String> {
        Err("desktop host hooks are not initialized".to_string())
    }

    fn retire_dictation_references(&self, _session_id: SessionId) {}

    fn hide_less_computer_surface(&self, _app: &AppHandle) {}

    fn show_main_window(&self, _app: &AppHandle) {}
}

struct DefaultPinPersistence;

impl PinPersistence for DefaultPinPersistence {
    fn load_or_create_pin_at_path(
        &self,
        _path: &Path,
        generate_pin: fn() -> String,
    ) -> std::io::Result<String> {
        Ok(generate_pin())
    }

    fn persist_pin_atomically(&self, _path: &Path, _pin: &str) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "pin persistence hooks are not initialized",
        ))
    }
}

static DESKTOP_HOST_HOOKS: OnceLock<Arc<dyn DesktopHostHooks>> = OnceLock::new();
static PIN_PERSISTENCE: OnceLock<Arc<dyn PinPersistence>> = OnceLock::new();

pub fn install_desktop_hooks(
    host: Arc<dyn DesktopHostHooks>,
    pin_persistence: Arc<dyn PinPersistence>,
) {
    let _ = DESKTOP_HOST_HOOKS.set(host);
    let _ = PIN_PERSISTENCE.set(pin_persistence);
}

pub fn hooks() -> &'static dyn DesktopHostHooks {
    static FALLBACK: DefaultDesktopHostHooks = DefaultDesktopHostHooks;
    DESKTOP_HOST_HOOKS
        .get()
        .map(|h| h.as_ref())
        .unwrap_or(&FALLBACK)
}

pub fn pin_persistence() -> &'static dyn PinPersistence {
    static FALLBACK: DefaultPinPersistence = DefaultPinPersistence;
    PIN_PERSISTENCE
        .get()
        .map(|p| p.as_ref())
        .unwrap_or(&FALLBACK)
}
