use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openless_core::{BackendError, BackendErrorCode};

/// Cross-channel dedupe window for concurrent hotkey listeners.
///
/// fcitx5, the XDG portal and pure-X11 `XGrabKey` may now all stay armed at
/// once (see runtime `hotkeys.rs`), so one physical press can legitimately
/// arrive twice — once per channel that can see it. Any event whose identity
/// repeats inside this window is treated as the same press and dropped.
/// 120ms comfortably covers compositor/IME delivery skew while staying well
/// below human double-tap latency for toggle dictation.
pub const HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW: Duration = Duration::from_millis(120);

/// Dedupe identity for a [`LinuxHotkeyEvent`], normalised across channels:
/// press ids differ per channel (each listener mints its own) and portal
/// events carry symbol/states `0`, so identity is the *action*, except
/// style packs which are distinguished by their binding.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HotkeyDedupeKey {
    DictationPressed,
    DictationReleased,
    DictationCombined,
    QaPressed,
    QuickNotePressed,
    SelectionPolishPressed,
    TranslationPressed { pressed: bool },
    SwitchStylePressed,
    SkipAutoStylePressed,
    OpenAppPressed,
    LessComputerPressed,
    LessComputerReleased,
    LessComputerCombined,
    LessComputerPanelPressed,
    LessComputerQuickPressed,
    StylePackPressed { symbol: u32, states: u32 },
}

impl HotkeyDedupeKey {
    pub fn of(event: &LinuxHotkeyEvent) -> Self {
        match *event {
            LinuxHotkeyEvent::DictationPressed { .. } => Self::DictationPressed,
            LinuxHotkeyEvent::DictationReleased { .. } => Self::DictationReleased,
            LinuxHotkeyEvent::DictationCombined { .. } => Self::DictationCombined,
            LinuxHotkeyEvent::QaPressed => Self::QaPressed,
            LinuxHotkeyEvent::QuickNotePressed => Self::QuickNotePressed,
            LinuxHotkeyEvent::SelectionPolishPressed => Self::SelectionPolishPressed,
            LinuxHotkeyEvent::TranslationPressed { pressed, .. } => {
                Self::TranslationPressed { pressed }
            }
            LinuxHotkeyEvent::SwitchStylePressed => Self::SwitchStylePressed,
            LinuxHotkeyEvent::SkipAutoStylePressed => Self::SkipAutoStylePressed,
            LinuxHotkeyEvent::OpenAppPressed => Self::OpenAppPressed,
            LinuxHotkeyEvent::LessComputerPressed { .. } => Self::LessComputerPressed,
            LinuxHotkeyEvent::LessComputerReleased { .. } => Self::LessComputerReleased,
            LinuxHotkeyEvent::LessComputerCombined { .. } => Self::LessComputerCombined,
            LinuxHotkeyEvent::LessComputerPanelPressed => Self::LessComputerPanelPressed,
            LinuxHotkeyEvent::LessComputerQuickPressed => Self::LessComputerQuickPressed,
            LinuxHotkeyEvent::StylePackPressed { symbol, states } => {
                Self::StylePackPressed { symbol, states }
            }
        }
    }
}

/// Short-window cross-channel deduplicator shared by every Linux dispatch
/// surface (runtime hotkey thread, `LinuxHost::dispatch_hotkey_event`).
/// `accept` returns `false` for a repeat of the same event identity seen
/// within [`HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW`]. Only *accepted* events
/// refresh the stamp, so a burst of duplicates cannot extend the window and
/// swallow a genuine rapid re-press.
#[derive(Default)]
pub struct LinuxHotkeyDeduplicator {
    seen: HashMap<HotkeyDedupeKey, Instant>,
}

