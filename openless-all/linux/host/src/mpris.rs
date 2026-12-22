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
fn needs_pause(mute_requested: bool, muted: bool, stopped: bool) -> bool {
    mute_requested && !muted && !stopped
}
impl MediaLease {
    pub(crate) fn start(stop: &Arc<AtomicBool>, mute_requested: bool, muted: bool) -> Option<Self> {
        // The preference requests output muting, not a second playback action.
        if !needs_pause(mute_requested, muted, stop.load(Ordering::Acquire)) {
            return None;
        }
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
    fn properties_changed(&mut self, properties: &dbus::arg::PropMap, invalidated: &[String]) {
        // A pause can refresh transport buttons in the same signal or separately.
        // Never ignore metadata, invalidations or a second playback transition.
        let other = !invalidated.is_empty()
            || properties.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "PlaybackStatus"
                        | "Position"
                        | "CanPlay"
                        | "CanPause"
                        | "CanSeek"
                        | "CanGoNext"
                        | "CanGoPrevious"
                )
            });
        if other || properties.contains_key("PlaybackStatus") {
            let status =
                dbus::arg::prop_cast::<String>(properties, "PlaybackStatus").map(String::as_str);
            self.changed(status, other);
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
        // Each player's NameOwnerChanged handler shares the same match rule.
        connection.set_signal_match_mode(true);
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
                            changes
                                .lock()
                                .unwrap()
                                .properties_changed(&properties, &invalidated);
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
            // Recheck after installing watches: a user may already have paused.
            if proxy.get::<String>(API, "PlaybackStatus").ok().as_deref() != Some("Playing") {
                continue;
            }
            if !leases.iter().any(Lease::live) {
                break;
            }
            let paused: Result<(), _> = proxy.method_call(API, "Pause", ());
            if paused.is_ok()
                && confirm_pause(
                    |timeout| connection.process(timeout).is_ok(),
                    || proxy.get::<String>(API, "PlaybackStatus").ok().as_deref() == Some("Paused"),
                )
            {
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
    fn restore(mut self) -> Option<Self> {
        self.connection.process(Duration::ZERO).ok()?;
        while let Some(player) = self.players.last() {
            let bus = self.connection.with_proxy(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                TIMEOUT,
            );
            let owner: Result<(String,), _> = bus.method_call(
                "org.freedesktop.DBus",
                "GetNameOwner",
                (player.name.as_str(),),
            );
            let proxy = self
                .connection
                .with_proxy(player.owner.clone(), PATH, TIMEOUT);
            let status = proxy.get::<String>(API, "PlaybackStatus").ok();
            if !drain_signals(|| self.connection.process(Duration::ZERO)) {
                return None;
            }
            // A new capture can start during the blocking owner/status reads.
            // Keep the watches and only the players not yet handled.
            if ACTIVE.load(Ordering::Acquire) != 0 {
                return Some(self);
            }
            let allowed = player.policy.lock().unwrap().resume(
                owner.is_ok_and(|(owner,)| owner == player.owner),
                status.as_deref().unwrap_or("Unknown"),
                !crate::session_lifecycle::capture_blocked(),
            );
            if allowed {
                let _: Result<(), _> = proxy.method_call(API, "Play", ());
            }
            self.players.pop();
        }
        None
    }
}
// Once sent, Pause can take effect even after capture stops. Only the deadline
// and connection health bound confirmation, not the recording lease.
fn confirm_pause(mut pump: impl FnMut(Duration) -> bool, mut paused: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(300);
    let mut timeout = Duration::ZERO;
    while pump(timeout) {
        if paused() {
            return true;
        }
        if Instant::now() >= deadline {
            break;
        }
        timeout = Duration::from_millis(20);
    }
    false
}
// Blocking property reads can queue a burst including a manual Play → Pause.
// Fail closed on bus errors or sustained signal floods.
fn drain_signals<E>(mut process: impl FnMut() -> Result<bool, E>) -> bool {
    for _ in 0..256 {
        match process() {
            Ok(false) => return true,
            Ok(true) => (),
            Err(_) => return false,
        }
    }
    false
}
fn run(rx: mpsc::Receiver<Lease>) {
    let mut leases = Vec::new();
    let mut batch: Option<Batch> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(lease) => leases.push(lease),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(batch) = batch {
                    let _ = batch.restore();
                }
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        leases.extend(rx.try_iter());
        leases.retain(Lease::live);
        if leases.is_empty() {
            if ACTIVE.load(Ordering::Acquire) == 0 {
                batch = batch.take().and_then(Batch::restore);
            }
        } else if batch.is_none() {
            batch = Batch::pause(&leases);
        }
        if let Some(current) = &batch {
            if !current.pump() {
                batch = None;
            }
        }
        if batch.is_none() && !leases.is_empty() {
            std::thread::park_timeout(Duration::from_millis(200));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_or_already_muted_capture_never_starts_a_player_worker() {
        assert!(!needs_pause(false, false, false));
        assert!(!needs_pause(true, true, false));
        assert!(!needs_pause(true, false, true));
        assert!(needs_pause(true, false, false));
    }
    #[test]
    fn stop_does_not_abandon_an_in_flight_pause() {
        let stop = AtomicBool::new(false);
        let mut waits = Vec::new();
        assert!(confirm_pause(
            |timeout| {
                waits.push(timeout);
                true
            },
            || stop.swap(true, Ordering::AcqRel)
        ));
        assert_eq!(waits, [Duration::ZERO, Duration::from_millis(20)]);
        assert!(!confirm_pause(|_| false, || true));
    }
    #[test]
    fn transport_refresh_is_not_another_pause_or_track_change() {
        use dbus::arg::{PropMap, Variant};
        let mut props = PropMap::new();
        props.insert("CanPlay".into(), Variant(Box::new(true)));
        props.insert("Position".into(), Variant(Box::new(123_i64)));
        let mut policy = PausePolicy::pending();
        policy.properties_changed(&props, &[]);
        props.insert(
            "PlaybackStatus".into(),
            Variant(Box::new(String::from("Paused"))),
        );
        policy.properties_changed(&props, &[]);
        policy.acknowledged = true;
        assert!(policy.resume(true, "Paused", true));
        policy.properties_changed(&props, &[]);
        assert!(!policy.resume(true, "Paused", true));
        let mut track = PausePolicy::pending();
        track.acknowledged = true;
        props.insert("Metadata".into(), Variant(Box::new(PropMap::new())));
        track.properties_changed(&props, &[]);
        assert!(!track.resume(true, "Paused", true));
    }
    #[test]
    fn queued_manual_intervention_is_not_hidden_by_other_signals() {
        let mut policy = PausePolicy::pending();
        policy.acknowledged = true;
        let mut queue = [None, None, Some("Paused"), Some("Playing"), Some("Paused")].into_iter();
        assert!(drain_signals(|| {
            let Some(event) = queue.next() else {
                return Ok::<_, ()>(false);
            };
            if event.is_some() {
                policy.changed(event, false);
            }
            Ok(true)
        }));
        assert!(!policy.resume(true, "Paused", true));
        assert!(!drain_signals(|| Ok::<_, ()>(true)));
        assert!(!drain_signals(|| Err(())));
    }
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
