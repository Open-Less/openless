use crate::{
    combo_hotkey::{ComboHotkeyEvent as Combo, ComboHotkeyMonitor},
    desktop_host::{self, runtime, AppHandle},
    hotkey::{self, HotkeyEvent, HotkeyMonitor, ShiftTranslationContext},
    mouse_dictation::MouseDictationMonitor,
    shortcut_binding::{
        binding_requires_mouse_hook, binding_requires_side_aware_hook, legacy_modifier_trigger,
    },
    side_aware_combo::SideAwareComboMonitor,
    types::{HotkeyBinding, HotkeyInstallError, HotkeyStatusState, HotkeyTrigger, ShortcutBinding},
};
use openless_core::SelectionVoiceHotkeyEdge as SelectionEdge;
use openless_core::{
    BackendError, BackendErrorCode, DictationHotkeyEdge as Edge, DictationOutputTarget,
    DictationPhase, DictationStartOptions, DictationStopOptions, HostAction,
    HotkeyRuntimeTarget as Target, HotkeyStatus, OpenLessBackend, SettingsEffectFailure as Failure,
    SettingsEffectKind as Effect, SettingsEffectPlan as Plan, SettingsEffectReceipt as Receipt,
    SettingsRuntime, UserPreferences,
};
use openless_desktop_host::capsule::capsule_feedback::VoiceActivationFeedback;
use openless_ui::HostMessage;
use parking_lot::Mutex;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Weak,
    },
    thread,
    time::Duration,
};

#[derive(Default)]
struct Registration {
    modifier: Option<HotkeyMonitor>,
    picker_conflicts: [bool; 4],
    side: Option<SideAwareComboMonitor>,
    mouse: Option<MouseDictationMonitor>,
    #[cfg(target_os = "macos")]
    dictation_key: Option<crate::macos_dictation_key::Monitor>,
    combos: Vec<ComboHotkeyMonitor>,
    combo_specs: Vec<(Shortcut, ShortcutBinding)>,
    dictation_tx: Option<mpsc::Sender<HotkeyEvent>>,
    combos_suspended: bool,
    conflicts: Vec<(ShortcutBinding, String)>,
}

impl Registration {
    fn conflict(&mut self, binding: ShortcutBinding, error: impl std::fmt::Display) {
        let keys = binding
            .modifiers
            .iter()
            .chain(std::iter::once(&binding.primary))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("+");
        self.conflicts.push((binding, format!("{keys}: {error}")));
    }
}

#[derive(Clone)]
enum Shortcut {
    Dictate,
    Note,
    Open,
    Previous,
    Select,
    Translate,
    Skip,
    Style(String),
}

#[derive(Clone)]
pub(crate) struct Platform {
    pub host: AppHandle,
    status: Arc<Mutex<HotkeyStatus>>,
    registered: Arc<Mutex<Registration>>,
    activation: Arc<Mutex<VoiceActivationFeedback>>,
    capturing: Arc<AtomicBool>,
    main: thread::ThreadId,
    settings: async_channel::Sender<()>,
}

fn invalid(message: impl ToString) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message.to_string())
}

// Shortcut capture suppresses new commands, but invalidating an existing
// Voice Q&A gesture must still release its microphone or close its window.
fn is_voice_qa_cleanup(event: HotkeyEvent) -> bool {
    #[cfg(target_os = "macos")]
    {
        use openless_desktop_host::voice_qa_hotkey::VoiceQaHotkeyAction::{Cancel, Dismiss};
        matches!(event, HotkeyEvent::VoiceQa(Cancel { .. } | Dismiss { .. }))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = event;
        false
    }
}

fn active_context(
    weak: &Weak<OpenLessBackend>,
    translation: bool,
) -> Option<ShiftTranslationContext> {
    let core = weak.upgrade()?;
    let state = core.snapshot();
    if !matches!(
        state.dictation.phase,
        DictationPhase::Starting | DictationPhase::Recording
    ) {
        return None;
    }
    Some(ShiftTranslationContext {
        session_id: state.dictation.session_id?,
        preferences_revision: state.preferences_revision,
        tap_count: if translation {
            core.get_preferences().translation_shift_tap_count()
        } else {
            1
        },
        held_recording_key: None,
    })
}

