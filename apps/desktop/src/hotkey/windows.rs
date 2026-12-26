use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

use openless_core::shift_translation;
use shift_translation::ShiftTranslationGesture;
pub use shift_translation::{ShiftTranslationContext, ShiftTranslationSource};
pub type SkipAutoStyleSource = Arc<dyn Fn() -> Option<(ShiftTranslationContext, HotkeyTrigger)> + Send + Sync>;
pub type EnterFinishSource = Arc<dyn Fn() -> Option<openless_core::SessionId> + Send + Sync>;

use crate::types::HotkeyTrigger;
use crate::types::{HotkeyAdapterKind, HotkeyBinding, HotkeyInstallError};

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
                trigger_press_id: AtomicU64::new(42),
                trigger_companion_seen: AtomicU64::new(0),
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

        reset_shared_held_state(&shared);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn reset_shared_held_state_skips_bogus_release_without_press_id() {
        let (shared, rx) = shared_with_held_latches();
        shared.trigger_press_id.store(0, Ordering::SeqCst);
        shared
            .selection_polish_trigger_held
            .store(false, Ordering::SeqCst);
        reset_shared_held_state(&shared);

        assert!(!shared.trigger_held.load(Ordering::SeqCst));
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
    fn start_listener_thread_handles_timeout_handshake_and_bounded_exit() {
        let stop = Arc::new(platform::StopSignal::new());
        let (status_tx, status_rx) = mpsc::channel::<Result<(), HotkeyInstallError>>();
        let (ack_tx, ack_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let (sent_tx, sent_rx) = mpsc::channel();
        let (exited_tx, exited_rx) = mpsc::channel();
        let startup = StartupChannel { status_tx, ack_rx };
        let worker_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let _done = done_tx;
            let sent = startup.status_tx.send(Ok(())).is_ok();
            let _ = sent_tx.send(sent);
            let accepted = startup.ack_rx.recv().is_ok() && !worker_stop.is_stopped();
            let _ = exited_tx.send((accepted, worker_stop.is_stopped()));
        });
        assert!(sent_rx.recv_timeout(Duration::from_secs(1)).unwrap());
        drop(status_rx);

        let err = finish_listener_startup(
            Err(mpsc::RecvTimeoutError::Timeout),
            ack_tx,
            &stop,
            ListenerHandle { thread, done_rx },
            Duration::from_millis(50),
        )
        .err()
        .expect("expected startup timeout");
        assert_eq!(err.code, "startup_timeout");
        assert_eq!(err.message, "Windows hotkey hook 启动超时");
        assert!(stop.is_stopped());
        assert_eq!(
            exited_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (false, true)
        );

        // Slow worker that never sends status before timeout still wakes up cancelled.
        let (tx, _rx) = mpsc::channel();
        let (cancel_tx, _cancel_rx) = mpsc::channel();
        let (gate_tx, gate_rx) = mpsc::channel();
        let (timeout_exit_tx, timeout_exit_rx) = mpsc::channel();
        let err = match start_listener_thread(
            HotkeyBinding::default_for_profile(&crate::build_identity::platform_profile()),
            tx,
            cancel_tx,
            Duration::from_millis(20),
            move |_shared, stop, _cancel_tx, startup| {
                let _ = gate_rx.recv_timeout(Duration::from_secs(1));
                let _ = timeout_exit_tx.send((startup.ready_and_wait(&stop), stop.is_stopped()));
            },
        ) {
            Ok(_) => panic!("expected startup timeout"),
            Err(err) => err,
        };
        assert_eq!(err.code, "startup_timeout");
        let _ = gate_tx.send(());
        assert_eq!(
            timeout_exit_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (false, true)
        );

        // Worker error path uses bounded exit wait instead of an unbounded join.
        let stop = Arc::new(platform::StopSignal::new());
        let (ack_tx, _ack_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel();
        let (err_exit_tx, err_exit_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _done = done_tx;
            let _ = release_rx.recv_timeout(Duration::from_secs(1));
            let _ = err_exit_tx.send(());
        });
        let started = Instant::now();
        let err = finish_listener_startup(
            Ok(Err(install_error("hook_install_failed", "failed"))),
            ack_tx,
            &stop,
            ListenerHandle { thread, done_rx },
            Duration::from_millis(20),
        )
        .err()
        .expect("expected startup error");
        assert_eq!(err.code, "hook_install_failed");
        assert!(stop.is_stopped());
        assert!(started.elapsed() < Duration::from_secs(1));
        let _ = release_tx.send(());
        assert!(err_exit_rx.recv_timeout(Duration::from_secs(1)).is_ok());

        // Worker dropping ack_rx right after reporting Ok fails startup cleanly.
        let (tx, _rx) = mpsc::channel();
        let (cancel_tx, _cancel_rx) = mpsc::channel();
        let err = match start_listener_thread(
            HotkeyBinding::default_for_profile(&crate::build_identity::platform_profile()),
            tx,
            cancel_tx,
            Duration::from_secs(1),
            move |_shared, _stop, _cancel_tx, startup| {
                let StartupChannel { status_tx, ack_rx } = startup;
                drop(ack_rx);
                let _ = status_tx.send(Ok(()));
            },
        ) {
            Ok(_) => panic!("expected startup_failed when ack channel is dropped"),
            Err(err) => err,
        };
        assert_eq!(err.code, "startup_failed");

        // Happy-path handshake activates thread id and allows controlled wake & exit.
        let (tx, _rx) = mpsc::channel();
        let (cancel_tx, _cancel_rx) = mpsc::channel();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (wake_tx, wake_rx) = mpsc::channel();
        let listener = start_listener_thread(
            HotkeyBinding::default_for_profile(&crate::build_identity::platform_profile()),
            tx,
            cancel_tx,
            Duration::from_secs(1),
            move |_shared, stop, _cancel_tx, startup| {
                assert!(startup.ready_and_wait(&stop));
                assert!(stop.activate_thread_id(42));
                let _ = entered_tx.send(());
                let _ = wake_rx.recv_timeout(Duration::from_secs(1));
                stop.clear_thread_id();
            },
        )
        .expect("expected startup success");
        entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let woken = Arc::new(AtomicU64::new(0));
        let woken_tid = Arc::clone(&woken);
        platform::shutdown_listener(
            &listener.stop,
            listener.handle,
            Duration::from_secs(1),
            move |tid| {
                woken_tid.store(u64::from(tid), Ordering::SeqCst);
                wake_tx.send(()).is_ok()
            },
        );
        assert_eq!(woken.load(Ordering::SeqCst), 42);
    }
}

pub trait HotkeyAdapter: Send + Sync {
    fn kind(&self) -> HotkeyAdapterKind;
    fn update_modifier_shortcuts(
        &self,
        qa_trigger: Option<HotkeyTrigger>,
        selection_polish_trigger: Option<HotkeyTrigger>,
        translation_trigger: Option<HotkeyTrigger>,
    );
    fn reset_held_state(&self);
    fn set_shift_translation_source(&self, _source: ShiftTranslationSource) {}
    fn set_skip_auto_style_source(&self, _source: SkipAutoStyleSource) {}
    fn set_enter_finish_source(&self, _source: EnterFinishSource) {}
    fn set_recording_active(&self, _active: bool) {}
    fn shutdown(&self) {}
}

