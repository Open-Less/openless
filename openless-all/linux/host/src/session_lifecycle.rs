//! login1 observation and a process-wide capture fence. No bus/service is required
//! in headless installations. All signals are bound to the bus owner's sender.
use dbus::blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};
use std::time::Duration;

#[derive(Default)]
struct CaptureFence {
    blocked: bool,
    streams: Vec<Weak<AtomicBool>>,
}
impl CaptureFence {
    fn set_blocked(&mut self, blocked: bool) {
        self.blocked = blocked;
        self.streams.retain(|stream| {
            if let Some(stop) = stream.upgrade() {
                if blocked {
                    stop.store(true, Ordering::Release);
                }
                true
            } else {
                false
            }
        });
    }
    fn admit(&mut self, stop: &Arc<AtomicBool>) -> Result<(), openless_core::BackendError> {
        if self.blocked {
            return Err(openless_core::BackendError::new(
                openless_core::BackendErrorCode::InvalidState,
                "Capture is suspended while the login session is locked, inactive or sleeping",
            ));
        }
        self.streams.retain(|stream| stream.strong_count() > 0);
        self.streams.push(Arc::downgrade(stop));
        Ok(())
    }
}
static CAPTURE: Mutex<CaptureFence> = Mutex::new(CaptureFence {
    blocked: false,
    streams: Vec::new(),
});

pub fn capture_blocked() -> bool {
    CAPTURE.lock().unwrap().blocked
}
pub fn fence_capture(blocked: bool) {
    CAPTURE.lock().unwrap().set_blocked(blocked);
}
/// Atomically admit a stream or reject it while the login session is unsafe.
pub(crate) fn admit_capture(stop: &Arc<AtomicBool>) -> Result<(), openless_core::BackendError> {
    CAPTURE.lock().unwrap().admit(stop)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Sleep(bool),
    Lock(bool),
    Active(bool),
    Snapshot {
        sleeping: bool,
        locked: bool,
        active: bool,
    },
    Lost,
}
#[derive(Debug, Default, Clone, Copy)]
pub struct SessionState {
    sleeping: bool,
    locked: bool,
    inactive: bool,
    lost: bool,
}
impl SessionState {
    pub fn blocked(self) -> bool {
        self.sleeping || self.locked || self.inactive || self.lost
    }
    pub fn apply(&mut self, event: SessionEvent) -> bool {
        match event {
            SessionEvent::Snapshot {
                sleeping,
                locked,
                active,
            } => {
                self.sleeping = sleeping;
                self.locked = locked;
                self.inactive = !active;
            }
            SessionEvent::Sleep(value) => self.sleeping = value,
            SessionEvent::Lock(value) => self.locked = value,
            SessionEvent::Active(value) => self.inactive = !value,
            SessionEvent::Lost => self.lost = true,
        }
        self.blocked()
    }
}

