use std::ffi::c_void;

extern "C" {
    fn openless_smart_mic_watch() -> *mut c_void;
    fn openless_smart_mic_interrupted(watch: *mut c_void) -> bool;
    fn openless_smart_mic_unwatch(watch: *mut c_void);
}

pub(super) struct Watch(*mut c_void);

impl Watch {
    pub(super) fn new() -> Result<Self, super::RecorderError> {
        // The retained observer is owned by this capture until Drop.
        Ok(Self(unsafe { openless_smart_mic_watch() }))
    }
    pub(super) fn interrupted(&self) -> bool {
        unsafe { openless_smart_mic_interrupted(self.0) }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe { openless_smart_mic_unwatch(self.0) }
    }
}