struct Shared {
    binding: RwLock<HotkeyBinding>,
    trigger_held: AtomicBool,
    trigger_press_id: AtomicU64,
    trigger_companion_seen: AtomicU64,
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
    ) -> Result<Self, HotkeyInstallError> {
        Ok(Self {
            adapter: platform::start_adapter(binding, tx, cancel_tx)?,
        })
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

    pub fn set_recording_active(&self, active: bool) {
        self.adapter.set_recording_active(active);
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

static ESC_EXCLUSIVE: AtomicBool = AtomicBool::new(false);

pub fn set_esc_exclusive(active: bool) {
    ESC_EXCLUSIVE.store(active, std::sync::atomic::Ordering::SeqCst);
}

fn esc_exclusive() -> bool {
    ESC_EXCLUSIVE.load(std::sync::atomic::Ordering::SeqCst)
}
const LISTENER_STARTUP_TIMEOUT: Duration = Duration::from_secs(3);
const LISTENER_EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct StartupChannel {
    status_tx: mpsc::Sender<Result<(), HotkeyInstallError>>,
    ack_rx: mpsc::Receiver<()>,
}

impl StartupChannel {
    fn report_error(self, err: HotkeyInstallError) {
        let _ = self.status_tx.send(Err(err));
    }

    fn ready_and_wait(self, stop: &platform::StopSignal) -> bool {
        if stop.is_stopped() || self.status_tx.send(Ok(())).is_err() {
            return false;
        }
        self.ack_rx.recv().is_ok() && !stop.is_stopped()
    }
}

struct ListenerHandle {
    thread: std::thread::JoinHandle<()>,
    done_rx: mpsc::Receiver<()>,
}

struct ListenerThread {
    shared: Arc<Shared>,
    stop: Arc<platform::StopSignal>,
    handle: ListenerHandle,
}

fn wait_and_join_bounded(handle: ListenerHandle, timeout: Duration) {
    if handle.thread.thread().id() == std::thread::current().id() {
        log::warn!("[hotkey] Windows hook 尝试在自身线程上 join");
        return;
    }
    if matches!(
        handle.done_rx.recv_timeout(timeout),
        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected)
    ) {
        if handle.thread.join().is_err() {
            log::error!("[hotkey] Windows hook 线程退出时发生 panic");
        }
    } else {
        log::error!("[hotkey] Windows hook 线程未在超时内退出，跳过阻塞 join");
    }
}

fn finish_listener_startup(
    result: Result<Result<(), HotkeyInstallError>, mpsc::RecvTimeoutError>,
    ack_tx: mpsc::Sender<()>,
    stop: &platform::StopSignal,
    handle: ListenerHandle,
    exit_timeout: Duration,
) -> Result<ListenerHandle, HotkeyInstallError> {
    match result {
        Ok(Ok(())) => {
            if ack_tx.send(()).is_err() {
                stop.request_stop();
                wait_and_join_bounded(handle, exit_timeout);
                return Err(install_error(
                    "startup_failed",
                    "Windows hotkey hook 线程在启动确认前退出",
                ));
            }
            Ok(handle)
        }
        Ok(Err(err)) => {
            stop.request_stop();
            drop(ack_tx);
            wait_and_join_bounded(handle, exit_timeout);
            Err(err)
        }
        Err(_) => {
            stop.request_stop();
            drop(ack_tx);
            Err(install_error(
                "startup_timeout",
                "Windows hotkey hook 启动超时",
            ))
        }
    }
}

fn start_listener_thread<F>(
    binding: HotkeyBinding,
    tx: Sender<HotkeyEvent>,
    cancel_tx: Sender<()>,
    timeout: Duration,
    run_listen_loop: F,
) -> Result<ListenerThread, HotkeyInstallError>
where
    F: FnOnce(Arc<Shared>, Arc<platform::StopSignal>, Sender<()>, StartupChannel) + Send + 'static,
{
    let shared = Arc::new(Shared {
        binding: RwLock::new(binding),
        trigger_held: AtomicBool::new(false),
        trigger_press_id: AtomicU64::new(0),
        trigger_companion_seen: AtomicU64::new(0),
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
        tx: parking_lot::Mutex::new(tx),
    });
    let stop = Arc::new(platform::StopSignal::new());

    let thread_shared = Arc::clone(&shared);
    let thread_stop = Arc::clone(&stop);
    let (status_tx, status_rx) = mpsc::channel::<Result<(), HotkeyInstallError>>();
    let (ack_tx, ack_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let startup = StartupChannel { status_tx, ack_rx };
    let thread = std::thread::Builder::new()
        .name("openless-hotkey-win-ll-hook".into())
        .spawn(move || {
            let _done = done_tx;
            run_listen_loop(thread_shared, thread_stop, cancel_tx, startup);
        })
        .map_err(|e| install_error("spawn_failed", format!("hotkey 线程启动失败: {e}")))?;

    let status = status_rx.recv_timeout(timeout);
    drop(status_rx);
    let handle = finish_listener_startup(
        status,
        ack_tx,
        &stop,
        ListenerHandle { thread, done_rx },
        LISTENER_EXIT_TIMEOUT,
    )?;
    Ok(ListenerThread {
        shared,
        stop,
        handle,
    })
}

fn interrupt_held_trigger(shared: &Shared) {
    let at = Instant::now();
    let tx = shared.tx.lock();
    let press_id = shared
        .trigger_press_id
        .swap(0, std::sync::atomic::Ordering::SeqCst);
    shared
        .trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if press_id == 0 {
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
        send_or_log(&tx, HotkeyEvent::Combined { at, press_id });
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

#[cfg(test)]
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
        .enter_finish_captured
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared.shift_gesture.lock().reset();
    shared.skip_style_gesture.lock().reset();
}

fn active_translation_context(shared: &Shared) -> bool {
    let source = shared.shift_source.read().clone();
    source.is_some_and(|source| source().is_some())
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

fn observe_shift(
    shared: &Shared,
    key: u16,
    shift: bool,
    down: bool,
    other: bool,
) {
    let context = if shared
        .recording_active
        .load(std::sync::atomic::Ordering::SeqCst)
        || shared.translation_trigger.read().is_some()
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
    if let Some(context) =
        shared
            .shift_gesture
            .lock()
            .observe(context, key, shift, down, other, Instant::now())
    {
        send_or_log(&shared.tx.lock(), HotkeyEvent::TranslationShiftTapped(context));
    }
}

fn skip_style_context(_: &Shared) -> Option<(ShiftTranslationContext, HotkeyTrigger)> {
    None
}

fn observe_skip_style(
    shared: &Shared,
    key: u16,
    down: bool,
    other: bool,
) {
    let (context, target) = match skip_style_context(shared) {
        Some((mut context, trigger)) => {
            context.held_recording_key = platform::held_recording_key(shared);
            context.tap_count = 1;
            (Some(context), Some(platform::skip_style_key(trigger)))
        },
        None => (None, None),
    };
    let now = Instant::now();
    let event = shared
        .skip_style_gesture
        .lock()
        .observe(context, key, target == Some(key), down, other, now);
    if let Some(context) = event {
        send_or_log(&shared.tx.lock(), HotkeyEvent::SkipAutoStyleTapped(context));
    }
}

mod platform {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::time::Duration;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW,
        SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION, HHOOK,
        KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLMHF_INJECTED,
        LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL,
        WM_QUIT,
    };

    const _: () = {
        assert!(openless_windows::input_events::LLKHF_INJECTED == LLKHF_INJECTED.0);
        assert!(
            openless_windows::input_events::LLKHF_LOWER_IL_INJECTED == LLKHF_LOWER_IL_INJECTED.0
        );
        assert!(openless_windows::input_events::LLMHF_INJECTED == LLMHF_INJECTED);
        assert!(
            openless_windows::input_events::LLMHF_LOWER_IL_INJECTED == LLMHF_LOWER_IL_INJECTED
        );
    };

    use openless_windows::input_events::{classify_modifier_edge, ModifierEdgeAction};
    use super::{
        esc_exclusive, install_error, reset_shared_held_state, send_cancel_or_log, send_or_log,
        start_listener_thread, update_shared_modifier_shortcuts, wait_and_join_bounded,
        HotkeyAdapter, HotkeyEvent, ListenerHandle, Shared, StartupChannel,
    };
    use crate::types::{HotkeyAdapterKind, HotkeyBinding, HotkeyInstallError, HotkeyTrigger};

    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;

    const VK_RETURN: u32 = 0x0D;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_SHIFT: u32 = 0x10;
    const VK_CONTROL: u32 = 0x11;
    const VK_MENU: u32 = 0x12;
    const VK_CAPITAL: u32 = 0x14;
    const VK_LSHIFT: u32 = 0xA0;
    const VK_RSHIFT: u32 = 0xA1;
    const VK_LCONTROL: u32 = 0xA2;
    const VK_RCONTROL: u32 = 0xA3;
    const VK_LMENU: u32 = 0xA4;
    const VK_RMENU: u32 = 0xA5;
    const VK_RWIN: u32 = 0x5C;
    const VK_LWIN: u32 = 0x5B;
    const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;
    thread_local! {
        static HOOK_CONTEXT: Cell<*mut CallbackContext> = const { Cell::new(std::ptr::null_mut()) };
    }

    pub(crate) struct StopSignal {
        stopped: AtomicBool,
        thread_id: parking_lot::Mutex<Option<u32>>,
    }

    impl StopSignal {
        pub(crate) fn new() -> Self {
            Self {
                stopped: AtomicBool::new(false),
                thread_id: parking_lot::Mutex::new(None),
            }
        }

        pub(crate) fn is_stopped(&self) -> bool {
            self.stopped.load(Ordering::SeqCst)
        }

        pub(crate) fn activate_thread_id(&self, thread_id: u32) -> bool {
            let mut slot = self.thread_id.lock();
            if self.stopped.load(Ordering::SeqCst) {
                return false;
            }
            *slot = Some(thread_id);
            true
        }

        pub(crate) fn clear_thread_id(&self) {
            *self.thread_id.lock() = None;
        }

        pub(crate) fn request_stop(&self) {
            let _ = self.request_stop_with(post_quit_message);
        }

        pub(crate) fn request_stop_with(&self, post_quit: impl FnOnce(u32) -> bool) -> bool {
            self.stopped.store(true, Ordering::SeqCst);
            let mut slot = self.thread_id.lock();
            if let Some(thread_id) = slot.take() {
                post_quit(thread_id)
            } else {
                true
            }
        }
    }

    fn post_quit_message(thread_id: u32) -> bool {
        unsafe {
            match PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) {
                Ok(()) => true,
                Err(err) => {
                    log::warn!("[hotkey] Windows hook 退出消息发送失败: {err}");
                    false
                }
            }
        }
    }

    pub(super) fn shutdown_listener(
        stop: &StopSignal,
        handle: ListenerHandle,
        exit_timeout: Duration,
        post_quit: impl FnOnce(u32) -> bool,
    ) {
        if !stop.request_stop_with(post_quit) {
            if matches!(
                handle.done_rx.try_recv(),
                Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected)
            ) {
                if handle.thread.thread().id() != std::thread::current().id() {
                    if handle.thread.join().is_err() {
                        log::error!("[hotkey] Windows hook 线程退出时发生 panic");
                    }
                } else {
                    log::warn!("[hotkey] Windows hook 尝试在自身线程上 join");
                }
            } else {
                log::error!("[hotkey] Windows hook 退出唤醒失败，跳过阻塞 join");
            }
            return;
        }
        wait_and_join_bounded(handle, exit_timeout);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ListenerStage {
        Installing,
        Installed,
        Entered,
    }

    struct ListenerGuard<'a, F: FnOnce(ListenerStage)> {
        stop: &'a StopSignal,
        stage: ListenerStage,
        cleanup: Option<F>,
    }

    impl<F: FnOnce(ListenerStage)> Drop for ListenerGuard<'_, F> {
        fn drop(&mut self) {
            // Clear the published thread id before unhooking/exiting so shutdown()
            // cannot race PostThreadMessageW against a recycled Windows thread id.
            self.stop.clear_thread_id();
            if let Some(cleanup) = self.cleanup.take() {
                cleanup(self.stage);
            }
        }
    }

    fn run_guarded_listener(
        stop: &StopSignal,
        startup: StartupChannel,
        thread_id: u32,
        install: impl FnOnce() -> Result<(), HotkeyInstallError>,
        cleanup: impl FnOnce(ListenerStage),
        run_message_loop: impl FnOnce(),
    ) {
        let mut guard = ListenerGuard {
            stop,
            stage: ListenerStage::Installing,
            cleanup: Some(cleanup),
        };
        if let Err(err) = install() {
            drop(guard);
            startup.report_error(err);
            return;
        }
        guard.stage = ListenerStage::Installed;
        if !startup.ready_and_wait(stop) || !stop.activate_thread_id(thread_id) {
            return;
        }
        guard.stage = ListenerStage::Entered;
        run_message_loop();
    }

    unsafe fn unhook_installed_hooks(ctx: &CallbackContext) {
        let hook = ctx.hook.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(hook) = hook {
            if let Err(err) = UnhookWindowsHookEx(hook) {
                log::warn!("[hotkey] Windows keyboard hook 卸载失败: {err}");
            }
        }
        let mouse = ctx
            .mouse_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mouse) = mouse {
            if let Err(err) = UnhookWindowsHookEx(mouse) {
                log::warn!("[hotkey] Windows mouse hook 卸载失败: {err}");
            }
        }
    }

    pub fn start_adapter(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
    ) -> Result<Box<dyn HotkeyAdapter>, HotkeyInstallError> {
        let listener = start_listener_thread(
            binding,
            tx,
            cancel_tx,
            super::LISTENER_STARTUP_TIMEOUT,
            run_listen_loop,
        )?;
        Ok(Box::new(WindowsHotkeyAdapter {
            shared: listener.shared,
            stop: listener.stop,
            thread: parking_lot::Mutex::new(Some(listener.handle)),
        }))
    }

    struct WindowsHotkeyAdapter {
        shared: Arc<Shared>,
        stop: Arc<StopSignal>,
        thread: parking_lot::Mutex<Option<ListenerHandle>>,
    }

    impl HotkeyAdapter for WindowsHotkeyAdapter {
        fn kind(&self) -> HotkeyAdapterKind {
            HotkeyAdapterKind::WindowsLowLevel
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

        fn set_recording_active(&self, active: bool) {
            set_shared_recording_active(&self.shared, active);
        }

        fn shutdown(&self) {
            reset_shared_held_state(&self.shared);
            let Some(handle) = self.thread.lock().take() else {
                return;
            };
            shutdown_listener(
                &self.stop,
                handle,
                super::LISTENER_EXIT_TIMEOUT,
                post_quit_message,
            );
        }
    }

    struct CallbackContext {
        shared: Arc<Shared>,
        cancel_tx: Sender<()>,
        hook: std::sync::Mutex<Option<HHOOK>>,
        mouse_hook: std::sync::Mutex<Option<HHOOK>>,
    }

    fn run_listen_loop(
        shared: Arc<Shared>,
        stop: Arc<StopSignal>,
        cancel_tx: Sender<()>,
        startup: StartupChannel,
    ) {
        let thread_id = unsafe { GetCurrentThreadId() };
        let context = Box::into_raw(Box::new(CallbackContext {
            shared,
            cancel_tx,
            hook: std::sync::Mutex::new(None),
            mouse_hook: std::sync::Mutex::new(None),
        }));
        HOOK_CONTEXT.set(context);
        let mut _activity_monitor = None;

        run_guarded_listener(
            &stop,
            startup,
            thread_id,
            || unsafe {
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let hook = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(low_level_keyboard_proc),
                    None,
                    0,
                )
                .map_err(|err| {
                    install_error(
                        "hook_install_failed",
                        format!("Windows low-level keyboard hook 安装失败: {err}"),
                    )
                })?;
                *(*context).hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
                let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0)
                    .map_err(|error| {
                        install_error("mouse_hook_install_failed", error.to_string())
                    })?;
                *(*context)
                    .mouse_hook
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(mouse);
                Ok(())
            },
            |stage| unsafe {
                unhook_installed_hooks(&*context);
                match stage {
                    ListenerStage::Installing => {}
                    ListenerStage::Installed => {
                        super::reset_shared_held_state(&(*context).shared);
                    }
                    ListenerStage::Entered => {
                        release_held_inputs(&(*context).shared);
                    }
                }
                HOOK_CONTEXT.set(std::ptr::null_mut());
                let _ = Box::from_raw(context);
            },
            || unsafe {
                log::info!("[hotkey] Windows low-level keyboard hook 已启动");
                _activity_monitor =
                    Some(openless_core::dictation_references::InputMonitorLease::new());
                let mut message = MSG::default();
                while !stop.is_stopped() {
                    let result = GetMessageW(&mut message, None, 0, 0).0;
                    if result == -1 {
                        log::error!("[hotkey] Windows GetMessageW 返回错误，hook 线程退出");
                        break;
                    }
                    if result == 0 {
                        log::warn!("[hotkey] Windows hook 消息循环收到退出消息");
                        break;
                    }
                    let _ = TranslateMessage(&message);
                    let _ = DispatchMessageW(&message);
                }
            },
        );
    }

    fn release_held_inputs(shared: &Shared) {
        reset_shared_held_state(shared);
        crate::mouse_dictation::release();
        crate::side_aware_combo::release_held_state();
    }

    fn set_shared_recording_active(shared: &Shared, active: bool) {
        shared.recording_active.store(active, Ordering::SeqCst);
        shared.enter_finish_captured.store(false, Ordering::SeqCst);
        shared.shift_gesture.lock().reset();
        shared.skip_style_gesture.lock().reset();
        if active {
            release_held_inputs(shared);
        }
    }

    fn dispatch_mouse_event(ctx: &CallbackContext, message: usize) {
        let (key, down) = match message {
            0x0201 | 0x0202 => (500, message == 0x0201),
            0x0204 | 0x0205 => (501, message == 0x0204),
            0x0207 | 0x0208 => (502, message == 0x0207),
            0x020B | 0x020C => (503, message == 0x020B),
            0x020A | 0x020E => {
                ctx.shared.shift_gesture.lock().invalidate();
                ctx.shared.skip_style_gesture.lock().invalidate();
                if !ctx.shared.recording_active.load(Ordering::SeqCst) {
                    note_pointer_companion(ctx);
                }
                return;
            }
            _ => return,
        };
        super::observe_shift(&ctx.shared, key, false, down, false);
        super::observe_skip_style(&ctx.shared, key, down, false);
        if down && !ctx.shared.recording_active.load(Ordering::SeqCst) {
            note_pointer_companion(ctx);
        }
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code == HC_ACTION as i32 && lparam.0 != 0 {
            let mouse = *(lparam.0 as *const MSLLHOOKSTRUCT);
            if openless_windows::input_events::is_injected_mouse_flags(mouse.flags) {
                return CallNextHookEx(None, code, wparam, lparam);
            }
            let dragging = wparam.0 == 0x0200
                && [0x01, 0x02]
                    .iter()
                    .any(|key| windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(*key) < 0);
            if dragging || matches!(wparam.0, 0x0201 | 0x0204 | 0x0207 | 0x020B) {
                openless_core::dictation_references::note_input_activity();
            }
            if let Some(ctx) = callback_context() {
                dispatch_mouse_event(ctx, wparam.0);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    unsafe extern "system" fn low_level_keyboard_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code == HC_ACTION as i32 && lparam.0 != 0 {
            let keyboard = *(lparam.0 as *const KBDLLHOOKSTRUCT);
            if openless_windows::input_events::is_injected_keyboard_flags(keyboard.flags.0) {
                return CallNextHookEx(None, code, wparam, lparam);
            }
            if let Some(ctx) = callback_context() {
                let extended = keyboard.flags.0 & LLKHF_EXTENDED.0 != 0;
                let vk_code = crate::side_aware_combo::normalize_windows_vk(
                    keyboard.vkCode,
                    keyboard.scanCode,
                    extended,
                );
                let down = matches!(wparam.0, WM_KEYDOWN | WM_SYSKEYDOWN);
                if down {
                    openless_core::dictation_references::note_input_activity();
                }
                if down || matches!(wparam.0, WM_KEYUP | WM_SYSKEYUP) {
                    let key = match (vk_code, extended) {
                        (0x26, true) => Some(crate::capsule_style_menu::Key::ArrowUp),
                        (0x28, true) => Some(crate::capsule_style_menu::Key::ArrowDown),
                        (0x0D, false) => Some(crate::capsule_style_menu::Key::Enter),
                        (0x1B, false) => Some(crate::capsule_style_menu::Key::Escape),
                        _ => None,
                    };
                    if let Some(key) = key {
                        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                        let modified = [
                            VK_LCONTROL,
                            VK_RCONTROL,
                            VK_LMENU,
                            VK_RMENU,
                            VK_LWIN,
                            VK_RWIN,
                            VK_LSHIFT,
                            VK_RSHIFT,
                        ]
                        .into_iter()
                        .any(|vk| GetAsyncKeyState(vk as i32) < 0);
                        let repeat = down && GetAsyncKeyState(vk_code as i32) < 0;
                        if crate::capsule_style_menu::key(key, down, repeat, modified) {
                            return LRESULT(1);
                        }
                    }
                }
                let key_already_down = down
                    && windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(
                        keyboard.vkCode as i32,
                    ) < 0;
                if dispatch_keyboard_event(ctx, vk_code, wparam.0, key_already_down, extended) {
                    return LRESULT(1);
                }
            }
        }

        CallNextHookEx(None, code, wparam, lparam)
    }

    unsafe fn callback_context<'a>() -> Option<&'a CallbackContext> {
        let ptr = HOOK_CONTEXT.get();
        if ptr.is_null() {
            None
        } else {
            Some(&*ptr)
        }
    }

    pub(super) fn held_recording_key(shared: &Shared) -> Option<u16> {
        super::held_recording_trigger(shared).map(|trigger| trigger_to_vk_code(trigger) as u16)
    }

    pub(super) fn skip_style_key(trigger: HotkeyTrigger) -> u16 {
        trigger_to_vk_code(trigger) as u16
    }

    #[derive(Clone, Copy)]
    struct KeyEdge {
        vk: u32,
        pressed: bool,
        already_down: bool,
        extended: bool,
    }

    fn dispatch_keyboard_event(
        ctx: &CallbackContext,
        vk_code: u32,
        message: usize,
        key_already_down: bool,
        extended: bool,
    ) -> bool {
        let pressed = match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => true,
            WM_KEYUP | WM_SYSKEYUP => false,
            _ => return false,
        };
        if ctx.shared.recording_active.load(Ordering::SeqCst) {
            let trigger = ctx.shared.binding.read().trigger;
            if pressed
                && trigger != HotkeyTrigger::Custom
                && vk_code == trigger_to_vk_code(trigger)
                && !key_already_down
            {
                log::info!(
                    "[hotkey] Windows trigger skipped while shortcut recording active vk={vk_code}"
                );
            }
            return false;
        }
        let combo_consumed = crate::combo_hotkey::dispatch_physical(vk_code, pressed);
        dispatch_non_recording_event(
            ctx,
            KeyEdge {
                vk: vk_code,
                pressed,
                already_down: key_already_down,
                extended,
            },
            combo_consumed,
        )
    }

    fn dispatch_non_recording_event(
        ctx: &CallbackContext,
        edge: KeyEdge,
        combo_consumed: bool,
    ) -> bool {
        if combo_consumed {
            if edge.pressed {
                ctx.shared.shift_gesture.lock().invalidate();
                ctx.shared.skip_style_gesture.lock().invalidate();
                if !is_modifier_vk(edge.vk) {
                    crate::side_aware_combo::handle_companion_key_down();
                    note_companion_key_down(ctx);
                } else if is_toggle_companion_modifier(ctx, edge.vk) {
                    note_companion_key_down(ctx);
                }
            }
            return true;
        }
        let vk_code = edge.vk;
        let pressed = edge.pressed;
        let other = edge.already_down
            || unsafe {
                use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                let controller = held_recording_key(&ctx.shared);
                [
                    VK_LCONTROL,
                    VK_RCONTROL,
                    VK_LMENU,
                    VK_RMENU,
                    VK_LWIN,
                    VK_RWIN,
                    1,
                    2,
                    4,
                    5,
                    6,
                ]
                .into_iter()
                .any(|key| Some(key as u16) != controller && GetAsyncKeyState(key as i32) < 0)
            };
        super::observe_shift(
            &ctx.shared,
            vk_code as u16,
            matches!(vk_code, VK_SHIFT | VK_LSHIFT | VK_RSHIFT),
            pressed,
            other,
        );
        let target = super::skip_style_context(&ctx.shared).map(|(_, trigger)| skip_style_key(trigger));
        let controller = held_recording_key(&ctx.shared);
        let style_other = edge.already_down
            || unsafe {
                use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                [VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN, VK_LSHIFT, VK_RSHIFT, 1, 2, 4, 5, 6]
                    .into_iter().any(|key| Some(key as u16) != target && Some(key as u16) != controller
                        && GetAsyncKeyState(key as i32) < 0)
            };
        super::observe_skip_style(&ctx.shared, vk_code as u16, pressed, style_other);

        if vk_code == VK_ESCAPE && pressed {
            crate::side_aware_combo::handle_companion_key_down();
            note_companion_key_down(ctx);
            send_cancel_or_log(&ctx.cancel_tx);
            return esc_exclusive();
        }

        if crate::side_aware_combo::platform::dispatch_vk(vk_code, pressed) {
            if pressed {
                crate::side_aware_combo::handle_companion_key_down();
                note_companion_key_down(ctx);
            }
            return true;
        }

        if handle_enter_finish_key(ctx, edge, any_modifier_physically_down()) {
            return true;
        }

        if pressed {
            if !is_modifier_vk(vk_code) {
                crate::side_aware_combo::handle_companion_key_down();
                note_companion_key_down(ctx);
            } else if is_toggle_companion_modifier(ctx, vk_code) {
                note_companion_key_down(ctx);
            }
        }

        let qa_trigger = *ctx.shared.qa_trigger.read();
        let selection_polish_trigger = *ctx.shared.selection_polish_trigger.read();
        let translation_trigger = *ctx.shared.translation_trigger.read();
        let swallow_optional = handle_optional_modifier_trigger(
            ctx,
            edge,
            qa_trigger,
            &ctx.shared.qa_trigger_held,
            HotkeyEvent::QaShortcutPressed,
            None,
        ) | handle_optional_modifier_trigger(
            ctx,
            edge,
            selection_polish_trigger,
            &ctx.shared.selection_polish_trigger_held,
            HotkeyEvent::SelectionPolishShortcutPressed,
            Some(HotkeyEvent::SelectionPolishShortcutReleased),
        ) | handle_translation_modifier_trigger(ctx, edge, translation_trigger);
        if swallow_optional {
            return true;
        }

        let (trigger, mode) = {
            let binding = ctx.shared.binding.read();
            (binding.trigger, binding.mode)
        };
        if trigger == HotkeyTrigger::Custom {
            return false;
        }
        if vk_code != trigger_to_vk_code(trigger) {
            return false;
        }

        let other_modifier_blocked = pressed
            && !edge.already_down
            && is_single_modifier_trigger(trigger)
            && mode == crate::types::HotkeyMode::Toggle
            && other_modifier_physically_down(trigger);
        let tx = ctx.shared.tx.lock();
        let held = ctx.shared.trigger_press_id.load(Ordering::SeqCst) != 0;
        match classify_modifier_edge(held, pressed, edge.already_down, !other_modifier_blocked) {
            ModifierEdgeAction::PassThrough => false,
            ModifierEdgeAction::Swallow => true,
            ModifierEdgeAction::Press => {
                let press_id = super::next_press_id();
                ctx.shared
                    .trigger_press_id
                    .store(press_id, Ordering::SeqCst);
                ctx.shared.trigger_held.store(true, Ordering::SeqCst);
                ctx.shared
                    .trigger_companion_seen
                    .store(0, Ordering::SeqCst);
                log::info!("[hotkey] Windows trigger pressed vk={vk_code}");
                send_or_log(
                    &tx,
                    HotkeyEvent::Pressed {
                        at: std::time::Instant::now(),
                        press_id,
                    },
                );
                true
            }
            ModifierEdgeAction::Release => {
                let press_id = ctx.shared.trigger_press_id.swap(0, Ordering::SeqCst);
                ctx.shared.trigger_held.store(false, Ordering::SeqCst);
                if press_id != 0 {
                    let combined = ctx
                        .shared
                        .trigger_companion_seen
                        .swap(0, Ordering::SeqCst)
                        == press_id;
                    log::info!("[hotkey] Windows trigger released vk={vk_code}");
                    send_or_log(
                        &tx,
                        HotkeyEvent::Released {
                            at: std::time::Instant::now(),
                            press_id,
                            combined,
                        },
                    );
                    true
                } else {
                    false
                }
            }
        }
    }

    fn is_single_modifier_trigger(trigger: HotkeyTrigger) -> bool {
        !matches!(
            trigger,
            HotkeyTrigger::Custom | HotkeyTrigger::MediaPlayPause
        )
    }

    fn should_abort_trigger_on_pointer(ctx: &CallbackContext) -> bool {
        let binding = ctx.shared.binding.read();
        is_single_modifier_trigger(binding.trigger)
            && binding.mode == crate::types::HotkeyMode::Toggle
    }

    fn is_toggle_companion_modifier(ctx: &CallbackContext, vk_code: u32) -> bool {
        let binding = ctx.shared.binding.read();
        is_single_modifier_trigger(binding.trigger)
            && binding.mode == crate::types::HotkeyMode::Toggle
            && vk_code != trigger_to_vk_code(binding.trigger)
    }

    fn any_modifier_physically_down() -> bool {
        unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            [
                VK_LCONTROL,
                VK_RCONTROL,
                VK_LMENU,
                VK_RMENU,
                VK_LWIN,
                VK_RWIN,
                VK_LSHIFT,
                VK_RSHIFT,
            ]
            .into_iter()
            .any(|vk| GetAsyncKeyState(vk as i32) < 0)
        }
    }

    fn handle_enter_finish_key(ctx: &CallbackContext, edge: KeyEdge, modified: bool) -> bool {
        if edge.vk != VK_RETURN || edge.extended {
            return false;
        }
        if !edge.pressed {
            return ctx
                .shared
                .enter_finish_captured
                .swap(false, Ordering::AcqRel);
        }
        if ctx.shared.enter_finish_captured.load(Ordering::Acquire) {
            return true;
        }
        if edge.already_down
            || modified
            || ctx.shared.trigger_held.load(Ordering::SeqCst)
        {
            return false;
        }
        let source = ctx.shared.enter_finish_source.read().clone();
        let Some(session_id) = source.and_then(|source| source()) else {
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

    fn other_modifier_physically_down(trigger: HotkeyTrigger) -> bool {
        let own = trigger_to_vk_code(trigger);
        unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            [
                VK_LCONTROL,
                VK_RCONTROL,
                VK_LMENU,
                VK_RMENU,
                VK_LWIN,
                VK_RWIN,
                VK_LSHIFT,
                VK_RSHIFT,
            ]
            .into_iter()
            .any(|vk| vk != own && GetAsyncKeyState(vk as i32) < 0)
        }
    }

    fn note_pointer_companion(ctx: &CallbackContext) {
        crate::side_aware_combo::handle_companion_key_down();
        if should_abort_trigger_on_pointer(ctx) {
            note_companion_key_down(ctx);
        }
    }

    fn note_companion_key_down(ctx: &CallbackContext) {
        let tx = ctx.shared.tx.lock();
        let press_id = ctx.shared.trigger_press_id.load(Ordering::SeqCst);
        if press_id == 0
            || ctx
                .shared
                .trigger_companion_seen
                .compare_exchange(0, press_id, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return;
        }
        log::info!("[hotkey] Windows 触发键与其他键组合按下 —— 撤销本次触发");
        send_or_log(
            &tx,
            HotkeyEvent::Combined {
                at: std::time::Instant::now(),
                press_id,
            },
        );
    }

    fn is_modifier_vk(vk_code: u32) -> bool {
        matches!(
            vk_code,
            VK_SHIFT
                | VK_LSHIFT
                | VK_RSHIFT
                | VK_CONTROL
                | VK_LCONTROL
                | VK_RCONTROL
                | VK_MENU
                | VK_LMENU
                | VK_RMENU
                | VK_LWIN
                | VK_RWIN
                | VK_CAPITAL
        )
    }

    fn handle_optional_modifier_trigger(
        ctx: &CallbackContext,
        edge: KeyEdge,
        trigger: Option<HotkeyTrigger>,
        held: &std::sync::atomic::AtomicBool,
        press_event: HotkeyEvent,
        release_event: Option<HotkeyEvent>,
    ) -> bool {
        let Some(trigger) = trigger else {
            return false;
        };
        if trigger == HotkeyTrigger::Custom || edge.vk != trigger_to_vk_code(trigger) {
            return false;
        }
        let tx = ctx.shared.tx.lock();
        let is_held = held.load(Ordering::SeqCst);
        match classify_modifier_edge(is_held, edge.pressed, edge.already_down, true) {
            ModifierEdgeAction::PassThrough => false,
            ModifierEdgeAction::Swallow => true,
            ModifierEdgeAction::Press => {
                if !held.swap(true, Ordering::SeqCst) {
                    send_or_log(&tx, press_event);
                }
                true
            }
            ModifierEdgeAction::Release => {
                if held.swap(false, Ordering::SeqCst) {
                    if let Some(release_event) = release_event {
                        send_or_log(&tx, release_event);
                    }
                    true
                } else {
                    false
                }
            }
        }
    }

    fn handle_translation_modifier_trigger(
        ctx: &CallbackContext,
        edge: KeyEdge,
        trigger: Option<HotkeyTrigger>,
    ) -> bool {
        let Some(trigger) = trigger else {
            return false;
        };
        if trigger == HotkeyTrigger::Custom || edge.vk != trigger_to_vk_code(trigger) {
            return false;
        }
        let is_held = ctx.shared.translation_trigger_held.load(Ordering::SeqCst);
        let eligible = edge.pressed
            && !is_held
            && !edge.already_down
            && super::active_translation_context(&ctx.shared);
        match classify_modifier_edge(is_held, edge.pressed, edge.already_down, eligible) {
            ModifierEdgeAction::PassThrough => false,
            ModifierEdgeAction::Swallow => true,
            ModifierEdgeAction::Press => {
                let tx = ctx.shared.tx.lock();
                if !ctx
                    .shared
                    .translation_trigger_held
                    .swap(true, Ordering::SeqCst)
                {
                    send_or_log(&tx, HotkeyEvent::TranslationModifierPressed);
                }
                true
            }
            ModifierEdgeAction::Release => ctx
                .shared
                .translation_trigger_held
                .swap(false, Ordering::SeqCst),
        }
    }

    fn trigger_to_vk_code(trigger: HotkeyTrigger) -> u32 {
        match trigger {
            HotkeyTrigger::RightControl => VK_RCONTROL,
            HotkeyTrigger::LeftControl => VK_LCONTROL,
            HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => VK_RMENU,
            HotkeyTrigger::RightCommand => VK_RWIN,
            HotkeyTrigger::LeftCommand => VK_LWIN,
            HotkeyTrigger::LeftShift => VK_LSHIFT,
            HotkeyTrigger::RightShift => VK_RSHIFT,
            HotkeyTrigger::LeftOption => VK_LMENU,
            HotkeyTrigger::Fn => VK_RCONTROL,
            HotkeyTrigger::MediaPlayPause => VK_MEDIA_PLAY_PAUSE,
            HotkeyTrigger::Custom => unreachable!("custom combo hotkeys use ComboHotkeyMonitor"),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use parking_lot::RwLock;
        use std::sync::atomic::{AtomicBool, AtomicU64};
        use std::sync::mpsc;

        fn shared(trigger: HotkeyTrigger) -> (Arc<Shared>, mpsc::Receiver<HotkeyEvent>) {
            let (tx, rx) = mpsc::channel();
            (
                Arc::new(Shared {
                    binding: RwLock::new(HotkeyBinding {
                        trigger,
                        mode: crate::types::HotkeyMode::Toggle,
                        keys: None,
                    }),
                    trigger_held: AtomicBool::new(false),
                    trigger_press_id: AtomicU64::new(0),
                    trigger_companion_seen: AtomicU64::new(0),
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
                    tx: parking_lot::Mutex::new(tx),
                }),
                rx,
            )
        }

        fn callback_context(
            shared: (Arc<Shared>, mpsc::Receiver<HotkeyEvent>),
        ) -> (CallbackContext, mpsc::Receiver<HotkeyEvent>) {
            let (shared, rx) = shared;
            let (cancel_tx, _cancel_rx) = mpsc::channel();
            (
                CallbackContext {
                    shared,
                    cancel_tx,
                    hook: std::sync::Mutex::new(None),
                    mouse_hook: std::sync::Mutex::new(None),
                },
                rx,
            )
        }

        fn dispatch_keyboard_event(ctx: &CallbackContext, vk_code: u32, message: usize) -> bool {
            super::dispatch_keyboard_event(ctx, vk_code, message, false, false)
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
        fn windows_hook_context_belongs_to_its_listener_thread() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (ctx, _) = callback_context(shared(HotkeyTrigger::RightControl));
            let mut ctx = Box::new(ctx);
            HOOK_CONTEXT.set(&mut *ctx);
            let other_thread_has_no_context =
                std::thread::spawn(|| unsafe { super::callback_context().is_none() })
                    .join()
                    .unwrap();
            HOOK_CONTEXT.set(std::ptr::null_mut());
            assert!(
                other_thread_has_no_context,
                "another listener must never see this hook's context"
            );
        }

        #[test]
        fn windows_shift_trigger_keeps_both_recording_edges() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            for (trigger, key) in [
                (HotkeyTrigger::LeftShift, VK_LSHIFT),
                (HotkeyTrigger::RightShift, VK_RSHIFT),
            ] {
                let (ctx, rx) = callback_context(shared(trigger));
                assert!(dispatch_keyboard_event(&ctx, key, WM_KEYDOWN));
                assert!(dispatch_keyboard_event(&ctx, key, WM_KEYUP));
                let events: Vec<_> = rx
                    .try_iter()
                    .filter(|event| !matches!(event, HotkeyEvent::TranslationModifierPressed))
                    .collect();
                assert!(matches!(
                    events.as_slice(),
                    [HotkeyEvent::Pressed { .. }, HotkeyEvent::Released { .. }]
                ));
            }
        }

        #[test]
        fn windows_shortcut_recording_passes_bound_keys_to_the_frontend() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (state, rx) = shared(HotkeyTrigger::LeftControl);
            state.recording_active.store(true, Ordering::SeqCst);
            let (ctx, rx) = callback_context((Arc::clone(&state), rx));
            assert!(!dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYUP));
            assert!(rx.try_recv().is_err());
            state.recording_active.store(false, Ordering::SeqCst);
            assert!(dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYUP));
            assert_eq!(rx.try_iter().count(), 2);
        }

        #[test]
        #[ignore = "interactive Windows smoke: verifies injected Ctrl keys do not trigger real hooks"]
        fn windows_multiple_native_monitors_survive_independent_shutdown() {
            use crate::hotkey::HotkeyMonitor;
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
            };

            let start = |trigger| {
                let (tx, rx) = mpsc::channel();
                let (cancel_tx, _) = mpsc::channel();
                let monitor = HotkeyMonitor::start(
                    HotkeyBinding {
                        trigger,
                        mode: crate::types::HotkeyMode::Hold,
                        keys: None,
                    },
                    tx,
                    cancel_tx,
                )
                .unwrap();
                (monitor, rx)
            };
            let inject_and_expect_ignored = |key: u32, rx: &mpsc::Receiver<HotkeyEvent>| {
                let input = |flags| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(key as u16),
                            dwFlags: flags,
                            ..Default::default()
                        },
                    },
                };
                assert_eq!(
                    unsafe {
                        SendInput(
                            &[input(Default::default()), input(KEYEVENTF_KEYUP)],
                            std::mem::size_of::<INPUT>() as i32,
                        )
                    },
                    2
                );
                assert_eq!(
                    rx.recv_timeout(std::time::Duration::from_millis(200)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                );
            };
            let (dictation, dictation_rx) = start(HotkeyTrigger::RightControl);
            let (agent, agent_rx) = start(HotkeyTrigger::LeftControl);
            inject_and_expect_ignored(VK_RCONTROL, &dictation_rx);
            assert!(agent_rx.try_recv().is_err());
            inject_and_expect_ignored(VK_LCONTROL, &agent_rx);
            assert!(dictation_rx.try_recv().is_err());
            drop(agent);
            assert_eq!(
                agent_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            inject_and_expect_ignored(VK_RCONTROL, &dictation_rx);
            let (replacement, replacement_rx) = start(HotkeyTrigger::LeftControl);
            inject_and_expect_ignored(VK_LCONTROL, &replacement_rx);
            drop(dictation);
            assert_eq!(
                dictation_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            inject_and_expect_ignored(VK_LCONTROL, &replacement_rx);
            drop(replacement);
            assert_eq!(
                replacement_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }

        #[test]
        fn skip_auto_style_windows_modifier_fallback_never_consumes_or_toggles() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (shared, rx) = shared(HotkeyTrigger::RightControl);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.skip_style_source.write() =
                Some(Arc::new(move || Some((context, HotkeyTrigger::LeftOption))));
            let (ctx, rx) = callback_context((shared.clone(), rx));
            assert!(!dispatch_keyboard_event(&ctx, VK_LMENU, WM_SYSKEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_LMENU, WM_SYSKEYUP));
            assert!(rx.try_recv().is_err());
            for companion in [0x43, 0x09, VK_RMENU] {
                for (key, message) in [(VK_LMENU, WM_SYSKEYDOWN),
                    (companion, WM_SYSKEYDOWN), (companion, WM_SYSKEYUP),
                    (VK_LMENU, WM_SYSKEYUP)] {
                    assert!(!dispatch_keyboard_event(&ctx, key, message));
                }
                assert!(rx.try_recv().is_err());
            }
            assert!(!dispatch_keyboard_event(&ctx, VK_RMENU, WM_SYSKEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_RMENU, WM_SYSKEYUP));
            assert!(rx.try_recv().is_err());
            shared.skip_style_gesture.lock().reset();
            assert!(!dispatch_keyboard_event(&ctx, VK_LMENU, WM_SYSKEYDOWN));
            *shared.skip_style_source.write() = None;
            assert!(!dispatch_keyboard_event(&ctx, VK_LMENU, WM_SYSKEYUP));
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn windows_release_carries_combo_verdict_even_when_abort_bridge_has_not_drained() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::RightControl));
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP);
            let events = drain(&rx);
            let [HotkeyEvent::Pressed { press_id, .. }, HotkeyEvent::Combined {
                press_id: combined_id,
                ..
            }, HotkeyEvent::Released {
                press_id: released_id,
                combined: true,
                ..
            }] = events.as_slice()
            else {
                panic!("expected Pressed, Combined, Released(combined: true), got {events:?}");
            };
            assert_eq!(*combined_id, *press_id);
            assert_eq!(*released_id, *press_id);
        }

        #[test]
        fn windows_modifier_edges_are_deduped_from_mock_hook_events() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(shared);

            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));

            let events = drain(&rx);
            assert_eq!(edge_names(events.clone()), vec!["pressed", "released"]);
            let [HotkeyEvent::Pressed {
                press_id: pressed_id,
                ..
            }, HotkeyEvent::Released {
                press_id: released_id,
                ..
            }] = events.as_slice()
            else {
                panic!("expected one paired Windows press/release generation")
            };
            assert_ne!(*pressed_id, 0);
            assert_eq!(pressed_id, released_id);
        }

        #[test]
        fn windows_unrelated_key_does_not_trigger_configured_modifier() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(shared);

            assert!(!dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, 0x41, WM_KEYUP));
            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn windows_modifier_edges_ignore_unrelated_keys_and_reemit_after_release() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(shared);

            assert!(!dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));

            assert_eq!(
                edge_names(drain(&rx)),
                vec!["pressed", "released", "pressed"]
            );
        }

        #[test]
        fn windows_optional_modifier_shortcuts_use_independent_latches() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (shared, rx) = shared(HotkeyTrigger::RightControl);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            *shared.qa_trigger.write() = Some(HotkeyTrigger::RightCommand);
            *shared.translation_trigger.write() = Some(HotkeyTrigger::LeftOption);
            *shared.shift_source.write() = Some(Arc::new(move || Some(context)));
            let (ctx, rx) = callback_context((shared, rx));

            dispatch_keyboard_event(&ctx, VK_RWIN, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RWIN, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RWIN, WM_KEYUP);
            dispatch_keyboard_event(&ctx, VK_RWIN, WM_KEYDOWN);

            assert_eq!(
                drain(&rx),
                vec![
                    HotkeyEvent::QaShortcutPressed,
                    HotkeyEvent::TranslationModifierPressed,
                    HotkeyEvent::QaShortcutPressed,
                ]
            );
        }

        #[test]
        fn windows_translation_modifier_requires_active_dictation_and_suppresses_shift_tap() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let active = Arc::new(AtomicBool::new(false));
            let active_flag = Arc::clone(&active);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            let (shared, rx) = shared(HotkeyTrigger::Custom);
            *shared.translation_trigger.write() = Some(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context((Arc::clone(&shared), rx));

            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(drain(&rx).is_empty());

            *shared.shift_source.write() =
                Some(Arc::new(move || active_flag.load(Ordering::SeqCst).then_some(context)));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(drain(&rx).is_empty());

            active.store(true, Ordering::SeqCst);
            assert!(!dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYUP));
            assert!(drain(&rx).is_empty());

            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            active.store(false, Ordering::SeqCst);
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert_eq!(drain(&rx), vec![HotkeyEvent::TranslationModifierPressed]);
        }

        #[test]
        fn windows_reset_after_companion_abort_emits_release_without_duplicate_combined() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::RightControl));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            let press_id = match rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected press, got {other:?}"),
            };
            assert!(!dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN));
            assert!(matches!(
                rx.recv().unwrap(),
                HotkeyEvent::Combined {
                    press_id: combined_id,
                    ..
                } if combined_id == press_id
            ));

            super::super::reset_shared_held_state(&ctx.shared);
            assert!(matches!(
                rx.recv().unwrap(),
                HotkeyEvent::Released {
                    press_id: released_id,
                    combined: true,
                    ..
                } if released_id == press_id
            ));
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn windows_dispatch_ignores_non_key_edge_messages() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::RightControl));
            assert!(!dispatch_keyboard_event(&ctx, VK_RCONTROL, 0x0102));
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn windows_right_control_routes_only_to_selection_polish_action() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (shared, rx) = shared(HotkeyTrigger::Custom);
            *shared.selection_polish_trigger.write() = Some(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context((shared, rx));

            dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN);

            assert_eq!(
                drain(&rx),
                vec![
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    HotkeyEvent::SelectionPolishShortcutReleased,
                    HotkeyEvent::SelectionPolishShortcutPressed,
                ]
            );
        }

        #[test]
        fn windows_option_triggers_keep_left_and_right_alt_separate() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let left_shared = shared(HotkeyTrigger::LeftOption);
            let (left_ctx, left_rx) = callback_context(left_shared);

            assert!(!dispatch_keyboard_event(&left_ctx, VK_RMENU, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&left_ctx, VK_LMENU, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&left_ctx, VK_LMENU, WM_KEYUP));
            assert_eq!(edge_names(drain(&left_rx)), vec!["pressed", "released"]);

            let right_option_shared = shared(HotkeyTrigger::RightOption);
            let (right_option_ctx, right_option_rx) = callback_context(right_option_shared);
            assert!(!dispatch_keyboard_event(
                &right_option_ctx,
                VK_LMENU,
                WM_KEYDOWN
            ));
            assert!(dispatch_keyboard_event(
                &right_option_ctx,
                VK_RMENU,
                WM_KEYDOWN
            ));
            assert_eq!(edge_names(drain(&right_option_rx)), vec!["pressed"]);

            let right_alt_shared = shared(HotkeyTrigger::RightAlt);
            let (right_alt_ctx, right_alt_rx) = callback_context(right_alt_shared);
            assert!(!dispatch_keyboard_event(
                &right_alt_ctx,
                VK_LMENU,
                WM_KEYDOWN
            ));
            assert!(dispatch_keyboard_event(
                &right_alt_ctx,
                VK_RMENU,
                WM_KEYDOWN
            ));
            assert_eq!(edge_names(drain(&right_alt_rx)), vec!["pressed"]);
        }

        #[test]
        fn windows_companion_key_down_aborts_trigger_but_modifiers_do_not() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (state, rx) = shared(HotkeyTrigger::LeftOption);
            state.binding.write().mode = crate::types::HotkeyMode::Hold;
            let (ctx, rx) = callback_context((state, rx));

            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            let press_id = match rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected press, got {other:?}"),
            };
            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            assert!(rx.try_recv().is_err());

            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            assert!(matches!(
                rx.recv().unwrap(),
                HotkeyEvent::Combined {
                    press_id: combined_id,
                    ..
                } if combined_id == press_id
            ));
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn windows_toggle_modifier_click_wheel_and_other_modifier_abort_once() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let assert_single_abort = |trigger_vk: u32, trigger: HotkeyTrigger, trigger_fn: fn(&CallbackContext)| {
                let (ctx, rx) = callback_context(shared(trigger));
                dispatch_keyboard_event(&ctx, trigger_vk, WM_KEYDOWN);
                let press_id = match rx.recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected press, got {other:?}"),
                };
                trigger_fn(&ctx);
                dispatch_keyboard_event(&ctx, trigger_vk, WM_KEYUP);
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

            assert_single_abort(VK_LCONTROL, HotkeyTrigger::LeftControl, |ctx| {
                dispatch_mouse_event(ctx, 0x0201);
                dispatch_mouse_event(ctx, 0x020A);
                dispatch_mouse_event(ctx, 0x0202);
            });
            assert_single_abort(VK_LCONTROL, HotkeyTrigger::LeftControl, |ctx| {
                dispatch_mouse_event(ctx, 0x020E);
            });
            assert_single_abort(VK_LCONTROL, HotkeyTrigger::LeftControl, |ctx| {
                dispatch_keyboard_event(ctx, VK_LSHIFT, WM_KEYDOWN);
                dispatch_keyboard_event(ctx, VK_LMENU, WM_KEYDOWN);
                dispatch_keyboard_event(ctx, VK_LSHIFT, WM_KEYUP);
                dispatch_keyboard_event(ctx, VK_LMENU, WM_KEYUP);
            });

            let (hold_state, hold_rx) = shared(HotkeyTrigger::LeftControl);
            hold_state.binding.write().mode = crate::types::HotkeyMode::Hold;
            let (hold_ctx, hold_rx) = callback_context((hold_state, hold_rx));
            dispatch_keyboard_event(&hold_ctx, VK_LCONTROL, WM_KEYDOWN);
            let hold_id = match hold_rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected hold press, got {other:?}"),
            };
            dispatch_mouse_event(&hold_ctx, 0x0201);
            dispatch_mouse_event(&hold_ctx, 0x020A);
            dispatch_keyboard_event(&hold_ctx, VK_LCONTROL, WM_KEYUP);
            assert!(matches!(
                drain(&hold_rx).as_slice(),
                [HotkeyEvent::Released {
                    press_id,
                    combined: false,
                    ..
                }] if *press_id == hold_id
            ));

            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;
            let chord_aborts: [fn(&CallbackContext); 2] = [
                |ctx: &CallbackContext| {
                    dispatch_keyboard_event(ctx, VK_LSHIFT, WM_KEYDOWN);
                    dispatch_keyboard_event(ctx, VK_LMENU, WM_KEYDOWN);
                    dispatch_keyboard_event(ctx, VK_LSHIFT, WM_KEYUP);
                    dispatch_keyboard_event(ctx, VK_LMENU, WM_KEYUP);
                },
                |ctx: &CallbackContext| {
                    dispatch_mouse_event(ctx, 0x020A);
                    dispatch_mouse_event(ctx, 0x0201);
                },
            ];
            for trigger_fn in chord_aborts {
                let (tx, chord_rx) = mpsc::channel();
                let monitor = SideAwareComboMonitor::start(
                    ShortcutBinding {
                        primary: "ModifierChord".into(),
                        modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
                    },
                    tx,
                )
                .expect("start monitor");
                let (ctx, _) = callback_context(shared(HotkeyTrigger::Custom));
                dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN);
                dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYDOWN);
                let press_id = match chord_rx.recv().unwrap() {
                    HotkeyEvent::Pressed { press_id, .. } => press_id,
                    other => panic!("expected chord press, got {other:?}"),
                };
                trigger_fn(&ctx);
                dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYUP);
                let events = drain(&chord_rx);
                let [HotkeyEvent::Combined {
                    press_id: combined_id,
                    ..
                }, HotkeyEvent::Released {
                    press_id: released_id,
                    combined: true,
                    ..
                }] = events.as_slice()
                else {
                    panic!("expected chord Combined then Released(combined: true), got {events:?}");
                };
                assert_eq!(*combined_id, press_id);
                assert_eq!(*released_id, press_id);
                drop(monitor);
            }
        }

        #[test]
        fn windows_recording_mode_clears_side_aware_held_state_and_passes_release() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;

            let (side_tx, side_rx) = mpsc::channel();
            let side_monitor = SideAwareComboMonitor::start(
                ShortcutBinding {
                    primary: "D".into(),
                    modifiers: vec!["cmd-left".into()],
                },
                side_tx,
            )
            .expect("start side monitor");
            let (state, rx) = shared(HotkeyTrigger::Custom);
            let (ctx, _) = callback_context((Arc::clone(&state), rx));

            dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);
            let press_id = match side_rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected side Pressed, got {other:?}"),
            };

            set_shared_recording_active(&state, true);
            assert!(matches!(
                side_rx.try_recv(),
                Ok(HotkeyEvent::Released { press_id: id, .. }) if id == press_id
            ));
            set_shared_recording_active(&state, true);
            assert!(side_rx.try_recv().is_err());
            assert!(!dispatch_keyboard_event(&ctx, 0x44, WM_KEYUP));
            assert!(!dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYUP));
            assert!(side_rx.try_recv().is_err());

            set_shared_recording_active(&state, false);
            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);
            assert!(side_rx.try_recv().is_err());
            drop(side_monitor);

            let (chord_tx, chord_rx) = mpsc::channel();
            let chord_monitor = SideAwareComboMonitor::start(
                ShortcutBinding {
                    primary: "ModifierChord".into(),
                    modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
                },
                chord_tx,
            )
            .expect("start chord monitor");
            dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYDOWN);
            let chord_id = match chord_rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected chord Pressed, got {other:?}"),
            };
            set_shared_recording_active(&state, true);
            let events = drain(&chord_rx);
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
            assert_eq!(*combined_id, chord_id);
            assert_eq!(*released_id, chord_id);
            set_shared_recording_active(&state, true);
            assert!(chord_rx.try_recv().is_err());
            drop(chord_monitor);
        }

        #[test]
        fn windows_escape_while_trigger_held_is_also_a_companion_key() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::LeftOption));

            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_ESCAPE, WM_KEYDOWN);

            let events = drain(&rx);
            let [HotkeyEvent::Pressed { press_id, .. }, HotkeyEvent::Combined {
                press_id: combined_id,
                ..
            }] = events.as_slice()
            else {
                panic!("expected Pressed then Combined, got {events:?}");
            };
            assert_eq!(*combined_id, *press_id);
        }

        #[test]
        fn windows_shift_side_combo_receives_pressed_via_dispatch_keyboard_event() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;

            let (combo_tx, combo_rx) = mpsc::channel();
            let binding = ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["shift-left".into()],
            };
            let monitor =
                SideAwareComboMonitor::start(binding, combo_tx).expect("start monitor");

            let shared = shared(HotkeyTrigger::Custom);
            let (ctx, hotkey_rx) = callback_context(shared);

            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);

            assert!(matches!(
                combo_rx.recv().unwrap(),
                HotkeyEvent::Pressed { .. }
            ));
            assert!(hotkey_rx.try_iter().all(|evt| !matches!(
                evt,
                HotkeyEvent::TranslationShiftTapped(_) | HotkeyEvent::TranslationModifierPressed
            )));

            drop(monitor);
        }

        #[test]
        fn windows_modifier_chord_uses_existing_companion_abort_semantics() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;

            let (tx, rx) = mpsc::channel();
            let binding = ShortcutBinding {
                primary: "ModifierChord".into(),
                modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
            };
            let monitor =
                SideAwareComboMonitor::start(binding, tx).expect("start monitor");

            let shared = shared(HotkeyTrigger::Custom);
            let (ctx, _main_rx) = callback_context(shared);

            dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN);
            assert!(rx.try_recv().is_err());
            dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYDOWN);
            let press_id = match rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected modifier chord Pressed, got {other:?}"),
            };

            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYUP);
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
                panic!("expected single Combined then Released(combined: true), got {events:?}");
            };
            assert_eq!(*combined_id, press_id);
            assert_eq!(*released_id, press_id);

            drop(monitor);
        }

        #[test]
        fn windows_rebind_after_recording_passes_through_unmatched_release_and_repeat() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            for (trigger, key) in [
                (HotkeyTrigger::LeftControl, VK_LCONTROL),
                (HotkeyTrigger::LeftOption, VK_LMENU),
            ] {
                let (state, rx) = shared(trigger);
                state.recording_active.store(true, Ordering::SeqCst);
                let (old_ctx, old_rx) = callback_context((Arc::clone(&state), rx));
                assert!(!super::dispatch_keyboard_event(&old_ctx, key, WM_KEYDOWN, false, false));
                assert!(old_rx.try_recv().is_err());

                // Simulate rebinding to a fresh listener while Ctrl/Alt is still held.
                let (ctx, rx) = callback_context(shared(trigger));
                assert!(!super::dispatch_keyboard_event(&ctx, key, WM_KEYDOWN, true, false));
                assert!(!super::dispatch_keyboard_event(&ctx, key, WM_KEYUP, false, false));
                assert!(drain(&rx).is_empty());

                // A fresh press after release is captured, keeps swallowing repeats
                // even when already_down is set, and releases cleanly once.
                assert!(super::dispatch_keyboard_event(&ctx, key, WM_KEYDOWN, false, false));
                assert!(super::dispatch_keyboard_event(&ctx, key, WM_KEYDOWN, true, false));
                assert!(super::dispatch_keyboard_event(&ctx, key, WM_KEYUP, false, false));
                assert!(!super::dispatch_keyboard_event(&ctx, key, WM_KEYUP, false, false));
                assert_eq!(edge_names(drain(&rx)), vec!["pressed", "released"]);
            }

            let (state, rx) = shared(HotkeyTrigger::Custom);
            *state.qa_trigger.write() = Some(HotkeyTrigger::RightCommand);
            *state.selection_polish_trigger.write() = Some(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context((state, rx));
            for key in [VK_RWIN, VK_RCONTROL] {
                assert!(!super::dispatch_keyboard_event(&ctx, key, WM_KEYDOWN, true, false));
                assert!(!super::dispatch_keyboard_event(&ctx, key, WM_KEYUP, false, false));
            }
            assert!(drain(&rx).is_empty());
            assert!(super::dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN, false, false));
            assert!(super::dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN, true, false));
            assert!(super::dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP, false, false));
            assert!(!super::dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP, false, false));
            assert_eq!(
                drain(&rx),
                vec![
                    HotkeyEvent::SelectionPolishShortcutPressed,
                    HotkeyEvent::SelectionPolishShortcutReleased,
                ]
            );
        }

        #[test]
        fn windows_f13_hold_translation_right_ctrl_before_starting_repeat_stays_passed_through() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            const VK_F13: u32 = 0x7C;
            let active = Arc::new(AtomicBool::new(false));
            let active_flag = Arc::clone(&active);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };
            let (state, rx) = shared(HotkeyTrigger::Custom);
            *state.translation_trigger.write() = Some(HotkeyTrigger::RightControl);
            *state.shift_source.write() =
                Some(Arc::new(move || active_flag.load(Ordering::SeqCst).then_some(context)));
            let (ctx, rx) = callback_context((state, rx));

            // F13 down is consumed; RightCtrl down before Starting passes through.
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_F13, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: true, already_down: false, extended: false },
                false
            ));

            // Starting arrives while RightCtrl is held: its repeat must not be hijacked.
            active.store(true, Ordering::SeqCst);
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: true, already_down: true, extended: false },
                false
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(drain(&rx).is_empty());

            // A fresh RightCtrl press while F13 is held triggers translation and
            // retains its hold across repeats until released, followed by F13 up.
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: true, already_down: false, extended: false },
                false
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: true, already_down: true, extended: false },
                false
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_F13, pressed: true, already_down: true, extended: false },
                true
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_F13, pressed: false, already_down: false, extended: false },
                true
            ));
            assert_eq!(drain(&rx), vec![HotkeyEvent::TranslationModifierPressed]);
        }

        #[test]
        fn windows_consumed_combo_cancels_shift_gesture_and_aborts_companion() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            const VK_SPACE: u32 = 0x20;
            const VK_F13: u32 = 0x7C;
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 1,
                tap_count: 1,
                held_recording_key: None,
            };

            // Shift+Space consumed by dispatch_physical cancels pending Shift tap.
            let (state, rx) = shared(HotkeyTrigger::Custom);
            *state.shift_source.write() = Some(Arc::new(move || Some(context)));
            let (ctx, rx) = callback_context((state, rx));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: true, already_down: false, extended: false },
                false
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_SPACE, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_SPACE, pressed: false, already_down: false, extended: false },
                true
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(drain(&rx).is_empty());

            // A passed-through Shift repeat after reset must not synthesize a tap.
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: true, already_down: true, extended: false },
                false
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(drain(&rx).is_empty());

            // Holding F13 as a consumed combo still allows a fresh Shift tap.
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_F13, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: true, already_down: false, extended: false },
                false
            ));
            assert!(!dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_LSHIFT, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_F13, pressed: false, already_down: false, extended: false },
                true
            ));
            assert_eq!(drain(&rx), vec![HotkeyEvent::TranslationShiftTapped(context)]);

            // Consumed non-modifier combo also aborts held modifier and modifier chord.
            let (ctx, rx) = callback_context(shared(HotkeyTrigger::RightControl));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: true, already_down: false, extended: false },
                false
            ));
            let press_id = match rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected press, got {other:?}"),
            };
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_SPACE, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(dispatch_non_recording_event(
                &ctx,
                KeyEdge { vk: VK_RCONTROL, pressed: false, already_down: false, extended: false },
                false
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

            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;
            let (tx, chord_rx) = mpsc::channel();
            let monitor = SideAwareComboMonitor::start(
                ShortcutBinding {
                    primary: "ModifierChord".into(),
                    modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
                },
                tx,
            )
            .expect("start monitor");
            let (chord_ctx, _) = callback_context(shared(HotkeyTrigger::Custom));
            dispatch_keyboard_event(&chord_ctx, VK_LCONTROL, WM_KEYDOWN);
            dispatch_keyboard_event(&chord_ctx, VK_LWIN, WM_KEYDOWN);
            let chord_id = match chord_rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected chord press, got {other:?}"),
            };
            assert!(dispatch_non_recording_event(
                &chord_ctx,
                KeyEdge { vk: VK_SPACE, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(matches!(
                chord_rx.recv().unwrap(),
                HotkeyEvent::Combined {
                    press_id: combined_id,
                    ..
                } if combined_id == chord_id
            ));
            assert!(chord_rx.try_recv().is_err());
            drop(monitor);
        }

        #[test]
        fn windows_guarded_listener_unhooks_and_avoids_stale_thread_id_messages() {
            // 1. Mouse hook failure after keyboard hook install cleans up without entering loop.
            let stop = StopSignal::new();
            let (status_tx, status_rx) = mpsc::channel();
            let (_ack_tx, ack_rx) = mpsc::channel();
            let keyboard_unhooked = std::cell::Cell::new(0u32);
            let mouse_unhooked = std::cell::Cell::new(0u32);
            let keyboard_installed = std::cell::Cell::new(false);
            let mouse_installed = std::cell::Cell::new(false);
            let cleanup_result = std::cell::Cell::new(None);
            let loop_entered = std::cell::Cell::new(false);
            run_guarded_listener(
                &stop,
                StartupChannel { status_tx, ack_rx },
                11,
                || {
                    keyboard_installed.set(true);
                    Err(install_error("mouse_hook_install_failed", "denied"))
                },
                |stage| {
                    if keyboard_installed.get() {
                        keyboard_installed.set(false);
                        keyboard_unhooked.set(keyboard_unhooked.get() + 1);
                    }
                    if mouse_installed.get() {
                        mouse_installed.set(false);
                        mouse_unhooked.set(mouse_unhooked.get() + 1);
                    }
                    cleanup_result.set(Some(stage));
                },
                || loop_entered.set(true),
            );
            assert!(!keyboard_installed.get());
            assert!(!mouse_installed.get());
            assert_eq!(keyboard_unhooked.get(), 1);
            assert_eq!(mouse_unhooked.get(), 0);
            assert!(!loop_entered.get());
            assert_eq!(cleanup_result.get(), Some(ListenerStage::Installing));
            assert_eq!(
                status_rx.try_recv().unwrap().unwrap_err().code,
                "mouse_hook_install_failed"
            );
            assert!(stop.request_stop_with(|_| panic!("must never post to unpublished thread id")));

            // 2. Both hooks installed, status delivered, caller times out and drops ack_tx.
            let stop = StopSignal::new();
            let (status_tx, status_rx) = mpsc::channel();
            let (ack_tx, ack_rx) = mpsc::channel();
            drop(ack_tx);
            let keyboard_unhooked = std::cell::Cell::new(0u32);
            let mouse_unhooked = std::cell::Cell::new(0u32);
            let keyboard_installed = std::cell::Cell::new(false);
            let mouse_installed = std::cell::Cell::new(false);
            let cleanup_result = std::cell::Cell::new(None);
            let loop_entered = std::cell::Cell::new(false);
            run_guarded_listener(
                &stop,
                StartupChannel { status_tx, ack_rx },
                22,
                || {
                    keyboard_installed.set(true);
                    mouse_installed.set(true);
                    Ok(())
                },
                |stage| {
                    if keyboard_installed.get() {
                        keyboard_installed.set(false);
                        keyboard_unhooked.set(keyboard_unhooked.get() + 1);
                    }
                    if mouse_installed.get() {
                        mouse_installed.set(false);
                        mouse_unhooked.set(mouse_unhooked.get() + 1);
                    }
                    cleanup_result.set(Some(stage));
                },
                || loop_entered.set(true),
            );
            assert!(matches!(status_rx.try_recv(), Ok(Ok(()))));
            assert!(!keyboard_installed.get());
            assert!(!mouse_installed.get());
            assert_eq!(keyboard_unhooked.get(), 1);
            assert_eq!(mouse_unhooked.get(), 1);
            assert!(!loop_entered.get());
            assert_eq!(cleanup_result.get(), Some(ListenerStage::Installed));
            assert!(stop.request_stop_with(|_| panic!("cancelled startup must never post quit")));

            // 3. Both hooks installed, status_rx already dropped before status send.
            let stop = StopSignal::new();
            let (status_tx, status_rx) = mpsc::channel();
            let (_ack_tx, ack_rx) = mpsc::channel();
            drop(status_rx);
            let keyboard_unhooked = std::cell::Cell::new(0u32);
            let mouse_unhooked = std::cell::Cell::new(0u32);
            let keyboard_installed = std::cell::Cell::new(false);
            let mouse_installed = std::cell::Cell::new(false);
            let cleanup_result = std::cell::Cell::new(None);
            let loop_entered = std::cell::Cell::new(false);
            run_guarded_listener(
                &stop,
                StartupChannel { status_tx, ack_rx },
                33,
                || {
                    keyboard_installed.set(true);
                    mouse_installed.set(true);
                    Ok(())
                },
                |stage| {
                    if keyboard_installed.get() {
                        keyboard_installed.set(false);
                        keyboard_unhooked.set(keyboard_unhooked.get() + 1);
                    }
                    if mouse_installed.get() {
                        mouse_installed.set(false);
                        mouse_unhooked.set(mouse_unhooked.get() + 1);
                    }
                    cleanup_result.set(Some(stage));
                },
                || loop_entered.set(true),
            );
            assert!(!keyboard_installed.get());
            assert!(!mouse_installed.get());
            assert_eq!(keyboard_unhooked.get(), 1);
            assert_eq!(mouse_unhooked.get(), 1);
            assert!(!loop_entered.get());
            assert_eq!(cleanup_result.get(), Some(ListenerStage::Installed));

            // 4. Handshake accepted, then stopped before activate_thread_id -> skips message loop.
            let stop = StopSignal::new();
            let (status_tx, _status_rx) = mpsc::channel();
            let (ack_tx, ack_rx) = mpsc::channel();
            ack_tx.send(()).unwrap();
            assert!(stop.request_stop_with(|_| panic!("must not post before thread id activation")));
            assert!(!stop.activate_thread_id(44));
            let cleanup_result = std::cell::Cell::new(None);
            let loop_entered = std::cell::Cell::new(false);
            run_guarded_listener(
                &stop,
                StartupChannel { status_tx, ack_rx },
                44,
                || Ok(()),
                |stage| cleanup_result.set(Some(stage)),
                || loop_entered.set(true),
            );
            assert!(!loop_entered.get());
            assert_eq!(cleanup_result.get(), Some(ListenerStage::Installed));

            // 5. Normal entry clears thread id before cleanup; shutdown never posts to stale id.
            let stop = Arc::new(StopSignal::new());
            let (done_tx, done_rx) = mpsc::channel();
            let (entered_tx, entered_rx) = mpsc::channel();
            let (stage_tx, stage_rx) = mpsc::channel();
            let worker_stop = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                let _done = done_tx;
                let (status_tx, _status_rx) = mpsc::channel();
                let (ack_tx, ack_rx) = mpsc::channel();
                ack_tx.send(()).unwrap();
                let stage_seen = std::cell::Cell::new(None);
                run_guarded_listener(
                    &worker_stop,
                    StartupChannel { status_tx, ack_rx },
                    55,
                    || Ok(()),
                    |stage| stage_seen.set(Some(stage)),
                    || {
                        let _ = entered_tx.send(());
                    },
                );
                stage_tx.send(stage_seen.get()).unwrap();
            });
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(
                stage_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
                Some(ListenerStage::Entered)
            );
            assert_eq!(
                done_rx.recv_timeout(Duration::from_secs(1)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            shutdown_listener(
                &stop,
                ListenerHandle { thread, done_rx },
                Duration::from_secs(1),
                |_| panic!("must never post to cleared thread id"),
            );
        }

        #[test]
        fn windows_shutdown_listener_serializes_wake_and_bounds_failed_or_stalled_joins() {
            // Wake holds thread_id lock until post_quit returns, blocking clear_thread_id.
            let stop = Arc::new(StopSignal::new());
            assert!(stop.activate_thread_id(77));
            let post_finished = Arc::new(AtomicBool::new(false));
            let post_finished_flag = Arc::clone(&post_finished);
            let clear_stop = Arc::clone(&stop);
            let mut clear_thread = None;
            let (cleared_tx, cleared_rx) = mpsc::channel();
            assert!(stop.request_stop_with(|tid| {
                assert_eq!(tid, 77);
                let (clearing_tx, clearing_rx) = mpsc::channel();
                clear_thread = Some(std::thread::spawn(move || {
                    let _ = clearing_tx.send(());
                    clear_stop.clear_thread_id();
                    let _ = cleared_tx.send(());
                }));
                clearing_rx.recv_timeout(Duration::from_secs(1)).unwrap();
                assert!(
                    cleared_rx.recv_timeout(Duration::from_millis(20)).is_err(),
                    "clear_thread_id must wait until post_quit finishes"
                );
                post_finished_flag.store(true, Ordering::SeqCst);
                true
            }));
            assert!(post_finished.load(Ordering::SeqCst));
            cleared_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            clear_thread.unwrap().join().unwrap();

            // Failed wake returns promptly instead of joining indefinitely.
            let stop = Arc::new(StopSignal::new());
            let (entered_tx, entered_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let (exited_tx, exited_rx) = mpsc::channel();
            let (done_tx, done_rx) = mpsc::channel();
            let worker_stop = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                let _done = done_tx;
                assert!(worker_stop.activate_thread_id(88));
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(1));
                worker_stop.clear_thread_id();
                let _ = exited_tx.send(());
            });
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let started = std::time::Instant::now();
            let woke_tid = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let woke_tid_flag = Arc::clone(&woke_tid);
            shutdown_listener(
                &stop,
                ListenerHandle { thread, done_rx },
                Duration::from_secs(1),
                move |tid| {
                    woke_tid_flag.store(tid, Ordering::SeqCst);
                    false
                },
            );
            assert_eq!(woke_tid.load(Ordering::SeqCst), 88);
            assert!(started.elapsed() < Duration::from_secs(1));
            let _ = release_tx.send(());
            exited_rx.recv_timeout(Duration::from_secs(1)).unwrap();

            // Even if post_quit succeeds, a stalled worker exits shutdown after exit_timeout.
            let stop = Arc::new(StopSignal::new());
            let (entered_tx, entered_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let (exited_tx, exited_rx) = mpsc::channel();
            let (done_tx, done_rx) = mpsc::channel();
            let worker_stop = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                let _done = done_tx;
                assert!(worker_stop.activate_thread_id(99));
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(1));
                worker_stop.clear_thread_id();
                let _ = exited_tx.send(());
            });
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let started = std::time::Instant::now();
            shutdown_listener(
                &stop,
                ListenerHandle { thread, done_rx },
                Duration::from_millis(20),
                |tid| tid == 99,
            );
            assert!(started.elapsed() < Duration::from_secs(1));
            let _ = release_tx.send(());
            exited_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        }

        #[test]
        fn windows_enter_finish_captures_plain_return_only_when_active_and_unmodified() {
            let (state, rx) = shared(HotkeyTrigger::RightControl);
            let active_session =
                Arc::new(parking_lot::Mutex::new(None::<openless_core::SessionId>));
            let source_slot = Arc::clone(&active_session);
            *state.enter_finish_source.write() = Some(Arc::new(move || *source_slot.lock()));
            let (ctx, rx) = callback_context((Arc::clone(&state), rx));

            // Idle plain Enter passes through.
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: false },
                false
            ));
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(drain(&rx).is_empty());

            // Active Toggle session: modified Enter, Numpad Enter (extended), and pre-held repeat pass through.
            let session_id = openless_core::SessionId::new();
            *active_session.lock() = Some(session_id);
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: false },
                true
            ));
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: true },
                false
            ));
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: true, extended: false },
                false
            ));
            state.trigger_held.store(true, Ordering::SeqCst);
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: false },
                false
            ));
            state.trigger_held.store(false, Ordering::SeqCst);
            assert!(drain(&rx).is_empty());

            // Plain unmodified Enter captures once, swallows auto-repeat and matching key-up even after transition to Processing.
            assert!(handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: false },
                false
            ));
            assert!(handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: true, extended: false },
                false
            ));
            *active_session.lock() = None;
            assert!(handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: false, already_down: false, extended: false },
                false
            ));
            assert!(!handle_enter_finish_key(
                &ctx,
                KeyEdge { vk: VK_RETURN, pressed: true, already_down: false, extended: false },
                false
            ));
            assert_eq!(
                drain(&rx),
                vec![HotkeyEvent::RecordingEnterFinish(session_id)]
            );
        }
    }
}
