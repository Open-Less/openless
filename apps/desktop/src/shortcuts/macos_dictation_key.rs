use crate::combo_hotkey::ComboHotkeyEvent;
use crate::event_tap::*;
use crate::hotkey::platform::{
    is_hardware_event, is_tap_healthy, listener_failure_details, reenable_and_verify_tap,
    DisableAction, RecoveryOutcome, StopSignal, TapRecoveryTracker, HEALTH_CHECK_INTERVAL_SECS,
    KEYBOARD_EVENT_AUTOREPEAT, KEYBOARD_EVENT_KEYCODE, KEY_DOWN, KEY_UP,
    TAP_DISABLED_BY_TIMEOUT, TAP_DISABLED_BY_USER_INPUT,
};
use crate::hotkey::HotkeyEvent;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicPtr, Ordering},
        mpsc::{self, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub const PRIMARY: &str = "MacDictationKey";
const DICTATION_KEYCODE: i64 = 176;
const FN_KEYCODE: u16 = 63;
const HID_EVENT_TAP: CgEventTapLocation = 0;
const HID_SYSTEM_STATE: CgEventSourceStateId = 1;
const MODIFIERS: u64 = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 23);

fn effective_flags(flags: u64, fn_down: bool) -> u64 {
    if fn_down {
        flags
    } else {
        flags & !(1 << 23)
    }
}

#[derive(Default)]
struct KeyState {
    held: bool,
}

#[derive(Debug, PartialEq)]
enum Edge {
    Pass,
    Repeat,
    Press,
    Release,
}

impl KeyState {
    fn event(&mut self, key: i64, down: bool, repeat: bool, flags: u64) -> Edge {
        if key != DICTATION_KEYCODE {
            return Edge::Pass;
        }
        if self.held {
            if down {
                return Edge::Repeat;
            }
            self.held = false;
            return Edge::Release;
        }
        if down && !repeat && flags & MODIFIERS == 0 {
            self.held = true;
            return Edge::Press;
        }
        Edge::Pass
    }
}

struct LockedState {
    key: KeyState,
    tx: Sender<ComboHotkeyEvent>,
}

struct SharedState {
    state: parking_lot::Mutex<LockedState>,
    capturing: Arc<AtomicBool>,
}

impl SharedState {
    fn is_held(&self) -> bool {
        self.state.lock().key.held
    }
}

struct ActiveTap {
    tap: CfMachPortRef,
    source: CfRunLoopSourceRef,
}

struct Context {
    shared: Arc<SharedState>,
    stop: Arc<StopSignal>,
    tap: AtomicPtr<OpaqueCfMachPort>,
    healthy_event_seen: AtomicBool,
    rebuild_requested: AtomicBool,
    recovery: parking_lot::Mutex<TapRecoveryTracker>,
}

fn release_held_locked(state: &mut LockedState) {
    if std::mem::take(&mut state.key.held) {
        let _ = state.tx.send(ComboHotkeyEvent::Released { at: Instant::now() });
    }
}

fn release_held(shared: &SharedState) {
    let mut state = shared.state.lock();
    release_held_locked(&mut state);
}

fn recover_disabled_tap(
    ctx: &Context,
    reenable_and_verify: impl FnOnce(CfMachPortRef) -> bool,
) -> DisableAction {
    release_held(&ctx.shared);
    let tap = ctx.tap.load(Ordering::SeqCst);
    let healthy_seen = ctx.healthy_event_seen.swap(false, Ordering::AcqRel);
    let action = ctx
        .recovery
        .lock()
        .on_callback_disabled(healthy_seen, || reenable_and_verify(tap));
    if action == DisableAction::NeedsRebuild {
        ctx.rebuild_requested.store(true, Ordering::SeqCst);
    }
    action
}

