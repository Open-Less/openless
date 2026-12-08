//! Global hotkey listener emitting Pressed, Released, and cancel edge events.

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

#[path = "shift_translation.rs"]
mod shift_translation;
use shift_translation::ShiftTranslationGesture;
pub use shift_translation::{ShiftTranslationContext, ShiftTranslationSource};
pub type SkipAutoStyleSource = Arc<dyn Fn() -> Option<(ShiftTranslationContext, HotkeyTrigger)> + Send + Sync>;

use crate::types::HotkeyTrigger;
use crate::types::{HotkeyAdapterKind, HotkeyBinding, HotkeyCapability, HotkeyInstallError};

static CAPSULE_MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_capsule_menu_open(open: bool) {
    CAPSULE_MENU_OPEN.store(open, std::sync::atomic::Ordering::SeqCst);
}

fn capsule_menu_open() -> bool {
    CAPSULE_MENU_OPEN.load(std::sync::atomic::Ordering::SeqCst)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed {
        at: Instant,
        press_id: u64,
    },
    Released {
        at: Instant,
        press_id: u64,
        combined: bool,
    },
    TranslationModifierPressed,
    TranslationShiftTapped(ShiftTranslationContext),
    SkipAutoStyleTapped(ShiftTranslationContext),
    QaShortcutPressed,
    SelectionPolishShortcutPressed,
    SelectionPolishShortcutReleased,
    FnRecordingPressed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyCombinedEdge {
    pub at: Instant,
    pub press_id: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn shared_with_held_latches() -> Shared {
        Shared {
            binding: RwLock::new(HotkeyBinding::default_for_profile(
                &crate::build_identity::platform_profile(),
            )),
            trigger_held: AtomicBool::new(true),
            trigger_press_id: AtomicU64::new(42),
            trigger_companion_seen: AtomicU64::new(42),
            qa_trigger: RwLock::new(None),
            qa_trigger_held: AtomicBool::new(true),
            selection_polish_trigger: RwLock::new(None),
            selection_polish_trigger_held: AtomicBool::new(true),
            translation_trigger: RwLock::new(None),
            translation_trigger_held: AtomicBool::new(true),
            skip_style_source: RwLock::new(None),
            skip_style_gesture: parking_lot::Mutex::new(crate::hotkey::shift_translation::ShiftTranslationGesture::default()),
            shift_source: RwLock::new(None),
            shift_gesture: parking_lot::Mutex::new(
                crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
            ),
            recording_active: AtomicBool::new(false),
            recording_fn_held: AtomicBool::new(false),
        }
    }

    #[test]
    fn reset_shared_held_state_clears_all_shortcut_latches() {
        let shared = shared_with_held_latches();
        reset_shared_held_state(&shared);

        assert!(!shared.trigger_held.load(Ordering::SeqCst));
        assert_eq!(shared.trigger_press_id.load(Ordering::SeqCst), 0);
        assert_eq!(shared.trigger_companion_seen.load(Ordering::SeqCst), 0);
        assert!(!shared.qa_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.selection_polish_trigger_held.load(Ordering::SeqCst));
        assert!(!shared.translation_trigger_held.load(Ordering::SeqCst));
    }

    #[test]
    fn update_binding_resets_only_dictation_latch() {
        let shared = shared_with_held_latches();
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
    }

    #[test]
    fn update_modifier_shortcuts_resets_only_modifier_latches() {
        let shared = shared_with_held_latches();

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
    }
}

pub trait HotkeyAdapter: Send + Sync {
    fn kind(&self) -> HotkeyAdapterKind;
    fn update_binding(&self, binding: HotkeyBinding);
    fn update_modifier_shortcuts(
        &self,
        qa_trigger: Option<HotkeyTrigger>,
        selection_polish_trigger: Option<HotkeyTrigger>,
        translation_trigger: Option<HotkeyTrigger>,
    );
    fn reset_held_state(&self);
    fn is_trigger_held(&self) -> bool {
        false
    }
    fn set_shift_translation_source(&self, _source: ShiftTranslationSource) {}
    fn set_skip_auto_style_source(&self, _source: SkipAutoStyleSource) {}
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
    recording_active: AtomicBool,
    recording_fn_held: AtomicBool,
}

pub struct HotkeyMonitor {
    adapter: Box<dyn HotkeyAdapter>,
}

impl HotkeyMonitor {
    /// Spawns the OS hotkey listener thread and waits until hook installation confirms.
    pub fn start(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
    ) -> Result<Self, HotkeyInstallError> {
        Ok(Self {
            adapter: platform::start_adapter(binding, tx, cancel_tx, combo_tx)?,
        })
    }

    pub fn update_binding(&self, binding: HotkeyBinding) {
        self.adapter.update_binding(binding);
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

    pub fn kind(&self) -> HotkeyAdapterKind {
        self.adapter.kind()
    }

    pub fn reset_held_state(&self) {
        self.adapter.reset_held_state();
    }

    pub fn is_trigger_held(&self) -> bool {
        self.adapter.is_trigger_held()
    }

    pub fn set_recording_active(&self, active: bool) {
        self.adapter.set_recording_active(active);
    }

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

fn send_combo_abort_or_log(tx: &Sender<HotkeyCombinedEdge>, press_id: u64) {
    if let Err(e) = tx.send(HotkeyCombinedEdge {
        at: Instant::now(),
        press_id,
    }) {
        log::warn!("[hotkey] 组合键撤销事件发送失败: {e}");
    }
}

static NEXT_PRESS_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_press_id() -> u64 {
    NEXT_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Swallows Esc keydown exclusively while an active dictation session owns the capsule.
static ESC_EXCLUSIVE: AtomicBool = AtomicBool::new(false);

pub fn set_esc_exclusive(active: bool) {
    ESC_EXCLUSIVE.store(active, std::sync::atomic::Ordering::SeqCst);
}

fn esc_exclusive() -> bool {
    ESC_EXCLUSIVE.load(std::sync::atomic::Ordering::SeqCst)
}
type StartupTx<T> = mpsc::Sender<Result<T, HotkeyInstallError>>;

struct ListenerThread<T> {
    shared: Arc<Shared>,
    startup: T,
}

fn start_listener_thread<T, F>(
    binding: HotkeyBinding,
    tx: Sender<HotkeyEvent>,
    cancel_tx: Sender<()>,
    combo_tx: Sender<HotkeyCombinedEdge>,
    thread_name: &str,
    startup_timeout_message: &'static str,
    run_listen_loop: F,
) -> Result<ListenerThread<T>, HotkeyInstallError>
where
    T: Send + 'static,
    F: FnOnce(
            Arc<Shared>,
            Sender<HotkeyEvent>,
            Sender<()>,
            Sender<HotkeyCombinedEdge>,
            StartupTx<T>,
        ) + Send
        + 'static,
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
        skip_style_gesture: parking_lot::Mutex::new(crate::hotkey::shift_translation::ShiftTranslationGesture::default()),
        shift_source: RwLock::new(None),
        shift_gesture: parking_lot::Mutex::new(
            crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
        ),
        recording_active: AtomicBool::new(false),
        recording_fn_held: AtomicBool::new(false),
    });

    let thread_shared = Arc::clone(&shared);
    let (status_tx, status_rx) = mpsc::channel::<Result<T, HotkeyInstallError>>();
    std::thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || run_listen_loop(thread_shared, tx, cancel_tx, combo_tx, status_tx))
        .map_err(|e| install_error("spawn_failed", format!("hotkey 线程启动失败: {e}")))?;

    match status_rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(startup)) => Ok(ListenerThread { shared, startup }),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(install_error("startup_timeout", startup_timeout_message)),
    }
}

fn update_shared_binding(shared: &Shared, binding: HotkeyBinding) {
    {
        let mut current = shared.binding.write();
        if *current == binding {
            return;
        }
        *current = binding;
        shared.shift_gesture.lock().reset();
    shared.skip_style_gesture.lock().reset();
    }
    shared
        .trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .trigger_press_id
        .store(0, std::sync::atomic::Ordering::SeqCst);
    shared
        .trigger_companion_seen
        .store(0, std::sync::atomic::Ordering::SeqCst);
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
    shared
        .selection_polish_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .translation_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
}

fn reset_shared_held_state(shared: &Shared) {
    shared
        .trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .trigger_companion_seen
        .store(0, std::sync::atomic::Ordering::SeqCst);
    shared
        .trigger_press_id
        .store(0, std::sync::atomic::Ordering::SeqCst);
    shared
        .qa_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .selection_polish_trigger_held
        .store(false, std::sync::atomic::Ordering::SeqCst);
    shared
        .translation_trigger_held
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

fn observe_shift(
    shared: &Shared,
    tx: &Sender<HotkeyEvent>,
    key: u16,
    shift: bool,
    down: bool,
    other: bool,
) {
    let context = if shared
        .recording_active
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        None
    } else {
        shared
            .shift_source
            .read()
            .as_ref()
            .and_then(|source| source())
    };
    #[cfg(any(target_os = "macos", target_os = "windows"))]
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
        send_or_log(tx, HotkeyEvent::TranslationShiftTapped(context));
    }
}

fn skip_style_context(shared: &Shared) -> Option<(ShiftTranslationContext, HotkeyTrigger)> {
    if cfg!(target_os = "windows") { return None; }
    if shared.recording_active.load(std::sync::atomic::Ordering::SeqCst) { return None; }
    shared.skip_style_source.read().as_ref().and_then(|source| source())
}

