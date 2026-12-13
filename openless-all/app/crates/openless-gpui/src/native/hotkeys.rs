use crate::{
    build_identity,
    combo_hotkey::{ComboHotkeyEvent, ComboHotkeyMonitor},
    executor,
    hotkey::{self, HotkeyCombinedEdge, HotkeyEvent, HotkeyMonitor, ShiftTranslationContext},
    mouse_dictation::MouseDictationMonitor,
    shortcut_binding::{
        binding_requires_mouse_hook, binding_requires_side_aware_hook, legacy_modifier_trigger,
        validate_binding,
    },
    side_aware_combo::SideAwareComboMonitor,
    types::{
        HotkeyBinding, HotkeyInstallError, HotkeyMode, HotkeyStatus, HotkeyStatusState,
        HotkeyTrigger, ShortcutBinding,
    },
};
use anyhow::{anyhow, Result};
use openless_core::{
    BackendEventKind, DictationHotkeyEdge as Edge, DictationPhase, EventRecvError,
    HotkeyRuntimeTarget, OpenLessBackend,
};
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{mpsc, Arc, Weak},
};

#[cfg(windows)]
#[path = "windows/hotkey_queue.rs"]
mod queue;

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}
static STATUS: Mutex<Option<HotkeyStatus>> = Mutex::new(None);

pub(crate) fn status() -> HotkeyStatus {
    STATUS
        .lock()
        .clone()
        .unwrap_or_else(|| HotkeyStatus::for_profile(&build_identity::platform_profile()))
}

#[must_use = "keep this guard on the application thread while shortcuts are enabled"]
pub struct Hotkeys {
    subscription: tokio::task::JoinHandle<()>,
    #[cfg(windows)]
    _queue: queue::Queue,
    _main_thread: std::marker::PhantomData<Rc<()>>,
}

struct Listener {
    backend: Arc<OpenLessBackend>,
    monitor: HotkeyMonitor,
    events: mpsc::Sender<HotkeyEvent>,
    combined: mpsc::Sender<HotkeyCombinedEdge>,
    binding: Option<HotkeyRuntimeTarget>,
    route: Route,
    actions: Vec<ActionKey>,
    lifetime: Arc<()>,
}

enum Route {
    Modifier,
    Global(ComboHotkeyMonitor),
    Sided(SideAwareComboMonitor),
    Mouse(MouseDictationMonitor),
}

pub fn start_hotkeys(backend: Arc<OpenLessBackend>) -> Result<Hotkeys> {
    #[cfg(target_os = "macos")]
    anyhow::ensure!(
        unsafe { libc::pthread_main_np() } != 0,
        "hotkeys require the main thread"
    );
    anyhow::ensure!(
        LISTENER.with(|slot| slot.borrow().is_none()),
        "hotkeys are already running"
    );
    #[cfg(windows)]
    let queue = queue::Queue::new()?;
    #[cfg(windows)]
    let notify = queue.notifier();
    #[cfg(target_os = "macos")]
    let notify = || dispatch2::DispatchQueue::main().exec_async(refresh);
    let mut events = backend.subscribe();
    let listener = Listener::install(backend.clone()).inspect_err(|error| failed(error))?;
    LISTENER.with(|slot| *slot.borrow_mut() = Some(listener));
    hotkey::set_esc_exclusive(backend.dictation_cancel_target().is_some());
    let subscription = executor().spawn(async move {
        loop {
            let rebind = match events.recv().await {
                Ok(event) => match event.kind {
                    BackendEventKind::PreferencesChanged(_) => true,
                    BackendEventKind::DictationStateChanged(_) => false,
                    _ => continue,
                },
                Err(EventRecvError::Lagged(_)) => true,
                Err(EventRecvError::Closed) => break,
                Err(EventRecvError::Empty) => continue,
            };
            hotkey::set_esc_exclusive(backend.dictation_cancel_target().is_some());
            if rebind {
                notify();
            }
        }
    });
    Ok(Hotkeys {
        subscription,
        #[cfg(windows)]
        _queue: queue,
        _main_thread: std::marker::PhantomData,
    })
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.subscription.abort();
        let listener = LISTENER.with(|slot| slot.borrow_mut().take());
        drop(listener);
        hotkey::set_esc_exclusive(false);
        *STATUS.lock() = None;
    }
}

