//! Dictation coordinator owning session state, capture, ASR, polish, insertion, and history.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use crate::combo_hotkey::{ComboHotkeyError, ComboHotkeyEvent, ComboHotkeyMonitor};
use crate::hotkey::{HotkeyEvent, HotkeyMonitor};
use crate::insertion::TextInserter;
use crate::persistence::{
    ActivityStore, CorrectionRuleStore, DictionaryStore, HistoryStore, PreferencesStore,
    StylePackStore,
};
use crate::qa_adapter::QaHostContext;

use crate::types::{
    CapsulePayload, CapsuleState, CapsuleStyle, HotkeyCapability, HotkeyStatus, HotkeyStatusState,
};

mod capsule_focus;
#[path = "coordinator/dictation_core.rs"]
mod dictation;
mod hotkey_loops;
mod native_dictation_key;
mod restore_runtime;
pub(crate) mod voice_edit_session;
use crate::capsule_feedback::{
    core_capsule_hide_delay, VoiceActivationFeedback, CAPSULE_AUTO_HIDE_DELAY_MS,
};
use capsule_focus::*;
pub(crate) use capsule_focus::{
    capture_external_focus_target, capture_focus_target, capture_frontmost_app,
    restore_focus_target_if_possible,
};
use hotkey_loops::*;
use native_dictation_key::try_install_mouse_dictation;

pub(crate) use dictation::{less_computer_event_replay_after, LessComputerEventReplay};

pub(super) fn qa_event_target() -> &'static str {
    {
        "main"
    }
}

#[cfg(any(debug_assertions, test))]
use dictation::{handle_pressed, handle_released};
use dictation::{handle_pressed_edge, handle_released_edge, handle_trigger_combined};

pub struct Coordinator {
    inner: Arc<Inner>,
}

fn startup_storage_error() -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::Persistence,
        "local recovery or secure storage is unavailable; restore access and restart OpenLess",
    )
    .retryable(true)
}

fn startup_sync_gate(
) -> Result<Arc<openless_core::cloud_sync_e2ee_store::SyncWriteGate>, openless_core::BackendError> {
    let directory = crate::persistence::data_dir().map_err(|_| startup_storage_error())?;
    openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&directory)
        .map_err(|_| startup_storage_error())
}

fn startup_store<T, E>(
    startup_error: &mut Option<openless_core::BackendError>,
    open: impl FnOnce() -> Result<T, E>,
    fallback: impl FnOnce() -> T,
) -> T {
    if startup_error.is_some() {
        return fallback();
    }
    match open() {
        Ok(store) => store,
        Err(_) => {
            log::error!("[core] local store initialization failed; startup is blocked");
            *startup_error = Some(startup_storage_error());
            fallback()
        }
    }
}

fn shared_backend_from_stores(
    history: &HistoryStore,
    activity: &ActivityStore,
    prefs: &PreferencesStore,
    style_packs: &StylePackStore,
    vocab: &DictionaryStore,
    correction_rules: &CorrectionRuleStore,
    app: crate::core_adapters::AppHandleSlot,
    native_asr: crate::core_adapters::NativeAsrDependencies,
    hotkey_status: Arc<Mutex<HotkeyStatus>>,
    qa_context: Arc<QaHostContext>,
    startup_error: Option<openless_core::BackendError>,
) -> Arc<openless_core::OpenLessBackend> {
    let data_dir = crate::persistence::data_dir().unwrap_or_else(|error| {
        log::warn!("[core] data directory unavailable, using fallback config path: {error}");
        std::env::temp_dir().join("openless-core-fallback")
    });
    let locale = std::env::var("LANG")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "en-US".to_string());
    let config = openless_core::BackendConfig {
        cache_dir: data_dir.join("cache"),
        data_dir,
        home_dir: std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from),
        resource_dir: None,
        platform_profile: crate::build_identity::platform_profile(),
        locale,
    };
    if let Some(error) = startup_error {
        return Arc::new(openless_core::OpenLessBackend::blocked_startup(
            config, error,
        ));
    }
    let repositories = openless_core::BackendRepositories {
        preferences: prefs.core(),
        history: history.core(),
        activity: activity.core(),
        expression_profile:
            openless_core::expression_observation::open_shared_expression_profile_at_data_dir(
                &config.data_dir,
            ),
        vocabulary: vocab.core(),
        correction_rules: correction_rules.core(),
        style_packs: style_packs.core(),
    };
    let usage_recorder = None;
    let backend_slot = crate::core_adapters::backend_slot();
    let mut dependencies = crate::core_adapters::backend_dependencies(
        app,
        Arc::clone(&backend_slot),
        native_asr,
        Arc::clone(&repositories.preferences),
        usage_recorder,
        hotkey_status,
        qa_context,
    );
    dependencies.marketplace_config = Some(
        openless_core::MarketplaceConfig::production().with_encrypted_sync(
            openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
                service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            },
        ),
    );
    let backend = Arc::new(
        match openless_core::OpenLessBackend::new_with_repositories(
            config.clone(),
            dependencies,
            repositories,
        ) {
            Ok(backend) => backend,
            Err(_) => {
                log::error!(
                    "[core] shared backend initialization failed; exposing blocked startup"
                );
                openless_core::OpenLessBackend::blocked_startup(config, startup_storage_error())
            }
        },
    );
    *backend_slot.lock() = Some(Arc::downgrade(&backend));
    backend
}