impl LinuxHotkeyDeduplicator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn accept(&mut self, event: &LinuxHotkeyEvent, at: Instant) -> bool {
        self.accept_key(HotkeyDedupeKey::of(event), at)
    }

    pub fn accept_key(&mut self, key: HotkeyDedupeKey, at: Instant) -> bool {
        // Opportunistically drop long-dead stamps so a session-long
        // dispatcher does not accumulate one entry per distinct key forever
        // (the key space is tiny, but this keeps the invariant obvious).
        self.seen
            .retain(|_, stamp| at.saturating_duration_since(*stamp) < HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW);
        if self
            .seen
            .get(&key)
            .is_some_and(|stamp| at.saturating_duration_since(*stamp) < HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW)
        {
            return false;
        }
        self.seen.insert(key, at);
        true
    }
}

/// Process-wide default deduplicator slot. `LinuxHost` owns one instance for
/// its own dispatch path; the text-access layer registers the runtime's
/// `TextAccess` here so the default host-context/edit-observation adapters
/// can fall back from fcitx5 surrounding text to AT-SPI cursor reads.
/// (The slot itself lives in `text_access.rs`; this type is re-exported
/// from the crate root alongside it.)
pub type SharedHotkeyDeduplicator = Arc<Mutex<LinuxHotkeyDeduplicator>>;

pub fn shared_hotkey_deduplicator() -> SharedHotkeyDeduplicator {
    Arc::new(Mutex::new(LinuxHotkeyDeduplicator::default()))
}

#[cfg(any(target_os = "linux", test))]
static NEXT_PRESS_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct HotkeyPressIds {
    dictation: std::sync::atomic::AtomicU64,
    less_computer: std::sync::atomic::AtomicU64,
    trigger_symbol: std::sync::atomic::AtomicU32,
    less_computer_trigger_symbol: std::sync::atomic::AtomicU32,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn next_press_id() -> u64 {
    NEXT_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxHotkeyEvent {
    DictationPressed {
        symbol: u32,
        states: u32,
        press_id: u64,
        at: std::time::Instant,
    },
    DictationReleased {
        symbol: u32,
        states: u32,
        press_id: u64,
        at: std::time::Instant,
    },
    DictationCombined {
        symbol: u32,
        states: u32,
        press_id: u64,
        at: std::time::Instant,
    },
    QaPressed,
    QuickNotePressed,
    SelectionPolishPressed,
    TranslationPressed {
        symbol: u32,
        states: u32,
        pressed: bool,
    },
    SwitchStylePressed,
    SkipAutoStylePressed,
    OpenAppPressed,
    LessComputerPressed {
        press_id: u64,
        at: std::time::Instant,
    },
    LessComputerReleased {
        press_id: u64,
        at: std::time::Instant,
    },
    LessComputerCombined {
        press_id: u64,
        at: std::time::Instant,
    },
    LessComputerPanelPressed,
    LessComputerQuickPressed,
    StylePackPressed {
        symbol: u32,
        states: u32,
    },
}

pub struct Fcitx5HotkeyListener {
    receiver: Mutex<std::sync::mpsc::Receiver<LinuxHotkeyEvent>>,
    error: Arc<Mutex<Option<BackendError>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    #[cfg(target_os = "linux")]
    stop: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(target_os = "linux")]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Fcitx5HotkeyListener {
    pub fn start() -> Result<Self, BackendError> {
        #[cfg(target_os = "linux")]
        {
            start_linux_listener()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "fcitx5 hotkey listener is only available on Linux",
            ))
        }
    }

    pub fn set_waker(&self, thread: std::thread::Thread) {
        *self.waker.lock().expect("hotkey waker lock poisoned") = Some(thread);
    }

    pub fn drain(&self, mut apply: impl FnMut(LinuxHotkeyEvent)) -> usize {
        let receiver = self
            .receiver
            .lock()
            .expect("fcitx5 hotkey receiver lock poisoned");
        let mut count = 0;
        while let Ok(event) = receiver.try_recv() {
            count += 1;
            apply(event);
        }
        count
    }

    pub fn take_error(&self) -> Option<BackendError> {
        self.error
            .lock()
            .expect("fcitx5 hotkey error lock poisoned")
            .take()
    }
}