fn failed(error: &anyhow::Error) {
    let mut status = HotkeyStatus::for_profile(&build_identity::platform_profile());
    status.state = HotkeyStatusState::Failed;
    status.message = Some(error.to_string());
    status.last_error = Some(HotkeyInstallError {
        code: "registrationFailed".into(),
        message: error.to_string(),
    });
    *STATUS.lock() = Some(status);
}

fn refresh() {
    LISTENER.with(|slot| {
        if let Some(listener) = slot.borrow_mut().as_mut() {
            if let Err(error) = listener.rebind() {
                failed(&error);
                log::warn!("hotkey registration failed: {error}");
            }
        }
    });
}

fn bridge<T: Send + 'static>(
    name: &str,
    lifetime: &Arc<()>,
    mut handle: impl FnMut(T) + Send + 'static,
) -> Result<mpsc::Sender<T>> {
    let alive = Arc::downgrade(lifetime);
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("openless-{name}"))
        .spawn(move || {
            while let Ok(event) = rx.recv() {
                if alive.upgrade().is_none() {
                    break;
                }
                handle(event);
            }
        })?;
    Ok(tx)
}

impl Listener {
    fn install(backend: Arc<OpenLessBackend>) -> Result<Self> {
        let lifetime = Arc::new(());
        let core = backend.clone();
        let events = bridge("key-edges", &lifetime, move |event| {
            handle_event(&core, event)
        })?;
        let core = backend.clone();
        let combined = bridge(
            "key-combined",
            &lifetime,
            move |event: HotkeyCombinedEdge| {
                dispatch(
                    &core,
                    Edge::Combined {
                        press_id: event.press_id,
                        at: event.at,
                    },
                );
            },
        )?;
        let core = backend.clone();
        let cancel = bridge("key-cancel", &lifetime, move |()| {
            let core = core.clone();
            let session = core.dictation_cancel_target();
            executor().spawn(async move {
                if let Some(id) = session {
                    if let Err(error) = core.cancel_dictation(Some(id)).await {
                        log::debug!("cancel dictation: {error}");
                    }
                } else {
                    let _ = core.cancel_active_voice_session(None).await;
                }
            });
        })?;
        let monitor = HotkeyMonitor::start(
            HotkeyBinding {
                trigger: HotkeyTrigger::Custom,
                mode: backend.get_preferences().hotkey.mode,
                keys: None,
            },
            events.clone(),
            cancel,
            combined.clone(),
        )
        .map_err(|e| anyhow!("{e}"))?;
        let mut listener = Self {
            backend,
            monitor,
            events,
            combined,
            lifetime,
            binding: None,
            route: Route::Modifier,
            actions: Vec::new(),
        };
        listener.rebind()?;
        Ok(listener)
    }

    fn rebind(&mut self) -> Result<()> {
        let prefs = self.backend.get_preferences();
        let target =
            HotkeyRuntimeTarget::from_preferences(&prefs, &build_identity::platform_profile());
        if self.binding.as_ref() != Some(&target) {
            if self.binding.as_ref().is_none_or(|old| {
                old.dictation != target.dictation || old.dictation_mode != target.dictation_mode
            }) {
                self.register_dictation(&target)?;
            }
            let translation = (!builtin_shift(&target.translation))
                .then(|| legacy_modifier_trigger(&target.translation))
                .flatten();
            self.monitor
                .update_modifier_shortcuts(None, None, translation);
            let skip = legacy_modifier_trigger(&target.skip_auto_style);
            let weak = Arc::downgrade(&self.backend);
            self.monitor.set_skip_auto_style_source(Arc::new(move || {
                Some((gesture(&weak, false)?, skip?))
            }));
            let shift = builtin_shift(&target.translation)
                && !matches!(
                    legacy_modifier_trigger(&target.dictation),
                    Some(HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift)
                );
            let weak = Arc::downgrade(&self.backend);
            self.monitor.set_shift_translation_source(Arc::new(move || {
                if shift {
                    gesture(&weak, true)
                } else {
                    None
                }
            }));
            self.binding = Some(target.clone());
        }
        self.register_actions(&target)?;
        *STATUS.lock() = Some(HotkeyStatus {
            adapter: self.monitor.kind(),
            state: HotkeyStatusState::Installed,
            message: None,
            last_error: None,
        });
        Ok(())
    }