fn relay<T: Send + 'static>(
    name: &str,
    rx: mpsc::Receiver<T>,
    mut consume: impl FnMut(T) + Send + 'static,
) -> anyhow::Result<()> {
    thread::Builder::new()
        .name(format!("openless-{name}"))
        .spawn(move || {
            for edge in rx {
                consume(edge);
            }
        })?;
    Ok(())
}

async fn dispatch(
    core: Arc<OpenLessBackend>,
    edge: Edge,
    activation: Arc<Mutex<VoiceActivationFeedback>>,
) {
    if let Some(changed) = core.accept_voice_activation_hotkey_edge(edge) {
        if changed {
            activation
                .lock()
                .request(core.voice_activation_hotkey_intent());
            report(&core, core.reconcile_voice_activation_hotkey().await);
        }
        return;
    }
    let previous = core.snapshot().dictation.session_id;
    let worker = core.clone();
    let mut operation = runtime::spawn(async move {
        report(&worker, worker.dispatch_dictation_hotkey_edge(edge).await);
    });
    if let Some(id) = previous {
        tokio::select! {
            _=&mut operation=>{},
            _=core.wait_for_dictation_submission(id)=>{},
        }
    } else {
        let _ = operation.await;
    }
}

fn report<T>(core: &OpenLessBackend, result: Result<T, BackendError>) {
    if let Err(err) = result {
        if matches!(
            err.code,
            BackendErrorCode::Cancelled | BackendErrorCode::InvalidState
        ) {
            return;
        }
        let _ = core.request_host_action(HostAction::Notify(err.message));
    }
}

async fn action(core: Arc<OpenLessBackend>, action: Shortcut) {
    match action {
        Shortcut::Dictate | Shortcut::Select => unreachable!(),
        Shortcut::Open => {
            let _ = core.request_host_action(HostAction::FocusMain);
        }
        Shortcut::Previous => report(&core, core.activate_previous_style_pack()),
        Shortcut::Style(id) => report(&core, core.activate_style_pack(&id)),
        Shortcut::Translate => report(
            &core,
            core.update_dictation_translation_requested(true).await,
        ),
        Shortcut::Skip => {
            if let Some(id) = core.snapshot().dictation.session_id {
                report(&core, crate::capsule_picker::toggle(&core, id));
            }
        }
        Shortcut::Note => match core.snapshot().dictation.phase {
            DictationPhase::Idle => report(
                &core,
                core.start_dictation_with_options(DictationStartOptions {
                    insert_text: false,
                    output_target: DictationOutputTarget::QuickNote,
                    ..Default::default()
                })
                .await,
            ),
            DictationPhase::Starting | DictationPhase::Recording
                if matches!(
                    core.dictation_output_target(),
                    Some(DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided)
                ) =>
            {
                report(
                    &core,
                    core.stop_dictation_with_options(DictationStopOptions {
                        quick_note: Some(true),
                        ..Default::default()
                    })
                    .await,
                );
            }
            _ => {}
        },
    }
}

impl Platform {
    pub fn new(host: AppHandle, status: Arc<Mutex<HotkeyStatus>>, main: thread::ThreadId) -> Self {
        let (settings, updates) = async_channel::bounded(1);
        let backend = desktop_host::backend(&host).map(|core| Arc::downgrade(&core));
        runtime::spawn(async move {
            let mut current = crate::live_settings::LiveSettings::default();
            while updates.recv().await.is_ok() {
                let Some(core) = backend.as_ref().and_then(Weak::upgrade) else {
                    break;
                };
                if core.ensure_runtime_ready().is_ok() {
                    current.apply(&core, &core.get_preferences()).await;
                }
            }
        });
        Self {
            settings,
            host,
            status,
            registered: Arc::default(),
            activation: Arc::default(),
            capturing: Arc::default(),
            main,
        }
    }

