//! Best-effort MPRIS2 pause leases. All D-Bus runs off the capture path; Pause
//! is never a toggle, and only our acknowledged, unchanged players may resume.
use dbus::blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, OnceLock, Weak,
    },
    time::{Duration, Instant},
};
const API: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
const TIMEOUT: Duration = Duration::from_millis(150);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
fn eligible(status: &str, can_pause: bool, can_play: bool) -> bool {
    status == "Playing" && can_pause && can_play
}
struct Lease {
    active: Weak<AtomicBool>,
    stop: Weak<AtomicBool>,
}
impl Lease {
    fn live(&self) -> bool {
        self.active
            .upgrade()
            .is_some_and(|active| active.load(Ordering::Acquire))
            && self
                .stop
                .upgrade()
                .is_some_and(|stop| !stop.load(Ordering::Acquire))
    }
}
pub(crate) struct MediaLease(Arc<AtomicBool>);
impl MediaLease {
    pub(crate) fn start(stop: &Arc<AtomicBool>) -> Option<Self> {
        static WORKER: OnceLock<Mutex<Option<mpsc::Sender<Lease>>>> = OnceLock::new();
        let mut slot = WORKER.get_or_init(Default::default).lock().unwrap();
        let active = Arc::new(AtomicBool::new(true));
        ACTIVE.fetch_add(1, Ordering::AcqRel);
        let lease = Self(active.clone());
        for _ in 0..2 {
            if slot.is_none() {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("openless-mpris".into())
                    .spawn(move || run(rx))
                    .ok()?;
                *slot = Some(tx);
            }
            if slot
                .as_ref()?
                .send(Lease {
                    active: Arc::downgrade(&active),
                    stop: Arc::downgrade(stop),
                })
                .is_ok()
            {
                return Some(lease);
            }
            *slot = None;
        }
        None
    }
}
impl Drop for MediaLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
        ACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}
