use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openless_core::{HotkeyRuntimeTarget, UserPreferences};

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
    Qa,
    QuickNote,
    Selection,
    Translation,
    SwitchStyle,
    SkipAuto,
    OpenApp,
    LessComputer,
    LessComputerPanel,
    LessComputerQuick,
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
            Self::LessComputer => LinuxHotkeyEvent::LessComputerPressed { press_id, at: Instant::now() },
            Self::LessComputerPanel => LinuxHotkeyEvent::LessComputerPanelPressed,
            Self::LessComputerQuick => LinuxHotkeyEvent::LessComputerQuickPressed,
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
            Self::LessComputer => Some(LinuxHotkeyEvent::LessComputerReleased {
                press_id,
                at: Instant::now(),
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
    _fcitx5_ready: bool,
) -> bool {
    // Multi-channel startup: on a pure-X11 session the XGrabKey listener is
    // created and armed regardless of fcitx5 readiness. fcitx5, portal and
    // X11 may all listen concurrently; the dispatch layer dedupes repeat
    // deliveries of one physical press inside 120ms (see
    // `crate::hotkeys::LinuxHotkeyDeduplicator`). The readiness parameter is
    // kept for probe-ahead callers; it no longer gates creation.
    let has_wayland = wayland_display.is_some_and(|value| !value.trim().is_empty());
    let has_x11 = x11_display.is_some_and(|value| !value.trim().is_empty());
    !has_wayland && has_x11
}

/// Whether a pure-X11 session should arm the grab listener at startup.
/// Mirrors [`should_enable_x11_fallback`]: session shape only.
pub fn x11_channel_applicable(wayland_display: Option<&str>, x11_display: Option<&str>) -> bool {
    should_enable_x11_fallback(wayland_display, x11_display, true)
}

fn collect_grab_specs(target: &HotkeyRuntimeTarget) -> Vec<RawGrabSpec> {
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
    if target.coding_agent_enabled {
        if let Some(binding) = &target.coding_agent_voice {
            push_binding(binding, X11Action::LessComputer);
        }
        if let Some(binding) = &target.coding_agent_panel {
            push_binding(binding, X11Action::LessComputerPanel);
        }
        if let Some(binding) = &target.coding_agent_quick {
            push_binding(binding, X11Action::LessComputerQuick);
        }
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
    specs
}

pub struct X11HotkeyListener {
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    desired: Arc<Mutex<HotkeyRuntimeTarget>>,
    standby: Arc<AtomicBool>,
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
        // Creation is gated on the session only (pure X11, no Wayland
        // display). fcitx5 readiness must NOT gate creation: the listener
        // is created in standby (`fcitx5_ready` below) and the runtime
        // flips standby as the IME comes and goes, so a dropped IME takes
        // over grabbing on the next loop iteration instead of waiting for
        // the runtime's periodic listener-recreation check. Gating on a
        // hard-coded `false` here previously made the readiness parameter
        // dead code at this call site.
        let pure_x11 = x11_channel_applicable(wayland.as_deref(), x11.as_deref());
        if !pure_x11 {
            return None;
        }
        let _ = fcitx5_ready; // no longer gates creation; see predicate docs
        let api = X11Api::load()?;
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let waker: Arc<Mutex<Option<std::thread::Thread>>> = Arc::new(Mutex::new(None));
        let desired = Arc::new(Mutex::new(HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
        )));
        let active = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let worker_queue = Arc::clone(&queue);
        let worker_waker = Arc::clone(&waker);
        let worker_desired = Arc::clone(&desired);
        let worker_active = Arc::clone(&active);
        let worker_stop = Arc::clone(&stop);
        // Multi-channel: never start in standby (the historical
        // "fcitx5 owns the keys, X11 waits" mode). The grabber is armed
        // immediately; cross-channel duplicates are deduped downstream.
        let standby = Arc::new(AtomicBool::new(false));
        let worker_standby = standby.clone();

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
                    worker_standby,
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
            standby,
            active,
            stop,
            worker: Some(worker),
        })
    }

    pub fn set_standby(&self, standby: bool) {
        self.standby.store(standby, Ordering::Release);
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn set_waker(&self, thread: std::thread::Thread) {
        *self.waker.lock().unwrap() = Some(thread);
    }

    pub fn sync_preferences(&self, preferences: &UserPreferences) {
        let next = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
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

fn run_x11_loop(
    api: X11Api,
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    desired: Arc<Mutex<HotkeyRuntimeTarget>>,
    active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    standby: Arc<AtomicBool>,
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
        let _ = ready_tx.send(true);

        let mut current_target: Option<HotkeyRuntimeTarget> = None;
        let mut grabbed: Vec<(c_int, c_uint)> = Vec::new();
        let mut lookup: HashMap<(u8, c_uint), RawGrabSpec> = HashMap::new();
        let mut held: HashMap<(u8, c_uint), (u64, RawGrabSpec)> = HashMap::new();

        while !stop.load(Ordering::Acquire) {
            // Keep the display connected, but never steal keys from the IME.
            // Let an outstanding press receive its matching release first.
            if standby.load(Ordering::Acquire) && held.is_empty() {
                if current_target.take().is_some() {
                    for (keycode, mask) in grabbed.drain(..) {
                        (api.ungrab_key)(display, keycode, mask, root);
                    }
                    (api.flush)(display);
                    lookup.clear();
                }
                active.store(false, Ordering::Release);
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            let next_target = desired.lock().unwrap().clone();
            if current_target.as_ref() != Some(&next_target) {
                for (keycode, mask) in grabbed.drain(..) {
                    (api.ungrab_key)(display, keycode, mask, root);
                }
                lookup.clear();
                let specs = collect_grab_specs(&next_target);
                let mut keymap = [0 as c_char; 32];
                (api.query_keymap)(display, keymap.as_mut_ptr());
                if specs.iter().any(|spec| {
                    let code = (api.keysym_to_keycode)(display, spec.symbol as c_ulong) as usize;
                    code != 0 && keymap[code / 8] as u8 & (1 << (code % 8)) != 0
                }) {
                    std::thread::sleep(Duration::from_millis(16));
                    continue;
                }
                for spec in specs {
                    let keycode = (api.keysym_to_keycode)(display, spec.symbol as c_ulong);
                    if keycode == 0 {
                        continue;
                    }
                    lookup.insert((keycode, spec.states), spec.clone());
                    for extra in IGNORED_MODIFIERS {
                        let mask = spec.states | extra;
                        (api.grab_key)(
                            display,
                            keycode as c_int,
                            mask,
                            root,
                            0,
                            GRAB_MODE_ASYNC,
                            GRAB_MODE_ASYNC,
                        );
                        grabbed.push((keycode as c_int, mask));
                    }
                }
                (api.flush)(display);
                active.store(!grabbed.is_empty(), Ordering::Release);
                current_target = Some(next_target);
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
                if kind == KEY_PRESS {
                    if let Some(spec) = lookup.get(&(keycode, mods)) {
                        if held.contains_key(&(keycode, mods)) {
                            continue;
                        }
                        let press_id = crate::hotkeys::next_press_id();
                        held.insert((keycode, mods), (press_id, spec.clone()));
                        let ev = spec.action.press(press_id, spec.symbol, spec.states);
                        queue.lock().unwrap().push_back(ev);
                        wake_thread(&waker);
                    }
                } else if kind == KEY_RELEASE {
                    let key_entry = held
                        .keys()
                        .find(|(code, _)| *code == keycode)
                        .copied();
                    if let Some(entry_key) = key_entry {
                        if let Some((press_id, spec)) = held.remove(&entry_key) {
                            if let Some(ev) = spec.action.release(press_id, spec.symbol, spec.states) {
                                queue.lock().unwrap().push_back(ev);
                                wake_thread(&waker);
                            }
                        }
                    }
                }
            }

            if !processed {
                std::thread::sleep(Duration::from_millis(16));
            }
        }

        for (_, (press_id, spec)) in held.drain() {
            if let Some(ev) = spec.action.release(press_id, spec.symbol, spec.states) {
                queue.lock().unwrap().push_back(ev);
                wake_thread(&waker);
            }
        }
        for (keycode, mask) in grabbed.drain(..) {
            (api.ungrab_key)(display, keycode, mask, root);
        }
        (api.flush)(display);
        (api.close_display)(display);
        active.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_channel_arms_on_pure_x11_regardless_of_fcitx5() {
        // Multi-channel concurrent listeners: fcitx5 readiness no longer
        // disables the pure-X11 grab channel (dedupe happens downstream).
        assert!(should_enable_x11_fallback(None, Some(":0"), false));
        assert!(should_enable_x11_fallback(None, Some(":0"), true));
        assert!(should_enable_x11_fallback(Some("  "), Some(":1"), false));
        assert!(!should_enable_x11_fallback(Some("wayland-0"), Some(":0"), false));
        assert!(!should_enable_x11_fallback(Some("wayland-0"), Some(":0"), true));
        assert!(!should_enable_x11_fallback(None, None, false));
        assert!(x11_channel_applicable(None, Some(":0")));
        assert!(!x11_channel_applicable(Some("wayland-0"), Some(":0")));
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
        let specs = collect_grab_specs(&HotkeyRuntimeTarget::from_preferences(
            &prefs,
            &crate::default_linux_platform_profile(),
        ));
        assert!(specs.iter().any(|spec| spec.action == X11Action::SkipAuto
            && spec.symbol == 0x20
            && spec.states == 12));
    }
    #[test]
    fn x11_fallback_stays_off_on_wayland() {
        // Wayland sessions never use the X11 grabber, even with an
        // XWayland DISPLAY present: key capture stays on fcitx5/portal.
        // (A ready fcitx5 no longer forces standby — multi-channel mode
        // keeps every applicable channel armed and dedupes downstream.)
        assert!(!should_enable_x11_fallback(Some("wayland-0"), Some(":0"), false));
        assert!(!should_enable_x11_fallback(Some("wayland-0"), Some(":0"), true));
    }

}
