use std::sync::{Arc, Mutex};

use openless_core::{BackendError, BackendErrorCode, SessionId};

#[cfg(any(target_os = "linux", test))]
static NEXT_PRESS_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct HotkeyPressIds {
    dictation: std::sync::atomic::AtomicU64,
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
    DictationEnterStopRequested {
        session_id: SessionId,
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
            let _ = crate::fcitx5::set_dictation_enter_stop_session("");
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
        let _ = crate::fcitx5::set_dictation_enter_stop_session("");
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
    let stop_rule = match dbus::message::MatchRule::parse(&format!(
        "type='signal',sender='{}',path='{}',interface='{}',member='DictationEnterStopRequested'",
        crate::fcitx5::DESTINATION,
        crate::fcitx5::OBJECT_PATH,
        crate::fcitx5::INTERFACE
    )) {
        Ok(rule) => rule.static_clone(),
        Err(parse_error) => {
            let _ = connection.remove_match(owner_match);
            let _ = startup.send(Err(BackendError::new(
                BackendErrorCode::Internal,
                format!("invalid fcitx5 Enter-stop signal rule: {parse_error}"),
            )));
            return;
        }
    };
    let stop_events = events.clone();
    let stop_for_enter_match = Arc::clone(&stop);
    let enter_waker = Arc::clone(&waker);
    let stop_signal_match = match connection.add_match(
        stop_rule,
        move |(session_id,): (String,), _, _| {
            let Some(event) = stop_event_from_signal(&session_id) else {
                return true;
            };
            if stop_events.send(event).is_err() {
                stop_for_enter_match.store(true, std::sync::atomic::Ordering::Release);
                return false;
            }
            if let Some(thread) = enter_waker
                .lock()
                .expect("hotkey waker lock poisoned")
                .as_ref()
            {
                thread.unpark();
            }
            true
        },
    ) {
        Ok(signal_match) => signal_match,
        Err(dbus_error) => {
            let _ = connection.remove_match(owner_match);
            let _ = startup.send(Err(dbus_backend_error(dbus_error)));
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
            let _ = connection.remove_match(stop_signal_match);
            let _ = connection.remove_match(owner_match);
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
                let _ = connection.remove_match(stop_signal_match);
                let _ = connection.remove_match(owner_match);
                let _ = startup.send(Err(dbus_backend_error(dbus_error)));
                return;
            }
        };
    if startup.send(Ok(())).is_err() {
        let _ = connection.remove_match(signal_match);
        let _ = connection.remove_match(stop_signal_match);
        let _ = connection.remove_match(owner_match);
        return;
    }

    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        if let Err(dbus_error) = connection.process(std::time::Duration::from_millis(250)) {
            *error.lock().expect("fcitx5 hotkey error lock poisoned") =
                Some(dbus_backend_error(dbus_error));
            let _ = crate::fcitx5::set_dictation_enter_stop_session("");
            if let Some(thread) = waker.lock().expect("hotkey waker lock poisoned").as_ref() {
                thread.unpark();
            }
            break;
        }
    }
    let _ = connection.remove_match(signal_match);
    let _ = connection.remove_match(stop_signal_match);
    let _ = connection.remove_match(owner_match);
}

#[cfg(any(target_os = "linux", test))]
fn stop_event_from_signal(session_id: &str) -> Option<LinuxHotkeyEvent> {
    uuid::Uuid::parse_str(session_id)
        .ok()
        .map(|uuid| LinuxHotkeyEvent::DictationEnterStopRequested {
            session_id: SessionId::from_uuid(uuid),
        })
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
            symbol,
            states,
            pressed,
        }),
        ("SwitchStyleEvent", true) => Some(LinuxHotkeyEvent::SwitchStylePressed),
        ("SkipAutoStyleEvent", true) => Some(LinuxHotkeyEvent::SkipAutoStylePressed),
        ("OpenAppEvent", true) => Some(LinuxHotkeyEvent::OpenAppPressed),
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
    fn stop_event_from_signal_accepts_only_valid_session_uuids() {
        let session_id = SessionId::new();
        assert_eq!(
            stop_event_from_signal(&session_id.to_string()),
            Some(LinuxHotkeyEvent::DictationEnterStopRequested { session_id })
        );
        assert!(stop_event_from_signal("").is_none());
        assert!(stop_event_from_signal("not-a-session").is_none());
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
}
