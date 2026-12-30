pub const INSTALL_DIRECTORY: &str = env!("OPENLESS_BUILD_DIRECTORY");

pub use openless_core::{
    BackendError, BackendErrorCode, BackendEvent, BackendSnapshot, CliDispatchOutcome, CliIntent,
    DictationHotkeyEdge, DictationPhase, DictationStartOptions, EventRecvError, EventSubscription,
    HostAction, LessComputerVoiceMode, OpenLessBackend, SelectionPolishRequest, SettingsRuntime,
    SettingsUpdateOptions, SettingsUpdateOutcome, UserPreferences,
};

pub mod ask_target;
pub mod backend_options;
mod audio;
mod mpris;
pub mod notifications;
pub mod portal_context;
pub mod activation;
#[cfg(target_os = "linux")]
mod capability_matrix;
#[cfg(target_os = "linux")]
pub use capability_matrix::{input_status, matrix as capability_matrix};
pub mod sandbox_secret;
mod commit_epoch;
pub mod floating_window;
pub mod foreign_toplevel;
#[cfg(target_os = "linux")]
pub mod audio_devices;
pub mod ibus;
pub mod remote_desktop;
pub mod session_lifecycle;
mod audio_cue;
mod audio_mute;
mod audio_player;
mod backend;
pub mod local_asr;
#[cfg(all(target_os = "linux", feature = "local-asr"))]
mod voice_activation;
#[cfg(all(target_os = "linux", feature = "local-asr"))]
pub use voice_activation::LinuxVoiceActivationRuntime;
mod capabilities;
mod routes;
pub use routes::insertion_sent_for;
mod credentials;
#[cfg(target_os = "linux")]
mod systemd_credentials;
#[cfg(target_os = "linux")]
mod secret_backend;
#[cfg(target_os = "linux")]
mod passive_secret;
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
#[cfg(target_os = "linux")]
mod native_insertion;
#[cfg(target_os = "linux")]
mod global_shortcuts;
#[cfg(target_os = "linux")]
mod x11_hotkeys;
#[cfg(target_os = "linux")]
pub use active_window::{
    active_app_backend_priority, active_app_metadata, active_app_metadata_with_priority,
    detect_active_input_app, detect_active_program, window_inventory, ActiveApp,
    ActiveAppBackendPriorityHandle,
};
#[cfg(target_os = "linux")]
pub use clipboard_fallback::{
    clipboard_candidates, clipboard_tool_present, copy_to_system_clipboard, read_primary_selection, ClipboardBackend,
};
#[cfg(target_os = "linux")]
pub use portal_picker::{decode_file_uri, pick_via_portal, PortalPickerError, PortalPickerMode};
#[cfg(target_os = "linux")]
pub use global_shortcuts::GlobalShortcuts;
#[cfg(target_os = "linux")]
pub use x11_hotkeys::{should_enable_x11_fallback, x11_channel_applicable, X11HotkeyListener};
#[cfg(target_os = "linux")]
pub use floating_window::{
    floating_backend, floating_backend_for_environment, floating_backend_with_priority,
    overlay_backend_priority, FloatingBackend, OverlayBackendPriorityHandle,
};
#[cfg(target_os = "linux")]
pub use text_access::{EditableField, EditableSelection, TextAccess};
#[cfg(target_os = "linux")]
pub use native_insertion::{InsertionBackendPriorityHandle, LinuxTextInserter};
mod host_actions;
mod host_context;
mod hotkeys;
mod i18n;
pub mod linux_access;
pub mod local_hotkeys;
mod logging;
mod preference_patch;
mod qa;
mod recordings;
mod remote_input;
mod resources;
mod runtime;
mod selection;
mod settings;
mod single_instance;
mod siwc;
mod tray;
pub mod update_check;

