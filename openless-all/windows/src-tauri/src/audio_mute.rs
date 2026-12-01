//! Temporary system-output mute while recording.
//!
//! Reference-counted across overlapping/rapid back-to-back recordings so a
//! trailing `Drop::restore` from segment N cannot race with segment N+1's
//! `activate` and leave output permanently muted.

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
    use windows::Win32::Foundation::{BOOL, RPC_E_CHANGED_MODE};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };

    pub struct PlatformMuteGuard {
        was_muted: bool,
    }

    pub fn activate() -> Result<PlatformMuteGuard, String> {
        let was_muted = endpoint_muted()?;
        if !was_muted {
            set_endpoint_muted(true)?;
        }
        Ok(PlatformMuteGuard { was_muted })
    }

    impl PlatformMuteGuard {
        pub fn restore(self) {
            if let Err(err) = set_endpoint_muted(self.was_muted) {
                log::warn!("[audio-mute] restore endpoint mute failed: {err}");
            }
        }
    }

    fn endpoint_muted() -> Result<bool, String> {
        with_endpoint_volume(|endpoint| unsafe {
            let muted = endpoint
                .GetMute()
                .map_err(|e| format!("read endpoint mute state failed: {e}"))?;
            Ok(muted.as_bool())
        })
    }

    fn set_endpoint_muted(muted: bool) -> Result<(), String> {
        with_endpoint_volume(|endpoint| unsafe {
            endpoint
                .SetMute(BOOL(muted as i32), std::ptr::null())
                .map_err(|e| format!("set endpoint mute failed: {e}"))
        })
    }

    fn with_endpoint_volume<T>(
        f: impl FnOnce(&IAudioEndpointVolume) -> Result<T, String>,
    ) -> Result<T, String> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let uninit_com = hr.is_ok();
            if !hr.is_ok() && hr != RPC_E_CHANGED_MODE {
                return Err(format!("CoInitializeEx failed: {hr:?}"));
            }

            let result = (|| {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|e| format!("create audio device enumerator failed: {e}"))?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|e| format!("get default render endpoint failed: {e}"))?;
                let endpoint: IAudioEndpointVolume = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| format!("activate endpoint volume failed: {e}"))?;
                f(&endpoint)
            })();

            if uninit_com {
                CoUninitialize();
            }
            result
        }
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

        // Second overlapping recording reuses the active mute guard.
        controller
            .acquire(|| -> Result<usize, String> {
                activations += 1;
                Ok(activations)
            })
            .unwrap();
        assert_eq!(activations, 1);

        // First recording stopping does not restore output while second is active.
        assert_eq!(controller.release(), None);
        // Second recording stopping returns the original guard to restore once.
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