#[cfg(target_os = "linux")]
impl Drop for Fcitx5HotkeyListener {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn start_linux_listener() -> Result<Fcitx5HotkeyListener, BackendError> {
    use std::sync::atomic::AtomicBool;

    let (event_tx, event_rx) = std::sync::mpsc::channel();
    let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let error = Arc::new(Mutex::new(None));
    let stop_for_thread = Arc::clone(&stop);
    let error_for_thread = Arc::clone(&error);
    let waker = Arc::new(Mutex::new(None));
    let waker_for_thread = Arc::clone(&waker);
    let thread = std::thread::Builder::new()
        .name("openless-fcitx5-hotkeys".to_string())
        .spawn(move || {
            run_listener(
                event_tx,
                startup_tx,
                stop_for_thread,
                error_for_thread,
                waker_for_thread,
            );
        })
        .map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to spawn fcitx5 hotkey listener: {error}"),
            )
        })?;
    match startup_rx.recv() {
        Ok(Ok(())) => Ok(Fcitx5HotkeyListener {
            receiver: Mutex::new(event_rx),
            error,
            waker,
            stop,
            thread: Some(thread),
        }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(error) => {
            let _ = thread.join();
            Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("fcitx5 hotkey listener exited during startup: {error}"),
            ))
        }
    }
}

#[cfg(target_os = "linux")]
fn run_listener(
    events: std::sync::mpsc::Sender<LinuxHotkeyEvent>,
    startup: std::sync::mpsc::SyncSender<Result<(), BackendError>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    error: Arc<Mutex<Option<BackendError>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
) {
    let connection = match dbus::blocking::SyncConnection::new_session() {
        Ok(connection) => connection,
        Err(dbus_error) => {
            let _ = startup.send(Err(dbus_backend_error(dbus_error)));
            return;
        }
    };
    let press_ids = Arc::new(HotkeyPressIds::default());
    let owner_ids = Arc::clone(&press_ids);
    let owner_events = events.clone();
    let owner_waker = Arc::clone(&waker);
    let owner_rule =
        dbus::message::MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
            .with_sender("org.freedesktop.DBus")
            .with_path("/org/freedesktop/DBus");
    let owner_match = match connection.add_match(
        owner_rule,
        move |(name, old, new): (String, String, String), _, _| {
            if name == crate::fcitx5::DESTINATION && old != new {
                let press_id = owner_ids
                    .dictation
                    .swap(0, std::sync::atomic::Ordering::AcqRel);
                if press_id != 0 {
                    let _=owner_events.send(LinuxHotkeyEvent::DictationCombined{symbol:0,states:0,press_id,at:std::time::Instant::now()});
                    let _ = owner_events.send(LinuxHotkeyEvent::DictationReleased {
                        symbol: 0,
                        states: 0,
                        press_id,
                        at: std::time::Instant::now(),
                    });
                }
                let less_computer_press_id = owner_ids
                    .less_computer
                    .swap(0, std::sync::atomic::Ordering::AcqRel);
                if less_computer_press_id != 0 {
                    let _=owner_events.send(LinuxHotkeyEvent::LessComputerCombined{press_id:less_computer_press_id,at:std::time::Instant::now()});
                    let _ = owner_events.send(LinuxHotkeyEvent::LessComputerReleased {
                        press_id: less_computer_press_id,
                        at: std::time::Instant::now(),
                    });
                }
                let _=owner_events.send(LinuxHotkeyEvent::TranslationPressed{symbol:0,states:0,pressed:false});
                if let Some(thread) = owner_waker
                    .lock()
                    .expect("hotkey waker lock poisoned")
                    .as_ref()
                {
                    thread.unpark();
                }
            }
            true
        },
    ) {
        Ok(token) => token,
        Err(error) => {
            let _ = startup.send(Err(dbus_backend_error(error)));
            return;
        }
    };
    let rule = match dbus::message::MatchRule::parse(&format!(
        "type='signal',sender='{}',path='{}',interface='{}'",
        crate::fcitx5::DESTINATION,
        crate::fcitx5::OBJECT_PATH,
        crate::fcitx5::INTERFACE
    )) {
        Ok(rule) => rule.static_clone(),
        Err(parse_error) => {
            let _ = startup.send(Err(BackendError::new(
                BackendErrorCode::Internal,
                format!("invalid fcitx5 hotkey signal rule: {parse_error}"),
            )));
            return;
        }
    };
    let stop_for_match = Arc::clone(&stop);
    let waker_for_match = Arc::clone(&waker);
    let signal_match =
        match connection.add_match(rule, move |args: (u32, u32, bool), _, message| {
            let member = message
                .member()
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            if let Some(event) = event_from_signal(
                &member,
                args.0,
                args.1,
                args.2,
                std::time::Instant::now(),
                &press_ids,
            ) {
                if events.send(event).is_err() {
                    stop_for_match.store(true, std::sync::atomic::Ordering::Release);
                    return false;
                }
                if let Some(thread) = waker_for_match
                    .lock()
                    .expect("hotkey waker lock poisoned")
                    .as_ref()
                {
                    thread.unpark();
                }
            }
            true
        }) {
            Ok(signal_match) => signal_match,
            Err(dbus_error) => {
                let _ = startup.send(Err(dbus_backend_error(dbus_error)));
                return;
            }
        };
    if startup.send(Ok(())).is_err() {
        return;
    }

    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        if let Err(dbus_error) = connection.process(std::time::Duration::from_millis(250)) {
            *error.lock().expect("fcitx5 hotkey error lock poisoned") =
                Some(dbus_backend_error(dbus_error));
            if let Some(thread) = waker.lock().expect("hotkey waker lock poisoned").as_ref() {
                thread.unpark();
            }
            break;
        }
    }
    let _ = connection.remove_match(signal_match);
    let _ = connection.remove_match(owner_match);
}

