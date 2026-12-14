use std::sync::Mutex;

static HELPERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// A renderer is part of the application for the lifetime of its private pipe.
/// The process name alone cannot distinguish a different OpenLess installation.
#[must_use]
pub struct HelperLease(u32);

pub fn track_helper(pid: u32) -> HelperLease {
    HELPERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(pid);
    HelperLease(pid)
}

impl Drop for HelperLease {
    fn drop(&mut self) {
        let mut helpers = HELPERS.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = helpers.iter().position(|pid| *pid == self.0) {
            helpers.swap_remove(index);
        }
    }
}

pub fn owns_process(pid: u32) -> bool {
    pid == std::process::id()
        || HELPERS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(&pid)
}
