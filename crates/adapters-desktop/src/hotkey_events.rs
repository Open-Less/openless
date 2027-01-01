//! Physical events from a single registration share one FIFO. A companion
//! key must be observed before the corresponding key-up, including on reset.
use openless_core::shift_translation::ShiftTranslationContext;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed {
        at: Instant,
        press_id: u64,
    },
    Combined {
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
    RecordingEnterFinish(openless_core::SessionId),
    QaShortcutPressed,
    SelectionPolishShortcutPressed,
    SelectionPolishShortcutReleased,
    #[cfg(target_os = "macos")]
    FnRecordingPressed,
    #[cfg(target_os = "macos")]
    ListenerFailed {
        code: String,
        message: String,
    },
}

pub fn next_press_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
