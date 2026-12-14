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
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Weak,
    },
    time::Instant,
};

#[cfg(windows)]
#[path = "windows/hotkey_queue.rs"]
mod queue;

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}
static STATUS: Mutex<Option<HotkeyStatus>> = Mutex::new(None);
static CAPTURING: AtomicBool = AtomicBool::new(false);

/// Registration and unregistration must stay on the application thread.
pub struct ShortcutCapture(std::marker::PhantomData<Rc<()>>);

pub fn pause_shortcuts() -> Result<ShortcutCapture> {
    LISTENER.with(|slot| {
        let mut slot = slot.borrow_mut();
        anyhow::ensure!(
            !CAPTURING.load(Ordering::Acquire),
            "Shortcut editor already active"
        );
        if let Some(listener) = slot.as_mut() {
            let mut physical = listener.press.lock();
            anyhow::ensure!(physical.held.is_none(), "Release the dictation key first");
            CAPTURING.store(true, Ordering::Release);
            physical.valid_from = Instant::now();
            drop(physical);
            listener.monitor.set_recording_active(true);
            hotkey::set_esc_exclusive(false);
            // Release RegisterHotKey/Carbon and the dedicated mouse and sided hooks.
            // Dropping action lifetimes also invalidates events queued by old registrations.
            listener.actions.clear();
            listener.route = Route::Modifier;
            listener.binding = None;
        } else {
            CAPTURING.store(true, Ordering::Release);
        }
        Ok(ShortcutCapture(std::marker::PhantomData))
    })
}

impl Drop for ShortcutCapture {
    fn drop(&mut self) {
        LISTENER.with(|slot| {
            if let Some(listener) = slot.borrow_mut().as_mut() {
                if let Err(error) = listener.rebind() {
                    if listener.binding.is_some() {
                        partial_warning(listener.monitor.kind(), &error);
                    } else {
                        failed(&error);
                    }
                    log::warn!("restore shortcuts after recording: {error}");
                }
                listener.press.lock().valid_from = Instant::now();
                listener.monitor.set_recording_active(false);
                hotkey::set_esc_exclusive(listener.backend.dictation_cancel_target().is_some());
            }
        });
        CAPTURING.store(false, Ordering::Release);
    }
}

pub(crate) fn status() -> HotkeyStatus {
    if let Some(status) = STATUS.lock().clone() {
        return status;
    }
    #[cfg(target_os = "macos")]
    if !crate::accessibility_granted() {
        let mut status = HotkeyStatus::for_profile(&build_identity::platform_profile());
        status.state = HotkeyStatusState::Failed;
        status.message = Some("Accessibility permission is not granted".into());
        status.last_error = Some(HotkeyInstallError {
            code: "accessibility_denied".into(),
            message: "Accessibility permission is not granted".into(),
        });
        return status;
    }
    HotkeyStatus::for_profile(&build_identity::platform_profile())
}

#[must_use = "keep this guard on the application thread while shortcuts are enabled"]
pub struct Hotkeys {
    subscription: tokio::task::JoinHandle<()>,
    active: Arc<Mutex<bool>>,
    #[cfg(windows)]
    _queue: queue::Queue,
    _main_thread: std::marker::PhantomData<Rc<()>>,
}

struct PhysicalPress {
    valid_from: Instant,
    held: Option<u64>,
}

impl PhysicalPress {
    fn accept(&mut self, event: HotkeyEvent) -> bool {
        if CAPTURING.load(Ordering::Acquire) {
            return false;
        }
        match event {
            HotkeyEvent::Pressed { at, press_id } => {
                if at < self.valid_from || self.held.is_some() {
                    return false;
                }
                self.held = Some(press_id);
            }
            HotkeyEvent::Released { press_id, .. } => {
                if self.held != Some(press_id) {
                    return false;
                }
                self.held = None;
            }
            _ => {}
        }
        true
    }
}

struct Listener {
    press: Arc<Mutex<PhysicalPress>>,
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
    let active = Arc::new(Mutex::new(true));
    let subscription_active = active.clone();
    let subscription = executor().spawn(async move {
        loop {
            let rebind = match events.recv().await {
                Ok(event) => match event.kind {
                    BackendEventKind::PreferencesChanged(_) => true,
                    BackendEventKind::DictationStateChanged(_)
                    | BackendEventKind::DictationJobsChanged(_) => false,
                    _ => continue,
                },
                Err(EventRecvError::Lagged(_)) => true,
                Err(EventRecvError::Closed) => break,
                Err(EventRecvError::Empty) => continue,
            };
            let active = subscription_active.lock();
            if !*active {
                break;
            }
            hotkey::set_esc_exclusive(
                !CAPTURING.load(Ordering::Acquire) && backend.dictation_cancel_target().is_some(),
            );
            if rebind {
                notify();
            }
        }
    });
    Ok(Hotkeys {
        active,
        subscription,
        #[cfg(windows)]
        _queue: queue,
        _main_thread: std::marker::PhantomData,
    })
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        *self.active.lock() = false;
        self.subscription.abort();
        let listener = LISTENER.with(|slot| slot.borrow_mut().take());
        drop(listener);
        hotkey::set_esc_exclusive(false);
        *STATUS.lock() = None;
    }
}