struct StylePackHotkeyRegistration {
    binding: crate::types::ShortcutBinding,
    _monitor: ComboHotkeyMonitor,
}

struct Inner {
    host: crate::tauri_coordinator_host::TauriCoordinatorHost,
    backend: Arc<openless_core::OpenLessBackend>,
    less_computer_voice: Mutex<Option<LessComputerHostCapture>>,
    hotkey_runtime_target: Mutex<openless_core::HotkeyRuntimeTarget>,
    settings_host_gate: Mutex<()>,
    hotkey_resume_started: AtomicBool,
    inserter: TextInserter,

    hotkey: Mutex<Option<HotkeyMonitor>>,
    hotkey_status: Arc<Mutex<HotkeyStatus>>,
    window_hotkey_press_id: AtomicU64,
    shortcut_recording_active: AtomicBool,
    less_computer_press_generation: AtomicU64,
    less_computer_combo_pending_press: Mutex<Option<crate::hotkey::HotkeyCombinedEdge>>,
    combo_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    side_aware_combo: Mutex<Option<crate::side_aware_combo::SideAwareComboMonitor>>,
    mouse_dictation: Mutex<Option<crate::mouse_dictation::MouseDictationMonitor>>,
    translation_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    skip_auto_style_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    switch_style_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    open_app_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    quick_note_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    style_pack_hotkeys: Mutex<std::collections::HashMap<String, StylePackHotkeyRegistration>>,
    voice_edit_host: Arc<Mutex<voice_edit_session::VoiceEditHostState>>,
    coding_agent_modifier_hotkey: Mutex<Option<HotkeyMonitor>>,
    coding_agent_combo_hotkey: Mutex<Option<ComboHotkeyMonitor>>,
    last_capsule_state: Mutex<Option<CapsuleState>>,
    capsule_event_epoch: AtomicU64,
    capsule_event_lock: Mutex<()>,
    voice_activation_feedback: Mutex<VoiceActivationFeedback>,
    selection_polish_capsule_active: AtomicBool,
    qa_context: Arc<QaHostContext>,
    shutdown: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionHotkeyKind {
    SwitchStyle,
    OpenApp,
    QuickNote,
}

impl Coordinator {
    pub(crate) fn bind_selection_voice_target(
        &self,
        _session_id: openless_core::SessionId,
        _insertion_target: crate::selection::SelectionInsertionTarget,
    ) -> Result<(), String> {
        Err("selectionVoiceTargetUnavailable".to_string())
    }

