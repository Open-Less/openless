use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openless_core::{HotkeyRuntimeTarget, SessionId, UserPreferences};

use crate::LinuxHotkeyEvent;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const GRAB_MODE_ASYNC: c_int = 1;
const LOCK_MASK: c_uint = 1 << 1;
const MOD2_MASK: c_uint = 1 << 4;
const MODIFIER_RELEVANT_MASK: c_uint = 1 | 4 | 8 | 64;
const IGNORED_MODIFIERS: [c_uint; 4] = [0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK];

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: c_int,
}

#[repr(C)]
union XEvent {
    kind: c_int,
    key: XKeyEvent,
    pad: [c_long; 24],
}

type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type XKeysymToKeycodeFn = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;
type XGrabKeyFn =
    unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong, c_int, c_int, c_int) -> c_int;
type XUngrabKeyFn = unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong) -> c_int;
type XQueryKeymapFn = unsafe extern "C" fn(*mut c_void, *mut c_char) -> c_int;
type XFlushFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XPendingFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XNextEventFn = unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int;
type XPeekEventFn = unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int;
type XSetErrorHandlerFn = unsafe extern "C" fn(
    Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>,
) -> Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>;

unsafe extern "C" fn ignore_x11_error(_display: *mut c_void, _error: *mut c_void) -> c_int {
    0
}

struct X11Api {
    _handle: *mut c_void,
    open_display: XOpenDisplayFn,
    close_display: XCloseDisplayFn,
    default_root_window: XDefaultRootWindowFn,
    keysym_to_keycode: XKeysymToKeycodeFn,
    grab_key: XGrabKeyFn,
    ungrab_key: XUngrabKeyFn,
    flush: XFlushFn,
    query_keymap: XQueryKeymapFn,
    pending: XPendingFn,
    next_event: XNextEventFn,
    peek_event: XPeekEventFn,
    set_error_handler: XSetErrorHandlerFn,
}

unsafe impl Send for X11Api {}

