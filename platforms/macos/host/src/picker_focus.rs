use crate::{capsule_style_menu, desktop_host::runtime, selection};
use openless_core::SessionId;
use parking_lot::Mutex;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scope {
    pub session: SessionId,
    pub epoch: u64,
}

#[derive(Clone, Copy)]
struct Proof {
    scope: Scope,
    serial: u64,
    pid: i32,
    verified: bool,
    queried: Instant,
}

#[derive(Default)]
struct Shared {
    serial: AtomicU64,
    proof: Mutex<Option<Proof>>,
    observer: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Clone, Default)]
pub(crate) struct Owner(Arc<Shared>);

impl Owner {
    pub(crate) fn start() -> std::io::Result<Self> {
        Ok(Self::default())
    }

    pub(crate) fn set_observer(&self, observer: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.0.observer.set(observer);
    }

    pub(crate) fn revision(&self) -> (u64, u64) {
        (self.0.serial.load(Ordering::Acquire), 0)
    }

    pub(crate) fn current(&self, scope: Scope) -> Option<(u64, u64, bool)> {
        let proof = (*self.0.proof.lock())?;
        if proof.scope != scope
            || proof.serial != self.revision().0
            || proof.queried.elapsed() > LIFETIME
            || selection::current_front_app_pid() != Some(proof.pid)
        {
            return None;
        }
        Some((proof.serial, proof.pid as u64, proof.verified))
    }

    pub(crate) fn submit(&self, scope: Scope, job: impl FnOnce() + Send + 'static) {
        let Some(pid) = selection::current_front_app_pid() else {
            return;
        };
        let shared = self.0.clone();
        let serial = shared.serial.fetch_add(1, Ordering::AcqRel) + 1;
        runtime::spawn_blocking(move || {
            let queried = Instant::now();
            let Some(window) = selection::macos_front_window_id(pid) else {
                return;
            };
            let target = selection::capture_selection_insertion_target();
            let verified = selection::native_input_target_is_current(&target);
            let mut job = Some(job);
            let mut query = queried;
            loop {
                if shared.serial.load(Ordering::Acquire) != serial {
                    return;
                }
                if selection::current_front_app_pid() != Some(pid)
                    || selection::macos_front_window_id(pid) != Some(window)
                    || (verified
                        && job.is_none()
                        && !selection::native_input_target_is_current(&target))
                    || query.elapsed() > LIFETIME
                {
                    break;
                }
                {
                    let mut slot = shared.proof.lock();
                    if shared.serial.load(Ordering::Acquire) != serial {
                        return;
                    }
                    *slot = Some(Proof {
                        scope,
                        serial,
                        pid,
                        verified,
                        queried: query,
                    });
                }
                if let Some(open) = job.take() {
                    open();
                } else if let Some(refresh) = shared.observer.get() {
                    refresh();
                }
                if !capsule_style_menu::tracking() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(70));
                query = Instant::now();
            }
            if shared
                .serial
                .compare_exchange(serial, serial + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                shared.proof.lock().take_if(|proof| proof.serial == serial);
                if let Some(refresh) = shared.observer.get() {
                    refresh();
                }
            }
        });
    }
}