    fn make_combo_route(
        &self,
        core: &Arc<OpenLessBackend>,
        keys: mpsc::Sender<HotkeyEvent>,
        command: Shortcut,
    ) -> impl FnMut(Combo) + Send + 'static {
        let muted = self.capturing.clone();
        let weak = Arc::downgrade(core);
        let send = self.host.messages.clone();
        let mut held = None;
        move |edge| {
            if muted.load(Ordering::Acquire) {
                held = None;
                return;
            }
            match (&command, edge) {
                (Shortcut::Dictate, Combo::Pressed { at }) if held.is_none() => {
                    let press_id = hotkey::next_press_id();
                    held = Some(press_id);
                    let _ = keys.send(HotkeyEvent::Pressed { at, press_id });
                }
                (Shortcut::Dictate, Combo::Released { at }) => {
                    if let Some(press_id) = held.take() {
                        let _ = keys.send(HotkeyEvent::Released {
                            at,
                            press_id,
                            combined: false,
                        });
                    }
                }
                (Shortcut::Select, Combo::Pressed { at }) if held.is_none() => {
                    held = Some(hotkey::next_press_id());
                    let _ =
                        send.try_send(HostMessage::SelectionEdge(SelectionEdge::Pressed { at }));
                }
                (Shortcut::Select, Combo::Released { at }) if held.take().is_some() => {
                    let _ =
                        send.try_send(HostMessage::SelectionEdge(SelectionEdge::Released { at }));
                }
                (Shortcut::Dictate | Shortcut::Select, _) => {}
                (_, Combo::Pressed { .. }) => {
                    if let Some(core) = weak.upgrade() {
                        runtime::spawn(action(core, command.clone()));
                    }
                }
                _ => {}
            }
        }
    }

    fn monitors(&self, target: Target) -> anyhow::Result<Registration> {
        let Some(core) = desktop_host::backend(&self.host) else {
            anyhow::bail!("Core is shutting down");
        };
        let mut bindings = Registration {
            picker_conflicts: crate::capsule_style_menu::blocked_keys(&target),
            ..Default::default()
        };
        let modifier = legacy_modifier_trigger(&target.dictation);
        let binding = HotkeyBinding {
            trigger: modifier.unwrap_or(HotkeyTrigger::Custom),
            mode: target.dictation_mode,
            keys: None,
        };
        let (tx, events) = mpsc::channel();
        let (cancel, esc) = mpsc::channel();
        let (combined, aborts) = mpsc::channel();
        let shift = target.translation.modifiers.is_empty()
            && target.translation.primary.eq_ignore_ascii_case("shift");
        let translation = (!shift)
            .then(|| legacy_modifier_trigger(&target.translation))
            .flatten();
        let selection = target
            .selection_polish
            .as_ref()
            .and_then(legacy_modifier_trigger);
        let skip = legacy_modifier_trigger(&target.skip_auto_style);
        let result = HotkeyMonitor::start(binding, tx.clone(), cancel, combined.clone());
        let mut status = HotkeyStatus::for_profile(core.platform_profile());
        match result {
            Ok(monitor) => {
                monitor.update_modifier_shortcuts(None, selection, translation);
                monitor.set_recording_active(self.capturing.load(Ordering::Acquire));
                if shift
                    && !matches!(
                        modifier,
                        Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)
                    )
                {
                    let weak = Arc::downgrade(&core);
                    monitor.set_shift_translation_source(Arc::new(move || {
                        active_context(&weak, true)
                    }));
                }
                if let Some(key) = skip {
                    let weak = Arc::downgrade(&core);
                    monitor.set_skip_auto_style_source(Arc::new(move || {
                        Some((active_context(&weak, false)?, key))
                    }));
                }
                #[cfg(target_os = "macos")]
                {
                    let weak_qa = Arc::downgrade(&core);
                    monitor.set_voice_qa_ordinary_active_source(Arc::new(move || {
                        weak_qa.upgrade().is_none_or(|core| !core.can_start_voice_qa_hotkey())
                    }));
                }
                status.adapter = monitor.kind();
                status.state = HotkeyStatusState::Installed;
                bindings.modifier = Some(monitor);
            }
            Err(err) => {
                status.state = HotkeyStatusState::Failed;
                status.message = Some(err.to_string());
                status.last_error = Some(err);
            }
        }
        let muted = self.capturing.clone();
        let weak = Arc::downgrade(&core);
        let send = self.host.messages.clone();
        let activation = self.activation.clone();
        relay("dictation-edges", events, move |event| {
            if muted.load(Ordering::Acquire) && !is_voice_qa_cleanup(event) {
                if matches!(event, HotkeyEvent::FnRecordingPressed) {
                    let _ = send.try_send(HostMessage::FnPressed);
                }
                return;
            }
            let Some(core) = weak.upgrade() else { return };
            match event {
                HotkeyEvent::Pressed { press_id, at } => runtime::handle().block_on(dispatch(
                    core,
                    Edge::Pressed { press_id, at },
                    activation.clone(),
                )),
                HotkeyEvent::Released {
                    press_id,
                    at,
                    combined,
                } => {
                    if combined {
                        core.accept_voice_activation_hotkey_edge(Edge::Combined { press_id, at });
                    }
                    runtime::handle().block_on(dispatch(
                        core,
                        Edge::Released { press_id, at },
                        activation.clone(),
                    ));
                }
                HotkeyEvent::TranslationShiftTapped(c) => report(
                    &core,
                    core.toggle_dictation_translation_for_session(c.session_id),
                ),
                HotkeyEvent::SkipAutoStyleTapped(c) => {
                    report(&core, crate::capsule_picker::toggle(&core, c.session_id))
                }
                HotkeyEvent::TranslationModifierPressed => {
                    runtime::spawn(action(core, Shortcut::Translate));
                }
                HotkeyEvent::SelectionPolishShortcutPressed => {
                    let _ = send.try_send(HostMessage::SelectionEdge(SelectionEdge::Pressed {
                        at: std::time::Instant::now(),
                    }));
                }
                #[cfg(target_os = "macos")]
                HotkeyEvent::VoiceQa(action) => {
                    use openless_desktop_host::voice_qa_hotkey::VoiceQaHotkeyAction;
                    let gesture = match action {
                        VoiceQaHotkeyAction::Start { gesture_id } => {
                            openless_ui::VoiceQaGesture::Start { gesture_id }
                        }
                        VoiceQaHotkeyAction::StopAndSubmit { gesture_id } => {
                            openless_ui::VoiceQaGesture::StopAndSubmit { gesture_id }
                        }
                        VoiceQaHotkeyAction::Cancel { gesture_id } => {
                            openless_ui::VoiceQaGesture::Cancel { gesture_id }
                        }
                        VoiceQaHotkeyAction::Dismiss { gesture_id } => {
                            openless_ui::VoiceQaGesture::Dismiss { gesture_id }
                        }
                    };
                    let _ = send.try_send(HostMessage::VoiceQa(gesture));
                }
                HotkeyEvent::QaShortcutPressed => {}
                HotkeyEvent::SelectionPolishShortcutReleased => {
                    let _ = send.try_send(HostMessage::SelectionEdge(SelectionEdge::Released {
                        at: std::time::Instant::now(),
                    }));
                }
                HotkeyEvent::FnRecordingPressed => {}
            }
        })?;
        let weak = Arc::downgrade(&core);
        let send = self.host.messages.clone();
        relay("cancel", esc, move |()| {
            if let Some(core) = weak.upgrade() {
                if let Some(id) = core.dictation_cancel_target() {
                    let _ = send.try_send(HostMessage::RecordingEscape(id));
                }
            }
        })?;
        let weak = Arc::downgrade(&core);
        let activation = self.activation.clone();
        relay("abort", aborts, move |edge| {
            if let Some(core) = weak.upgrade() {
                runtime::spawn(dispatch(
                    core,
                    Edge::Combined {
                        at: edge.at,
                        press_id: edge.press_id,
                    },
                    activation.clone(),
                ));
            }
        })?;
        let mut combos = vec![];
        if !target.dictation.is_unassigned() && modifier.is_none() {
            if binding_requires_side_aware_hook(&target.dictation) {
                match SideAwareComboMonitor::start(target.dictation.clone(), tx.clone(), combined) {
                    Ok(monitor) => bindings.side = Some(monitor),
                    Err(e) => {
                        status.state = HotkeyStatusState::Failed;
                        bindings.conflict(target.dictation, e)
                    }
                }
            } else {
                combos.push((Shortcut::Dictate, target.dictation));
            }
        }
        if !shift && translation.is_none() {
            combos.push((Shortcut::Translate, target.translation));
        }
        if skip.is_none() {
            combos.push((Shortcut::Skip, target.skip_auto_style));
        }
        if selection.is_none() {
            combos.extend(target.selection_polish.map(|v| (Shortcut::Select, v)));
        }
        combos.extend(target.quick_note.map(|v| (Shortcut::Note, v)));
        combos.extend(target.open_app.map(|v| (Shortcut::Open, v)));
        combos.extend(target.switch_style.map(|v| (Shortcut::Previous, v)));
        combos.extend(
            target
                .style_packs
                .into_iter()
                .map(|v| (Shortcut::Style(v.pack_id), v.binding)),
        );
        bindings.dictation_tx = Some(tx.clone());
        let capturing = self.capturing.load(Ordering::Acquire);
        bindings.combos_suspended = capturing;
        for (command, binding) in combos {
            if binding.is_unassigned() {
                continue;
            }
            let dictation = matches!(command, Shortcut::Dictate);
            let route = self.make_combo_route(&core, tx.clone(), command.clone());
            let install = || {
                if binding_requires_mouse_hook(&binding) {
                    #[cfg(target_os = "macos")]
                    if bindings.modifier.is_none() {
                        return Err("Mouse shortcuts require Accessibility access".to_owned());
                    }
                    let (key, receiver) = mpsc::channel();
                    let monitor =
                        MouseDictationMonitor::start(binding.clone(), key, self.capturing.clone())
                            .map_err(|e| e.to_string())?;
                    relay("mouse", receiver, route).map_err(|e| e.to_string())?;
                    bindings.mouse = Some(monitor);
                    return Ok(());
                }
                #[cfg(target_os = "macos")]
                if binding.primary == crate::macos_dictation_key::PRIMARY {
                    let (key, receiver) = mpsc::channel();
                    let monitor = crate::macos_dictation_key::Monitor::start(key)?;
                    relay("native-key", receiver, route).map_err(|e| e.to_string())?;
                    bindings.dictation_key = Some(monitor);
                    return Ok(());
                }
                bindings.combo_specs.push((command.clone(), binding.clone()));
                if !capturing {
                    let monitor =
                        ComboHotkeyMonitor::start(&binding, route).map_err(|e| e.to_string())?;
                    bindings.combos.push(monitor);
                }
                Ok::<_, String>(())
            };
            if let Err(error) = install() {
                if dictation {
                    status.state = HotkeyStatusState::Failed;
                }
                bindings.conflict(binding, error);
            }
        }
        if !bindings.conflicts.is_empty() {
            let mut replies: Vec<_> = status.message.take().into_iter().collect();
            replies.extend(bindings.conflicts.iter().map(|(_, reason)| reason.clone()));
            let message = replies.join("\n");
            status.message = Some(message.clone());
            status.last_error.get_or_insert(HotkeyInstallError {
                code: "registration_failed".into(),
                message,
            });
        }
        *self.status.lock() = status.clone();
        core.event_publisher().publish(
            None,
            openless_core::BackendEventKind::HotkeyStatusChanged(status),
        );
        Ok(bindings)
    }

    fn replace(&self, target: Target, editing: bool) -> Result<(), BackendError> {
        #[cfg(debug_assertions)]
        if std::env::var_os("OPENLESS_NO_GLOBAL_HOTKEYS").is_some() {
            return Ok(());
        }
        if thread::current().id() != self.main {
            let this = self.clone();
            let (tx, rx) = mpsc::sync_channel(1);
            let pending = Arc::new(AtomicBool::new(true));
            let active = pending.clone();
            self.host
                .messages
                .try_send(HostMessage::OnMain(Box::new(move || {
                    if active.swap(false, Ordering::AcqRel) {
                        let _ = tx.send(this.replace(target, editing));
                    }
                })))
                .map_err(|_| invalid("Main window unavailable"))?;
            return match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(v) => v,
                Err(_) if pending.swap(false, Ordering::AcqRel) => {
                    Err(invalid("Shortcut update timed out"))
                }
                Err(_) => rx.recv().map_err(invalid)?,
            };
        }
        let mut current = self.registered.lock();
        let previous = std::mem::take(&mut current.conflicts);
        *current = Registration::default();
        *current = self.monitors(target).map_err(invalid)?;
        let errors = current
            .conflicts
            .iter()
            .filter(|(key, _)| !editing || !previous.iter().any(|(old, _)| old == key))
            .map(|(_, message)| message.as_str())
            .collect::<Vec<_>>();
        if !errors.is_empty() && editing {
            return Err(invalid(errors.join("\n")));
        }
        Ok(())
    }

    fn effect(&self, plan: &Plan, kind: Effect, next: bool) -> Result<(), BackendError> {
        macro_rules! target {
            ($name:ident) => {
                match &plan.$name {
                    None => return Ok(()),
                    Some(change) if next => &change.next,
                    Some(change) => &change.previous,
                }
            };
        }
        match kind {
            Effect::Hotkeys => self.replace(target!(hotkeys).clone(), next),
            Effect::ActiveAsrProvider => {
                crate::credential_store::sync_active_asr_provider_to_vault(target!(
                    active_asr_provider
                ))
                .map_err(invalid)
            }
            Effect::LaunchAtLogin => {
                crate::startup::set_enabled(*target!(launch_at_login)).map_err(invalid)
            }
            #[cfg(windows)]
            Effect::WindowsKeyboard => {
                crate::windows_ime_profile::apply_windows_openless_keyboard_list(
                    target!(windows_keyboard).openless_language_profile_enabled,
                )
                .map_err(invalid)
            }
            #[cfg(not(windows))]
            Effect::WindowsKeyboard => Ok(()),
        }
    }
}

