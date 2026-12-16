//! Reference-counted temporary system-output mute while recording.

use std::sync::{Mutex, OnceLock};

struct MuteController<G> {
    active_count: usize,
    guard: Option<G>,
}

impl<G> Default for MuteController<G> {
    fn default() -> Self {
        Self {
            active_count: 0,
            guard: None,
        }
    }
}

impl<G> MuteController<G> {
    fn acquire<E>(&mut self, activate: impl FnOnce() -> Result<G, E>) -> Result<(), E> {
        if self.active_count == 0 {
            let guard = activate()?;
            self.guard = Some(guard);
        }
        self.active_count += 1;
        Ok(())
    }

    fn release(&mut self) -> Option<G> {
        if self.active_count == 0 {
            return None;
        }
        self.active_count -= 1;
        if self.active_count == 0 {
            self.guard.take()
        } else {
            None
        }
    }
}

fn mute_controller() -> &'static Mutex<MuteController<platform::PlatformMuteGuard>> {
    static CONTROLLER: OnceLock<Mutex<MuteController<platform::PlatformMuteGuard>>> =
        OnceLock::new();
    CONTROLLER.get_or_init(|| Mutex::new(MuteController::default()))
}

pub struct AudioMuteGuard {
    active: bool,
}

impl AudioMuteGuard {
    pub fn activate() -> Result<Self, String> {
        let mut controller = mute_controller()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        controller.acquire(platform::activate)?;
        Ok(Self { active: true })
    }
}

impl Drop for AudioMuteGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let guard = {
            let mut controller = mute_controller()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            controller.release()
        };
        if let Some(guard) = guard {
            guard.restore();
        }
    }
}

mod platform {
    pub struct PlatformMuteGuard;

    pub fn activate() -> Result<PlatformMuteGuard, String> {
        Err("output mute is not supported on this platform".to_string())
    }

    impl PlatformMuteGuard {
        pub fn restore(self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_controller_refcounts_overlapping_recordings_without_duplicate_activation() {
        let mut controller = MuteController::<usize>::default();
        let mut activations = 0usize;

        controller
            .acquire(|| -> Result<usize, String> {
                activations += 1;
                Ok(activations)
            })
            .unwrap();
        assert_eq!(activations, 1);

        controller
            .acquire(|| -> Result<usize, String> {
                activations += 1;
                Ok(activations)
            })
            .unwrap();
        assert_eq!(activations, 1);

        assert_eq!(controller.release(), None);
        assert_eq!(controller.release(), Some(1));
        assert_eq!(controller.release(), None);
    }

    #[test]
    fn mute_controller_failed_activation_does_not_leak_refcount() {
        let mut controller = MuteController::<usize>::default();
        assert!(controller.acquire(|| Err::<usize, _>("boom")).is_err());
        assert_eq!(controller.active_count, 0);
        assert_eq!(controller.release(), None);
    }
}