fn handle_dictation_key_event(
    ctx: &Context,
    key: i64,
    down: bool,
    repeat: bool,
    flags: u64,
    fn_down: bool,
    event: CgEventRef,
) -> CgEventRef {
    let mut state = ctx.shared.state.lock();
    if ctx.shared.capturing.load(Ordering::SeqCst) {
        release_held_locked(&mut state);
        return event;
    }
    let edge = state
        .key
        .event(key, down, repeat, effective_flags(flags, fn_down));
    let message = match edge {
        Edge::Press => Some(ComboHotkeyEvent::Pressed { at: Instant::now() }),
        Edge::Release => Some(ComboHotkeyEvent::Released { at: Instant::now() }),
        _ => None,
    };
    if let Some(message) = message {
        if state.tx.send(message).is_err() {
            state.key.held = false;
            ctx.stop.request_stop();
            return event;
        }
    }
    if edge == Edge::Pass {
        event
    } else {
        std::ptr::null_mut()
    }
}

extern "C" fn callback(
    _: *mut c_void,
    kind: u32,
    event: CgEventRef,
    data: *mut c_void,
) -> CgEventRef {
    if data.is_null() {
        return event;
    }
    let ctx = unsafe { &*(data as *const Context) };
    if kind == TAP_DISABLED_BY_TIMEOUT || kind == TAP_DISABLED_BY_USER_INPUT {
        match recover_disabled_tap(ctx, |tap| unsafe { reenable_and_verify_tap(tap) }) {
            DisableAction::Reenabled => {
                log::warn!(
                    "[dictation-key] native interception was disabled and has been re-enabled"
                );
            }
            DisableAction::NeedsRebuild => {
                log::warn!(
                    "[dictation-key] native interception re-enable failed; scheduling rebuild"
                );
                unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
            }
        }
        return event;
    }
    if event.is_null() || !matches!(kind, KEY_DOWN | KEY_UP) {
        return event;
    }
    if !unsafe { is_hardware_event(event) } {
        return event;
    }
    ctx.healthy_event_seen.store(true, Ordering::Relaxed);
    let key = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
    if key != DICTATION_KEYCODE {
        return event;
    }
    if ctx.shared.capturing.load(Ordering::SeqCst) {
        release_held(&ctx.shared);
        return event;
    }
    if !ctx.shared.is_held() && crate::insertion::unicode_keystroke::is_secure_input_enabled() {
        return event;
    }
    let (flags, repeat) = unsafe {
        (
            CGEventGetFlags(event),
            CGEventGetIntegerValueField(event, KEYBOARD_EVENT_AUTOREPEAT) != 0,
        )
    };
    let fn_down = unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, FN_KEYCODE) };
    handle_dictation_key_event(ctx, key, kind == KEY_DOWN, repeat, flags, fn_down, event)
}

unsafe fn attach_tap(
    runloop: CfRunLoopRef,
    context: *mut Context,
) -> Result<ActiveTap, &'static str> {
    let tap = create_active_tap(
        HID_EVENT_TAP,
        (1 << KEY_DOWN) | (1 << KEY_UP),
        callback,
        context as *mut c_void,
    );
    if tap.is_null() {
        return Err("macDictationKeyPermission");
    }
    let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
    if source.is_null() {
        CFMachPortInvalidate(tap);
        CFRelease(tap.cast());
        return Err("macDictationKeyUnavailable");
    }
    CFRunLoopAddSource(runloop, source, kCFRunLoopDefaultMode);
    CGEventTapEnable(tap, true);
    if !is_tap_healthy(tap) {
        CFRunLoopRemoveSource(runloop, source, kCFRunLoopDefaultMode);
        CFMachPortInvalidate(tap);
        CFRelease(source.cast());
        CFRelease(tap.cast());
        return Err("macDictationKeyUnavailable");
    }
    (*context).tap.store(tap, Ordering::SeqCst);
    Ok(ActiveTap { tap, source })
}

unsafe fn detach_tap(runloop: CfRunLoopRef, context: *mut Context, active: ActiveTap) {
    (*context).tap.store(std::ptr::null_mut(), Ordering::SeqCst);
    if is_tap_healthy(active.tap) {
        CGEventTapEnable(active.tap, false);
    }
    CFRunLoopRemoveSource(runloop, active.source, kCFRunLoopDefaultMode);
    CFMachPortInvalidate(active.tap);
    CFRelease(active.source.cast());
    CFRelease(active.tap.cast());
}