    pub fn new() -> Self {
        {
            let gate = startup_sync_gate();
            let mut startup_error = gate.as_ref().err().cloned();
            let _sync_gate = gate.ok();
            let history = startup_store(
                &mut startup_error,
                HistoryStore::new,
                HistoryStore::new_fallback,
            );
            let prefs = startup_store(
                &mut startup_error,
                PreferencesStore::new,
                PreferencesStore::new_fallback,
            );
            if startup_error.is_none()
                && _sync_gate
                    .as_ref()
                    .is_some_and(|gate| !gate.recovery_required().unwrap_or(true))
            {
                crate::net::set_use_system_proxy(prefs.get().use_system_proxy);
            }
            let style_packs = startup_store(
                &mut startup_error,
                || StylePackStore::new(&prefs),
                StylePackStore::new_fallback,
            );
            let vocab = startup_store(
                &mut startup_error,
                DictionaryStore::new,
                DictionaryStore::new_fallback,
            );
            let correction_rules = startup_store(
                &mut startup_error,
                CorrectionRuleStore::new,
                CorrectionRuleStore::new_fallback,
            );
            let activity = startup_store(
                &mut startup_error,
                ActivityStore::load,
                ActivityStore::new_fallback,
            );

            let app = crate::core_adapters::app_handle_slot();
            #[cfg(local_asr_sherpa)]
            let native_asr = crate::core_adapters::NativeAsrDependencies::new(
                Arc::new(crate::asr::local::FoundryLocalRuntime::new()),
                Arc::new(crate::asr::local::SherpaOnnxRuntime::new()),
            );
            #[cfg(not(local_asr_sherpa))]
            let native_asr = crate::core_adapters::NativeAsrDependencies::new();
            let hotkey_status = Arc::new(Mutex::new(HotkeyStatus::for_profile(
                &crate::build_identity::platform_profile(),
            )));
            let qa_context = Arc::new(QaHostContext::default());
            let backend = shared_backend_from_stores(
                &history,
                &activity,
                &prefs,
                &style_packs,
                &vocab,
                &correction_rules,
                Arc::clone(&app),
                native_asr.clone(),
                Arc::clone(&hotkey_status),
                Arc::clone(&qa_context),
                startup_error,
            );

            let host = crate::tauri_coordinator_host::TauriCoordinatorHost::new(Arc::clone(&app));
            let hotkey_runtime_target = openless_core::HotkeyRuntimeTarget::from_preferences(
                &backend.get_preferences(),
                &crate::build_identity::platform_profile(),
            );
            let inner = Arc::new(Inner {
                host,
                backend,
                less_computer_voice: Mutex::new(None),
                hotkey_runtime_target: Mutex::new(hotkey_runtime_target),
                settings_host_gate: Mutex::new(()),
                hotkey_resume_started: AtomicBool::new(false),
                inserter: TextInserter::new(),

                hotkey: Mutex::new(None),
                hotkey_status,
                window_hotkey_press_id: AtomicU64::new(0),
                shortcut_recording_active: AtomicBool::new(false),
                less_computer_press_generation: AtomicU64::new(0),
                less_computer_combo_pending_press: Mutex::new(None),
                combo_hotkey: Mutex::new(None),
                side_aware_combo: Mutex::new(None),
                mouse_dictation: Mutex::new(None),
                translation_hotkey: Mutex::new(None),
                skip_auto_style_hotkey: Mutex::new(None),
                switch_style_hotkey: Mutex::new(None),
                open_app_hotkey: Mutex::new(None),
                quick_note_hotkey: Mutex::new(None),
                style_pack_hotkeys: Mutex::new(std::collections::HashMap::new()),
                voice_edit_host: Arc::new(Mutex::new(
                    voice_edit_session::VoiceEditHostState::default(),
                )),
                coding_agent_modifier_hotkey: Mutex::new(None),
                coding_agent_combo_hotkey: Mutex::new(None),
                last_capsule_state: Mutex::new(None),
                capsule_event_epoch: AtomicU64::new(0),
                capsule_event_lock: Mutex::new(()),
                voice_activation_feedback: Mutex::new(VoiceActivationFeedback::default()),
                selection_polish_capsule_active: AtomicBool::new(false),
                qa_context: Arc::clone(&qa_context),
                shutdown: AtomicBool::new(false),
            });
            Self { inner }
        }
    }

    pub fn startup_error(&self) -> Option<openless_core::BackendError> {
        self.inner.backend.startup_error()
    }

    pub fn backend(&self) -> Arc<openless_core::OpenLessBackend> {
        Arc::clone(&self.inner.backend)
    }

    pub(crate) async fn start_voice_edit_session(
        &self,
    ) -> Result<openless_core::VoiceEditSnapshot, String> {
        voice_edit_session::start(&self.inner).await
    }
    pub(crate) async fn finalize_voice_edit_from_overlay(&self) -> Result<(), String> {
        voice_edit_session::from_overlay(&self.inner).await?;
        if let Err(error) = self.inner.host.show_voice_edit() {
            log::warn!("[voice-edit] overlay panel show failed: {error}");
        }
        Ok(())
    }
    pub(crate) async fn finish_voice_edit_dictation(
        &self,
        id: openless_core::SessionId,
    ) -> Result<openless_core::VoiceEditSnapshot, String> {
        voice_edit_session::finish_dictation(&self.inner, id).await
    }
    pub(crate) async fn start_voice_edit_instruction(
        &self,
        id: openless_core::SessionId,
    ) -> Result<openless_core::VoiceEditSnapshot, String> {
        voice_edit_session::start_instruction(&self.inner, id).await
    }
    pub(crate) async fn finish_voice_edit_instruction(
        &self,
        id: openless_core::SessionId,
    ) -> Result<openless_core::VoiceEditSnapshot, String> {
        voice_edit_session::finish_instruction(&self.inner, id).await
    }
    pub(crate) async fn commit_voice_edit_session(
        &self,
        id: openless_core::SessionId,
    ) -> Result<openless_core::VoiceEditSnapshot, String> {
        voice_edit_session::commit(&self.inner, id).await
    }
    pub(crate) async fn cancel_voice_edit_session(
        &self,
        id: Option<openless_core::SessionId>,
    ) -> Result<Option<openless_core::VoiceEditSnapshot>, String> {
        voice_edit_session::cancel(&self.inner, id).await
    }
    pub(crate) fn voice_edit_session_can_close(
        &self,
        id: Option<openless_core::SessionId>,
    ) -> Result<(), String> {
        voice_edit_session::can_close(&self.inner, id)
    }

    pub(crate) fn voice_edit_session_snapshot(&self) -> Option<openless_core::VoiceEditSnapshot> {
        voice_edit_session::snapshot(&self.inner)
    }

