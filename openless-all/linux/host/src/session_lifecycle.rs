//! login1 observation and a process-wide capture fence. No bus/service is required
//! in headless installations. All signals are bound to the bus owner's sender.
use dbus::blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection};
#[cfg(test)]
mod bus_tests;
mod sleep_delay;
#[cfg(feature = "qa-harness")]
mod qa_session;
#[cfg(feature = "qa-harness")]
pub use qa_session::isolated_desktop;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};
use std::time::Duration;

#[derive(Default)]
struct CaptureFence {
    blocked: bool,
    streams: Vec<Weak<CaptureState>>,
}
impl CaptureFence {
    fn set_blocked(&mut self, blocked: bool) {
        self.blocked = blocked;
        self.streams.retain(|stream| {
            if let Some(stream) = stream.upgrade() {
                if blocked {
                    stream.stop.store(true, Ordering::Release);
                }
                true
            } else {
                false
            }
        });
    }
    fn admit(
        &mut self,
        stop: &Arc<AtomicBool>,
    ) -> Result<CaptureGuard, openless_core::BackendError> {
        if self.blocked {
            return Err(openless_core::BackendError::new(
                openless_core::BackendErrorCode::InvalidState,
                "Capture is suspended while the login session is locked, inactive or sleeping",
            ));
        }
        self.streams.retain(|stream| stream.strong_count() > 0);
        let state = Arc::new(CaptureState {
            stop: stop.clone(),
            closed: Mutex::new(false),
            wake: std::sync::Condvar::new(),
        });
        self.streams.push(Arc::downgrade(&state));
        Ok(CaptureGuard(state))
    }
}
struct CaptureState {
    stop: Arc<AtomicBool>,
    closed: Mutex<bool>,
    wake: std::sync::Condvar,
}
/// Must live on the native stream-owning thread, not merely the controller.
#[must_use = "hold this guard on the native stream-owning thread until streams are closed"]
pub(crate) struct CaptureGuard(Arc<CaptureState>);
impl Drop for CaptureGuard {
    fn drop(&mut self) {
        *self.0.closed.lock().unwrap() = true;
        self.0.wake.notify_all();
    }
}
fn wait_closed(streams: Vec<Arc<CaptureState>>, budget: Duration) -> bool {
    let deadline = std::time::Instant::now() + budget;
    for stream in streams {
        let closed = stream.closed.lock().unwrap();
        let (closed, _) = stream
            .wake
            .wait_timeout_while(
                closed,
                deadline.saturating_duration_since(std::time::Instant::now()),
                |closed| !*closed,
            )
            .unwrap();
        if !*closed {
            return false;
        }
    }
    true
}
pub fn wait_for_capture_close(budget: Duration) -> bool {
    let streams = CAPTURE
        .lock()
        .unwrap()
        .streams
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    wait_closed(streams, budget)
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
pub(crate) fn admit_capture(
    stop: &Arc<AtomicBool>,
) -> Result<CaptureGuard, openless_core::BackendError> {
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
    /// Only emitted after a new owner/session/UID has been verified.
    Rebound {
        sleeping: bool,
        locked: bool,
        active: bool,
    },
    /// Proven absent (including activation), emitted only for headless startup.
    Unavailable,
}
#[derive(Debug, Default, Clone, Copy)]
pub struct SessionState {
    sleeping: bool,
    locked: bool,
    inactive: bool,
    lost: bool,
    desktop: bool,
    bound: bool,
}
impl SessionState {
    /// Every startup is pending until verified Rebound, or proven headless absence.
    pub fn pending(desktop: bool) -> Self {
        Self { lost: true, desktop, ..Self::default() }
    }
    pub fn blocked(self) -> bool {
        self.sleeping || self.locked || self.inactive || self.lost
    }
    pub fn apply(&mut self, event: SessionEvent) -> bool {
        match event {
            SessionEvent::Rebound {
                sleeping,
                locked,
                active,
            } => {
                self.sleeping = sleeping;
                self.locked = locked;
                self.inactive = !active;
                self.lost = false;
                self.bound = true;
            }
            SessionEvent::Unavailable => {
                if !self.desktop && !self.bound { self.lost = false; }
            }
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
pub fn watch(notify: impl FnMut(SessionEvent), stop: Arc<AtomicBool>) -> Result<(), dbus::Error> {
    watch_with_sleep_delay(notify, stop, false)
}
pub fn watch_with_sleep_delay(
    mut notify: impl FnMut(SessionEvent),
    stop: Arc<AtomicBool>,
    desktop: bool,
) -> Result<(), dbus::Error> {
    let mut bound = false;
    let mut unavailable_sent = false;
    let mut lost = false;
    while !stop.load(Ordering::Acquire) {
        let result = watch_once(
            |event| {
                if matches!(event, SessionEvent::Rebound { .. }) {
                    bound = true;
                    lost = false;
                }
                notify(event);
            },
            stop.clone(),
            desktop,
        );
        if stop.load(Ordering::Acquire) {
            break;
        }
        if let Err(error) = result {
            if !desktop && !bound && error.name() == Some(LOGIN_ABSENT) {
                if !unavailable_sent {
                    notify(SessionEvent::Unavailable);
                    unavailable_sent = true;
                    lost = false;
                }
            } else if !lost {
                notify(SessionEvent::Lost);
                lost = true;
                unavailable_sent = false;
            }
            log::debug!(
                "[login1] rebinding optional observer: {}",
                error.name().unwrap_or("transport")
            );
        }
        // Retry the service, never the recording. Stop remains responsive.
        for _ in 0..10 {
            if stop.load(Ordering::Acquire) {
                break;
            }
            std::thread::park_timeout(Duration::from_millis(100));
        }
    }
    Ok(())
}
const LOGIN_ABSENT: &str = "top.openless.Login1Absent";
fn owner_changed(name: &str, old: &str, new: &str, owner: &str) -> bool {
    name == "org.freedesktop.login1" && old == owner && new != owner
}
fn watch_once(
    notify: impl FnMut(SessionEvent),
    stop: Arc<AtomicBool>,
    desktop: bool,
) -> Result<(), dbus::Error> {
    #[cfg(feature = "qa-harness")]
    if desktop && isolated_desktop() {
        return qa_session::watch(notify, stop);
    }
    observe(SyncConnection::new_system()?, "org.freedesktop.login1", notify, stop, desktop)
}

fn observe(
    connection: SyncConnection,
    service: &str,
    mut notify: impl FnMut(SessionEvent),
    stop: Arc<AtomicBool>,
    desktop: bool,
) -> Result<(), dbus::Error> {
    let timeout = Duration::from_secs(2);
    let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout);
    let owner_result: Result<(String,), dbus::Error> = bus.method_call(
        "org.freedesktop.DBus", "GetNameOwner", (service,),
    );
    let (owner,) = match owner_result {
        Ok(owner) => owner,
        Err(error) if error.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => {
            let (names,): (Vec<String>,) = bus.method_call("org.freedesktop.DBus", "ListActivatableNames", ())?;
            if names.iter().any(|name| name == service) { return Err(error); }
            // Do not label a daemon that appeared during the activation query
            // as absent, even in the headless-only degradation path.
            let current: Result<(String,), dbus::Error> = bus.method_call("org.freedesktop.DBus", "GetNameOwner", (service,));
            match current {
                Ok(owner) => owner,
                Err(error) if error.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => return Err(dbus::Error::new_custom(LOGIN_ABSENT, "login1 is neither running nor activatable")),
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    };
    let lost = Arc::new(AtomicBool::new(false));
    let owner_lost = lost.clone();
    let observed_owner = owner.clone();
    connection.add_match(
        dbus::message::MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
            .with_sender("org.freedesktop.DBus")
            .with_path("/org/freedesktop/DBus"),
        move |(name, old, new): (String, String, String), _, _| {
            if owner_changed(&name, &old, &new, &observed_owner) {
                owner_lost.store(true, Ordering::Release);
            }
            true
        },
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
    let mut delay = desktop.then(|| sleep_delay::SleepDelay::new(&connection, &owner));
    let mut publish = |event| {
        if let Some(delay) = delay.as_mut() {
            delay.event(event, &connection, &owner, &mut notify);
        } else {
            notify(event);
        }
    };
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
    let changed = Arc::new(AtomicBool::new(true));
    for member in ["Lock", "Unlock"] {
        let sink = sink.clone();
        let dirty = changed.clone();
        connection.add_match(
            dbus::message::MatchRule::new_signal("org.freedesktop.login1.Session", member)
                .with_sender(owner.clone())
                .with_path(session.clone()),
            move |_: (), _, _| {
                // These are requests, not completion notifications. Only Lock
                // can change admission immediately; Unlock requires fresh proof.
                if let Some(event) = lock_request(member) {
                    sink.lock().unwrap().push(event);
                }
                dirty.store(true, Ordering::Release);
                true
            },
        )?;
    }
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
    let mut initial = true;
    let mut reconcile = std::time::Instant::now();
    while !stop.load(Ordering::Acquire) {
        if changed.swap(false, Ordering::AcqRel) || reconcile.elapsed() >= Duration::from_secs(5) {
            reconcile = std::time::Instant::now();
            let (current,): (String,) = bus.method_call(
                "org.freedesktop.DBus",
                "GetNameOwner",
                (service,),
            )?;
            if current != owner || lost.load(Ordering::Acquire) {
                return Err(dbus::Error::new_failed("login1 owner changed"));
            }
            let active: bool = proxy.get("org.freedesktop.login1.Session", "Active")?;
            let locked: bool = proxy.get("org.freedesktop.login1.Session", "LockedHint")?;
            let sleeping: bool =
                manager.get("org.freedesktop.login1.Manager", "PreparingForSleep")?;
            // Always reconcile published state, including conservative signals,
            // rather than comparing only against the previous property read.
            {
                connection.process(Duration::ZERO)?;
                if lost.load(Ordering::Acquire) {
                    return Err(dbus::Error::new_failed("login1 owner changed"));
                }
                if initial {
                    publish(SessionEvent::Rebound {
                        sleeping,
                        locked,
                        active,
                    });
                    initial = false;
                } else {
                    publish(SessionEvent::Snapshot {
                        sleeping,
                        locked,
                        active,
                    });
                }
            }
        }
        connection.process(Duration::from_millis(500))?;
        if lost.load(Ordering::Acquire) {
            return Err(dbus::Error::new_failed("login1 owner changed"));
        }
        for event in sink.lock().unwrap().drain(..) {
            publish(event);
        }
    }
    Ok(())
}

// Unlock never supplies proof of completion; its caller only dirties properties.
fn lock_request(member: &str) -> Option<SessionEvent> {
    (member == "Lock").then_some(SessionEvent::Lock(true))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unlock_request_cannot_release_a_still_locked_session() {
        let mut state = SessionState::default();
        state.apply(SessionEvent::Rebound { sleeping: false, locked: true, active: true });
        for _ in 0..3 {
            if let Some(event) = lock_request("Unlock") { state.apply(event); }
            assert!(state.blocked());
            state.apply(SessionEvent::Snapshot { sleeping: false, locked: true, active: true });
            assert!(state.blocked());
        }
        // A conservative Lock must also be correctable when the previous
        // property read was already false.
        state.apply(SessionEvent::Snapshot { sleeping: false, locked: false, active: true });
        state.apply(lock_request("Lock").unwrap());
        assert!(state.blocked());
        state.apply(SessionEvent::Snapshot { sleeping: false, locked: false, active: true });
        assert!(!state.blocked());
    }
    #[test]
    fn desktop_startup_requires_rebound_not_unavailable_or_safe_snapshots() {
        let mut state = SessionState::pending(true);
        assert!(state.blocked());
        for event in [SessionEvent::Unavailable, SessionEvent::Lock(false), SessionEvent::Active(true), SessionEvent::Sleep(false), SessionEvent::Snapshot { sleeping: false, locked: false, active: true }] {
            assert!(state.apply(event));
        }
        assert!(!state.apply(SessionEvent::Rebound { sleeping: false, locked: false, active: true }));
        let mut headless = SessionState::pending(false);
        assert!(!headless.apply(SessionEvent::Unavailable));
        headless.apply(SessionEvent::Rebound { sleeping: false, locked: false, active: true });
        assert!(headless.apply(SessionEvent::Lost));
        assert!(headless.apply(SessionEvent::Unavailable), "headless degradation is startup-only, not owner-loss recovery");
    }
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
    fn only_verified_rebinding_can_clear_a_lost_generation() {
        let mut state = SessionState::default();
        assert!(!state.apply(SessionEvent::Unavailable));
        assert!(state.apply(SessionEvent::Lost));
        assert!(state.apply(SessionEvent::Snapshot {
            sleeping: false,
            locked: false,
            active: true
        }));
        assert!(state.apply(SessionEvent::Rebound {
            sleeping: false,
            locked: true,
            active: true
        }));
        assert!(!state.apply(SessionEvent::Rebound {
            sleeping: false,
            locked: false,
            active: true
        }));
        assert!(!owner_changed("other.service", ":1.3", "", ":1.3"));
        assert!(!owner_changed("org.freedesktop.login1", ":1.4", "", ":1.3"));
        assert!(owner_changed(
            "org.freedesktop.login1",
            ":1.3",
            ":1.4",
            ":1.3"
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let mut gate = CaptureFence::default();
        let _capture = gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        gate.set_blocked(false);
        assert!(stop.load(Ordering::Acquire));
    }
    #[test]
    fn capture_fence_stops_existing_and_rejects_new_streams() {
        // Exercise an isolated fence to avoid mutating the process-wide audio
        // policy underneath other recorder tests.
        let stop = Arc::new(AtomicBool::new(false));
        let mut gate = CaptureFence::default();
        let _capture = gate.admit(&stop).unwrap();
        gate.set_blocked(true);
        assert!(stop.load(Ordering::Acquire));
        let next = Arc::new(AtomicBool::new(false));
        assert!(gate.admit(&next).is_err());
        gate.set_blocked(false);
        let _next = gate.admit(&next).unwrap();
        assert!(!next.load(Ordering::Acquire));
        assert!(
            stop.load(Ordering::Acquire),
            "resume never restarts old streams"
        );
    }
}