#[derive(Default)]
struct PausePolicy {
    acknowledged: bool,
    expected_pause: bool,
    revoked: bool,
}
impl PausePolicy {
    fn pending() -> Self {
        Self {
            expected_pause: true,
            ..Default::default()
        }
    }
    fn changed(&mut self, status: Option<&str>, other_change: bool) {
        if status == Some("Paused") && self.expected_pause && !other_change {
            self.expected_pause = false;
        } else {
            self.revoked = true;
        }
    }
    fn owner_changed(&mut self, name: &str, old: &str, new: &str, player: &str, owner: &str) {
        if name == player && old == owner && new != owner {
            self.revoked = true;
        }
    }
    fn resume(&self, owner_matches: bool, status: &str, safe: bool) -> bool {
        self.acknowledged && !self.revoked && owner_matches && status == "Paused" && safe
    }
}
struct Player {
    name: String,
    owner: String,
    policy: Arc<Mutex<PausePolicy>>,
}
struct Batch {
    connection: SyncConnection,
    players: Vec<Player>,
}
impl Batch {
    fn pause(leases: &[Lease]) -> Option<Self> {
        let connection = SyncConnection::new_session().ok()?;
        let bus = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
        let (names,): (Vec<String>,) = bus
            .method_call("org.freedesktop.DBus", "ListNames", ())
            .ok()?;
        let mut players = Vec::new();
        let mut owners = HashSet::new();
        for name in names
            .into_iter()
            .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
            .take(16)
        {
            if !leases.iter().any(Lease::live) {
                break;
            }
            let Ok((owner,)): Result<(String,), _> =
                bus.method_call("org.freedesktop.DBus", "GetNameOwner", (name.clone(),))
            else {
                continue;
            };
            if !owners.insert(owner.clone()) {
                continue;
            }
            let proxy = connection.with_proxy(owner.clone(), PATH, TIMEOUT);
            if proxy.get::<bool>(API, "CanControl").ok() != Some(true) {
                continue;
            }
            if !eligible(
                proxy
                    .get::<String>(API, "PlaybackStatus")
                    .ok()
                    .as_deref()
                    .unwrap_or("Unknown"),
                proxy.get::<bool>(API, "CanPause").ok() == Some(true),
                proxy.get::<bool>(API, "CanPlay").ok() == Some(true),
            ) {
                continue;
            }
            let policy = Arc::new(Mutex::new(PausePolicy::pending()));
            let changes = policy.clone();
            if connection
                .add_match(
                    dbus::message::MatchRule::new_signal(
                        "org.freedesktop.DBus.Properties",
                        "PropertiesChanged",
                    )
                    .with_sender(owner.clone())
                    .with_path(PATH),
                    move |(interface, properties, invalidated): (
                        String,
                        dbus::arg::PropMap,
                        Vec<String>,
                    ),
                          _,
                          _| {
                        if interface == API {
                            let status =
                                dbus::arg::prop_cast::<String>(&properties, "PlaybackStatus")
                                    .map(String::as_str);
                            let other = !invalidated.is_empty()
                                || properties.keys().any(|key| key != "PlaybackStatus");
                            changes.lock().unwrap().changed(status, other);
                        }
                        true
                    },
                )
                .is_err()
            {
                continue;
            }
            let seek = policy.clone();
            if connection
                .add_match(
                    dbus::message::MatchRule::new_signal(API, "Seeked")
                        .with_sender(owner.clone())
                        .with_path(PATH),
                    move |_: (i64,), _, _| {
                        seek.lock().unwrap().revoked = true;
                        true
                    },
                )
                .is_err()
            {
                continue;
            }
            if !leases.iter().any(Lease::live) {
                break;
            }
            let ownership = policy.clone();
            let player_name = name.clone();
            let expected_owner = owner.clone();
            if connection
                .add_match(
                    dbus::message::MatchRule::new_signal(
                        "org.freedesktop.DBus",
                        "NameOwnerChanged",
                    )
                    .with_sender("org.freedesktop.DBus")
                    .with_path("/org/freedesktop/DBus"),
                    move |(name, old, new): (String, String, String), _, _| {
                        ownership.lock().unwrap().owner_changed(
                            &name,
                            &old,
                            &new,
                            &player_name,
                            &expected_owner,
                        );
                        true
                    },
                )
                .is_err()
            {
                continue;
            }
            if !leases.iter().any(Lease::live) {
                break;
            }
            let paused: Result<(), _> = proxy.method_call(API, "Pause", ());
            // Dispatch alone is insufficient: observe our Paused post-state
            // within a bounded window, never a much later unrelated user Pause.
            let mut observed = false;
            if paused.is_ok() {
                let deadline = Instant::now() + Duration::from_millis(300);
                loop {
                    if connection.process(Duration::ZERO).is_err() {
                        break;
                    }
                    if proxy.get::<String>(API, "PlaybackStatus").ok().as_deref() == Some("Paused")
                    {
                        observed = true;
                        break;
                    }
                    if Instant::now() >= deadline || !leases.iter().any(Lease::live) {
                        break;
                    }
                    if connection.process(Duration::from_millis(20)).is_err() {
                        break;
                    }
                }
            }
            if observed {
                policy.lock().unwrap().acknowledged = true;
                players.push(Player {
                    name,
                    owner,
                    policy,
                });
            }
        }
        Some(Self {
            connection,
            players,
        })
    }
    fn pump(&self) -> bool {
        self.connection.process(Duration::from_millis(30)).is_ok()
    }
    fn restore(self) {
        // Drain changes before checking every player's pinned owner/state.
        if self.connection.process(Duration::ZERO).is_err() {
            return;
        }
        for player in self.players {
            let bus = self.connection.with_proxy(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                TIMEOUT,
            );
            let owner: Result<(String,), _> =
                bus.method_call("org.freedesktop.DBus", "GetNameOwner", (player.name,));
            let proxy = self
                .connection
                .with_proxy(player.owner.clone(), PATH, TIMEOUT);
            let status = proxy.get::<String>(API, "PlaybackStatus").ok();
            if self.connection.process(Duration::ZERO).is_err() {
                return;
            }
            let allowed = player.policy.lock().unwrap().resume(
                owner.is_ok_and(|(owner,)| owner == player.owner),
                status.as_deref().unwrap_or("Unknown"),
                !crate::session_lifecycle::capture_blocked() && ACTIVE.load(Ordering::Acquire) == 0,
            );
            if allowed {
                let _: Result<(), _> = proxy.method_call(API, "Play", ());
            }
        }
    }
}
fn run(rx: mpsc::Receiver<Lease>) {
    let mut leases = Vec::new();
    let mut batch: Option<Batch> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(lease) => leases.push(lease),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(batch) = batch {
                    batch.restore();
                }
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        leases.extend(rx.try_iter());
        leases.retain(Lease::live);
        if leases.is_empty() {
            if ACTIVE.load(Ordering::Acquire) == 0 {
                if let Some(batch) = batch.take() {
                    batch.restore();
                }
            }
        } else if batch.is_none() {
            batch = Batch::pause(&leases);
        }
        if let Some(current) = &batch {
            if !current.pump() {
                batch = None;
            }
        }
        // No session bus or players is non-fatal. Avoid rapid retry on absence.
        if batch.is_none() && !leases.is_empty() {
            std::thread::park_timeout(Duration::from_millis(200));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_our_pause_on_the_same_unchanged_owner_can_resume() {
        for status in ["Paused", "Stopped", "Unknown"] {
            assert!(!eligible(status, true, true));
        }
        assert!(!eligible("Playing", false, true));
        assert!(!eligible("Playing", true, false));
        assert!(eligible("Playing", true, true));
        let mut policy = PausePolicy::pending();
        assert!(!policy.resume(true, "Paused", true));
        policy.acknowledged = true;
        policy.changed(Some("Paused"), false);
        assert!(policy.resume(true, "Paused", true));
        assert!(!policy.resume(false, "Paused", true));
        assert!(!policy.resume(true, "Playing", true));
        assert!(!policy.resume(true, "Paused", false));
        policy.changed(Some("Playing"), false);
        policy.changed(Some("Paused"), false);
        assert!(!policy.resume(true, "Paused", true));
        let mut rebound = PausePolicy::pending();
        rebound.acknowledged = true;
        rebound.owner_changed(
            "org.mpris.MediaPlayer2.test",
            ":1.1",
            "",
            "org.mpris.MediaPlayer2.test",
            ":1.1",
        );
        assert!(
            !rebound.resume(true, "Paused", true),
            "reacquiring a name does not restore an old media lease"
        );
        let mut policy = PausePolicy::pending();
        policy.acknowledged = true;
        policy.changed(None, true);
        assert!(!policy.resume(true, "Paused", true));
    }
    #[test]
    fn cancelled_short_and_overlapping_capture_leases_do_not_restart_recordings() {
        let active = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let lease = Lease {
            active: Arc::downgrade(&active),
            stop: Arc::downgrade(&stop),
        };
        assert!(lease.live());
        stop.store(true, Ordering::Release);
        assert!(!lease.live());
        let next_stop = Arc::new(AtomicBool::new(false));
        let next = Lease {
            active: Arc::downgrade(&active),
            stop: Arc::downgrade(&next_stop),
        };
        let leases = [lease, next];
        assert!(leases.iter().any(Lease::live));
        drop(active);
        assert!(!leases.iter().any(Lease::live));
    }
}
