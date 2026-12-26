//! A GTK focus notification can precede publication of the X11 client metadata.
//! Use the existing focus listener's idle time. Never delay the hotkey thread.
use super::{TextAccess, X11Window};
use crate::active_window::{x11_focus, X11Focus};
use std::sync::{atomic::Ordering, Arc};
use std::time::{Duration, Instant};

#[cfg(test)]
mod xvfb;

const IDLE: Duration = Duration::from_secs(1);
const ATTEMPTS_MS: [u64; 3] = [4, 16, 48];
const LIMIT: Duration = Duration::from_millis(80);

#[derive(Default)]
pub(super) struct GrabSequence {
    serial: u64,
    held: Option<u64>,
}

impl GrabSequence {
    pub(super) fn begin(&mut self, press: u64) {
        self.serial = self.serial.wrapping_add(1);
        self.held = Some(press);
    }

    pub(super) fn finish(&mut self, press: u64) {
        if self.held == Some(press) {
            self.held = None;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ProbeEpoch {
    window: u64,
    grab: u64,
}

#[derive(Clone, Copy)]
pub(super) struct WindowProbe {
    pid: u32,
    epoch: ProbeEpoch,
    anchor: X11Focus,
    started: Instant,
    attempt: usize,
}

impl WindowProbe {
    pub(super) fn for_incomplete_focus(
        pid: u32,
        observed: Option<X11Focus>,
        initial: Option<ProbeEpoch>,
        published: Option<ProbeEpoch>,
    ) -> Option<Self> {
        let anchor = observed?;
        if anchor.owner().is_some() || anchor.keyboard <= 1 || anchor.client <= 1 {
            return None;
        }
        if !anchor.announced && anchor.pid != Some(pid) {
            return None;
        }
        let probe = Self {
            pid,
            epoch: initial?,
            anchor,
            started: Instant::now(),
            attempt: 0,
        };
        // The first WM publication may race the initial X11 read itself.
        probe.delay(probe.started, published)?;
        Some(probe)
    }

    fn delay(self, now: Instant, epoch: Option<ProbeEpoch>) -> Option<Duration> {
        let elapsed = now.saturating_duration_since(self.started);
        let current = epoch?;
        // When the active hint was zero, allow one publication for the
        // already identified keyboard XID, client XID and PID. observe()
        // checks all three twice. Captured insertions never get this exception.
        let first_publication =
            !self.anchor.announced && current.window == self.epoch.window.wrapping_add(1);
        if current.grab != self.epoch.grab
            || (current.window != self.epoch.window && !first_publication)
            || elapsed >= LIMIT
        {
            return None;
        }
        let due = *ATTEMPTS_MS.get(self.attempt)?;
        Some(Duration::from_millis(due).saturating_sub(elapsed))
    }

    fn observe(
        self,
        mut read: impl FnMut() -> Option<X11Focus>,
        focused: impl FnOnce() -> bool,
    ) -> Observation {
        let Some(first) = read() else {
            return Observation::Changed;
        };
        if first.keyboard != self.anchor.keyboard
            || first.client != self.anchor.client
            || first.pid.is_some_and(|pid| pid != self.pid)
            || (self.anchor.announced && !first.announced)
        {
            return Observation::Changed;
        }
        let Some(window) = first.owner() else {
            return Observation::Missing;
        };
        if !focused() || read() != Some(first) {
            return Observation::Changed;
        }
        Observation::Verified(window)
    }
}

enum Observation {
    Missing,
    Changed,
    Verified(X11Window),
}

impl TextAccess {
    pub(super) fn probe_epoch(&self) -> Option<ProbeEpoch> {
        let grabs = self.grabs.lock().unwrap();
        grabs.held.is_none().then(|| ProbeEpoch {
            window: self.window_generation.load(Ordering::Acquire),
            grab: grabs.serial,
        })
    }

    pub(super) fn next_focus_wait(&self, epoch: u64) -> Duration {
        let (candidate, mut probe) = {
            let mut current = self.target.lock().unwrap();
            let Some(field) = current.as_mut().filter(|f| f.epoch == epoch) else {
                return IDLE;
            };
            let Some(probe) = field.window_probe else {
                return IDLE;
            };
            match probe.delay(Instant::now(), self.probe_epoch()) {
                None => {
                    field.window_probe = None;
                    return IDLE;
                }
                Some(wait) if !wait.is_zero() => return wait,
                Some(_) => (field.clone(), probe),
            }
        };
        // Neither X11 nor D-Bus is called with the field lock held. A grab,
        // blur, or revocation clears the pending probe while we are away.
        let observed = probe.observe(x11_focus, || {
            candidate
                .validate_focus_within(Duration::from_millis(20))
                .is_ok()
        });
        let mut current = self.target.lock().unwrap();
        let Some(field) = current.as_mut().filter(|f| {
            Arc::ptr_eq(&candidate.field, &f.field) && Arc::ptr_eq(&candidate.alive, &f.alive)
        }) else {
            return IDLE;
        };
        let now = Instant::now();
        if field.window_probe.take().is_none()
            || field.x11_window.is_some()
            || field.blurred.is_some()
            || field.grab.is_some()
            || field.checking_focus
            || field.ensure_live().is_err()
            || probe.delay(now, self.probe_epoch()).is_none()
        {
            return IDLE;
        }
        match observed {
            Observation::Verified(window) => {
                field.x11_window = Some(window);
                log::debug!("[text-target] verified late X11 metadata on the original field");
            }
            Observation::Changed => {
                log::debug!("[text-target] window probe lost its original focus")
            }
            Observation::Missing => {
                probe.attempt += 1;
                if let Some(wait) = probe.delay(now, self.probe_epoch()) {
                    field.window_probe = Some(probe);
                    return wait;
                }
                log::debug!("[text-target] keyboard window still unavailable");
            }
        }
        IDLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR: X11Focus = X11Focus {
        keyboard: 21,
        client: 11,
        pid: None,
        announced: true,
    };
    const EDITOR: X11Focus = X11Focus {
        pid: Some(77),
        ..ANCHOR
    };

    fn pending(access: &TextAccess) -> WindowProbe {
        let epoch = access.probe_epoch();
        WindowProbe::for_incomplete_focus(77, Some(ANCHOR), epoch, epoch).unwrap()
    }

    #[test]
    fn late_window_metadata_requires_the_live_field_and_exact_window_twice() {
        let probe = pending(&TextAccess::default());
        assert!(matches!(
            probe.observe(|| Some(ANCHOR), || panic!("no owner")),
            Observation::Missing
        ));
        assert!(
            matches!(probe.observe(|| Some(EDITOR), || true), Observation::Verified(w) if Some(w) == EDITOR.owner())
        );
        assert!(matches!(
            probe.observe(|| Some(EDITOR), || false),
            Observation::Changed
        ));
        for other in [
            None,
            Some(X11Focus {
                client: 12,
                ..EDITOR
            }),
            Some(X11Focus {
                keyboard: 23,
                ..EDITOR
            }),
            Some(X11Focus {
                pid: Some(99),
                ..EDITOR
            }),
        ] {
            assert!(matches!(
                probe.observe(|| other, || panic!("wrong client")),
                Observation::Changed
            ));
            let mut observations = [Some(EDITOR), other].into_iter();
            assert!(matches!(
                probe.observe(|| observations.next().unwrap(), || true),
                Observation::Changed
            ));
        }
    }

    #[test]
    fn missing_window_probes_are_bounded_and_never_replace_known_owners() {
        let access = TextAccess::default();
        let mut probe = pending(&access);
        let start = probe.started;
        let epoch = access.probe_epoch();
        assert!(WindowProbe::for_incomplete_focus(77, None, epoch, epoch).is_none());
        assert!(WindowProbe::for_incomplete_focus(77, Some(EDITOR), epoch, epoch).is_none());
        assert_eq!(probe.delay(start, epoch), Some(Duration::from_millis(4)));
        assert_eq!(probe.delay(start + LIMIT, epoch), None);
        for ms in ATTEMPTS_MS {
            assert_eq!(
                probe.delay(start + Duration::from_millis(ms), epoch),
                Some(Duration::ZERO)
            );
            probe.attempt += 1;
        }
        assert_eq!(probe.delay(start + Duration::from_millis(50), epoch), None);
    }

    #[test]
    fn first_wm_publication_must_confirm_the_already_identified_keyboard_client() {
        let access = TextAccess::default();
        let initial = access.probe_epoch();
        let keyboard = X11Focus {
            keyboard: 11,
            client: 11,
            pid: Some(77),
            announced: false,
        };
        assert!(keyboard.owner().is_none());
        let probe =
            WindowProbe::for_incomplete_focus(77, Some(keyboard), initial, initial).unwrap();
        for unknown in [
            X11Focus {
                pid: None,
                ..keyboard
            },
            X11Focus {
                pid: Some(88),
                ..keyboard
            },
            X11Focus {
                keyboard: 0,
                ..keyboard
            },
            X11Focus {
                client: 1,
                ..keyboard
            },
        ] {
            assert!(
                WindowProbe::for_incomplete_focus(77, Some(unknown), initial, initial).is_none()
            );
        }
        access.active_window_changed();
        assert!(probe.delay(probe.started, access.probe_epoch()).is_some());
        let active = X11Focus {
            announced: true,
            ..keyboard
        };
        let changed_child = X11Focus {
            keyboard: 22,
            ..active
        };
        assert!(matches!(
            probe.observe(|| Some(changed_child), || panic!("new keyboard window")),
            Observation::Changed
        ));
        assert!(
            matches!(probe.observe(|| Some(active), || true), Observation::Verified(w) if Some(w) == active.owner())
        );
        let other = X11Focus {
            client: 12,
            keyboard: 12,
            ..active
        };
        assert!(matches!(
            probe.observe(|| Some(other), || true),
            Observation::Changed
        ));
        access.active_window_changed();
        assert_eq!(probe.delay(probe.started, access.probe_epoch()), None);
    }

    #[test]
    fn grabs_and_window_changes_during_publication_or_sampling_cancel_discovery() {
        let access = TextAccess::default();
        let probe = pending(&access);
        let before = access.probe_epoch();
        let check = || {
            let now = access.probe_epoch();
            assert!(WindowProbe::for_incomplete_focus(77, Some(ANCHOR), before, now).is_none());
            assert_eq!(probe.delay(probe.started, now), None);
        };
        access.note_x11_grab(5);
        check();
        assert!(WindowProbe::for_incomplete_focus(77, Some(ANCHOR), None, None).is_none());
        access.finish_x11_grab(4);
        assert!(access.probe_epoch().is_none());
        access.finish_x11_grab(5);
        assert!(access.probe_epoch().is_some());
        check();
        let fresh = pending(&access);
        let start = access.probe_epoch();
        access.active_window_changed();
        access.active_window_changed();
        assert_eq!(fresh.delay(fresh.started, access.probe_epoch()), None);
        assert!(
            WindowProbe::for_incomplete_focus(77, Some(ANCHOR), start, access.probe_epoch())
                .is_none()
        );
    }
}