fn notify_listener_failed(listener_tx: &Sender<HotkeyEvent>, code: String, message: String) {
    log::error!("[dictation-key] native interception recovery failed ({code}): {message}");
    let _ = listener_tx.send(HotkeyEvent::ListenerFailed { code, message });
}

pub struct Monitor {
    shared: Arc<SharedState>,
    stop: Arc<StopSignal>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Monitor {
    pub fn start(
        tx: Sender<ComboHotkeyEvent>,
        listener_tx: Sender<HotkeyEvent>,
        capturing: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let shared = Arc::new(SharedState {
            state: parking_lot::Mutex::new(LockedState {
                key: KeyState::default(),
                tx,
            }),
            capturing,
        });
        let thread_shared = Arc::clone(&shared);
        let stop = Arc::new(StopSignal::new());
        let thread_stop = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("openless-dictation-key".into())
            .spawn(move || unsafe {
                let context = Box::into_raw(Box::new(Context {
                    shared: Arc::clone(&thread_shared),
                    stop: Arc::clone(&thread_stop),
                    tap: AtomicPtr::new(std::ptr::null_mut()),
                    healthy_event_seen: AtomicBool::new(false),
                    rebuild_requested: AtomicBool::new(false),
                    recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
                }));
                let runloop = CFRunLoopGetCurrent();
                let mut active = match attach_tap(runloop, context) {
                    Ok(installed) => Some(installed),
                    Err(code) => {
                        let _ = Box::from_raw(context);
                        let _ = ready_tx.send(Err(code.to_string()));
                        return;
                    }
                };
                thread_stop.set_runloop(Some(runloop));
                if ready_tx.send(Ok(())).is_ok() {
                    while !thread_stop.is_stopped() {
                        CFRunLoopRunInMode(
                            kCFRunLoopDefaultMode,
                            HEALTH_CHECK_INTERVAL_SECS,
                            false,
                        );
                        if thread_stop.is_stopped() {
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
                            || thread_stop.is_stopped(),
                            |delay| thread_stop.wait_backoff(delay),
                            |installed| is_tap_healthy(installed.tap),
                            |installed| reenable_and_verify_tap(installed.tap),
                            || release_held(&thread_shared),
                            |dead| detach_tap(runloop, context, dead),
                            || {
                                openless_macos::permissions::check_accessibility()
                                    == openless_core::PermissionState::Granted
                            },
                            || attach_tap(runloop, context).ok(),
                            listener_failure_details,
                        );
                        match outcome {
                            RecoveryOutcome::Healthy => {}
                            RecoveryOutcome::Reenabled => {
                                log::warn!(
                                    "[dictation-key] native interception became inactive and has been re-enabled"
                                );
                            }
                            RecoveryOutcome::Rebuilt(rebuilt) => {
                                active = Some(rebuilt);
                                log::info!(
                                    "[dictation-key] native interception tap rebuilt and verified"
                                );
                            }
                            RecoveryOutcome::Stopped => break,
                            RecoveryOutcome::Failed { code, message } => {
                                notify_listener_failed(&listener_tx, code, message);
                                break;
                            }
                        }
                    }
                }
                thread_stop.set_runloop(None);
                if let Some(installed) = active.take() {
                    detach_tap(runloop, context, installed);
                }
                release_held(&thread_shared);
                let _ = Box::from_raw(context);
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self {
                shared,
                stop,
                thread: Some(thread),
            }),
            result => {
                stop.request_stop();
                if matches!(result, Ok(Err(_))) {
                    let _ = thread.join();
                }
                Err(match result {
                    Ok(Err(e)) => e,
                    _ => "macDictationKeyUnavailable".into(),
                })
            }
        }
    }

    pub fn release_held(&self) {
        release_held(&self.shared);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.request_stop();
        if let Some(thread) = self.thread.take() {
            if thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::platform::{SOURCE_PID_FIELD, SOURCE_STATE_ID_FIELD};

    fn test_context(held: bool) -> (Context, mpsc::Receiver<ComboHotkeyEvent>) {
        let (tx, rx) = mpsc::channel();
        (
            Context {
                shared: Arc::new(SharedState {
                    state: parking_lot::Mutex::new(LockedState {
                        key: KeyState { held },
                        tx,
                    }),
                    capturing: Arc::new(AtomicBool::new(false)),
                }),
                stop: Arc::new(StopSignal::new()),
                tap: AtomicPtr::new(std::ptr::null_mut()),
                healthy_event_seen: AtomicBool::new(false),
                rebuild_requested: AtomicBool::new(false),
                recovery: parking_lot::Mutex::new(TapRecoveryTracker::default()),
            },
            rx,
        )
    }

    unsafe fn send_test_event(
        context: &Context,
        kind: CgEventType,
        key: u16,
        down: bool,
        pid: i64,
        state_id: i64,
    ) -> bool {
        let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), key, down);
        assert!(!event.is_null());
        CGEventSetFlags(event, 1 << 23);
        CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, pid);
        CGEventSetIntegerValueField(event, SOURCE_STATE_ID_FIELD, state_id);
        let returned = callback(
            std::ptr::null_mut(),
            kind,
            event,
            context as *const Context as *mut c_void,
        );
        let passed_through = returned == event;
        CFRelease(event.cast());
        passed_through
    }