    pub fn present_core_capsule(&self, payload: CapsulePayload) {
        let captured_revision = self.inner.host.capsule_revision();
        let _ = self.present_core_capsule_at_revision(payload, None, captured_revision);
    }

    pub(crate) fn reset_voice_activation_feedback(&self) {
        self.inner.voice_activation_feedback.lock().request(None);
    }

    pub(crate) fn present_voice_activation_feedback(
        &self,
        state: &openless_core::VoiceActivationStateSnapshot,
    ) {
        let latest = self.inner.backend.latest_voice_activation_state();
        let Some(enabled) = self.inner.voice_activation_feedback.lock().complete(
            state,
            latest.as_ref(),
            self.inner.backend.voice_activation_hotkey_intent(),
        ) else {
            return;
        };
        let preferences = self.inner.backend.get_preferences();
        if !preferences.show_capsule {
            return;
        }
        let (epoch, revision) = {
            let _guard = self.inner.capsule_event_lock.lock();
            let other_owner = self.selection_voice_owns_capsule()
                || self
                    .inner
                    .selection_polish_capsule_active
                    .load(Ordering::SeqCst)
                || self.inner.qa_context.is_panel_visible()
                || self.inner.backend.less_computer_active_session().is_some();
            if !crate::capsule_feedback::can_present_feedback(
                *self.inner.last_capsule_state.lock(),
                self.inner.backend.snapshot().dictation.phase,
                other_owner,
            ) {
                return;
            }
            let Some(revision) = self.inner.host.capsule_feedback_revision() else {
                return;
            };
            (
                self.inner.capsule_event_epoch.load(Ordering::SeqCst),
                revision,
            )
        };
        let payload =
            crate::capsule_feedback::voice_activation_payload(enabled, preferences.capsule_style);
        let _ = self.present_core_capsule_at_revision(payload, Some(epoch), revision);
    }

    pub(crate) fn selection_voice_owns_capsule(&self) -> bool {
        {
            false
        }
    }

    pub(crate) fn selection_voice_accepts_level(&self, session_id: &str) -> bool {
        {
            let _ = session_id;
            false
        }
    }

    pub(crate) fn present_core_capsule_if_current(
        &self,
        payload: CapsulePayload,
        expected_epoch: Option<u64>,
    ) -> Option<u64> {
        let captured_revision = self.inner.host.capsule_revision();
        self.present_core_capsule_at_revision(payload, expected_epoch, captured_revision)
    }