impl X11Api {
    fn load() -> Option<Self> {
        unsafe {
            let handle = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if handle.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let ptr = libc::dlsym(handle, $name.as_ptr());
                    if ptr.is_null() {
                        libc::dlclose(handle);
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(ptr)
                }};
            }
            Some(Self {
                _handle: handle,
                open_display: sym!(c"XOpenDisplay", XOpenDisplayFn),
                close_display: sym!(c"XCloseDisplay", XCloseDisplayFn),
                default_root_window: sym!(c"XDefaultRootWindow", XDefaultRootWindowFn),
                keysym_to_keycode: sym!(c"XKeysymToKeycode", XKeysymToKeycodeFn),
                grab_key: sym!(c"XGrabKey", XGrabKeyFn),
                ungrab_key: sym!(c"XUngrabKey", XUngrabKeyFn),
                query_keymap: sym!(c"XQueryKeymap", XQueryKeymapFn),
                flush: sym!(c"XFlush", XFlushFn),
                pending: sym!(c"XPending", XPendingFn),
                next_event: sym!(c"XNextEvent", XNextEventFn),
                peek_event: sym!(c"XPeekEvent", XPeekEventFn),
                set_error_handler: sym!(c"XSetErrorHandler", XSetErrorHandlerFn),
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum X11Action {
    Dictation,
    EnterStop(SessionId),
    Qa,
    QuickNote,
    Selection,
    Translation,
    SwitchStyle,
    SkipAuto,
    OpenApp,
    StylePack(u32, u32),
}

impl X11Action {
    fn press(self, press_id: u64, symbol: u32, states: u32) -> LinuxHotkeyEvent {
        match self {
            Self::Dictation => LinuxHotkeyEvent::DictationPressed {
                symbol,
                states,
                press_id,
                at: Instant::now(),
            },
            Self::EnterStop(session_id) => {
                LinuxHotkeyEvent::DictationEnterStopRequested { session_id }
            }
            Self::Qa => LinuxHotkeyEvent::QaPressed,
            Self::QuickNote => LinuxHotkeyEvent::QuickNotePressed,
            Self::Selection => LinuxHotkeyEvent::SelectionPolishPressed,
            Self::Translation => LinuxHotkeyEvent::TranslationPressed {
                symbol,
                states,
                pressed: true,
            },
            Self::SwitchStyle => LinuxHotkeyEvent::SwitchStylePressed,
            Self::SkipAuto => LinuxHotkeyEvent::SkipAutoStylePressed,
            Self::OpenApp => LinuxHotkeyEvent::OpenAppPressed,
            Self::StylePack(sym, st) => LinuxHotkeyEvent::StylePackPressed {
                symbol: sym,
                states: st,
            },
        }
    }

    fn release(self, press_id: u64, symbol: u32, states: u32) -> Option<LinuxHotkeyEvent> {
        match self {
            Self::Dictation => Some(LinuxHotkeyEvent::DictationReleased {
                symbol,
                states,
                press_id,
                at: Instant::now(),
            }),
            Self::Translation => Some(LinuxHotkeyEvent::TranslationPressed {
                symbol,
                states,
                pressed: false,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawGrabSpec {
    symbol: u32,
    states: u32,
    action: X11Action,
}

pub fn should_enable_x11_fallback(
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    fcitx5_ready: bool,
) -> bool {
    let has_wayland = wayland_display.is_some_and(|value| !value.trim().is_empty());
    let has_x11 = x11_display.is_some_and(|value| !value.trim().is_empty());
    !has_wayland && has_x11 && !fcitx5_ready
}

fn collect_grab_specs(
    target: &HotkeyRuntimeTarget,
    enter_stop: Option<SessionId>,
) -> Vec<RawGrabSpec> {
    let mut specs = Vec::new();
    let mut push_binding = |binding: &openless_core::shared_types::ShortcutBinding, action: X11Action| {
        if binding.primary.is_empty() || crate::settings::is_bare_modifier_binding(binding) {
            return;
        }
        if let Ok((symbol, states)) = crate::shortcut_to_raw(binding) {
            if symbol != 0 {
                specs.push(RawGrabSpec {
                    symbol,
                    states: states & MODIFIER_RELEVANT_MASK,
                    action,
                });
            }
        }
    };
    push_binding(&target.dictation, X11Action::Dictation);
    if let Some(binding) = &target.qa {
        push_binding(binding, X11Action::Qa);
    }
    if let Some(binding) = &target.quick_note {
        push_binding(binding, X11Action::QuickNote);
    }
    if let Some(binding) = &target.selection_polish {
        push_binding(binding, X11Action::Selection);
    }
    push_binding(&target.translation, X11Action::Translation);
    if let Some(binding) = &target.switch_style {
        push_binding(binding, X11Action::SwitchStyle);
    }
    push_binding(&target.skip_auto_style, X11Action::SkipAuto);
    if let Some(binding) = &target.open_app {
        push_binding(binding, X11Action::OpenApp);
    }
    for pack in &target.style_packs {
        if let Ok((symbol, states)) = crate::shortcut_to_raw(&pack.binding) {
            if symbol != 0 && !crate::settings::is_bare_modifier_binding(&pack.binding) {
                specs.push(RawGrabSpec {
                    symbol,
                    states: states & MODIFIER_RELEVANT_MASK,
                    action: X11Action::StylePack(symbol, states),
                });
            }
        }
    }
    if let Some(session_id) = enter_stop {
        for symbol in [0xff0d_u32, 0xff8d_u32] {
            if !specs.iter().any(|spec| spec.symbol == symbol && spec.states == 0) {
                specs.push(RawGrabSpec {
                    symbol,
                    states: 0,
                    action: X11Action::EnterStop(session_id),
                });
            }
        }
    }
    specs
}

pub struct X11HotkeyListener {
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    desired: Arc<Mutex<(HotkeyRuntimeTarget, Option<SessionId>)>>,
    active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl X11HotkeyListener {
    pub fn start_if_applicable(
        preferences: &UserPreferences,
        fcitx5_ready: bool,
    ) -> Option<Self> {
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let x11 = std::env::var("DISPLAY").ok();
        if !should_enable_x11_fallback(wayland.as_deref(), x11.as_deref(), fcitx5_ready) {
            return None;
        }
        let api = X11Api::load()?;
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let waker: Arc<Mutex<Option<std::thread::Thread>>> = Arc::new(Mutex::new(None));
        let desired = Arc::new(Mutex::new((
            HotkeyRuntimeTarget::from_preferences(
                preferences,
                &crate::default_linux_platform_profile(),
            ),
            None,
        )));
        let active = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let worker_queue = Arc::clone(&queue);
        let worker_waker = Arc::clone(&waker);
        let worker_desired = Arc::clone(&desired);
        let worker_active = Arc::clone(&active);
        let worker_stop = Arc::clone(&stop);

        let worker = std::thread::Builder::new()
            .name("openless-x11-hotkeys".into())
            .spawn(move || {
                run_x11_loop(
                    api,
                    worker_queue,
                    worker_waker,
                    worker_desired,
                    worker_active,
                    worker_stop,
                    ready_tx,
                );
            })
            .ok()?;

        if ready_rx.recv_timeout(Duration::from_secs(2)).ok() != Some(true) {
            stop.store(true, Ordering::Release);
            return None;
        }
        Some(Self {
            queue,
            waker,
            desired,
            active,
            stop,
            worker: Some(worker),
        })
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn set_waker(&self, thread: std::thread::Thread) {
        *self.waker.lock().unwrap() = Some(thread);
    }

    pub fn sync_preferences(
        &self,
        preferences: &UserPreferences,
        enter_stop_session: Option<SessionId>,
    ) {
        let next = (
            HotkeyRuntimeTarget::from_preferences(
                preferences,
                &crate::default_linux_platform_profile(),
            ),
            enter_stop_session,
        );
        let mut guard = self.desired.lock().unwrap();
        if *guard != next {
            *guard = next;
        }
    }

    pub fn drain(&self) -> Vec<LinuxHotkeyEvent> {
        self.queue.lock().unwrap().drain(..).collect()
    }
}

impl Drop for X11HotkeyListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

fn wake_thread(waker: &Mutex<Option<std::thread::Thread>>) {
    if let Some(thread) = waker.lock().unwrap().as_ref() {
        thread.unpark();
    }
}

fn is_keycode_down(keymap: &[c_char; 32], keycode: u8) -> bool {
    let idx = keycode as usize;
    idx != 0 && (keymap[idx / 8] as u8 & (1 << (idx % 8))) != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GrabOp {
    Grab(u8, c_uint),
    Ungrab(u8, c_uint),
}

#[derive(Default)]
struct GrabReconciler {
    /// Currently installed X11 passive grabs. `Some(spec)` dispatches fresh presses;
    /// `None` is a draining grab kept while the physical key is still held so
    /// auto-repeats and key-up stay absorbed instead of leaking to the focused app.
    active: HashMap<(u8, c_uint), Option<RawGrabSpec>>,
    held: HashMap<(u8, c_uint), (u64, RawGrabSpec)>,
    pending_add: bool,
}

impl GrabReconciler {
    fn has_pending(&self) -> bool {
        self.pending_add || self.active.values().any(Option::is_none)
    }

    fn reconcile(
        &mut self,
        desired: &HashMap<(u8, c_uint), RawGrabSpec>,
        is_down: impl Fn(u8) -> bool,
    ) -> (Vec<GrabOp>, Vec<LinuxHotkeyEvent>) {
        let mut ops = Vec::new();
        let mut released = Vec::new();

        let to_remove: Vec<(u8, c_uint)> = self
            .active
            .keys()
            .copied()
            .filter(|key| !desired.contains_key(key))
            .collect();
        for key in to_remove {
            if is_down(key.0) {
                self.active.insert(key, None);
            } else {
                self.active.remove(&key);
                ops.push(GrabOp::Ungrab(key.0, key.1));
                if let Some((press_id, spec)) = self.held.remove(&key) {
                    if let Some(ev) = spec.action.release(press_id, spec.symbol, spec.states) {
                        released.push(ev);
                    }
                }
            }
        }

        self.pending_add = false;
        for (&key, spec) in desired {
            if let Some(slot) = self.active.get_mut(&key) {
                *slot = Some(spec.clone());
            } else if is_down(key.0) {
                self.pending_add = true;
            } else {
                self.held.remove(&key);
                self.active.insert(key, Some(spec.clone()));
                ops.push(GrabOp::Grab(key.0, key.1));
            }
        }

        (ops, released)
    }

    fn handle_key_press(&mut self, keycode: u8, mods: c_uint) -> Option<LinuxHotkeyEvent> {
        let spec = self.active.get(&(keycode, mods))?.as_ref()?.clone();
        if self.held.contains_key(&(keycode, mods)) {
            return None;
        }
        let press_id = crate::hotkeys::next_press_id();
        self.held.insert((keycode, mods), (press_id, spec.clone()));
        Some(spec.action.press(press_id, spec.symbol, spec.states))
    }

    fn handle_key_release(&mut self, keycode: u8) -> Option<LinuxHotkeyEvent> {
        let entry_key = self
            .held
            .keys()
            .find(|(code, _)| *code == keycode)
            .copied()?;
        let (press_id, spec) = self.held.remove(&entry_key)?;
        spec.action.release(press_id, spec.symbol, spec.states)
    }

    fn drain_all(&mut self) -> (Vec<GrabOp>, Vec<LinuxHotkeyEvent>) {
        let released = self
            .held
            .drain()
            .filter_map(|(_, (press_id, spec))| {
                spec.action.release(press_id, spec.symbol, spec.states)
            })
            .collect();
        let ops = self
            .active
            .drain()
            .map(|((keycode, states), _)| GrabOp::Ungrab(keycode, states))
            .collect();
        self.pending_add = false;
        (ops, released)
    }
}

unsafe fn apply_grab_ops(api: &X11Api, display: *mut c_void, root: c_ulong, ops: &[GrabOp]) {
    if ops.is_empty() {
        return;
    }
    for &op in ops {
        match op {
            GrabOp::Grab(keycode, states) => {
                for extra in IGNORED_MODIFIERS {
                    (api.grab_key)(
                        display,
                        keycode as c_int,
                        states | extra,
                        root,
                        0,
                        GRAB_MODE_ASYNC,
                        GRAB_MODE_ASYNC,
                    );
                }
            }
            GrabOp::Ungrab(keycode, states) => {
                for extra in IGNORED_MODIFIERS {
                    (api.ungrab_key)(display, keycode as c_int, states | extra, root);
                }
            }
        }
    }
    (api.flush)(display);
}

fn run_x11_loop(
    api: X11Api,
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    desired: Arc<Mutex<(HotkeyRuntimeTarget, Option<SessionId>)>>,
    active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    ready_tx: std::sync::mpsc::SyncSender<bool>,
) {
    unsafe {
        (api.set_error_handler)(Some(ignore_x11_error));
        let display = (api.open_display)(std::ptr::null());
        if display.is_null() {
            let _ = ready_tx.send(false);
            return;
        }
        let root = (api.default_root_window)(display);
        active.store(true, Ordering::Release);
        let _ = ready_tx.send(true);

        let mut current_target: Option<(HotkeyRuntimeTarget, Option<SessionId>)> = None;
        let mut desired_map: HashMap<(u8, c_uint), RawGrabSpec> = HashMap::new();
        let mut reconciler = GrabReconciler::default();

        while !stop.load(Ordering::Acquire) {
            let next_target = desired.lock().unwrap().clone();
            let target_changed = current_target.as_ref() != Some(&next_target);
            if target_changed {
                desired_map.clear();
                for spec in collect_grab_specs(&next_target.0, next_target.1) {
                    let keycode = (api.keysym_to_keycode)(display, spec.symbol as c_ulong);
                    if keycode != 0 {
                        desired_map.entry((keycode, spec.states)).or_insert(spec);
                    }
                }
                current_target = Some(next_target);
            }
            if target_changed || reconciler.has_pending() {
                let mut keymap = [0 as c_char; 32];
                (api.query_keymap)(display, keymap.as_mut_ptr());
                let (ops, released) =
                    reconciler.reconcile(&desired_map, |code| is_keycode_down(&keymap, code));
                apply_grab_ops(&api, display, root, &ops);
                for ev in released {
                    queue.lock().unwrap().push_back(ev);
                    wake_thread(&waker);
                }
            }

            let mut processed = false;
            while (api.pending)(display) > 0 {
                processed = true;
                let mut event = std::mem::zeroed::<XEvent>();
                (api.next_event)(display, &mut event);
                let kind = event.kind;
                if kind != KEY_PRESS && kind != KEY_RELEASE {
                    continue;
                }
                let key = event.key;
                if kind == KEY_RELEASE && (api.pending)(display) > 0 {
                    let mut next = std::mem::zeroed::<XEvent>();
                    (api.peek_event)(display, &mut next);
                    if next.kind == KEY_PRESS
                        && next.key.time == key.time
                        && next.key.keycode == key.keycode
                    {
                        (api.next_event)(display, &mut next);
                        continue;
                    }
                }
                let keycode = key.keycode as u8;
                let mods = key.state & MODIFIER_RELEVANT_MASK;
                let event = if kind == KEY_PRESS {
                    reconciler.handle_key_press(keycode, mods)
                } else {
                    reconciler.handle_key_release(keycode)
                };
                if let Some(ev) = event {
                    queue.lock().unwrap().push_back(ev);
                    wake_thread(&waker);
                }
            }

            if !processed {
                std::thread::sleep(Duration::from_millis(16));
            }
        }

        let (ops, released) = reconciler.drain_all();
        for ev in released {
            queue.lock().unwrap().push_back(ev);
            wake_thread(&waker);
        }
        apply_grab_ops(&api, display, root, &ops);
        (api.close_display)(display);
        active.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_fallback_enables_only_for_pure_x11_without_fcitx5() {
        assert!(should_enable_x11_fallback(None, Some(":0"), false));
        assert!(should_enable_x11_fallback(Some("  "), Some(":1"), false));
        assert!(!should_enable_x11_fallback(Some("wayland-0"), Some(":0"), false));
        assert!(!should_enable_x11_fallback(None, Some(":0"), true));
        assert!(!should_enable_x11_fallback(None, None, false));
    }

    #[test]
    fn grab_specs_skip_bare_modifiers_and_preserve_combo_shortcuts() {
        let prefs = UserPreferences {
            skip_auto_style_hotkey: openless_core::shared_types::ShortcutBinding {
                primary: "Space".into(),
                modifiers: vec!["ctrl".into(), "alt".into()],
            },
            ..Default::default()
        };
        let specs = collect_grab_specs(
            &HotkeyRuntimeTarget::from_preferences(
                &prefs,
                &crate::default_linux_platform_profile(),
            ),
            None,
        );
        assert!(specs.iter().any(|spec| spec.action == X11Action::SkipAuto
            && spec.symbol == 0x20
            && spec.states == 12));
        assert!(!specs.iter().any(|spec| matches!(spec.action, X11Action::EnterStop(_))));

        let session_id = SessionId::new();
        let armed = collect_grab_specs(
            &HotkeyRuntimeTarget::from_preferences(
                &prefs,
                &crate::default_linux_platform_profile(),
            ),
            Some(session_id),
        );
        assert!(armed.iter().any(|spec| spec.action == X11Action::EnterStop(session_id)
            && spec.symbol == 0xff0d
            && spec.states == 0));
        assert!(armed.iter().any(|spec| spec.action == X11Action::EnterStop(session_id)
            && spec.symbol == 0xff8d
            && spec.states == 0));
    }

    #[test]
    fn reconciler_arms_enter_without_disturbing_held_dictation_hotkey() {
        let mut reconciler = GrabReconciler::default();
        let dictation_spec = RawGrabSpec {
            symbol: 0x20,
            states: 4,
            action: X11Action::Dictation,
        };
        let mut desired = HashMap::from([((65, 4), dictation_spec.clone())]);
        let (ops, released) = reconciler.reconcile(&desired, |_| false);
        assert_eq!(ops, vec![GrabOp::Grab(65, 4)]);
        assert!(released.is_empty());

        // Dictation hotkey is physically held when Enter-stop arms.
        let press = reconciler.handle_key_press(65, 4);
        assert!(matches!(press, Some(LinuxHotkeyEvent::DictationPressed { .. })));

        let session_id = SessionId::new();
        desired.insert(
            (36, 0),
            RawGrabSpec {
                symbol: 0xff0d,
                states: 0,
                action: X11Action::EnterStop(session_id),
            },
        );
        let (ops, released) = reconciler.reconcile(&desired, |code| code == 65);
        assert_eq!(ops, vec![GrabOp::Grab(36, 0)]);
        assert!(released.is_empty());

        // Releasing dictation hotkey still emits DictationReleased cleanly.
        let release = reconciler.handle_key_release(65);
        assert!(matches!(
            release,
            Some(LinuxHotkeyEvent::DictationReleased { .. })
        ));
    }

    #[test]
    fn reconciler_drains_held_enter_on_disarm_and_never_wedges_next_session() {
        let mut reconciler = GrabReconciler::default();
        let dictation_spec = RawGrabSpec {
            symbol: 0x20,
            states: 4,
            action: X11Action::Dictation,
        };
        let session_1 = SessionId::new();
        let enter_1 = RawGrabSpec {
            symbol: 0xff0d,
            states: 0,
            action: X11Action::EnterStop(session_1),
        };
        let mut desired = HashMap::from([((65, 4), dictation_spec.clone()), ((36, 0), enter_1)]);
        let (ops, _) = reconciler.reconcile(&desired, |_| false);
        assert_eq!(ops.len(), 2);

        // User presses Enter to stop session_1.
        assert_eq!(
            reconciler.handle_key_press(36, 0),
            Some(LinuxHotkeyEvent::DictationEnterStopRequested {
                session_id: session_1
            })
        );

        // Host disarms Enter-stop while Enter (36) is still physically held.
        desired.remove(&(36, 0));
        let (ops, released) = reconciler.reconcile(&desired, |code| code == 36);
        assert!(ops.is_empty(), "held Enter must stay grabbed while draining");
        assert!(released.is_empty());
        assert!(reconciler.has_pending());
        // Repeat while draining is absorbed without emitting another stop.
        assert_eq!(reconciler.handle_key_press(36, 0), None);

        // Once physical Enter is released (even if KEY_RELEASE was missed), ungrab and clear `held`.
        let (ops, released) = reconciler.reconcile(&desired, |_| false);
        assert_eq!(ops, vec![GrabOp::Ungrab(36, 0)]);
        assert!(released.is_empty());
        assert!(!reconciler.has_pending());

        // Next session arms Enter and its first press works immediately (not wedged in `held`).
        let session_2 = SessionId::new();
        desired.insert(
            (36, 0),
            RawGrabSpec {
                symbol: 0xff0d,
                states: 0,
                action: X11Action::EnterStop(session_2),
            },
        );
        let (ops, _) = reconciler.reconcile(&desired, |_| false);
        assert_eq!(ops, vec![GrabOp::Grab(36, 0)]);
        assert_eq!(
            reconciler.handle_key_press(36, 0),
            Some(LinuxHotkeyEvent::DictationEnterStopRequested {
                session_id: session_2
            })
        );
    }

    #[test]
    fn reconciler_defers_grabbing_held_enter_without_blocking_other_grabs() {
        let mut reconciler = GrabReconciler::default();
        let session_id = SessionId::new();
        let desired = HashMap::from([
            (
                (65, 4),
                RawGrabSpec {
                    symbol: 0x20,
                    states: 4,
                    action: X11Action::Dictation,
                },
            ),
            (
                (36, 0),
                RawGrabSpec {
                    symbol: 0xff0d,
                    states: 0,
                    action: X11Action::EnterStop(session_id),
                },
            ),
        ]);

        // Enter (36) is held when arming -> dictation (65) grabs immediately, Enter waits.
        let (ops, _) = reconciler.reconcile(&desired, |code| code == 36);
        assert_eq!(ops, vec![GrabOp::Grab(65, 4)]);
        assert!(reconciler.has_pending());

        // Once Enter is released, it grabs without touching dictation.
        let (ops, _) = reconciler.reconcile(&desired, |_| false);
        assert_eq!(ops, vec![GrabOp::Grab(36, 0)]);
        assert!(!reconciler.has_pending());
    }
}
