use std::sync::{Arc, Mutex};

use openless_core::{BackendError, BackendErrorCode};

#[cfg(any(target_os = "linux", test))]
static NEXT_PRESS_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
struct HotkeyPressIds {
    dictation: std::sync::atomic::AtomicU64,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn next_press_id() -> u64 {
    NEXT_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn synthesize_held_release(
    press_ids: &HotkeyPressIds,
    at: std::time::Instant,
) -> Vec<LinuxHotkeyEvent> {
    let press_id = press_ids
        .dictation
        .swap(0, std::sync::atomic::Ordering::AcqRel);
    if press_id == 0 {
        return Vec::new();
    }
    vec![
        LinuxHotkeyEvent::DictationCombined {
            symbol: 0,
            states: 0,
            press_id,
            at,
        },
        LinuxHotkeyEvent::DictationReleased {
            symbol: 0,
            states: 0,
            press_id,
            at,
        },
        LinuxHotkeyEvent::TranslationPressed {
            at,
            symbol: 0,
            states: 0,
            pressed: false,
        },
    ]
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
    /// A zero symbol on release cancels a pending bare modifier tap
    /// (companion key, adapter loss or focus change).
    TranslationPressed {
        at: std::time::Instant,
        symbol: u32,
        states: u32,
        pressed: bool,
    },
    SwitchStylePressed,
    SkipAutoStylePressed,
    OpenAppPressed,
    RecordingEnterFinish,
    StylePackPressed {
        symbol: u32,
        states: u32,
    },
}

pub struct Fcitx5HotkeyListener {
    receiver: Mutex<std::sync::mpsc::Receiver<(u64, LinuxHotkeyEvent)>>,
    error: Arc<Mutex<Option<BackendError>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    owner: Arc<Mutex<Option<String>>>,
    owner_generation: Arc<std::sync::atomic::AtomicU64>,
    press_ids: Arc<HotkeyPressIds>,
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

    pub fn current_owner(&self) -> Option<String> {
        self.owner
            .lock()
            .expect("fcitx5 owner lock poisoned")
            .clone()
    }

    pub fn owner_generation(&self) -> u64 {
        self.owner_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn release_held(&self) -> Vec<LinuxHotkeyEvent> {
        synthesize_held_release(&self.press_ids, std::time::Instant::now())
    }

    pub fn drain(&self, mut apply: impl FnMut(LinuxHotkeyEvent)) -> usize {
        let receiver = self
            .receiver
            .lock()
            .expect("fcitx5 hotkey receiver lock poisoned");
        let mut count = 0;
        while let Ok((generation, event)) = receiver.try_recv() {
            if generation != self.owner_generation() {
                continue;
            }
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
    use std::sync::atomic::{AtomicBool, AtomicU64};

    let (event_tx, event_rx) = std::sync::mpsc::channel();
    let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let error = Arc::new(Mutex::new(None));
    let stop_for_thread = Arc::clone(&stop);
    let error_for_thread = Arc::clone(&error);
    let waker = Arc::new(Mutex::new(None));
    let waker_for_thread = Arc::clone(&waker);
    let owner = Arc::new(Mutex::new(None));
    let owner_for_thread = Arc::clone(&owner);
    let owner_generation = Arc::new(AtomicU64::new(0));
    let owner_generation_for_thread = Arc::clone(&owner_generation);
    let press_ids = Arc::new(HotkeyPressIds::default());
    let press_ids_for_thread = Arc::clone(&press_ids);
    let thread = std::thread::Builder::new()
        .name("openless-fcitx5-hotkeys".to_string())
        .spawn(move || {
            run_listener(
                event_tx,
                startup_tx,
                stop_for_thread,
                error_for_thread,
                waker_for_thread,
                owner_for_thread,
                owner_generation_for_thread,
                press_ids_for_thread,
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
            owner,
            owner_generation,
            press_ids,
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
#[allow(clippy::too_many_arguments)]
fn run_listener(
    events: std::sync::mpsc::Sender<(u64, LinuxHotkeyEvent)>,
    startup: std::sync::mpsc::SyncSender<Result<(), BackendError>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    error: Arc<Mutex<Option<BackendError>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    owner: Arc<Mutex<Option<String>>>,
    owner_generation: Arc<std::sync::atomic::AtomicU64>,
    press_ids: Arc<HotkeyPressIds>,
) {
    use dbus::blocking::BlockingSender;

    let Ok(address) = std::env::var("DBUS_SESSION_BUS_ADDRESS") else {
        let _ = startup.send(Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "Desktop session bus unavailable",
        )));
        return;
    };
    let connection = match dbus::blocking::SyncConnection::new_address(&address) {
        Ok(connection) => connection,
        Err(dbus_error) => {
            let _ = startup.send(Err(dbus_backend_error(dbus_error)));
            return;
        }
    };
    let owner_ids = Arc::clone(&press_ids);
    let owner_events = events.clone();
    let owner_waker = Arc::clone(&waker);
    let owner_slot = Arc::clone(&owner);
    let owner_gen_for_cb = Arc::clone(&owner_generation);
    let owner_rule =
        dbus::message::MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
            .with_sender("org.freedesktop.DBus")
            .with_path("/org/freedesktop/DBus");
    let owner_match = match connection.add_match(
        owner_rule,
        move |(name, old, new): (String, String, String), _, _| {
            if name == crate::fcitx5::DESTINATION && old != new {
                *owner_slot.lock().expect("fcitx5 owner lock poisoned") =
                    (!new.is_empty()).then_some(new);
                let generation =
                    owner_gen_for_cb.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                let released = synthesize_held_release(&owner_ids, std::time::Instant::now());
                if released.is_empty() {
                    let _ = owner_events.send((
                        generation,
                        LinuxHotkeyEvent::TranslationPressed {
                            at: std::time::Instant::now(),
                            symbol: 0,
                            states: 0,
                            pressed: false,
                        },
                    ));
                } else {
                    for event in released {
                        let _ = owner_events.send((generation, event));
                    }
                }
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
    if let Ok(mut query) = dbus::Message::new_method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
    ) {
        query.set_auto_start(false);
        let query = query.append1(crate::fcitx5::DESTINATION);
        if let Ok(reply) =
            connection.send_with_reply_and_block(query, std::time::Duration::from_millis(150))
        {
            if let Ok(initial_owner) = reply.read1::<String>() {
                if !initial_owner.is_empty()
                    && owner_generation.load(std::sync::atomic::Ordering::Acquire) == 0
                {
                    *owner.lock().expect("fcitx5 owner lock poisoned") = Some(initial_owner);
                    owner_generation.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
            }
        }
    }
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
    let events_for_loop = events.clone();
    let event_generation = Arc::clone(&owner_generation);
    let press_ids_for_loop = Arc::clone(&press_ids);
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
                let generation = event_generation.load(std::sync::atomic::Ordering::Acquire);
                if events.send((generation, event)).is_err() {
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
            *owner.lock().expect("fcitx5 owner lock poisoned") = None;
            let generation = owner_generation.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
            for event in synthesize_held_release(&press_ids_for_loop, std::time::Instant::now()) {
                let _ = events_for_loop.send((generation, event));
            }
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
                        .dictation
                        .store(press_id, std::sync::atomic::Ordering::Release);
                    press_id
                }
                press_id => press_id,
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
        ("DictationKeyCombined", true) => Some(LinuxHotkeyEvent::DictationCombined {
            symbol,
            states,
            press_id: press_ids
                .dictation
                .load(std::sync::atomic::Ordering::Acquire),
            at,
        }),
        ("QaShortcutEvent", true) => Some(LinuxHotkeyEvent::QaPressed),
        ("QuickNoteEvent", true) => Some(LinuxHotkeyEvent::QuickNotePressed),
        ("SelectionPolishEvent", true) => Some(LinuxHotkeyEvent::SelectionPolishPressed),
        ("TranslationModifierEvent", pressed) => Some(LinuxHotkeyEvent::TranslationPressed {
            at,
            symbol,
            states,
            pressed,
        }),
        ("SwitchStyleEvent", true) => Some(LinuxHotkeyEvent::SwitchStylePressed),
        ("SkipAutoStyleEvent", true) => Some(LinuxHotkeyEvent::SkipAutoStylePressed),
        ("OpenAppEvent", true) => Some(LinuxHotkeyEvent::OpenAppPressed),
        ("RecordingEnterFinishEvent", true) => Some(LinuxHotkeyEvent::RecordingEnterFinish),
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
        let initial_owner = listener.current_owner();
        assert_eq!(initial_owner.as_deref(), Some(owner.unique_name().as_ref()));
        let initial_gen = listener.owner_generation();
        assert!(initial_gen >= 1);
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
        assert!(
            matches!(next(),LinuxHotkeyEvent::DictationCombined{press_id,..} if press_id==first)
        );
        assert!(
            matches!(next(), LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id==first)
        );
        assert!(matches!(
            next(),
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
        ));
        assert_eq!(listener.current_owner(), None);
        let after_release_gen = listener.owner_generation();
        assert!(after_release_gen > initial_gen);
        other
            .request_name(crate::fcitx5::DESTINATION, false, true, false)
            .unwrap();
        assert!(matches!(
            next(),
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
        ));
        assert_eq!(
            listener.current_owner().as_deref(),
            Some(other.unique_name().as_ref())
        );
        assert!(listener.owner_generation() > after_release_gen);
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
        assert!(matches!(
            event_from_signal("DictationKeyCombined", 1, 2, true, at, &press_ids),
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
        assert!(matches!(
            event_from_signal("DictationKeyCombined", 1, 2, true, at, &press_ids),
            Some(LinuxHotkeyEvent::DictationCombined { press_id: 0, .. })
        ));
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
            event_from_signal("RecordingEnterFinishEvent", 0xff0d, 0, true, at, &press_ids),
            Some(LinuxHotkeyEvent::RecordingEnterFinish)
        );
        assert_eq!(
            event_from_signal("RecordingEnterFinishEvent", 0xff0d, 0, false, at, &press_ids),
            None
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
    }

    #[test]
    fn synthesize_held_release_emits_cancel_and_release_once() {
        let at = std::time::Instant::now();
        let press_ids = HotkeyPressIds::default();
        assert!(synthesize_held_release(&press_ids, at).is_empty());
        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            event_from_signal("DictationKeyEvent", 1, 2, true, at, &press_ids).unwrap()
        else {
            panic!("expected dictation press");
        };
        let events = synthesize_held_release(&press_ids, at);
        assert_eq!(events.len(), 3);
        assert!(matches!(
            events[0],
            LinuxHotkeyEvent::DictationCombined { press_id: id, .. } if id == press_id
        ));
        assert!(matches!(
            events[1],
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));
        assert!(matches!(
            events[2],
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
        ));
        assert!(synthesize_held_release(&press_ids, at).is_empty());
    }
}