fn observe_skip_style(
    shared: &Shared,
    tx: &Sender<HotkeyEvent>,
    key: u16,
    down: bool,
    other: bool,
) {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let (context, target) = match skip_style_context(shared) {
        Some((mut context, trigger)) => {
            context.held_recording_key = platform::held_recording_key(shared);
            context.tap_count = 1;
            (Some(context), Some(platform::skip_style_key(trigger)))
        },
        None => (None, None),
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (context, target): (Option<ShiftTranslationContext>, Option<u16>) = (None, None);
    let now = Instant::now();
    let mut gesture = shared.skip_style_gesture.lock();
    if let Some(context) = gesture.observe(context, key, target == Some(key), down, other, now) {
        send_or_log(tx, HotkeyEvent::SkipAutoStyleTapped(context));
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {

    use super::{
        HotkeyAdapter, HotkeyBinding, HotkeyCombinedEdge, HotkeyEvent, HotkeyInstallError,
    };
    use std::sync::mpsc::Sender;

    pub fn start_adapter(
        _binding: HotkeyBinding,
        _tx: Sender<HotkeyEvent>,
        _cancel_tx: Sender<()>,
        _combo_tx: Sender<HotkeyCombinedEdge>,
    ) -> Result<Box<dyn HotkeyAdapter>, HotkeyInstallError> {
        Err(HotkeyInstallError {
            code: "hotkey_unsupported".to_string(),
            message: "当前平台不提供原生全局热键后端".to_string(),
        })
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod platform {
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;

    use super::{
        esc_exclusive, install_error, reset_shared_held_state, send_cancel_or_log,
        send_combo_abort_or_log, send_or_log, start_listener_thread, update_shared_binding,
        update_shared_modifier_shortcuts, HotkeyAdapter, HotkeyCombinedEdge, HotkeyEvent, Shared,
        StartupTx,
    };
    use crate::types::{
        HotkeyAdapterKind, HotkeyBinding, HotkeyInstallError, HotkeyMode, HotkeyTrigger,
    };

    pub fn start_adapter(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
    ) -> Result<Box<dyn HotkeyAdapter>, HotkeyInstallError> {
        let listener = start_listener_thread(
            binding,
            tx,
            cancel_tx,
            combo_tx,
            "openless-hotkey-mac-event-tap",
            "hotkey hook 启动超时",
            run_listen_loop,
        )?;
        Ok(Box::new(MacHotkeyAdapter {
            shared: listener.shared,
            handles: listener.startup,
        }))
    }

    /// CoreFoundation tap and runloop handles used to stop the macOS listener thread.
    struct MacShutdownHandles {
        tap: std::sync::Mutex<Option<CfMachPortRef>>,
        runloop: std::sync::Mutex<Option<CfRunLoopRef>>,
    }

    unsafe impl Send for MacShutdownHandles {}
    unsafe impl Sync for MacShutdownHandles {}

    struct MacHotkeyAdapter {
        shared: Arc<Shared>,
        handles: Arc<MacShutdownHandles>,
    }

    impl HotkeyAdapter for MacHotkeyAdapter {
        fn kind(&self) -> HotkeyAdapterKind {
            HotkeyAdapterKind::MacEventTap
        }

        fn update_binding(&self, binding: HotkeyBinding) {
            update_shared_binding(&self.shared, binding);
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

        fn reset_held_state(&self) {
            reset_shared_held_state(&self.shared);
        }
        fn set_recording_active(&self, active: bool) {
            self.shared.recording_active.store(active, Ordering::SeqCst);
            self.shared.shift_gesture.lock().reset();
            self.shared.skip_style_gesture.lock().reset();
            if !active {
                self.shared.recording_fn_held.store(false, Ordering::SeqCst);
            }
        }

        fn shutdown(&self) {
            let tap = self.handles.tap.lock().ok().and_then(|mut g| g.take());
            if let Some(tap) = tap {
                unsafe { CGEventTapEnable(tap, false) };
            }
            let runloop = self.handles.runloop.lock().ok().and_then(|mut g| g.take());
            if let Some(rl) = runloop {
                unsafe { CFRunLoopStop(rl) };
            }
        }
    }

    #[repr(C)]
    struct OpaqueCgEvent(c_void);
    // SAFETY: NSEvent's public signature uses an opaque __CGEvent pointer.
    unsafe impl objc2::encode::RefEncode for OpaqueCgEvent {
        const ENCODING_REF: objc2::encode::Encoding =
            objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
    }
    type CgEventRef = *mut OpaqueCgEvent;

    #[repr(C)]
    struct OpaqueCfMachPort(c_void);
    type CfMachPortRef = *mut OpaqueCfMachPort;

    #[repr(C)]
    struct OpaqueCfRunLoop(c_void);
    type CfRunLoopRef = *mut OpaqueCfRunLoop;

    #[repr(C)]
    struct OpaqueCfRunLoopSource(c_void);
    type CfRunLoopSourceRef = *mut OpaqueCfRunLoopSource;

    type CfStringRef = *const c_void;
    type CfAllocatorRef = *const c_void;

    type CgEventMask = u64;
    type CgEventType = u32;
    type CgEventTapLocation = u32;
    type CgEventTapPlacement = u32;
    type CgEventTapOptions = u32;
    type CgEventField = u32;
    type CgEventFlags = u64;

    const SESSION_EVENT_TAP: CgEventTapLocation = 1;
    const HEAD_INSERT: CgEventTapPlacement = 0;
    const TAP_OPTION_DEFAULT: CgEventTapOptions = 0;

    const KEY_DOWN: CgEventType = 10;
    const KEY_UP: CgEventType = 11;
    const FLAGS_CHANGED: CgEventType = 12;
    /// Brightness / volume / keyboard-backlight and similar macOS function-layer
    /// actions are delivered as system-defined events instead of KEY_DOWN.
    const SYSTEM_DEFINED: CgEventType = 14;
    const TAP_DISABLED_BY_TIMEOUT: CgEventType = 0xFFFF_FFFE;
    const TAP_DISABLED_BY_USER_INPUT: CgEventType = 0xFFFF_FFFF;

    const KEYBOARD_EVENT_KEYCODE: CgEventField = 9;
    const SPACE_KEYCODE: i64 = 49;
    const SOURCE_PID_FIELD: CgEventField = 41;
    const SOURCE_USER_DATA_FIELD: CgEventField = 42;
    const REPLAYED_SPACE: i64 = 0x4f4c5350414345;
    const SPACE_FIRST_GRACE: std::time::Duration = std::time::Duration::from_millis(32);
    const MOUSE_DOWN: [CgEventType; 3] = [1, 3, 25];

    const FLAG_MASK_SHIFT: CgEventFlags = 0x0002_0000;
    const FLAG_MASK_CONTROL: CgEventFlags = 0x0004_0000;
    const FLAG_MASK_ALTERNATE: CgEventFlags = 0x0008_0000;
    const FLAG_MASK_COMMAND: CgEventFlags = 0x0010_0000;
    const FLAG_MASK_SECONDARY_FN: CgEventFlags = 0x0080_0000;

    const ESC_KEYCODE: i64 = 53;
    // IOKit ev_keymap.h: subtype 8 auxiliary keys (0..=23 scanned media/brightness; 25 is Globe/Fn).
    const NX_SUBTYPE_AUX_CONTROL_BUTTONS: i16 = 8;
    const NX_NUM_SCANNED_SPECIAL_KEYS: u16 = 24;
    const FN_TAP_MAX_DURATION: std::time::Duration = std::time::Duration::from_millis(350);

    type CgEventTapCallBack = extern "C" fn(
        proxy: *mut c_void,
        event_type: CgEventType,
        event: CgEventRef,
        user_info: *mut c_void,
    ) -> CgEventRef;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventTapCreate(
            tap: CgEventTapLocation,
            place: CgEventTapPlacement,
            options: CgEventTapOptions,
            events_of_interest: CgEventMask,
            callback: CgEventTapCallBack,
            user_info: *mut c_void,
        ) -> CfMachPortRef;
        fn CGEventTapEnable(tap: CfMachPortRef, enable: bool);
        fn CGEventGetIntegerValueField(event: CgEventRef, field: CgEventField) -> i64;
        fn CGEventGetFlags(event: CgEventRef) -> CgEventFlags;
        fn CGEventCreateCopy(event: CgEventRef) -> CgEventRef;
        fn CGEventSetIntegerValueField(event: CgEventRef, field: CgEventField, value: i64);
        fn CGEventTapPostEvent(proxy: *mut c_void, event: CgEventRef);
        fn CGEventPost(tap: CgEventTapLocation, event: CgEventRef);
        #[cfg(test)]
        fn CGEventCreateKeyboardEvent(source: *mut c_void, key: u16, down: bool) -> CgEventRef;
        #[cfg(test)]
        fn CGEventSetFlags(event: CgEventRef, flags: CgEventFlags);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFMachPortCreateRunLoopSource(
            allocator: CfAllocatorRef,
            port: CfMachPortRef,
            order: isize,
        ) -> CfRunLoopSourceRef;
        fn CFRunLoopGetCurrent() -> CfRunLoopRef;
        fn CFRunLoopAddSource(rl: CfRunLoopRef, source: CfRunLoopSourceRef, mode: CfStringRef);
        fn CFRunLoopRun();
        fn CFRunLoopStop(rl: CfRunLoopRef);
        fn CFAbsoluteTimeGetCurrent() -> f64;
        fn CFRunLoopTimerCreate(
            allocator: CfAllocatorRef, fire: f64, interval: f64, flags: usize, order: isize,
            callback: extern "C" fn(*mut c_void, *mut c_void), context: *mut TimerContext,
        ) -> *mut c_void;
        fn CFRunLoopAddTimer(rl: CfRunLoopRef, timer: *mut c_void, mode: CfStringRef);
        fn CFRunLoopTimerSetNextFireDate(timer: *mut c_void, fire: f64);
        fn CFRunLoopTimerInvalidate(timer: *mut c_void);
        fn CFRelease(value: *const c_void);
        static kCFRunLoopCommonModes: CfStringRef;
    }

    #[repr(C)]
    struct TimerContext {
        version: isize,
        data: *mut c_void,
        retain: *const c_void,
        release: *const c_void,
        description: *const c_void,
    }

    struct PendingSpace {
        event: CgEventRef,
        foreground: u32,
        space_epoch: u64,
        deadline: std::time::Instant,
    }

    impl Drop for PendingSpace {
        fn drop(&mut self) {
            unsafe { CFRelease(self.event.cast()) };
        }
    }

    impl PendingSpace {
        fn current(&self) -> bool {
            self.space_epoch == crate::ask_window::active_space_epoch()
                && crate::ask_window::foreground_pid() == Some(self.foreground)
                && !crate::unicode_keystroke::is_secure_input_enabled()
        }

        fn replay(&self, proxy: *mut c_void) {
            if !self.current() {
                return;
            }
            unsafe {
                CGEventSetIntegerValueField(self.event, SOURCE_USER_DATA_FIELD, REPLAYED_SPACE);
                if proxy.is_null() {
                    CGEventPost(SESSION_EVENT_TAP, self.event);
                } else {
                    CGEventTapPostEvent(proxy, self.event);
                }
            }
        }
    }

    extern "C" fn flush_space_timer(_: *mut c_void, data: *mut c_void) {
        let ctx = unsafe { &*(data as *const CallbackContext) };
        if let Some(pending) = ctx.pending_space.lock().take() {
            pending.replay(std::ptr::null_mut());
        }
    }

    struct CallbackContext {
        shared: Arc<Shared>,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
        fn_pressed_at: parking_lot::Mutex<Option<std::time::Instant>>,
        handles: Arc<MacShutdownHandles>,
        pending_space: parking_lot::Mutex<Option<PendingSpace>>,
        space_timer: *mut c_void,
        space_down: std::sync::atomic::AtomicBool,
    }

    unsafe impl Send for CallbackContext {}
    unsafe impl Sync for CallbackContext {}

    fn run_listen_loop(
        shared: Arc<Shared>,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
        status_tx: StartupTx<Arc<MacShutdownHandles>>,
    ) {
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
        let handles = Arc::new(MacShutdownHandles {
            tap: std::sync::Mutex::new(None),
            runloop: std::sync::Mutex::new(None),
        });
        let context = Box::into_raw(Box::new(CallbackContext {
            shared,
            tx,
            cancel_tx,
            combo_tx,
            fn_pressed_at: parking_lot::Mutex::new(None),
            handles: Arc::clone(&handles),
            pending_space: parking_lot::Mutex::new(None),
            space_timer: std::ptr::null_mut(),
            space_down: std::sync::atomic::AtomicBool::new(false),
        }));

        unsafe {
            let tap = CGEventTapCreate(
                SESSION_EVENT_TAP,
                HEAD_INSERT,
                TAP_OPTION_DEFAULT,
                mask,
                tap_callback,
                context as *mut c_void,
            );
            if tap.is_null() {
                log::warn!(
                    "[hotkey] CGEventTapCreate 失败 — Accessibility 权限未授予。Coordinator 会重试。"
                );
                let _ = Box::from_raw(context);
                let _ = status_tx.send(Err(install_error(
                    "accessibility_denied",
                    "hotkey hook 安装失败（辅助功能权限未授予）",
                )));
                return;
            }
            *handles.tap.lock().unwrap() = Some(tap);
            let _activity_monitor = openless_core::dictation_references::InputMonitorLease::new();

            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
            let runloop = CFRunLoopGetCurrent();
            let mut timer_context = TimerContext {
                version: 0,
                data: context.cast(),
                retain: std::ptr::null(),
                release: std::ptr::null(),
                description: std::ptr::null(),
            };
            let parked = CFAbsoluteTimeGetCurrent() + 1.0e8;
            let timer = CFRunLoopTimerCreate(
                std::ptr::null(), parked, 1.0e8, 0, 0, flush_space_timer, &mut timer_context,
            );
            (*context).space_timer = timer;
            if !timer.is_null() {
                CFRunLoopAddTimer(runloop, timer, kCFRunLoopCommonModes);
            }
            *handles.runloop.lock().unwrap() = Some(runloop);
            CFRunLoopAddSource(runloop, source, kCFRunLoopCommonModes);
            CGEventTapEnable(tap, true);

            log::info!("[hotkey] CGEventTap 已启动");
            let _ = status_tx.send(Ok(handles));
            CFRunLoopRun();
            if !timer.is_null() {
                CFRunLoopTimerInvalidate(timer);
                CFRelease(timer);
            }
            let _ = Box::from_raw(context);
        }
    }

    extern "C" fn tap_callback(
        proxy: *mut c_void,
        event_type: CgEventType,
        event: CgEventRef,
        user_info: *mut c_void,
    ) -> CgEventRef {
        if user_info.is_null() {
            return event;
        }
        let ctx = unsafe { &*(user_info as *const CallbackContext) };

        observe_shift_event(ctx, event_type, event);
        match event_type {
            TAP_DISABLED_BY_TIMEOUT | TAP_DISABLED_BY_USER_INPUT => {
                openless_core::dictation_references::invalidate_input_monitor();
                crate::host_document::macos::record_learning_key(-1, 0, false);
                crate::capsule_style_menu::invalidate();
                reset_shared_held_state(&ctx.shared);
                if let Some(pending) = ctx.pending_space.lock().take() {
                    pending.replay(std::ptr::null_mut());
                }
                ctx.space_down.store(false, Ordering::Relaxed);
                crate::ask_window::hotkey::reset_physical_state();
                if let Some(tap) = *ctx.handles.tap.lock().unwrap() {
                    unsafe { CGEventTapEnable(tap, true) };
                }
                return event;
            }
            _ if event.is_null() => return event,
            _ => {}
        }

        if event_type == KEY_DOWN {
            crate::host_document::macos::record_learning_key(
                unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) },
                unsafe { CGEventGetFlags(event) },
                unsafe { CGEventGetIntegerValueField(event, SOURCE_PID_FIELD) } == 0,
            );
        }
        if unsafe { CGEventGetIntegerValueField(event, SOURCE_USER_DATA_FIELD) } == REPLAYED_SPACE {
            return event;
        }
        let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
        let flags = unsafe { CGEventGetFlags(event) };
        let hardware = unsafe { CGEventGetIntegerValueField(event, SOURCE_PID_FIELD) } == 0;
        if hardware && matches!(event_type, KEY_DOWN | 1 | 3 | 6 | 7 | 25 | 27) {
            openless_core::dictation_references::note_input_activity();
        }
        if matches!(event_type, 6 | 7) { return event; }
        if hardware && matches!(event_type, KEY_DOWN | KEY_UP) {
            let key = match keycode {
                126 => Some(crate::capsule_style_menu::Key::ArrowUp),
                125 => Some(crate::capsule_style_menu::Key::ArrowDown),
                36 => Some(crate::capsule_style_menu::Key::Enter),
                53 => Some(crate::capsule_style_menu::Key::Escape),
                _ => None,
            };
            if let Some(key) = key {
                let fn_held = flags & FLAG_MASK_SECONDARY_FN != 0
                    && (crate::ask_window::hotkey::fn_is_held()
                        || crate::side_aware_combo::platform::keycode_is_down(63));
                let modified = fn_held || flags & (FLAG_MASK_SHIFT | FLAG_MASK_CONTROL
                    | FLAG_MASK_ALTERNATE | FLAG_MASK_COMMAND) != 0;
                let repeat = unsafe { CGEventGetIntegerValueField(event, 8) } != 0;
                if crate::capsule_style_menu::key(key, event_type == KEY_DOWN, repeat, modified) {
                    return std::ptr::null_mut();
                }
            }
        }
        let is_fn_down = event_type == FLAGS_CHANGED && hardware && keycode == 63
            && flags & FLAG_MASK_SECONDARY_FN != 0;
        if !is_fn_down {
            if let Some(pending) = ctx.pending_space.lock().take() {
                pending.replay(proxy);
            }
        }
        if hardware && keycode == SPACE_KEYCODE {
            if event_type == KEY_UP {
                ctx.space_down.store(false, Ordering::Relaxed);
            } else if event_type == KEY_DOWN {
                let first = !ctx.space_down.swap(true, Ordering::Relaxed)
                    && unsafe { CGEventGetIntegerValueField(event, 8) } == 0;
                if first
                    && flags & (FLAG_MASK_SHIFT | FLAG_MASK_CONTROL | FLAG_MASK_ALTERNATE
                        | FLAG_MASK_COMMAND | FLAG_MASK_SECONDARY_FN) == 0
                    && !ctx.space_timer.is_null()
                    && !ctx.shared.recording_active.load(Ordering::SeqCst)
                    && crate::ask_window::hotkey::can_buffer_space()
                    && !crate::unicode_keystroke::is_secure_input_enabled()
                {
                    if let Some(foreground) = crate::ask_window::foreground_pid() {
                        let copy = unsafe { CGEventCreateCopy(event) };
                        if !copy.is_null() {
                            *ctx.pending_space.lock() = Some(PendingSpace {
                                event: copy,
                                foreground,
                                space_epoch: crate::ask_window::active_space_epoch(),
                                deadline: std::time::Instant::now() + SPACE_FIRST_GRACE,
                            });
                            unsafe {
                                CFRunLoopTimerSetNextFireDate(
                                    ctx.space_timer, CFAbsoluteTimeGetCurrent() + SPACE_FIRST_GRACE.as_secs_f64(),
                                );
                            }
                            return std::ptr::null_mut();
                        }
                    }
                }
            }
        }
        match event_type {
            FLAGS_CHANGED => {
                let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
                let flags = unsafe { CGEventGetFlags(event) };
                if keycode == 63 || crate::side_aware_combo::platform::side_from_keycode(keycode).is_some() {
                    let down = if keycode == 63 {
                        flags & FLAG_MASK_SECONDARY_FN != 0
                    } else {
                        device_modifier_pressed(keycode, flags)
                            .or_else(|| crate::side_aware_combo::platform::resolve_side_pressed_from_flags(keycode, flags))
                            .unwrap_or_else(|| crate::side_aware_combo::platform::keycode_is_down(keycode))
                    };
                    let handled = ask_key_edge(ctx, event, keycode, down).is_some();
                    if is_fn_down {
                        if let Some(pending) = ctx.pending_space.lock().take() {
                            let paired = handled && pending.deadline > std::time::Instant::now()
                                && pending.current()
                                && ask_key_edge(ctx, pending.event, SPACE_KEYCODE, true)
                                    .is_some_and(|result| result.is_null());
                            if !paired {
                                pending.replay(proxy);
                            }
                        }
                    }
                    if handled {
                        return event;
                    }
                }
                handle_flags_changed(ctx, event);
            }
            KEY_DOWN => {
                let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
                if keycode == ESC_KEYCODE && super::capsule_menu_open() {
                    return event;
                }
                if let Some(result) = ask_key_edge(ctx, event, keycode, true) {
                    return result;
                }
                if !ctx.shared.recording_active.load(Ordering::SeqCst)
                    && crate::side_aware_combo::platform::dispatch_keycode(
                        keycode,
                        false,
                        unsafe { CGEventGetFlags(event) },
                        true,
                    )
                {
                    crate::side_aware_combo::handle_companion_key_down();
                    note_companion_key_down(ctx);
                    return std::ptr::null_mut();
                }
                handle_key_down(ctx, event);
                if keycode == ESC_KEYCODE && esc_exclusive() {
                    return std::ptr::null_mut();
                }
            }
            KEY_UP => {
                let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
                if let Some(result) = ask_key_edge(ctx, event, keycode, false) {
                    return result;
                }
                if crate::side_aware_combo::platform::dispatch_keycode(
                    keycode,
                    false,
                    unsafe { CGEventGetFlags(event) },
                    false,
                ) {
                    return std::ptr::null_mut();
                }
            }
            SYSTEM_DEFINED => {
                if crate::ask_window::hotkey::fn_is_held() {
                    if system_defined_event_payload(event)
                        .is_some_and(|(subtype, data)| is_auxiliary_function_key_event(subtype, data))
                    {
                        crate::ask_window::hotkey::abort_fn_companion();
                    }
                } else {
                    handle_system_defined_event(ctx, || system_defined_event_payload(event));
                }
            }
            _ => {}
        }
        event
    }

    pub(super) fn held_recording_key(shared: &Shared) -> Option<u16> {
        crate::ask_window::hotkey::held_recording_key().or_else(|| {
            super::held_recording_trigger(shared).map(|trigger| trigger_to_keycode(trigger) as u16)
        })
    }

    pub(super) fn skip_style_key(trigger: HotkeyTrigger) -> u16 {
        trigger_to_keycode(trigger) as u16
    }

    fn device_modifier_pressed(key: i64, flags: CgEventFlags) -> Option<bool> {
        let (own, opposite) = match key {
            56 => (0x2, 0x4), 60 => (0x4, 0x2),
            59 => (0x1, 0x2000), 62 => (0x2000, 0x1),
            58 => (0x20, 0x40), 61 => (0x40, 0x20),
            55 => (0x8, 0x10), 54 => (0x10, 0x8),
            _ => return None,
        };
        (flags & (own | opposite) != 0).then_some(flags & own != 0)
    }

    fn observe_shift_event(ctx: &CallbackContext, kind: CgEventType, event: CgEventRef) {
        if event.is_null() { return; }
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
                // IOLLEvent.h device bits distinguish both sides even when the class bit stays set.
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
        super::observe_shift(&ctx.shared, &ctx.tx, key, shift, down, other);
        let target = super::skip_style_context(&ctx.shared).map(|(_, trigger)| skip_style_key(trigger));
        let mut style_other = flags & (FLAG_MASK_SHIFT | FLAG_MASK_CONTROL
            | FLAG_MASK_ALTERNATE | FLAG_MASK_COMMAND | FLAG_MASK_SECONDARY_FN);
        for allowed in [target, held_recording_key(&ctx.shared)].into_iter().flatten() {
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
            if flags & opposite == 0 && (flags & own != 0 || !down) { style_other &= !class; }
        }
        super::observe_skip_style(&ctx.shared, &ctx.tx, key, down, style_other != 0);
    }

    fn ask_key_edge(ctx: &CallbackContext, event: CgEventRef, keycode: i64, down: bool) -> Option<CgEventRef> {
        use crate::ask_window::hotkey::{keyboard_edge, Disposition};
        const AUTOREPEAT_FIELD: CgEventField = 8;
        const SOURCE_PID_FIELD: CgEventField = 41;
        if unsafe { CGEventGetIntegerValueField(event, SOURCE_PID_FIELD) } != 0 {
            return None;
        }
        let repeat = down && unsafe { CGEventGetIntegerValueField(event, AUTOREPEAT_FIELD) } != 0;
        match keyboard_edge(
            u16::try_from(keycode).ok()?,
            down,
            repeat,
            ctx.shared.recording_active.load(Ordering::SeqCst),
        ) {
            Disposition::Stock => None,
            Disposition::Pass => Some(event),
            Disposition::Consume => Some(std::ptr::null_mut()),
        }
    }

    fn handle_flags_changed(ctx: &CallbackContext, event: CgEventRef) {
        let flags = unsafe { CGEventGetFlags(event) };

        if ctx.shared.recording_active.load(Ordering::SeqCst) {
            let fn_active = (flags & FLAG_MASK_SECONDARY_FN) != 0;
            let fn_was_held = ctx.shared.recording_fn_held.load(Ordering::SeqCst);
            if fn_active && !fn_was_held {
                ctx.shared.recording_fn_held.store(true, Ordering::SeqCst);
                log::info!("[hotkey] 录制态检测到 Fn↓ → 上报 FnRecordingPressed");
                send_or_log(&ctx.tx, HotkeyEvent::FnRecordingPressed);
            } else if !fn_active && fn_was_held {
                ctx.shared.recording_fn_held.store(false, Ordering::SeqCst);
                log::info!("[hotkey] 录制态 Fn↑（松开）");
            }
            return;
        }

        let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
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

    /// Handles flagsChanged edges for modifier-only triggers, deferring Fn dispatch until short-press release.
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
        if trigger == HotkeyTrigger::Custom || keycode != trigger_to_keycode(trigger) {
            return;
        }

        let is_active = (flags & trigger_to_flag_mask(trigger)) != 0;
        let was_held = ctx.shared.trigger_held.load(Ordering::SeqCst);
        let tap_only_fn = fn_uses_tap_only_semantics(trigger, mode);

        if is_active && !was_held {
            ctx.shared.trigger_held.store(true, Ordering::SeqCst);
            let press_id = super::next_press_id();
            ctx.shared
                .trigger_press_id
                .store(press_id, Ordering::SeqCst);
            ctx.shared.trigger_companion_seen.store(0, Ordering::SeqCst);
            if tap_only_fn {
                *ctx.fn_pressed_at.lock() = Some(now);
                log::debug!("[hotkey] Fn↓ 等待松开后判定短按 / 功能层操作");
            } else {
                send_or_log(&ctx.tx, HotkeyEvent::Pressed { at: now, press_id });
            }
            return;
        }

        if !is_active && was_held {
            ctx.shared.trigger_held.store(false, Ordering::SeqCst);
            let press_id = ctx.shared.trigger_press_id.swap(0, Ordering::SeqCst);
            if !tap_only_fn {
                send_or_log(
                    &ctx.tx,
                    HotkeyEvent::Released {
                        at: now,
                        press_id,
                        combined: ctx.shared.trigger_companion_seen.load(Ordering::SeqCst)
                            == press_id,
                    },
                );
                return;
            }

            let pressed_at = ctx.fn_pressed_at.lock().take();
            let companion_seen = press_id != 0
                && ctx.shared.trigger_companion_seen.load(Ordering::SeqCst) == press_id;
            let held_for = pressed_at.map(|at| now.saturating_duration_since(at));
            if !companion_seen && held_for.is_some_and(|duration| duration < FN_TAP_MAX_DURATION) {
                let pressed_at = pressed_at.expect("checked above");
                log::info!("[hotkey] Fn tap press_id={} held_ms={}", press_id, held_for.expect("checked above").as_millis());
                send_or_log(
                    &ctx.tx,
                    HotkeyEvent::Pressed {
                        at: pressed_at,
                        press_id,
                    },
                );
                send_or_log(
                    &ctx.tx,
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
            ctx.fn_pressed_at.lock().take();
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
        let active = (flags & trigger_to_flag_mask(trigger)) != 0;
        let was_held = held.load(Ordering::SeqCst);
        if active && !was_held {
            held.store(true, Ordering::SeqCst);
            if matches!(press_event, HotkeyEvent::SelectionPolishShortcutPressed) {
                crate::selection::prefetch_selection_workspace_capture();
            }
            send_or_log(&ctx.tx, press_event);
        } else if !active && was_held {
            held.store(false, Ordering::SeqCst);
            if let Some(release_event) = release_event {
                send_or_log(&ctx.tx, release_event);
            }
        }
    }

    fn handle_key_down(ctx: &CallbackContext, event: CgEventRef) {
        let keycode = unsafe { CGEventGetIntegerValueField(event, KEYBOARD_EVENT_KEYCODE) };
        crate::side_aware_combo::handle_companion_key_down();
        if keycode == ESC_KEYCODE {
            note_companion_key_down(ctx);
            send_cancel_or_log(&ctx.cancel_tx);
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
        if unsafe { libc::pthread_main_np() } != 0 {
            return system_defined_event_payload_on_main(event);
        }
        let address = event as usize;
        let mut payload = None;
        dispatch2::DispatchQueue::main().exec_sync(|| {
            payload = system_defined_event_payload_on_main(address as CgEventRef);
        });
        payload
    }

    fn system_defined_event_payload_on_main(event: CgEventRef) -> Option<(i16, isize)> {
        use objc2::msg_send;
        use objc2::rc::autoreleasepool;
        use objc2::runtime::{AnyClass, AnyObject};

        debug_assert_ne!(unsafe { libc::pthread_main_np() }, 0);
        autoreleasepool(|_| {
            let cls = AnyClass::get("NSEvent")?;
            let ns_event: *mut AnyObject = unsafe { msg_send![cls, eventWithCGEvent: event] };
            if ns_event.is_null() {
                return None;
            }
            let event_type: usize = unsafe { msg_send![ns_event, type] };
            if event_type != SYSTEM_DEFINED as usize {
                return None;
            }
            let subtype: i16 = unsafe { msg_send![ns_event, subtype] };
            let data1: isize = unsafe { msg_send![ns_event, data1] };
            Some((subtype, data1))
        })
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

    /// Emits a combo-abort edge when a non-modifier key is pressed while the trigger is held.
    fn note_companion_key_down(ctx: &CallbackContext) {
        if !ctx.shared.trigger_held.load(Ordering::SeqCst) {
            return;
        }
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
        let deferred_fn = {
            let binding = ctx.shared.binding.read();
            fn_uses_tap_only_semantics(binding.trigger, binding.mode)
        };
        if deferred_fn {
            log::info!("[hotkey] Fn 功能层组合按下 —— 本次短按候选作废");
            return;
        }
        log::info!("[hotkey] 触发键与其他键组合按下 —— 撤销本次触发");
        send_combo_abort_or_log(&ctx.combo_tx, press_id);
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
                skip_style_gesture: parking_lot::Mutex::new(crate::hotkey::shift_translation::ShiftTranslationGesture::default()),
                shift_source: RwLock::new(None),
                shift_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                recording_active: AtomicBool::new(false),
                recording_fn_held: AtomicBool::new(false),
            })
        }

        #[test]
        fn skip_auto_style_mac_passes_both_edges_and_late_releases() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 3, tap_count: 1, held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || Some((context, HotkeyTrigger::LeftCommand))));
            let (ctx, rx, _) = callback_context_with_combo(shared.clone());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(matches!(rx.try_recv().unwrap(), HotkeyEvent::SkipAutoStyleTapped(c) if c.session_id == context.session_id));
            for companion in [8, 54, 500] {
                pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
                let kind = if companion == 54 { FLAGS_CHANGED } else if companion == 500 { 1 } else { KEY_DOWN };
                pass_event(&ctx, kind, companion, FLAG_MASK_COMMAND | 0x18);
                pass_event(&ctx, if kind == KEY_DOWN { KEY_UP } else if kind == 1 { 2 } else { FLAGS_CHANGED }, companion, FLAG_MASK_COMMAND | 0x8);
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
            *shared.skip_style_source.write() = Some(Arc::new(move || Some((context, HotkeyTrigger::LeftCommand))));
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            let next = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(), ..context
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || Some((next, HotkeyTrigger::LeftCommand))));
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
                    std::ptr::null_mut(), kind, event, ctx as *const _ as *mut c_void,
                );
                assert_eq!(returned, event, "event kind={kind}, key={key} must pass");
                CFRelease(event as *const c_void);
            }
        }

        pub(crate) fn style_menu_real_callback_preserves_key_pairs_across_open_close_and_cancel() {
            use crate::capsule_style_menu::{self as menu, Event, Focus};
            let _guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let session = openless_core::SessionId::new();
            let live = Arc::new(parking_lot::Mutex::new(Some(menu::Context {
                session_id: session, style_epoch: 1, mutable: false, skip_auto: true, picker_enabled: true,
                keyboard_available: true, focus: Some(Focus(3, 1)), blocked_keys: [false; 4],
            })));
            let source = live.clone();
            let (send, receive) = mpsc::channel();
            menu::configure(Arc::new(move || source.lock().clone()),
                Arc::new(move |event| send.send(event).is_ok()));
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: session, preferences_revision: 1, tap_count: 1, held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move ||
                Some((context, HotkeyTrigger::LeftCommand))));
            let (ctx, rx, _) = callback_context_with_combo(shared);
            assert!(menu::pending("capsule").is_none());
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(matches!(rx.try_recv().unwrap(), HotkeyEvent::SkipAutoStyleTapped(_)));
            assert!(rx.try_recv().is_err());
            let request = menu::hotkey_toggled(&openless_core::DictationStyleTarget {
                session_id: session, selection: openless_core::DictationStyleSelection::SkipAuto,
                skip_auto_style: true, mutable: false, style_pack_id: None, style_pack_name: None,
                polish_style_pack_id: None, available_styles: vec![],
            }, 1).unwrap();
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
            assert!(matches!(receive.try_recv().unwrap(), Event::Closed(closed) if closed.menu_id == owner.menu_id));
            assert!(menu_callback(&ctx, 126, false, 0, false), "close drains captured release");
            assert!(!menu_callback(&ctx, 36, true, 0, false));
            assert!(!menu_callback(&ctx, 36, false, 0, false));
            let replacement = menu::reservation("capsule", session, None).unwrap();
            menu::commit(replacement.clone(), None).unwrap();
            assert!(!menu_callback(&ctx, 125, true, FLAG_MASK_COMMAND | 0x8, false));
            assert!(!menu_callback(&ctx, 125, false, FLAG_MASK_COMMAND | 0x8, false));
            assert!(receive.try_recv().is_err(), "modified keys stay with the foreground target");
            assert!(menu_callback(&ctx, 125, true, 0, false));
            assert!(matches!(receive.try_recv().unwrap(), Event::Key(_)));
            *live.lock() = None;
            menu::refresh();
            assert!(matches!(receive.try_recv().unwrap(), Event::Closed(_)));
            assert!(menu_callback(&ctx, 125, false, 0, false), "cancel drains captured release");
            assert!(!menu_callback(&ctx, 36, true, 0, false));
            assert!(!menu_callback(&ctx, 36, false, 0, false));
            assert!(receive.try_recv().is_err());
            menu::invalidate();
            menu::configure(Arc::new(|| None), Arc::new(|_| false));
        }

        fn menu_callback(ctx: &CallbackContext, key: u16, down: bool, flags: CgEventFlags, repeat: bool) -> bool {
            unsafe {
                let event = CGEventCreateKeyboardEvent(std::ptr::null_mut(), key, down);
                assert!(!event.is_null());
                CGEventSetFlags(event, flags);
                CGEventSetIntegerValueField(event, SOURCE_PID_FIELD, 0);
                CGEventSetIntegerValueField(event, 8, i64::from(repeat));
                let returned = tap_callback(std::ptr::null_mut(), if down { KEY_DOWN } else { KEY_UP },
                    event, ctx as *const _ as *mut c_void);
                assert!(returned.is_null() || returned == event);
                CFRelease(event as *const c_void);
                returned.is_null()
            }
        }

        pub(crate) fn skip_auto_style_mac_held_ask_controller() {
            let shared = shared(HotkeyTrigger::RightOption);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(),
                preferences_revision: 4, tap_count: 1, held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || Some((context, HotkeyTrigger::LeftCommand))));
            let (ctx, rx, _) = callback_context_with_combo(shared.clone());
            pass_event(&ctx, FLAGS_CHANGED, 61, FLAG_MASK_ALTERNATE | 0x40);
            assert!(!shared.trigger_held.load(Ordering::SeqCst), "Ask bypasses the legacy latch");
            assert_eq!(crate::ask_window::hotkey::held_recording_key(), Some(61));
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_ALTERNATE | 0x40);
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_ALTERNATE | 0x40);
            assert!(matches!(rx.try_recv().unwrap(), HotkeyEvent::SkipAutoStyleTapped(_)));
            let both = FLAG_MASK_COMMAND | 0x8 | FLAG_MASK_ALTERNATE | 0x40;
            pass_event(&ctx, FLAGS_CHANGED, 55, both);
            pass_event(&ctx, KEY_DOWN, 8, both);
            pass_event(&ctx, KEY_UP, 8, both);
            pass_event(&ctx, FLAGS_CHANGED, 55, FLAG_MASK_ALTERNATE | 0x40);
            assert!(rx.try_recv().is_err());
            pass_event(&ctx, FLAGS_CHANGED, 55, both);
            pass_event(&ctx, FLAGS_CHANGED, 61, FLAG_MASK_COMMAND | 0x8);
            pass_event(&ctx, FLAGS_CHANGED, 55, 0);
            assert!(rx.try_recv().is_err());
            assert_eq!(crate::ask_window::hotkey::held_recording_key(), None);
            assert!(rx.try_recv().is_err());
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
            let (ctx, rx, _) = callback_context_with_combo(shared);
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
            let (ctx, rx, _) = callback_context_with_combo(shared);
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
            let (ctx, rx, _) = callback_context_with_combo(shared);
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

        fn callback_context_with_combo(
            shared: Arc<Shared>,
        ) -> (
            CallbackContext,
            mpsc::Receiver<HotkeyEvent>,
            mpsc::Receiver<HotkeyCombinedEdge>,
        ) {
            let (tx, rx) = mpsc::channel();
            let (cancel_tx, _cancel_rx) = mpsc::channel();
            let (combo_tx, combo_rx) = mpsc::channel();
            (
                CallbackContext {
                    shared,
                    tx,
                    cancel_tx,
                    combo_tx,
                    fn_pressed_at: parking_lot::Mutex::new(None),
                    handles: Arc::new(MacShutdownHandles {
                        tap: std::sync::Mutex::new(None),
                        runloop: std::sync::Mutex::new(None),
                    }),
                    pending_space: parking_lot::Mutex::new(None),
                    space_timer: std::ptr::null_mut(),
                    space_down: std::sync::atomic::AtomicBool::new(false),
                },
                rx,
                combo_rx,
            )
        }

        fn callback_context(shared: Arc<Shared>) -> (CallbackContext, mpsc::Receiver<HotkeyEvent>) {
            let (ctx, rx, _combo_rx) = callback_context_with_combo(shared);
            (ctx, rx)
        }

        fn drain_combo(rx: &mpsc::Receiver<HotkeyCombinedEdge>) -> usize {
            rx.try_iter().count()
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
            let (ctx, rx, combo_rx) = callback_context_with_combo(Arc::clone(&shared));

            note_companion_key_down(&ctx);
            assert_eq!(drain_combo(&combo_rx), 0);

            shared.trigger_press_id.store(1, Ordering::SeqCst);
            shared.trigger_held.store(true, Ordering::SeqCst);
            note_companion_key_down(&ctx);
            note_companion_key_down(&ctx);
            assert_eq!(drain_combo(&combo_rx), 1);

            shared.trigger_companion_seen.store(0, Ordering::SeqCst);
            note_companion_key_down(&ctx);
            assert_eq!(drain_combo(&combo_rx), 1);

            assert!(drain(&rx).is_empty());
        }

        #[test]
        fn mac_fn_auto_short_tap_dispatches_only_after_release() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx, combo_rx) = callback_context_with_combo(Arc::clone(&shared));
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
            assert!(matches!(events.as_slice(), (
                [HotkeyEvent::Pressed { press_id: left, .. }, HotkeyEvent::Released { press_id: right, .. }]
            ) if *left != 0 && left == right));
            assert_eq!(drain_combo(&combo_rx), 0);
        }

        #[test]
        fn mac_fn_auto_long_hold_is_reserved_for_system_functions() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Fn);
            shared.binding.write().mode = HotkeyMode::Auto;
            let (ctx, rx, combo_rx) = callback_context_with_combo(Arc::clone(&shared));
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
            assert_eq!(drain_combo(&combo_rx), 0);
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
            let (ctx, rx, combo_rx) = callback_context_with_combo(Arc::clone(&shared));
            let pressed_at = std::time::Instant::now();

            handle_dictation_trigger_flags_changed(
                &ctx,
                trigger_to_keycode(HotkeyTrigger::Fn),
                FLAG_MASK_SECONDARY_FN,
                pressed_at,
            );
            // subtype/data1 encoding for brightness-up (NX_KEYTYPE_BRIGHTNESS_UP=2).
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
            assert_eq!(drain_combo(&combo_rx), 0);
        }

        #[test]
        fn mac_system_defined_event_does_not_abort_non_fn_dictation() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, rx, combo_rx) = callback_context_with_combo(Arc::clone(&shared));
            shared.trigger_press_id.store(7, Ordering::SeqCst);
            shared.trigger_held.store(true, Ordering::SeqCst);

            note_fn_function_layer_event(
                &ctx,
                NX_SUBTYPE_AUX_CONTROL_BUTTONS,
                (2_i64 << 16) as isize,
            );

            assert_eq!(shared.trigger_companion_seen.load(Ordering::SeqCst), 0);
            assert!(drain(&rx).is_empty());
            assert_eq!(drain_combo(&combo_rx), 0);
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
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::cell::Cell;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
        MSG, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_QUIT,
    };

    use super::{
        esc_exclusive, install_error, reset_shared_held_state, send_cancel_or_log,
        send_combo_abort_or_log, send_or_log, start_listener_thread, update_shared_binding,
        update_shared_modifier_shortcuts, HotkeyAdapter, HotkeyCombinedEdge, HotkeyEvent, Shared,
        StartupTx,
    };
    use crate::types::{HotkeyAdapterKind, HotkeyBinding, HotkeyInstallError, HotkeyTrigger};

    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;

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

    pub fn start_adapter(
        binding: HotkeyBinding,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
    ) -> Result<Box<dyn HotkeyAdapter>, HotkeyInstallError> {
        let listener = start_listener_thread(
            binding,
            tx,
            cancel_tx,
            combo_tx,
            "openless-hotkey-win-ll-hook",
            "Windows hotkey hook 启动超时",
            run_listen_loop,
        )?;
        Ok(Box::new(WindowsHotkeyAdapter {
            shared: listener.shared,
            thread_id: listener.startup,
        }))
    }

    struct WindowsHotkeyAdapter {
        shared: Arc<Shared>,
        thread_id: u32,
    }

    impl HotkeyAdapter for WindowsHotkeyAdapter {
        fn kind(&self) -> HotkeyAdapterKind {
            HotkeyAdapterKind::WindowsLowLevel
        }

        fn update_binding(&self, binding: HotkeyBinding) {
            update_shared_binding(&self.shared, binding);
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

        fn reset_held_state(&self) {
            reset_shared_held_state(&self.shared);
        }

        fn is_trigger_held(&self) -> bool {
            self.shared.trigger_held.load(Ordering::SeqCst)
        }

        fn set_recording_active(&self, active: bool) {
            self.shared.recording_active.store(active, Ordering::SeqCst);
            self.shared.shift_gesture.lock().reset();
            self.shared.skip_style_gesture.lock().reset();
        }

        fn shutdown(&self) {
            unsafe {
                if let Err(err) = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0))
                {
                    log::warn!("[hotkey] Windows hook 退出消息发送失败: {err}");
                }
            }
        }
    }

    struct CallbackContext {
        shared: Arc<Shared>,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
        hook: std::sync::Mutex<Option<HHOOK>>,
        mouse_hook: std::sync::Mutex<Option<HHOOK>>,
    }

    fn run_listen_loop(
        shared: Arc<Shared>,
        tx: Sender<HotkeyEvent>,
        cancel_tx: Sender<()>,
        combo_tx: Sender<HotkeyCombinedEdge>,
        status_tx: StartupTx<u32>,
    ) {
        let thread_id = unsafe { GetCurrentThreadId() };
        let context = Box::into_raw(Box::new(CallbackContext {
            shared,
            tx,
            cancel_tx,
            combo_tx,
            hook: std::sync::Mutex::new(None),
            mouse_hook: std::sync::Mutex::new(None),
        }));
        HOOK_CONTEXT.set(context);

        unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0);
            match hook {
                Ok(hook) => {
                    *(*context).hook.lock().unwrap() = Some(hook);
                    match SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) {
                        Ok(mouse) => *(*context).mouse_hook.lock().unwrap() = Some(mouse),
                        Err(error) => {
                            let _ = UnhookWindowsHookEx(hook);
                            HOOK_CONTEXT.set(std::ptr::null_mut());
                            let _ = Box::from_raw(context);
                            let _ = status_tx.send(Err(install_error(
                                "mouse_hook_install_failed",
                                error.to_string(),
                            )));
                            return;
                        }
                    }

                    log::info!("[hotkey] Windows low-level keyboard hook 已启动");
                    if status_tx.send(Ok(thread_id)).is_err() {
                        let _ = UnhookWindowsHookEx(hook);
                        if let Some(mouse) = (*context).mouse_hook.lock().unwrap().take() {
                            let _ = UnhookWindowsHookEx(mouse);
                        }
                        HOOK_CONTEXT.set(std::ptr::null_mut());
                        let _ = Box::from_raw(context);
                        return;
                    }
                }
                Err(err) => {
                    HOOK_CONTEXT.set(std::ptr::null_mut());
                    let _ = Box::from_raw(context);
                    let _ = status_tx.send(Err(install_error(
                        "hook_install_failed",
                        format!("Windows low-level keyboard hook 安装失败: {err}"),
                    )));
                    return;
                }
            }

            let _activity_monitor = openless_core::dictation_references::InputMonitorLease::new();
            let mut message = MSG::default();
            loop {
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

            if let Some(hook) = (*context).hook.lock().unwrap().take() {
                let _ = UnhookWindowsHookEx(hook);
            }
            if let Some(mouse) = (*context).mouse_hook.lock().unwrap().take() {
                let _ = UnhookWindowsHookEx(mouse);
            }
            super::reset_shared_held_state(&(*context).shared);
            HOOK_CONTEXT.set(std::ptr::null_mut());
            let _ = Box::from_raw(context);
        }
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code == HC_ACTION as i32 && lparam.0 != 0 {
            let mouse = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::MSLLHOOKSTRUCT);
            let dragging = wparam.0 == 0x0200 && [0x01, 0x02].iter().any(|key| windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(*key) < 0);
            if mouse.flags & 1 == 0 && (dragging || matches!(wparam.0, 0x0201 | 0x0204 | 0x0207 | 0x020B)) {
                openless_core::dictation_references::note_input_activity();
            }
        }
        if code == HC_ACTION as i32 {
            if let Some(ctx) = callback_context() {
                let (key, down) = match wparam.0 {
                    0x0201 | 0x0202 => (500, wparam.0 == 0x0201),
                    0x0204 | 0x0205 => (501, wparam.0 == 0x0204),
                    0x0207 | 0x0208 => (502, wparam.0 == 0x0207),
                    0x020B | 0x020C => (503, wparam.0 == 0x020B),
                    0x020A | 0x020E => {
                        ctx.shared.shift_gesture.lock().invalidate();
                        ctx.shared.skip_style_gesture.lock().invalidate();
                        return CallNextHookEx(None, code, wparam, lparam);
                    }
                    _ => return CallNextHookEx(None, code, wparam, lparam),
                };
                super::observe_shift(&ctx.shared, &ctx.tx, key, false, down, false);
                super::observe_skip_style(&ctx.shared, &ctx.tx, key, down, false);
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
            if let Some(ctx) = callback_context() {
                let keyboard = *(lparam.0 as *const KBDLLHOOKSTRUCT);
                let vk_code = crate::side_aware_combo::normalize_windows_vk(
                    keyboard.vkCode,
                    keyboard.scanCode,
                    keyboard.flags.0 & LLKHF_EXTENDED.0 != 0,
                );
                const INJECTED: u32 = 0x10;
                if keyboard.flags.0 & INJECTED == 0 {
                    if matches!(wparam.0, WM_KEYDOWN | WM_SYSKEYDOWN) { openless_core::dictation_references::note_input_activity(); }
                    use crate::ask_window::hotkey::{keyboard_edge, Disposition};
                    let down = matches!(wparam.0, WM_KEYDOWN | WM_SYSKEYDOWN);
                    let disabled = ctx.shared.recording_active.load(Ordering::SeqCst);
                    if down || matches!(wparam.0, WM_KEYUP | WM_SYSKEYUP) {
                        let extended = keyboard.flags.0 & LLKHF_EXTENDED.0 != 0;
                        let key = match (vk_code, extended) {
                            (0x26, true) => Some(crate::capsule_style_menu::Key::ArrowUp),
                            (0x28, true) => Some(crate::capsule_style_menu::Key::ArrowDown),
                            (0x0D, false) => Some(crate::capsule_style_menu::Key::Enter),
                            (0x1B, false) => Some(crate::capsule_style_menu::Key::Escape),
                            _ => None,
                        };
                        if let Some(key) = key {
                            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                            let modified = [VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU,
                                VK_LWIN, VK_RWIN, VK_LSHIFT, VK_RSHIFT].into_iter()
                                .any(|vk| GetAsyncKeyState(vk as i32) < 0);
                            let repeat = down && GetAsyncKeyState(vk_code as i32) < 0;
                            if crate::capsule_style_menu::key(key, down, repeat, modified) {
                                return LRESULT(1);
                            }
                        }
                    }
                    if (down || matches!(wparam.0, WM_KEYUP | WM_SYSKEYUP))
                        && !(down && vk_code == VK_ESCAPE && super::capsule_menu_open())
                    {
                        match keyboard_edge(vk_code as u16, down, false, disabled) {
                            Disposition::Consume => return LRESULT(1),
                            Disposition::Pass => return CallNextHookEx(None, code, wparam, lparam),
                            Disposition::Stock => {}
                        }
                    }
                }
                if dispatch_keyboard_event(ctx, vk_code, wparam.0) {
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

    fn dispatch_keyboard_event(ctx: &CallbackContext, vk_code: u32, message: usize) -> bool {
        if ctx.shared.recording_active.load(Ordering::SeqCst) {
            let trigger = ctx.shared.binding.read().trigger;
            if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN)
                && trigger != HotkeyTrigger::Custom
                && vk_code == trigger_to_vk_code(trigger)
            {
                let repeat = unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk_code as i32)
                        < 0
                };
                if !repeat {
                    log::info!(
                        "[hotkey] Windows trigger skipped while shortcut recording active vk={vk_code}"
                    );
                }
            }
            return false;
        }
        let pressed = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
        let other = unsafe {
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
            &ctx.tx,
            vk_code as u16,
            matches!(vk_code, VK_SHIFT | VK_LSHIFT | VK_RSHIFT),
            pressed,
            other,
        );
        let target = super::skip_style_context(&ctx.shared).map(|(_, trigger)| skip_style_key(trigger));
        let controller = held_recording_key(&ctx.shared);
        let style_other = unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            [VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN, VK_LSHIFT, VK_RSHIFT, 1, 2, 4, 5, 6]
                .into_iter().any(|key| Some(key as u16) != target && Some(key as u16) != controller
                    && GetAsyncKeyState(key as i32) < 0)
        };
        super::observe_skip_style(&ctx.shared, &ctx.tx, vk_code as u16, pressed, style_other);

        if vk_code == VK_ESCAPE && super::capsule_menu_open() {
            return false;
        }
        if vk_code == VK_ESCAPE && (message == WM_KEYDOWN || message == WM_SYSKEYDOWN) {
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

        if pressed && !is_modifier_vk(vk_code) {
            crate::side_aware_combo::handle_companion_key_down();
            note_companion_key_down(ctx);
        }

        handle_optional_modifier_trigger(
            ctx,
            vk_code,
            message,
            *ctx.shared.qa_trigger.read(),
            &ctx.shared.qa_trigger_held,
            HotkeyEvent::QaShortcutPressed,
            None,
        );
        handle_optional_modifier_trigger(
            ctx,
            vk_code,
            message,
            *ctx.shared.selection_polish_trigger.read(),
            &ctx.shared.selection_polish_trigger_held,
            HotkeyEvent::SelectionPolishShortcutPressed,
            Some(HotkeyEvent::SelectionPolishShortcutReleased),
        );
        handle_optional_modifier_trigger(
            ctx,
            vk_code,
            message,
            *ctx.shared.translation_trigger.read(),
            &ctx.shared.translation_trigger_held,
            HotkeyEvent::TranslationModifierPressed,
            None,
        );

        let trigger = ctx.shared.binding.read().trigger;
        if trigger == HotkeyTrigger::Custom {
            return false;
        }
        if vk_code != trigger_to_vk_code(trigger) {
            return false;
        }

        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let was_held = ctx.shared.trigger_held.swap(true, Ordering::SeqCst);
                if !was_held {
                    let press_id = super::next_press_id();
                    ctx.shared
                        .trigger_press_id
                        .store(press_id, Ordering::SeqCst);
                    ctx.shared.trigger_companion_seen.store(0, Ordering::SeqCst);
                    log::info!("[hotkey] Windows trigger pressed vk={vk_code}");
                    send_or_log(
                        &ctx.tx,
                        HotkeyEvent::Pressed {
                            at: std::time::Instant::now(),
                            press_id,
                        },
                    );
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let was_held = ctx.shared.trigger_held.swap(false, Ordering::SeqCst);
                if was_held {
                    let press_id = ctx.shared.trigger_press_id.swap(0, Ordering::SeqCst);
                    log::info!("[hotkey] Windows trigger released vk={vk_code}");
                    send_or_log(
                        &ctx.tx,
                        HotkeyEvent::Released {
                            at: std::time::Instant::now(),
                            press_id,
                            combined: ctx.shared.trigger_companion_seen.load(Ordering::SeqCst)
                                == press_id,
                        },
                    );
                }
            }
            _ => {}
        }
        true
    }

    /// Emits a combo-abort edge when a non-modifier key is pressed while the trigger is held.
    fn note_companion_key_down(ctx: &CallbackContext) {
        if !ctx.shared.trigger_held.load(Ordering::SeqCst) {
            return;
        }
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
        send_combo_abort_or_log(&ctx.combo_tx, press_id);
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
        vk_code: u32,
        message: usize,
        trigger: Option<HotkeyTrigger>,
        held: &std::sync::atomic::AtomicBool,
        press_event: HotkeyEvent,
        release_event: Option<HotkeyEvent>,
    ) {
        let Some(trigger) = trigger else {
            return;
        };
        if trigger == HotkeyTrigger::Custom || vk_code != trigger_to_vk_code(trigger) {
            return;
        }
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let was_held = held.swap(true, Ordering::SeqCst);
                if !was_held {
                    if matches!(press_event, HotkeyEvent::SelectionPolishShortcutPressed) {
                        crate::selection::prefetch_selection_workspace_capture();
                    }
                    send_or_log(&ctx.tx, press_event);
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let was_held = held.swap(false, Ordering::SeqCst);
                if was_held {
                    if let Some(release_event) = release_event {
                        send_or_log(&ctx.tx, release_event);
                    }
                }
            }
            _ => {}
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

        fn shared(trigger: HotkeyTrigger) -> Arc<Shared> {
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
                skip_style_gesture: parking_lot::Mutex::new(crate::hotkey::shift_translation::ShiftTranslationGesture::default()),
                shift_source: RwLock::new(None),
                shift_gesture: parking_lot::Mutex::new(
                    crate::hotkey::shift_translation::ShiftTranslationGesture::default(),
                ),
                recording_active: AtomicBool::new(false),
                recording_fn_held: AtomicBool::new(false),
            })
        }

        fn callback_context_with_combo(
            shared: Arc<Shared>,
        ) -> (
            CallbackContext,
            mpsc::Receiver<HotkeyEvent>,
            mpsc::Receiver<HotkeyCombinedEdge>,
        ) {
            let (tx, rx) = mpsc::channel();
            let (cancel_tx, _cancel_rx) = mpsc::channel();
            let (combo_abort_tx, combo_abort_rx) = mpsc::channel();
            (
                CallbackContext {
                    shared,
                    tx,
                    cancel_tx,
                    combo_tx: combo_abort_tx,
                    hook: std::sync::Mutex::new(None),
                    mouse_hook: std::sync::Mutex::new(None),
                },
                rx,
                combo_abort_rx,
            )
        }

        fn callback_context(shared: Arc<Shared>) -> (CallbackContext, mpsc::Receiver<HotkeyEvent>) {
            let (ctx, rx, _combo_abort_rx) = callback_context_with_combo(shared);
            (ctx, rx)
        }

        fn drain_combo(rx: &mpsc::Receiver<HotkeyCombinedEdge>) -> usize {
            rx.try_iter().count()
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
            let state = shared(HotkeyTrigger::LeftControl);
            state.recording_active.store(true, Ordering::SeqCst);
            let (ctx, rx) = callback_context(Arc::clone(&state));
            assert!(!dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN));
            assert!(!dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYUP));
            assert!(rx.try_recv().is_err());
            state.recording_active.store(false, Ordering::SeqCst);
            assert!(dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_LCONTROL, WM_KEYUP));
            assert_eq!(rx.try_iter().count(), 2);
        }

        #[test]
        #[ignore = "interactive Windows smoke: injects captured Ctrl keys into real hooks"]
        fn windows_multiple_native_monitors_survive_independent_shutdown() {
            use crate::hotkey::HotkeyMonitor;
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
            };

            let start = |trigger| {
                let (tx, rx) = mpsc::channel();
                let (cancel_tx, _) = mpsc::channel();
                let (combo_tx, _) = mpsc::channel();
                let monitor = HotkeyMonitor::start(
                    HotkeyBinding {
                        trigger,
                        mode: crate::types::HotkeyMode::Hold,
                        keys: None,
                    },
                    tx,
                    cancel_tx,
                    combo_tx,
                )
                .unwrap();
                (monitor, rx)
            };
            let press_and_release = |key: u32, rx: &mpsc::Receiver<HotkeyEvent>| {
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
                let pressed = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
                let released = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
                assert!(matches!((pressed, released), (
                    HotkeyEvent::Pressed { press_id: left, .. },
                    HotkeyEvent::Released { press_id: right, .. }
                ) if left != 0 && left == right));
            };
            let (dictation, dictation_rx) = start(HotkeyTrigger::RightControl);
            let (agent, agent_rx) = start(HotkeyTrigger::LeftControl);
            press_and_release(VK_RCONTROL, &dictation_rx);
            assert!(agent_rx.try_recv().is_err());
            press_and_release(VK_LCONTROL, &agent_rx);
            assert!(dictation_rx.try_recv().is_err());
            drop(agent);
            assert_eq!(
                agent_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            press_and_release(VK_RCONTROL, &dictation_rx);
            let (replacement, replacement_rx) = start(HotkeyTrigger::LeftControl);
            press_and_release(VK_LCONTROL, &replacement_rx);
            drop(dictation);
            assert_eq!(
                dictation_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            press_and_release(VK_LCONTROL, &replacement_rx);
            drop(replacement);
            assert_eq!(
                replacement_rx.recv_timeout(std::time::Duration::from_secs(2)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }

        #[test]
        fn skip_auto_style_windows_modifier_fallback_never_consumes_or_toggles() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let context = super::super::ShiftTranslationContext {
                session_id: openless_core::SessionId::new(), preferences_revision: 1,
                tap_count: 1, held_recording_key: None,
            };
            *shared.skip_style_source.write() = Some(Arc::new(move || Some((context, HotkeyTrigger::LeftOption))));
            let (ctx, rx, _) = callback_context_with_combo(shared.clone());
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
            let (ctx, rx, abort_rx) =
                callback_context_with_combo(shared(HotkeyTrigger::RightControl));
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN);
            let press_id = match rx.recv().unwrap() {
                HotkeyEvent::Pressed { press_id, .. } => press_id,
                other => panic!("expected press, got {other:?}"),
            };
            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP);
            assert!(matches!(rx.recv().unwrap(), HotkeyEvent::Released {
                press_id: released_id, combined: true, ..
            } if released_id == press_id));
            assert_eq!(abort_rx.recv().unwrap().press_id, press_id);
        }

        #[test]
        fn windows_modifier_edges_are_deduped_from_mock_hook_events() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(shared);

            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYDOWN));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));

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
            assert!(dispatch_keyboard_event(&ctx, VK_RCONTROL, WM_KEYUP));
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
            let shared = shared(HotkeyTrigger::RightControl);
            *shared.qa_trigger.write() = Some(HotkeyTrigger::RightCommand);
            *shared.translation_trigger.write() = Some(HotkeyTrigger::LeftOption);
            let (ctx, rx) = callback_context(shared);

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
        fn windows_right_control_routes_only_to_selection_polish_action() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::Custom);
            *shared.selection_polish_trigger.write() = Some(HotkeyTrigger::RightControl);
            let (ctx, rx) = callback_context(shared);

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
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, _rx, combo_abort_rx) = callback_context_with_combo(shared);

            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            assert_eq!(drain_combo(&combo_abort_rx), 0);

            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN);
            assert_eq!(drain_combo(&combo_abort_rx), 1);
        }

        #[test]
        fn windows_escape_while_trigger_held_is_also_a_companion_key() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, _rx, combo_abort_rx) = callback_context_with_combo(shared);

            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_ESCAPE, WM_KEYDOWN);

            assert_eq!(drain_combo(&combo_abort_rx), 1);
        }

        #[test]
        fn windows_shift_side_combo_receives_pressed_via_dispatch_keyboard_event() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            use crate::side_aware_combo::SideAwareComboMonitor;
            use crate::types::ShortcutBinding;

            let (combo_tx, combo_rx) = mpsc::channel();
            let (abort_tx, _abort_rx) = mpsc::channel();
            let binding = ShortcutBinding {
                primary: "D".into(),
                modifiers: vec!["shift-left".into()],
            };
            let monitor =
                SideAwareComboMonitor::start(binding, combo_tx, abort_tx).expect("start monitor");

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
            let (abort_tx, abort_rx) = mpsc::channel();
            let binding = ShortcutBinding {
                primary: "ModifierChord".into(),
                modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
            };
            let monitor =
                SideAwareComboMonitor::start(binding, tx, abort_tx).expect("start monitor");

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
            assert!(matches!(
                abort_rx.recv().unwrap(),
                HotkeyCombinedEdge {
                    press_id: combined_id,
                    ..
                } if combined_id == press_id
            ));
            dispatch_keyboard_event(&ctx, 0x44, WM_KEYDOWN);
            assert!(abort_rx.try_recv().is_err());

            dispatch_keyboard_event(&ctx, VK_LWIN, WM_KEYUP);
            assert!(matches!(
                rx.recv().unwrap(),
                HotkeyEvent::Released {
                    press_id: released_id,
                    ..
                } if released_id == press_id
            ));

            drop(monitor);
        }
    }
}