pub use audio::LinuxCpalRecorder;
#[cfg(target_os = "linux")]
pub use audio::{StandbyCaptureHandle, StandbyTap};
#[cfg(target_os = "linux")]
pub use audio::{list_loopback_devices, start_reference_capture, MicrophoneMonitor, ReferenceCapture};
pub use audio_cue::{play_cue_start, play_cue_stop, play_terminal_cue, terminal_start_cue, TerminalCue};
#[cfg(target_os = "linux")]
pub use audio_cue::CueTone;
pub use audio_mute::AudioMuteGuard;
pub use audio_player::ClipPlayer;
pub use backend::{
    default_linux_platform_profile, linux_platform_profile, LinuxBackendBuilder, LinuxBackendRuntime,
};
pub use capabilities::{
    LinuxCapabilitySnapshot, LinuxDesktopSession, LinuxPlatformApi,
};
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
    set_hotkeys as set_fcitx5_hotkeys, surrounding_text as fcitx5_surrounding_text,
    Fcitx5TextInserter, FcitxPluginInstallPlan, FcitxPluginStatus, SurroundingText,
};
pub use host_actions::LinuxHostActions;

pub use hotkeys::{
    shared_hotkey_deduplicator, Fcitx5HotkeyListener, HotkeyDedupeKey, LinuxHotkeyDeduplicator,
    LinuxHotkeyEvent, SharedHotkeyDeduplicator, HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW,
};

/// Register the runtime's shared `TextAccess` so the default host-context
/// and hand-edit-observation adapters can fall back to AT-SPI cursor reads
/// when fcitx5 surrounding text is unavailable (see `host_context`).
/// Called once by the Linux runtime at startup; harmless to call again
/// (the newest registration wins, e.g. in tests).
pub fn register_shared_text_access(access: std::sync::Arc<TextAccess>) {
    crate::text_access::register_shared(access);
}

/// Cursor-context read for diagnostics entry points: fcitx5 surrounding
/// text first, falling back to AT-SPI when the IME yields nothing
/// (`CompositeSurrounding`).
pub fn cursor_context_surrounding_text() -> Result<Option<SurroundingText>, BackendError> {
    crate::host_context::SurroundingReader::read(
        &crate::host_context::CompositeSurrounding,
    )
}

pub fn fcitx5_plugin_installed() -> bool {
    fcitx5::plugin_available()
}

pub use i18n::{
    fmt_catalog as fmt_l10n, provider_error_text, tr_catalog as tr_l10n, Lang, LocalePref, LANGS,
};
pub use local_hotkeys::{
    next_local_press_id, plugin_event_hotkey, style_pack_raw, translation_hotkey_event,
    HotkeyDeduplicator, LocalHotkey, LocalHotkeyEdge, LocalHotkeyEdgeKind, HOTKEY_DEDUPE_WINDOW,
};
pub use logging::{
    export_error_log, export_error_logs, init_file_logger, level_name, log_path, read_log_level,
    write_log_level,
};
pub use openless_core::contract::*;
pub use preference_patch::patch_preferences;
pub use recordings::{read_recording_wav, recording_path, recording_pcm, RecordingError};
pub use resources::{
    LinuxPackageKind, LinuxResourceLayout, LinuxResourceResolver, FCITX_PLUGIN_CONFIG,
    FCITX_PLUGIN_LIBRARY,
};
pub use runtime::{LinuxNativeRuntime, LinuxRuntimePumpResult};
pub use selection::{selection_backend_priority, LinuxSelectionRuntime, SelectionBackendPriorityHandle};
pub use settings::{
    is_bare_modifier_binding, shortcut_display_label, shortcut_to_raw, LinuxSettingsEffects, LinuxSettingsRuntime,
};
pub use single_instance::{
    LinuxLaunchIntent, SingleInstanceBroker, SingleInstanceGuard, SingleInstanceRole,
};
pub use tray::{LinuxTray, TrayCommand, TrayError, TrayMicrophone, TrayStyle};

struct LessComputerRecordingSink;

impl openless_core::RecordingControlSink for LessComputerRecordingSink {
    fn request(
        &self,
        _session_id: openless_core::SessionId,
        _action: openless_core::RecordingControlAction,
    ) -> Result<(), BackendError> {
        Ok(())
    }
}