    #[test]
    fn function_layer_flag_is_distinct_from_physical_fn() {
        assert_eq!(effective_flags(1 << 23, false), 0);
        assert_eq!(effective_flags(1 << 23, true), 1 << 23);
        assert_eq!(effective_flags((1 << 19) | (1 << 23), false), 1 << 19);
    }

    #[test]
    fn ordinary_and_modified_keys_pass_through() {
        let mut s = KeyState::default();
        for key in [96, 90, 59, 58, 63] {
            assert_eq!(s.event(key, true, false, 0), Edge::Pass);
        }
        for bit in [17, 18, 19, 20, 23] {
            assert_eq!(s.event(176, true, false, 1 << bit), Edge::Pass);
        }
        assert_eq!(s.event(176, false, false, 0), Edge::Pass);
    }

    #[test]
    fn repeat_and_release_pairing() {
        let mut s = KeyState::default();
        assert_eq!(s.event(176, true, true, 0), Edge::Pass);
        assert_eq!(s.event(176, true, false, 0), Edge::Press);
        assert_eq!(s.event(176, true, true, 0), Edge::Repeat);
        assert_eq!(s.event(176, false, false, MODIFIERS), Edge::Release);
        assert_eq!(s.event(176, false, false, 0), Edge::Pass);
        assert_eq!(s.event(176, true, false, 0), Edge::Press);
    }

    #[test]
    fn disabled_tap_releases_held_key_and_is_reenabled() {
        let (context, rx) = test_context(true);
        let mut reenabled = false;

        let action = recover_disabled_tap(&context, |_| {
            reenabled = true;
            true
        });

        assert_eq!(action, DisableAction::Reenabled);
        assert!(reenabled);
        assert!(!context.shared.is_held());
        assert!(!context.rebuild_requested.load(Ordering::SeqCst));
        assert!(!context.stop.is_stopped());
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
    }

    #[test]
    fn disabled_tap_verification_failure_requests_rebuild() {
        let (context, rx) = test_context(true);

        let action = recover_disabled_tap(&context, |_| false);

        assert_eq!(action, DisableAction::NeedsRebuild);
        assert!(!context.shared.is_held());
        assert!(context.rebuild_requested.load(Ordering::SeqCst));
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
    }

