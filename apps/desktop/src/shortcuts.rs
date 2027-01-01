#[cfg(target_os = "macos")]
mod macos_dictation_key;

use crate::{
    combo_hotkey::{ComboHotkeyEvent as Combo, ComboHotkeyMonitor},
    desktop_host::{self, runtime, AppHandle},
    hotkey::{self, HotkeyEvent, HotkeyMonitor, ShiftTranslationContext},
    mouse_dictation::MouseDictationMonitor,
    side_aware_combo::SideAwareComboMonitor,
    types::{HotkeyBinding, HotkeyInstallError, HotkeyStatusState, HotkeyTrigger, ShortcutBinding},
};
use openless_core::SelectionVoiceHotkeyEdge as SelectionEdge;
use openless_core::{
    binding_requires_mouse_hook, binding_requires_side_aware_hook, legacy_modifier_trigger,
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

#[cfg(target_os = "macos")]
use hotkey::platform::StopSignal;

#[cfg(target_os = "macos")]
struct PendingInstall {
    stop: Arc<StopSignal>,
    listener: Option<ModifierListener>,
}

struct ModifierListener {
    keys: mpsc::Sender<HotkeyEvent>,
    events: mpsc::Receiver<HotkeyEvent>,
    esc: mpsc::Receiver<()>,
    result: Result<HotkeyMonitor, HotkeyInstallError>,
}

impl ModifierListener {
    #[cfg(not(target_os = "macos"))]
    fn start(target: &Target) -> Self {
        Self::connect(|keys, cancel| HotkeyMonitor::start(modifier_binding(target), keys, cancel))
    }

    fn connect(
        install: impl FnOnce(
            mpsc::Sender<HotkeyEvent>,
            mpsc::Sender<()>,
        ) -> Result<HotkeyMonitor, HotkeyInstallError>,
    ) -> Self {
        let (keys, events) = mpsc::channel();
        let (cancel, esc) = mpsc::channel();
        let result = install(keys.clone(), cancel);
        Self {
            keys,
            events,
            esc,
            result,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
async fn prepare_listener<T: Send + 'static, L: Send + 'static>(
    target: T,
    start: impl FnOnce(&T) -> L + Send + 'static,
) -> Result<(T, L), tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || {
        let listener = start(&target);
        (target, listener)
    })
    .await
}

fn binding_event_allowed(generation: &Weak<()>, event: &HotkeyEvent) -> bool {
    // A held press still needs its terminal release after replacement.
    generation.strong_count() != 0 || matches!(event, HotkeyEvent::Released { .. })
}

fn modifier_binding(target: &Target) -> HotkeyBinding {
    HotkeyBinding {
        trigger: legacy_modifier_trigger(&target.dictation).unwrap_or(HotkeyTrigger::Custom),
        mode: target.dictation_mode,
        keys: None,
    }
}

#[derive(Default)]
struct Registration {
    // The only strong reference. Dropped before any native monitor emits its
    // final release, so queued work cannot outlive a registration.
    lifetime: Arc<()>,
    // Cleared when capture unregisters OS combinations. If the settings
    // transaction installs a target, keep the validated handles on resume.
    installed: Option<Target>,
    modifier: Option<HotkeyMonitor>,
    picker_conflicts: [bool; 4],
    side: Option<SideAwareComboMonitor>,
    mouse: Option<MouseDictationMonitor>,
    #[cfg(target_os = "macos")]
    dictation_key: Option<macos_dictation_key::Monitor>,
    combos: Vec<ComboHotkeyMonitor>,
    conflicts: Vec<(Shortcut, ShortcutBinding, String)>,
}

impl Registration {
    fn suspend(&mut self) {
        self.installed = None;
        if let Some(monitor) = &self.modifier {
            monitor.set_recording_active(true);
            monitor.reset_held_state();
        }
        #[cfg(target_os = "macos")]
        if let Some(monitor) = &self.dictation_key {
            monitor.release_held();
        }
        self.combos.clear();
    }

    fn resume_if_installed(&self, target: &Target) -> bool {
        if self.installed.as_ref() != Some(target) {
            return false;
        }
        if let Some(monitor) = &self.modifier {
            monitor.set_recording_active(false);
        }
        true
    }

    // Keep reporting previously unavailable bindings without trapping the
    // user in a configuration they can no longer edit.
    fn check_edits(
        &self,
        previous: &[(Shortcut, ShortcutBinding, String)],
    ) -> Result<(), BackendError> {
        let errors = self
            .conflicts
            .iter()
            .filter(|(action, key, _)| {
                !previous
                    .iter()
                    .any(|(old, binding, _)| old == action && key == binding)
            })
            .map(|(_, _, message)| message.as_str())
            .collect::<Vec<_>>();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(invalid(errors.join("\n")))
        }
    }

    fn conflict(
        &mut self,
        action: Shortcut,
        binding: ShortcutBinding,
        error: impl std::fmt::Display,
    ) {
        let keys = binding
            .modifiers
            .iter()
            .chain(std::iter::once(&binding.primary))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("+");
        self.conflicts
            .push((action, binding, format!("{keys}: {error}")));
    }
}

#[derive(Clone, PartialEq, Eq)]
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

#[cfg(any(target_os = "macos", test))]
struct ShortcutRecovery {
    #[cfg(target_os = "macos")]
    pending: Mutex<Option<PendingInstall>>,
    stopped: AtomicBool,
    first_failure: AtomicBool,
    permission_change: tokio::sync::Notify,
    wake: async_channel::Sender<()>,
    receiver: Mutex<Option<async_channel::Receiver<()>>>,
}

#[cfg(any(target_os = "macos", test))]
impl Default for ShortcutRecovery {
    fn default() -> Self {
        let (wake, receiver) = async_channel::bounded(1);
        Self {
            #[cfg(target_os = "macos")]
            pending: Mutex::new(None),
            stopped: AtomicBool::new(false),
            first_failure: AtomicBool::new(false),
            permission_change: tokio::sync::Notify::new(),
            wake,
            receiver: Mutex::new(Some(receiver)),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
impl ShortcutRecovery {
    fn begin(&self) -> Option<async_channel::Receiver<()>> {
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        self.receiver.lock().take()
    }

    fn running(&self) -> bool {
        self.receiver.lock().is_none() && !self.stopped.load(Ordering::Acquire)
    }

    fn permissions_changed(&self) {
        if self.running() {
            self.permission_change.notify_one();
            let _ = self.wake.try_send(());
        }
    }

    async fn wait_for_probe(&self, delay: Duration) -> Option<bool> {
        tokio::select! {
            biased;
            _ = self.wake.closed() => None,
            _ = self.permission_change.notified() => Some(true),
            _ = tokio::time::sleep(delay) => Some(false),
        }
    }

    #[cfg(target_os = "macos")]
    fn begin_install(&self) -> Option<Arc<StopSignal>> {
        let mut pending = self.pending.lock();
        if pending.is_some() || self.stopped.load(Ordering::Acquire) {
            return None;
        }
        let stop = Arc::new(StopSignal::new());
        *pending = Some(PendingInstall {
            stop: stop.clone(),
            listener: None,
        });
        Some(stop)
    }

    #[cfg(target_os = "macos")]
    fn stage(&self, stop: &Arc<StopSignal>, listener: ModifierListener) -> bool {
        let mut pending = self.pending.lock();
        let Some(slot) = pending
            .as_mut()
            .filter(|slot| Arc::ptr_eq(&slot.stop, stop))
        else {
            return false;
        };
        if self.stopped.load(Ordering::Acquire) || slot.listener.is_some() {
            return false;
        }
        slot.listener = Some(listener);
        true
    }

    #[cfg(target_os = "macos")]
    fn claim(&self, stop: &Arc<StopSignal>) -> Option<ModifierListener> {
        let mut pending = self.pending.lock();
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        pending
            .take_if(|slot| Arc::ptr_eq(&slot.stop, stop))?
            .listener
    }

    #[cfg(target_os = "macos")]
    fn abandon_install(&self) {
        let pending = self.pending.lock().take();
        if let Some(slot) = pending {
            slot.stop.request_stop();
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        #[cfg(target_os = "macos")]
        self.abandon_install();
        self.wake.close();
    }

    fn missing(&self, installed: bool, code: Option<&str>) {
        if !installed && code != Some("registration_failed") {
            let _ = self.wake.try_send(());
        }
    }

    fn publish(&self, previous: &HotkeyStatus, next: &HotkeyStatus, installed: bool) -> bool {
        let first = !installed
            && previous.state == HotkeyStatusState::Starting
            && next
                .last_error
                .as_ref()
                .is_none_or(|e| e.code != "registration_failed");
        let deferred = self.first_failure.swap(first, Ordering::AcqRel);
        !first && (installed || deferred || previous != next)
    }

    fn current(&self, generation: &Weak<()>, slot: &Registration, capturing: bool) -> bool {
        self.running()
            && !capturing
            && slot.modifier.is_none()
            && generation.ptr_eq(&Arc::downgrade(&slot.lifetime))
    }

    fn allowed(
        accessibility: openless_core::PermissionState,
        monitoring: impl FnOnce() -> openless_core::PermissionState,
    ) -> bool {
        use openless_core::PermissionState::{Granted, Unknown};
        // An unconfirmed listen preflight does not rule out an active tap.
        accessibility == Granted && matches!(monitoring(), Granted | Unknown)
    }

    fn delay(attempt: usize) -> Duration {
        Duration::from_secs(match attempt {
            0 => 0,
            1 => 1,
            2 => 3,
            3 => 10,
            _ => 30,
        })
    }
}

#[derive(Clone)]
pub(crate) struct Platform {
    clipboard: crate::insertion::Clipboard,
    pub host: AppHandle,
    status: Arc<Mutex<HotkeyStatus>>,
    registered: Arc<Mutex<Registration>>,
    #[cfg(target_os = "macos")]
    recovery: Arc<ShortcutRecovery>,
    silent_start: bool,
    activation: Arc<Mutex<VoiceActivationFeedback>>,
    capturing: Arc<AtomicBool>,
    main: thread::ThreadId,
    settings: async_channel::Sender<()>,
}

#[cfg(target_os = "macos")]
pub(crate) fn listener_access_allowed() -> bool {
    use openless_macos::permissions;
    ShortcutRecovery::allowed(
        permissions::check_accessibility(),
        permissions::input_monitoring,
    )
}

fn invalid(message: impl ToString) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, message.to_string())
}

fn active_context(
    weak: &Weak<OpenLessBackend>,
    translation: bool,
) -> Option<ShiftTranslationContext> {
    let core = weak.upgrade()?;
    let mut context = ShiftTranslationContext::for_recording(&core)?;
    if !translation {
        context.tap_count = 1;
    }
    Some(context)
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

fn submit_edge(
    core: Arc<OpenLessBackend>,
    edge: Edge,
    activation: Arc<Mutex<VoiceActivationFeedback>>,
) {
    let _entered = runtime::handle().enter();
    if let Some(changed) = core.accept_voice_activation_hotkey_edge(edge) {
        if changed {
            activation
                .lock()
                .request(core.voice_activation_hotkey_intent());
            runtime::spawn(async move {
                report(&core, core.reconcile_voice_activation_hotkey().await);
            });
        }
        return;
    }
    let pending = core.submit_dictation_hotkey_edge(edge, DictationStartOptions::default());
    runtime::spawn(async move { report(&core, pending.await) });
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

async fn action(
    core: Arc<OpenLessBackend>,
    action: Shortcut,
    send: Option<tokio::sync::mpsc::UnboundedSender<HostMessage>>,
) {
    match action {
        Shortcut::Dictate | Shortcut::Select => unreachable!(),
        Shortcut::Open => {
            let _ = core.request_host_action(HostAction::FocusMain);
        }
        Shortcut::Previous => match core.activate_previous_style_pack() {
            Ok(Some(pack)) => notify_style_switch(&core, send.as_ref(), pack).await,
            Ok(None) => {}
            Err(err) => report(&core, Err::<(), _>(err)),
        },
        Shortcut::Style(id) => match core.activate_style_pack(&id) {
            Ok(pack) => notify_style_switch(&core, send.as_ref(), pack).await,
            Err(err) => report(&core, Err::<(), _>(err)),
        },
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

async fn notify_style_switch(
    core: &OpenLessBackend,
    send: Option<&tokio::sync::mpsc::UnboundedSender<HostMessage>>,
    pack: openless_core::StylePack,
) {
    let Some(send) = send else {
        return;
    };
    let snapshot = core.snapshot();
    if snapshot.dictation.phase != DictationPhase::Idle
        || !snapshot.processing_dictations.is_empty()
    {
        return;
    }
    let missing_llm = core.style_pack_missing_llm(&pack).await;
    let _ = send.send(HostMessage::StyleSwitched {
        pack_id: pack.id,
        name: pack.name,
        missing_llm,
    });
}

impl Platform {
    // Startup visibility is a saved preference. The guide observes actual
    // permissions asynchronously after the shell is ready.
    fn can_start_silently(prefs: &UserPreferences) -> bool {
        prefs.start_minimized
            && std::env::var("OPENLESS_SHOW_MAIN_ON_START").as_deref() != Ok("1")
            && crate::persistence::data_dir()
                .is_ok_and(|root| openless_core::onboarding::onboarding_complete(&root))
    }

    pub fn new(
        host: AppHandle,
        status: Arc<Mutex<HotkeyStatus>>,
        main: thread::ThreadId,
        clipboard: crate::insertion::Clipboard,
    ) -> Self {
        let silent_start = desktop_host::backend(&host)
            .is_some_and(|core| Self::can_start_silently(&core.get_preferences()));
        let (settings, updates) = async_channel::bounded(1);
        let backend = desktop_host::backend(&host).map(|core| Arc::downgrade(&core));
        runtime::spawn(async move {
            use openless_desktop_host::live_settings::LiveSettings;
            #[cfg(windows)]
            let mut current = LiveSettings::with_standby(|standby, device, processing| {
                let hub = crate::recorder::warm_capture_hub();
                hub.configure(standby || hub.activation_is_active(), device, processing);
            });
            #[cfg(not(windows))]
            let mut current = LiveSettings::default();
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
            clipboard,
            settings,
            host,
            status,
            registered: Arc::default(),
            #[cfg(target_os = "macos")]
            recovery: Arc::default(),
            silent_start,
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
        registration: Weak<()>,
    ) -> impl FnMut(Combo) + Send + 'static {
        let muted = self.capturing.clone();
        let weak = Arc::downgrade(core);
        let send = self.host.commands.clone();
        let mut held = None;
        move |edge| {
            if (registration.strong_count() == 0 || muted.load(Ordering::Acquire))
                && matches!(edge, Combo::Pressed { .. })
            {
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
                        send.send(HostMessage::SelectionEdge(SelectionEdge::Pressed { at }));
                }
                (Shortcut::Select, Combo::Released { at }) if held.take().is_some() => {
                    let _ =
                        send.send(HostMessage::SelectionEdge(SelectionEdge::Released { at }));
                }
                (Shortcut::Dictate | Shortcut::Select, _) => {}
                (_, Combo::Pressed { .. }) => {
                    if let Some(core) = weak.upgrade() {
                        runtime::spawn(action(core, command.clone(), Some(send.clone())));
                    }
                }
                _ => {}
            }
        }
    }

    fn monitors(&self, target: Target, listener: ModifierListener) -> anyhow::Result<Registration> {
        let Some(core) = desktop_host::backend(&self.host) else {
            anyhow::bail!("Core is shutting down");
        };
        let mut bindings = Registration {
            installed: Some(target.clone()),
            picker_conflicts: crate::capsule_style_menu::blocked_keys(&target),
            ..Default::default()
        };
        let modifier = legacy_modifier_trigger(&target.dictation);
        let ModifierListener {
            keys: tx,
            events,
            esc,
            result,
        } = listener;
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
        let mut status = HotkeyStatus::for_profile(core.platform_profile());
        match result {
            Ok(monitor) => {
                monitor.update_modifier_shortcuts(None, selection, translation);
                monitor.set_recording_active(self.capturing.load(Ordering::Acquire));
                if (cfg!(windows) && translation.is_some())
                    || (shift
                        && !matches!(
                            modifier,
                            Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)
                        ))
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
                {
                    let weak = Arc::downgrade(&core);
                    monitor.set_enter_finish_source(Arc::new(move || {
                        weak.upgrade()?.dictation_enter_finish_target()
                    }));
                }
                status.adapter = monitor.kind();
                status.state = HotkeyStatusState::Installed;
                bindings.modifier = Some(monitor);
            }
            Err(err) => {
                // Each modifier-only shortcut depends on this listener. Report
                // failures with its binding so an edit can be rolled back.
                for (action, key) in [
                    (Shortcut::Dictate, modifier.map(|_| &target.dictation)),
                    (
                        Shortcut::Translate,
                        (shift || translation.is_some()).then_some(&target.translation),
                    ),
                    (Shortcut::Skip, skip.map(|_| &target.skip_auto_style)),
                    (
                        Shortcut::Select,
                        selection.and(target.selection_polish.as_ref()),
                    ),
                ] {
                    if let Some(key) = key {
                        bindings.conflict(action, key.clone(), &err);
                    }
                }
                status.state = HotkeyStatusState::Failed;
                status.message = Some(err.to_string());
                status.last_error = Some(err);
            }
        }
        self.listen(&core, &bindings, events, esc)?;
        let mut combos = vec![];
        if !target.dictation.is_unassigned() && modifier.is_none() {
            if binding_requires_side_aware_hook(&target.dictation) {
                match SideAwareComboMonitor::start(target.dictation.clone(), tx.clone()) {
                    Ok(monitor) => bindings.side = Some(monitor),
                    Err(e) => {
                        status.state = HotkeyStatusState::Failed;
                        bindings.conflict(Shortcut::Dictate, target.dictation, e)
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
        // A capture lease mutes delivery, never validation. Acquiring the
        // native handles here is part of the settings transaction.
        for (command, binding) in combos {
            if binding.is_unassigned() {
                continue;
            }
            let dictation = matches!(command, Shortcut::Dictate);
            let route = self.make_combo_route(
                &core,
                tx.clone(),
                command.clone(),
                Arc::downgrade(&bindings.lifetime),
            );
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
                if binding.primary == macos_dictation_key::PRIMARY {
                    let (key, receiver) = mpsc::channel();
                    let monitor = macos_dictation_key::Monitor::start(
                        key,
                        tx.clone(),
                        self.capturing.clone(),
                    )
                    .map_err(|_| {
                        let (code, message) = hotkey::platform::listener_failure_details();
                        status.last_error.get_or_insert_with(|| HotkeyInstallError {
                            code: code.into(),
                            message: message.into(),
                        });
                        message.to_owned()
                    })?;
                    relay("native-key", receiver, route).map_err(|e| e.to_string())?;
                    bindings.dictation_key = Some(monitor);
                    return Ok(());
                }
                #[cfg(windows)]
                if bindings.modifier.is_none() {
                    return Err("Physical shortcut listener is unavailable".to_owned());
                }
                let monitor =
                    ComboHotkeyMonitor::start(&binding, route).map_err(|e| e.to_string())?;
                bindings.combos.push(monitor);
                Ok::<_, String>(())
            };
            if let Err(error) = install() {
                if dictation {
                    status.state = HotkeyStatusState::Failed;
                }
                bindings.conflict(command, binding, error);
            }
        }
        if !bindings.conflicts.is_empty() {
            let mut replies: Vec<_> = status.message.take().into_iter().collect();
            replies.extend(
                bindings
                    .conflicts
                    .iter()
                    .map(|(_, _, reason)| reason.clone()),
            );
            let message = replies.join("\n");
            status.message = Some(message.clone());
            status.last_error.get_or_insert(HotkeyInstallError {
                code: "registration_failed".into(),
                message,
            });
        }
        // A retry can return the same failure for as long as the OS is
        // unavailable. Keep its registration but publish only the transition.
        #[cfg(target_os = "macos")]
        {
            self.recovery.missing(
                bindings.modifier.is_some(),
                status.last_error.as_ref().map(|error| error.code.as_str()),
            );
            let mut previous = self.status.lock();
            if !self
                .recovery
                .publish(&previous, &status, bindings.modifier.is_some())
            {
                *previous = status;
                return Ok(bindings);
            }
        }
        *self.status.lock() = status.clone();
        core.event_publisher().publish(
            None,
            openless_core::BackendEventKind::HotkeyStatusChanged(status),
        );
        Ok(bindings)
    }

    fn listen(
        &self,
        core: &Arc<OpenLessBackend>,
        bindings: &Registration,
        events: mpsc::Receiver<HotkeyEvent>,
        esc: mpsc::Receiver<()>,
    ) -> anyhow::Result<()> {
        let muted = self.capturing.clone();
        let weak = Arc::downgrade(core);
        let send = self.host.commands.clone();
        let activation = self.activation.clone();
        let registration = Arc::downgrade(&bindings.lifetime);
        #[cfg(target_os = "macos")]
        let recovery = self.recovery.clone();
        #[cfg(target_os = "macos")]
        let (owner, status_slot) = (Arc::downgrade(&self.registered), self.status.clone());
        let mut held = None;
        relay("dictation-edges", events, move |event| {
            if !binding_event_allowed(&registration, &event) {
                return;
            }
            let current = registration.strong_count() != 0;
            let recording = muted.load(Ordering::Acquire);
            #[cfg(target_os = "macos")]
            if let HotkeyEvent::ListenerFailed { code, message } = event {
                if !current {
                    return;
                }
                // Carbon registrations must be unregistered on their owner thread.
                let recovery = recovery.clone();
                let (owner, weak, registration, status) = (
                    owner.clone(),
                    weak.clone(),
                    registration.clone(),
                    status_slot.clone(),
                );
                let _ = send.send(HostMessage::OnMain(Box::new(move || {
                    let (Some(owner), Some(core)) = (owner.upgrade(), weak.upgrade()) else {
                        return;
                    };
                    let mut installed = owner.lock();
                    if recovery.stopped.load(Ordering::Acquire)
                        || !registration.ptr_eq(&Arc::downgrade(&installed.lifetime))
                    {
                        return;
                    }
                    *installed = Registration::default();
                    drop(installed);
                    let failed = HotkeyStatus {
                        adapter: crate::types::HotkeyAdapterKind::MacEventTap,
                        state: HotkeyStatusState::Failed,
                        message: Some(message.clone()),
                        last_error: Some(HotkeyInstallError { code, message }),
                    };
                    *status.lock() = failed.clone();
                    recovery.missing(false, failed.last_error.as_ref().map(|e| e.code.as_str()));
                    core.event_publisher().publish(
                        None,
                        openless_core::BackendEventKind::HotkeyStatusChanged(failed),
                    );
                })));
                return;
            }
            if (!current || recording) && !matches!(event, HotkeyEvent::Released { .. }) {
                #[cfg(target_os = "macos")]
                if current && matches!(event, HotkeyEvent::FnRecordingPressed) {
                    let _ = send.send(HostMessage::FnPressed);
                }
                return;
            }
            let Some(core) = weak.upgrade() else { return };
            match event {
                HotkeyEvent::Pressed { press_id, at } => {
                    held = Some((press_id, false));
                    submit_edge(core, Edge::Pressed { press_id, at }, activation.clone())
                }
                HotkeyEvent::Combined { press_id, at } => {
                    if held == Some((press_id, false)) {
                        held = Some((press_id, true));
                        submit_edge(core, Edge::Combined { press_id, at }, activation.clone());
                    }
                }
                HotkeyEvent::Released {
                    press_id,
                    at,
                    combined,
                } => {
                    let Some((_, interrupted)) = held.take_if(|(id, _)| *id == press_id) else {
                        return;
                    };
                    if !interrupted && (combined || recording || !current) {
                        submit_edge(
                            core.clone(),
                            Edge::Combined { press_id, at },
                            activation.clone(),
                        );
                    }
                    submit_edge(core, Edge::Released { press_id, at }, activation.clone());
                }
                HotkeyEvent::TranslationShiftTapped(c) => report(
                    &core,
                    core.toggle_dictation_translation_for_session(c.session_id),
                ),
                HotkeyEvent::SkipAutoStyleTapped(c) => {
                    report(&core, crate::capsule_picker::toggle(&core, c.session_id))
                }
                HotkeyEvent::RecordingEnterFinish(session_id) => {
                    runtime::spawn(async move {
                        report(&core, core.finish_dictation_by_enter(session_id).await);
                    });
                }
                HotkeyEvent::TranslationModifierPressed => {
                    runtime::spawn(action(core, Shortcut::Translate, None));
                }
                HotkeyEvent::SelectionPolishShortcutPressed => {
                    let _ = send.send(HostMessage::SelectionEdge(SelectionEdge::Pressed {
                        at: std::time::Instant::now(),
                    }));
                }
                HotkeyEvent::QaShortcutPressed => {}
                HotkeyEvent::SelectionPolishShortcutReleased => {
                    let _ = send.send(HostMessage::SelectionEdge(SelectionEdge::Released {
                        at: std::time::Instant::now(),
                    }));
                }
                #[cfg(target_os = "macos")]
                HotkeyEvent::FnRecordingPressed | HotkeyEvent::ListenerFailed { .. } => {}
            }
        })?;
        let weak = Arc::downgrade(core);
        let send = self.host.commands.clone();
        let registration = Arc::downgrade(&bindings.lifetime);
        let muted = self.capturing.clone();
        relay("cancel", esc, move |()| {
            if registration.strong_count() == 0 || muted.load(Ordering::Acquire) {
                return;
            }
            if let Some(core) = weak.upgrade() {
                if let Some(id) = core.dictation_cancel_target() {
                    // Only the UI can decide whether Esc dismisses the picker.
                    let _ = send.send(HostMessage::RecordingEscape(id));
                }
            }
        })?;
        Ok(())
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
        #[cfg(target_os = "macos")]
        if self.recovery.stopped.load(Ordering::Acquire) {
            return Err(invalid("Shortcut listener stopped"));
        }
        // Settings commits and capture completion may precede onboarding.
        // Startup reads the latest committed target when listening is allowed.
        #[cfg(target_os = "macos")]
        if !self.recovery.running() {
            return Ok(());
        }
        let mut current = self.registered.lock();
        #[cfg(target_os = "macos")]
        let existing = current.modifier.take();
        let previous = std::mem::take(&mut current.conflicts);
        // Expire the previous generation before a reused tap can enqueue
        // events for the replacement. Each binding has its own FIFO and relay.
        *current = Registration::default();
        #[cfg(target_os = "macos")]
        let listener = match existing {
            Some(monitor) => ModifierListener::connect(|keys, cancel| {
                monitor.rebind(modifier_binding(&target), keys, cancel)?;
                Ok(monitor)
            }),
            None => {
                // Keep Carbon-only edits and rollback available while a tap
                // is missing. The recovery worker owns all native starts.
                let error = self
                    .status
                    .lock()
                    .last_error
                    .clone()
                    .filter(|error| error.code != "registration_failed")
                    .unwrap_or_else(|| HotkeyInstallError {
                        code: "event_tap_unavailable".into(),
                        message: "Physical shortcut listener is unavailable".into(),
                    });
                ModifierListener::connect(|_, _| Err(error))
            }
        };
        #[cfg(not(target_os = "macos"))]
        let listener = ModifierListener::start(&target);
        *current = self.monitors(target, listener).map_err(invalid)?;
        if editing {
            current.check_edits(&previous)?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn try_recover(
        &self,
        generation: &Weak<()>,
        target: Target,
        listener: ModifierListener,
    ) -> bool {
        let slot = self.registered.lock();
        let capturing = self.capturing.load(Ordering::Acquire);
        if !self.recovery.current(generation, &slot, capturing) {
            return !capturing || self.recovery.stopped.load(Ordering::Acquire);
        }
        drop(slot);
        let status = self.status.lock();
        let code = status.last_error.as_ref().map(|error| error.code.as_str());
        if code == Some("registration_failed") {
            return true;
        }
        drop(status);
        let Some(core) = desktop_host::backend(&self.host) else {
            return true;
        };
        if target != Target::from_preferences(&core.get_preferences(), core.platform_profile()) {
            return false;
        }
        let mut slot = self.registered.lock();
        if !self
            .recovery
            .current(generation, &slot, self.capturing.load(Ordering::Acquire))
        {
            return false;
        }
        *slot = Registration::default();
        let Ok(installed) = self.monitors(target, listener) else {
            return false;
        };
        *slot = installed;
        slot.modifier.is_some()
            || self
                .status
                .lock()
                .last_error
                .as_ref()
                .is_some_and(|e| e.code == "registration_failed")
    }

    #[cfg(target_os = "macos")]
    fn watch_shortcuts(&self) {
        #[cfg(debug_assertions)]
        if std::env::var_os("OPENLESS_NO_GLOBAL_HOTKEYS").is_some() {
            return;
        }
        let Some(wake) = self.recovery.begin() else {
            return;
        };
        self.recovery
            .missing(self.registered.lock().modifier.is_some(), None);
        let recovery = Arc::downgrade(&self.recovery);
        let observer = openless_macos::shortcuts::WakeObserver::install(move || {
            if let Some(recovery) = recovery.upgrade() {
                recovery.permissions_changed();
            }
        });
        let this = self.clone();
        runtime::spawn(async move {
            let _observer = observer;
            let mut attempt = 0usize;
            while wake.recv().await.is_ok() {
                if this.recovery.stopped.load(Ordering::Acquire) {
                    break;
                }
                let generation = {
                    let slot = this.registered.lock();
                    if let Some(listener) = &slot.modifier {
                        listener.check_after_resume();
                        attempt = 0;
                        continue;
                    }
                    Arc::downgrade(&slot.lifetime)
                };
                let delay = ShortcutRecovery::delay(attempt);
                match this.recovery.wait_for_probe(delay).await {
                    None => break,
                    Some(true) => attempt = 0,
                    Some(false) => {}
                }
                attempt = attempt.saturating_add(1);
                let access = tokio::task::spawn_blocking(listener_access_allowed)
                    .await
                    .unwrap_or(false);
                if !access {
                    // Cold-launch preflight can lag behind the OS grant. Use
                    // the same bounded backoff as a failed tap installation.
                    this.recovery.missing(false, None);
                    continue;
                }
                let Some(core) = desktop_host::backend(&this.host) else {
                    break;
                };
                let target =
                    Target::from_preferences(&core.get_preferences(), core.platform_profile());
                drop(core);
                if !this.recovery.current(
                    &generation,
                    &this.registered.lock(),
                    this.capturing.load(Ordering::Acquire),
                ) {
                    this.recovery.missing(false, None);
                    continue;
                }
                let Some(stop) = this.recovery.begin_install() else {
                    break;
                };
                let worker_stop = stop.clone();
                let prepared = prepare_listener(target, move |target| {
                    ModifierListener::connect(|keys, cancel| {
                        HotkeyMonitor::start(modifier_binding(target), keys, cancel, worker_stop)
                    })
                })
                .await;
                let Ok((target, listener)) = prepared else {
                    this.recovery.abandon_install();
                    this.recovery.missing(false, None);
                    continue;
                };
                if !this.recovery.stage(&stop, listener) {
                    break;
                }
                let owner = this.clone();
                let (done, result) = tokio::sync::oneshot::channel();
                // Queue only the claim token. stop() can tear the tap down
                // even if the UI queue never drains.
                let message = HostMessage::OnMain(Box::new(move || {
                    let Some(listener) = owner.recovery.claim(&stop) else {
                        return;
                    };
                    let _ = done.send(owner.try_recover(&generation, target, listener));
                }));
                let dispatch = async {
                    this.host.messages.send(message).await.ok()?;
                    result.await.ok()
                };
                let completed = tokio::select! {
                    _ = this.recovery.wake.closed() => break,
                    completed = dispatch => completed,
                };
                match completed {
                    Some(true) => attempt = 0,
                    Some(false) => this.recovery.missing(false, None),
                    None => {
                        this.recovery.abandon_install();
                        break;
                    }
                }
            }
        });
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
                openless_windows::ime_profile::apply(target!(windows_keyboard)).map_err(invalid)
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
                #[cfg(windows)]
                openless_windows::ime_profile::apply(
                    &openless_core::settings::WindowsKeyboardRuntimeTarget::from(&target),
                )
                .map_err(invalid)?;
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
        self.clipboard
            .copy(
                text,
                openless_core::text_delivery::clipboard_delivery::CopyMode::Explicit,
                || true,
            )
            .map(|_| ())
            .map_err(anyhow::Error::msg)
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
        anyhow::Result<Option<openless_core::updates::Release>>,
    > {
        Box::pin(crate::updates::check(channel))
    }
    fn preferences_changed(&self) {
        let _ = self.settings.try_send(());
    }
    fn start(&self, core: &Arc<OpenLessBackend>) -> anyhow::Result<()> {
        #[cfg(target_os = "macos")]
        if self.recovery.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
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
        #[cfg(target_os = "macos")]
        self.watch_shortcuts();
        #[cfg(not(target_os = "macos"))]
        self.replace(
            Target::from_preferences(&core.get_preferences(), core.platform_profile()),
            false,
        )?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn reset_shortcuts(&self, core: &Arc<OpenLessBackend>) -> anyhow::Result<()> {
        self.replace(
            Target::from_preferences(&core.get_preferences(), core.platform_profile()),
            false,
        )?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn shortcut_permissions_changed(&self) {
        self.recovery.permissions_changed();
    }

    fn silent_start(&self, _: &UserPreferences) -> bool {
        self.silent_start
    }
    #[cfg(windows)]
    fn windows_ime(&self) -> openless_core::shared_types::WindowsImeStatus {
        let requested = desktop_host::backend(&self.host).is_some_and(|core| {
            openless_core::settings::WindowsKeyboardRuntimeTarget::from(&core.get_preferences())
                .tsf_selected
        });
        openless_windows::ime_profile::status(requested)
    }
    #[cfg(target_os = "macos")]
    fn microphone_modes(&self) -> anyhow::Result<()> {
        crate::macos_mic_mode::open_picker().map_err(anyhow::Error::msg)
    }

    #[cfg(target_os = "macos")]
    fn scoped_app_access(&self) -> bool {
        crate::permissions::has_scoped_access_settings()
    }

    #[cfg(target_os = "macos")]
    fn permission_guide(&self) {
        extern "C" {
            fn openless_show_accessibility_guide();
        }
        unsafe { openless_show_accessibility_guide() }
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
        #[cfg(target_os = "macos")]
        self.recovery.stop();
        crate::device_watch::stop();
        crate::recorder::warm_capture_hub().stop();
        self.settings.close();
        crate::capsule_picker::stop();
        *self.registered.lock() = Registration::default();
        hotkey::set_esc_exclusive(false);
        openless_desktop_audio::cue::stop();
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
        openless_desktop_audio::cue::play_start();
    }
    fn at_login(&self) -> Option<bool> {
        crate::startup::enabled().ok()
    }
    fn reference_feedback(&self, id: openless_core::SessionId) -> (u32, Option<String>) {
        self.clipboard.references.feedback(id)
    }
    fn capture_shortcuts(&self, active: bool) -> anyhow::Result<()> {
        if self.capturing.swap(active, Ordering::AcqRel) == active {
            return Ok(());
        }
        let apply = move |this: &Self| {
            if this.capturing.load(Ordering::Acquire) != active {
                return;
            }
            if active {
                this.registered.lock().suspend();
            } else if let Some(core) = desktop_host::backend(&this.host) {
                // A cancelled capture never installed a replacement. A
                // successful edit or rollback already owns its registrations.
                let target =
                    Target::from_preferences(&core.get_preferences(), core.platform_profile());
                if this.registered.lock().resume_if_installed(&target) {
                    return;
                }
                if let Err(error) = this.replace(target, false) {
                    report::<()>(&core, Err(error));
                }
            }
        };
        if thread::current().id() == self.main {
            apply(self);
        } else {
            let this = self.clone();
            self.host
                .messages
                .try_send(HostMessage::OnMain(Box::new(move || apply(&this))))
                .map_err(|_| invalid("Main window unavailable"))?;
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn modifier_sides(&self) -> [bool; 8] {
        unsafe extern "C" {
            fn ol_modifier_flags() -> u64;
        }
        let mask = unsafe { ol_modifier_flags() };
        [1, 0x2000, 0x20, 0x40, 2, 4, 8, 16].map(|flag| mask & flag != 0)
    }
    #[cfg(windows)]
    fn modifier_sides(&self) -> [bool; 8] {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        [
            VK_LCONTROL,
            VK_RCONTROL,
            VK_LMENU,
            VK_RMENU,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_LWIN,
            VK_RWIN,
        ]
        .map(|key| unsafe { GetKeyState(key.0 as i32) < 0 })
    }
    fn reveal_file(&self, path: &std::path::Path) -> anyhow::Result<()> {
        Ok(openless_desktop_host::external_url::reveal_file(path)?)
    }

    fn play(
        &self,
        source: openless_ui::PlaybackSource,
        state: Arc<openless_ui::Transport>,
    ) -> anyhow::Result<()> {
        let _lease = match &source {
            openless_ui::PlaybackSource::Recording(path) => Some(crate::persistence::acquire_recording_archive_lease(path)),
            openless_ui::PlaybackSource::Tutorial(_) => None,
        };
        openless_desktop_audio::playback::play(source, state)
    }
    fn set_recording_escape(&self, active: bool) {
        hotkey::set_esc_exclusive(active);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn stop_retires_inflight_and_queued_taps_without_draining_main() {
        for queued in [false, true] {
            let recovery = ShortcutRecovery::default();
            let stop = recovery.begin_install().unwrap();
            assert!(recovery.begin_install().is_none());
            let listener = ModifierListener::connect(|_, _| {
                Err(HotkeyInstallError {
                    code: "fixture".into(),
                    message: String::new(),
                })
            });
            let tx = listener.keys.clone();
            if queued {
                assert!(recovery.stage(&stop, listener));
            } else {
                recovery.stop();
                assert!(!recovery.stage(&stop, listener));
            }
            recovery.stop();
            assert!(stop.is_stopped());
            assert!(tx.send(HotkeyEvent::FnRecordingPressed).is_err());
            assert!(recovery.claim(&stop).is_none());
            assert!(recovery.begin_install().is_none());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn queued_press_and_failure_lose_their_binding_generation_on_replacement() {
        let mut installed = Registration::default();
        let queued = Arc::downgrade(&installed.lifetime);
        let (tx, events) = mpsc::channel();
        tx.send(HotkeyEvent::Pressed {
            press_id: 1,
            at: std::time::Instant::now(),
        })
        .unwrap();
        tx.send(HotkeyEvent::ListenerFailed {
            code: "old".into(),
            message: String::new(),
        })
        .unwrap();
        installed = Registration::default();
        for event in events.try_iter() {
            assert!(!binding_event_allowed(&queued, &event));
        }
        assert!(!queued.ptr_eq(&Arc::downgrade(&installed.lifetime)));
    }

    #[tokio::test]
    async fn slow_listener_handshake_runs_off_the_owner_thread() {
        let ui = thread::current().id();
        let (entered, wait) = tokio::sync::oneshot::channel();
        let (release, paused) = mpsc::channel();
        let job = tokio::spawn(prepare_listener(42, move |target| {
            assert_ne!(thread::current().id(), ui);
            entered.send(()).unwrap();
            paused.recv_timeout(Duration::from_secs(2)).unwrap();
            *target
        }));
        wait.await.unwrap();
        assert!(!job.is_finished());
        release.send(()).unwrap();
        assert_eq!(job.await.unwrap().unwrap(), (42, 42));
    }

    #[test]
    fn repeated_resume_signals_wake_one_owner_even_if_already_installed() {
        let recovery = ShortcutRecovery::default();
        let wake = recovery.begin().unwrap();
        recovery.permissions_changed();
        recovery.permissions_changed();
        assert_eq!(wake.try_recv(), Ok(()));
        assert!(wake.try_recv().is_err());
        recovery.stop();
        recovery.permissions_changed();
        assert!(wake.try_recv().is_err());
    }

    #[tokio::test]
    async fn only_platform_start_can_arm_recovery_and_grants_interrupt_backoff() {
        use futures_util::FutureExt;
        let recovery = ShortcutRecovery::default();
        let slot = Registration::default();
        let generation = Arc::downgrade(&slot.lifetime);
        recovery.permissions_changed();
        assert!(!recovery.current(&generation, &slot, false));
        let idle = Duration::from_secs(30);
        assert!(recovery.wait_for_probe(idle).now_or_never().is_none());
        let _worker = recovery.begin().unwrap();
        assert!(recovery.begin().is_none());
        assert!(recovery.current(&generation, &slot, false));
        recovery.permissions_changed();
        recovery.permissions_changed();
        assert_eq!(
            recovery.wait_for_probe(idle).now_or_never(),
            Some(Some(true))
        );
        assert!(recovery.wait_for_probe(idle).now_or_never().is_none());
        recovery.permissions_changed();
        recovery.stop();
        assert_eq!(recovery.wait_for_probe(idle).now_or_never(), Some(None));
        assert!(recovery.begin().is_none());
        assert!(!recovery.current(&generation, &slot, false));
    }

    #[test]
    fn missing_listener_wakes_even_when_first_or_duplicate_status_is_lost() {
        let recovery = ShortcutRecovery::default();
        let wake = recovery.begin().unwrap();
        let failed = HotkeyStatus {
            state: HotkeyStatusState::Failed,
            ..Default::default()
        };
        let mut previous = HotkeyStatus::default();
        for publish in [false, true, false] {
            recovery.missing(false, Some("event_tap_unavailable"));
            recovery.missing(false, Some("event_tap_unavailable"));
            assert_eq!(recovery.publish(&previous, &failed, false), publish);
            previous = failed.clone();
            assert_eq!(wake.try_recv(), Ok(()));
            assert!(wake.try_recv().is_err());
        }
        recovery.missing(true, None);
        recovery.missing(false, Some("registration_failed"));
        assert!(wake.try_recv().is_err());
    }

    #[test]
    fn terminal_failure_invalidates_pending_probe_and_shutdown_blocks_revival() {
        let recovery = ShortcutRecovery::default();
        let wake = recovery.begin().unwrap();
        let mut slot = Registration::default();
        let old = Arc::downgrade(&slot.lifetime);
        assert!(recovery.current(&old, &slot, false));
        assert!(!recovery.current(&old, &slot, true));
        slot = Registration::default();
        recovery.missing(false, Some("accessibility_denied"));
        assert_eq!(wake.try_recv(), Ok(()));
        assert!(!recovery.current(&old, &slot, false));
        let new = Arc::downgrade(&slot.lifetime);
        assert!(recovery.current(&new, &slot, false));
        recovery.stop();
        recovery.missing(false, None);
        assert!(!recovery.current(&new, &slot, false));
        assert!(wake.is_closed());
        assert!(wake.try_recv().is_err());
    }

    #[test]
    fn unchanged_accessibility_allows_retry_without_requiring_a_second_grant() {
        use openless_core::PermissionState::{Denied, Granted, Restricted, Unknown};
        for denied in [Denied, Restricted] {
            assert!(!ShortcutRecovery::allowed(denied, || panic!(
                "unexpected monitoring probe"
            )));
            assert!(!ShortcutRecovery::allowed(Granted, || denied));
        }
        for monitoring in [Unknown, Unknown, Granted] {
            assert!(ShortcutRecovery::allowed(Granted, || monitoring));
        }
    }

    #[test]
    fn shortcut_retry_backoff_is_bounded() {
        assert_eq!(
            [0, 1, 2, 3, 4, usize::MAX].map(|n| ShortcutRecovery::delay(n).as_secs()),
            [0, 1, 3, 10, 30, 30]
        );
    }

    #[test]
    fn capture_retains_only_the_handles_for_the_committed_target() {
        let profile = crate::build_identity::platform_profile();
        let original =
            Target::from_preferences(&UserPreferences::default_for_profile(&profile), &profile);
        let mut edited = original.clone();
        edited.open_app = Some(ShortcutBinding {
            primary: "F12".into(),
            modifiers: vec!["ctrl".into()],
        });
        let mut current = Registration {
            installed: Some(original.clone()),
            ..Default::default()
        };
        current.suspend();
        assert!(!current.resume_if_installed(&original));
        current.installed = Some(edited.clone());
        assert!(current.resume_if_installed(&edited));
        assert!(!current.resume_if_installed(&original));
        current.installed = Some(original.clone());
        assert!(current.resume_if_installed(&original));
        assert!(!current.resume_if_installed(&edited));
    }

    #[test]
    fn fixing_one_conflict_is_not_blocked_by_an_unrelated_existing_conflict() {
        let key = |name: &str| ShortcutBinding {
            primary: name.into(),
            modifiers: vec!["ctrl".into()],
        };
        let mut old = Registration::default();
        old.conflict(Shortcut::Open, key("A"), "occupied");
        old.conflict(Shortcut::Note, key("B"), "occupied");
        let mut new = Registration::default();
        new.conflict(Shortcut::Note, key("B"), "busy");
        assert!(new.check_edits(&old.conflicts).is_ok());
        new.conflict(Shortcut::Open, key("C"), "occupied");
        let error = new.check_edits(&old.conflicts).unwrap_err();
        assert_eq!(error.message, "ctrl+C: occupied");
        let mut reassigned = Registration::default();
        reassigned.conflict(Shortcut::Select, key("B"), "occupied");
        assert!(reassigned.check_edits(&old.conflicts).is_err());
    }
}
