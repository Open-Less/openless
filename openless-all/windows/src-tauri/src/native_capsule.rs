//! Adapter from the existing coherent capsule snapshot to a disposable egui UI.
use crate::capsule_mirrors::{self, MonitorRect};
use crate::capsule_style_menu as menu;
use openless_capsule::Picker;
use openless_core::SessionId;
use crate::types::{CapsuleDisplayMode, CapsulePayload, CapsuleState, CapsuleStyle, ThemeMode};
use openless_capsule::{
    supervisor::CapsuleSupervisor, Action, CapsuleLabels, CapsulePopupState, Frame,
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use tauri::{Emitter, Manager};

struct ActivePicker {
    session: SessionId,
    owner: Option<menu::Owner>,
    values: Vec<String>,
    view: Picker,
}

#[derive(Default)]
struct Presentation {
    picker: Option<ActivePicker>,
    last_sequence: u64,
    frame: Option<Frame>,
    mode: CapsuleDisplayMode,
    bounds: Vec<Option<[i32; 4]>>,
    foreground: Option<MonitorRect>,
    foreground_captured: bool,
}

impl Presentation {
    // Rendering and idle events can arrive from different tasks. Keep the
    // watermark even after teardown so late frames cannot reopen a session.
    fn accept_sequence(&mut self, sequence: u64) -> bool {
        if sequence < self.last_sequence {
            return false;
        }
        self.last_sequence = sequence;
        true
    }

    fn update_theme(&mut self, theme: openless_capsule::ThemeMode) -> bool {
        let Some(frame) = self.frame.as_mut() else {
            return false;
        };
        if frame.theme == theme {
            return false;
        }
        frame.theme = theme;
        true
    }
}

pub(crate) struct NativeCapsule {
    executable: std::path::PathBuf,
    on_action: Arc<dyn Fn(String, Action) + Send + Sync>,
    on_health_change: Arc<dyn Fn() + Send + Sync>,
    supervisors: parking_lot::Mutex<Vec<CapsuleSupervisor>>,
    app: tauri::AppHandle,
    locale: parking_lot::Mutex<String>,
    latest: parking_lot::Mutex<Presentation>,
    pending_style_request: AtomicBool,
    position_pending: AtomicBool,
    layout_epoch: AtomicU64,
    /// Bumped by every presentation and stop; a pending exit only reaps the
    /// helpers if nothing was shown after it started.
    exit_epoch: AtomicU64,
    /// (native target name, UI locale) -> localized target name.
    translation_name: parking_lot::Mutex<Option<(String, String, String)>>,
}

/// `DEFAULT_CAPSULE_EXIT_MS` (180) plus a frame: the default capsule's exit
/// motion plays on the helper before the host reaps it.
const EXIT_MS: u64 = 200;

fn projected_dictation_session(
    capture: Option<openless_core::SessionId>,
    jobs: &[openless_core::DictationStateSnapshot],
) -> Option<openless_core::SessionId> {
    capture.or_else(|| jobs.first().and_then(|job| job.session_id))
}

impl NativeCapsule {
    pub(crate) fn new(app: tauri::AppHandle) -> Result<Self, String> {
        let path = openless_desktop_tauri::native::helper_path()
            .ok_or_else(|| "native capsule helper missing".to_owned())?;
        let app_for_action = app.clone();
        let action: Arc<dyn Fn(String, Action) + Send + Sync> =
            Arc::new(move |session_id: String, action: Action| {
                let app = app_for_action.clone();
                tauri::async_runtime::spawn(async move {
                    if !matches!(action, Action::Cancel | Action::Confirm) {
                        let coordinator = app.state::<Arc<crate::coordinator::Coordinator>>();
                        if let Some(native) = coordinator.tauri_host().native_capsule() {
                            native.picker_action(&session_id, action);
                        }
                        return;
                    }
                    if let Some(ask) = app.try_state::<Arc<crate::ask_window::Desktop>>() {
                        if (match action {
                            Action::Cancel => ask.capsule_cancel(&session_id),
                            Action::Confirm => ask.capsule_stop(&session_id),
                            _ => false,
                        }) || ask.recognizes_capsule(&session_id) {
                            return;
                        }
                    }
                    let coordinator = app.state::<Arc<crate::coordinator::Coordinator>>();
                    let backend = coordinator.backend();
                    let Ok(uuid) = uuid::Uuid::parse_str(&session_id) else {
                        return;
                    };
                    let id = SessionId::from_uuid(uuid);
                    if coordinator.selection_voice_owns_capsule() {
                        let control = match action {
                            Action::Confirm => openless_core::RecordingControlAction::Stop,
                            Action::Cancel => openless_core::RecordingControlAction::Cancel,
                            _ => return,
                        };
                        match coordinator.control_selection_voice_capsule(id, control).await {
                            Ok(true) => return,
                            Ok(false) => {}
                            Err(error) => {
                                log::warn!("[native-capsule] selection voice action failed: {error}");
                                return;
                            }
                        }
                    }
                    // Recheck Core ownership after the process/async hop. A delayed
                    // action can never operate on a newly started dictation.
                    if let Ok(qa) = backend.services().qa.snapshot().await {
                        if qa.session_id.map(|id| id.to_string()).as_deref()
                            == Some(session_id.as_str())
                        {
                            match action {
                                Action::Cancel => {
                                    let _ = backend.services().qa.cancel(qa.session_id).await;
                                }
                                Action::Confirm
                                    if qa.phase == openless_core::QaPhase::Recording =>
                                {
                                    if let Some(id) = qa.session_id {
                                        let _ = backend.services().qa.stop_recording(id).await;
                                    }
                                }
                                _ => {}
                            }
                            return;
                        }
                    }
                    let snapshot = backend.snapshot();
                    let current = snapshot.dictation.session_id == Some(id);
                    match action {
                        Action::Cancel => {
                            let processing = snapshot.processing_dictations.iter()
                                .any(|task| task.session_id == Some(id));
                            if current || processing {
                                let _ = backend.cancel_dictation(Some(id)).await;
                            }
                        }
                        Action::Confirm => {
                            // Starting is already displayed as recording. Core can
                            // stop that exact capture while its device is opening.
                            if current && matches!(
                                snapshot.dictation.phase,
                                openless_core::DictationPhase::Starting
                                    | openless_core::DictationPhase::Recording
                            ) {
                                let _ = backend.submit_dictation_session(id, Default::default()).await;
                            }
                        }
                        _ => {}
                    }
                });
            });
        let handle = tauri::async_runtime::handle().inner().clone();
        let health_app = app.clone();
        let on_health_change: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = health_app.emit("native-capsule:health-changed", ());
        });
        let supervisor = CapsuleSupervisor::spawn_tracked(
            &handle,
            path.clone(),
            Arc::clone(&action),
            Arc::clone(&on_health_change),
            openless_desktop_tauri::native::track_helper,
        );
        let saved_locale = app
            .path()
            .app_config_dir()
            .ok()
            .and_then(|path| std::fs::read_to_string(path.join("native-capsule.locale")).ok());
        let locale = saved_locale
            .unwrap_or_else(|| std::env::var("LANG").unwrap_or_else(|_| "en".into()))
            .replace('_', "-");
        Ok(Self {
            executable: path,
            on_action: action,
            on_health_change,
            supervisors: parking_lot::Mutex::new(vec![supervisor]),
            app,
            locale: parking_lot::Mutex::new(locale),
            latest: parking_lot::Mutex::new(Presentation::default()),
            pending_style_request: AtomicBool::new(false),
            position_pending: AtomicBool::new(false),
            layout_epoch: AtomicU64::new(0),
            exit_epoch: AtomicU64::new(0),
            translation_name: parking_lot::Mutex::new(None),
        })
    }
    pub(crate) fn can_pick(&self, session: SessionId) -> bool {
        let latest = self.latest.lock();
        latest.frame.as_ref().is_some_and(|frame| {
            frame.accepts(&session.to_string(), frame.sequence, Action::Confirm)
                && !frame.state.qa && !frame.state.selection_polish
        }) && !latest.bounds.is_empty()
            && self.supervisors.lock().iter().any(CapsuleSupervisor::is_ready)
    }

    fn open_picker(
        &self,
        session: SessionId,
        owner: Option<menu::Owner>,
        choices: Vec<(String, String)>,
        selected_value: &str,
    ) {
        static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
        let mut latest = self.latest.lock();
        let valid = latest.frame.as_ref().is_some_and(|frame| {
            frame.accepts(&session.to_string(), frame.sequence, Action::Confirm)
                && !frame.state.qa && !frame.state.selection_polish
                && (owner.is_some() || frame.state.translation_active)
        });
        if !valid || choices.is_empty() {
            drop(latest);
            if let Some(owner) = owner {
                menu::close("capsule", session, &owner.menu_id);
            }
            return;
        }
        let (values, labels): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        let selected = values.iter().position(|value| value == selected_value);
        let previous = latest.picker.replace(ActivePicker {
            session,
            owner,
            values,
            view: Picker {
                token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
                labels,
                selected,
                highlighted: selected.unwrap_or(0),
            },
        });
        self.send_frames(&latest);
        drop(latest);
        if let Some(owner) = previous.and_then(|picker| picker.owner) {
            menu::close("capsule", owner.session_id, &owner.menu_id);
        }
    }

    fn picker_action(&self, session: &str, action: Action) {
        let Ok(id) = uuid::Uuid::parse_str(session) else { return };
        let session = SessionId::from_uuid(id);
        let backend = self.app.state::<Arc<crate::coordinator::Coordinator>>().backend();
        let (token, index) = match action {
            Action::OpenLanguage => {
                let Some(target) = backend.dictation_translation_target()
                    .filter(|target| target.mutable && target.session_id == session)
                else { return };
                let locale = self.locale.lock().clone();
                let choices = openless_core::language_catalog::catalog_entries().into_iter()
                    .filter(|(_, name)| openless_core::shared_types::translation_effective(
                        true, name, &target.working_languages,
                    ))
                    .map(|(code, name)| {
                        let label = localized_language_name(&code, &locale).unwrap_or_else(|| name.clone());
                        (name, label)
                    })
                    .collect();
                self.open_picker(session, None, choices, &target.target_language);
                return;
            }
            Action::Pick { token, index } => (token, Some(index)),
            Action::Dismiss { token } => (token, None),
            _ => return,
        };
        let mut latest = self.latest.lock();
        let Some(picker) = latest.picker.as_ref() else { return };
        if picker.session != session || picker.view.token != token {
            return;
        }
        let value = index.and_then(|index| picker.values.get(index)).cloned();
        let owner = latest.picker.take().and_then(|picker| picker.owner);
        self.send_frames(&latest);
        drop(latest);
        // Checking native focus can synchronously deliver Closed. Never hold
        // the presentation lock while calling the shared menu controller.
        if let Some(owner) = owner {
            if !menu::owner_current(&owner) || !menu::close("capsule", session, &owner.menu_id) {
                return;
            }
            if let Some(style_pack_id) = value {
                let selection = openless_core::DictationStyleSelection::StylePack { style_pack_id };
                if let Err(error) = backend.update_dictation_style(session, selection) {
                    log::warn!("[native-capsule] style selection failed: {error}");
                }
            }
        } else if let Some(language) = value {
            if let Err(error) = backend.select_dictation_translation_target(session, language) {
                log::warn!("[native-capsule] translation selection failed: {error}");
            }
        }
    }

    pub(crate) fn style_event(&self, event: menu::Event) {
        match event {
            menu::Event::Request(request) => {
                // A hotkey can beat the first frame or the helper handshake.
                // Replay only the controller's still-current request after Ready.
                if !self.can_pick(request.session_id) {
                    self.pending_style_request.store(true, Ordering::Release);
                    return;
                }
                let backend = self.app.state::<Arc<crate::coordinator::Coordinator>>().backend();
                let Some(target) = backend.dictation_style_target().filter(|target| {
                    target.mutable && target.session_id == request.session_id
                        && !target.available_styles.is_empty()
                }) else { return };
                let request_id = Some(request.request_id.as_str());
                let Ok(owner) = menu::reservation("capsule", target.session_id, request_id) else { return };
                if menu::commit(owner.clone(), request_id).is_err() {
                    return;
                }
                let choices = target.available_styles.into_iter().map(|pack| (pack.id, pack.name)).collect();
                self.open_picker(target.session_id, Some(owner), choices, target.style_pack_id.as_deref().unwrap_or_default());
            }
            menu::Event::Closed(closed) => {
                let mut latest = self.latest.lock();
                if latest.picker.as_ref().and_then(|p| p.owner.as_ref()).is_some_and(|owner| {
                    owner.session_id == closed.session_id && owner.menu_id == closed.menu_id
                }) {
                    latest.picker = None;
                    self.send_frames(&latest);
                }
            }
            menu::Event::Validate(_) => menu::refresh(),
            menu::Event::Key(key) => {
                if !menu::is_owner(&key) { return; }
                let mut latest = self.latest.lock();
                let Some(picker) = latest.picker.as_mut() else { return };
                if !picker.owner.as_ref().is_some_and(|owner| owner.menu_id == key.menu_id) {
                    return;
                }
                let view = &mut picker.view;
                let token = view.token;
                let count = view.labels.len();
                let action = match key.key {
                    menu::Key::Escape => Action::Dismiss { token },
                    menu::Key::Enter if !key.repeat => Action::Pick { token, index: view.highlighted },
                    menu::Key::Enter => return,
                    menu::Key::ArrowDown | menu::Key::ArrowUp => {
                        let step = if key.key == menu::Key::ArrowDown { 1 } else { count - 1 };
                        view.highlighted = (view.highlighted + step) % count;
                        self.send_frames(&latest);
                        return;
                    }
                };
                drop(latest);
                self.picker_action(&key.session_id.to_string(), action);
            }
        }
    }

    pub(crate) fn set_locale(&self, locale: String) {
        *self.locale.lock() = locale;
    }
    fn current_theme(&self) -> openless_capsule::ThemeMode {
        let coordinator = self.app.state::<Arc<crate::coordinator::Coordinator>>();
        match coordinator.backend().get_preferences().theme_mode {
            ThemeMode::System => openless_capsule::ThemeMode::System,
            ThemeMode::Light => openless_capsule::ThemeMode::Light,
            ThemeMode::Dark => openless_capsule::ThemeMode::Dark,
        }
    }
    /// Restyle an existing helper without replaying recording state or reversing its exit.
    pub(crate) fn refresh_theme(&self) {
        let mut latest = self.latest.lock();
        if latest.update_theme(self.current_theme()) {
            self.send_frames(&latest);
        }
    }
    /// The text also feeds the "transcribing" label, so it is sent even when
    /// the transcript rail is turned off (`Frame::show_transcript`).
    pub(crate) fn update_transcript(&self, session_id: &str, text: String) {
        let mut latest = self.latest.lock();
        if let Some(frame) = latest.frame.as_mut() {
            if frame.update_transcript(session_id, text) {
                self.send_frames(&latest);
            }
        }
    }
    pub(crate) fn update_processing_jobs(&self, jobs: &[openless_core::DictationStateSnapshot]) {
        let mut latest = self.latest.lock();
        if let Some(frame) = latest.frame.as_mut() {
            let background: Vec<_> = jobs.iter().filter(|job| job.session_id.map(|id| id.to_string()).as_deref() != Some(frame.session_id.as_str())).collect();
            let count = background.len();
            let session_id = background.first().and_then(|job| job.session_id).map(|id| id.to_string());
            let translation = background.first().is_some_and(|job| job.translation_active);
            if frame.processing_count != count || frame.processing_session_id != session_id || frame.processing_translation != translation {
                frame.processing_count = count;
                frame.processing_translation = translation;
                frame.processing_session_id = session_id;
                self.send_frames(&latest);
            }
        }
    }
    pub(crate) fn last_error(&self) -> Option<String> {
        self.supervisors
            .lock()
            .iter()
            .find_map(CapsuleSupervisor::last_error)
    }
    pub(crate) fn stop(&self) {
        let mut latest = self.latest.lock();
        self.stop_locked(&mut latest);
    }
    fn stop_locked(&self, latest: &mut Presentation) {
        self.pending_style_request.store(false, Ordering::Release);
        *latest = Presentation {
            last_sequence: latest.last_sequence,
            ..Default::default()
        };
        self.exit_epoch.fetch_add(1, Ordering::SeqCst);
        self.layout_epoch.fetch_add(1, Ordering::Relaxed);
        for supervisor in self.supervisors.lock().iter() {
            supervisor.stop();
        }
    }
    /// Replays the last frame as its exit and reaps the helpers once the
    /// motion is over. The spectral style dismisses immediately.
    fn leave(self: &Arc<Self>, sequence: u64) {
        let mut latest = self.latest.lock();
        if !latest.accept_sequence(sequence) {
            return;
        }
        latest.picker = None;
        let exiting = latest.frame.as_ref().is_some_and(|frame| frame.leaving);
        let animated = latest
            .frame
            .as_ref()
            .is_some_and(|frame| frame.state.style != "siri")
            && !latest.bounds.is_empty();
        if exiting {
            return;
        }
        if !animated {
            self.stop_locked(&mut latest);
            return;
        }
        latest.frame = latest.frame.take().map(|frame| frame.into_leaving(sequence));
        self.send_frames(&latest);
        let epoch = self.exit_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        drop(latest);
        let native = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(EXIT_MS)).await;
            let mut latest = native.latest.lock();
            if native.exit_epoch.load(Ordering::SeqCst) == epoch {
                native.stop_locked(&mut latest);
            }
        });
    }
    /// The session's target language, named in the UI language as the
    /// WebView badge does with `Intl.DisplayNames`.
    fn translation_target(&self, saved: &str) -> String {
        let coordinator = self.app.state::<Arc<crate::coordinator::Coordinator>>();
        let target = coordinator
            .backend()
            .dictation_translation_target()
            .map(|target| target.target_language)
            .filter(|target| !target.trim().is_empty())
            .unwrap_or_else(|| saved.to_owned());
        let native =
            openless_core::language_catalog::native_language_name(&target).unwrap_or(target);
        let locale = self.locale.lock().clone();
        let mut cache = self.translation_name.lock();
        if let Some((cached, cached_locale, name)) = cache.as_ref() {
            if *cached == native && *cached_locale == locale {
                return name.clone();
            }
        }
        let name = openless_core::language_catalog::language_code(&native)
            .and_then(|code| localized_language_name(&code, &locale))
            .unwrap_or_else(|| native.clone());
        *cache = Some((native, locale, name.clone()));
        name
    }
    pub(crate) fn present(
        self: &Arc<Self>,
        payload: &CapsulePayload,
        sequence: u64,
        transcript: String,
    ) {
        let coordinator = self.app.state::<Arc<crate::coordinator::Coordinator>>();
        let preferences = coordinator.backend().get_preferences();
        if !preferences.show_capsule && !payload.selection_polish {
            let mut latest = self.latest.lock();
            if latest.accept_sequence(sequence) {
                self.stop_locked(&mut latest);
            }
            return;
        }
        let phase = match payload.state {
            CapsuleState::Idle => "idle",
            CapsuleState::Recording => "recording",
            CapsuleState::Transcribing => "transcribing",
            CapsuleState::Polishing => "polishing",
            CapsuleState::Done => "completed",
            CapsuleState::Cancelled => "cancelled",
            CapsuleState::Error => "failed",
        };
        let snapshot = coordinator.backend().snapshot();
        let interactive = if coordinator.selection_voice_owns_capsule() {
            payload.session_id.as_deref().is_some_and(|id| {
                coordinator.selection_voice_capsule_interactive(id, payload.state)
            })
        } else {
            matches!(
                payload.state,
                CapsuleState::Recording | CapsuleState::Transcribing | CapsuleState::Polishing
            ) && projected_dictation_session(snapshot.dictation.session_id, &snapshot.processing_dictations)
                .is_some_and(|id| Some(id.to_string()) == payload.session_id)
        };
        let style = match preferences.capsule_style {
            CapsuleStyle::Siri => "siri",
            CapsuleStyle::Classic => "classic",
            CapsuleStyle::Typeless => "typeless",
        };
        let transcript = if matches!(
            payload.state,
            CapsuleState::Recording | CapsuleState::Transcribing | CapsuleState::Polishing
        ) {
            transcript
        } else {
            String::new()
        };
        let processing_jobs: Vec<_> = snapshot.processing_dictations.into_iter()
            .filter(|job| job.session_id.map(|id| id.to_string()) != payload.session_id).collect();
        let reference_notice_meta = payload.session_id.as_deref().and_then(crate::dictation_references::notice_meta);
        let mut frame = Frame {
            // The same immutable notice epoch/deadline is forwarded on repaint
            // and preference refresh; the renderer expires its cached frame.
            session_id: payload.session_id.clone().unwrap_or_default(),
            sequence,
            state: CapsulePopupState {
                reference_count: payload.reference_count,
                reference_notice: payload.reference_notice.clone(),
                reference_notice_id: reference_notice_meta.as_ref().map(|meta| meta.0.clone()),
                reference_notice_expires_at_ms: reference_notice_meta.as_ref().map(|meta| meta.1),
                phase: phase.into(),
                text: payload.message.clone().unwrap_or_default(),
                audio_level: (!payload.warming).then_some(payload.level),
                translation_active: payload.translation,
                skip_auto_style: payload.skip_auto_style,
                style_pack_id: payload.style_pack_id.clone(),
                style_pack_name: payload.style_pack_name.clone(),
                style: style.into(),
                warming: payload.warming && payload.state == CapsuleState::Recording,
                operating: payload.operating,
                inserted_chars: payload.inserted_chars,
                selection_polish: payload.selection_polish,
                qa: payload.qa,
                translation_target: payload
                    .translation
                    .then(|| self.translation_target(&preferences.translation_target_language)),
            },
            transcript,
            show_transcript: preferences.capsule_transcript_enabled,
            transcript_font_size: preferences.capsule_transcript_font_size as f32,
            processing_count: processing_jobs.len(),
            processing_translation: processing_jobs.first().is_some_and(|job| job.translation_active),
            processing_session_id: processing_jobs.first().and_then(|task| task.session_id).map(|id| id.to_string()),
            labels: CapsuleLabels::for_locale(&self.locale.lock()),
            theme: match preferences.theme_mode {
                ThemeMode::System => openless_capsule::ThemeMode::System,
                ThemeMode::Light => openless_capsule::ThemeMode::Light,
                ThemeMode::Dark => openless_capsule::ThemeMode::Dark,
            },
            leaving: false,
            bounds: None,
            interactive,
        };
        if !frame.visible() {
            self.leave(sequence);
            return;
        }
        let mode = crate::tauri_coordinator_host::normalized_display_mode(
            preferences.capsule_display_mode,
        );
        let mut latest = self.latest.lock();
        if !latest.accept_sequence(sequence) {
            return;
        }
        // Serialize with preference refreshes so an older pending frame cannot
        // restore the previous theme after a settings event.
        frame.theme = self.current_theme();
        // A new presentation reverses a running exit on the same helpers.
        self.exit_epoch.fetch_add(1, Ordering::SeqCst);
        let layout_epoch = latest.frame.is_none().then(|| {
            self.layout_epoch.fetch_add(1, Ordering::Relaxed) + 1
        });
        let needs_position = latest.mode != mode
            || latest.frame.as_ref().is_none_or(|previous| {
                previous.session_id != frame.session_id
                    || (frame.state.phase == "recording" && previous.state.phase != "recording")
            });
        if needs_position {
            latest.bounds.clear();
            latest.foreground = None;
            latest.foreground_captured = false;
        }
        if latest.picker.as_ref().is_some_and(|picker| {
            !frame.interactive || frame.state.phase != "recording"
                || frame.session_id != picker.session.to_string()
                || (picker.owner.is_none() && !frame.state.translation_active)
        }) {
            latest.picker = None;
        }
        latest.mode = mode;
        latest.frame = Some(frame);
        if !latest.bounds.is_empty() {
            self.send_frames(&latest);
        }
        drop(latest);
        if needs_position {
            self.request_layout();
        }
        if let Some(epoch) = layout_epoch {
            let native = Arc::clone(self);
            // Continue following pointer/topology changes after microphone frames stop.
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    if native.layout_epoch.load(Ordering::Relaxed) != epoch {
                        break;
                    }
                    if native.pending_style_request.swap(false, Ordering::AcqRel) {
                        if let Some(request) = menu::pending("capsule") {
                            native.style_event(menu::Event::Request(request));
                        }
                    }
                    if native.latest.lock().picker.is_some() {
                        menu::refresh();
                    }
                    native.request_layout();
                }
            });
        }
    }

    fn request_layout(self: &Arc<Self>) {
        if self.position_pending.swap(true, Ordering::Relaxed) {
            return;
        }
        let native = Arc::clone(self);
        if let Err(error) = self.app.run_on_main_thread(move || {
            native.position_pending.store(false, Ordering::Relaxed);
            native.refresh_layout();
        }) {
            self.position_pending.store(false, Ordering::Relaxed);
            log::warn!("[native-capsule] monitor placement failed: {error}");
        }
    }

    fn refresh_layout(&self) {
        let mut latest = self.latest.lock();
        if latest.frame.is_none() {
            return;
        }
        let coordinator = self.app.state::<Arc<crate::coordinator::Coordinator>>();
        let mode = crate::tauri_coordinator_host::normalized_display_mode(
            coordinator.backend().get_preferences().capsule_display_mode,
        );
        if latest.mode != mode {
            latest.mode = mode;
            latest.foreground = None;
            latest.foreground_captured = false;
        }
        let monitors: Vec<_> = self
            .app
            .available_monitors()
            .unwrap_or_default()
            .iter()
            .map(MonitorRect::from_tauri)
            .collect();
        let primary = self
            .app
            .primary_monitor()
            .ok()
            .flatten()
            .as_ref()
            .map(MonitorRect::from_tauri);
        let cursor = self
            .app
            .cursor_position()
            .ok()
            .map(|point| (point.x as i32, point.y as i32));
        if latest.mode == CapsuleDisplayMode::ForegroundWindowScreen
            && !latest.foreground_captured
            && latest
                .frame
                .as_ref()
                .is_some_and(|frame| frame.state.phase == "recording")
        {
            latest.foreground = coordinator
                .tauri_host()
                .capsule_window()
                .and_then(|capsule| capsule.capture_foreground_monitor());
            latest.foreground_captured = true;
        }
        latest.bounds = capsule_mirrors::display_targets(
            latest.mode,
            &monitors,
            primary,
            cursor,
            latest.foreground,
        )
        .into_iter()
        .map(|monitor| {
            let (width, height, x, y) =
                capsule_mirrors::capsule_placement(460.0, 158.0, 12.0, monitor);
            Some([x, y, width as i32, height as i32])
        })
        .collect();
        if latest.bounds.is_empty() {
            latest.bounds.push(None);
        }
        self.send_frames(&latest);
    }

    fn send_frames(&self, presentation: &Presentation) {
        let Some(frame) = &presentation.frame else {
            return;
        };
        let mut supervisors = self.supervisors.lock();
        // The same bounded mirror policy is used by regular WebView capsules.
        let previous_error = supervisors.iter().find_map(CapsuleSupervisor::last_error);
        supervisors.truncate(presentation.bounds.len());
        if previous_error != supervisors.iter().find_map(CapsuleSupervisor::last_error) {
            (self.on_health_change)();
        }
        while supervisors.len() < presentation.bounds.len() {
            supervisors.push(CapsuleSupervisor::spawn_tracked(
                tauri::async_runtime::handle().inner(),
                self.executable.clone(),
                Arc::clone(&self.on_action),
                Arc::clone(&self.on_health_change),
                openless_desktop_tauri::native::track_helper,
            ));
        }
        for (supervisor, bounds) in supervisors.iter().zip(&presentation.bounds) {
            let mut frame = frame.clone();
            frame.bounds = *bounds;
            let picker = presentation.picker.as_ref().map(|picker| picker.view.clone());
            if picker.is_some() {
                if let Some([_, top, _, height]) = &mut frame.bounds {
                    let extra = *height * 220 / 158;
                    *top -= extra;
                    *height += extra;
                }
            }
            supervisor.present_with_picker(frame, picker);
        }
    }
}