impl SettingsRuntime for Platform {
    fn prepare(&self, plan: &Plan) -> Result<Receipt, Failure> {
        let mut receipt = Receipt::default();
        for (needed, kind) in [
            (plan.windows_keyboard.is_some(), Effect::WindowsKeyboard),
            (
                plan.active_asr_provider.is_some(),
                Effect::ActiveAsrProvider,
            ),
            (plan.launch_at_login.is_some(), Effect::LaunchAtLogin),
        ] {
            if needed {
                self.effect(plan, kind, true)
                    .map_err(|e| Failure::after_side_effect(e, receipt.clone()))?;
                receipt.applied.push(kind);
            }
        }
        Ok(receipt)
    }
    fn commit(&self, plan: &Plan, receipt: &mut Receipt) -> Result<(), Failure> {
        if plan.hotkeys.is_some() {
            receipt.applied.push(Effect::Hotkeys);
            self.effect(plan, Effect::Hotkeys, true)
                .map_err(|e| Failure::after_side_effect(e, receipt.clone()))?;
        }
        Ok(())
    }
    fn restore(&self, plan: &Plan, receipt: &Receipt) -> Result<(), BackendError> {
        let failures: Vec<_> = receipt
            .applied
            .iter()
            .rev()
            .filter_map(|e| self.effect(plan, *e, false).err().map(|e| e.message))
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(invalid(failures.join(", ")))
        }
    }
}
impl openless_core::config::RestoreRuntimeEffects for Platform {
    fn apply_target(
        &self,
        target: UserPreferences,
    ) -> futures_util::future::BoxFuture<'static, Result<(), BackendError>> {
        let platform = self.clone();
        Box::pin(async move {
            let Some(core) = desktop_host::backend(&platform.host) else {
                return Err(invalid("Core unavailable"));
            };
            let bindings = Target::from_preferences(&target, core.platform_profile());
            let use_system_proxy = target.use_system_proxy;
            let remote_enabled = target.remote_input_enabled;
            let remote_port = target.remote_input_port;
            runtime::spawn_blocking(move || {
                platform.replace(bindings, true)?;
                openless_core::net::set_use_system_proxy(use_system_proxy);
                Ok::<_, BackendError>(())
            })
            .await
            .map_err(invalid)??;
            openless_desktop_host::remote_server::reconcile_remote_input(
                core.services().remote_input.as_ref(),
                remote_enabled,
                remote_port,
            )
            .await?;
            core.reset_restored_runtime_preferences();
            Ok(())
        })
    }
}