#[cfg(any(target_os = "linux", test))]
fn event_from_signal(
    member: &str,
    symbol: u32,
    states: u32,
    is_press: bool,
    at: std::time::Instant,
    press_ids: &HotkeyPressIds,
) -> Option<LinuxHotkeyEvent> {
    match (member, is_press) {
        ("DictationKeyEvent", true) => {
            let press_id = match press_ids
                .dictation
                .load(std::sync::atomic::Ordering::Acquire)
            {
                0 => {
                    let press_id = next_press_id();
                    press_ids
                        .trigger_symbol
                        .store(symbol, std::sync::atomic::Ordering::Relaxed);
                    press_ids
                        .dictation
                        .store(press_id, std::sync::atomic::Ordering::Release);
                    press_id
                }
                _ => return None, // Auto-repeat while this physical press is held.
            };
            Some(LinuxHotkeyEvent::DictationPressed {
                symbol,
                states,
                press_id,
                at,
            })
        }
        ("DictationKeyEvent", false) => Some(LinuxHotkeyEvent::DictationReleased {
            symbol,
            states,
            press_id: press_ids
                .dictation
                .swap(0, std::sync::atomic::Ordering::AcqRel),
            at,
        }),
        ("DictationKeyCombined", true) => {
            let press_id = press_ids.dictation.load(std::sync::atomic::Ordering::Acquire);
            // Older Fcitx addons synthesize Combined(trigger) + Released on
            // focus loss. Only a different key constitutes a real chord.
            let trigger = press_ids.trigger_symbol.load(std::sync::atomic::Ordering::Relaxed);
            if press_id == 0 || symbol == trigger {
                return None;
            }
            Some(LinuxHotkeyEvent::DictationCombined {
                symbol,
                states,
                press_id,
                at,
            })
        }
        ("QaShortcutEvent", true) => Some(LinuxHotkeyEvent::QaPressed),
        ("QuickNoteEvent", true) => Some(LinuxHotkeyEvent::QuickNotePressed),
        ("SelectionPolishEvent", true) => Some(LinuxHotkeyEvent::SelectionPolishPressed),
        ("TranslationModifierEvent", pressed) => Some(LinuxHotkeyEvent::TranslationPressed {
            symbol,
            states,
            pressed,
        }),
        ("SwitchStyleEvent", true) => Some(LinuxHotkeyEvent::SwitchStylePressed),
        ("SkipAutoStyleEvent", true) => Some(LinuxHotkeyEvent::SkipAutoStylePressed),
        ("OpenAppEvent", true) => Some(LinuxHotkeyEvent::OpenAppPressed),
        ("LessComputerEvent", true) => {
            let press_id = match press_ids
                .less_computer
                .load(std::sync::atomic::Ordering::Acquire)
            {
                0 => {
                    let press_id = next_press_id();
                    press_ids
                        .less_computer_trigger_symbol
                        .store(symbol, std::sync::atomic::Ordering::Relaxed);
                    press_ids
                        .less_computer
                        .store(press_id, std::sync::atomic::Ordering::Release);
                    press_id
                }
                _ => return None,
            };
            Some(LinuxHotkeyEvent::LessComputerPressed { press_id, at })
        }
        ("LessComputerEvent", false) => Some(LinuxHotkeyEvent::LessComputerReleased {
            press_id: press_ids
                .less_computer
                .swap(0, std::sync::atomic::Ordering::AcqRel),
            at,
        }),
        ("LessComputerCombinedEvent", true) => {
            let press_id = press_ids
                .less_computer
                .load(std::sync::atomic::Ordering::Acquire);
            let trigger = press_ids
                .less_computer_trigger_symbol
                .load(std::sync::atomic::Ordering::Relaxed);
            if press_id == 0 || symbol == trigger {
                return None;
            }
            Some(LinuxHotkeyEvent::LessComputerCombined { press_id, at })
        }
        ("LessComputerPanelEvent", true) => Some(LinuxHotkeyEvent::LessComputerPanelPressed),
        ("LessComputerQuickEvent", true) => Some(LinuxHotkeyEvent::LessComputerQuickPressed),
        ("StylePackHotkeyEvent", true) => {
            Some(LinuxHotkeyEvent::StylePackPressed { symbol, states })
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn dbus_backend_error(error: dbus::Error) -> BackendError {
    BackendError::new(
        BackendErrorCode::Platform,
        format!("fcitx5 hotkey DBus listener failed: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_channel_dedupe_swallows_the_second_channel_within_120ms() {
        let start = Instant::now();
        let mut dedupe = LinuxHotkeyDeduplicator::default();
        let press = |press_id| LinuxHotkeyEvent::DictationPressed {
            symbol: 0,
            states: 0,
            press_id,
            at: start,
        };
        // fcitx5 press accepted; the identical portal/X11 press (different
        // press_id) 80ms later is the same physical key -> dropped.
        assert!(dedupe.accept(&press(1), start));
        assert!(!dedupe.accept(&press(2), start + Duration::from_millis(80)));
        // A rejected duplicate must not extend the window: a genuine press
        // just past 120ms from the *accepted* stamp still passes.
        assert!(dedupe.accept(&press(3), start + HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW + Duration::from_millis(1)));
        // Release/Combined are distinct identities and are never swallowed
        // by a press stamp (hold-to-talk needs its release edge).
        let release = LinuxHotkeyEvent::DictationReleased {
            symbol: 0,
            states: 0,
            press_id: 3,
            at: start,
        };
        assert!(dedupe.accept(&release, start + Duration::from_millis(90)));
        assert!(!dedupe.accept(&release, start + Duration::from_millis(100)));
    }

    #[test]
    fn cross_channel_dedupe_keys_are_channel_independent() {
        let at = Instant::now();
        // Portal (symbol/states 0) and fcitx5 (real symbol) style-pack events
        // for the same binding collapse; a different binding does not.
        let portal = LinuxHotkeyEvent::StylePackPressed { symbol: 0x31, states: 12 };
        assert_eq!(HotkeyDedupeKey::of(&portal), HotkeyDedupeKey::of(&portal));
        let mut dedupe = LinuxHotkeyDeduplicator::default();
        assert!(dedupe.accept(&portal, at));
        assert!(!dedupe.accept(&portal, at + Duration::from_millis(10)));
        assert!(dedupe.accept(
            &LinuxHotkeyEvent::StylePackPressed { symbol: 0x32, states: 12 },
            at + Duration::from_millis(10)
        ));
        assert!(dedupe.accept(&LinuxHotkeyEvent::QaPressed, at + Duration::from_millis(10)));
    }

    #[test]
    fn private_bus_filters_senders_and_survives_owner_replacement() {
        let status = std::process::Command::new("dbus-run-session")
            .arg("--")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hotkeys::tests::private_bus_owner_child",
                "--nocapture",
            ])
            .env("OPENLESS_TEST_HOTKEY_OWNER", "1")
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn private_bus_owner_child() {
        if std::env::var_os("OPENLESS_TEST_HOTKEY_OWNER").is_none() {
            return;
        }
        use dbus::channel::Sender;
        let owner = dbus::blocking::SyncConnection::new_session().unwrap();
        owner
            .request_name(crate::fcitx5::DESTINATION, false, true, false)
            .unwrap();
        let other = dbus::blocking::SyncConnection::new_session().unwrap();
        let listener = Fcitx5HotkeyListener::start().unwrap();
        listener.set_waker(std::thread::current());
        let emit = |connection: &dbus::blocking::SyncConnection, path: &str, pressed| {
            connection
                .send(
                    dbus::Message::new_signal(path, crate::fcitx5::INTERFACE, "DictationKeyEvent")
                        .unwrap()
                        .append3(1u32, 2u32, pressed),
                )
                .unwrap();
        };
        emit(&other, crate::fcitx5::OBJECT_PATH, true);
        emit(&owner, "/wrong_path", true);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(
            listener.drain(|_| panic!("untrusted signal was delivered")),
            0
        );
        let pending = std::cell::RefCell::new(std::collections::VecDeque::new());
        let next = || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            loop {
                if let Some(event) = pending.borrow_mut().pop_front() {
                    return event;
                }
                listener.drain(|event| pending.borrow_mut().push_back(event));
                if pending.borrow().is_empty() {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "missing private-bus event"
                    );
                    std::thread::park_timeout(std::time::Duration::from_millis(20));
                }
            }
        };
        emit(&owner, crate::fcitx5::OBJECT_PATH, true);
        let LinuxHotkeyEvent::DictationPressed {
            press_id: first, ..
        } = next()
        else {
            panic!("expected trusted press")
        };
        owner.release_name(crate::fcitx5::DESTINATION).unwrap();
        assert!(matches!(next(),LinuxHotkeyEvent::DictationCombined{press_id,..} if press_id==first));
        assert!(
            matches!(next(), LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id==first)
        );
        assert!(matches!(next(),LinuxHotkeyEvent::TranslationPressed{pressed:false,..}));
        other
            .request_name(crate::fcitx5::DESTINATION, false, true, false)
            .unwrap();
        assert!(matches!(next(),LinuxHotkeyEvent::TranslationPressed{pressed:false,..}));
        emit(&other, crate::fcitx5::OBJECT_PATH, true);
        assert!(
            matches!(next(), LinuxHotkeyEvent::DictationPressed { press_id, .. } if press_id!=0 && press_id!=first)
        );
        emit(&owner, crate::fcitx5::OBJECT_PATH, false);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(
            listener.drain(|_| panic!("former owner signal was delivered")),
            0
        );
    }

    #[test]
    fn signal_protocol_maps_press_release_and_action_events() {
        let at = std::time::Instant::now();
        let press_ids = HotkeyPressIds::default();
        let pressed = event_from_signal("DictationKeyEvent", 1, 2, true, at, &press_ids)
            .expect("dictation press");
        let LinuxHotkeyEvent::DictationPressed { press_id, .. } = pressed else {
            panic!("expected dictation press")
        };
        assert_ne!(press_id, 0);
        for member in ["DictationKeyEvent", "DictationKeyCombined"] {
            assert_eq!(event_from_signal(member, 1, 2, true, at, &press_ids), None);
        }
        assert!(matches!(
            event_from_signal("DictationKeyCombined", 3, 2, true, at, &press_ids),
            Some(LinuxHotkeyEvent::DictationCombined {
                press_id: combined_press_id,
                ..
            }) if combined_press_id == press_id
        ));
        assert_eq!(
            event_from_signal("DictationKeyEvent", 1, 2, false, at, &press_ids),
            Some(LinuxHotkeyEvent::DictationReleased {
                symbol: 1,
                states: 2,
                press_id,
                at,
            })
        );
        assert_eq!(
            event_from_signal("DictationKeyCombined", 1, 2, true, at, &press_ids),
            None
        );
        assert_eq!(
            event_from_signal("QaShortcutEvent", 0, 0, true, at, &press_ids),
            Some(LinuxHotkeyEvent::QaPressed)
        );
        assert_eq!(
            event_from_signal("SwitchStyleEvent", 11, 12, true, at, &press_ids),
            Some(LinuxHotkeyEvent::SwitchStylePressed)
        );
        assert_eq!(
            event_from_signal("OpenAppEvent", 13, 14, true, at, &press_ids),
            Some(LinuxHotkeyEvent::OpenAppPressed)
        );
        assert_eq!(
            event_from_signal("StylePackHotkeyEvent", 15, 16, true, at, &press_ids),
            Some(LinuxHotkeyEvent::StylePackPressed {
                symbol: 15,
                states: 16,
            })
        );
        assert_eq!(
            event_from_signal("Unknown", 0, 0, true, at, &press_ids),
            None
        );
        assert_eq!(
            event_from_signal("QaShortcutEvent", 0, 0, false, at, &press_ids),
            None
        );
        assert!(matches!(
            event_from_signal("TranslationModifierEvent", 0xffe1, 1, true, at, &press_ids),
            Some(LinuxHotkeyEvent::TranslationPressed { pressed: true, .. })
        ));
        assert!(matches!(
            event_from_signal("TranslationModifierEvent", 0xffe1, 0, false, at, &press_ids),
            Some(LinuxHotkeyEvent::TranslationPressed { pressed: false, .. })
        ));
        let lc_press_ids = HotkeyPressIds::default();
        let lc_pressed = event_from_signal("LessComputerEvent", 7, 0, true, at, &lc_press_ids)
            .expect("less computer press");
        let LinuxHotkeyEvent::LessComputerPressed { press_id: lc_id, .. } = lc_pressed else {
            panic!("expected less computer press")
        };
        assert_ne!(lc_id, 0);
        assert_eq!(event_from_signal("LessComputerEvent", 7, 0, true, at, &lc_press_ids), None);
        assert!(matches!(
            event_from_signal("LessComputerCombinedEvent", 8, 0, true, at, &lc_press_ids),
            Some(LinuxHotkeyEvent::LessComputerCombined { press_id, .. }) if press_id == lc_id
        ));
        assert_eq!(event_from_signal("LessComputerCombinedEvent", 7, 0, true, at, &lc_press_ids), None);
        assert_eq!(
            event_from_signal("LessComputerEvent", 7, 0, false, at, &lc_press_ids),
            Some(LinuxHotkeyEvent::LessComputerReleased { press_id: lc_id, at })
        );
        assert_eq!(
            event_from_signal("LessComputerPanelEvent", 9, 0, true, at, &lc_press_ids),
            Some(LinuxHotkeyEvent::LessComputerPanelPressed)
        );
        assert_eq!(
            event_from_signal("LessComputerQuickEvent", 10, 0, true, at, &lc_press_ids),
            Some(LinuxHotkeyEvent::LessComputerQuickPressed)
        );
    }
}
