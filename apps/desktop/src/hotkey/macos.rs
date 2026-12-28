use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

use openless_core::shift_translation;
use shift_translation::ShiftTranslationGesture;
pub use shift_translation::{ShiftTranslationContext, ShiftTranslationSource};
pub type SkipAutoStyleSource =
    Arc<dyn Fn() -> Option<(ShiftTranslationContext, HotkeyTrigger)> + Send + Sync>;
pub type EnterFinishSource = Arc<dyn Fn() -> Option<openless_core::SessionId> + Send + Sync>;

use crate::types::HotkeyTrigger;
use crate::types::{HotkeyAdapterKind, HotkeyBinding, HotkeyCapability, HotkeyInstallError};

pub(crate) use openless_desktop_host::hotkey_events::{next_press_id, HotkeyEvent};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn shared_with_held_latches() -> (Shared, mpsc::Receiver<HotkeyEvent>) {
        let (tx, rx) = mpsc::channel();
        (
            Shared {
                binding: RwLock::new(HotkeyBinding::default_for_profile(
                    &crate::build_identity::platform_profile(),
                )),
                trigger_held: AtomicBool::new(true),
                trigger_dispatched: AtomicBool::new(true),
                trigger_press_id: AtomicU64::new(42),
                trigger_companion_seen: AtomicU64::new(0),
                fn_pressed_at: parking_lot::Mutex::new(None),
                qa_trigger: RwLock::new(None),
                qa_trigger_held: AtomicBool::new(true),
                selection_polish_trigger: RwLock::new(None),
                selection_polish_trigger_held: AtomicBool::new(true),
                translation_trigger: RwLock::new(None),
                translation_trigger_held: AtomicBool::new(true),
                skip_style_source: RwLock::new(None),
                skip_style_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                shift_source: RwLock::new(None),
                shift_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                enter_finish_source: RwLock::new(None),
                enter_finish_captured: AtomicBool::new(false),
                recording_active: AtomicBool::new(false),
                recording_fn_held: AtomicBool::new(false),
                recording_fn_combined: AtomicBool::new(false),
                routing: parking_lot::Mutex::new(()),
                failed: AtomicBool::new(false),
                cancel_tx: parking_lot::Mutex::new(mpsc::channel().0),
                tx: parking_lot::Mutex::new(tx),
            },
            rx,
        )
    }

    #[test]
    fn reset_shared_held_state_clears_all_shortcut_latches() {
        let (shared, rx) = shared_with_held_latches();
        reset_shared_held_state(&shared);

        assert!(!shared.trigger_held.load(Ordering::SeqCst));
        assert!(!shared.trigger_dispatched.load(Ordering::SeqCst));
        assert_eq!(shared.trigger_press_id.load(Ordering::SeqCst), 0);
        assert_eq!(shared.trigger_companion_seen.load(Ordering::SeqCst), 0);
        assert!(!shared.qa_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.selection_polish_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.translation_trigger_held.load(Ordering::SeqCst));
        assert!(matches!(
            rx.try_recv(),
            Ok(HotkeyEvent::Combined { press_id: 42, .. })
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(HotkeyEvent::Released {
                press_id: 42,
                combined: true,
                ..
            })
        ));
        assert_eq!(
            rx.try_recv(),
            Ok(HotkeyEvent::SelectionPolishShortcutReleased)
        );
        assert!(rx.try_recv().is_err());

        // Second reset must be idempotent and never double-release.
        reset_shared_held_state(&shared);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn reset_shared_held_state_skips_release_for_undispatched_fn_tap_candidate() {
        let (shared, rx) = shared_with_held_latches();
        shared.trigger_dispatched.store(false, Ordering::SeqCst);
        *shared.fn_pressed_at.lock() = Some(Instant::now());
        shared
            .selection_polish_trigger_held
            .store(false, Ordering::SeqCst);

        reset_shared_held_state(&shared);

        assert!(!shared.trigger_held.load(Ordering::SeqCst));
        assert!(shared.fn_pressed_at.lock().is_none());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn update_binding_resets_only_dictation_latch() {
        let (shared, rx) = shared_with_held_latches();
        let next = HotkeyBinding {
            trigger: HotkeyTrigger::LeftControl,
            mode: crate::types::HotkeyMode::Hold,
            keys: None,
        };

        update_shared_binding(&shared, next.clone());

        assert_eq!(*shared.binding.read(), next);
        assert!(!shared.trigger_held.load(Ordering::SeqCst));
        assert!(!shared.trigger_dispatched.load(Ordering::SeqCst));
        assert_eq!(shared.trigger_press_id.load(Ordering::SeqCst), 0);
        assert_eq!(shared.trigger_companion_seen.load(Ordering::SeqCst), 0);
        assert!(shared.qa_trigger_held.load(Ordering::SeqCst));
        assert!(shared.selection_polish_trigger_held.load(Ordering::SeqCst));
        assert!(shared.translation_trigger_held.load(Ordering::SeqCst));
        assert!(matches!(
            rx.try_recv(),
            Ok(HotkeyEvent::Combined { press_id: 42, .. })
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(HotkeyEvent::Released {
                press_id: 42,
                combined: true,
                ..
            })
        ));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn update_modifier_shortcuts_resets_only_modifier_latches() {
        let (shared, rx) = shared_with_held_latches();

        update_shared_modifier_shortcuts(
            &shared,
            Some(HotkeyTrigger::RightCommand),
            Some(HotkeyTrigger::RightControl),
            Some(HotkeyTrigger::LeftOption),
        );

        assert_eq!(*shared.qa_trigger.read(), Some(HotkeyTrigger::RightCommand));
        assert_eq!(
            *shared.selection_polish_trigger.read(),
            Some(HotkeyTrigger::RightControl)
        );
        assert_eq!(
            *shared.translation_trigger.read(),
            Some(HotkeyTrigger::LeftOption)
        );
        assert!(shared.trigger_held.load(Ordering::SeqCst));
        assert!(!shared.qa_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.selection_polish_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.translation_trigger_held.load(Ordering::SeqCst));
        assert_eq!(
            rx.try_recv(),
            Ok(HotkeyEvent::SelectionPolishShortcutReleased)
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn start_listener_thread_stops_worker_on_startup_timeout_even_after_send_succeeds() {
        let stop = Arc::new(platform::StopSignal::new());
        let (status_tx, status_rx) = mpsc::channel::<Result<(), HotkeyInstallError>>();
        let (sent_tx, sent_rx) = mpsc::channel();
        let (exited_tx, exited_rx) = mpsc::channel();
        let worker_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let send_result = status_tx.send(Ok(()));
            let _ = sent_tx.send(send_result.is_ok());
            let waited = worker_stop.wait_backoff(Duration::from_secs(5));
            let _ = exited_tx.send((waited, worker_stop.is_stopped()));
        });
        assert!(sent_rx.recv_timeout(Duration::from_secs(1)).unwrap());

        let err = finish_listener_startup(
            Err(mpsc::RecvTimeoutError::Timeout),
            &stop,
            thread,
        )
        .unwrap_err();
        drop(status_rx);

        assert_eq!(err.code, "startup_timeout");
        assert_eq!(err.message, "hotkey hook 启动超时");
        assert!(stop.is_stopped());
        assert_eq!(
            exited_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (false, true)
        );

        let (tx, _rx) = mpsc::channel();
        let (cancel_tx, _cancel_rx) = mpsc::channel();
        let (timeout_exit_tx, timeout_exit_rx) = mpsc::channel();
        let err = match start_listener_thread(
            HotkeyBinding::default_for_profile(&crate::build_identity::platform_profile()),
            tx,
            cancel_tx,
            Arc::new(platform::StopSignal::new()),
            Duration::from_millis(20),
            move |_shared, stop, _status_tx| {
                let waited = stop.wait_backoff(Duration::from_secs(5));
                let _ = timeout_exit_tx.send((waited, stop.is_stopped()));
            },
        ) {
            Ok(_) => panic!("expected startup timeout"),
            Err(err) => err,
        };
        assert_eq!(err.code, "startup_timeout");
        assert_eq!(
            timeout_exit_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (false, true)
        );

        let (tx, _rx) = mpsc::channel();
        let (cancel_tx, _cancel_rx) = mpsc::channel();
        let exited = Arc::new(AtomicBool::new(false));
        let exited_flag = Arc::clone(&exited);
        let err = match start_listener_thread(
            HotkeyBinding::default_for_profile(&crate::build_identity::platform_profile()),
            tx,
            cancel_tx,
            Arc::new(platform::StopSignal::new()),
            Duration::from_secs(1),
            move |_shared, stop, status_tx| {
                let _ = status_tx.send(Err(install_error("event_tap_unavailable", "failed")));
                let _ = stop.wait_backoff(Duration::from_secs(5));
                exited_flag.store(true, Ordering::SeqCst);
            },
        ) {
            Ok(_) => panic!("expected startup error"),
            Err(err) => err,
        };
        assert_eq!(err.code, "event_tap_unavailable");
        assert!(exited.load(Ordering::SeqCst));
    }
}

pub trait HotkeyAdapter: Send + Sync {
    fn kind(&self) -> HotkeyAdapterKind;
    fn check_after_resume(&self);
    fn rebind(
        &self,
        binding: HotkeyBinding,
        keys: Sender<HotkeyEvent>,
        cancel: Sender<()>,
    ) -> Result<(), HotkeyInstallError>;
    fn update_modifier_shortcuts(
        &self,
        qa_trigger: Option<HotkeyTrigger>,
        selection_polish_trigger: Option<HotkeyTrigger>,
        translation_trigger: Option<HotkeyTrigger>,
    );
    fn reset_held_state(&self);
    #[allow(dead_code)]
    fn is_trigger_held(&self) -> bool {
        false
    }
    fn set_shift_translation_source(&self, _source: ShiftTranslationSource) {}
    fn set_skip_auto_style_source(&self, _source: SkipAutoStyleSource) {}
    fn set_enter_finish_source(&self, _source: EnterFinishSource) {}
    fn set_recording_active(&self, _active: bool) {}
    fn shutdown(&self) {}
}

struct Shared {
    binding: RwLock<HotkeyBinding>,
    trigger_held: AtomicBool,
    trigger_dispatched: AtomicBool,
    trigger_press_id: AtomicU64,
    trigger_companion_seen: AtomicU64,
    fn_pressed_at: parking_lot::Mutex<Option<Instant>>,
    qa_trigger: RwLock<Option<HotkeyTrigger>>,
    qa_trigger_held: AtomicBool,
    selection_polish_trigger: RwLock<Option<HotkeyTrigger>>,
    selection_polish_trigger_held: AtomicBool,
    translation_trigger: RwLock<Option<HotkeyTrigger>>,
    translation_trigger_held: AtomicBool,
    skip_style_source: RwLock<Option<SkipAutoStyleSource>>,
    skip_style_gesture: parking_lot::Mutex<ShiftTranslationGesture>,
    shift_source: RwLock<Option<ShiftTranslationSource>>,
    shift_gesture: parking_lot::Mutex<ShiftTranslationGesture>,
    enter_finish_source: RwLock<Option<EnterFinishSource>>,
    enter_finish_captured: AtomicBool,
    recording_active: AtomicBool,
    recording_fn_held: AtomicBool,
    recording_fn_combined: AtomicBool,
    // Serialize channel replacement with one physical callback. A queued
    // edge keeps its original destination even when the tap is reused.
    routing: parking_lot::Mutex<()>,
    failed: AtomicBool,
    cancel_tx: parking_lot::Mutex<Sender<()>>,
    tx: parking_lot::Mutex<Sender<HotkeyEvent>>,
}

pub struct HotkeyMonitor {
    adapter: Box<dyn HotkeyAdapter>,
}

impl HotkeyMonitor {
    pub fn start(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        stop: Arc<platform::StopSignal>,
    ) -> Result<Self, HotkeyInstallError> {
        Ok(Self {
            adapter: platform::start_adapter(binding, tx, cancel_tx, stop)?,
        })
    }

    pub fn rebind(
        &self,
        binding: HotkeyBinding,
        keys: Sender<HotkeyEvent>,
        cancel: Sender<()>,
    ) -> Result<(), HotkeyInstallError> {
        self.adapter.rebind(binding, keys, cancel)
    }

    pub fn check_after_resume(&self) {
        self.adapter.check_after_resume();
    }

    pub fn update_modifier_shortcuts(
        &self,
        qa_trigger: Option<HotkeyTrigger>,
        selection_polish_trigger: Option<HotkeyTrigger>,
        translation_trigger: Option<HotkeyTrigger>,
    ) {
        self.adapter.update_modifier_shortcuts(
            qa_trigger,
            selection_polish_trigger,
            translation_trigger,
        );
    }

    pub fn set_skip_auto_style_source(&self, source: SkipAutoStyleSource) {
        self.adapter.set_skip_auto_style_source(source);
    }

    pub fn set_shift_translation_source(&self, source: ShiftTranslationSource) {
        self.adapter.set_shift_translation_source(source);
    }

    pub fn set_enter_finish_source(&self, source: EnterFinishSource) {
        self.adapter.set_enter_finish_source(source);
    }

    pub fn kind(&self) -> HotkeyAdapterKind {
        self.adapter.kind()
    }

    pub fn reset_held_state(&self) {
        self.adapter.reset_held_state();
    }

    #[allow(dead_code)]
    pub fn is_trigger_held(&self) -> bool {
        self.adapter.is_trigger_held()
    }

    pub fn set_recording_active(&self, active: bool) {
        self.adapter.set_recording_active(active);
    }

    #[allow(dead_code)]
    pub fn capability() -> HotkeyCapability {
        HotkeyCapability::for_profile(&crate::build_identity::platform_profile())
    }
}

impl Drop for HotkeyMonitor {
    fn drop(&mut self) {
        self.adapter.shutdown();
    }
}

fn install_error(code: &str, message: impl Into<String>) -> HotkeyInstallError {
    HotkeyInstallError {
        code: code.into(),
        message: message.into(),
    }
}

fn send_or_log(tx: &Sender<HotkeyEvent>, evt: HotkeyEvent) {
    if let Err(e) = tx.send(evt) {
        log::warn!("[hotkey] 事件发送失败: {e}");
    }
}

fn send_cancel_or_log(tx: &Sender<()>) {
    if let Err(e) = tx.send(()) {
        log::warn!("[hotkey] 取消事件发送失败: {e}");
    }
}

fn send_combo_abort_or_log(tx: &Sender<HotkeyEvent>, press_id: u64, at: Instant) {
    if let Err(e) = tx.send(HotkeyEvent::Combined { press_id, at }) {
        log::warn!("[hotkey] 组合键撤销事件发送失败: {e}");
    }
}

static ESC_EXCLUSIVE: AtomicBool = AtomicBool::new(false);

pub fn set_esc_exclusive(active: bool) {
    ESC_EXCLUSIVE.store(active, std::sync::atomic::Ordering::SeqCst);
}

fn esc_exclusive() -> bool {
    ESC_EXCLUSIVE.load(std::sync::atomic::Ordering::SeqCst)
}
const LISTENER_STARTUP_TIMEOUT: Duration = Duration::from_secs(3);

type StartupTx = mpsc::Sender<Result<(), HotkeyInstallError>>;

struct ListenerThread {
    shared: Arc<Shared>,
    stop: Arc<platform::StopSignal>,
    thread: std::thread::JoinHandle<()>,
}

fn finish_listener_startup(
    result: Result<Result<(), HotkeyInstallError>, mpsc::RecvTimeoutError>,
    stop: &platform::StopSignal,
    thread: std::thread::JoinHandle<()>,
) -> Result<std::thread::JoinHandle<()>, HotkeyInstallError> {
    match result {
        Ok(Ok(())) => Ok(thread),
        Ok(Err(err)) => {
            stop.request_stop();
            let _ = thread.join();
            Err(err)
        }
        Err(_) => {
            stop.request_stop();
            Err(install_error("startup_timeout", "hotkey hook 启动超时"))
        }
    }
}

fn start_listener_thread<F>(
    binding: HotkeyBinding,
    tx: Sender<HotkeyEvent>,
    cancel_tx: Sender<()>,
    stop: Arc<platform::StopSignal>,
    timeout: Duration,
    run_listen_loop: F,
) -> Result<ListenerThread, HotkeyInstallError>
where
    F: FnOnce(Arc<Shared>, Arc<platform::StopSignal>, StartupTx) + Send + 'static,
{
    let shared = Arc::new(Shared {
        binding: RwLock::new(binding),
        trigger_held: AtomicBool::new(false),
        trigger_dispatched: AtomicBool::new(false),
        trigger_press_id: AtomicU64::new(0),
        trigger_companion_seen: AtomicU64::new(0),
        fn_pressed_at: parking_lot::Mutex::new(None),
        qa_trigger: RwLock::new(None),
        qa_trigger_held: AtomicBool::new(false),
        selection_polish_trigger: RwLock::new(None),
        selection_polish_trigger_held: AtomicBool::new(false),
        translation_trigger: RwLock::new(None),
        translation_trigger_held: AtomicBool::new(false),
        skip_style_source: RwLock::new(None),
        skip_style_gesture: parking_lot::Mutex::new(
            crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
        ),
        shift_source: RwLock::new(None),
        shift_gesture: parking_lot::Mutex::new(
            crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
        ),
        enter_finish_source: RwLock::new(None),
        enter_finish_captured: AtomicBool::new(false),
        recording_active: AtomicBool::new(false),
        recording_fn_held: AtomicBool::new(false),
        recording_fn_combined: AtomicBool::new(false),
        routing: parking_lot::Mutex::new(()),
        failed: AtomicBool::new(false),
        cancel_tx: parking_lot::Mutex::new(cancel_tx),
        tx: parking_lot::Mutex::new(tx),
    });

    let thread_shared = Arc::clone(&shared);
    let thread_stop = Arc::clone(&stop);
    let (status_tx, status_rx) = mpsc::channel::<Result<(), HotkeyInstallError>>();
    let thread = std::thread::Builder::new()
        .name("openless-hotkey-mac-event-tap".into())
        .spawn(move || run_listen_loop(thread_shared, thread_stop, status_tx))
        .map_err(|e| install_error("spawn_failed", format!("hotkey 线程启动失败: {e}")))?;

    let thread = finish_listener_startup(
        status_rx.recv_timeout(timeout),
        &stop,
        thread,
    )?;
    Ok(ListenerThread {
        shared,
        stop,
        thread,
    })
}

fn interrupt_held_trigger(shared: &Shared) {
    let tx = shared.tx.lock();
    let at = Instant::now();
    let was_held = shared
        .trigger_held
        .swap(false, std::sync::atomic::Ordering::SeqCst);
    let dispatched = shared
        .trigger_dispatched
        .swap(false, std::sync::atomic::Ordering::SeqCst);
    shared.fn_pressed_at.lock().take();
    let press_id = shared
        .trigger_press_id
        .swap(0, std::sync::atomic::Ordering::SeqCst);
    if !was_held || !dispatched || press_id == 0 {
        shared
            .trigger_companion_seen
            .store(0, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    let already_combined = shared
        .trigger_companion_seen
        .swap(0, std::sync::atomic::Ordering::SeqCst)
        == press_id;
    if !already_combined {
        send_combo_abort_or_log(&tx, press_id, at);
    }
    send_or_log(
        &tx,
        HotkeyEvent::Released {
            at,
            press_id,
            combined: true,
        },
    );
}

fn interrupt_selection_polish(shared: &Shared) {
    let tx = shared.tx.lock();
    if shared
        .selection_polish_trigger_held
        .swap(false, std::sync::atomic::Ordering::SeqCst)
    {
        send_or_log(&tx, HotkeyEvent::SelectionPolishShortcutReleased);
    }
}

#[allow(dead_code)]
fn update_shared_binding(shared: &Shared, binding: HotkeyBinding) {
    {
        let mut current = shared.binding.write();
        if *current == binding {
            return;
        }
        *current = binding;
    }
    shared.shift_gesture.lock().reset();
    shared.skip_style_gesture.lock().reset();
    interrupt_held_trigger(shared);
}

fn update_shared_modifier_shortcuts(
    shared: &Shared,
    qa_trigger: Option<HotkeyTrigger>,
    selection_polish_trigger: Option<HotkeyTrigger>,
    translation_trigger: Option<HotkeyTrigger>,
) {
    *shared.qa_trigger.write() = qa_trigger;
    *shared.selection_polish_trigger.write() = selection_polish_trigger;
    *shared.translation_trigger.write() = translation_trigger;
    shared
        .qa_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    interrupt_selection_polish(shared);
    shared
        .translation_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
}

fn reset_shared_held_state(shared: &Shared) {
    interrupt_held_trigger(shared);
    shared
        .qa_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    interrupt_selection_polish(shared);
    shared
        .translation_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .recording_fn_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .recording_fn_combined
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .enter_finish_captured
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared.shift_gesture.lock().reset();
    shared.skip_style_gesture.lock().reset();
}

fn held_recording_trigger(shared: &Shared) -> Option<HotkeyTrigger> {
    if !shared
        .trigger_held
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return None;
    }
    let trigger = shared.binding.read().trigger;
    (!matches!(
        trigger,
        HotkeyTrigger::Custom | HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift
    ))
    .then_some(trigger)
}

fn observe_shift(shared: &Shared, key: u16, shift: bool, down: bool, other: bool) {
    let context = if shared
        .recording_active
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        None
    } else {
        let source = shared.shift_source.read().clone();
        source.and_then(|source| source())
    };

    let context = context.map(|mut context| {
        context.held_recording_key = platform::held_recording_key(shared);
        context
    });
    let tapped = shared
        .shift_gesture
        .lock()
        .observe(context, key, shift, down, other, Instant::now());
    if let Some(context) = tapped {
        send_or_log(&shared.tx.lock(), HotkeyEvent::TranslationShiftTapped(context));
    }
}

fn skip_style_context(shared: &Shared) -> Option<(ShiftTranslationContext, HotkeyTrigger)> {
    if shared
        .recording_active
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return None;
    }
    let source = shared.skip_style_source.read().clone();
    source.and_then(|source| source())
}

fn observe_skip_style(shared: &Shared, key: u16, down: bool, other: bool) {
    let (context, target) = match skip_style_context(shared) {
        Some((mut context, trigger)) => {
            context.held_recording_key = platform::held_recording_key(shared);
            context.tap_count = 1;
            (Some(context), Some(platform::skip_style_key(trigger)))
        }
        None => (None, None),
    };

    let now = Instant::now();
    let tapped = shared
        .skip_style_gesture
        .lock()
        .observe(context, key, target == Some(key), down, other, now);
    if let Some(context) = tapped {
        send_or_log(&shared.tx.lock(), HotkeyEvent::SkipAutoStyleTapped(context));
    }
}

pub(crate) mod platform {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{
        esc_exclusive, install_error, reset_shared_held_state, send_cancel_or_log,
        send_combo_abort_or_log, send_or_log, start_listener_thread, update_shared_binding,
        update_shared_modifier_shortcuts, HotkeyAdapter, HotkeyEvent, Shared, StartupTx,
    };
    use crate::types::{
        HotkeyAdapterKind, HotkeyBinding, HotkeyInstallError, HotkeyMode, HotkeyTrigger,
    };

    pub fn start_adapter(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        stop: Arc<StopSignal>,
    ) -> Result<Box<dyn HotkeyAdapter>, HotkeyInstallError> {
        let listener = start_listener_thread(
            binding,
            tx,
            cancel_tx,
            stop,
            super::LISTENER_STARTUP_TIMEOUT,
            run_listen_loop,
        )?;
        Ok(Box::new(MacHotkeyAdapter {
            shared: listener.shared,
            stop: listener.stop,
            thread: parking_lot::Mutex::new(Some(listener.thread)),
        }))
    }

    pub(crate) const HEALTH_CHECK_INTERVAL_SECS: f64 = 0.5;
    const MAX_IN_PLACE_REENABLES: u32 = 2;
    const MAX_REBUILD_ATTEMPTS: u32 = 3;
    const MAX_REBUILD_CYCLES_WITHOUT_EVENT: u32 = 3;
    const REBUILD_BACKOFF_MS: [u64; 2] = [100, 250];

    pub(crate) struct StopSignal {
        stop: AtomicBool,
        probe: AtomicBool,
        runloop: parking_lot::Mutex<Option<CfRunLoopRef>>,
        backoff_lock: std::sync::Mutex<bool>,
        backoff_cv: std::sync::Condvar,
    }

    // SAFETY: CfRunLoopRef is only passed to CFRunLoopStop while guarded by `runloop`,
    // which the owning listener thread clears before exiting its run loop.
    unsafe impl Send for StopSignal {}
    unsafe impl Sync for StopSignal {}

    impl StopSignal {
        pub(crate) fn new() -> Self {
            Self {
                stop: AtomicBool::new(false),
                probe: AtomicBool::new(false),
                runloop: parking_lot::Mutex::new(None),
                backoff_lock: std::sync::Mutex::new(false),
                backoff_cv: std::sync::Condvar::new(),
            }
        }

        pub(crate) fn is_stopped(&self) -> bool {
            self.stop.load(Ordering::SeqCst)
        }

        pub(crate) fn set_runloop(&self, runloop: Option<CfRunLoopRef>) {
            *self.runloop.lock() = runloop;
        }

        fn request_probe(&self) {
            self.probe.store(true, Ordering::Release);
            if let Some(rl) = *self.runloop.lock() {
                unsafe { CFRunLoopStop(rl) };
            }
        }

        fn take_probe(&self) -> bool {
            self.probe.swap(false, Ordering::AcqRel)
        }

        pub(crate) fn request_stop(&self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Ok(mut stopped) = self.backoff_lock.lock() {
                *stopped = true;
                self.backoff_cv.notify_all();
            }
            if let Some(rl) = *self.runloop.lock() {
                unsafe { CFRunLoopStop(rl) };
            }
        }

        pub(crate) fn wait_backoff(&self, duration: Duration) -> bool {
            let Ok(guard) = self.backoff_lock.lock() else {
                return !self.is_stopped();
            };
            if *guard || self.is_stopped() {
                return false;
            }
            let (guard, _) = self
                .backoff_cv
                .wait_timeout_while(guard, duration, |stopped| !*stopped)
                .unwrap_or_else(|e| e.into_inner());
            !*guard && !self.is_stopped()
        }
    }

    #[derive(Default)]
    pub(crate) struct TapRecoveryTracker {
        consecutive_reenables: u32,
        consecutive_rebuilds: u32,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum DisableAction {
        Reenabled,
        NeedsRebuild,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum RecoveryOutcome<T> {
        Healthy,
        Reenabled,
        Rebuilt(T),
        Stopped,
        Failed { code: String, message: String },
    }

    impl TapRecoveryTracker {
        pub(crate) fn note_healthy_event(&mut self) {
            self.consecutive_reenables = 0;
            self.consecutive_rebuilds = 0;
        }

        pub(crate) fn on_callback_disabled(
            &mut self,
            healthy_event_seen: bool,
            reenable_and_verify: impl FnOnce() -> bool,
        ) -> DisableAction {
            if healthy_event_seen {
                self.note_healthy_event();
            }
            if self.consecutive_reenables < MAX_IN_PLACE_REENABLES && reenable_and_verify() {
                self.consecutive_reenables += 1;
                DisableAction::Reenabled
            } else {
                DisableAction::NeedsRebuild
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub(crate) fn check_and_recover<T>(
            &mut self,
            current: &mut Option<T>,
            healthy_event_seen: bool,
            rebuild_requested: bool,
            is_stopped: impl Fn() -> bool,
            mut wait_backoff: impl FnMut(Duration) -> bool,
            is_healthy: impl Fn(&T) -> bool,
            reenable_and_verify: impl Fn(&T) -> bool,
            mut on_interrupt: impl FnMut(),
            mut destroy: impl FnMut(T),
            mut can_attempt_rebuild: impl FnMut() -> bool,
            mut create_and_verify: impl FnMut() -> Option<T>,
            failure_details: impl FnOnce() -> (&'static str, &'static str),
        ) -> RecoveryOutcome<T> {
            if healthy_event_seen {
                self.note_healthy_event();
            }
            if is_stopped() {
                return RecoveryOutcome::Stopped;
            }

            if !rebuild_requested {
                if let Some(tap) = current.as_ref() {
                    if is_healthy(tap) {
                        return RecoveryOutcome::Healthy;
                    }
                    on_interrupt();
                    if self.consecutive_reenables < MAX_IN_PLACE_REENABLES
                        && reenable_and_verify(tap)
                    {
                        self.consecutive_reenables += 1;
                        return RecoveryOutcome::Reenabled;
                    }
                }
            }

            on_interrupt();
            if let Some(dead) = current.take() {
                destroy(dead);
            }

            if self.consecutive_rebuilds >= MAX_REBUILD_CYCLES_WITHOUT_EVENT {
                let (code, message) = failure_details();
                return RecoveryOutcome::Failed {
                    code: code.into(),
                    message: message.into(),
                };
            }

            for attempt in 0..MAX_REBUILD_ATTEMPTS {
                if is_stopped() {
                    return RecoveryOutcome::Stopped;
                }
                if !can_attempt_rebuild() {
                    let (code, message) = failure_details();
                    return RecoveryOutcome::Failed {
                        code: code.into(),
                        message: message.into(),
                    };
                }
                if attempt > 0 {
                    let delay_ms = REBUILD_BACKOFF_MS
                        .get((attempt - 1) as usize)
                        .copied()
                        .unwrap_or(250);
                    if !wait_backoff(Duration::from_millis(delay_ms)) {
                        return RecoveryOutcome::Stopped;
                    }
                }
                if let Some(rebuilt) = create_and_verify() {
                    self.consecutive_rebuilds += 1;
                    self.consecutive_reenables = 0;
                    return RecoveryOutcome::Rebuilt(rebuilt);
                }
            }

            if is_stopped() {
                RecoveryOutcome::Stopped
            } else {
                let (code, message) = failure_details();
                RecoveryOutcome::Failed {
                    code: code.into(),
                    message: message.into(),
                }
            }
        }
    }

    pub(crate) unsafe fn is_tap_healthy(tap: CfMachPortRef) -> bool {
        !tap.is_null() && CFMachPortIsValid(tap) != 0 && CGEventTapIsEnabled(tap)
    }

    pub(crate) unsafe fn reenable_and_verify_tap(tap: CfMachPortRef) -> bool {
        if tap.is_null() || CFMachPortIsValid(tap) == 0 {
            return false;
        }
        CGEventTapEnable(tap, true);
        is_tap_healthy(tap)
    }

    pub(crate) fn listener_failure_details() -> (&'static str, &'static str) {
        openless_macos::permissions::event_tap_failure(
            openless_macos::permissions::check_accessibility(),
            openless_macos::permissions::input_monitoring(),
        )
    }

    struct MacHotkeyAdapter {
        shared: Arc<Shared>,
        stop: Arc<StopSignal>,
        thread: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>,
    }

    fn rebind_routes(
        shared: &Shared,
        binding: HotkeyBinding,
        keys: Sender<HotkeyEvent>,
        cancel: Sender<()>,
    ) -> Result<(), HotkeyInstallError> {
        let _route = shared.routing.lock();
        if shared.failed.load(Ordering::Acquire) {
            return Err(install_error(
                "event_tap_unavailable",
                "Physical shortcut listener stopped",
            ));
        }
        // Release the previous generation through its original FIFO.
        reset_shared_held_state(shared);
        *shared.shift_source.write() = None;
        *shared.skip_style_source.write() = None;
        *shared.enter_finish_source.write() = None;
        update_shared_binding(shared, binding);
        update_shared_modifier_shortcuts(shared, None, None, None);
        *shared.tx.lock() = keys;
        *shared.cancel_tx.lock() = cancel;
        Ok(())
    }

    impl HotkeyAdapter for MacHotkeyAdapter {
        fn check_after_resume(&self) {
            self.stop.request_probe();
        }

        fn kind(&self) -> HotkeyAdapterKind {
            HotkeyAdapterKind::MacEventTap
        }

        fn rebind(
            &self,
            binding: HotkeyBinding,
            keys: Sender<HotkeyEvent>,
            cancel: Sender<()>,
        ) -> Result<(), HotkeyInstallError> {
            rebind_routes(&self.shared, binding, keys, cancel)
        }

        fn update_modifier_shortcuts(
            &self,
            qa_trigger: Option<HotkeyTrigger>,
            selection_polish_trigger: Option<HotkeyTrigger>,
            translation_trigger: Option<HotkeyTrigger>,
        ) {
            update_shared_modifier_shortcuts(
                &self.shared,
                qa_trigger,
                selection_polish_trigger,
                translation_trigger,
            );
        }

        fn set_skip_auto_style_source(&self, source: super::SkipAutoStyleSource) {
            *self.shared.skip_style_source.write() = Some(source);
            self.shared.skip_style_gesture.lock().reset();
        }

        fn set_shift_translation_source(&self, source: super::ShiftTranslationSource) {
            *self.shared.shift_source.write() = Some(source);
            self.shared.shift_gesture.lock().reset();
            self.shared.skip_style_gesture.lock().reset();
        }

        fn set_enter_finish_source(&self, source: super::EnterFinishSource) {
            *self.shared.enter_finish_source.write() = Some(source);
            self.shared
                .enter_finish_captured
                .store(false, Ordering::SeqCst);
        }

        fn reset_held_state(&self) {
            reset_shared_held_state(&self.shared);
        }

        fn is_trigger_held(&self) -> bool {
            self.shared.trigger_held.load(Ordering::SeqCst)
        }

        fn set_recording_active(&self, active: bool) {
            set_shared_recording_active(&self.shared, active);
        }

        fn shutdown(&self) {
            reset_shared_held_state(&self.shared);
            self.stop.request_stop();
            if let Some(thread) = self.thread.lock().take() {
                // The native owner gate serializes teardown with a successor.
                // Never wait on the UI thread for an in-flight OS call.
                if thread.is_finished() {
                    let _ = thread.join();
                }
            }
        }
    }

    use crate::event_tap::*;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventTapIsEnabled(tap: CfMachPortRef) -> bool;
        fn CGEventGetType(event: CgEventRef) -> CgEventType;
        #[cfg(test)]
        fn CGEventCreate(source: CgEventSourceRef) -> CgEventRef;
        #[cfg(test)]
        fn CGEventSetType(event: CgEventRef, event_type: CgEventType);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFMachPortIsValid(port: CfMachPortRef) -> u8;
    }

    const SESSION_EVENT_TAP: CgEventTapLocation = 1;

    pub(crate) const KEY_DOWN: CgEventType = 10;
    pub(crate) const KEY_UP: CgEventType = 11;
    const FLAGS_CHANGED: CgEventType = 12;
    const SYSTEM_DEFINED: CgEventType = 14;
    pub(crate) const TAP_DISABLED_BY_TIMEOUT: CgEventType = 0xFFFF_FFFE;
    pub(crate) const TAP_DISABLED_BY_USER_INPUT: CgEventType = 0xFFFF_FFFF;

    pub(crate) const KEYBOARD_EVENT_AUTOREPEAT: CgEventField = 8;
    pub(crate) const KEYBOARD_EVENT_KEYCODE: CgEventField = 9;
    pub(crate) const SOURCE_PID_FIELD: CgEventField = 41;
    pub(crate) const SOURCE_STATE_ID_FIELD: CgEventField = 45;
    const SYSTEM_DEFINED_SUBTYPE_FIELD: CgEventField = 83;
    const SYSTEM_DEFINED_DATA1_FIELD: CgEventField = 149;

    const SOURCE_STATE_COMBINED_SESSION: i64 = 0;
    const SOURCE_STATE_HID_SYSTEM: i64 = 1;

    const FLAG_MASK_SHIFT: CgEventFlags = 0x0002_0000;
    const FLAG_MASK_CONTROL: CgEventFlags = 0x0004_0000;
    const FLAG_MASK_ALTERNATE: CgEventFlags = 0x0008_0000;
    const FLAG_MASK_COMMAND: CgEventFlags = 0x0010_0000;
    const FLAG_MASK_SECONDARY_FN: CgEventFlags = 0x0080_0000;
    const NON_FN_MODIFIER_MASK: CgEventFlags =
        FLAG_MASK_SHIFT | FLAG_MASK_CONTROL | FLAG_MASK_ALTERNATE | FLAG_MASK_COMMAND;

    const RETURN_KEYCODE: i64 = 36;
    const ESC_KEYCODE: i64 = 53;
    const FN_KEYCODE: i64 = 63;
    const NX_SUBTYPE_AUX_CONTROL_BUTTONS: i16 = 8;
    const NX_NUM_SCANNED_SPECIAL_KEYS: u16 = 24;
    const FN_TAP_MAX_DURATION: std::time::Duration = std::time::Duration::from_millis(350);

    pub(crate) fn is_hardware_event_source(source_pid: i64, source_state_id: i64) -> bool {
        source_pid == 0
            && matches!(
                source_state_id,
                SOURCE_STATE_COMBINED_SESSION | SOURCE_STATE_HID_SYSTEM
            )
    }

    pub(crate) unsafe fn is_hardware_event(event: CgEventRef) -> bool {
        !event.is_null()
            && is_hardware_event_source(
                CGEventGetIntegerValueField(event, SOURCE_PID_FIELD),
                CGEventGetIntegerValueField(event, SOURCE_STATE_ID_FIELD),
            )
    }

    struct ActiveTap {
        tap: CfMachPortRef,
        source: CfRunLoopSourceRef,
    }

    struct CallbackContext {
        shared: Arc<Shared>,
        active_tap: AtomicPtr<OpaqueCfMachPort>,
        healthy_event_seen: AtomicBool,
        rebuild_requested: AtomicBool,
        recovery: parking_lot::Mutex<TapRecoveryTracker>,
    }

    fn release_side_aware_modifiers() {
        crate::side_aware_combo::release_held_state();
    }

    fn release_held_inputs(shared: &Shared) {
        reset_shared_held_state(shared);
        crate::mouse_dictation::release();
        release_side_aware_modifiers();
    }

    fn set_shared_recording_active(shared: &Shared, active: bool) {
        shared.recording_active.store(active, Ordering::SeqCst);
        shared.enter_finish_captured.store(false, Ordering::SeqCst);
        shared.shift_gesture.lock().reset();
        shared.skip_style_gesture.lock().reset();
        if active {
            release_held_inputs(shared);
        } else {
            shared.recording_fn_held.store(false, Ordering::SeqCst);
            shared.recording_fn_combined.store(false, Ordering::SeqCst);
        }
    }

    fn interrupt_active_inputs(shared: &Shared) {
        openless_core::dictation_references::invalidate_input_monitor();
        crate::host_document::macos::record_learning_key(-1, 0, false);
        crate::capsule_style_menu::invalidate();
        release_held_inputs(shared);
    }

    fn handle_tap_disabled_with(
        ctx: &CallbackContext,
        reenable_and_verify: impl FnOnce(CfMachPortRef) -> bool,
        request_runloop_stop: impl FnOnce(),
    ) -> DisableAction {
        interrupt_active_inputs(&ctx.shared);
        let tap = ctx.active_tap.load(Ordering::SeqCst);
        let healthy_seen = ctx.healthy_event_seen.swap(false, Ordering::AcqRel);
        let action = ctx
            .recovery
            .lock()
            .on_callback_disabled(healthy_seen, || reenable_and_verify(tap));
        if action == DisableAction::NeedsRebuild {
            ctx.rebuild_requested.store(true, Ordering::SeqCst);
            request_runloop_stop();
        }
        action
    }

    fn notify_listener_failed(shared: &Shared, code: String, message: String) {
        let _route = shared.routing.lock();
        shared.failed.store(true, Ordering::Release);
        log::error!("[hotkey] CGEventTap 恢复失败，监听已停止 ({code}): {message}");
        send_or_log(
            &shared.tx.lock(),
            HotkeyEvent::ListenerFailed { code, message },
        );
    }

    unsafe fn attach_tap(
        runloop: CfRunLoopRef,
        mask: CgEventMask,
        context: *mut CallbackContext,
    ) -> Option<ActiveTap> {
        let tap = create_active_tap(
            SESSION_EVENT_TAP,
            mask,
            tap_callback,
            context as *mut c_void,
        );
        if tap.is_null() {
            return None;
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            CFMachPortInvalidate(tap);
            CFRelease(tap.cast());
            return None;
        }
        CFRunLoopAddSource(runloop, source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        if !is_tap_healthy(tap) {
            CFRunLoopRemoveSource(runloop, source, kCFRunLoopCommonModes);
            CFMachPortInvalidate(tap);
            CFRelease(source.cast());
            CFRelease(tap.cast());
            return None;
        }
        (*context).active_tap.store(tap, Ordering::SeqCst);
        Some(ActiveTap { tap, source })
    }

    unsafe fn detach_tap(
        runloop: CfRunLoopRef,
        context: *mut CallbackContext,
        active: ActiveTap,
    ) {
        (*context)
            .active_tap
            .store(std::ptr::null_mut(), Ordering::SeqCst);
        if CFMachPortIsValid(active.tap) != 0 {
            CGEventTapEnable(active.tap, false);
        }
        CFRunLoopRemoveSource(runloop, active.source, kCFRunLoopCommonModes);
        CFMachPortInvalidate(active.tap);
        CFRelease(active.source.cast());
        CFRelease(active.tap.cast());
    }

    fn run_listen_loop(
        shared: Arc<Shared>,
        stop: Arc<StopSignal>,
        status_tx: StartupTx,
    ) {
        // A timed-out startup may still be returning from CGEventTapCreate.
        // Serialize native ownership until that worker has detached its port.
        static OWNER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _owner = OWNER.lock();
        if stop.is_stopped() {
            return;
        }
        let mask: CgEventMask = (1u64 << FLAGS_CHANGED)
            | (1u64 << KEY_DOWN)
            | (1u64 << KEY_UP)
            | (1u64 << SYSTEM_DEFINED)
            | (1u64 << 1)
            | (1u64 << 2)
            | (1u64 << 3)
            | (1u64 << 4)
            | (1u64 << 6)
            | (1u64 << 7)
            | (1u64 << 22)
            | (1u64 << 25)
            | (1u64 << 26)
            | (1u64 << 27);
        let context = Box::into_raw(Box::new(CallbackContext {
            shared: Arc::clone(&shared),
            active_tap: AtomicPtr::new(std::ptr::null_mut()),
            healthy_event_seen: AtomicBool::new(false),
            rebuild_requested: AtomicBool::new(false),
            recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
        }));

        unsafe {
            let runloop = CFRunLoopGetCurrent();
            let Some(initial_tap) = attach_tap(runloop, mask, context) else {
                let _ = Box::from_raw(context);
                let (code, message) = listener_failure_details();
                log::warn!("[hotkey] active keyboard tap unavailable: {code}");
                let _ = status_tx.send(Err(install_error(code, message)));
                return;
            };
            let mut active = Some(initial_tap);
            let _activity_monitor = openless_core::dictation_references::InputMonitorLease::new();
            stop.set_runloop(Some(runloop));

            log::info!("[hotkey] CGEventTap 已启动");
            if status_tx.send(Ok(())).is_ok() {
                while !stop.is_stopped() {
                    CFRunLoopRunInMode(kCFRunLoopDefaultMode, HEALTH_CHECK_INTERVAL_SECS, false);
                    if stop.is_stopped() {
                        break;
                    }
                    if stop.take_probe() && !crate::shortcuts::listener_access_allowed() {
                        let (code, message) = listener_failure_details();
                        notify_listener_failed(&shared, code.into(), message.into());
                        break;
                    }
                    let healthy_seen = (*context)
                        .healthy_event_seen
                        .swap(false, Ordering::AcqRel);
                    let rebuild_requested = (*context)
                        .rebuild_requested
                        .swap(false, Ordering::SeqCst);
                    let outcome = (*context).recovery.lock().check_and_recover(
                        &mut active,
                        healthy_seen,
                        rebuild_requested,
                        || stop.is_stopped(),
                        |delay| stop.wait_backoff(delay),
                        |installed| is_tap_healthy(installed.tap),
                        |installed| reenable_and_verify_tap(installed.tap),
                        || interrupt_active_inputs(&shared),
                        |dead| detach_tap(runloop, context, dead),
                        || {
                            openless_macos::permissions::check_accessibility()
                                == openless_core::PermissionState::Granted
                        },
                        || attach_tap(runloop, mask, context),
                        listener_failure_details,
                    );
                    match outcome {
                        RecoveryOutcome::Healthy => {}
                        RecoveryOutcome::Reenabled => {
                            log::warn!(
                                "[hotkey] CGEventTap 检测到失活并已重新启用核验通过"
                            );
                        }
                        RecoveryOutcome::Rebuilt(rebuilt) => {
                            active = Some(rebuilt);
                            log::info!("[hotkey] CGEventTap 已重建并核验通过");
                        }
                        RecoveryOutcome::Stopped => break,
                        RecoveryOutcome::Failed { code, message } => {
                            notify_listener_failed(&shared, code, message);
                            break;
                        }
                    }
                }
            }

            stop.set_runloop(None);
            if let Some(installed) = active.take() {
                detach_tap(runloop, context, installed);
            }
            interrupt_active_inputs(&shared);
            let _ = Box::from_raw(context);
        }
    }

    extern "C" fn tap_callback(
        _proxy: *mut c_void,
        event_type: CgEventType,
        event: CgEventRef,
        user_info: *mut c_void,
    ) -> CgEventRef {
        if user_info.is_null() {
            return event;
        }
        let ctx = unsafe { &*(user_info as *const CallbackContext) };
        let _route = ctx.shared.routing.lock();

        match event_type {
            TAP_DISABLED_BY_TIMEOUT | TAP_DISABLED_BY_USER_INPUT => {
                let action = handle_tap_disabled_with(
                    ctx,
                    |tap| unsafe { reenable_and_verify_tap(tap) },
                    || unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) },
                );
                match action {
                    DisableAction::Reenabled => {
                        log::warn!(
                            "[hotkey] CGEventTap 收到禁用通知 ({event_type:#x})，已中断当前按键并重新启用"
                        );
                    }
                    DisableAction::NeedsRebuild => {
                        log::warn!(
                            "[hotkey] CGEventTap 收到禁用通知 ({event_type:#x})，重新启用核验未通过，准备重建"
                        );
                    }
                }
                return event;
            }
            _ if event.is_null() => return event,
            _ => {}
        }

        let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
        let flags = unsafe { CGEventGetFlags(event) };
        let hardware = unsafe { is_hardware_event(event) };
        if event_type == KEY_DOWN {
            crate::host_document::macos::record_learning_key(keycode, flags, hardware);
        }
        if !hardware {
            return event;
        }
        ctx.healthy_event_seen.store(true, Ordering::Relaxed);
        observe_shift_event(ctx, event_type, event);

        if matches!(event_type, KEY_DOWN | 1 | 3 | 6 | 7 | 25 | 27) {
            openless_core::dictation_references::note_input_activity();
        }
        let recording_active = ctx.shared.recording_active.load(Ordering::SeqCst);
        if recording_active {
            match event_type {
                FLAGS_CHANGED => handle_recording_flags_changed(ctx, keycode, flags),
                1 | 3 | 25 | KEY_DOWN if ctx.shared.recording_fn_held.load(Ordering::SeqCst) => {
                    ctx.shared
                        .recording_fn_combined
                        .store(true, Ordering::SeqCst);
                }
                SYSTEM_DEFINED
                    if ctx.shared.recording_fn_held.load(Ordering::SeqCst)
                        && system_defined_event_payload(event).is_some_and(|(subtype, data1)| {
                            is_auxiliary_function_key_event(subtype, data1)
                        }) =>
                {
                    ctx.shared
                        .recording_fn_combined
                        .store(true, Ordering::SeqCst);
                }
                _ => {}
            }
            return event;
        }

        if matches!(event_type, 25 | 26) {
            let button = unsafe { CGEventGetIntegerValueField(event, 3) };
            if matches!(button, 3 | 4)
                && crate::mouse_dictation::handle_button(
                    (button + 1) as u8,
                    event_type == 25,
                    [
                        FLAG_MASK_CONTROL,
                        FLAG_MASK_ALTERNATE,
                        FLAG_MASK_SHIFT,
                        FLAG_MASK_COMMAND,
                    ]
                    .map(|mask| flags & mask != 0),
                )
            {
                return std::ptr::null_mut();
            }
        }
        if matches!(event_type, 1 | 3 | 22 | 25) {
            note_pointer_companion(ctx);
        }
        if matches!(event_type, 6 | 7) {
            return event;
        }
        if matches!(event_type, KEY_DOWN | KEY_UP) {
            let key = match keycode {
                126 => Some(crate::capsule_style_menu::Key::ArrowUp),
                125 => Some(crate::capsule_style_menu::Key::ArrowDown),
                36 => Some(crate::capsule_style_menu::Key::Enter),
                53 => Some(crate::capsule_style_menu::Key::Escape),
                _ => None,
            };
            if let Some(key) = key {
                let fn_held = flags & FLAG_MASK_SECONDARY_FN != 0
                    && crate::side_aware_combo::platform::keycode_is_down(63);
                let modified = fn_held || (flags & NON_FN_MODIFIER_MASK) != 0;
                let repeat =
                    unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) } != 0;
                if crate::capsule_style_menu::key(key, event_type == KEY_DOWN, repeat, modified) {
                    return std::ptr::null_mut();
                }
            }
        }
        match event_type {
            FLAGS_CHANGED => {
                handle_flags_changed(ctx, keycode, flags);
            }
            KEY_DOWN => {
                if crate::side_aware_combo::platform::dispatch_keycode(keycode, false, flags, true)
                {
                    crate::side_aware_combo::handle_companion_key_down();
                    note_companion_key_down(ctx);
                    return std::ptr::null_mut();
                }
                let repeat =
                    unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) } != 0;
                if handle_enter_finish_key(ctx, keycode, flags, true, repeat) {
                    crate::side_aware_combo::handle_companion_key_down();
                    note_companion_key_down(ctx);
                    return std::ptr::null_mut();
                }
                handle_key_down(ctx, keycode);
                if keycode == ESC_KEYCODE && esc_exclusive() {
                    return std::ptr::null_mut();
                }
            }
            KEY_UP => {
                if crate::side_aware_combo::platform::dispatch_keycode(keycode, false, flags, false)
                {
                    return std::ptr::null_mut();
                }
                if handle_enter_finish_key(ctx, keycode, flags, false, false) {
                    return std::ptr::null_mut();
                }
            }
            SYSTEM_DEFINED => {
                handle_system_defined_event(ctx, || system_defined_event_payload(event));
            }
            _ => {}
        }
        event
    }

    pub(super) fn held_recording_key(shared: &Shared) -> Option<u16> {
        super::held_recording_trigger(shared).map(|trigger| trigger_to_keycode(trigger) as u16)
    }

    pub(super) fn skip_style_key(trigger: HotkeyTrigger) -> u16 {
        trigger_to_keycode(trigger) as u16
    }

    fn observe_shift_event(ctx: &CallbackContext, kind: CgEventType, event: CgEventRef) {
        if event.is_null() {
            return;
        }
        let flags = unsafe { CGEventGetFlags(event) };
        let field = if matches!(kind, 25 | 26) {
            3
        } else {
            KEYBOARD_EVENT_KEYCODE
        };
        let key = unsafe { CGEventGetIntegerValueField(event, field) };
        observe_shift_fields(ctx, kind, key, flags)
    }

    fn observe_shift_fields(
        ctx: &CallbackContext,
        kind: CgEventType,
        key: i64,
        flags: CgEventFlags,
    ) {
        let mut other_flags = flags
            & (FLAG_MASK_CONTROL
                | FLAG_MASK_ALTERNATE
                | FLAG_MASK_COMMAND
                | FLAG_MASK_SECONDARY_FN);
        let controller = match held_recording_key(&ctx.shared) {
            Some(59) => Some((FLAG_MASK_CONTROL, 0x1, 0x2000)),
            Some(62) => Some((FLAG_MASK_CONTROL, 0x2000, 0x1)),
            Some(58) => Some((FLAG_MASK_ALTERNATE, 0x20, 0x40)),
            Some(61) => Some((FLAG_MASK_ALTERNATE, 0x40, 0x20)),
            Some(55) => Some((FLAG_MASK_COMMAND, 0x8, 0x10)),
            Some(54) => Some((FLAG_MASK_COMMAND, 0x10, 0x8)),
            Some(63) => Some((FLAG_MASK_SECONDARY_FN, FLAG_MASK_SECONDARY_FN, 0)),
            _ => None,
        };
        if let Some((class, own, opposite)) = controller {
            if flags & own != 0 && flags & opposite == 0 {
                other_flags &= !class;
            }
        }
        let other = other_flags != 0;
        let (key, shift, down) = match kind {
            KEY_DOWN | KEY_UP => (key as u16, false, kind == KEY_DOWN),
            FLAGS_CHANGED => {
                if key == 57 {
                    ctx.shared.shift_gesture.lock().invalidate();
                    ctx.shared.skip_style_gesture.lock().invalidate();
                    return;
                }
                let shift = matches!(key, 56 | 60);
                let mask = match key {
                    56 => 0x2,
                    60 => 0x4,
                    59 => 0x1,
                    62 => 0x2000,
                    58 => 0x20,
                    61 => 0x40,
                    55 => 0x8,
                    54 => 0x10,
                    63 => FLAG_MASK_SECONDARY_FN,
                    _ => return,
                };
                let down = flags & mask != 0;
                (key as u16, shift, down)
            }
            1 | 2 | 3 | 4 | 25 | 26 => (
                500 + match kind {
                    1 | 2 => 0,
                    3 | 4 => 1,
                    _ => key as u16,
                },
                false,
                matches!(kind, 1 | 3 | 25),
            ),
            22 | 27 | SYSTEM_DEFINED => {
                ctx.shared.shift_gesture.lock().invalidate();
                ctx.shared.skip_style_gesture.lock().invalidate();
                return;
            }
            _ => return,
        };
        super::observe_shift(&ctx.shared, key, shift, down, other);
        let target =
            super::skip_style_context(&ctx.shared).map(|(_, trigger)| skip_style_key(trigger));
        let mut style_other = flags
            & (FLAG_MASK_SHIFT
                | FLAG_MASK_CONTROL
                | FLAG_MASK_ALTERNATE
                | FLAG_MASK_COMMAND
                | FLAG_MASK_SECONDARY_FN);
        for allowed in [target, held_recording_key(&ctx.shared)]
            .into_iter()
            .flatten()
        {
            let (class, own, opposite) = match allowed {
                56 => (FLAG_MASK_SHIFT, 0x2, 0x4),
                60 => (FLAG_MASK_SHIFT, 0x4, 0x2),
                59 => (FLAG_MASK_CONTROL, 0x1, 0x2000),
                62 => (FLAG_MASK_CONTROL, 0x2000, 0x1),
                58 => (FLAG_MASK_ALTERNATE, 0x20, 0x40),
                61 => (FLAG_MASK_ALTERNATE, 0x40, 0x20),
                55 => (FLAG_MASK_COMMAND, 0x8, 0x10),
                54 => (FLAG_MASK_COMMAND, 0x10, 0x8),
                63 => (FLAG_MASK_SECONDARY_FN, FLAG_MASK_SECONDARY_FN, 0),
                _ => continue,
            };
            if flags & opposite == 0 && (flags & own != 0 || !down) {
                style_other &= !class;
            }
        }
        super::observe_skip_style(&ctx.shared, key, down, style_other != 0);
    }

    fn handle_recording_flags_changed(ctx: &CallbackContext, keycode: i64, flags: CgEventFlags) {
        let other_modifiers = (flags & NON_FN_MODIFIER_MASK) != 0;
        if keycode != FN_KEYCODE {
            if other_modifiers && ctx.shared.recording_fn_held.load(Ordering::SeqCst) {
                ctx.shared
                    .recording_fn_combined
                    .store(true, Ordering::SeqCst);
            }
            return;
        }

        let fn_active = (flags & FLAG_MASK_SECONDARY_FN) != 0;
        let fn_was_held = ctx.shared.recording_fn_held.load(Ordering::SeqCst);
        if fn_active && !fn_was_held {
            if other_modifiers {
                return;
            }
            ctx.shared
                .recording_fn_combined
                .store(false, Ordering::SeqCst);
            ctx.shared.recording_fn_held.store(true, Ordering::SeqCst);
            log::debug!("[hotkey] 录制态检测到物理 Fn↓ (keycode=63)，等待松开确认单独按下");
        } else if !fn_active && fn_was_held {
            ctx.shared.recording_fn_held.store(false, Ordering::SeqCst);
            let combined = ctx
                .shared
                .recording_fn_combined
                .swap(false, Ordering::SeqCst)
                || other_modifiers;
            if !combined {
                log::info!("[hotkey] 录制态物理 Fn 单独按下完成 → 上报 FnRecordingPressed");
                send_or_log(&ctx.shared.tx.lock(), HotkeyEvent::FnRecordingPressed);
            } else {
                log::debug!("[hotkey] 录制态 Fn 与其他键组合，忽略 FnRecordingPressed");
            }
        }
    }

    fn handle_flags_changed(ctx: &CallbackContext, keycode: i64, flags: CgEventFlags) {
        if ctx.shared.recording_active.load(Ordering::SeqCst) {
            handle_recording_flags_changed(ctx, keycode, flags);
            return;
        }

        if keycode == FN_KEYCODE && (flags & FLAG_MASK_SECONDARY_FN) != 0 {
            crate::side_aware_combo::handle_companion_key_down();
        }
        crate::side_aware_combo::platform::dispatch_keycode(keycode, true, flags, false);
        handle_optional_modifier_trigger(
            ctx,
            keycode,
            flags,
            *ctx.shared.qa_trigger.read(),
            &ctx.shared.qa_trigger_held,
            HotkeyEvent::QaShortcutPressed,
            None,
        );
        handle_optional_modifier_trigger(
            ctx,
            keycode,
            flags,
            *ctx.shared.selection_polish_trigger.read(),
            &ctx.shared.selection_polish_trigger_held,
            HotkeyEvent::SelectionPolishShortcutPressed,
            Some(HotkeyEvent::SelectionPolishShortcutReleased),
        );
        handle_optional_modifier_trigger(
            ctx,
            keycode,
            flags,
            *ctx.shared.translation_trigger.read(),
            &ctx.shared.translation_trigger_held,
            HotkeyEvent::TranslationModifierPressed,
            None,
        );

        handle_dictation_trigger_flags_changed(ctx, keycode, flags, std::time::Instant::now());
    }

    fn fn_uses_tap_only_semantics(trigger: HotkeyTrigger, mode: HotkeyMode) -> bool {
        trigger == HotkeyTrigger::Fn && matches!(mode, HotkeyMode::Auto | HotkeyMode::Toggle)
    }

    fn is_single_modifier_trigger(trigger: HotkeyTrigger) -> bool {
        !matches!(
            trigger,
            HotkeyTrigger::Custom | HotkeyTrigger::MediaPlayPause
        )
    }

    fn trigger_modifier_masks(
        trigger: HotkeyTrigger,
    ) -> Option<(CgEventFlags, CgEventFlags, CgEventFlags)> {
        match trigger {
            HotkeyTrigger::LeftControl => Some((FLAG_MASK_CONTROL, 0x1, 0x2000)),
            HotkeyTrigger::RightControl => Some((FLAG_MASK_CONTROL, 0x2000, 0x1)),
            HotkeyTrigger::LeftOption => Some((FLAG_MASK_ALTERNATE, 0x20, 0x40)),
            HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => {
                Some((FLAG_MASK_ALTERNATE, 0x40, 0x20))
            }
            HotkeyTrigger::LeftCommand => Some((FLAG_MASK_COMMAND, 0x8, 0x10)),
            HotkeyTrigger::RightCommand => Some((FLAG_MASK_COMMAND, 0x10, 0x8)),
            HotkeyTrigger::LeftShift => Some((FLAG_MASK_SHIFT, 0x2, 0x4)),
            HotkeyTrigger::RightShift => Some((FLAG_MASK_SHIFT, 0x4, 0x2)),
            _ => None,
        }
    }

    fn trigger_modifier_active(trigger: HotkeyTrigger, flags: CgEventFlags) -> bool {
        match trigger_modifier_masks(trigger) {
            Some((class, own, opposite)) => {
                (flags & class) != 0 && ((flags & (own | opposite)) == 0 || (flags & own) != 0)
            }
            None => (flags & trigger_to_flag_mask(trigger)) != 0,
        }
    }

    fn toggle_other_modifier_active(
        trigger: HotkeyTrigger,
        keycode: i64,
        flags: CgEventFlags,
    ) -> bool {
        let Some((class, _, opposite)) = trigger_modifier_masks(trigger) else {
            return false;
        };
        (flags & (NON_FN_MODIFIER_MASK & !class)) != 0
            || (flags & opposite) != 0
            || (keycode == FN_KEYCODE && (flags & FLAG_MASK_SECONDARY_FN) != 0)
    }

    fn should_abort_trigger_on_pointer(ctx: &CallbackContext) -> bool {
        let binding = ctx.shared.binding.read();
        is_single_modifier_trigger(binding.trigger)
            && (binding.mode == HotkeyMode::Toggle
                || fn_uses_tap_only_semantics(binding.trigger, binding.mode))
    }

    fn note_pointer_companion(ctx: &CallbackContext) {
        crate::side_aware_combo::handle_companion_key_down();
        if should_abort_trigger_on_pointer(ctx) {
            note_companion_key_down(ctx);
        }
    }

    fn handle_dictation_trigger_flags_changed(
        ctx: &CallbackContext,
        keycode: i64,
        flags: CgEventFlags,
        now: std::time::Instant,
    ) {
        let (trigger, mode) = {
            let binding = ctx.shared.binding.read();
            (binding.trigger, binding.mode)
        };
        if trigger == HotkeyTrigger::Custom {
            return;
        }
        let tap_only_fn = fn_uses_tap_only_semantics(trigger, mode);
        if keycode != trigger_to_keycode(trigger) {
            if ctx.shared.trigger_held.load(Ordering::SeqCst)
                && ((tap_only_fn && (flags & NON_FN_MODIFIER_MASK) != 0)
                    || (mode == HotkeyMode::Toggle
                        && toggle_other_modifier_active(trigger, keycode, flags)))
            {
                note_companion_key_down(ctx);
            }
            return;
        }

        let is_active = trigger_modifier_active(trigger, flags);
        let tx = ctx.shared.tx.lock();
        let was_held = ctx.shared.trigger_held.load(Ordering::SeqCst);

        if is_active && !was_held {
            if (trigger == HotkeyTrigger::Fn && (flags & NON_FN_MODIFIER_MASK) != 0)
                || (mode == HotkeyMode::Toggle
                    && toggle_other_modifier_active(trigger, keycode, flags))
            {
                return;
            }
            ctx.shared.trigger_held.store(true, Ordering::SeqCst);
            let press_id = super::next_press_id();
            ctx.shared
                .trigger_press_id
                .store(press_id, Ordering::SeqCst);
            ctx.shared.trigger_companion_seen.store(0, Ordering::SeqCst);
            if tap_only_fn {
                ctx.shared.trigger_dispatched.store(false, Ordering::SeqCst);
                *ctx.shared.fn_pressed_at.lock() = Some(now);
                log::debug!("[hotkey] Fn↓ 等待松开后判定短按 / 功能层操作");
            } else {
                ctx.shared.trigger_dispatched.store(true, Ordering::SeqCst);
                send_or_log(&tx, HotkeyEvent::Pressed { at: now, press_id });
            }
            return;
        }

        if !is_active && was_held {
            ctx.shared.trigger_held.store(false, Ordering::SeqCst);
            let press_id = ctx.shared.trigger_press_id.swap(0, Ordering::SeqCst);
            let dispatched = ctx.shared.trigger_dispatched.swap(false, Ordering::SeqCst);
            if !tap_only_fn || dispatched {
                ctx.shared.fn_pressed_at.lock().take();
                if dispatched && press_id != 0 {
                    send_or_log(
                        &tx,
                        HotkeyEvent::Released {
                            at: now,
                            press_id,
                            combined: ctx.shared.trigger_companion_seen.load(Ordering::SeqCst)
                                == press_id,
                        },
                    );
                }
                return;
            }

            let pressed_at = ctx.shared.fn_pressed_at.lock().take();
            let companion_seen = press_id != 0
                && ctx.shared.trigger_companion_seen.load(Ordering::SeqCst) == press_id;
            let held_for = pressed_at.map(|at| now.saturating_duration_since(at));
            if !companion_seen && held_for.is_some_and(|duration| duration < FN_TAP_MAX_DURATION) {
                let pressed_at = pressed_at.expect("checked above");
                log::info!(
                    "[hotkey] Fn tap press_id={} held_ms={}",
                    press_id,
                    held_for.expect("checked above").as_millis()
                );
                send_or_log(
                    &tx,
                    HotkeyEvent::Pressed {
                        at: pressed_at,
                        press_id,
                    },
                );
                send_or_log(
                    &tx,
                    HotkeyEvent::Released {
                        at: now,
                        press_id,
                        combined: ctx.shared.trigger_companion_seen.load(Ordering::SeqCst)
                            == press_id,
                    },
                );
            } else {
                log::info!(
                    "[hotkey] Fn 操作未触发听写（held_ms={}, companion_seen={companion_seen}）",
                    held_for.map(|duration| duration.as_millis()).unwrap_or(0)
                );
            }
        } else if !is_active && trigger == HotkeyTrigger::Fn {
            ctx.shared.fn_pressed_at.lock().take();
        }
    }

    fn handle_optional_modifier_trigger(
        ctx: &CallbackContext,
        keycode: i64,
        flags: CgEventFlags,
        trigger: Option<HotkeyTrigger>,
        held: &std::sync::atomic::AtomicBool,
        press_event: HotkeyEvent,
        release_event: Option<HotkeyEvent>,
    ) {
        let Some(trigger) = trigger else {
            return;
        };
        if trigger == HotkeyTrigger::Custom || keycode != trigger_to_keycode(trigger) {
            return;
        }
        let active = trigger_modifier_active(trigger, flags);
        let tx = ctx.shared.tx.lock();
        let was_held = held.load(Ordering::SeqCst);
        if active && !was_held {
            if trigger == HotkeyTrigger::Fn && (flags & NON_FN_MODIFIER_MASK) != 0 {
                return;
            }
            held.store(true, Ordering::SeqCst);
            send_or_log(&tx, press_event);
        } else if !active && was_held {
            held.store(false, Ordering::SeqCst);
            if let Some(release_event) = release_event {
                send_or_log(&tx, release_event);
            }
        }
    }

    fn handle_enter_finish_key(
        ctx: &CallbackContext,
        keycode: i64,
        flags: CgEventFlags,
        pressed: bool,
        repeat: bool,
    ) -> bool {
        if keycode != RETURN_KEYCODE {
            return false;
        }
        if !pressed {
            return ctx
                .shared
                .enter_finish_captured
                .swap(false, Ordering::AcqRel);
        }
        if ctx.shared.enter_finish_captured.load(Ordering::Acquire) {
            return true;
        }
        if repeat {
            return false;
        }
        // Only plain unmodified Return may finish Toggle-mode recording.
        // Preserve Shift/Ctrl/Opt/Cmd/Fn+Return and held-trigger combinations.
        let modified = (flags & (NON_FN_MODIFIER_MASK | FLAG_MASK_SECONDARY_FN)) != 0
            || ctx.shared.trigger_held.load(Ordering::SeqCst);
        if modified {
            return false;
        }
        let session_id = ctx
            .shared
            .enter_finish_source
            .read()
            .as_ref()
            .and_then(|source| source());
        let Some(session_id) = session_id else {
            return false;
        };
        ctx.shared
            .enter_finish_captured
            .store(true, Ordering::Release);
        send_or_log(
            &ctx.shared.tx.lock(),
            HotkeyEvent::RecordingEnterFinish(session_id),
        );
        true
    }

    fn handle_key_down(ctx: &CallbackContext, keycode: i64) {
        crate::side_aware_combo::handle_companion_key_down();
        if keycode == ESC_KEYCODE {
            note_companion_key_down(ctx);
            send_cancel_or_log(&ctx.shared.cancel_tx.lock());
            return;
        }
        note_companion_key_down(ctx);
    }

    fn handle_system_defined_event(
        ctx: &CallbackContext,
        payload: impl FnOnce() -> Option<(i16, isize)>,
    ) {
        if !ctx.shared.trigger_held.load(Ordering::SeqCst)
            || ctx.shared.binding.read().trigger != HotkeyTrigger::Fn
        {
            return;
        }
        if let Some((subtype, data1)) = payload() {
            note_fn_function_layer_event(ctx, subtype, data1);
        }
    }

    fn system_defined_event_payload(event: CgEventRef) -> Option<(i16, isize)> {
        if event.is_null() {
            return None;
        }
        if unsafe { CGEventGetType(event) } != SYSTEM_DEFINED {
            return None;
        }
        let subtype =
            unsafe { CGEventGetIntegerValueField(event, SYSTEM_DEFINED_SUBTYPE_FIELD) } as i16;
        let data1 =
            unsafe { CGEventGetIntegerValueField(event, SYSTEM_DEFINED_DATA1_FIELD) } as isize;
        Some((subtype, data1))
    }

    fn is_auxiliary_function_key_event(subtype: i16, data1: isize) -> bool {
        if subtype != NX_SUBTYPE_AUX_CONTROL_BUTTONS {
            return false;
        }
        let key_type = ((data1 as u64 >> 16) & 0xffff) as u16;
        key_type < NX_NUM_SCANNED_SPECIAL_KEYS
    }

    fn note_fn_function_layer_event(ctx: &CallbackContext, subtype: i16, data1: isize) {
        if is_auxiliary_function_key_event(subtype, data1)
            && ctx.shared.binding.read().trigger == HotkeyTrigger::Fn
        {
            note_companion_key_down(ctx);
        }
    }

    fn note_companion_key_down(ctx: &CallbackContext) {
        if !ctx.shared.trigger_held.load(Ordering::SeqCst) {
            return;
        }
        let press_id = ctx.shared.trigger_press_id.load(Ordering::SeqCst);
        if press_id == 0
            || ctx.shared.trigger_companion_seen.load(Ordering::SeqCst) == press_id
        {
            return;
        }
        let tx = ctx.shared.tx.lock();
        if !ctx.shared.trigger_held.load(Ordering::SeqCst)
            || ctx.shared.trigger_press_id.load(Ordering::SeqCst) != press_id
            || ctx
                .shared
                .trigger_companion_seen
                .compare_exchange(0, press_id, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return;
        }
        let deferred_fn = {
            let binding = ctx.shared.binding.read();
            fn_uses_tap_only_semantics(binding.trigger, binding.mode)
        };
        if deferred_fn {
            log::info!("[hotkey] Fn 功能层组合按下 —— 本次短按候选作废");
            return;
        }
        log::info!("[hotkey] 触发键与其他键组合按下 —— 撤销本次触发");
        send_combo_abort_or_log(&tx, press_id, Instant::now());
    }

    fn trigger_to_keycode(trigger: HotkeyTrigger) -> i64 {
        match trigger {
            HotkeyTrigger::LeftControl => 59,
            HotkeyTrigger::RightControl => 62,
            HotkeyTrigger::LeftOption => 58,
            HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => 61,
            HotkeyTrigger::RightCommand => 54,
            HotkeyTrigger::LeftCommand => 55,
            HotkeyTrigger::LeftShift => 56,
            HotkeyTrigger::RightShift => 60,
            HotkeyTrigger::Fn => 63,
            HotkeyTrigger::MediaPlayPause => 0,
            HotkeyTrigger::Custom => unreachable!("custom combo hotkeys use ComboHotkeyMonitor"),
        }
    }

    fn trigger_to_flag_mask(trigger: HotkeyTrigger) -> CgEventFlags {
        match trigger {
            HotkeyTrigger::LeftControl | HotkeyTrigger::RightControl => FLAG_MASK_CONTROL,
            HotkeyTrigger::LeftCommand | HotkeyTrigger::RightCommand => FLAG_MASK_COMMAND,
            HotkeyTrigger::LeftShift | HotkeyTrigger::RightShift => FLAG_MASK_SHIFT,
            HotkeyTrigger::LeftOption | HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => {
                FLAG_MASK_ALTERNATE
            }
            HotkeyTrigger::Fn => FLAG_MASK_SECONDARY_FN,
            HotkeyTrigger::MediaPlayPause => 0,
            HotkeyTrigger::Custom => unreachable!("custom combo hotkeys use ComboHotkeyMonitor"),
        }
    }

    #[cfg(test)]
    pub(crate) mod tests {
        use super::*;
        use parking_lot::RwLock;
        use std::sync::atomic::{AtomicBool, AtomicU64};
        use std::sync::mpsc;

        fn shared(trigger: HotkeyTrigger) -> Arc<Shared> {
            let (tx, _rx) = mpsc::channel();
            Arc::new(Shared {
                binding: RwLock::new(HotkeyBinding {
                    trigger,
                    mode: crate::types::HotkeyMode::Toggle,
                    keys: None,
                }),
                trigger_held: AtomicBool::new(false),
                trigger_dispatched: AtomicBool::new(false),
                trigger_press_id: AtomicU64::new(0),
                trigger_companion_seen: AtomicU64::new(0),
                fn_pressed_at: parking_lot::Mutex::new(None),
                qa_trigger: RwLock::new(None),
                qa_trigger_held: AtomicBool::new(false),
                selection_polish_trigger: RwLock::new(None),
                selection_polish_trigger_held: AtomicBool::new(false),
                translation_trigger: RwLock::new(None),
                translation_trigger_held: AtomicBool::new(false),
                skip_style_source: RwLock::new(None),
                skip_style_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                shift_source: RwLock::new(None),
                shift_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                enter_finish_source: RwLock::new(None),
                enter_finish_captured: AtomicBool::new(false),
                recording_active: AtomicBool::new(false),
                recording_fn_held: AtomicBool::new(false),
                recording_fn_combined: AtomicBool::new(false),
                routing: parking_lot::Mutex::new(()),
                failed: AtomicBool::new(false),
                cancel_tx: parking_lot::Mutex::new(mpsc::channel().0),
                tx: parking_lot::Mutex::new(tx),
            })
        }

        #[test]
        fn skip_auto_style_mac_passes_both_edges_and_late_releases() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 3,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || {
                Some((context, HotkeyTrigger::LeftCommand))
            }));
            let (ctx, rx) = callback_context(shared.clone());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(
                matches!(rx.try_recv().unwrap(), HotkeyEvent::SkipAutoStyleTapped(c) if c.session_id == context.session_id)
            );
            for companion in [8, 54, 500] {
                pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
                let kind = if companion == 54 {
                    FLAGS_CHANGED
                } else if companion == 500 {
                    1
                } else {
                    KEY_DOWN
                };
                pass_event(&ctx, kind, companion, FLAG_MASK_COMMAND | 0x18);
                pass_event(
                    &ctx,
                    if kind == KEY_DOWN {
                        KEY_UP
                    } else if kind == 1 {
                        2
                    } else {
                        FLAGS_CHANGED
                    },
                    companion,
                    FLAG_MASK_COMMAND | 0x8,
                );
                pass_event(&ctx, FLAGS_CHANGED, 55, 0);
                assert!(rx.try_recv().is_err());
            }
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            *shared.skip_style_source.write() = None;
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(rx.try_recv().is_err());
            *shared.skip_style_source.write() = Some(Arc::new(move || {
                Some((context, HotkeyTrigger::LeftCommand))
            }));
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            let next = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                ..context
            };
            *shared.skip_style_source.write() =
                Some(Arc::new(move || Some((next, HotkeyTrigger::LeftCommand))));
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            shared.recording_active.store(true, Ordering::SeqCst);
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            shared.recording_active.store(false, Ordering::SeqCst);
            assert!(rx.try_recv().is_err());
        }

        fn pass_event(ctx: &CallbackContext, kind: CgEventType, key: u16, flags: CgEventFlags) {
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), key, kind != KEY_UP);
                assert!(!event.is_null());
                CGEventSetFlags(event, flags);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, 0);
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    kind,
                    event,
                    ctx as *const _ as *mut c_void,
                );
                assert_eq!(returned, event, "event kind={kind}, key={key} must pass");
                CFRelease(event as *const c_void);
            }
        }

        #[test]
        fn style_menu_real_callback_preserves_key_pairs_across_open_close_and_cancel() {
            use crate::capsule_style_menu::{self as menu, Event, Focus};
            let _guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let session = openless_core::SessionId::new();
            let live = Arc::new(parking_lot::Mutex::new(Some(menu::Context {
                session_id: session,
                style_epoch: 1,
                mutable: false,
                skip_auto: true,
                picker_enabled: true,
                keyboard_available: true,
                focus: Some(Focus(3, 1)),
                blocked_keys: [false; 4],
            })));
            let source = live.clone();
            let (send, receive) = mpsc::channel();
            menu::configure_fenced(
                Arc::new(move || source.lock().clone()),
                Arc::new(move |event| send.send(event).is_ok()),
                Arc::new(|| 1),
            );
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: session,
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || {
                Some((context, HotkeyTrigger::LeftCommand))
            }));
            let (ctx, rx) = callback_context(shared);
            assert!(menu::pending("capsule").is_none());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(matches!(
                rx.try_recv().unwrap(),
                HotkeyEvent::SkipAutoStyleTapped(_)
            ));
            assert!(rx.try_recv().is_err());
            let request = menu::hotkey_toggled(
                &openless_core::DictationStyleTarget {
                    session_id: session,
                    selection: openless_core::DictationStyleSelection::SkipAuto,
                    skip_auto_style: true,
                    mutable: false,
                    style_pack_id: None,
                    style_pack_name: None,
                    polish_style_pack_id: None,
                    available_styles: vec![],
                },
                1,
            )
            .unwrap();
            assert!(menu::reservation("capsule", session, Some(&request.request_id)).is_err());
            assert!(!menu_callback(&ctx, 126, true, 0, false));
            live.lock().as_mut().unwrap().mutable = true;
            let owner = menu::reservation("capsule", session, Some(&request.request_id)).unwrap();
            menu::commit(owner.clone(), Some(&request.request_id)).unwrap();
            assert!(!menu_callback(&ctx, 126, true, 0, true));
            assert!(!menu_callback(&ctx, 126, false, 0, false));
            assert!(menu_callback(&ctx, 126, true, 0, false));
            assert!(matches!(receive.try_recv().unwrap(), Event::Key(key)
                if key.menu_id == owner.menu_id && key.key == menu::Key::ArrowUp));
            assert!(menu::close("capsule", session, &owner.menu_id));
            assert!(
                matches!(receive.try_recv().unwrap(), Event::Closed(closed) if closed.menu_id == owner.menu_id)
            );
            assert!(
                menu_callback(&ctx, 126, false, 0, false),
                "close drains captured release"
            );
            assert!(!menu_callback(&ctx, 36, true, 0, false));
            assert!(!menu_callback(&ctx, 36, false, 0, false));
            let replacement = menu::reservation("capsule", session, None).unwrap();
            menu::commit(replacement.clone(), None).unwrap();
            assert!(!menu_callback(
                &ctx,
                125,
                true,
                FLAG_MASK_COMMAND | 0x8,
                false
            ));
            assert!(!menu_callback(
                &ctx,
                125,
                false,
                FLAG_MASK_COMMAND | 0x8,
                false
            ));
            assert!(
                receive.try_recv().is_err(),
                "modified keys stay with the foreground target"
            );
            assert!(menu_callback(&ctx, 125, true, 0, false));
            assert!(matches!(receive.try_recv().unwrap(), Event::Key(_)));
            *live.lock() = None;
            menu::refresh();
            assert!(matches!(receive.try_recv().unwrap(), Event::Closed(_)));
            assert!(
                menu_callback(&ctx, 125, false, 0, false),
                "cancel drains captured release"
            );
            assert!(!menu_callback(&ctx, 36, true, 0, false));
            assert!(!menu_callback(&ctx, 36, false, 0, false));
            assert!(receive.try_recv().is_err());
            menu::invalidate();
            menu::configure_fenced(Arc::new(|| None), Arc::new(|_| false), Arc::new(|| 1));
        }

        fn menu_callback(
            ctx: &CallbackContext,
            key: u16,
            down: bool,
            flags: CgEventFlags,
            repeat: bool,
        ) -> bool {
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), key, down);
                assert!(!event.is_null());
                CGEventSetFlags(event, flags);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, 0);
                CGEventSetIntegerValueField(event, 8, i64::from(repeat));
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    if down { KEY_DOWN } else { KEY_UP },
                    event,
                    ctx as *const _ as *mut c_void,
                );
                assert!(returned.is_null() || returned == event);
                CFRelease(event as *const c_void);
                returned.is_null()
            }
        }

        #[test]
        fn mac_shift_requires_release_and_rejects_native_mouse_and_key_combinations() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.shift_source.write() = Some(Arc::new(move || Some(context)));
            let (ctx, rx) = callback_context(shared);
            for (key, bit) in [(56, 2), (60, 4)] {
                observe_shift_fields(&ctx, FLAGS_CHANGED, key, FLAG_MASK_SHIFT | bit);
                assert!(rx.try_recv().is_err());
                observe_shift_fields(&ctx, FLAGS_CHANGED, key, 0);
                assert_eq!(
                    rx.try_recv().unwrap(),
                    HotkeyEvent::TranslationShiftTapped(context)
                );
            }
            observe_shift_fields(&ctx, FLAGS_CHANGED, 59, FLAG_MASK_CONTROL | 1);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 62, FLAG_MASK_CONTROL | 1 | 0x2000);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 62, FLAG_MASK_CONTROL | 1);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 59, 0);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 56, FLAG_MASK_SHIFT | 2);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 56, 0);
            assert_eq!(
                rx.try_recv().unwrap(),
                HotkeyEvent::TranslationShiftTapped(context)
            );
            for (kind, key) in [(KEY_DOWN, 0), (1, 0), (22, 0), (SYSTEM_DEFINED, 0)] {
                observe_shift_fields(&ctx, FLAGS_CHANGED, 56, FLAG_MASK_SHIFT | 2);
                observe_shift_fields(&ctx, kind, key, FLAG_MASK_SHIFT | 2);
                observe_shift_fields(&ctx, KEY_UP, key, FLAG_MASK_SHIFT | 2);
                if kind == 1 {
                    observe_shift_fields(&ctx, 2, key, FLAG_MASK_SHIFT | 2);
                }
                observe_shift_fields(&ctx, FLAGS_CHANGED, 56, 0);
                assert!(rx.try_recv().is_err());
            }
        }

        #[tokio::test]
        async fn mac_held_recording_fn_allows_both_shift_toggles_before_recording_release() {
            crate::filesystem::install();
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.lock().await;
            use openless_core::testing::{
                FixtureDictationEngine, FixtureEngineAction, RecordingHostActions,
            };
            use openless_core::{
                BackendConfig, BackendDependencies, CliDispatchOutcome, DictationHotkeyEdge,
                DictationStartOptions, OpenLessBackend,
            };
            let directory = tempfile::tempdir().unwrap();
            let engine = FixtureDictationEngine::successful("spoken", "polished");
            let mut dependencies = BackendDependencies::unsupported();
            dependencies.dictation_engine = Arc::new(engine.clone());
            dependencies.host_actions = Arc::new(RecordingHostActions::default());
            dependencies.credential_store =
                Arc::new(openless_core::InMemoryCredentialStore::default());
            let backend = Arc::new(
                OpenLessBackend::new(
                    BackendConfig {
                        data_dir: directory.path().into(),
                        ..Default::default()
                    },
                    dependencies,
                )
                .unwrap(),
            );
            let mut prefs = backend.get_preferences();
            prefs.hotkey.mode = crate::types::HotkeyMode::Hold;
            prefs.dictation_hotkey = crate::types::ShortcutBinding {
                primary: "Fn".into(),
                modifiers: vec![],
            };
            prefs.translation_target_language = "English".into();
            prefs.working_languages = vec!["简体中文".into()];
            backend
                .update_settings(
                    prefs,
                    openless_core::SettingsUpdateOptions::SETTINGS_DOCUMENT,
                    &openless_core::NoopSettingsRuntime,
                )
                .unwrap();
            backend.start().await.unwrap();

            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = crate::types::HotkeyMode::Hold;
            let source_backend = backend.clone();
            *shared.shift_source.write() = Some(Arc::new(move || {
                let snapshot = source_backend.snapshot();
                Some(super::super::ShiftTranslationContext {
                    session_id: snapshot.dictation.session_id?,
                    preferences_revision: snapshot.preferences_revision,
                    tap_count: 1,
                    held_recording_key: None,
                })
            }));
            let (ctx, rx) = callback_context(shared);
            let now = std::time::Instant::now();
            observe_shift_fields(&ctx, FLAGS_CHANGED, 63, FLAG_MASK_SECONDARY_FN);
            handle_dictation_trigger_flags_changed(&ctx, 63, FLAG_MASK_SECONDARY_FN, now);
            let press_id = match rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                event => panic!("recording did not start: {event:?}"),
            };
            let started = backend
                .dispatch_dictation_hotkey_edge_with_options(
                    DictationHotkeyEdge::Pressed { at: now, press_id },
                    DictationStartOptions {
                        insert_text: false,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            let id = match started {
                CliDispatchOutcome::DictationStarted(id) => id,
                other => panic!("unexpected native press outcome: {other:?}"),
            };
            for (key, bit, effective) in [(56, 2, true), (60, 4, false)] {
                observe_shift_fields(
                    &ctx,
                    FLAGS_CHANGED,
                    key,
                    FLAG_MASK_SECONDARY_FN | FLAG_MASK_SHIFT | bit,
                );
                assert!(rx.try_recv().is_err(), "translation fired on key down");
                observe_shift_fields(&ctx, FLAGS_CHANGED, key, FLAG_MASK_SECONDARY_FN);
                let owned = match rx.try_recv().unwrap() {
                    HotkeyEvent::TranslationShiftTapped(value) => value,
                    event => panic!("unexpected shift outcome: {event:?}"),
                };
                assert_eq!(owned.session_id, id);
                backend
                    .toggle_dictation_translation_for_session(owned.session_id)
                    .unwrap();
                let capture = backend.snapshot().dictation;
                assert_eq!(capture.session_id, Some(id));
                assert_eq!(capture.phase, openless_core::DictationPhase::Recording);
                assert_eq!(capture.translation_active, effective);
            }
            observe_shift_fields(&ctx, FLAGS_CHANGED, 63, 0);
            let released_at = now + std::time::Duration::from_secs(1);
            handle_dictation_trigger_flags_changed(&ctx, 63, 0, released_at);
            assert!(matches!(rx.try_recv().unwrap(), HotkeyEvent::Released {
                press_id: owned, combined: false, .. } if owned == press_id));
            assert!(matches!(
                backend
                    .dispatch_dictation_hotkey_edge(DictationHotkeyEdge::Released {
                        at: released_at,
                        press_id
                    })
                    .await
                    .unwrap(),
                CliDispatchOutcome::DictationCompleted(_)
            ));
            assert_eq!(
                engine.actions(),
                vec![
                    FixtureEngineAction::Start(id),
                    FixtureEngineAction::UpdateContext(id),
                    FixtureEngineAction::Finish(id)
                ]
            );
            assert!(!backend.list_history().unwrap()[0].translation_active);
            assert!(rx.try_recv().is_err());
            backend.shutdown().await.unwrap();
        }

        #[test]
        fn mac_default_recording_controller_does_not_exempt_the_other_option_key() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.shift_source.write() = Some(Arc::new(move || Some(context)));
            let (ctx, rx) = callback_context(shared);
            observe_shift_fields(&ctx, FLAGS_CHANGED, 61, FLAG_MASK_ALTERNATE | 0x40);
            handle_dictation_trigger_flags_changed(
                &ctx,
                61,
                FLAG_MASK_ALTERNATE | 0x40,
                std::time::Instant::now(),
            );
            assert!(matches!(
                rx.try_recv().unwrap(),
                HotkeyEvent::Pressed { .. }
            ));
            for extra in [true, false] {
                let flags = FLAG_MASK_ALTERNATE | 0x40 | if extra { 0x20 } else { 0 };
                if extra {
                    observe_shift_fields(&ctx, FLAGS_CHANGED, 58, flags);
                }
                observe_shift_fields(&ctx, FLAGS_CHANGED, 56, flags | FLAG_MASK_SHIFT | 2);
                observe_shift_fields(&ctx, FLAGS_CHANGED, 56, flags);
                if extra {
                    assert!(rx.try_recv().is_err());
                    observe_shift_fields(&ctx, FLAGS_CHANGED, 58, FLAG_MASK_ALTERNATE | 0x40);
                } else {
                    assert!(matches!(
                        rx.try_recv().unwrap(),
                        HotkeyEvent::TranslationShiftTapped(_)
                    ));
                }
            }
        }

        fn callback_context(shared: Arc<Shared>) -> (CallbackContext, mpsc::Receiver<HotkeyEvent>) {
            let (tx, rx) = mpsc::channel();
            *shared.tx.lock() = tx;
            (
                CallbackContext {
                    shared,
                    active_tap: AtomicPtr::new(std::ptr::null_mut()),
                    healthy_event_seen: AtomicBool::new(false),
                    rebuild_requested: AtomicBool::new(false),
                    recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
                },
                rx,
            )
        }

        fn drain(rx: &mpsc::Receiver<HotkeyEvent>) -> Vec<HotkeyEvent> {
            rx.try_iter().collect()
        }

        fn edge_names(events: Vec<HotkeyEvent>) -> Vec<&'static str> {
            events
                .into_iter()
                .filter_map(|event| match event {
                    HotkeyEvent::Pressed { .. } => Some("pressed"),
                    HotkeyEvent::Released { .. } => Some("released"),
                    _ => None,
                })
                .collect()
        }

        #[test]
        fn mac_optional_modifier_edges_are_deduped_from_mock_flags() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(Arc::clone(&shared));

            handle_optional_modifier_trigger(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::RightCommand),
                trigger_to_flag_mask(HotkeyTrigger::RightCommand),
                Some(HotkeyTrigger::RightCommand),
                &shared.qa_trigger_held,
                HotkeyEvent::QaShortcutPressed,
                None,
            );
            handle_optional_modifier_trigger(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::RightCommand),
                trigger_to_flag_mask(HotkeyTrigger::RightCommand),
                Some(HotkeyTrigger::RightCommand),
                &shared.qa_trigger_held,
                HotkeyEvent::QaShortcutPressed,
                None,
            );
            handle_optional_modifier_trigger(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::RightCommand),
                0,
                Some(HotkeyTrigger::RightCommand),
                &shared.qa_trigger_held,
                HotkeyEvent::QaShortcutPressed,
                None,
            );
            handle_optional_modifier_trigger(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::RightCommand),
                trigger_to_flag_mask(HotkeyTrigger::RightCommand),
                Some(HotkeyTrigger::RightCommand),
                &shared.qa_trigger_held,
                HotkeyEvent::QaShortcutPressed,
                None,
            );

            assert_eq!(
                drain(&rx),
                vec![
                    HotkeyEvent::QaShortcutPressed,
                    HotkeyEvent::QaShortcutPressed,
                ]
            );
        }

        #[test]
        fn mac_companion_key_down_aborts_trigger_once_per_hold() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, rx) = callback_context(Arc::clone(&shared));

            note_companion_key_down(&ctx);
            assert!(drain(&rx).is_empty());

            shared.trigger_press_id.store(1, Ordering::SeqCst);
            shared.trigger_held.store(true, Ordering::SeqCst);
            note_companion_key_down(&ctx);
            note_companion_key_down(&ctx);
            assert!(matches!(
                drain(&rx).as_slice(),
                [HotkeyEvent::Combined { press_id: 1, .. }]
            ));

            shared.trigger_companion_seen.store(0, Ordering::SeqCst);
            note_companion_key_down(&ctx);
            assert!(matches!(
                drain(&rx).as_slice(),
                [HotkeyEvent::Combined { press_id: 1, .. }]
            ));
        }

        #[test]
        fn mac_fn_auto_short_tap_dispatches_only_after_release() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            let pressed_at = std::time::Instant::now();

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                FLAG_MASK_SECONDARY_FN,
                pressed_at,
            );
            assert!(drain(&rx).is_empty(), "Fn down must stay a tap candidate");

            let released_at = pressed_at + std::time::Duration::from_millis(120);
            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                0,
                released_at,
            );

            let events = drain(&rx);
            assert!(matches!(
                events.as_slice(),
                [
                    HotkeyEvent::Pressed { press_id: left, .. },
                    HotkeyEvent::Released { press_id: right, .. },
                ] if *left != 0 && left == right
            ));
        }

        #[test]
        fn mac_fn_reenable_discards_pending_tap_and_orphan_release() {
            let _guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx) = callback_context(shared);
            let now = std::time::Instant::now();
            let edge = |flags| {
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    trigger_to_keycode(HotkeyTrigger::Fn),
                    flags,
                    now,
                );
            };
            edge(FLAG_MASK_SECONDARY_FN);
            assert_eq!(
                handle_tap_disabled_with(&ctx, |_| true, || panic!("unexpected rebuild")),
                DisableAction::Reenabled
            );
            edge(0);
            assert!(drain(&rx).is_empty());
            edge(FLAG_MASK_SECONDARY_FN);
            edge(FLAG_MASK_SECONDARY_FN);
            edge(0);
            edge(0);
            assert!(matches!(
                drain(&rx).as_slice(),
                [HotkeyEvent::Pressed { press_id: a, .. }, HotkeyEvent::Released { press_id: b, .. }]
                    if a == b && *a != 0
            ));
        }

        #[test]
        fn mac_fn_auto_long_hold_is_reserved_for_system_functions() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            let pressed_at = std::time::Instant::now();

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                FLAG_MASK_SECONDARY_FN,
                pressed_at,
            );
            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                0,
                pressed_at + FN_TAP_MAX_DURATION,
            );

            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_idle_input_source_switch_does_not_decode_appkit_events() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            for trigger in [HotkeyTrigger::Fn, HotkeyTrigger::RightOption] {
                let shared = shared(trigger);
                let (ctx, rx) = callback_context(shared);
                handle_system_defined_event(&ctx, || {
                    panic!("idle input-source switching must not convert CGEvent to NSEvent");
                });
                assert!(drain(&rx).is_empty());
            }
        }

        #[test]
        fn mac_system_controls_do_not_decode_appkit_during_non_fn_holds() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            shared.trigger_held.store(true, Ordering::SeqCst);
            let (ctx, rx) = callback_context(shared);
            handle_system_defined_event(&ctx, || {
                panic!("non-Fn dictation must not decode unrelated system controls");
            });
            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_fn_function_layer_event_suppresses_tap_without_pending_abort() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Toggle;
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            let pressed_at = std::time::Instant::now();

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                FLAG_MASK_SECONDARY_FN,
                pressed_at,
            );
            handle_system_defined_event(&ctx, || {
                Some((NX_SUBTYPE_AUX_CONTROL_BUTTONS, (2_i64 << 16) as isize))
            });
            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                0,
                pressed_at + std::time::Duration::from_millis(80),
            );

            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_system_defined_event_does_not_abort_non_fn_dictation() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            shared.trigger_press_id.store(7, Ordering::SeqCst);
            shared.trigger_held.store(true, Ordering::SeqCst);

            note_fn_function_layer_event(
                &ctx,
                NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                (2_i64 << 16) as isize,
            );

            assert_eq!(shared.trigger_companion_seen.load(Ordering::SeqCst), 0);
            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_globe_system_event_is_not_mistaken_for_a_function_layer_key() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            assert!(!is_auxiliary_function_key_event(
                NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                (25_i64 << 16) as isize,
            ));
            assert!(!is_auxiliary_function_key_event(0, (2_i64 << 16) as isize));
        }

        #[test]
        fn mac_fn_hold_mode_keeps_press_to_talk_semantics() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Hold;
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            let pressed_at = std::time::Instant::now();

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                FLAG_MASK_SECONDARY_FN,
                pressed_at,
            );
            assert_eq!(edge_names(drain(&rx)), vec!["pressed"]);

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                0,
                pressed_at + std::time::Duration::from_secs(1),
            );
            assert_eq!(edge_names(drain(&rx)), vec!["released"]);
        }

        fn send_cg_keyboard_event(
            ctx: &CallbackContext,
            kind: CgEventType,
            key: u16,
            flags: CgEventFlags,
            source_pid: i64,
            source_state_id: i64,
        ) -> bool {
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), key, kind != KEY_UP);
                assert!(!event.is_null());
                CGEventSetFlags(event, flags);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, source_pid);
                CGEventSetIntegerValueField(event, SOURCE_STATE_ID_FIELD, source_state_id);
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    kind,
                    event,
                    ctx as *const _ as *mut c_void,
                );
                let swallowed = returned.is_null();
                assert!(swallowed || returned == event);
                CFRelease(event.cast());
                swallowed
            }
        }

        fn send_cg_system_defined_event(
            ctx: &CallbackContext,
            subtype: i16,
            data1: isize,
            source_pid: i64,
            source_state_id: i64,
        ) -> bool {
            unsafe {
                let event = CGEventCreate(std::ptr::null_mut());
                assert!(!event.is_null());
                CGEventSetType(event, SYSTEM_DEFINED);
                CGEventSetIntegerValueField(event, SYSTEM_DEFINED_SUBTYPE_FIELD, i64::from(subtype));
                CGEventSetIntegerValueField(event, SYSTEM_DEFINED_DATA1_FIELD, data1 as i64);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, source_pid);
                CGEventSetIntegerValueField(event, SOURCE_STATE_ID_FIELD, source_state_id);
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    SYSTEM_DEFINED,
                    event,
                    ctx as *const _ as *mut c_void,
                );
                let swallowed = returned.is_null();
                assert!(swallowed || returned == event);
                CFRelease(event.cast());
                swallowed
            }
        }

        #[test]
        fn mac_system_defined_payload_reads_cgevent_on_background_thread_without_appkit() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let handle = std::thread::spawn(|| {
                let expected_data1 = ((2_i64 << 16) | 0x0A00) as isize;
                unsafe {
                    let event = CGEventCreate(std::ptr::null_mut());
                    assert!(!event.is_null());
                    CGEventSetType(event, SYSTEM_DEFINED);
                    CGEventSetIntegerValueField(
                        event,
                        SYSTEM_DEFINED_SUBTYPE_FIELD,
                        i64::from(NX_SUBTYPE_AUX_CONTROL_BUTTONS),
                    );
                    CGEventSetIntegerValueField(
                        event,
                        SYSTEM_DEFINED_DATA1_FIELD,
                        expected_data1 as i64,
                    );
                    assert_eq!(
                        system_defined_event_payload(event),
                        Some((NX_SUBTYPE_AUX_CONTROL_BUTTONS, expected_data1))
                    );
                    CFRelease(event.cast());

                    let key_event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 96, true);
                    assert!(!key_event.is_null());
                    assert_eq!(system_defined_event_payload(key_event), None);
                    CFRelease(key_event.cast());
                    assert_eq!(system_defined_event_payload(std::ptr::null_mut()), None);
                }

                // End-to-end callback check off the main thread: Fn down + aux SYSTEM_DEFINED + Fn up
                // suppresses the Fn tap without blocking on DispatchQueue::main().
                let shared = shared(HotkeyTrigger::Fn);
                shared.binding.write().mode = HotkeyMode::Auto;
                let (ctx, rx) = callback_context(shared);
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    FLAGS_CHANGED,
                    63,
                    FLAG_MASK_SECONDARY_FN,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                assert!(!send_cg_system_defined_event(
                    &ctx,
                    NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                    expected_data1,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    FLAGS_CHANGED,
                    63,
                    0,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                assert!(drain(&rx).is_empty());
            });
            handle
                .join()
                .expect("worker thread must decode SYSTEM_DEFINED without main thread");
        }

        #[test]
        fn mac_fn_normal_mode_requires_hardware_keycode_63_and_rejects_combos_and_injected() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            for mode in [HotkeyMode::Auto, HotkeyMode::Hold] {
                let shared = shared(HotkeyTrigger::Fn);
                shared.binding.write().mode = mode;
                let (ctx, rx) = callback_context(Arc::clone(&shared));

                // Injected Fn events (non-zero PID or private source state) must neither trigger nor swallow.
                for (pid, state_id) in [(4321_i64, 0_i64), (0_i64, -1_i64)] {
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        FLAGS_CHANGED,
                        63,
                        FLAG_MASK_SECONDARY_FN,
                        pid,
                        state_id,
                    ));
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        FLAGS_CHANGED,
                        63,
                        0,
                        pid,
                        state_id,
                    ));
                }

                // Non-63 FLAGS_CHANGED carrying SecondaryFn flag must not trigger Fn.
                for non_fn_key in [56_u16, 96, 122, 126, 176] {
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        FLAGS_CHANGED,
                        non_fn_key,
                        FLAG_MASK_SECONDARY_FN,
                        0,
                        SOURCE_STATE_HID_SYSTEM,
                    ));
                }

                // Ordinary function keys, navigation keys, and native dictation key 176 pass through.
                for key in [96_u16, 122, 126, 176] {
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        KEY_DOWN,
                        key,
                        FLAG_MASK_SECONDARY_FN,
                        0,
                        SOURCE_STATE_HID_SYSTEM,
                    ));
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        KEY_UP,
                        key,
                        FLAG_MASK_SECONDARY_FN,
                        0,
                        SOURCE_STATE_HID_SYSTEM,
                    ));
                }

                // Modifier + Fn combos (e.g. Cmd+Fn, Ctrl+Fn) must not trigger standalone Fn.
                for modifier in [
                    FLAG_MASK_COMMAND,
                    FLAG_MASK_CONTROL,
                    FLAG_MASK_ALTERNATE,
                    FLAG_MASK_SHIFT,
                ] {
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        FLAGS_CHANGED,
                        63,
                        modifier | FLAG_MASK_SECONDARY_FN,
                        0,
                        SOURCE_STATE_HID_SYSTEM,
                    ));
                    assert!(!send_cg_keyboard_event(
                        &ctx,
                        FLAGS_CHANGED,
                        63,
                        modifier,
                        0,
                        SOURCE_STATE_HID_SYSTEM,
                    ));
                }

                assert!(drain(&rx).is_empty());
            }

            // In tap-only mode, pressing another modifier or keycode 176 while Fn is held cancels the tap.
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx) = callback_context(Arc::clone(&shared));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_SECONDARY_FN | FLAG_MASK_COMMAND,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_fn_recording_mode_requires_standalone_hardware_keycode_63() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.recording_active.store(true, Ordering::SeqCst);
            let (tx, rx) = mpsc::channel();
            let (cancel_tx, cancel_rx) = mpsc::channel();
            *shared.tx.lock() = tx;
            *shared.cancel_tx.lock() = cancel_tx;
            let ctx = CallbackContext {
                shared: Arc::clone(&shared),
                active_tap: AtomicPtr::new(std::ptr::null_mut()),
                healthy_event_seen: AtomicBool::new(false),
                rebuild_requested: AtomicBool::new(false),
                recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
            };

            // Injected Fn in recording mode must be ignored.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                777,
                0,
            ));
            assert!(!send_cg_keyboard_event(&ctx, FLAGS_CHANGED, 63, 0, 777, 0));

            // Non-63 FLAGS_CHANGED with SecondaryFn bit must not trigger FnRecordingPressed.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                56,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                96,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));

            // Ordinary function key and native dictation key 176 must pass through without triggering Fn.
            for key in [96_u16, 122, 126, 176] {
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    KEY_DOWN,
                    key,
                    FLAG_MASK_SECONDARY_FN,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    KEY_UP,
                    key,
                    FLAG_MASK_SECONDARY_FN,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
            }

            // Cmd+Fn in recording mode must not emit FnRecordingPressed.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_COMMAND | FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_COMMAND,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));

            // Fn + F5 (MacBook function row) must pass F5 through and NOT emit FnRecordingPressed.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_DOWN,
                96,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_UP,
                96,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));

            // Fn + aux SYSTEM_DEFINED key must NOT emit FnRecordingPressed.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_system_defined_event(
                &ctx,
                NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                ((2_i64 << 16) | 0x0A00) as isize,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));

            // Fn + Esc while esc_exclusive is active must NOT swallow Esc or cancel recording.
            super::super::set_esc_exclusive(true);
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_DOWN,
                53,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            super::super::set_esc_exclusive(false);
            assert!(cancel_rx.try_recv().is_err());
            assert!(drain(&rx).is_empty());

            // Clean standalone physical Fn (keycode 63) tap emits FnRecordingPressed on release.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(drain(&rx).is_empty());
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert_eq!(drain(&rx), vec![HotkeyEvent::FnRecordingPressed]);
        }

        #[test]
        fn mac_injected_events_never_trigger_abort_or_swallow_keys() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            shared.binding.write().mode = HotkeyMode::Hold;
            let (tx, rx) = mpsc::channel();
            let (cancel_tx, cancel_rx) = mpsc::channel();
            *shared.tx.lock() = tx;
            *shared.cancel_tx.lock() = cancel_tx;
            let ctx = CallbackContext {
                shared: Arc::clone(&shared),
                active_tap: AtomicPtr::new(std::ptr::null_mut()),
                healthy_event_seen: AtomicBool::new(false),
                rebuild_requested: AtomicBool::new(false),
                recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
            };

            // Start physical RightOption hold.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                61,
                FLAG_MASK_ALTERNATE | 0x40,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert_eq!(edge_names(drain(&rx)), vec!["pressed"]);

            // Injected Esc and ordinary keys must neither cancel, abort, nor be swallowed.
            super::super::set_esc_exclusive(true);
            assert!(!send_cg_keyboard_event(&ctx, KEY_DOWN, 53, 0, 5555, 0));
            assert!(!send_cg_keyboard_event(&ctx, KEY_DOWN, 9, FLAG_MASK_COMMAND, 5555, 0));
            super::super::set_esc_exclusive(false);

            assert!(cancel_rx.try_recv().is_err());
            assert!(drain(&rx).is_empty());
            assert!(shared.trigger_held.load(Ordering::SeqCst));

            // Releasing physical RightOption finishes cleanly with combined = false.
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                61,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(matches!(
                drain(&rx).as_slice(),
                [HotkeyEvent::Released { combined: false, .. }]
            ));
        }

        #[test]
        fn mac_tap_disabled_interrupts_held_generation_and_escalates_to_rebuild() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            shared.binding.write().mode = HotkeyMode::Hold;
            let (ctx, rx) = callback_context(Arc::clone(&shared));

            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                61,
                FLAG_MASK_ALTERNATE | 0x40,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            let press_id = match rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected Pressed, got {other:?}"),
            };
            shared
                .selection_polish_trigger_held
                .store(true, Ordering::SeqCst);

            let mut stop_calls = 0usize;
            // First disable: re-enable verifies true, held generation is interrupted and released.
            assert_eq!(
                handle_tap_disabled_with(&ctx, |_| true, || stop_calls += 1),
                DisableAction::Reenabled
            );
            assert_eq!(stop_calls, 0);
            assert!(!ctx.rebuild_requested.load(Ordering::SeqCst));
            assert!(matches!(
                rx.try_recv(),
                Ok(HotkeyEvent::Combined { press_id: id, .. }) if id == press_id
            ));
            assert!(matches!(
                rx.try_recv(),
                Ok(HotkeyEvent::Released {
                    press_id: id,
                    combined: true,
                    ..
                }) if id == press_id
            ));
            assert_eq!(
                rx.try_recv(),
                Ok(HotkeyEvent::SelectionPolishShortcutReleased)
            );
            assert!(rx.try_recv().is_err());

            // Second consecutive disable without healthy event still re-enables in place.
            assert_eq!(
                handle_tap_disabled_with(&ctx, |_| true, || stop_calls += 1),
                DisableAction::Reenabled
            );
            assert_eq!(stop_calls, 0);

            // Third consecutive disable without healthy event escalates to rebuild and wakes RunLoop.
            assert_eq!(
                handle_tap_disabled_with(&ctx, |_| true, || stop_calls += 1),
                DisableAction::NeedsRebuild
            );
            assert_eq!(stop_calls, 1);
            assert!(ctx.rebuild_requested.load(Ordering::SeqCst));

            // A verified failure on re-enable immediately requests rebuild even after a healthy event.
            ctx.rebuild_requested.store(false, Ordering::SeqCst);
            ctx.healthy_event_seen.store(true, Ordering::SeqCst);
            assert_eq!(
                handle_tap_disabled_with(&ctx, |_| false, || stop_calls += 1),
                DisableAction::NeedsRebuild
            );
            assert_eq!(stop_calls, 2);
            assert!(ctx.rebuild_requested.load(Ordering::SeqCst));
        }

        #[test]
        fn reused_tap_routes_each_binding_to_its_own_fifo() {
            let shared = shared(HotkeyTrigger::Fn);
            let (_ctx, old) = callback_context(shared.clone());
            let press = HotkeyEvent::Pressed {
                press_id: 7,
                at: Instant::now(),
            };
            shared.tx.lock().send(press.clone()).unwrap();
            let (keys, new) = mpsc::channel();
            let (cancel, esc) = mpsc::channel();
            let binding = shared.binding.read().clone();
            rebind_routes(&shared, binding.clone(), keys, cancel).unwrap();
            assert_eq!(old.try_recv().unwrap(), press);
            assert!(new.try_recv().is_err());
            shared.cancel_tx.lock().send(()).unwrap();
            assert_eq!(esc.try_recv(), Ok(()));
            notify_listener_failed(&shared, "failed".into(), "stopped".into());
            assert!(matches!(
                new.try_recv(),
                Ok(HotkeyEvent::ListenerFailed { .. })
            ));
            assert!(rebind_routes(&shared, binding, mpsc::channel().0, mpsc::channel().0).is_err());
        }

        #[test]
        fn wake_checks_health_without_replacing_an_idle_enabled_tap() {
            let stop = StopSignal::new();
            stop.request_probe();
            stop.request_probe();
            assert!(stop.take_probe());
            assert!(!stop.take_probe());
            assert!(!stop.is_stopped());
            let mut tracker = TapRecoveryTracker::default();
            let mut tap = Some(42);
            let outcome = tracker.check_and_recover(
                &mut tap,
                false,
                false,
                || stop.is_stopped(),
                |_| panic!(),
                |_| true,
                |_| panic!(),
                || panic!(),
                |_| panic!(),
                || panic!(),
                || panic!(),
                || panic!(),
            );
            assert_eq!(outcome, RecoveryOutcome::Healthy);
            assert_eq!(tap, Some(42));
        }

        #[test]
        fn mac_tap_recovery_handles_silent_disable_bounded_rebuild_and_interruptible_stop() {
            let mut tracker = TapRecoveryTracker::default();
            let mut current = Some(1u32);
            let mut interrupts = 0usize;
            let mut destroys = Vec::new();

            // Silent deactivation recovered in-place via re-enable + verification.
            let denied = openless_macos::permissions::event_tap_failure(
                openless_core::PermissionState::Denied,
                openless_core::PermissionState::Unknown,
            );
            let outcome = tracker.check_and_recover(
                &mut current,
                false,
                false,
                || false,
                |_| true,
                |_| false,
                |_| true,
                || interrupts += 1,
                |dead| destroys.push(dead),
                || true,
                || Some(2u32),
                || denied,
            );
            assert_eq!(outcome, RecoveryOutcome::Reenabled);
            assert_eq!(interrupts, 1);
            assert!(destroys.is_empty());
            assert_eq!(current, Some(1));

            // Re-enable fails -> tears down dead tap -> succeeds on 2nd bounded rebuild attempt.
            let mut attempts = 0u32;
            let mut backoffs = Vec::new();
            let outcome = tracker.check_and_recover(
                &mut current,
                false,
                false,
                || false,
                |delay| {
                    backoffs.push(delay);
                    true
                },
                |_| false,
                |_| false,
                || interrupts += 1,
                |dead| destroys.push(dead),
                || true,
                || {
                    attempts += 1;
                    (attempts == 2).then_some(2u32)
                },
                || denied,
            );
            assert_eq!(outcome, RecoveryOutcome::Rebuilt(2));
            assert_eq!(destroys, vec![1]);
            assert_eq!(attempts, 2);
            assert_eq!(backoffs, vec![Duration::from_millis(100)]);

            // Permission revoked -> fails fast without retrying or sleeping.
            let mut current = Some(2u32);
            let mut create_calls = 0usize;
            let mut slept = false;
            let outcome = tracker.check_and_recover(
                &mut current,
                true,
                true,
                || false,
                |_| {
                    slept = true;
                    true
                },
                |_| false,
                |_| false,
                || interrupts += 1,
                |dead| destroys.push(dead),
                || false,
                || {
                    create_calls += 1;
                    Some(3u32)
                },
                || denied,
            );
            assert_eq!(
                outcome,
                RecoveryOutcome::Failed {
                    code: denied.0.into(),
                    message: denied.1.into(),
                }
            );
            assert_eq!(create_calls, 0);
            assert!(!slept);
            assert!(current.is_none());

            // Exhausting bounded rebuild attempts reports upstream-visible error.
            let unavailable = openless_macos::permissions::event_tap_failure(
                openless_core::PermissionState::Granted,
                openless_core::PermissionState::Granted,
            );
            let mut tracker = TapRecoveryTracker::default();
            let mut current = Some(10u32);
            let mut attempts = 0u32;
            let outcome = tracker.check_and_recover(
                &mut current,
                false,
                true,
                || false,
                |_| true,
                |_| false,
                |_| false,
                || {},
                |_| {},
                || true,
                || {
                    attempts += 1;
                    None
                },
                || unavailable,
            );
            assert_eq!(attempts, MAX_REBUILD_ATTEMPTS);
            assert_eq!(
                outcome,
                RecoveryOutcome::Failed {
                    code: unavailable.0.into(),
                    message: unavailable.1.into(),
                }
            );

            // Repeated rebuild flapping without a healthy event stops at MAX_REBUILD_CYCLES_WITHOUT_EVENT.
            let monitoring_unconfirmed = openless_macos::permissions::event_tap_failure(
                openless_core::PermissionState::Granted,
                openless_core::PermissionState::Denied,
            );
            let mut tracker = TapRecoveryTracker::default();
            let mut next_id = 100u32;
            for _ in 0..MAX_REBUILD_CYCLES_WITHOUT_EVENT {
                let mut current = Some(next_id);
                next_id += 1;
                let rebuilt = tracker.check_and_recover(
                    &mut current,
                    false,
                    true,
                    || false,
                    |_| true,
                    |_| false,
                    |_| false,
                    || {},
                    |_| {},
                    || true,
                    || Some(next_id),
                    || monitoring_unconfirmed,
                );
                assert_eq!(rebuilt, RecoveryOutcome::Rebuilt(next_id));
            }
            let mut current = Some(next_id);
            let capped = tracker.check_and_recover(
                &mut current,
                false,
                true,
                || false,
                |_| true,
                |_| false,
                |_| false,
                || {},
                |_| {},
                || true,
                || Some(next_id + 1),
                || monitoring_unconfirmed,
            );
            assert_eq!(
                capped,
                RecoveryOutcome::Failed {
                    code: monitoring_unconfirmed.0.into(),
                    message: monitoring_unconfirmed.1.into(),
                }
            );

            // StopSignal wakes backoff wait immediately without blocking shutdown.
            let stop = Arc::new(StopSignal::new());
            let stop_trigger = Arc::clone(&stop);
            let started = Instant::now();
            let waker = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                stop_trigger.request_stop();
            });
            assert!(!stop.wait_backoff(Duration::from_secs(5)));
            assert!(started.elapsed() < Duration::from_secs(1));
            waker.join().unwrap();

            // Terminal rebuild failure surfaces ListenerFailed with the real code upstream.
            let shared = shared(HotkeyTrigger::Fn);
            let (_ctx, rx) = callback_context(Arc::clone(&shared));
            notify_listener_failed(&shared, unavailable.0.into(), unavailable.1.into());
            assert_eq!(
                rx.try_recv(),
                Ok(HotkeyEvent::ListenerFailed {
                    code: unavailable.0.into(),
                    message: unavailable.1.into(),
                })
            );
        }

        #[test]
        fn mac_recording_mode_releases_and_passes_through_mouse_and_side_aware() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            shared.binding.write().mode = HotkeyMode::Hold;
            let (ctx, rx) = callback_context(Arc::clone(&shared));

            let capturing = Arc::new(AtomicBool::new(false));
            let (mouse_tx, mouse_rx) = mpsc::channel();
            let _mouse_monitor = crate::mouse_dictation::MouseDictationMonitor::start(
                crate::types::ShortcutBinding {
                    primary: "Mouse4".into(),
                    modifiers: vec![],
                },
                mouse_tx,
                Arc::clone(&capturing),
            )
            .unwrap();

            let (side_tx, side_rx) = mpsc::channel();
            let _side_monitor = crate::side_aware_combo::SideAwareComboMonitor::start(
                crate::types::ShortcutBinding {
                    primary: "D".into(),
                    modifiers: vec!["cmd-left".into()],
                },
                side_tx,
            )
            .unwrap();

            // Hold Mouse4, side-aware cmd-left + D, and shared RightOption before entering recording.
            let send_mouse4 = |event_type: CgEventType| unsafe {
                let event = CGEventCreate(std::ptr::null_mut());
                assert!(!event.is_null());
                CGEventSetType(event, event_type);
                CGEventSetIntegerValueField(event, 3, 3);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, 0);
                CGEventSetIntegerValueField(event, SOURCE_STATE_ID_FIELD, SOURCE_STATE_HID_SYSTEM);
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    event_type,
                    event,
                    &ctx as *const _ as *mut c_void,
                );
                let swallowed = returned.is_null();
                assert!(swallowed || returned == event);
                CFRelease(event.cast());
                swallowed
            };

            assert!(send_mouse4(25));
            assert!(matches!(
                mouse_rx.try_recv(),
                Ok(crate::combo_hotkey::ComboHotkeyEvent::Pressed { .. })
            ));
            // Drive side-aware state directly so the test does not depend on physical CmdLeft state.
            crate::side_aware_combo::handle_side_modifier(
                crate::side_aware_combo::SideModifier::CmdLeft,
                true,
            );
            crate::side_aware_combo::handle_primary_key("D", true);
            let side_press_id = match side_rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected side-aware Pressed, got {other:?}"),
            };
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                61,
                FLAG_MASK_ALTERNATE | 0x40,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            let shared_press_id = match rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected shared Pressed, got {other:?}"),
            };

            capturing.store(true, Ordering::SeqCst);
            set_shared_recording_active(&shared, true);

            assert!(matches!(
                mouse_rx.try_recv(),
                Ok(crate::combo_hotkey::ComboHotkeyEvent::Released { .. })
            ));
            assert!(matches!(
                side_rx.try_recv(),
                Ok(HotkeyEvent::Released { press_id, .. }) if press_id == side_press_id
            ));
            assert!(matches!(
                rx.try_recv(),
                Ok(HotkeyEvent::Combined { press_id, .. }) if press_id == shared_press_id
            ));
            assert!(matches!(
                rx.try_recv(),
                Ok(HotkeyEvent::Released {
                    press_id,
                    combined: true,
                    ..
                }) if press_id == shared_press_id
            ));

            // Repeated call while recording must stay idempotent.
            set_shared_recording_active(&shared, true);
            assert!(mouse_rx.try_recv().is_err());
            assert!(side_rx.try_recv().is_err());
            assert!(rx.try_recv().is_err());

            // Recording-mode Mouse4 and side-aware events must neither trigger nor be swallowed.
            assert!(!send_mouse4(26));
            assert!(!send_mouse4(25));
            assert!(!send_mouse4(26));
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_UP,
                2,
                FLAG_MASK_COMMAND | 0x8,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_COMMAND | 0x8,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_DOWN,
                2,
                FLAG_MASK_COMMAND | 0x8,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(mouse_rx.try_recv().is_err());
            assert!(side_rx.try_recv().is_err());
            assert!(rx.try_recv().is_err());

            // Exiting recording leaves side-aware modifier state cleared so bare D does not trigger.
            capturing.store(false, Ordering::SeqCst);
            set_shared_recording_active(&shared, false);
            assert!(!send_cg_keyboard_event(
                &ctx,
                KEY_DOWN,
                2,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(side_rx.try_recv().is_err());
        }

        #[test]
        fn mac_toggle_modifier_click_wheel_and_other_modifier_abort_once() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let send_mouse = |ctx: &CallbackContext, event_type: CgEventType| unsafe {
                let event = CGEventCreate(std::ptr::null_mut());
                assert!(!event.is_null());
                CGEventSetType(event, event_type);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, 0);
                CGEventSetIntegerValueField(event, SOURCE_STATE_ID_FIELD, SOURCE_STATE_HID_SYSTEM);
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    event_type,
                    event,
                    ctx as *const _ as *mut c_void,
                );
                assert_eq!(returned, event);
                CFRelease(event.cast());
            };
            let assert_single_abort = |trigger_fn: fn(&CallbackContext)| {
                let (ctx, rx) = callback_context(shared(HotkeyTrigger::LeftCommand));
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    FLAGS_CHANGED,
                    55,
                    FLAG_MASK_COMMAND | 0x8,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed, got {other:?}"),
                };
                trigger_fn(&ctx);
                assert!(!send_cg_keyboard_event(
                    &ctx,
                    FLAGS_CHANGED,
                    55,
                    0,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                let events = drain(&rx);
                let [HotkeyEvent::Combined {
                    press_id: combined_id,
                    ..
                }, HotkeyEvent::Released {
                    press_id: released_id,
                    combined: true,
                    ..
                }] = events.as_slice()
                else {
                    panic!("expected Combined then Released(combined: true), got {events:?}");
                };
                assert_eq!(*combined_id, press_id);
                assert_eq!(*released_id, press_id);
            };

            let (ctx, rx) = callback_context(shared(HotkeyTrigger::LeftCommand));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_COMMAND | 0x8,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            let click_id = match rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected Pressed, got {other:?}"),
            };
            send_mouse(&ctx, 1);
            send_mouse(&ctx, 22);
            send_mouse(&ctx, 2);
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(matches!(
                drain(&rx).as_slice(),
                [
                    HotkeyEvent::Combined { press_id: combined_id, .. },
                    HotkeyEvent::Released { press_id: released_id, combined: true, .. },
                ] if *combined_id == click_id && *released_id == click_id
            ));

            assert_single_abort(|ctx| {
                assert!(!send_cg_keyboard_event(
                    ctx,
                    FLAGS_CHANGED,
                    56,
                    FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_SHIFT | 0x2,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
                assert!(!send_cg_keyboard_event(
                    ctx,
                    FLAGS_CHANGED,
                    58,
                    FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_SHIFT | 0x2 | FLAG_MASK_ALTERNATE | 0x20,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
            });
            assert_single_abort(|ctx| {
                assert!(!send_cg_keyboard_event(
                    ctx,
                    FLAGS_CHANGED,
                    54,
                    FLAG_MASK_COMMAND | 0x8 | 0x10,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
            });
            assert_single_abort(|ctx| {
                assert!(!send_cg_keyboard_event(
                    ctx,
                    FLAGS_CHANGED,
                    63,
                    FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_SECONDARY_FN,
                    0,
                    SOURCE_STATE_HID_SYSTEM,
                ));
            });

            // Pressing LeftCommand while Shift is already held must not start a Toggle generation.
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::LeftCommand));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_SHIFT | 0x2,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                55,
                FLAG_MASK_SHIFT | 0x2,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(drain(&rx).is_empty());

            // Fn Toggle + click/wheel suppresses tap; Fn Hold + click/wheel stays active.
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::Fn));
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            send_mouse(&ctx, 1);
            send_mouse(&ctx, 22);
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(drain(&rx).is_empty());

            let hold_shared = shared(HotkeyTrigger::Fn);
            hold_shared.binding.write().mode = HotkeyMode::Hold;
            let (ctx, rx) = callback_context(hold_shared);
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                FLAG_MASK_SECONDARY_FN,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            let hold_id = match rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected Fn Hold Pressed, got {other:?}"),
            };
            send_mouse(&ctx, 1);
            send_mouse(&ctx, 22);
            assert!(!send_cg_keyboard_event(
                &ctx,
                FLAGS_CHANGED,
                63,
                0,
                0,
                SOURCE_STATE_HID_SYSTEM,
            ));
            assert!(matches!(
                drain(&rx).as_slice(),
                [HotkeyEvent::Released {
                    press_id,
                    combined: false,
                    ..
                }] if *press_id == hold_id
            ));

            // ModifierChord + scroll wheel aborts once and pairs release.
            let (side_tx, side_rx) = mpsc::channel();
            let side_monitor = crate::side_aware_combo::SideAwareComboMonitor::start(
                crate::types::ShortcutBinding {
                    primary: "ModifierChord".into(),
                    modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
                },
                side_tx,
            )
            .unwrap();
            let (ctx, _) = callback_context(shared(HotkeyTrigger::Custom));
            crate::side_aware_combo::handle_side_modifier(
                crate::side_aware_combo::SideModifier::CtrlLeft,
                true,
            );
            crate::side_aware_combo::handle_side_modifier(
                crate::side_aware_combo::SideModifier::CmdLeft,
                true,
            );
            let chord_id = match side_rx.try_recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected chord Pressed, got {other:?}"),
            };
            send_mouse(&ctx, 22);
            send_mouse(&ctx, 1);
            crate::side_aware_combo::handle_side_modifier(
                crate::side_aware_combo::SideModifier::CmdLeft,
                false,
            );
            assert!(matches!(
                drain(&side_rx).as_slice(),
                [
                    HotkeyEvent::Combined { press_id: combined_id, .. },
                    HotkeyEvent::Released { press_id: released_id, combined: true, .. },
                ] if *combined_id == chord_id && *released_id == chord_id
            ));
            drop(side_monitor);
        }

        #[test]
        fn mac_sided_modifier_triggers_handle_interleaved_release_and_missing_device_bits() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let cases = [
                (
                    HotkeyTrigger::LeftControl,
                    HotkeyTrigger::RightControl,
                    FLAG_MASK_CONTROL,
                    0x1,
                    0x2000,
                ),
                (
                    HotkeyTrigger::RightControl,
                    HotkeyTrigger::LeftControl,
                    FLAG_MASK_CONTROL,
                    0x2000,
                    0x1,
                ),
                (
                    HotkeyTrigger::LeftOption,
                    HotkeyTrigger::RightOption,
                    FLAG_MASK_ALTERNATE,
                    0x20,
                    0x40,
                ),
                (
                    HotkeyTrigger::RightOption,
                    HotkeyTrigger::LeftOption,
                    FLAG_MASK_ALTERNATE,
                    0x40,
                    0x20,
                ),
                (
                    HotkeyTrigger::RightAlt,
                    HotkeyTrigger::LeftOption,
                    FLAG_MASK_ALTERNATE,
                    0x40,
                    0x20,
                ),
                (
                    HotkeyTrigger::LeftCommand,
                    HotkeyTrigger::RightCommand,
                    FLAG_MASK_COMMAND,
                    0x8,
                    0x10,
                ),
                (
                    HotkeyTrigger::RightCommand,
                    HotkeyTrigger::LeftCommand,
                    FLAG_MASK_COMMAND,
                    0x10,
                    0x8,
                ),
                (
                    HotkeyTrigger::LeftShift,
                    HotkeyTrigger::RightShift,
                    FLAG_MASK_SHIFT,
                    0x2,
                    0x4,
                ),
                (
                    HotkeyTrigger::RightShift,
                    HotkeyTrigger::LeftShift,
                    FLAG_MASK_SHIFT,
                    0x4,
                    0x2,
                ),
            ];
            let now = Instant::now();

            for (trigger, opposite_trigger, class, own, opposite) in cases {
                let keycode = trigger_to_keycode(trigger);
                let opposite_keycode = trigger_to_keycode(opposite_trigger);

                assert!(trigger_modifier_active(trigger, class));
                assert!(trigger_modifier_active(trigger, class | own));
                assert!(trigger_modifier_active(trigger, class | own | opposite));
                assert!(!trigger_modifier_active(trigger, class | opposite));
                assert!(!trigger_modifier_active(trigger, own));
                assert!(!trigger_modifier_active(trigger, 0));

                // Hold mode: trigger down -> opposite down -> trigger up first -> opposite up.
                let hold_shared = shared(trigger);
                hold_shared.binding.write().mode = HotkeyMode::Hold;
                let (ctx, rx) = callback_context(hold_shared);
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | own, now);
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    opposite_keycode,
                    class | own | opposite,
                    now,
                );
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    now,
                );
                assert!(drain(&rx).is_empty());
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | opposite, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: false,
                        ..
                    }] if *released_id == press_id
                ));
                handle_dictation_trigger_flags_changed(&ctx, opposite_keycode, 0, now);
                assert!(drain(&rx).is_empty());

                // Hold mode: opposite down first -> trigger down -> trigger up first.
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | opposite, now);
                assert!(drain(&rx).is_empty());
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    now,
                );
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | opposite, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: false,
                        ..
                    }] if *released_id == press_id
                ));

                // Hold mode: opposite down first -> trigger down -> opposite up first -> trigger up.
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    now,
                );
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(&ctx, opposite_keycode, class | own, now);
                assert!(drain(&rx).is_empty());
                handle_dictation_trigger_flags_changed(&ctx, keycode, 0, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: false,
                        ..
                    }] if *released_id == press_id
                ));

                // Hold mode: missing device side bits fall back to class bit.
                handle_dictation_trigger_flags_changed(&ctx, keycode, class, now);
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed without device bits for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(&ctx, keycode, 0, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: false,
                        ..
                    }] if *released_id == press_id
                ));

                // Hold mode: missing device bits on press still release when only opposite bit remains.
                handle_dictation_trigger_flags_changed(&ctx, keycode, class, now);
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Pressed without device bits for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | opposite, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: false,
                        ..
                    }] if *released_id == press_id
                ));

                // Toggle mode: opposite aborts, then releasing trigger while opposite stays held emits Released.
                let toggle_shared = shared(trigger);
                let (ctx, rx) = callback_context(toggle_shared);
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | own, now);
                let press_id = match rx.try_recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected Toggle Pressed for {trigger:?}, got {other:?}"),
                };
                handle_dictation_trigger_flags_changed(
                    &ctx,
                    opposite_keycode,
                    class | own | opposite,
                    now,
                );
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Combined {
                        press_id: combined_id,
                        ..
                    }] if *combined_id == press_id
                ));
                handle_dictation_trigger_flags_changed(&ctx, keycode, class | opposite, now);
                assert!(matches!(
                    drain(&rx).as_slice(),
                    [HotkeyEvent::Released {
                        press_id: released_id,
                        combined: true,
                        ..
                    }] if *released_id == press_id
                ));
                handle_dictation_trigger_flags_changed(&ctx, opposite_keycode, 0, now);
                assert!(drain(&rx).is_empty());

                // Optional modifier trigger (press + release events).
                let opt_shared = shared(HotkeyTrigger::Fn);
                let (ctx, rx) = callback_context(Arc::clone(&opt_shared));
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | opposite,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    own,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                assert!(drain(&rx).is_empty());

                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | own,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | opposite,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                assert_eq!(
                    drain(&rx),
                    vec![
                        HotkeyEvent::SelectionPolishShortcutPressed,
                        HotkeyEvent::SelectionPolishShortcutReleased,
                    ]
                );

                // Opposite pressed first, then trigger pressed, then trigger released first.
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    Some(trigger),
                    &opt_shared.qa_trigger_held,
                    HotkeyEvent::QaShortcutPressed,
                    None,
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | opposite,
                    Some(trigger),
                    &opt_shared.qa_trigger_held,
                    HotkeyEvent::QaShortcutPressed,
                    None,
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class | own | opposite,
                    Some(trigger),
                    &opt_shared.qa_trigger_held,
                    HotkeyEvent::QaShortcutPressed,
                    None,
                );
                assert_eq!(
                    drain(&rx),
                    vec![
                        HotkeyEvent::QaShortcutPressed,
                        HotkeyEvent::QaShortcutPressed,
                    ]
                );

                // Optional trigger without device bits falls back to class bit.
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    class,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                handle_optional_modifier_trigger(
                    &ctx,
                    keycode,
                    0,
                    Some(trigger),
                    &opt_shared.selection_polish_trigger_held,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    Some(HotkeyEvent::SelectionPolishShortcutReleased),
                );
                assert_eq!(
                    drain(&rx),
                    vec![
                        HotkeyEvent::SelectionPolishShortcutPressed,
                        HotkeyEvent::SelectionPolishShortcutReleased,
                    ]
                );
            }

            // Non-sided triggers keep existing behavior.
            assert!(trigger_modifier_active(HotkeyTrigger::Fn, FLAG_MASK_SECONDARY_FN));
            assert!(!trigger_modifier_active(HotkeyTrigger::Fn, 0));
            assert!(!trigger_modifier_active(
                HotkeyTrigger::MediaPlayPause,
                NON_FN_MODIFIER_MASK | FLAG_MASK_SECONDARY_FN
            ));

            let opt_fn = shared(HotkeyTrigger::RightOption);
            let (ctx, rx) = callback_context(Arc::clone(&opt_fn));
            handle_optional_modifier_trigger(
                &ctx,
                FN_KEYCODE,
                FLAG_MASK_SECONDARY_FN | FLAG_MASK_COMMAND,
                Some(HotkeyTrigger::Fn),
                &opt_fn.selection_polish_trigger_held,
                HotkeyEvent::SelectionPolishShortcutPressed,
                Some(HotkeyEvent::SelectionPolishShortcutReleased),
            );
            assert!(drain(&rx).is_empty());
            handle_optional_modifier_trigger(
                &ctx,
                FN_KEYCODE,
                FLAG_MASK_SECONDARY_FN,
                Some(HotkeyTrigger::Fn),
                &opt_fn.selection_polish_trigger_held,
                HotkeyEvent::SelectionPolishShortcutPressed,
                Some(HotkeyEvent::SelectionPolishShortcutReleased),
            );
            handle_optional_modifier_trigger(
                &ctx,
                FN_KEYCODE,
                0,
                Some(HotkeyTrigger::Fn),
                &opt_fn.selection_polish_trigger_held,
                HotkeyEvent::SelectionPolishShortcutPressed,
                Some(HotkeyEvent::SelectionPolishShortcutReleased),
            );
            assert_eq!(
                drain(&rx),
                vec![
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    HotkeyEvent::SelectionPolishShortcutReleased,
                ]
            );
        }

        #[test]
        fn macos_enter_finish_captures_plain_return_only_when_active_and_unmodified() {
            let state = shared(HotkeyTrigger::RightOption);
            let active_session = Arc::new(parking_lot::Mutex::new(None::<openless_core::SessionId>));
            let source_slot = Arc::clone(&active_session);
            *state.enter_finish_source.write() = Some(Arc::new(move || *source_slot.lock()));
            let (ctx, rx) = callback_context(Arc::clone(&state));

            // Idle: plain Return passes through untouched.
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, false));
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, false, false));
            assert!(drain(&rx).is_empty());

            // Active Toggle session: modifier+Return and non-Return keys pass through.
            let session_id = openless_core::SessionId::new();
            *active_session.lock() = Some(session_id);
            for flags in [
                FLAG_MASK_SHIFT,
                FLAG_MASK_CONTROL,
                FLAG_MASK_ALTERNATE,
                FLAG_MASK_COMMAND,
                FLAG_MASK_SECONDARY_FN,
            ] {
                assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, flags, true, false));
                assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, flags, false, false));
            }
            assert!(!handle_enter_finish_key(&ctx, 76, 0, true, false)); // Keypad Enter
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, true)); // Pre-existing repeat
            assert!(drain(&rx).is_empty());

            // Held dictation trigger blocks Enter capture.
            state.trigger_held.store(true, Ordering::SeqCst);
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, false));
            state.trigger_held.store(false, Ordering::SeqCst);
            assert!(drain(&rx).is_empty());

            // Plain Return down captures once, swallows repeat and matching key-up.
            assert!(handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, false));
            assert!(handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, true));
            *active_session.lock() = None; // Simulates transition to Processing before key-up.
            assert!(handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, false, false));
            // Subsequent idle Return passes through again.
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, true, false));
            assert!(!handle_enter_finish_key(&ctx, RETURN_KEYCODE, 0, false, false));
            assert_eq!(
                drain(&rx),
                vec![HotkeyEvent::RecordingEnterFinish(session_id)]
            );
        }
    }
}