    fn present_core_capsule_at_revision(
        &self,
        mut payload: CapsulePayload,
        expected_epoch: Option<u64>,
        captured_revision: u64,
    ) -> Option<u64> {
        crate::dictation_references::project(&mut payload);
        let state = payload.state;
        let epoch = emit_core_capsule(&self.inner, payload, expected_epoch, captured_revision)?;
        if let Some(delay_ms) = core_capsule_hide_delay(state) {
            let inner = Arc::clone(&self.inner);
            self.inner.host.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                hide_core_capsule_if_current(&inner, epoch);
            });
        }
        Some(epoch)
    }

    pub(crate) fn tauri_host(&self) -> crate::tauri_coordinator_host::TauriCoordinatorHost {
        self.inner.host.clone()
    }

    pub fn android_insert_strategy(&self) -> crate::types::AndroidInsertStrategy {
        self.inner.backend.get_preferences().android_insert_strategy
    }

    pub fn android_overlay_trigger(&self) -> crate::types::AndroidOverlayTrigger {
        self.inner
            .backend
            .get_preferences()
            .android_overlay_trigger
            .normalized()
    }

    pub fn apply_android_overlay_settings_change(
        &self,
        previous: &crate::types::UserPreferences,
        next: &crate::types::UserPreferences,
    ) {
        {
            use crate::types::android_types::{
                classify_android_overlay_settings_change, AndroidOverlaySettingsAction,
            };
            match classify_android_overlay_settings_change(previous, next) {
                AndroidOverlaySettingsAction::None => {}
                AndroidOverlaySettingsAction::RefreshLayout => {
                    self.refresh_android_overlay_layout();
                }
                AndroidOverlaySettingsAction::Transition { from, to } => {
                    self.transition_android_overlay_trigger(from, to);
                }
            }
        }
        let _ = (previous, next);
    }

    pub fn transition_android_overlay_trigger(
        &self,
        from: crate::types::AndroidOverlayTrigger,
        to: crate::types::AndroidOverlayTrigger,
    ) {
        {
            use crate::types::AndroidOverlayTrigger;
            fn overlay_trigger_log_name(trigger: AndroidOverlayTrigger) -> &'static str {
                match trigger.normalized() {
                    AndroidOverlayTrigger::Background => "background",
                    AndroidOverlayTrigger::Keyboard => "keyboard",
                    AndroidOverlayTrigger::Always => "always",
                    AndroidOverlayTrigger::Never => "never",
                }
            }
            let from = from.normalized();
            let to = to.normalized();
            if from == to {
                return;
            }
            log::info!(
                "[coord] overlay transition from={} to={}",
                overlay_trigger_log_name(from),
                overlay_trigger_log_name(to),
            );
            match to {
                AndroidOverlayTrigger::Always => {
                    let _ = crate::android::replace_android_overlay();
                }
                AndroidOverlayTrigger::Background
                | AndroidOverlayTrigger::Keyboard
                | AndroidOverlayTrigger::Never => {
                    let _ = crate::android::hide_android_overlay();
                }
            }
        }
        let _ = (from, to);
    }

    pub fn apply_android_overlay_on_startup(&self) {
        {
            use crate::types::AndroidOverlayTrigger;
            match self.android_overlay_trigger() {
                AndroidOverlayTrigger::Always => {
                    let _ = crate::android::replace_android_overlay();
                }
                AndroidOverlayTrigger::Background
                | AndroidOverlayTrigger::Keyboard
                | AndroidOverlayTrigger::Never => {
                    let _ = crate::android::hide_android_overlay();
                }
            }
        }
    }

    pub fn refresh_android_overlay_layout(&self) {
        {
            let _ = crate::android::refresh_android_overlay_layout();
        }
    }

    #[allow(dead_code)]
    pub fn request_shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.mouse_dictation.lock().take();
    }

    pub fn start_hotkey_supervisors_when_ready(&self) {
        if self
            .inner
            .hotkey_resume_started
            .swap(true, Ordering::AcqRel)
        {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        let fallback = weak.clone();
        if std::thread::Builder::new()
            .name("openless-hotkey-resume".into())
            .spawn(move || loop {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                if inner.shutdown.load(Ordering::SeqCst) || inner.backend.startup_error().is_some()
                {
                    return;
                }
                if inner.backend.ensure_runtime_ready().is_ok() {
                    let coord = Coordinator { inner };
                    coord.start_hotkey_listener();
                    coord.start_combo_hotkey_listener();
                    coord.start_translation_hotkey_listener();
                    coord.start_switch_style_hotkey_listener();
                    coord.start_open_app_hotkey_listener();
                    coord.start_quick_note_hotkey_listener();
                    coord.start_style_pack_hotkey_listeners();
                    return;
                }
                drop(inner);
                std::thread::sleep(std::time::Duration::from_secs(1));
            })
            .is_err()
        {
            if let Some(inner) = fallback.upgrade() {
                inner.hotkey_resume_started.store(false, Ordering::Release);
            }
            log::error!("[coord] hotkey resume supervisor could not start");
        }
    }

    pub fn start_hotkey_listener(&self) {
        if self.inner.backend.ensure_runtime_ready().is_err() {
            log::info!("[coord] hotkey startup waits for local recovery");
            return;
        }
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-hotkey-supervisor".into())
            .spawn(move || hotkey_supervisor_loop(inner))
            .ok();
    }

    pub fn stop_hotkey_listener(&self) {
        self.inner.hotkey.lock().take();
    }

    pub fn stop_coding_agent_hotkey_listener(&self) {
        take_coding_agent_hotkeys_on_main_thread(&self.inner);
    }

    pub(crate) fn update_coding_agent_hotkey_binding(&self) -> Result<(), String> {
        update_coding_agent_hotkey_binding_now(&self.inner)
    }

    pub fn start_combo_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-combo-hotkey-supervisor".into())
            .spawn(move || combo_hotkey_supervisor_loop(inner))
            .ok();
    }

    pub fn stop_combo_hotkey_listener(&self) {
        take_combo_hotkey_on_main_thread(&self.inner);
    }

    pub fn start_translation_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-translation-hotkey-supervisor".into())
            .spawn(move || translation_hotkey_supervisor_loop(inner))
            .ok();
    }

    pub fn stop_translation_hotkey_listener(&self) {
        take_translation_hotkey_on_main_thread(&self.inner);
    }

    pub fn stop_skip_auto_style_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        if self
            .inner
            .host
            .run_on_main_thread(move || {
                inner.skip_auto_style_hotkey.lock().take();
            })
            .is_err()
        {
            self.inner.skip_auto_style_hotkey.lock().take();
        }
    }

    pub fn start_switch_style_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-switch-style-hotkey-supervisor".into())
            .spawn(move || action_hotkey_supervisor_loop(inner, ActionHotkeyKind::SwitchStyle))
            .ok();
    }

    pub fn stop_switch_style_hotkey_listener(&self) {
        take_action_hotkey_on_main_thread(&self.inner, ActionHotkeyKind::SwitchStyle);
    }

    pub fn start_open_app_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-open-app-hotkey-supervisor".into())
            .spawn(move || action_hotkey_supervisor_loop(inner, ActionHotkeyKind::OpenApp))
            .ok();
    }

    pub fn stop_open_app_hotkey_listener(&self) {
        take_action_hotkey_on_main_thread(&self.inner, ActionHotkeyKind::OpenApp);
    }

    pub fn start_quick_note_hotkey_listener(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-quick-note-hotkey-supervisor".into())
            .spawn(move || action_hotkey_supervisor_loop(inner, ActionHotkeyKind::QuickNote))
            .ok();
    }

    pub fn stop_quick_note_hotkey_listener(&self) {
        take_action_hotkey_on_main_thread(&self.inner, ActionHotkeyKind::QuickNote);
    }

    pub fn start_style_pack_hotkey_listeners(&self) {
        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name("openless-style-pack-hotkey-supervisor".into())
            .spawn(move || style_pack_hotkey_supervisor_loop(inner))
            .ok();
    }

    pub fn stop_style_pack_hotkey_listeners(&self) {
        clear_style_pack_hotkeys_on_main_thread(&self.inner);
    }

    pub(crate) fn update_style_pack_hotkey_bindings(&self) {
        sync_style_pack_hotkeys_on_main_thread(&self.inner);
    }

    pub(crate) fn try_update_style_pack_hotkey_bindings(&self) -> Result<(), String> {
        try_sync_style_pack_hotkeys_on_main_thread(&self.inner)
    }

    pub(crate) fn update_translation_hotkey_binding(&self) {
        if let Err(e) = self.try_update_translation_hotkey_binding() {
            log::warn!("[coord] update translation hotkey binding 失败: {e}");
        }
    }

    pub(crate) fn try_update_translation_hotkey_binding(&self) -> Result<(), String> {
        let target = hotkey_runtime_target(&self.inner);
        if is_unconfigured_shortcut(&target.translation)
            || is_builtin_translation_shift(&target.translation)
            || crate::shortcut_binding::legacy_modifier_trigger(&target.translation).is_some()
        {
            take_translation_hotkey_on_main_thread(&self.inner);
            self.update_modifier_shortcut_bindings();
            log::info!("[coord] translation hotkey uses modifier-only listener");
            return Ok(());
        }
        self.update_modifier_shortcut_bindings();
        let inner_clone = Arc::clone(&self.inner);
        let binding_for_main = target.translation;
        let (result_tx, result_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        self.inner.host.run_on_main_thread(move || {
            let result = update_translation_hotkey_on_main_thread(inner_clone, binding_for_main);
            let _ = result_tx.send(result.map_err(|e| e.to_string()));
        })?;
        match result_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => Err("注册翻译快捷键超时".into()),
        }
    }

    pub(crate) fn update_switch_style_hotkey_binding(&self) {
        self.update_action_hotkey_binding(ActionHotkeyKind::SwitchStyle);
    }

    pub(crate) fn update_open_app_hotkey_binding(&self) {
        self.update_action_hotkey_binding(ActionHotkeyKind::OpenApp);
    }

    pub(crate) fn update_quick_note_hotkey_binding(&self) {
        self.update_action_hotkey_binding(ActionHotkeyKind::QuickNote);
    }

    fn update_action_hotkey_binding(&self, kind: ActionHotkeyKind) {
        let Some(binding) = action_hotkey_binding(&self.inner, kind) else {
            take_action_hotkey_on_main_thread(&self.inner, kind);
            log::info!("[coord] action hotkey {kind:?} 已停用（用户清空）");
            return;
        };
        if is_modifier_only_shortcut(&binding) {
            take_action_hotkey_on_main_thread(&self.inner, kind);
            log::warn!("[coord] action hotkey {kind:?} 使用了不支持的 modifier-only 绑定，已关闭");
            return;
        }

        let inner_clone = Arc::clone(&self.inner);
        if self
            .inner
            .host
            .run_on_main_thread(move || {
                if let Some(monitor) = action_hotkey_slot(&inner_clone, kind).lock().as_ref() {
                    if let Err(e) = monitor.update_binding(binding.clone()) {
                        log::warn!("[coord] update action hotkey {kind:?} binding 失败: {e}");
                    }
                    return;
                }
                let (tx, rx) = mpsc::channel::<ComboHotkeyEvent>();
                match ComboHotkeyMonitor::start(binding, tx) {
                    Ok(monitor) => {
                        *action_hotkey_slot(&inner_clone, kind).lock() = Some(monitor);
                        let bridge_inner = Arc::clone(&inner_clone);
                        std::thread::Builder::new()
                            .name(action_hotkey_bridge_thread_name(kind).into())
                            .spawn(move || action_hotkey_bridge_loop(bridge_inner, rx, kind))
                            .ok();
                    }
                    Err(e) => log::warn!("[coord] update action hotkey {kind:?} binding 失败: {e}"),
                }
            })
            .is_err()
        {
            log::warn!("[coord] update action hotkey binding: AppHandle 未 bind，跳过");
        }
    }

    pub fn sync_capsule_style_from_preferences(&self) {
        let preferences = self.inner.backend.get_preferences();
        self.inner
            .host
            .cache_capsule_style(preferences.capsule_style);
    }
    fn try_ensure_modifier_hotkey_monitor(
        &self,
        binding: crate::types::HotkeyBinding,
    ) -> Result<(), String> {
        if let Some(monitor) = self.inner.hotkey.lock().as_ref() {
            monitor.update_binding(binding);
            return Ok(());
        }
        let (tx, rx) = mpsc::channel::<HotkeyEvent>();
        let cancel_tx = spawn_esc_cancel_bridge(&self.inner);
        let combo_tx = spawn_combo_abort_bridge(&self.inner, handle_trigger_combined);
        match HotkeyMonitor::start(binding, tx, cancel_tx, combo_tx) {
            Ok(monitor) => {
                let adapter = monitor.kind();
                let inner_clone = Arc::clone(&self.inner);
                std::thread::Builder::new()
                    .name("openless-hotkey-bridge".into())
                    .spawn(move || hotkey_bridge_loop(inner_clone, rx))
                    .map_err(|error| error.to_string())?;
                *self.inner.hotkey.lock() = Some(monitor);
                *self.inner.hotkey_status.lock() = HotkeyStatus {
                    adapter,
                    state: HotkeyStatusState::Installed,
                    message: Some(format!("{} 已安装", adapter.display_name())),
                    last_error: None,
                };
            }
            Err(e) => {
                *self.inner.hotkey_status.lock() = HotkeyStatus {
                    adapter: HotkeyMonitor::capability().adapter,
                    state: HotkeyStatusState::Failed,
                    message: Some(e.message.clone()),
                    last_error: Some(e.clone()),
                };
                return Err(e.message);
            }
        }
        Ok(())
    }

    pub fn update_modifier_shortcut_bindings(&self) {
        if let Some(monitor) = self.inner.hotkey.lock().as_ref() {
            let (qa_trigger, selection_polish_trigger, translation_trigger) =
                modifier_shortcut_triggers(&self.inner);
            monitor.update_modifier_shortcuts(
                qa_trigger,
                selection_polish_trigger,
                translation_trigger,
            );
        }
    }

    /// Applies a validated hotkey runtime target to the host listeners.
    pub(crate) fn apply_hotkey_runtime_change(
        &self,
        change: &openless_core::SettingsValueChange<openless_core::HotkeyRuntimeTarget>,
    ) -> Result<(), String> {
        let previous = &change.previous;
        let next = &change.next;
        *self.inner.hotkey_runtime_target.lock() = next.clone();
        if previous.translation != next.translation {
            self.try_update_translation_hotkey_binding()?;
        }
        if previous.style_packs != next.style_packs {
            self.try_update_style_pack_hotkey_bindings()?;
        }
        if previous.dictation != next.dictation || previous.dictation_mode != next.dictation_mode {
            self.try_update_native_dictation_binding()?;
            self.update_modifier_shortcut_bindings();
        }
        if previous.switch_style != next.switch_style {
            self.update_switch_style_hotkey_binding();
        }
        if previous.open_app != next.open_app {
            self.update_open_app_hotkey_binding();
        }
        if previous.quick_note != next.quick_note {
            self.update_quick_note_hotkey_binding();
        }
        if previous.coding_agent_enabled != next.coding_agent_enabled
            || previous.coding_agent_voice != next.coding_agent_voice
        {
            cancel_less_computer_capture(&self.inner, None);
            self.update_coding_agent_hotkey_binding()?;
        }
        Ok(())
    }

    pub(crate) fn lock_settings_host(&self) -> crate::issue1266_debug::HostGuard<'_> {
        crate::issue1266_debug::lock_host(
            &self.inner.settings_host_gate,
            crate::issue1266_debug::Kind::Settings,
        )
    }

    pub(crate) async fn dismiss_less_computer(&self) -> Result<(), String> {
        self.inner.backend.services().less_computer.dismiss();
        let result = cancel_active_less_computer(&self.inner).await;
        result.map(|_| ()).map_err(|error| error.to_string())
    }

    pub(crate) async fn stop_less_computer_recording(&self) -> Result<bool, String> {
        let starting = {
            let slot = self.inner.less_computer_voice.lock();
            match slot.as_ref() {
                Some(LessComputerHostCapture::Starting(id, control)) => {
                    Some((*id, control.clone()))
                }
                _ => None,
            }
        };
        if let Some((id, control)) = starting {
            return control
                .request(id, openless_core::RecordingControlAction::Stop)
                .map(|_| true)
                .map_err(|error| error.to_string());
        }
        finish_less_computer_voice_session(&self.inner, None)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn start_less_computer_voice_from_panel(
        &self,
        mode: openless_core::LessComputerVoiceMode,
    ) -> Result<(), String> {
        start_less_computer_capture(
            &self.inner,
            openless_core::LessComputerVoiceOptions {
                mode,
                publish_start_error: false,
            },
        )
        .await
        .map(|_| ())
        .map_err(|error| error.message)
    }

    pub(crate) fn stop_less_computer_voice_from_panel(
        &self,
        session_id: openless_core::SessionId,
    ) -> Result<(), String> {
        request_less_computer_voice_stop(&self.inner, session_id)
            .map(|_| ())
            .map_err(|error| error.message)
    }

    pub(crate) async fn cancel_less_computer_voice_from_panel(
        &self,
        session_id: openless_core::SessionId,
    ) -> Result<(), String> {
        cancel_less_computer_voice_request(&self.inner, session_id)
            .await
            .map(|_| ())
            .map_err(|error| error.message)
    }

    pub(crate) async fn cancel_less_computer_task(&self) -> Result<(), String> {
        cancel_active_less_computer(&self.inner)
            .await
            .map(|_| ())
            .map_err(|error| error.message)
    }

    pub(crate) async fn cancel_active_voice(&self) {
        dictation::cancel_active_session(&self.inner).await;
    }

    pub(crate) async fn cancel_dictation_from_cli(
        &self,
    ) -> Result<openless_core::CliDispatchOutcome, openless_core::BackendError> {
        if cancel_active_less_computer(&self.inner).await? {
            return Ok(openless_core::CliDispatchOutcome::DictationCancelled);
        }
        self.inner
            .backend
            .dispatch_cli_intent(crate::cli::CliIntent::CancelDictation)
            .await
    }

    pub fn hotkey_capability(&self) -> HotkeyCapability {
        HotkeyMonitor::capability()
    }

    pub fn switch_to_previous_style_pack(&self) {
        switch_to_previous_style(&self.inner);
    }

    pub fn set_shortcut_recording_active(&self, active: bool) {
        self.inner
            .shortcut_recording_active
            .store(active, Ordering::SeqCst);
        let sync_ok = None;
        if active {
            reset_shortcut_held_state(&self.inner);
        }
        log::info!(
            "[coord] shortcut recording active={active} (synced_to_hotkey={})",
            sync_ok.unwrap_or(false)
        );
    }

    pub async fn handle_window_hotkey_event(
        &self,
        event_type: String,
        key: String,
        code: String,
        repeat: bool,
    ) -> Result<(), String> {
        handle_window_hotkey_event(&self.inner, event_type, key, code, repeat).await
    }

    #[cfg(any(debug_assertions, test))]
    pub async fn inject_hotkey_click_for_dev(&self) -> Result<(), String> {
        log::info!("[coord] dev hotkey injection started");
        let press_id = crate::hotkey::next_press_id();
        handle_pressed(&self.inner, std::time::Instant::now(), press_id).await;
        handle_released(&self.inner, std::time::Instant::now(), press_id).await;
        let _ = self.inner.backend.cancel_dictation(None).await;
        Ok(())
    }
}

