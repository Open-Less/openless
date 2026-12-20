use crate::LinuxHotkeyEvent;
use dbus::{
    arg::{PropMap, RefArg, Variant},
    blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection},
    channel::Sender,
};
use openless_core::{BackendError, BackendErrorCode, HotkeyRuntimeTarget, UserPreferences};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const API: &str = "org.freedesktop.portal.GlobalShortcuts";
const TIMEOUT: Duration = Duration::from_secs(3);
fn error(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::Unsupported, message)
}
fn options(values: &[(&str, &str)]) -> PropMap {
    values
        .iter()
        .map(|(key, value)| {
            (
                (*key).into(),
                Variant(Box::new((*value).to_string()) as Box<dyn RefArg>),
            )
        })
        .collect()
}
fn prop_string(map: &PropMap, key: &str) -> Option<String> {
    map.get(key)?.0.as_str().map(str::to_string)
}
fn token() -> String {
    format!("ol{}", uuid::Uuid::new_v4().simple())
}

#[derive(Clone)]
enum Action {
    Dictation,
    Qa,
    QuickNote,
    Selection,
    Translation,
    SwitchStyle,
    SkipAuto,
    OpenApp,
    Pack(u32, u32),
}
impl Action {
    fn press(&self, press_id: u64) -> LinuxHotkeyEvent {
        match self {
            Self::Dictation => LinuxHotkeyEvent::DictationPressed {
                symbol: 0,
                states: 0,
                press_id,
                at: Instant::now(),
            },
            Self::Qa => LinuxHotkeyEvent::QaPressed,
            Self::QuickNote => LinuxHotkeyEvent::QuickNotePressed,
            Self::Selection => LinuxHotkeyEvent::SelectionPolishPressed,
            Self::Translation => LinuxHotkeyEvent::TranslationPressed {
                symbol: 0,
                states: 0,
                pressed: true,
            },
            Self::SwitchStyle => LinuxHotkeyEvent::SwitchStylePressed,
            Self::SkipAuto => LinuxHotkeyEvent::SkipAutoStylePressed,
            Self::OpenApp => LinuxHotkeyEvent::OpenAppPressed,
            Self::Pack(symbol, states) => LinuxHotkeyEvent::StylePackPressed {
                symbol: *symbol,
                states: *states,
            },
        }
    }
    fn release(&self, press_id: u64) -> Option<LinuxHotkeyEvent> {
        match self {
            Self::Dictation => Some(LinuxHotkeyEvent::DictationReleased {
                symbol: 0,
                states: 0,
                press_id,
                at: Instant::now(),
            }),
            Self::Translation => Some(LinuxHotkeyEvent::TranslationPressed {
                symbol: 0,
                states: 0,
                pressed: false,
            }),
            _ => None,
        }
    }
    fn owns(&self, event: &LinuxHotkeyEvent) -> bool {
        matches!(
            (self, event),
            (
                Self::Dictation,
                LinuxHotkeyEvent::DictationPressed { .. }
                    | LinuxHotkeyEvent::DictationReleased { .. }
                    | LinuxHotkeyEvent::DictationCombined { .. }
            ) | (Self::Qa, LinuxHotkeyEvent::QaPressed)
                | (Self::QuickNote, LinuxHotkeyEvent::QuickNotePressed)
                | (Self::Selection, LinuxHotkeyEvent::SelectionPolishPressed)
                | (
                    Self::Translation,
                    LinuxHotkeyEvent::TranslationPressed { .. }
                )
                | (Self::SwitchStyle, LinuxHotkeyEvent::SwitchStylePressed)
                | (Self::SkipAuto, LinuxHotkeyEvent::SkipAutoStylePressed)
                | (Self::OpenApp, LinuxHotkeyEvent::OpenAppPressed)
        ) || matches!((self,event), (Self::Pack(a,b),LinuxHotkeyEvent::StylePackPressed{symbol,states}) if a==symbol && b==states)
    }
}
struct Binding {
    id: String,
    description: String,
    trigger: Option<String>,
    action: Action,
}
fn trigger(binding: &openless_core::shared_types::ShortcutBinding) -> Option<String> {
    if binding.primary.is_empty() || crate::settings::is_bare_modifier_binding(binding) {
        return None;
    }
    let (symbol, states) = crate::shortcut_to_raw(binding).ok()?;
    let key: String = match symbol {
        0x30..=0x39 | 0x61..=0x7a => char::from_u32(symbol)?.to_string(),
        0xffbe..=0xffc9 => format!("F{}", symbol - 0xffbd),
        0x20 => "space".into(),
        0xff0d => "Return".into(),
        0xff09 => "Tab".into(),
        0xff1b => "Escape".into(),
        0xff08 => "BackSpace".into(),
        0xffff => "Delete".into(),
        0xff50 => "Home".into(),
        0xff57 => "End".into(),
        0xff55 => "Page_Up".into(),
        0xff56 => "Page_Down".into(),
        0xff51 => "Left".into(),
        0xff52 => "Up".into(),
        0xff53 => "Right".into(),
        0xff54 => "Down".into(),
        0x27 => "apostrophe".into(),
        0x2c => "comma".into(),
        0x2d => "minus".into(),
        0x2e => "period".into(),
        0x2f => "slash".into(),
        0x3b => "semicolon".into(),
        0x3d => "equal".into(),
        0x5b => "bracketleft".into(),
        0x5c => "backslash".into(),
        0x5d => "bracketright".into(),
        0x60 => "grave".into(),
        _ => return None,
    };
    let mut keys = Vec::new();
    for (bit, name) in [(4, "CTRL"), (8, "ALT"), (1, "SHIFT"), (64, "LOGO")] {
        if states & bit != 0 {
            keys.push(name);
        }
    }
    keys.push(&key);
    Some(keys.join("+"))
}
fn bindings(target: &HotkeyRuntimeTarget) -> Result<Vec<Binding>, BackendError> {
    let mut result = Vec::new();
    for (id, description, binding, action) in [
        (
            "dictation",
            "Start/stop dictation",
            Some(&target.dictation),
            Action::Dictation,
        ),
        ("qa", "Voice question", target.qa.as_ref(), Action::Qa),
        (
            "quick_note",
            "Quick note",
            target.quick_note.as_ref(),
            Action::QuickNote,
        ),
        (
            "selection",
            "Edit selected text",
            target.selection_polish.as_ref(),
            Action::Selection,
        ),
        (
            "translation",
            "Translate dictation",
            Some(&target.translation),
            Action::Translation,
        ),
        (
            "switch_style",
            "Previous output style",
            target.switch_style.as_ref(),
            Action::SwitchStyle,
        ),
        (
            "skip_auto",
            "Toggle automatic output style",
            Some(&target.skip_auto_style),
            Action::SkipAuto,
        ),
        (
            "open_app",
            "Show OpenLess",
            target.open_app.as_ref(),
            Action::OpenApp,
        ),
    ] {
        if let Some(binding) = binding.filter(|binding| !binding.primary.is_empty()) {
            result.push(Binding {
                id: id.into(),
                description: description.into(),
                trigger: trigger(binding),
                action,
            });
        }
    }
    for pack in &target.style_packs {
        let (symbol, states) = crate::shortcut_to_raw(&pack.binding)?;
        if symbol != 0 {
            result.push(Binding {
                id: format!("pack:{}", pack.pack_id),
                description: format!("Output style {}", pack.pack_id),
                trigger: trigger(&pack.binding),
                action: Action::Pack(symbol, states),
            });
        }
    }
    Ok(result)
}
#[derive(Default)]
pub struct GlobalShortcuts {
    state: Mutex<State>,
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
    enabling: AtomicBool,
    pending: Mutex<Option<Arc<AtomicBool>>>,
    capture: Mutex<Option<bool>>,
}
#[derive(Default)]
struct State {
    session: Option<Session>,
    last_error: Option<String>,
}
struct Session {
    connection: Arc<SyncConnection>,
    owner: String,
    path: dbus::Path<'static>,
    live: Arc<AtomicBool>,
    held: Arc<Mutex<HashMap<String, u64>>>,
    actions: Arc<HashMap<String, Action>>,
    closed: Arc<(Mutex<bool>, std::sync::Condvar)>,
    target: HotkeyRuntimeTarget,
    descriptions: serde_json::Value,
    failure: Arc<Mutex<Option<&'static str>>>,
}
impl GlobalShortcuts {
    pub fn status(&self) -> serde_json::Value {
        let state = self.state.lock().unwrap();
        serde_json::json!({ "enabled":state.session.as_ref().is_some_and(|session| session.live.load(Ordering::Acquire)), "authorizing":self.enabling.load(Ordering::Acquire), "reauthorizationRequired":state.session.as_ref().is_some_and(|session| !session.live.load(Ordering::Acquire)) || state.last_error.is_some(), "recoveryReason":state.session.as_ref().and_then(|session| *session.failure.lock().unwrap()), "shortcuts":state.session.as_ref().map(|session|session.descriptions.clone()).unwrap_or_else(||serde_json::json!([])), "error":state.last_error.clone().or_else(|| state.session.as_ref().filter(|session| !session.live.load(Ordering::Acquire)).map(|_| "Desktop shortcut session closed or changed; authorize it again".to_string())) })
    }
    pub fn set_waker(&self, thread: std::thread::Thread) {
        *self.waker.lock().unwrap() = Some(thread);
    }
    pub fn drain(&self) -> Vec<LinuxHotkeyEvent> {
        self.queue.lock().unwrap().drain(..).collect()
    }
    pub fn owns(&self, event: &LinuxHotkeyEvent) -> bool {
        self.state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .is_some_and(|session| {
                session.live.load(Ordering::Acquire)
                    && session.actions.values().any(|action| action.owns(event))
            })
    }
    pub fn check_preferences(&self, preferences: &UserPreferences) {
        let changed = self
            .state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .is_some_and(|session| {
                session.target
                    != HotkeyRuntimeTarget::from_preferences(
                        preferences,
                        &crate::default_linux_platform_profile(),
                    )
            });
        if changed {
            self.disable();
            self.state.lock().unwrap().last_error = Some(
                "Shortcut settings changed; authorize the updated desktop shortcuts again".into(),
            );
        }
    }
    pub fn suspend_for_capture(&self) -> Result<(), BackendError> {
        let mut capture = self.capture.lock().unwrap();
        if capture.is_none() {
            *capture = Some(
                self.enabling.load(Ordering::Acquire)
                    || self
                        .state
                        .lock()
                        .unwrap()
                        .session
                        .as_ref()
                        .is_some_and(|session| session.live.load(Ordering::Acquire)),
            );
            let closed = self
                .state
                .lock()
                .unwrap()
                .session
                .as_ref()
                .filter(|session| session.live.load(Ordering::Acquire))
                .map(|session| (session.closed.clone(), session.live.clone()));
            self.close_current_inner(true);
            if let Some((closed, live)) = closed {
                let (done, wake) = &*closed;
                let (done, _) = wake
                    .wait_timeout_while(done.lock().unwrap(), TIMEOUT, |done| !*done)
                    .unwrap();
                if !*done {
                    live.store(false, Ordering::Release);
                    *capture = None;
                    self.state.lock().unwrap().last_error = Some(
                        "Desktop did not confirm releasing shortcuts; authorize them again".into(),
                    );
                    return Err(error(
                        "Desktop did not confirm releasing shortcuts for capture",
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn finish_capture(&self) -> bool {
        self.capture.lock().unwrap().take().unwrap_or(false)
    }
    pub fn disable(&self) {
        let mut capture = self.capture.lock().unwrap();
        if let Some(resume) = capture.as_mut() {
            *resume = false;
        }
        self.close_current();
    }
    fn close_current(&self) {
        self.close_current_inner(false);
    }
    fn close_current_inner(&self, wait_closed: bool) {
        if let Some(pending) = self.pending.lock().unwrap().as_ref() {
            pending.store(true, Ordering::Release);
        }
        if let Some(session) = self.state.lock().unwrap().session.take() {
            if !wait_closed {
                session.live.store(false, Ordering::Release);
            }
            release_held(&session.held, &session.actions, &self.queue);
            close_session(&session.connection, &session.owner, &session.path);
        }
        wake(&self.waker);
    }
    pub fn enable(&self, preferences: &UserPreferences) -> Result<(), BackendError> {
        let mut capture = self.capture.lock().unwrap();
        if let Some(resume) = capture.as_mut() {
            *resume = true;
            return Err(error("Desktop shortcuts suspended during shortcut capture"));
        }
        if self.enabling.swap(true, Ordering::AcqRel) {
            return Err(error(
                "Global shortcut authorization is already in progress",
            ));
        }
        self.close_current();
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.pending.lock().unwrap() = Some(cancelled.clone());
        drop(capture);
        let result = self.authorize(
            HotkeyRuntimeTarget::from_preferences(
                preferences,
                &crate::default_linux_platform_profile(),
            ),
            &cancelled,
        );
        *self.pending.lock().unwrap() = None;
        self.enabling.store(false, Ordering::Release);
        if let Err(failure) = &result {
            self.state.lock().unwrap().last_error = Some(failure.message.clone());
            crate::notifications::publish(crate::notifications::Notice::AuthorizationFailed);
        }
        result
    }
    fn authorize(
        &self,
        target: HotkeyRuntimeTarget,
        cancelled: &AtomicBool,
    ) -> Result<(), BackendError> {
        let bindings = bindings(&target)?;
        if bindings.is_empty() {
            return Err(error("Configure at least one shortcut first"));
        }
        let connection = Arc::new(
            SyncConnection::new_session().map_err(|_| error("Desktop session bus unavailable"))?,
        );
        let portal = connection.with_proxy(DEST, PATH, TIMEOUT);
        let _: u32 = portal
            .get(API, "version")
            .map_err(|_| error("This desktop does not provide the GlobalShortcuts portal"))?;
        let (owner,): (String,) = connection
            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
            .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,))
            .map_err(|_| error("Desktop portal disappeared"))?;
        let portal = connection.with_proxy(owner.as_str(), PATH, TIMEOUT);
        let session_token = token();
        let created = request(&connection, &owner, cancelled, |handle| {
            portal.method_call(
                API,
                "CreateSession",
                (options(&[
                    ("handle_token", handle),
                    ("session_handle_token", &session_token),
                ]),),
            )
        })?;
        let path = dbus::Path::new(
            prop_string(&created, "session_handle")
                .ok_or_else(|| error("Invalid shortcut session response"))?,
        )
        .map_err(|_| error("Invalid shortcut session handle"))?
        .into_static();
        let registered = (|| {
            let shortcuts: Vec<(String, PropMap)> = bindings
                .iter()
                .map(|binding| {
                    let mut properties = options(&[("description", &binding.description)]);
                    if let Some(trigger) = &binding.trigger {
                        properties.insert(
                            "preferred_trigger".into(),
                            Variant(Box::new(trigger.clone())),
                        );
                    }
                    (binding.id.clone(), properties)
                })
                .collect();
            let reply = request(&connection, &owner, cancelled, |handle| {
                portal.method_call(
                    API,
                    "BindShortcuts",
                    (
                        path.clone(),
                        shortcuts,
                        crate::portal_context::parent(),
                        options(&[("handle_token", handle)]),
                    ),
                )
            })?;
            parse_bound(
                reply
                    .get("shortcuts")
                    .ok_or_else(|| error("No authorized shortcuts were returned"))?
                    .0
                    .as_ref(),
            )
        })();
        let bound = match registered {
            Ok(bound) => bound,
            Err(failure) => {
                close_session(&connection, &owner, &path);
                return Err(failure);
            }
        };
        let ids: HashSet<_> = bound.iter().map(|(id, _)| id.as_str()).collect();
        let actions: Arc<HashMap<_, _>> = Arc::new(
            bindings
                .into_iter()
                .filter(|binding| ids.contains(binding.id.as_str()))
                .map(|binding| (binding.id, binding.action))
                .collect(),
        );
        if actions.is_empty() {
            close_session(&connection, &owner, &path);
            return Err(error(
                "No shortcuts were authorized; Fcitx5 shortcuts remain unchanged",
            ));
        }
        let live = Arc::new(AtomicBool::new(true));
        let held = Arc::new(Mutex::new(HashMap::<String, u64>::new()));
        for (member, pressed) in [("Activated", true), ("Deactivated", false)] {
            let actions = actions.clone();
            let event_live = live.clone();
            let held = held.clone();
            let queue = self.queue.clone();
            let waker = self.waker.clone();
            let session = path.clone();
            let rule = dbus::message::MatchRule::new_signal(API, member)
                .with_sender(owner.clone())
                .with_path(PATH);
            if connection
                .add_match(
                    rule,
                    move |(path, id, _, _): (dbus::Path<'static>, String, u64, PropMap), _, _| {
                        if path != session || !event_live.load(Ordering::Acquire) {
                            return true;
                        }
                        let Some(action) = actions.get(&id) else {
                            return true;
                        };
                        let event = if pressed {
                            let mut held = held.lock().unwrap();
                            if held.contains_key(&id) {
                                return true;
                            }
                            let press_id = crate::hotkeys::next_press_id();
                            held.insert(id, press_id);
                            Some(action.press(press_id))
                        } else {
                            held.lock()
                                .unwrap()
                                .remove(&id)
                                .and_then(|press_id| action.release(press_id))
                        };
                        if let Some(event) = event {
                            queue.lock().unwrap().push_back(event);
                            wake(&waker);
                        }
                        true
                    },
                )
                .is_err()
            {
                live.store(false, Ordering::Release);
                close_session(&connection, &owner, &path);
                return Err(error("Could not subscribe to desktop shortcut events"));
            }
        }
        let failure = Arc::new(Mutex::new(None));
        let closed = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        for (interface, member) in [
            ("org.freedesktop.portal.Session", "Closed"),
            (API, "ShortcutsChanged"),
        ] {
            let closed = closed.clone();
            let failure = failure.clone();
            let live = live.clone();
            let held = held.clone();
            let actions = actions.clone();
            let queue = self.queue.clone();
            let waker = self.waker.clone();
            let session = path.clone();
            let portal_owner = owner.clone();
            let rule = dbus::message::MatchRule::new_signal(interface, member)
                .with_sender(owner.clone())
                .with_path(if member == "Closed" {
                    path.clone()
                } else {
                    dbus::Path::new(PATH).unwrap()
                });
            connection
                .add_match(rule, move |_: (), connection, message| {
                    if member == "ShortcutsChanged"
                        && message
                            .iter_init()
                            .read::<dbus::Path<'static>>()
                            .ok()
                            .as_ref()
                            != Some(&session)
                    {
                        return true;
                    }
                    *failure.lock().unwrap() = Some(if member == "Closed" {
                        "session_closed"
                    } else {
                        "bindings_changed"
                    });
                    live.store(false, Ordering::Release);
                    release_held(&held, &actions, &queue);
                    if member == "ShortcutsChanged" {
                        close_session(connection, &portal_owner, &session);
                    } else {
                        *closed.0.lock().unwrap() = true;
                        closed.1.notify_all();
                    }
                    wake(&waker);
                    true
                })
                .map_err(|_| {
                    close_session(&connection, &owner, &path);
                    error("Could not monitor desktop shortcut session lifecycle")
                })?;
        }
        let lost_live = live.clone();
        let lost_held = held.clone();
        let lost_actions = actions.clone();
        let lost_queue = self.queue.clone();
        let lost_waker = self.waker.clone();
        let lost_failure = failure.clone();
        let expected_owner = owner.clone();
        connection
            .add_match(
                dbus::message::MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
                    .with_sender("org.freedesktop.DBus")
                    .with_path("/org/freedesktop/DBus"),
                move |(name, old, new): (String, String, String), _, _| {
                    if portal_owner_lost(&name, &old, &new, &expected_owner) {
                        *lost_failure.lock().unwrap() = Some("owner_lost");
                        lost_live.store(false, Ordering::Release);
                        release_held(&lost_held, &lost_actions, &lost_queue);
                        wake(&lost_waker);
                    }
                    true
                },
            )
            .map_err(|_| {
                close_session(&connection, &owner, &path);
                error("Could not monitor portal ownership")
            })?;
        let descriptions = serde_json::json!(bound
            .iter()
            .map(|(id, description)| serde_json::json!({"id":id,"trigger":description}))
            .collect::<Vec<_>>());
        let worker = connection.clone();
        let worker_live = live.clone();
        let worker_waker = self.waker.clone();
        let worker_held = held.clone();
        let worker_actions = actions.clone();
        let worker_queue = self.queue.clone();
        let worker_owner = owner.clone();
        let worker_failure = failure.clone();
        let worker_path = path.clone();
        std::thread::Builder::new()
            .name("openless-desktop-shortcuts".into())
            .spawn(move || {
                let mut health = Instant::now();
                while worker_live.load(Ordering::Acquire) {
                    if worker.process(Duration::from_millis(250)).is_err() {
                        *worker_failure.lock().unwrap() = Some("transport_lost");
                        break;
                    }
                    if health.elapsed() >= Duration::from_secs(3) {
                        health = Instant::now();
                        let current: Result<(String,), _> = worker
                            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
                            .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,));
                        if !current.is_ok_and(|(current,)| current == worker_owner) {
                            *worker_failure.lock().unwrap() = Some("owner_lost");
                            break;
                        }
                    }
                }
                worker_live.store(false, Ordering::Release);
                release_held(&worker_held, &worker_actions, &worker_queue);
                close_session(&worker, &worker_owner, &worker_path);
                if matches!(
                    *worker_failure.lock().unwrap(),
                    Some("owner_lost" | "transport_lost" | "bindings_changed")
                ) {
                    crate::notifications::publish(
                        crate::notifications::Notice::AuthorizationFailed,
                    );
                }
                wake(&worker_waker);
            })
            .map_err(|_| {
                close_session(&connection, &owner, &path);
                error("Desktop shortcut listener could not start")
            })?;
        let mut state = self.state.lock().unwrap();
        if cancelled.load(Ordering::Acquire) {
            live.store(false, Ordering::Release);
            close_session(&connection, &owner, &path);
            return Err(error("Desktop shortcut authorization was cancelled"));
        }
        *state = State {
            session: Some(Session {
                connection,
                owner,
                path,
                live,
                held,
                actions,
                closed,
                target,
                descriptions,
                failure,
            }),
            last_error: None,
        };
        drop(state);
        wake(&self.waker);
        Ok(())
    }
}
fn release_held(
    held: &Mutex<HashMap<String, u64>>,
    actions: &HashMap<String, Action>,
    queue: &Mutex<VecDeque<LinuxHotkeyEvent>>,
) {
    let mut queue = queue.lock().unwrap();
    for (id, press_id) in held.lock().unwrap().drain() {
        if let Some(action) = actions.get(&id) {
            if matches!(action, Action::Dictation) {
                queue.push_back(LinuxHotkeyEvent::DictationCombined {
                    symbol: 0,
                    states: 0,
                    press_id,
                    at: Instant::now(),
                });
            }
            if let Some(event) = action.release(press_id) {
                queue.push_back(event);
            }
        }
    }
}
fn portal_owner_lost(name: &str, old: &str, new: &str, expected: &str) -> bool {
    name == DEST && old == expected && new != expected
}
fn current_owner(connection: &SyncConnection, expected: &str) -> bool {
    let owner: Result<(String,), _> = connection
        .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
        .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,));
    owner.is_ok_and(|(owner,)| owner == expected)
}
fn wake(waker: &Mutex<Option<std::thread::Thread>>) {
    if let Some(thread) = waker.lock().unwrap().as_ref() {
        thread.unpark();
    }
}
fn close_session(connection: &SyncConnection, owner: &str, path: &dbus::Path<'_>) {
    if let Ok(mut message) = dbus::Message::new_method_call(
        owner,
        path.clone(),
        "org.freedesktop.portal.Session",
        "Close",
    ) {
        message.set_no_reply(true);
        let _ = connection.send(message);
    }
}
fn request(
    connection: &SyncConnection,
    owner: &str,
    cancelled: &AtomicBool,
    call: impl FnOnce(&str) -> Result<(dbus::Path<'static>,), dbus::Error>,
) -> Result<PropMap, BackendError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(error("Desktop shortcut authorization was cancelled"));
    }
    let handle = token();
    let sender = connection
        .unique_name()
        .to_string()
        .trim_start_matches(':')
        .replace('.', "_");
    let expected = format!("/org/freedesktop/portal/desktop/request/{sender}/{handle}");
    let response = Arc::new(Mutex::new(None));
    let slot = response.clone();
    let rule = dbus::message::MatchRule::new_signal("org.freedesktop.portal.Request", "Response")
        .with_sender(owner.to_string())
        .with_path(expected.clone());
    let signal = connection
        .add_match(rule, move |value: (u32, PropMap), _, _| {
            *slot.lock().unwrap() = Some(value);
            true
        })
        .map_err(|_| error("Could not subscribe to portal authorization"))?;
    let result = (|| {
        let (path,) = call(&handle).map_err(|_| error("Desktop shortcut request failed"))?;
        if path.to_string() != expected {
            return Err(error("Desktop returned an unexpected request handle"));
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if !current_owner(connection, owner) {
                return Err(error(
                    "Desktop portal owner changed; authorize shortcuts again",
                ));
            }
            if let Some((code, values)) = response.lock().unwrap().take() {
                return if code == 0 {
                    Ok(values)
                } else {
                    Err(error(
                        "Desktop shortcut authorization was cancelled or denied",
                    ))
                };
            }
            if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
                if let Ok(mut message) = dbus::Message::new_method_call(
                    owner,
                    path.clone(),
                    "org.freedesktop.portal.Request",
                    "Close",
                ) {
                    message.set_no_reply(true);
                    let _ = connection.send(message);
                }
                return Err(error("Desktop shortcut authorization timed out"));
            }
            connection
                .process(Duration::from_millis(500))
                .map_err(|_| error("Desktop portal connection failed"))?;
        }
    })();
    let _ = connection.remove_match(signal);
    result
}
fn parse_bound(value: &dyn RefArg) -> Result<Vec<(String, String)>, BackendError> {
    let entries = value
        .as_iter()
        .ok_or_else(|| error("Invalid authorized shortcut list"))?;
    let mut result = Vec::new();
    for entry in entries {
        let mut fields = entry
            .as_iter()
            .ok_or_else(|| error("Invalid authorized shortcut"))?;
        let id = fields
            .next()
            .and_then(|id| id.as_str())
            .ok_or_else(|| error("Invalid shortcut identifier"))?
            .to_string();
        let props = fields
            .next()
            .and_then(|props| props.as_iter())
            .ok_or_else(|| error("Invalid shortcut description"))?;
        let mut props = props;
        let mut description = String::new();
        while let Some(key) = props.next() {
            let value = props
                .next()
                .ok_or_else(|| error("Invalid shortcut description"))?;
            if key.as_str() == Some("trigger_description") {
                description = value
                    .as_str()
                    .or_else(|| {
                        value
                            .as_iter()
                            .and_then(|mut iter| iter.next())
                            .and_then(|v| v.as_str())
                    })
                    .unwrap_or_default()
                    .to_string();
            }
        }
        result.push((id, description));
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_loss_cancels_and_releases_each_held_generation_once() {
        let held = Mutex::new(HashMap::from([
            ("dictation".into(), 42),
            ("translation".into(), 43),
        ]));
        let actions = HashMap::from([
            ("dictation".into(), Action::Dictation),
            ("translation".into(), Action::Translation),
        ]);
        let queue = Mutex::new(VecDeque::new());
        release_held(&held, &actions, &queue);
        release_held(&held, &actions, &queue);
        let events: Vec<_> = queue.lock().unwrap().drain(..).collect();
        assert_eq!(events.len(), 3);
        let combined = events
            .iter()
            .position(|event| {
                matches!(
                    event,
                    LinuxHotkeyEvent::DictationCombined { press_id: 42, .. }
                )
            })
            .unwrap();
        let released = events
            .iter()
            .position(|event| {
                matches!(
                    event,
                    LinuxHotkeyEvent::DictationReleased { press_id: 42, .. }
                )
            })
            .unwrap();
        assert!(combined < released);
        assert!(events.iter().any(|event| matches!(
            event,
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
        )));
        assert!(held.lock().unwrap().is_empty());
        assert!(
            !GlobalShortcuts::default().status()["reauthorizationRequired"]
                .as_bool()
                .unwrap()
        );
        assert!(portal_owner_lost(DEST, ":1.4", ":1.5", ":1.4"));
        assert!(portal_owner_lost(DEST, ":1.4", "", ":1.4"));
        assert!(!portal_owner_lost("other.service", ":1.4", "", ":1.4"));
        assert!(!portal_owner_lost(DEST, ":1.6", "", ":1.4"));
    }
    #[test]
    fn portal_shortcuts_keep_ids_separate_from_desktop_owned_triggers() {
        let values = vec![(
            "dictation".to_string(),
            options(&[("trigger_description", "Ctrl+Space")]),
        )];
        assert_eq!(
            parse_bound(&values).unwrap(),
            vec![("dictation".into(), "Ctrl+Space".into())]
        );
        let binding = openless_core::shared_types::ShortcutBinding {
            primary: "Space".into(),
            modifiers: vec!["ctrl".into(), "alt".into()],
        };
        assert_eq!(trigger(&binding).as_deref(), Some("CTRL+ALT+space"));
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "Enter".into(),
                modifiers: vec!["super".into()]
            })
            .as_deref(),
            Some("LOGO+Return")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "ArrowUp".into(),
                modifiers: vec!["ctrl".into()]
            })
            .as_deref(),
            Some("CTRL+Up")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "PageDown".into(),
                modifiers: vec!["alt".into()]
            })
            .as_deref(),
            Some("ALT+Page_Down")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "F5".into(),
                modifiers: vec!["ctrl".into(), "shift".into()]
            })
            .as_deref(),
            Some("CTRL+SHIFT+F5")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: ":".into(),
                modifiers: vec!["ctrl".into()]
            })
            .as_deref(),
            Some("CTRL+SHIFT+semicolon")
        );
        assert!(trigger(&openless_core::shared_types::ShortcutBinding {
            primary: "LeftAlt".into(),
            modifiers: vec![]
        })
        .is_none());
    }
}
