//! The shared keyboard hooks consult Ask before ordinary dictation. This build
//! has no Ask chord owner, so the stock listener owns every physical edge.

pub(crate) mod hotkey {
    #[derive(PartialEq, Eq)]
    #[allow(dead_code)]
    pub(crate) enum Disposition {
        Stock,
        Pass,
        Consume,
    }

    pub(crate) fn keyboard_edge(_: u16, _: bool, _: bool, _: bool) -> Disposition {
        Disposition::Stock
    }

    #[cfg(target_os = "macos")]
    pub(crate) use super::macos::*;
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::atomic::{AtomicU64, Ordering};
    static RESET: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn reset_physical_state() {
        RESET.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn active_space_epoch() -> u64 {
        RESET.load(Ordering::Relaxed)
    }
    pub(crate) fn foreground_pid() -> Option<u32> {
        crate::selection::current_front_app_pid()?.try_into().ok()
    }
    pub(crate) fn held_recording_key() -> Option<u16> {
        None
    }
    pub(crate) fn can_buffer_space() -> bool {
        false
    }
    pub(crate) fn fn_is_held() -> bool {
        held_recording_key() == Some(63)
    }
    pub(crate) fn abort_fn_companion() {
        reset_physical_state();
    }
}
#[cfg(target_os = "macos")]
pub(crate) use macos::{active_space_epoch, foreground_pid};
