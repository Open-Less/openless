//! Platform output mute owned exclusively by the recording session.

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    pub(crate) struct Mute;

    impl Mute {
        pub(crate) fn activate(_cancelled: &impl Fn() -> bool) -> Result<Option<Self>, String> {
            Err("output mute is unavailable on this platform".into())
        }
    }
}

pub(crate) type AudioMuteGuard = platform::Mute;

#[cfg(any(target_os = "macos", test))]
use tracking::MuteState;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
use tracking::MuteTracker;

#[cfg(any(target_os = "windows", target_os = "macos", test))]
mod tracking {
    //! A confirmed change belongs to this capture only until an external
    //! unmute. Repeated volume notifications cannot reclaim it.
    use std::sync::atomic::{AtomicU8, Ordering};

    #[repr(u8)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum MuteState {
        Pending = 0,
        Armed = 1,
        Released = 2,
    }

    impl MuteState {
        fn from_raw(raw: u8) -> Self {
            match raw {
                0 => Self::Pending,
                1 => Self::Armed,
                _ => Self::Released,
            }
        }

        fn next(self, is_ours: bool, muted: bool) -> Self {
            match (self, is_ours, muted) {
                (Self::Pending, true, true) => Self::Armed,
                (Self::Armed, false, false) => Self::Released,
                _ => self,
            }
        }
    }

    pub(super) struct MuteTracker(AtomicU8);

    impl MuteTracker {
        pub(super) fn new() -> Self {
            Self(AtomicU8::new(MuteState::Pending as u8))
        }

        pub(super) fn on_notify(&self, is_ours: bool, muted: bool) {
            let _ = self
                .0
                .try_update(Ordering::AcqRel, Ordering::Acquire, |raw| {
                    let current = MuteState::from_raw(raw);
                    let next = current.next(is_ours, muted);
                    (next != current).then_some(next as u8)
                });
        }

        pub(super) fn should_restore(&self, owns_mute: bool, muted: bool) -> bool {
            owns_mute && muted && self.state() != MuteState::Released
        }

        pub(super) fn state(&self) -> MuteState {
            MuteState::from_raw(self.0.load(Ordering::Acquire))
        }
    }
}