    fn register_dictation(&mut self, target: &HotkeyRuntimeTarget) -> Result<()> {
        let binding = &target.dictation;
        let unbound = binding.primary.trim().is_empty();
        if !unbound {
            validate_binding(binding).map_err(|e| anyhow!("{e}"))?;
        }
        let trigger = legacy_modifier_trigger(binding);
        if unbound || trigger.is_some() {
            self.route = Route::Modifier;
        } else if binding_requires_mouse_hook(binding) {
            match &self.route {
                Route::Mouse(monitor) if monitor.is_running() => {
                    monitor.update_binding(binding.clone())?
                }
                _ => {
                    self.route = Route::Mouse(MouseDictationMonitor::start(
                        binding.clone(),
                        self.combo_sender()?,
                    )?)
                }
            }
        } else if binding_requires_side_aware_hook(binding) {
            match &self.route {
                Route::Sided(monitor) => monitor.update_binding(binding.clone())?,
                _ => {
                    self.route = Route::Sided(SideAwareComboMonitor::start(
                        binding.clone(),
                        self.events.clone(),
                        self.combined.clone(),
                    )?)
                }
            }
        } else {
            match &self.route {
                Route::Global(monitor) => monitor.update_binding(binding.clone())?,
                _ => {
                    self.route = Route::Global(ComboHotkeyMonitor::start(
                        binding.clone(),
                        self.combo_sender()?,
                    )?)
                }
            }
        }
        self.monitor.update_binding(HotkeyBinding {
            trigger: trigger.unwrap_or(HotkeyTrigger::Custom),
            mode: target.dictation_mode,
            keys: None,
        });
        Ok(())
    }

    fn combo_sender(&self) -> Result<mpsc::Sender<ComboHotkeyEvent>> {
        let events = self.events.clone();
        let mut held = None;
        bridge("combo-edges", &self.lifetime, move |event| match event {
            ComboHotkeyEvent::Pressed { at } if held.is_none() => {
                let press_id = hotkey::next_press_id();
                held = Some(press_id);
                let _ = events.send(HotkeyEvent::Pressed { at, press_id });
            }
            ComboHotkeyEvent::Released { at } => {
                if let Some(press_id) = held.take() {
                    let _ = events.send(HotkeyEvent::Released {
                        at,
                        press_id,
                        combined: false,
                    });
                }
            }
            _ => {}
        })
    }
}

fn builtin_shift(binding: &ShortcutBinding) -> bool {
    binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift")
}

fn gesture(weak: &Weak<OpenLessBackend>, translation: bool) -> Option<ShiftTranslationContext> {
    let core = weak.upgrade()?;
    let snapshot = core.snapshot();
    if !matches!(
        snapshot.dictation.phase,
        DictationPhase::Starting | DictationPhase::Recording
    ) {
        return None;
    }
    Some(ShiftTranslationContext {
        session_id: snapshot.dictation.session_id?,
        preferences_revision: snapshot.preferences_revision,
        tap_count: if translation {
            core.get_preferences().translation_shift_tap_count()
        } else {
            1
        },
        held_recording_key: None,
    })
}

fn handle_event(core: &Arc<OpenLessBackend>, event: HotkeyEvent) {
    match event {
        HotkeyEvent::Pressed { at, press_id } => dispatch(core, Edge::Pressed { at, press_id }),
        HotkeyEvent::Released {
            at,
            press_id,
            combined,
        } => {
            if combined {
                core.accept_voice_activation_hotkey_edge(Edge::Combined { at, press_id });
            }
            dispatch(core, Edge::Released { at, press_id });
        }
        HotkeyEvent::TranslationShiftTapped(context) => {
            if core.snapshot().preferences_revision == context.preferences_revision {
                if let Err(error) =
                    core.toggle_dictation_translation_for_session(context.session_id)
                {
                    log::warn!("toggle translation: {error}");
                }
            }
        }
        HotkeyEvent::SkipAutoStyleTapped(context) => {
            if core.snapshot().preferences_revision == context.preferences_revision {
                if let Err(error) = core.toggle_dictation_style_with_epoch(context.session_id) {
                    log::warn!("toggle style: {error}");
                }
            }
        }
        HotkeyEvent::TranslationModifierPressed => {
            if matches!(
                core.snapshot().dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                if let Err(error) =
                    executor().block_on(core.update_dictation_translation_requested(true))
                {
                    log::warn!("request translation: {error}");
                }
            }
        }
        HotkeyEvent::QaShortcutPressed
        | HotkeyEvent::SelectionPolishShortcutPressed
        | HotkeyEvent::SelectionPolishShortcutReleased
        | HotkeyEvent::FnRecordingPressed => {}
    }
}

