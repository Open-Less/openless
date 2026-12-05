//! Desktop-only, owner-pinned logind delay lease. Waiting concerns native stream
//! destructors, never ASR/models/wallets. Always releases by a bounded deadline.
use super::*;
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
pub(super) struct SleepDelay {
    fd: Option<OwnedFd>,
    budget: Duration,
    sleeping: bool,
}
fn budget(max_usec: Option<u64>) -> Duration {
    Duration::from_micros(
        max_usec
            .map(|value| value.saturating_sub(250_000))
            .unwrap_or(500_000)
            .min(2_000_000),
    )
}
fn acquire(connection: &SyncConnection, owner: &str) -> Option<OwnedFd> {
    let reply: Result<(dbus::arg::OwnedFd,), _> = connection
        .with_proxy(owner, "/org/freedesktop/login1", Duration::from_millis(300))
        .method_call(
            "org.freedesktop.login1.Manager",
            "Inhibit",
            ("sleep", "OpenLess", "Close native audio capture", "delay"),
        );
    reply
        .ok()
        .map(|(fd,)| unsafe { OwnedFd::from_raw_fd(fd.into_raw_fd()) })
}
impl SleepDelay {
    pub(super) fn new(connection: &SyncConnection, owner: &str) -> Self {
        let max = connection
            .with_proxy(owner, "/org/freedesktop/login1", Duration::from_millis(300))
            .get::<u64>("org.freedesktop.login1.Manager", "InhibitDelayMaxUSec")
            .ok();
        Self {
            fd: acquire(connection, owner),
            budget: budget(max),
            sleeping: false,
        }
    }
    fn release_with(&mut self, wait: impl FnOnce(Duration) -> bool) -> bool {
        let closed = wait(self.budget);
        self.fd.take();
        closed
    }
    fn release_async(
        &mut self,
        wait: impl FnOnce(Duration) -> bool + Send + 'static,
    ) -> Option<std::thread::JoinHandle<bool>> {
        let mut lease = Self {
            fd: self.fd.take(),
            budget: self.budget,
            sleeping: true,
        };
        std::thread::Builder::new()
            .name("openless-sleep-close".into())
            .spawn(move || lease.release_with(wait))
            .ok()
    }
    pub(super) fn event(
        &mut self,
        event: SessionEvent,
        connection: &SyncConnection,
        owner: &str,
        notify: &mut impl FnMut(SessionEvent),
    ) {
        let sleeping = match event {
            SessionEvent::Sleep(value) => Some(value),
            SessionEvent::Snapshot { sleeping, .. } | SessionEvent::Rebound { sleeping, .. } => {
                Some(sleeping)
            }
            _ => None,
        };
        if sleeping == Some(true) && !self.sleeping {
            self.sleeping = true;
            fence_capture(true); // Admission closes before scheduling cleanup.
                                 // FD ownership moves to the deadline worker before invoking Host
                                 // callbacks. Even a regressed/stuck callback cannot extend its lease.
            let waiter = self.release_async(wait_for_capture_close);
            notify(event);
            let closed = waiter.is_some_and(|waiter| waiter.join().unwrap_or(false));
            if !closed {
                log::warn!("[login1] native capture close acknowledgement timed out; capture remains fenced");
            }
        } else {
            if sleeping == Some(false) && self.sleeping {
                self.sleeping = false;
                self.fd = acquire(connection, owner);
            }
            notify(event);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, os::unix::net::UnixStream, time::Instant};
    #[test]
    fn fd_is_held_through_close_confirmation_and_released_on_timeout() {
        let (mut reader, writer) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut delay = SleepDelay {
            fd: Some(writer.into()),
            budget: Duration::from_millis(30),
            sleeping: true,
        };
        let mut gate = CaptureFence::default();
        let stop = Arc::new(AtomicBool::new(false));
        let guard = gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        let states: Vec<_> = gate.streams.iter().filter_map(Weak::upgrade).collect();
        let start = Instant::now();
        assert!(!delay.release_with(|duration| {
            let mut byte = [0];
            assert!(reader.read(&mut byte).is_err());
            wait_closed(states, duration)
        }));
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(delay.fd.is_none());
        // Concurrent helper processes can briefly inherit the CLOEXEC socket
        // between fork and exec. Keep the short pre-release probe above, but
        // allow scheduler latency when observing the final EOF.
        reader.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        assert!(stop.load(Ordering::Acquire));
        drop(guard);
    }
    #[test]
    fn deadline_releases_fd_without_waiting_for_a_host_callback() {
        let (mut reader, writer) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut delay = SleepDelay {
            fd: Some(writer.into()),
            budget: Duration::from_millis(30),
            sleeping: true,
        };
        let mut gate = CaptureFence::default();
        let stop = Arc::new(AtomicBool::new(false));
        let _guard = gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        let states = gate.streams.iter().filter_map(Weak::upgrade).collect();
        let worker = delay
            .release_async(move |budget| wait_closed(states, budget))
            .unwrap();
        // No join/ack/callback completion is required to release the inhibitor.
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        assert!(!worker.join().unwrap());
    }
    #[test]
    fn stop_flag_is_not_a_close_ack_and_real_guard_drop_wakes_waiters() {
        let mut gate = CaptureFence::default();
        let stop = Arc::new(AtomicBool::new(false));
        let guard = gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        let states: Vec<_> = gate.streams.iter().filter_map(Weak::upgrade).collect();
        assert!(!wait_closed(states.clone(), Duration::ZERO));
        let (release, ready) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            ready.recv().unwrap();
            drop(guard);
        });
        release.send(()).unwrap();
        assert!(wait_closed(states, Duration::from_secs(1)));
        thread.join().unwrap();
        gate.set_blocked(false);
        assert!(stop.load(Ordering::Acquire));
    }
    #[test]
    fn budget_leaves_server_margin_and_never_exceeds_two_seconds() {
        assert_eq!(budget(Some(5_000_000)), Duration::from_secs(2));
        assert_eq!(budget(Some(1_000_000)), Duration::from_millis(750));
        assert_eq!(budget(Some(100_000)), Duration::ZERO);
        assert_eq!(budget(None), Duration::from_millis(500));
    }
}