impl openless_ui::Platform for Platform {
    fn copy_fallback(&self, text: &str) -> anyhow::Result<()> {
        crate::insertion::copy_text_to_clipboard(text).map_err(anyhow::Error::msg)
    }
    #[cfg(windows)]
    fn vocabulary_bounds(
        &self,
        observations: &[Option<u64>],
        policy: crate::types::VocabularySuggestionPosition,
        size: [f64; 2],
    ) -> Option<windows::Win32::Foundation::RECT> {
        crate::vocabulary_position::resolve(&self.host, observations, policy, size)
    }

    fn activation_feedback(
        &self,
        core: &OpenLessBackend,
        state: &openless_core::VoiceActivationStateSnapshot,
    ) -> Option<bool> {
        let latest = core.latest_voice_activation_state();
        self.activation.lock().complete(
            state,
            latest.as_ref(),
            core.voice_activation_hotkey_intent(),
        )
    }
    fn check_release(
        &self,
        channel: openless_core::shared_types::UpdateChannel,
    ) -> futures_util::future::BoxFuture<
        'static,
        anyhow::Result<Option<openless_ui::updates::Release>>,
    > {
        Box::pin(crate::updates::check(channel))
    }
    fn preferences_changed(&self) {
        let _ = self.settings.try_send(());
    }
    fn start(&self, core: &Arc<OpenLessBackend>) -> anyhow::Result<()> {
        crate::startup::init_if_needed(
            &core.config().data_dir,
            core.get_preferences().launch_at_login,
        );
        crate::device_watch::start(Arc::clone(core));
        self.preferences_changed();
        let registrations = Arc::downgrade(&self.registered);
        let capturing = self.capturing.clone();
        crate::capsule_picker::configure(core, self.host.messages.clone(), move || {
            let slot = registrations.upgrade()?;
            let keys = slot.try_lock()?;
            Some((
                keys.modifier.is_some() && !capturing.load(Ordering::Acquire),
                keys.picker_conflicts,
            ))
        });
        self.replace(
            Target::from_preferences(&core.get_preferences(), core.platform_profile()),
            false,
        )?;
        let active = self.registered.lock();
        if !active.conflicts.is_empty() {
            anyhow::bail!(
                "{}",
                active
                    .conflicts
                    .iter()
                    .map(|(_, e)| e.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
        Ok(())
    }
    fn silent_start(&self, prefs: &UserPreferences) -> bool {
        use crate::permissions::{self, PermissionStatus};
        prefs.start_minimized
            && std::env::var("OPENLESS_SHOW_MAIN_ON_START").as_deref() != Ok("1")
            && crate::persistence::data_dir()
                .is_ok_and(|root| openless_ui::onboarding_complete(&root))
            && matches!(
                permissions::check_accessibility(),
                PermissionStatus::Granted | PermissionStatus::Unsupported
            )
            && matches!(
                permissions::check_microphone(),
                PermissionStatus::Granted
                    | PermissionStatus::Unsupported
                    | PermissionStatus::NoDevice
            )
    }
    #[cfg(windows)]
    fn windows_ime(&self) -> openless_core::shared_types::WindowsImeStatus {
        crate::windows_ime_profile::get_windows_ime_status()
    }
    #[cfg(target_os = "macos")]
    fn microphone_modes(&self) -> anyhow::Result<()> {
        crate::macos_mic_mode::open_picker().map_err(anyhow::Error::msg)
    }

    #[cfg(target_os = "macos")]
    fn permission_guide(&self) {
        extern "C" {
            fn openless_show_accessibility_guide();
        }
        unsafe { openless_show_accessibility_guide() }
    }
    #[cfg(target_os = "macos")]
    fn reset_accessibility_permission(&self) {
        crate::clear_bundle_quarantine();
        crate::reset_tcc_service("Accessibility", "accessibility recovery");
    }
    fn cursor_context(
        &self,
    ) -> futures_util::future::BoxFuture<'static, anyhow::Result<serde_json::Value>> {
        Box::pin(async move {
            let result = crate::host_document::probe_around_cursor(
                crate::host_document::DEFAULT_BUDGET_CHARS,
            )
            .await;
            Ok(serde_json::to_value(result)?)
        })
    }
    fn export_log(&self, destination: &std::path::Path) -> anyhow::Result<()> {
        crate::diagnostics::export(destination)
    }
    fn stop(&self) {
        crate::device_watch::stop();
        crate::recorder::warm_capture_hub().stop();
        self.settings.close();
        crate::capsule_picker::stop();
        *self.registered.lock() = Registration::default();
        hotkey::set_esc_exclusive(false);
        openless_desktop_host::native_audio_cue::stop();
    }
    #[cfg(target_os = "macos")]
    fn ranking_icons(
        &self,
        names: Vec<String>,
        apps: Vec<(String, String)>,
    ) -> futures_util::future::BoxFuture<'static, std::collections::BTreeMap<String, String>> {
        let host = self.host.clone();
        Box::pin(async move { crate::activity_app_icons::macos_icons(&host, names, apps).await })
    }
    fn app_icons(
        &self,
        apps: Vec<openless_core::app_style_routing::InputApp>,
    ) -> futures_util::future::BoxFuture<'static, std::collections::BTreeMap<String, String>> {
        #[cfg(target_os = "macos")]
        let host = self.host.clone();
        Box::pin(async move {
            #[cfg(target_os = "macos")]
            {
                crate::activity_app_icons::macos_input_app_icons(&host, apps).await
            }
            #[cfg(windows)]
            {
                crate::activity_app_icons::windows_icons(
                    apps.into_iter().map(|app| app.id).collect(),
                )
                .await
            }
        })
    }
    fn monitor(&self, preview: openless_ui::MicrophonePreview) -> anyhow::Result<()> {
        crate::desktop_host::monitor(&self.host, preview)
    }
    fn preview_cue(&self) {
        openless_desktop_host::native_audio_cue::play_start();
    }
    fn at_login(&self) -> Option<bool> {
        crate::startup::enabled().ok()
    }
    fn reference_feedback(&self, id: openless_core::SessionId) -> (u32, Option<String>) {
        crate::dictation_references::feedback(id)
    }
    fn capture_shortcuts(&self, active: bool) -> anyhow::Result<()> {
        self.capturing.store(active, Ordering::Release);
        let apply = move |this: &Self| {
            let mut reg = this.registered.lock();
            if let Some(monitor) = reg.modifier.as_ref() {
                monitor.set_recording_active(active);
                monitor.reset_held_state();
            }
            if active {
                reg.combos.clear();
                reg.combos_suspended = true;
            } else if reg.combos_suspended {
                reg.combos_suspended = false;
                if let (Some(core), Some(keys)) =
                    (desktop_host::backend(&this.host), reg.dictation_tx.clone())
                {
                    let specs = reg.combo_specs.clone();
                    for (command, binding) in specs {
                        let route = this.make_combo_route(&core, keys.clone(), command);
                        match ComboHotkeyMonitor::start(&binding, route) {
                            Ok(monitor) => reg.combos.push(monitor),
                            Err(error) => log::warn!("Restore combo shortcut: {error}"),
                        }
                    }
                }
            }
        };
        if thread::current().id() == self.main {
            apply(self);
        } else {
            let this = self.clone();
            let _ = self
                .host
                .messages
                .try_send(HostMessage::OnMain(Box::new(move || apply(&this))));
        }
        Ok(())
    }
    fn play(
        &self,
        path: std::path::PathBuf,
        state: Arc<openless_ui::Transport>,
    ) -> anyhow::Result<()> {
        crate::output::play(path, state)
    }
    fn recording(&self, active: bool, cue: bool) {
        hotkey::set_esc_exclusive(active);
        if active && cue {
            openless_desktop_host::native_audio_cue::play_start();
        } else if !active {
            openless_desktop_host::native_audio_cue::stop();
        }
    }
    #[cfg(target_os = "macos")]
    fn voice_qa_mark_finalizing(&self, gesture_id: u64) {
        if let Some(monitor) = self.registered.lock().modifier.as_ref() {
            monitor.voice_qa_mark_finalizing(gesture_id);
        }
    }
    #[cfg(target_os = "macos")]
    fn voice_qa_mark_window_open(&self, gesture_id: u64) {
        if let Some(monitor) = self.registered.lock().modifier.as_ref() {
            monitor.voice_qa_mark_window_open(gesture_id);
        }
    }
    #[cfg(target_os = "macos")]
    fn voice_qa_finish(&self, gesture_id: Option<u64>) {
        if let Some(monitor) = self.registered.lock().modifier.as_ref() {
            monitor.voice_qa_finish(gesture_id);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn voice_qa_capture_only_forwards_cleanup() {
    use openless_desktop_host::voice_qa_hotkey::VoiceQaHotkeyAction::*;
    let gesture_id = 7;
    for action in [Cancel { gesture_id }, Dismiss { gesture_id }] {
        assert!(is_voice_qa_cleanup(HotkeyEvent::VoiceQa(action)));
    }
    for action in [Start { gesture_id }, StopAndSubmit { gesture_id }] {
        assert!(!is_voice_qa_cleanup(HotkeyEvent::VoiceQa(action)));
    }
}