fn dispatch(core: &Arc<OpenLessBackend>, edge: Edge) {
    if let Some(changed) = core.accept_voice_activation_hotkey_edge(edge) {
        if changed {
            let core = core.clone();
            executor().spawn(async move {
                if let Err(error) = core.reconcile_voice_activation_hotkey().await {
                    log::warn!("voice activation: {error}");
                }
            });
        }
        return;
    }
    let previous = core.snapshot().dictation.session_id;
    let backend = core.clone();
    let mut task = executor().spawn(async move {
        if let Err(error) = backend.dispatch_dictation_hotkey_edge(edge).await {
            log::warn!("dictation hotkey: {error}");
        }
    });
    // Hold releases must reach Core while capture is arming. Toggle and Auto
    // preserve FIFO until submission, then let processing continue independently.
    if matches!(core.get_preferences().hotkey.mode, HotkeyMode::Hold) {
        return;
    }
    executor().block_on(async {
        if let Some(id) = previous {
            tokio::select! {
                _ = &mut task => (),
                _ = core.wait_for_dictation_submission(id) => (),
            }
        } else {
            let _ = task.await;
        }
    });
}

#[derive(PartialEq, Eq, Clone)]
enum Action {
    Translation,
    SkipStyle,
    PreviousStyle,
    Style(String),
}
struct ActionKey {
    action: Action,
    binding: ShortcutBinding,
    _monitor: ComboHotkeyMonitor,
    _lifetime: Arc<()>,
}

impl Listener {
    fn register_actions(&mut self, target: &HotkeyRuntimeTarget) -> Result<()> {
        let mut requested = Vec::new();
        if !builtin_shift(&target.translation) {
            requested.push((Action::Translation, &target.translation));
        }
        requested.push((Action::SkipStyle, &target.skip_auto_style));
        if let Some(binding) = target.switch_style.as_ref() {
            requested.push((Action::PreviousStyle, binding));
        }
        for item in &target.style_packs {
            requested.push((Action::Style(item.pack_id.clone()), &item.binding));
        }
        requested.retain(|(_, binding)| {
            !binding.primary.trim().is_empty() && legacy_modifier_trigger(binding).is_none()
        });
        self.actions
            .retain(|key| requested.contains(&(key.action.clone(), &key.binding)));
        for (action, binding) in requested {
            if self
                .actions
                .iter()
                .any(|key| key.action == action && key.binding == *binding)
            {
                continue;
            }
            let lifetime = Arc::new(());
            let core = self.backend.clone();
            let events = self.events.clone();
            let command = action.clone();
            let mut held = false;
            let mut owner = None;
            let tx = bridge("key-action", &lifetime, move |edge| match edge {
                ComboHotkeyEvent::Pressed { .. } if !held => {
                    held = true;
                    match &command {
                        Action::Translation => {
                            let _ = events.send(HotkeyEvent::TranslationModifierPressed);
                        }
                        Action::SkipStyle => owner = gesture(&Arc::downgrade(&core), false),
                        Action::PreviousStyle => {
                            if let Err(error) = core.activate_previous_style_pack() {
                                log::warn!("switch style: {error}");
                            }
                        }
                        Action::Style(id) => {
                            if let Err(error) = core.activate_style_pack(id) {
                                log::warn!("activate style: {error}");
                            }
                        }
                    }
                }
                ComboHotkeyEvent::Released { .. } => {
                    held = false;
                    if let Some(context) = owner.take() {
                        let _ = events.send(HotkeyEvent::SkipAutoStyleTapped(context));
                    }
                }
                _ => {}
            })?;
            let monitor = ComboHotkeyMonitor::start(binding.clone(), tx)?;
            self.actions.push(ActionKey {
                action,
                binding: binding.clone(),
                _monitor: monitor,
                _lifetime: lifetime,
            });
        }
        Ok(())
    }
}