fn schedule_capsule_idle(inner: &Arc<Inner>, delay_ms: u64) {
    let expected_epoch = inner.capsule_event_epoch.load(Ordering::SeqCst);
    let inner = Arc::clone(inner);
    let spawner = inner.host.clone();
    spawner.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        hide_capsule_if_all_sessions_idle(&inner, expected_epoch);
    });
}

#[cfg(test)]
mod core_capsule_tests {
    use super::*;

    #[test]
    fn core_terminal_capsule_timing_preserves_the_legacy_contract() {
        assert_eq!(core_capsule_hide_delay(CapsuleState::Done), Some(2000));
        assert_eq!(core_capsule_hide_delay(CapsuleState::Error), Some(2000));
        assert_eq!(core_capsule_hide_delay(CapsuleState::Cancelled), Some(0));
        assert_eq!(core_capsule_hide_delay(CapsuleState::Recording), None);
    }
}

#[cfg(test)]
mod startup_restore_tests {
    use super::*;

    #[test]
    fn restore_host_denied_store_blocks_later_real_constructors() {
        let mut failure = None;
        let first = startup_store(&mut failure, || Err::<u8, _>("denied"), || 7);
        assert_eq!(first, 7);
        assert!(failure.is_some());
        let second = startup_store(
            &mut failure,
            || -> Result<u8, ()> { panic!("must not open another real store after failure") },
            || 9,
        );
        assert_eq!(second, 9);
        let backend = openless_core::OpenLessBackend::blocked_startup(
            openless_core::BackendConfig::for_profile(
                crate::build_identity::platform_profile().with_capabilities(Default::default()),
            ),
            failure.unwrap(),
        );
        assert!(backend.startup_error().is_some());
        assert!(!backend.snapshot().running);
        assert!(backend.ensure_runtime_ready().is_err());
    }

    #[test]
    fn restore_host_healthy_store_does_not_use_fallback() {
        let mut failure = None;
        assert_eq!(
            startup_store(
                &mut failure,
                || Ok::<_, ()>(11),
                || panic!("unexpected fallback")
            ),
            11
        );
        assert!(failure.is_none());
    }
}
