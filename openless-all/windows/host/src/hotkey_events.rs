use openless_desktop_host::shift_translation::ShiftTranslationContext;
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
        combined: bool,
    },
    TranslationModifierPressed,
    TranslationShiftTapped(ShiftTranslationContext),
    SkipAutoStyleTapped(ShiftTranslationContext),
    QaShortcutPressed,
    SelectionPolishShortcutPressed,
    SelectionPolishShortcutReleased,
    FnRecordingPressed,
    StopRequested {
        session_id: openless_core::SessionId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyCombinedEdge {
    pub at: Instant,
    pub press_id: u64,
}

static NEXT_PRESS_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_press_id() -> u64 {
    NEXT_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
