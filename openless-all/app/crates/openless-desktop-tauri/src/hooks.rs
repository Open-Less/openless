//! Platform hook traits bridging the shared Tauri desktop layer to
//! OS-specific host crates (`openless-macos` and `openless-windows`).

use std::path::Path;
use std::sync::{Arc, OnceLock, Weak};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendEvent, CapsulePayload, OpenLessBackend, SessionId, UserPreferences,
    VoiceActivationStateSnapshot, VoiceEditSnapshot,
};
use parking_lot::Mutex;
use tauri::AppHandle;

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
    fn open_path_in_file_manager(&self, path: &Path) -> Result<(), String>;
    fn refresh_tray_microphone_menu(&self, app: &AppHandle) -> Result<(), String>;
    fn retire_dictation_references(&self, session_id: SessionId);
    fn hide_less_computer_surface(&self, app: &AppHandle);
    fn show_main_window(&self, app: &AppHandle);

    fn on_startup_preferences(&self, _prefs: &UserPreferences) {}
    fn voice_edit_open_on_blocking_pool(&self) -> bool {
        false
    }
    fn refresh_voice_activation_after_sherpa_download(&self) -> bool {
        false
    }
}

struct DefaultDesktopHostHooks;

impl DesktopHostHooks for DefaultDesktopHostHooks {
    fn app_version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn open_path_in_file_manager(&self, _path: &Path) -> Result<(), String> {
        Err("desktop host hooks are not initialized".to_string())
    }

    fn refresh_tray_microphone_menu(&self, _app: &AppHandle) -> Result<(), String> {
        Ok(())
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