pub struct LinuxHost {
    backend: std::sync::Arc<OpenLessBackend>,
    settings_runtime: std::sync::Arc<dyn SettingsRuntime>,
    translation_pending: std::sync::atomic::AtomicBool,
    less_computer_session: std::sync::Mutex<
        Option<openless_core::LessComputerVoiceSession>,
    >,
    /// Cross-channel hotkey dedupe for this dispatch surface: with fcitx5,
    /// portal and X11 channels concurrently armed, one physical press can
    /// be delivered twice; repeats inside 120ms are dropped here.
    hotkey_dedupe: SharedHotkeyDeduplicator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventDrainOutcome {
    Idle { processed: usize },
    Lagged { processed: usize, dropped: u64 },
    Closed { processed: usize },
}


/// Probe the live Wayland registry for `zwlr_layer_shell_v1` without creating
/// any surface. Returns `None` when no registry could be read (no display,
/// connect failure); callers treat that like "not advertised" and use the
/// xdg-toplevel floating fallback instead of ever falling back to XWayland.
#[cfg(target_os = "linux")]
pub fn wayland_layer_shell_advertised() -> Option<bool> {
    use wayland_client::{
        Connection, Dispatch, QueueHandle,
        globals::{GlobalListContents, registry_queue_init},
        protocol::wl_registry,
    };
    struct Probe;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Probe {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    let connection = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Probe>(&connection).ok()?;
    let mut probe = Probe;
    queue.roundtrip(&mut probe).ok()?;
    Some(
        globals
            .contents()
            .with_list(|list| list.iter().any(|global| global.interface == "zwlr_layer_shell_v1")),
    )
}

pub fn drain_events(
    subscription: &mut EventSubscription,
    mut apply: impl FnMut(BackendEvent),
) -> EventDrainOutcome {
    let mut processed = 0;
    loop {
        match subscription.try_recv() {
            Ok(event) => {
                processed += 1;
                apply(event);
            }
            Err(EventRecvError::Empty) => return EventDrainOutcome::Idle { processed },
            Err(EventRecvError::Lagged(dropped)) => {
                return EventDrainOutcome::Lagged { processed, dropped };
            }
            Err(EventRecvError::Closed) => return EventDrainOutcome::Closed { processed },
        }
    }
}

impl LinuxHost {
    pub fn new(backend: std::sync::Arc<OpenLessBackend>) -> Self {
        Self::with_settings_runtime(
            backend,
            std::sync::Arc::new(LinuxSettingsRuntime::hotkeys_only()),
        )
    }

    pub fn with_settings_runtime(
        backend: std::sync::Arc<OpenLessBackend>,
        settings_runtime: std::sync::Arc<dyn SettingsRuntime>,
    ) -> Self {
        Self {
            backend,
            settings_runtime,
            translation_pending: std::sync::atomic::AtomicBool::new(false),
            less_computer_session: std::sync::Mutex::new(None),
            hotkey_dedupe: shared_hotkey_deduplicator(),
        }
    }

    pub fn backend(&self) -> &std::sync::Arc<OpenLessBackend> {
        &self.backend
    }

    pub fn subscribe(&self) -> EventSubscription {
        self.backend.subscribe()
    }

    pub fn snapshot(&self) -> BackendSnapshot {
        self.backend.snapshot()
    }

    pub fn save_settings(
        &self,
        mut preferences: UserPreferences,
        expected_preferences_revision: u64,
    ) -> Result<SettingsUpdateOutcome, BackendError> {
        preferences.coding_agent_voice_hotkey = None;
        self.backend.update_settings(
            preferences,
            SettingsUpdateOptions::SETTINGS_DOCUMENT.at_revision(expected_preferences_revision),
            self.settings_runtime.as_ref(),
        )
    }

    pub fn update_settings_strict(
        &self,
        mut preferences: UserPreferences,
        expected_preferences_revision: u64,
    ) -> Result<SettingsUpdateOutcome, BackendError> {
        preferences.coding_agent_voice_hotkey = None;
        self.backend.update_settings(
            preferences,
            SettingsUpdateOptions::STRICT.at_revision(expected_preferences_revision),
            self.settings_runtime.as_ref(),
        )
    }

    pub async fn dispatch_launch_intent(
        &self,
        intent: LinuxLaunchIntent,
    ) -> Result<Option<CliDispatchOutcome>, BackendError> {
        match intent {
            LinuxLaunchIntent::ShowMain => {
                self.backend.request_host_action(HostAction::ShowMain)?;
                self.backend.request_host_action(HostAction::FocusMain)?;
                Ok(None)
            }
            LinuxLaunchIntent::Cli(intent) => {
                self.backend.dispatch_cli_intent(intent).await.map(Some)
            }
        }
    }

    async fn dispatch_less_computer_edge(
        &self,
        edge: DictationHotkeyEdge,
        mode: LessComputerVoiceMode,
    ) -> Result<Option<CliDispatchOutcome>, BackendError> {
        use openless_core::LessComputerHotkeyAction;
        let action = self.backend.dispatch_less_computer_hotkey_edge(edge);
        match action {
            LessComputerHotkeyAction::Noop => Ok(None),
            LessComputerHotkeyAction::Start => {
                let session_id = openless_core::SessionId::new();
                let sink: std::sync::Arc<dyn openless_core::RecordingControlSink> =
                    std::sync::Arc::new(LessComputerRecordingSink);
                match self
                    .backend
                    .start_less_computer_voice_with(
                        session_id,
                        sink,
                        openless_core::LessComputerVoiceOptions {
                            mode,
                            publish_start_error: true,
                        },
                    )
                    .await
                {
                    Ok(session) => {
                        *self.less_computer_session.lock().unwrap() = Some(session);
                        Ok(None)
                    }
                    Err(error) => {
                        log::warn!("[less-computer] voice start failed: {error}");
                        Ok(None)
                    }
                }
            }
            LessComputerHotkeyAction::Finish => {
                let session = self.less_computer_session.lock().unwrap().take();
                if let Some(session) = session {
                    if let Err(error) = session.finish().await {
                        log::warn!("[less-computer] voice finish failed: {error}");
                    }
                }
                Ok(None)
            }
            LessComputerHotkeyAction::Cancel => {
                let session = self.less_computer_session.lock().unwrap().take();
                if let Some(session) = session {
                    let _ = session.cancel().await;
                } else {
                    let _ = self.backend.cancel_less_computer(None).await;
                }
                Ok(None)
            }
        }
    }

    pub async fn dispatch_hotkey_event(
        &self,
        event: LinuxHotkeyEvent,
    ) -> Result<Option<CliDispatchOutcome>, BackendError> {
        // Concurrent multi-channel listeners (fcitx5 + portal + X11) can
        // deliver the same physical press twice. Drop repeats of the same
        // event identity inside the dedupe window before they can
        // double-start / double-cancel dictation.
        {
            let mut dedupe = self.hotkey_dedupe.lock().unwrap();
            let at = match &event {
                LinuxHotkeyEvent::DictationPressed { at, .. }
                | LinuxHotkeyEvent::DictationReleased { at, .. }
                | LinuxHotkeyEvent::DictationCombined { at, .. }
                | LinuxHotkeyEvent::LessComputerPressed { at, .. }
                | LinuxHotkeyEvent::LessComputerReleased { at, .. }
                | LinuxHotkeyEvent::LessComputerCombined { at, .. } => *at,
                _ => std::time::Instant::now(),
            };
            if !dedupe.accept(&event, at) {
                log::debug!("[hotkey] dropped cross-channel duplicate within {:?}", HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW);
                return Ok(None);
            }
        }
        match event {
            LinuxHotkeyEvent::DictationPressed { press_id, at, .. } => {
                let translation_requested = self
                    .translation_pending
                    .swap(false, std::sync::atomic::Ordering::AcqRel);
                self.backend
                    .dispatch_dictation_hotkey_edge_with_options(
                        DictationHotkeyEdge::Pressed { press_id, at },
                        DictationStartOptions {
                            translation_requested,
                            style_pack_id: None,
                            ..DictationStartOptions::default()
                        },
                    )
                    .await
                    .map(Some)
            }
            LinuxHotkeyEvent::DictationReleased { press_id, at, .. } => self
                .backend
                .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released { press_id, at })
                .await
                .map(Some),
            LinuxHotkeyEvent::DictationCombined { press_id, at, .. } => self
                .backend
                .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Combined { press_id, at })
                .await
                .map(Some),
            LinuxHotkeyEvent::QuickNotePressed => Ok(None),
            LinuxHotkeyEvent::QaPressed => {
                log::info!("[hotkey] selection-ask hotkey pressed; toggling the QA panel");
                self.backend
                    .dispatch_cli_intent(CliIntent::ToggleQa)
                    .await
                    .map(Some)
            }
            LinuxHotkeyEvent::SelectionPolishPressed => {
                let preferences = self.backend.get_preferences();
                let style_pack = self
                    .backend
                    .get_style_pack(&preferences.selection_polish_style_pack_id)?;
                self.backend
                    .services()
                    .selection
                    .begin_polish(SelectionPolishRequest {
                        selected_text: None,
                        mode: style_pack.base_mode,
                        instruction: None,
                    })
                    .await?;
                Ok(None)
            }
            LinuxHotkeyEvent::TranslationPressed { pressed: true, .. } => {
                if self.backend.snapshot().dictation.phase == DictationPhase::Idle {
                    self.translation_pending
                        .store(true, std::sync::atomic::Ordering::Release);
                }
                Ok(None)
            }
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. } => Ok(None),
            LinuxHotkeyEvent::SkipAutoStylePressed => {
                if let Some(target) = self.backend.dictation_style_target() {
                    self.backend.toggle_dictation_style_for_session(target.session_id)?;
                }
                Ok(None)
            }
            LinuxHotkeyEvent::SwitchStylePressed => {
                self.backend.activate_previous_style_pack()?;
                Ok(None)
            }
            LinuxHotkeyEvent::OpenAppPressed => {
                self.backend.request_host_action(HostAction::ShowMain)?;
                self.backend.request_host_action(HostAction::FocusMain)?;
                Ok(None)
            }
            LinuxHotkeyEvent::LessComputerPressed { press_id, at } => {
                self.dispatch_less_computer_edge(DictationHotkeyEdge::Pressed { press_id, at }, LessComputerVoiceMode::Submit).await
            }
            LinuxHotkeyEvent::LessComputerReleased { press_id, at } => {
                self.dispatch_less_computer_edge(DictationHotkeyEdge::Released { press_id, at }, LessComputerVoiceMode::Submit).await
            }
            LinuxHotkeyEvent::LessComputerCombined { press_id, at } => {
                self.dispatch_less_computer_edge(DictationHotkeyEdge::Combined { press_id, at }, LessComputerVoiceMode::Submit).await
            }
            LinuxHotkeyEvent::LessComputerPanelPressed => {
                self.backend.request_host_action(HostAction::ShowLessComputer)?;
                Ok(None)
            }
            LinuxHotkeyEvent::LessComputerQuickPressed => {
                let at = std::time::Instant::now();
                let press_id = hotkeys::next_press_id();
                self.dispatch_less_computer_edge(DictationHotkeyEdge::Pressed { press_id, at }, LessComputerVoiceMode::Dictate).await
            }
            LinuxHotkeyEvent::StylePackPressed { symbol, states } => {
                let preferences = self.backend.get_preferences();
                let pack_id = preferences
                    .style_pack_hotkeys
                    .iter()
                    .find_map(|hotkey| {
                        crate::settings::shortcut_to_raw(&hotkey.binding)
                            .ok()
                            .filter(|raw| *raw == (symbol, states))
                            .map(|_| hotkey.pack_id.clone())
                    })
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::Cancelled,
                            "style-pack hotkey no longer matches current settings",
                        )
                    })?;
                self.backend.activate_style_pack(&pack_id)?;
                Ok(None)
            }
        }
    }
}