/// Runs on a dedicated thread. Initial session lookup uses the process PID, not
/// the currently active user (which could be someone else after a switch).
pub fn watch(
    mut notify: impl FnMut(SessionEvent),
    stop: Arc<AtomicBool>,
) -> Result<(), dbus::Error> {
    let connection = SyncConnection::new_system()?;
    let timeout = Duration::from_secs(2);
    let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout);
    let (owner,): (String,) = bus.method_call(
        "org.freedesktop.DBus",
        "GetNameOwner",
        ("org.freedesktop.login1",),
    )?;
    let manager = connection.with_proxy(owner.clone(), "/org/freedesktop/login1", timeout);
    let by_pid: Result<(dbus::Path<'static>,), dbus::Error> = manager.method_call(
        "org.freedesktop.login1.Manager",
        "GetSessionByPID",
        (std::process::id(),),
    );
    let (session,) = match by_pid {
        Ok(session) => session,
        Err(error) => {
            // Desktop launchers may place apps in a user-service scope outside
            // the session cgroup. Accept only the explicitly inherited session,
            // never whichever session happens to be active right now.
            let Some(id) = std::env::var("XDG_SESSION_ID")
                .ok()
                .filter(|id| !id.is_empty() && id.len() <= 256)
            else {
                return Err(error);
            };
            manager.method_call("org.freedesktop.login1.Manager", "GetSession", (id,))?
        }
    };
    let proxy = connection.with_proxy(owner.clone(), session.clone(), timeout);
    let (uid, _): (u32, dbus::Path<'static>) =
        proxy.get("org.freedesktop.login1.Session", "User")?;
    if uid != unsafe { libc::geteuid() } {
        return Err(dbus::Error::new_failed(
            "login1 session belongs to a different user",
        ));
    }
    let sink = Arc::new(Mutex::new(Vec::<SessionEvent>::new()));
    let sleep_sink = sink.clone();
    connection.add_match(
        dbus::message::MatchRule::new_signal("org.freedesktop.login1.Manager", "PrepareForSleep")
            .with_sender(owner.clone())
            .with_path("/org/freedesktop/login1"),
        move |(sleep,): (bool,), _, _| {
            sleep_sink.lock().unwrap().push(SessionEvent::Sleep(sleep));
            true
        },
    )?;
    for (member, locked) in [("Lock", true), ("Unlock", false)] {
        let sink = sink.clone();
        connection.add_match(
            dbus::message::MatchRule::new_signal("org.freedesktop.login1.Session", member)
                .with_sender(owner.clone())
                .with_path(session.clone()),
            move |_: (), _, _| {
                sink.lock().unwrap().push(SessionEvent::Lock(locked));
                true
            },
        )?;
    }
    let changed = Arc::new(AtomicBool::new(true));
    // Both Session.Active and Seat.ActiveSession are reconciled through our
    // own session's Active property. Never compare display names or UIDs.
    let dirty = changed.clone();
    connection.add_match(
        dbus::message::MatchRule::new_signal(
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
        )
        .with_sender(owner.clone()),
        move |_: (String, dbus::arg::PropMap, Vec<String>), _, _| {
            dirty.store(true, Ordering::Release);
            true
        },
    )?;
    let mut last_active = None;
    let mut last_locked = None;
    let mut last_sleep = None;
    let mut reconcile = std::time::Instant::now();
    while !stop.load(Ordering::Acquire) {
        if changed.swap(false, Ordering::AcqRel) || reconcile.elapsed() >= Duration::from_secs(5) {
            reconcile = std::time::Instant::now();
            let active: bool = proxy.get("org.freedesktop.login1.Session", "Active")?;
            let locked: bool = proxy.get("org.freedesktop.login1.Session", "LockedHint")?;
            let sleeping: bool =
                manager.get("org.freedesktop.login1.Manager", "PreparingForSleep")?;
            if last_active != Some(active)
                || last_locked != Some(locked)
                || last_sleep != Some(sleeping)
            {
                notify(SessionEvent::Snapshot {
                    sleeping,
                    locked,
                    active,
                });
                last_active = Some(active);
                last_locked = Some(locked);
                last_sleep = Some(sleeping);
            }
        }
        connection.process(Duration::from_millis(500))?;
        for event in sink.lock().unwrap().drain(..) {
            notify(event);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_cannot_clear_another_safety_reason() {
        let mut state = SessionState::default();
        assert!(state.apply(SessionEvent::Lock(true)));
        assert!(state.apply(SessionEvent::Sleep(true)));
        assert!(state.apply(SessionEvent::Sleep(false)));
        assert!(state.apply(SessionEvent::Active(false)));
        assert!(state.apply(SessionEvent::Lock(false)));
        assert!(!state.apply(SessionEvent::Active(true)));
        assert!(state.apply(SessionEvent::Lost));
        assert!(state.apply(SessionEvent::Active(true)));
    }
    #[test]
    fn capture_fence_stops_existing_and_rejects_new_streams() {
        // Exercise an isolated fence to avoid mutating the process-wide audio
        // policy underneath other recorder tests.
        let stop = Arc::new(AtomicBool::new(false));
        let mut gate = CaptureFence::default();
        gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        assert!(stop.load(Ordering::Acquire));
        let next = Arc::new(AtomicBool::new(false));
        assert!(gate.admit(&next).is_err());
        gate.set_blocked(false);
        gate.admit(&next).unwrap();
        assert!(!next.load(Ordering::Acquire));
        assert!(
            stop.load(Ordering::Acquire),
            "resume never restarts old streams"
        );
    }
}