/// Windows has no per-call display locale; the native name is shown instead.
fn localized_language_name(_code: &str, _locale: &str) -> Option<String> {
    None
}

#[tauri::command]
pub(crate) fn native_capsule_set_locale(app: tauri::AppHandle, locale: String) {
    if !matches!(
        locale.as_str(),
        "zh-CN" | "zh-TW" | "en" | "ja" | "ko" | "es" | "fr" | "de"
    ) {
        return;
    }
    // Persist the helper locale so it survives app restarts.
    if let Ok(directory) = app.path().app_config_dir() {
        if std::fs::create_dir_all(&directory).is_ok() {
            let temporary = directory.join("native-capsule.locale.tmp");
            if std::fs::write(&temporary, locale.as_bytes()).is_ok() {
                // Windows rename does not replace an existing target.
                let target = directory.join("native-capsule.locale");
                let _ = std::fs::remove_file(&target);
                let _ = std::fs::rename(temporary, target);
            }
        }
    }
    if let Some(coordinator) = app.try_state::<Arc<crate::coordinator::Coordinator>>() {
        coordinator.tauri_host().set_native_capsule_locale(locale);
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn input_owner_projects_the_first_job_only_after_capture_releases() {
        let capture = openless_core::SessionId::new();
        let first = openless_core::SessionId::new();
        let second = openless_core::SessionId::new();
        let job = |id| openless_core::DictationStateSnapshot {
            session_id: Some(id), phase: openless_core::DictationPhase::Polishing,
            ..Default::default()
        };
        assert_eq!(projected_dictation_session(Some(capture), &[job(first), job(second)]), Some(capture));
        assert_eq!(projected_dictation_session(None, &[job(first), job(second)]), Some(first));
        assert_eq!(projected_dictation_session(None, &[job(second)]), Some(second));
        assert_eq!(projected_dictation_session(None, &[]), None);
    }

    #[test]
    fn a_theme_change_preserves_the_active_session_and_exit_state() {
        for phase in ["recording", "polishing", "completed"] {
            for leaving in [false, true] {
                let frame = Frame {
                    session_id: "theme-session".into(),
                    sequence: 42,
                    state: CapsulePopupState {
                        phase: phase.into(),
                        audio_level: Some(0.4),
                        ..Default::default()
                    },
                    transcript: "keep this transcript".into(),
                    show_transcript: true,
                    transcript_font_size: 15.0,
                    processing_count: 0,
                    processing_translation: false,
                    processing_session_id: None,
                    labels: CapsuleLabels::for_locale("zh-CN"),
                    theme: openless_capsule::ThemeMode::Light,
                    leaving,
                    bounds: Some([10, 20, 460, 158]),
                    interactive: !leaving,
                };
                let mut expected = frame.clone();
                expected.theme = openless_capsule::ThemeMode::Dark;
                let mut presentation = Presentation {
                    frame: Some(frame),
                    bounds: vec![Some([10, 20, 460, 158])],
                    ..Default::default()
                };
                assert!(presentation.update_theme(openless_capsule::ThemeMode::Dark));
                assert_eq!(presentation.frame.as_ref(), Some(&expected));
                assert_eq!(presentation.bounds, vec![Some([10, 20, 460, 158])]);
                assert!(!presentation.update_theme(openless_capsule::ThemeMode::Dark));
                assert!(presentation.update_theme(openless_capsule::ThemeMode::System));
            }
        }
    }

    #[test]
    fn a_theme_change_does_not_reopen_an_idle_capsule() {
        let mut presentation = Presentation::default();
        assert!(!presentation.update_theme(openless_capsule::ThemeMode::Dark));
        assert!(presentation.frame.is_none());
        assert!(presentation.bounds.is_empty());
    }
}