    #[test]
    fn injected_dictation_key_passes_through_without_triggering_or_swallowing() {
        let (context, rx) = test_context(false);
        unsafe {
            for (pid, state_id) in [(4242_i64, 0_i64), (0_i64, -1_i64)] {
                assert!(
                    send_test_event(&context, KEY_DOWN, 176, true, pid, state_id),
                    "injected 176 must pass through untouched"
                );
            }
        }
        assert!(!context.shared.is_held());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn hardware_fn_and_ordinary_function_keys_pass_through_dictation_callback() {
        let (context, rx) = test_context(false);
        unsafe {
            for key in [63_u16, 96, 122, 126] {
                assert!(
                    send_test_event(&context, KEY_DOWN, key, true, 0, 1),
                    "key {key} must not be swallowed"
                );
            }
        }
        assert!(!context.shared.is_held());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn runloop_exit_release_helper_flushes_held_dictation_key_once() {
        let (context, rx) = test_context(true);
        release_held(&context.shared);
        assert!(!context.shared.is_held());
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
        release_held(&context.shared);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn receiver_disconnect_requests_stop_without_swallowing_event() {
        let (context, rx) = test_context(false);
        drop(rx);
        unsafe {
            let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 176, true);
            assert!(!event.is_null());
            let returned =
                handle_dictation_key_event(&context, 176, true, false, 1 << 23, false, event);
            let passed_through = returned == event;
            CFRelease(event.cast());
            assert!(passed_through);
        }
        assert!(context.stop.is_stopped());
        assert!(!context.shared.is_held());
    }

    #[test]
    fn terminal_recovery_failure_emits_listener_failed_event_when_subscribed() {
        let (tx, rx) = mpsc::channel();
        for (accessibility, monitoring) in [
            (
                openless_core::PermissionState::Denied,
                openless_core::PermissionState::Unknown,
            ),
            (
                openless_core::PermissionState::Granted,
                openless_core::PermissionState::Denied,
            ),
            (
                openless_core::PermissionState::Granted,
                openless_core::PermissionState::Granted,
            ),
        ] {
            let details = openless_macos::permissions::event_tap_failure(accessibility, monitoring);
            let mut tracker = TapRecoveryTracker::default();
            let mut current = Some(1u32);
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
                || accessibility == openless_core::PermissionState::Granted,
                || None,
                || details,
            );
            let (code, message) = match outcome {
                RecoveryOutcome::Failed { code, message } => (code, message),
                other => panic!("expected Failed, got {other:?}"),
            };
            assert_eq!(code, details.0);
            assert_eq!(message, details.1);
            notify_listener_failed(&tx, code, message);
            assert_eq!(
                rx.try_recv(),
                Ok(HotkeyEvent::ListenerFailed {
                    code: details.0.into(),
                    message: details.1.into(),
                })
            );
        }
    }

    #[test]
    fn recording_mode_clears_held_state_once_and_passes_through_dictation_key() {
        let (context, rx) = test_context(true);
        let (other, other_rx) = test_context(true);

        context.shared.capturing.store(true, Ordering::SeqCst);
        release_held(&context.shared);
        assert!(!context.shared.is_held());
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
        release_held(&context.shared);
        assert!(rx.try_recv().is_err());
        assert!(other.shared.is_held());
        assert!(other_rx.try_recv().is_err());

        unsafe {
            for (kind, down) in [(KEY_DOWN, true), (KEY_UP, false)] {
                assert!(
                    send_test_event(&context, kind, 176, down, 0, 1),
                    "dictation key must pass through while recording"
                );
            }
        }
        assert!(rx.try_recv().is_err());

        // Fast-path callback check also flushes a held key while capturing.
        context.shared.state.lock().key.held = true;
        unsafe {
            assert!(send_test_event(&context, KEY_UP, 176, false, 0, 1));
        }
        assert!(!context.shared.is_held());
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
        assert!(rx.try_recv().is_err());

        // Race case: capturing flips true right before handle_dictation_key_event locks state.
        context.shared.state.lock().key.held = true;
        unsafe {
            let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 176, true);
            assert!(!event.is_null());
            let returned =
                handle_dictation_key_event(&context, 176, true, false, 1 << 23, false, event);
            let passed_through = returned == event;
            CFRelease(event.cast());
            assert!(passed_through);
        }
        assert!(!context.shared.is_held());
        assert!(matches!(
            rx.try_recv(),
            Ok(ComboHotkeyEvent::Released { .. })
        ));
        assert!(rx.try_recv().is_err());

        context.shared.capturing.store(false, Ordering::SeqCst);
        unsafe {
            assert!(send_test_event(&context, KEY_UP, 176, false, 0, 1));
        }
        assert!(rx.try_recv().is_err());
    }
}
