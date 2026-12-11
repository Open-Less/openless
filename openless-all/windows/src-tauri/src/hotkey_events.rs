use openless_tauri_shared::shift_translation::ShiftTranslationContext;
use std::{sync::atomic::AtomicU64, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed {
        at: Instant,
        press_id: u64,
    },
    Released {
        at: Instant,
        press_id: u64,
        /// Native per-press verdict, independent of the asynchronous abort bridge.
        combined: bool,
    },
    // Combo abort is not in this enum: it goes through the separate `combo_abort` channel to avoid
    // being queued behind the Pressed → begin_session synchronous mic-open flow (see module docs).
    /// Explicit custom translation shortcut; preserves the existing arm-only behavior.
    TranslationModifierPressed,
    TranslationShiftTapped(ShiftTranslationContext),
    SkipAutoStyleTapped(ShiftTranslationContext),
    QaShortcutPressed,
    SelectionPolishShortcutPressed,
    SelectionPolishShortcutReleased,
    /// Fn pressed while recording mode is active (the browser never delivers Fn keydown to the
    /// web layer, so the recorder cannot capture it; CGEventTap detects it in recording mode and
    /// reports it so the frontend ShortcutRecorder can commit an Fn binding).
    FnRecordingPressed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyCombinedEdge {
    pub at: Instant,
    pub press_id: u64,
}

static NEXT_PRESS_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_press_id() -> u64 {
    // Only needs to be unique across listeners; edge ordering is expressed by each edge's Instant.
    NEXT_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
