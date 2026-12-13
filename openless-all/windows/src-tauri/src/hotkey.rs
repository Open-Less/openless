//! 全局热键监听：发送按下 / 抬起 / 取消三类边沿事件。
//!
//! - macOS：原生 CGEventTap（core-foundation + core-graphics FFI），与 Swift
//!   `OpenLessHotkey/HotkeyMonitor.swift` 同源。
//! - Windows：原生 `WH_KEYBOARD_LL` low-level keyboard hook，保留 modifier-only
//!   trigger（如右 Control / 右 Alt）的真实语义。
//!
//! Only raw edges with generation and monotonic timestamps are produced; openless-core interprets
//! their semantics.
//!
//! Esc (cancel) and combo abort (a normal key pressed while the trigger is held) **must not** share
//! the `HotkeyEvent` channel; they use a separate `Sender<HotkeyCombinedEdge>`. The
//! Pressed/Released bridge thread runs serial block_on (fixing the latch races in #468/#475), so a
//! Pressed/Released event synchronously completes `begin_session` (mic open + ASR handshake) or the
//! whole transcription + polish flow. If cancel/abort shared that queue, they would only run after
//! the flow finishes, appearing hundreds of ms late. The dedicated channel + consumer thread
//! handles cancel/abort immediately (`cancel_session` / `handle_trigger_combined` are pure
//! synchronous fast paths: set flags + release resources, no await).

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;

use openless_tauri_shared::shift_translation;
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

#[path = "hotkey_events.rs"]
mod events;
pub(crate) use events::next_press_id;
pub use events::{HotkeyCombinedEdge, HotkeyEvent};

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
    /// Shortcut-recording mode switch. While active the listener reports Fn press edges
    /// (`FnRecordingPressed`) so the frontend recorder can commit an Fn binding (the browser never
    /// delivers Fn keydown to the web layer).
    fn set_recording_active(&self, _active: bool) {}
    fn shutdown(&self) {}
}

struct Shared {
    binding: RwLock<HotkeyBinding>,
    /// Whether the trigger key is currently held. Deduplicates OS auto-repeat events.
    trigger_held: AtomicBool,
    /// Global generation of the current trigger press. Generated by the listener so late events on
    /// the separate abort channel are not mistaken for the next press.
    trigger_press_id: AtomicU64,
    /// Press generation in which a companion (normal) key was seen; 0 means none seen yet.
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
    /// Whether shortcut recording is active (ShortcutRecorder capturing). While active the
    /// CGEventTap reports Fn press edges (`FnRecordingPressed`) for the frontend recorder.
    recording_active: AtomicBool,
    /// Whether Fn is held in recording mode; detects the down edge on FLAGS_CHANGED (dedup).
    recording_fn_held: AtomicBool,
}

pub struct HotkeyMonitor {
    adapter: Box<dyn HotkeyAdapter>,
}