fn partial_warning(adapter: crate::types::HotkeyAdapterKind, error: &anyhow::Error) {
    *STATUS.lock() = Some(HotkeyStatus {
        adapter,
        state: HotkeyStatusState::Installed,
        message: Some(error.to_string()),
        last_error: Some(HotkeyInstallError {
            code: "secondaryRegistrationFailed".into(),
            message: error.to_string(),
        }),
    });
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
    if CAPTURING.load(Ordering::Acquire) {
        return;
    }
    LISTENER.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        if let Some(listener) = slot.as_mut() {
            if let Err(error) = listener.rebind() {
                if listener.binding.is_some() {
                    partial_warning(listener.monitor.kind(), &error);
                } else {
                    failed(&error);
                }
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
                if !CAPTURING.load(Ordering::Acquire) {
                    handle(event);
                }
            }
        })?;
    Ok(tx)
}

impl Listener {
    fn install(backend: Arc<OpenLessBackend>) -> Result<Self> {
        let lifetime = Arc::new(());
        let press = Arc::new(Mutex::new(PhysicalPress {
            valid_from: Instant::now(),
            held: None,
        }));
        let physical = press.clone();
        let core = backend.clone();
        let events = bridge("key-edges", &lifetime, move |event| {
            if physical.lock().accept(event) {
                handle_event(&core, event);
            }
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
        let abort = combined.clone();
        let physical = press.clone();
        let cancel = bridge("key-cancel", &lifetime, move |()| {
            let now = Instant::now();
            let mut state = physical.lock();
            state.valid_from = now;
            if let Some(press_id) = state.held {
                let _ = abort.send(HotkeyCombinedEdge { press_id, at: now });
            }
            drop(state);
            let core = core.clone();
            let session = core.dictation_cancel_target();
            executor().spawn(async move {
                if let Some(id) = session {
                    if let Err(error) = core.cancel_dictation(Some(id)).await {
                        log::debug!("cancel dictation: {error}");
                    }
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
            press,
            backend,
            monitor,
            events,
            combined,
            lifetime,
            binding: None,
            route: Route::Modifier,
            actions: Vec::new(),
        };
        if let Err(error) = listener.rebind() {
            // Keep a working dictation key when only a secondary shortcut is busy.
            if listener.binding.is_none() {
                return Err(error);
            }
            partial_warning(listener.monitor.kind(), &error);
            log::warn!("secondary shortcut unavailable: {error}");
        }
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
                // A settings transaction may swap a style or translation key with dictation.
                self.actions.retain(|key| key.binding != target.dictation);
                if let Err(error) = self.register_dictation(&target) {
                    if let Some(old) = self.binding.clone() {
                        if let Err(restore) = self.register_actions(&old) {
                            log::warn!("restore shortcuts: {restore}");
                        }
                    }
                    return Err(error);
                }
            }
            let translation = (!builtin_shift(&target.translation))
                .then(|| legacy_modifier_trigger(&target.translation))
                .flatten();
            self.monitor.update_modifier_shortcuts(
                target.qa.as_ref().and_then(legacy_modifier_trigger),
                target
                    .selection_polish
                    .as_ref()
                    .and_then(legacy_modifier_trigger),
                translation,
            );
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
        // A replaced registration may never receive its physical key-up. Close
        // the old press as interrupted and ignore queued edges from that binding.
        let now = Instant::now();
        let mut physical = self.press.lock();
        physical.valid_from = now;
        if let Some(press_id) = physical.held {
            let _ = self.combined.send(HotkeyCombinedEdge { press_id, at: now });
            let _ = self.events.send(HotkeyEvent::Released {
                at: now,
                press_id,
                combined: true,
            });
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
        let physical = self.press.clone();
        bridge("combo-edges", &self.lifetime, move |event| match event {
            ComboHotkeyEvent::Pressed { at } => {
                let valid_from = physical.lock().valid_from;
                if at < valid_from || held.is_some_and(|(_, started)| started >= valid_from) {
                    return;
                }
                let press_id = hotkey::next_press_id();
                held = Some((press_id, at));
                let _ = events.send(HotkeyEvent::Pressed { at, press_id });
            }
            ComboHotkeyEvent::Released { at } => {
                if let Some((press_id, _)) = held.take() {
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
        HotkeyEvent::QaShortcutPressed => show_panel(core, openless_core::HostAction::ShowQa),
        HotkeyEvent::SelectionPolishShortcutPressed => polish_selection(core),
        HotkeyEvent::SelectionPolishShortcutReleased | HotkeyEvent::FnRecordingPressed => {}
    }
}

fn show_panel(core: &OpenLessBackend, action: openless_core::HostAction) {
    if let Err(error) = core.request_host_action(action) {
        log::warn!("Unable to display desktop panel: {error}");
    }
}

fn polish_selection(core: &Arc<OpenLessBackend>) {
    let core = core.clone();
    executor().spawn(async move {
        let prefs = core.get_preferences();
        let mode = match core.get_style_pack(&prefs.selection_polish_style_pack_id) {
            Ok(pack) => pack.base_mode,
            Err(error) => {
                show_panel(&core, openless_core::HostAction::Notify(error.message));
                return;
            }
        };
        let request = openless_core::SelectionPolishRequest {
            selected_text: None,
            mode,
            instruction: None,
        };
        if let Err(error) = core.services().selection.begin_polish(request).await {
            show_panel(&core, openless_core::HostAction::Notify(error.message));
        }
    });
}

fn dispatch(core: &Arc<OpenLessBackend>, edge: Edge) {
    if CAPTURING.load(Ordering::Acquire) {
        return;
    }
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
    executor().block_on(async {
        let mut operation = Box::pin(async move {
            if let Err(error) = backend.dispatch_dictation_hotkey_edge(edge).await {
                log::warn!("dictation hotkey: {error}");
                if backend.snapshot().dictation.phase != DictationPhase::Failed
                    && !matches!(
                        error.code,
                        openless_core::BackendErrorCode::Busy
                            | openless_core::BackendErrorCode::Cancelled
                    )
                {
                    show_panel(&backend, openless_core::HostAction::Notify(error.message));
                }
            }
        });
        // Admit each Hold edge in native FIFO order before the next edge can
        // run, without waiting for the microphone or recognition to finish.
        if futures_util::poll!(operation.as_mut()).is_ready() {
            return;
        }
        let mut task = executor().spawn(operation);
        if matches!(core.get_preferences().hotkey.mode, HotkeyMode::Hold) {
            return;
        }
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
    Ask,
    ShowMain,
    SelectionPolish,
    QuickNote,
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
        for (action, binding) in [
            (Action::Ask, target.qa.as_ref()),
            (Action::ShowMain, target.open_app.as_ref()),
            (Action::SelectionPolish, target.selection_polish.as_ref()),
        ] {
            if let Some(binding) = binding {
                requested.push((action, binding));
            }
        }
        if !builtin_shift(&target.translation) {
            requested.push((Action::Translation, &target.translation));
        }
        requested.push((Action::SkipStyle, &target.skip_auto_style));
        if let Some(binding) = target.quick_note.as_ref() {
            requested.push((Action::QuickNote, binding));
        }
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
        let mut failure = None;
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
                        Action::Ask => show_panel(&core, openless_core::HostAction::ShowQa),
                        Action::ShowMain => show_panel(&core, openless_core::HostAction::ShowMain),
                        Action::SelectionPolish => polish_selection(&core),
                        Action::QuickNote => {
                            let core = core.clone();
                            executor().spawn(async move {
                                if let Err(error) = quick_note(&core).await {
                                    log::warn!("quick note: {error}");
                                }
                            });
                        }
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
            let monitor = match ComboHotkeyMonitor::start(binding.clone(), tx) {
                Ok(monitor) => monitor,
                Err(error) => {
                    failure.get_or_insert_with(|| anyhow!("{error}"));
                    continue;
                }
            };
            self.actions.push(ActionKey {
                action,
                binding: binding.clone(),
                _monitor: monitor,
                _lifetime: lifetime,
            });
        }
        failure.map_or(Ok(()), Err)
    }
}

async fn quick_note(core: &OpenLessBackend) -> Result<()> {
    use openless_core::{DictationOutputTarget, DictationStartOptions, DictationStopOptions};
    let state = core.snapshot().dictation;
    match state.phase {
        DictationPhase::Idle => {
            core.start_dictation_with_options(DictationStartOptions {
                insert_text: false,
                output_target: DictationOutputTarget::QuickNote,
                ..Default::default()
            })
            .await?;
        }
        DictationPhase::Starting | DictationPhase::Recording
            if matches!(
                core.dictation_output_target(),
                Some(DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided)
            ) =>
        {
            let Some(id) = state.session_id else {
                return Ok(());
            };
            core.stop_dictation_session_with_options(
                Some(id),
                DictationStopOptions {
                    quick_note: Some(true),
                    ..Default::default()
                },
                None,
            )
            .await?;
        }
        _ => {}
    }
    Ok(())
}