impl HotkeyMonitor {
    /// Spawn the listener thread and **wait synchronously** for it to confirm
    /// the OS-level hook installed so the caller can surface an actual adapter
    /// status instead of silently dropping events.
    ///
    /// `cancel_tx`: sends `()` as soon as Esc is pressed. Separate from `tx` (see module docs) —
    /// it must not share the serial Pressed/Released bridge, or cancels queue behind Processing.
    /// `combo_tx`: sends a timestamped press edge when a normal key is pressed while the trigger is
    /// held. Separate from `tx` (see module docs) — otherwise the abort queues behind
    /// `begin_session`'s mic open and the capsule lingers hundreds of ms.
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

/// While a session is active (capsule showing recording/transcribing/polishing), Esc is owned
/// exclusively by OpenLess: the tap/hook swallows the keydown and does not forward it to the host
/// app. Otherwise one Esc would take effect twice — canceling the OpenLess session and triggering
/// the host app's own Esc behavior (e.g. canceling a Claude reply being generated). This mirrors
/// IME behavior: while the composition window is active, Esc only cancels candidates and the host
/// app never sees it. keyup is not swallowed: host apps almost all respond to Esc on keydown, an
/// orphan keyup is harmless, and swallowing up-but-not-down within the window would unpair the
/// events. Updated by the coordinator's emit_capsule on capsule state changes.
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
            // Binding unchanged (e.g. the supervisor re-applies the same binding every 5s): do not
            // touch the held latch. Otherwise a long press would get its "held" flag cleared to
            // false mid-press, so on release `!is_active && was_held` fails and no Released is
            // emitted — hold mode (Less Computer push-to-talk) keeps recording and needs another
            // press. Repro: hold >5s across one supervisor poll.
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

fn skip_style_context(_: &Shared) -> Option<(ShiftTranslationContext, HotkeyTrigger)> {
    // Windows modifier interception is disabled pending real hook-chain and
    // menu validation. Custom combinations use the existing global registrar.
    None
}

/// Observe only. Every real modifier edge must continue downstream, including
/// releases after cancellation, a binding change, or a successor session.
fn observe_skip_style(
    shared: &Shared,
    tx: &Sender<HotkeyEvent>,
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
    let mut gesture = shared.skip_style_gesture.lock();
    if let Some(context) = gesture.observe(context, key, target == Some(key), down, other, now) {
        send_or_log(tx, HotkeyEvent::SkipAutoStyleTapped(context));
    }
}

// ─────────────────────────── macOS implementation ───────────────────────────

// ─────────────────────────── Windows implementation ───────────────────────────

mod platform {
    use std::cell::Cell;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW,
        SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION, HHOOK,
        KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_QUIT,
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
    static LEFT_MOUSE_DOWN: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    static RIGHT_MOUSE_DOWN: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    fn trigger_selection_prefetch_async() {
        static PREFETCH_TX: std::sync::OnceLock<Option<std::sync::mpsc::SyncSender<()>>> =
            std::sync::OnceLock::new();
        let tx = PREFETCH_TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
            std::thread::Builder::new()
                .name("openless-selection-prefetch".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        crate::selection::prefetch_selection_workspace_capture();
                    }
                })
                .ok()
                .map(|_| tx)
        });
        if let Some(tx) = tx {
            let _ = tx.try_send(());
        }
    }

    thread_local! {
        // The WH_KEYBOARD_LL callback runs on the thread that installed the hook. Main dictation
        // and Less Computer each have their own listener thread; a process-global pointer would be
        // overwritten by the second monitor and dangle after it exits. Each thread owns its own
        // context; unhook/clear the slot before dropping the Box.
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
        /// Esc-only channel, see module docs — must not share tx's serial bridge.
        cancel_tx: Sender<()>,
        /// Combo-abort-only channel, see module docs — must not share tx's serial bridge.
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

                    // Materialize the thread message queue before publishing thread_id so
                    // an immediate PostThreadMessageW(WM_QUIT) from shutdown() never fails.
                    let mut init_msg = MSG::default();
                    let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);

                    log::info!("[hotkey] Windows low-level keyboard hook 已启动");
                    if status_tx.send(Ok(thread_id)).is_err() {
                        // After the starter timed out and gave up, nobody holds the monitor; do
                        // not leave an orphaned hook behind.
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
            // The listener thread may exit while the trigger is still held (config reload, app
            // shutdown, or an abnormal end of the hook message loop). Clear the internal latches
            // first so the next listener does not inherit stale pressed state when reusing the
            // shared state.
            LEFT_MOUSE_DOWN.store(false, Ordering::Relaxed);
            RIGHT_MOUSE_DOWN.store(false, Ordering::Relaxed);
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
            match wparam.0 {
                0x0201 => LEFT_MOUSE_DOWN.store(true, Ordering::Relaxed),
                0x0202 => LEFT_MOUSE_DOWN.store(false, Ordering::Relaxed),
                0x0204 => RIGHT_MOUSE_DOWN.store(true, Ordering::Relaxed),
                0x0205 => RIGHT_MOUSE_DOWN.store(false, Ordering::Relaxed),
                _ => {}
            }
            let mouse = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::MSLLHOOKSTRUCT);
            let dragging = wparam.0 == 0x0200
                && (LEFT_MOUSE_DOWN.load(Ordering::Relaxed)
                    || RIGHT_MOUSE_DOWN.load(Ordering::Relaxed));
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
        // Observation only: never consume mouse combinations belonging to another application.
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
                // Synthetic input (SendInput/keybd_event) and real keyboards share the same
                // dispatch path. As long as the event's virtual key matches the current
                // configuration, the existing edge dedup and combo-abort logic still decide
                // whether OpenLess fires; no filtering by synthetic-input source here.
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
                        // Keep keypad aliases out of this physical pairing
                        // slot: keypad Up/Down/Enter are distinct keys even
                        // when Windows gives them the same virtual-key code.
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
                            // The LL callback runs before async state updates:
                            // an already-down key is a repeat, including a
                            // press that predated installation of this hook.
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
        // Shortcut recording receives real keyboard events in the frontend; the main
        // dictation/Agent hooks must not swallow keys.
        if ctx.shared.recording_active.load(Ordering::SeqCst) {
            let trigger = ctx.shared.binding.read().trigger;
            if matches!(message, WM_KEYUP | WM_SYSKEYUP)
                && trigger != HotkeyTrigger::Custom
                && vk_code == trigger_to_vk_code(trigger)
            {
                release_trigger(ctx, vk_code);
            }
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
            // While a session is active, consume Esc exclusively (return true → LRESULT(1)
            // swallows it) so the host app never sees it, avoiding double effect between
            // "cancel session" and the host's Esc semantics. See esc_exclusive docs.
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
            WM_KEYUP | WM_SYSKEYUP => release_trigger(ctx, vk_code),
            _ => {}
        }
        true
    }

    fn release_trigger(ctx: &CallbackContext, vk_code: u32) {
        if !ctx.shared.trigger_held.swap(false, Ordering::SeqCst) {
            return;
        }
        let press_id = ctx.shared.trigger_press_id.swap(0, Ordering::SeqCst);
        log::info!("[hotkey] Windows trigger released vk={vk_code}");
        send_or_log(
            &ctx.tx,
            HotkeyEvent::Released {
                at: std::time::Instant::now(),
                press_id,
                combined: ctx.shared.trigger_companion_seen.load(Ordering::SeqCst) == press_id,
            },
        );
    }

    /// A non-modifier key pressed while the trigger is held = the user is typing a combo
    /// (Alt+Tab / Alt+F4, ...), not speaking — send one abort on the combo channel so the upper
    /// layer cancels this press. Why `combo_tx` instead of `tx`: see module docs (the `tx` side is
    /// most likely still inside this very press's begin_session). Modifiers themselves do not
    /// count as "other keys", matching the macOS side (modifiers go through FLAGS_CHANGED, never
    /// KEY_DOWN): overlaying Shift (translation modifier) or Ctrl does not abort dictation.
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
                        trigger_selection_prefetch_async();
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
        // The Windows low-level hook distinguishes left/right Alt, so LeftOption / RightOption
        // must keep their physical side. The few remaining cross-platform aliases still fold onto
        // Windows-available physical keys:
        // - Fn reuses RightControl / VK_RCONTROL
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

        /// Test cases that don't care about combo aborts: the abort channel's receiver drops
        /// them in place (these cases never send on it).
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
                // Both Ctrl keys are swallowed by their own hooks; no text reaches the target app.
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
            // Alt+letter, Alt+Tab, AltGr, and late releases all use stock input.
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
            // Intentionally read Released before the independently queued Combined.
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

        // Combos like Alt+any letter/digit key: a normal key press aborts this trigger;
        // modifier overlays (Shift = translation mode) do not.
        #[test]
        fn windows_companion_key_down_aborts_trigger_but_modifiers_do_not() {
            let _monitor_guard = crate::side_aware_combo::TEST_MONITOR_LOCK.blocking_lock();
            let shared = shared(HotkeyTrigger::LeftOption);
            let (ctx, _rx, combo_abort_rx) = callback_context_with_combo(shared);

            dispatch_keyboard_event(&ctx, VK_LMENU, WM_KEYDOWN);
            dispatch_keyboard_event(&ctx, VK_LSHIFT, WM_KEYDOWN);
            assert_eq!(drain_combo(&combo_abort_rx), 0);

            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN); // A
            dispatch_keyboard_event(&ctx, 0x41, WM_KEYDOWN); // OS auto-repeat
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
