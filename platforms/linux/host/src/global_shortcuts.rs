use crate::LinuxHotkeyEvent;
use dbus::{
    arg::{PropMap, RefArg, Variant},
    blocking::{stdintf::org_freedesktop_dbus::Properties, BlockingSender, SyncConnection},
    channel::Sender,
};
use openless_core::{BackendError, BackendErrorCode, HotkeyRuntimeTarget, UserPreferences};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const API: &str = "org.freedesktop.portal.GlobalShortcuts";
const TIMEOUT: Duration = Duration::from_secs(3);
const WORKER_POLL: Duration = Duration::from_millis(50);
const REQUEST_POLL: Duration = Duration::from_millis(100);
const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(3);
const HEALTH_CHECK_TIMEOUT: Duration = Duration::from_millis(500);
const REQUEST_OWNER_CHECK_INTERVAL: Duration = Duration::from_millis(500);
const PREFS_CHANGED_ERROR: &str =
    "Shortcut settings changed; authorize the updated desktop shortcuts again";
fn error(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::Unsupported, message)
}
fn cancelled_error() -> BackendError {
    error("Desktop shortcut authorization was cancelled")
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
                at: Instant::now(),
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
                at: Instant::now(),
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
#[derive(Clone, PartialEq, Eq)]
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
        0xffbe..=0xffd1 => format!("F{}", symbol - 0xffbd),
        0xff14 => "Scroll_Lock".into(),
        0xff67 => "Menu".into(),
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
            let id = format!("pack:{}", pack.pack_id);
            if result.iter().any(|binding| binding.id == id) {
                return Err(error("Duplicate style pack shortcut identifier"));
            }
            result.push(Binding {
                id,
                description: format!("Output style {}", pack.pack_id),
                trigger: trigger(&pack.binding),
                action: Action::Pack(symbol, states),
            });
        }
    }
    Ok(result)
}
fn target_bindings(preferences: &UserPreferences) -> Option<Vec<Binding>> {
    bindings(&HotkeyRuntimeTarget::from_preferences(
        preferences,
        &crate::default_linux_platform_profile(),
    ))
    .ok()
}
#[cfg(test)]
fn bindings_match(requested: &[Binding], preferences: &UserPreferences) -> bool {
    target_bindings(preferences).as_deref() == Some(requested)
}
struct AuthorizedBindings {
    actions: HashMap<String, Action>,
    descriptions: Vec<(String, String)>,
    missing: Vec<String>,
}
fn resolve_authorized(
    requested: &[Binding],
    bound: Vec<(String, String)>,
) -> Result<AuthorizedBindings, BackendError> {
    let mut bound_by_id = HashMap::new();
    for (id, trigger_description) in bound {
        if id.is_empty() {
            return Err(error("Invalid shortcut identifier"));
        }
        if bound_by_id.insert(id, trigger_description).is_some() {
            return Err(error("Duplicate authorized shortcut identifier"));
        }
    }
    let mut actions = HashMap::new();
    let mut descriptions = Vec::new();
    let mut missing = Vec::new();
    for binding in requested {
        if let Some(trigger_description) = bound_by_id.remove(&binding.id) {
            actions.insert(binding.id.clone(), binding.action.clone());
            descriptions.push((binding.id.clone(), trigger_description));
        } else {
            missing.push(binding.id.clone());
        }
    }
    if actions.is_empty() {
        return Err(error(
            "No shortcuts were authorized; Fcitx5 shortcuts remain unchanged",
        ));
    }
    Ok(AuthorizedBindings {
        actions,
        descriptions,
        missing,
    })
}
#[derive(Default)]
pub struct GlobalShortcuts {
    state: Mutex<State>,
    queue: Arc<Mutex<VecDeque<LinuxHotkeyEvent>>>,
    waker: Arc<Mutex<Option<std::thread::Thread>>>,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CaptureState {
    #[default]
    Idle,
    Suspending {
        id: u64,
        resume: bool,
        aborted: bool,
    },
    Active {
        resume: bool,
    },
}
struct PendingAuth {
    token: u64,
    cancel: Arc<AtomicBool>,
    requested: Option<Vec<Binding>>,
    started: bool,
    invalidated: bool,
}
#[derive(Default)]
struct State {
    session: Option<Session>,
    last_error: Option<String>,
    pending: Option<PendingAuth>,
    capture: CaptureState,
    next_token: u64,
    next_capture_id: u64,
}
impl State {
    fn next_token(&mut self) -> u64 {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.next_token
    }
    fn next_capture_id(&mut self) -> u64 {
        self.next_capture_id = self.next_capture_id.wrapping_add(1).max(1);
        self.next_capture_id
    }
    fn clear_capture_resume(&mut self) {
        match &mut self.capture {
            CaptureState::Active { resume } | CaptureState::Suspending { resume, .. } => {
                *resume = false;
            }
            CaptureState::Idle => {}
        }
    }
    fn cancel_pending(&mut self) -> bool {
        let Some(pending) = self.pending.as_mut() else {
            return false;
        };
        pending.cancel.store(true, Ordering::Release);
        pending.invalidated = true;
        pending.requested = None;
        let started = pending.started;
        if !started {
            self.pending = None;
        }
        true
    }
    fn cancel_pending_if_token(&mut self, token: u64) -> bool {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.token == token)
        else {
            return false;
        };
        pending.cancel.store(true, Ordering::Release);
        pending.invalidated = true;
        pending.requested = None;
        let started = pending.started;
        if !started {
            self.pending = None;
        }
        true
    }
}
struct Session {
    connection: Arc<SyncConnection>,
    owner: String,
    path: dbus::Path<'static>,
    token: u64,
    live: Arc<AtomicBool>,
    accepting: Arc<AtomicBool>,
    suppress_worker_close: Arc<AtomicBool>,
    held: Arc<Mutex<HashMap<String, u64>>>,
    actions: Arc<HashMap<String, Action>>,
    worker: Option<std::thread::JoinHandle<()>>,
    requested: Vec<Binding>,
    descriptions: serde_json::Value,
    missing: Vec<String>,
    failure: Arc<Mutex<Option<&'static str>>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnerCheck {
    Matches,
    Lost,
    Disconnected,
    TimedOut,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseErrorKind {
    UnknownObject,
    OwnerLost,
    Disconnected,
    TimedOut,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureCloseOutcome {
    Confirmed,
    AlreadyClosedByPortal,
    OwnerLost,
    Disconnected,
    TimedOut,
    Failed,
}
impl GlobalShortcuts {
    pub fn status(&self) -> serde_json::Value {
        let state = self.state.lock().unwrap();
        let live_session = state
            .session
            .as_ref()
            .filter(|session| session.live.load(Ordering::Acquire));
        serde_json::json!({
            "enabled": live_session.is_some(),
            "authorizing": state.pending.is_some(),
            "reauthorizationRequired": state.session.as_ref().is_some_and(|session| !session.live.load(Ordering::Acquire)) || state.last_error.is_some(),
            "recoveryReason": state.session.as_ref().and_then(|session| *session.failure.lock().unwrap()),
            "partial": live_session.is_some_and(|session| !session.missing.is_empty()),
            "shortcuts": live_session.map(|session| session.descriptions.clone()).unwrap_or_else(|| serde_json::json!([])),
            "missingShortcuts": live_session.map(|session| serde_json::json!(session.missing)).unwrap_or_else(|| serde_json::json!([])),
            "error": state.last_error.clone().or_else(|| state.session.as_ref().filter(|session| !session.live.load(Ordering::Acquire)).map(|_| "Desktop shortcut session closed or changed; authorize it again".to_string())),
        })
    }
    pub fn preferred_trigger(
        binding: &openless_core::shared_types::ShortcutBinding,
    ) -> Option<String> {
        trigger(binding)
    }
    pub fn has_shortcut(&self, id: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .is_some_and(|session| {
                session.live.load(Ordering::Acquire) && session.actions.contains_key(id)
            })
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
    pub fn matches_preferences(&self, preferences: &UserPreferences) -> bool {
        let expected = target_bindings(preferences);
        let state = self.state.lock().unwrap();
        if let Some(session) = state
            .session
            .as_ref()
            .filter(|session| session.live.load(Ordering::Acquire))
        {
            return expected.as_deref() == Some(session.requested.as_slice());
        }
        if let Some(requested) = state
            .pending
            .as_ref()
            .and_then(|pending| pending.requested.as_deref())
        {
            return expected.as_deref() == Some(requested);
        }
        true
    }
    pub fn check_preferences(&self, preferences: &UserPreferences) {
        let _ = self.check_preferences_changed(preferences);
    }
    pub fn check_preferences_changed(&self, preferences: &UserPreferences) -> bool {
        let expected = target_bindings(preferences);
        let previous_session = {
            let mut state = self.state.lock().unwrap();
            let session_changed = state.session.as_ref().is_some_and(|session| {
                session.live.load(Ordering::Acquire)
                    && expected.as_deref() != Some(session.requested.as_slice())
            });
            let pending_changed = state.pending.as_ref().is_some_and(|pending| {
                pending
                    .requested
                    .as_deref()
                    .is_some_and(|requested| expected.as_deref() != Some(requested))
            });
            if !session_changed && !pending_changed {
                return false;
            }
            state.clear_capture_resume();
            state.cancel_pending();
            state.last_error = Some(PREFS_CHANGED_ERROR.into());
            state.session.take()
        };
        if let Some(session) = previous_session {
            tear_down_session(session, &self.queue);
        }
        wake(&self.waker);
        true
    }
    pub fn mark_reauthorization_required(&self) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if state
                .session
                .as_ref()
                .is_some_and(|session| session.live.load(Ordering::Acquire))
            {
                false
            } else {
                let next = Some(PREFS_CHANGED_ERROR.to_string());
                if state.last_error != next {
                    state.last_error = next;
                    true
                } else {
                    false
                }
            }
        };
        if changed {
            wake(&self.waker);
        }
    }
    pub fn suspend_for_capture(&self) -> Result<(), BackendError> {
        let (capture_id, session, cancelled_pending) = {
            let mut state = self.state.lock().unwrap();
            match state.capture {
                CaptureState::Active { .. } => return Ok(()),
                CaptureState::Suspending { .. } => {
                    return Err(error("Desktop shortcut suspension is already in progress"));
                }
                CaptureState::Idle => {}
            }
            let session = state.session.take();
            let session_was_live = session
                .as_ref()
                .is_some_and(|session| session.live.load(Ordering::Acquire));
            let pending_was_active = state.pending.as_ref().is_some_and(|pending| {
                !pending.invalidated && !pending.cancel.load(Ordering::Acquire)
            });
            let was_active = pending_was_active || session_was_live;
            let cancelled_pending = state.cancel_pending();
            if let Some(session) = session {
                let capture_id = state.next_capture_id();
                state.capture = CaptureState::Suspending {
                    id: capture_id,
                    resume: was_active,
                    aborted: false,
                };
                (Some(capture_id), Some(session), cancelled_pending)
            } else {
                state.capture = CaptureState::Active { resume: was_active };
                (None, None, cancelled_pending)
            }
        };
        let Some((capture_id, session)) = capture_id.zip(session) else {
            if cancelled_pending {
                wake(&self.waker);
            }
            return Ok(());
        };
        let outcome = close_session_for_capture(session, &self.queue, TIMEOUT);
        let result = {
            let mut state = self.state.lock().unwrap();
            let current = match state.capture {
                CaptureState::Suspending {
                    id,
                    resume,
                    aborted,
                } if id == capture_id => Some((resume, aborted)),
                _ => None,
            };
            match outcome {
                CaptureCloseOutcome::Confirmed => {
                    if let Some((resume, false)) = current {
                        state.capture = CaptureState::Active { resume };
                    } else if current.is_some() {
                        state.capture = CaptureState::Idle;
                    }
                    Ok(())
                }
                CaptureCloseOutcome::AlreadyClosedByPortal => {
                    state.last_error.get_or_insert_with(|| {
                        "Desktop shortcut session closed or changed; authorize it again".into()
                    });
                    if let Some((_, false)) = current {
                        state.capture = CaptureState::Active { resume: false };
                    } else if current.is_some() {
                        state.capture = CaptureState::Idle;
                    }
                    Ok(())
                }
                CaptureCloseOutcome::OwnerLost => {
                    if current.is_some() {
                        state.capture = CaptureState::Idle;
                    }
                    let message = "Desktop portal owner changed; authorize shortcuts again";
                    state.last_error = Some(message.into());
                    Err(error(message))
                }
                CaptureCloseOutcome::Disconnected => {
                    if current.is_some() {
                        state.capture = CaptureState::Idle;
                    }
                    let message = "Desktop portal connection failed; authorize shortcuts again";
                    state.last_error = Some(message.into());
                    Err(error(message))
                }
                CaptureCloseOutcome::TimedOut | CaptureCloseOutcome::Failed => {
                    if current.is_some() {
                        state.capture = CaptureState::Idle;
                    }
                    state.last_error = Some(
                        "Desktop did not confirm releasing shortcuts; authorize them again".into(),
                    );
                    Err(error(
                        "Desktop did not confirm releasing shortcuts for capture",
                    ))
                }
            }
        };
        wake(&self.waker);
        result
    }
    pub fn finish_capture(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        match state.capture {
            CaptureState::Idle => false,
            CaptureState::Active { resume } => {
                state.capture = CaptureState::Idle;
                resume
            }
            CaptureState::Suspending { id, resume, .. } => {
                state.capture = CaptureState::Suspending {
                    id,
                    resume: false,
                    aborted: true,
                };
                resume
            }
        }
    }
    pub fn disable(&self) {
        let (should_wake, session) = {
            let mut state = self.state.lock().unwrap();
            state.clear_capture_resume();
            let cancelled_pending = state.cancel_pending();
            let session = state.session.take();
            (cancelled_pending || session.is_some(), session)
        };
        if let Some(session) = session {
            tear_down_session(session, &self.queue);
        }
        if should_wake {
            wake(&self.waker);
        }
    }
    pub fn cancel_pending_token(&self, token: u64) {
        let cancelled = self.state.lock().unwrap().cancel_pending_if_token(token);
        if cancelled {
            wake(&self.waker);
        }
    }
    pub fn disable_if_token(&self, token: u64) {
        let (should_wake, session) = {
            let mut state = self.state.lock().unwrap();
            let cancelled_pending = state.cancel_pending_if_token(token);
            let session = if state
                .session
                .as_ref()
                .is_some_and(|session| session.token == token)
            {
                state.session.take()
            } else {
                None
            };
            (cancelled_pending || session.is_some(), session)
        };
        if let Some(session) = session {
            tear_down_session(session, &self.queue);
        }
        if should_wake {
            wake(&self.waker);
        }
    }
    pub fn reserve_restore(
        &self,
        preferences: &UserPreferences,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Option<u64>, BackendError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        let target = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
        );
        let requested = bindings(&target)?;
        if requested.is_empty() {
            return Err(error("Configure at least one shortcut first"));
        }
        let (token, previous_session) = {
            let mut state = self.state.lock().unwrap();
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error());
            }
            if state.capture != CaptureState::Idle {
                return Err(error("Desktop shortcuts suspended during shortcut capture"));
            }
            if state.pending.is_some() {
                return Err(error(
                    "Global shortcut authorization is already in progress",
                ));
            }
            if let Some(session) = state
                .session
                .as_ref()
                .filter(|session| session.live.load(Ordering::Acquire))
            {
                if session.requested == requested {
                    return Ok(None);
                }
                return Err(error(
                    "Desktop shortcuts are already active with different bindings",
                ));
            }
            if state
                .session
                .as_ref()
                .is_some_and(|session| !session.live.load(Ordering::Acquire))
            {
                state.last_error.get_or_insert_with(|| {
                    "Desktop shortcut session closed or changed; authorize it again".into()
                });
            }
            let token = state.next_token();
            state.pending = Some(PendingAuth {
                token,
                cancel: cancelled,
                requested: Some(requested),
                started: false,
                invalidated: false,
            });
            (token, state.session.take())
        };
        if let Some(session) = previous_session {
            tear_down_session(session, &self.queue);
        }
        wake(&self.waker);
        Ok(Some(token))
    }
    pub fn run_reserved_restore(
        &self,
        token: u64,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(), BackendError> {
        let requested = {
            let mut state = self.state.lock().unwrap();
            let Some((started, still_valid)) = state
                .pending
                .as_ref()
                .filter(|pending| pending.token == token)
                .map(|pending| {
                    let valid = state.capture == CaptureState::Idle
                        && !cancelled.load(Ordering::Acquire)
                        && !pending.started
                        && !pending.invalidated
                        && !pending.cancel.load(Ordering::Acquire)
                        && pending.requested.is_some();
                    (pending.started, valid)
                })
            else {
                return Err(cancelled_error());
            };
            if !still_valid {
                if !started {
                    state.pending = None;
                }
                drop(state);
                wake(&self.waker);
                return Err(cancelled_error());
            }
            let pending = state.pending.as_mut().unwrap();
            pending.started = true;
            pending.requested.clone().unwrap()
        };
        let result = self.authorize(requested, &cancelled, true, token);
        self.finish_authorization(token, &cancelled, result)
    }
    pub fn release_reserved_restore(&self, token: u64) {
        let removed = {
            let mut state = self.state.lock().unwrap();
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.token == token && !pending.started)
            {
                if let Some(pending) = state.pending.take() {
                    pending.cancel.store(true, Ordering::Release);
                }
                true
            } else {
                false
            }
        };
        if removed {
            wake(&self.waker);
        }
    }
    pub fn enable(&self, preferences: &UserPreferences) -> Result<(), BackendError> {
        self.enable_inner(preferences, Arc::new(AtomicBool::new(false)), false)
    }
    pub fn restore(&self, preferences: &UserPreferences) -> Result<(), BackendError> {
        self.restore_with_cancel(preferences, Arc::new(AtomicBool::new(false)))
    }
    pub fn restore_with_cancel(
        &self,
        preferences: &UserPreferences,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(), BackendError> {
        self.enable_inner(preferences, cancelled, true)
    }
    fn enable_inner(
        &self,
        preferences: &UserPreferences,
        cancelled: Arc<AtomicBool>,
        restoring: bool,
    ) -> Result<(), BackendError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        let target = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
        );
        let requested = bindings(&target);
        let (token, previous_session) = {
            let mut state = self.state.lock().unwrap();
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error());
            }
            match &mut state.capture {
                CaptureState::Active { resume } | CaptureState::Suspending { resume, .. } => {
                    *resume = true;
                    return Err(error("Desktop shortcuts suspended during shortcut capture"));
                }
                CaptureState::Idle => {}
            }
            if state.pending.is_some() {
                return Err(error(
                    "Global shortcut authorization is already in progress",
                ));
            }
            let token = state.next_token();
            state.pending = Some(PendingAuth {
                token,
                cancel: cancelled.clone(),
                requested: requested
                    .as_ref()
                    .ok()
                    .filter(|items| !items.is_empty())
                    .cloned(),
                started: true,
                invalidated: false,
            });
            (token, state.session.take())
        };
        if let Some(session) = previous_session {
            tear_down_session(session, &self.queue);
        }
        wake(&self.waker);
        let result = requested.and_then(|requested| {
            if requested.is_empty() {
                return Err(error("Configure at least one shortcut first"));
            }
            self.authorize(requested, &cancelled, restoring, token)
        });
        self.finish_authorization(token, &cancelled, result)
    }
    fn finish_authorization(
        &self,
        token: u64,
        cancelled: &AtomicBool,
        result: Result<Session, BackendError>,
    ) -> Result<(), BackendError> {
        let (out, notify_failure, rejected_session) = {
            let mut state = self.state.lock().unwrap();
            let owned_pending = state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.token == token);
            let invalidated = if owned_pending {
                state
                    .pending
                    .take()
                    .is_some_and(|pending| pending.invalidated)
            } else {
                true
            };
            let is_cancelled = invalidated
                || cancelled.load(Ordering::Acquire)
                || state.capture != CaptureState::Idle;
            match (result, is_cancelled) {
                (Ok(session), false) => {
                    state.session = Some(session);
                    state.last_error = None;
                    (Ok(()), false, None)
                }
                (Ok(session), true) => {
                    session.accepting.store(false, Ordering::Release);
                    session.live.store(false, Ordering::Release);
                    (Err(cancelled_error()), false, Some(session))
                }
                (Err(_), true) => (Err(cancelled_error()), false, None),
                (Err(failure), false) => {
                    state.last_error = Some(failure.message.clone());
                    (Err(failure), true, None)
                }
            }
        };
        if let Some(session) = rejected_session {
            tear_down_session(session, &self.queue);
        }
        if notify_failure {
            crate::notifications::publish(crate::notifications::Notice::AuthorizationFailed);
        }
        wake(&self.waker);
        out
    }
    fn authorize(
        &self,
        requested: Vec<Binding>,
        cancelled: &AtomicBool,
        restoring: bool,
        session_token_id: u64,
    ) -> Result<Session, BackendError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        let connection = Arc::new(
            SyncConnection::new_session().map_err(|_| error("Desktop session bus unavailable"))?,
        );
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        if !restoring {
            let portal = connection.with_proxy(DEST, PATH, TIMEOUT);
            let version: u32 = portal
                .get(API, "version")
                .map_err(|_| error("This desktop does not provide the GlobalShortcuts portal"))?;
            if version < 1 {
                return Err(error(
                    "This desktop does not provide the GlobalShortcuts portal",
                ));
            }
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        let (owner,): (String,) = connection
            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
            .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,))
            .map_err(|_| error("Desktop portal disappeared"))?;
        if owner.is_empty() || !owner.starts_with(':') {
            return Err(error("Invalid desktop portal owner"));
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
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
        let raw_session = prop_string(&created, "session_handle")
            .ok_or_else(|| error("Invalid shortcut session response"))?;
        if !raw_session.starts_with("/org/freedesktop/portal/desktop/session/") {
            return Err(error("Invalid shortcut session handle"));
        }
        let path = dbus::Path::new(raw_session)
            .map_err(|_| error("Invalid shortcut session handle"))?
            .into_static();
        let registered = (|| {
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error());
            }
            if restoring {
                let reply = request(&connection, &owner, cancelled, |handle| {
                    portal.method_call(
                        API,
                        "ListShortcuts",
                        (path.clone(), options(&[("handle_token", handle)])),
                    )
                })?;
                return parse_bound(
                    reply
                        .get("shortcuts")
                        .ok_or_else(|| error("No previously authorized shortcuts were returned"))?
                        .0
                        .as_ref(),
                );
            }
            let shortcuts: Vec<(String, PropMap)> = requested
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
        let authorized = match registered.and_then(|bound| {
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error());
            }
            resolve_authorized(&requested, bound)
        }) {
            Ok(authorized) => authorized,
            Err(failure) => {
                close_session(&connection, &owner, &path);
                return Err(failure);
            }
        };
        let actions = Arc::new(authorized.actions);
        let live = Arc::new(AtomicBool::new(true));
        let accepting = Arc::new(AtomicBool::new(true));
        let suppress_worker_close = Arc::new(AtomicBool::new(false));
        let held = Arc::new(Mutex::new(HashMap::<String, u64>::new()));
        for (member, pressed) in [("Activated", true), ("Deactivated", false)] {
            let actions = actions.clone();
            let event_accepting = accepting.clone();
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
                        if path != session {
                            return true;
                        }
                        let Some(action) = actions.get(&id) else {
                            return true;
                        };
                        let mut queue_guard = queue.lock().unwrap();
                        if !event_accepting.load(Ordering::Acquire) {
                            return true;
                        }
                        let mut held_guard = held.lock().unwrap();
                        let event = if pressed {
                            if held_guard.contains_key(&id) {
                                return true;
                            }
                            let press_id = crate::hotkeys::next_press_id();
                            held_guard.insert(id, press_id);
                            Some(action.press(press_id))
                        } else {
                            held_guard
                                .remove(&id)
                                .and_then(|press_id| action.release(press_id))
                        };
                        if let Some(event) = event {
                            queue_guard.push_back(event);
                            drop(held_guard);
                            drop(queue_guard);
                            wake(&waker);
                        }
                        true
                    },
                )
                .is_err()
            {
                accepting.store(false, Ordering::Release);
                live.store(false, Ordering::Release);
                close_session(&connection, &owner, &path);
                return Err(error("Could not subscribe to desktop shortcut events"));
            }
        }
        let failure = Arc::new(Mutex::new(None));
        for (interface, member) in [
            ("org.freedesktop.portal.Session", "Closed"),
            (API, "ShortcutsChanged"),
        ] {
            let failure = failure.clone();
            let session_live = live.clone();
            let session_accepting = accepting.clone();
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
                    session_accepting.store(false, Ordering::Release);
                    session_live.store(false, Ordering::Release);
                    release_held(&held, &actions, &queue);
                    if member == "ShortcutsChanged" {
                        close_session(connection, &portal_owner, &session);
                    }
                    wake(&waker);
                    true
                })
                .map_err(|_| {
                    accepting.store(false, Ordering::Release);
                    live.store(false, Ordering::Release);
                    close_session(&connection, &owner, &path);
                    error("Could not monitor desktop shortcut session lifecycle")
                })?;
        }
        let lost_live = live.clone();
        let lost_accepting = accepting.clone();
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
                        lost_accepting.store(false, Ordering::Release);
                        lost_live.store(false, Ordering::Release);
                        release_held(&lost_held, &lost_actions, &lost_queue);
                        wake(&lost_waker);
                    }
                    true
                },
            )
            .map_err(|_| {
                accepting.store(false, Ordering::Release);
                live.store(false, Ordering::Release);
                close_session(&connection, &owner, &path);
                error("Could not monitor portal ownership")
            })?;
        if cancelled.load(Ordering::Acquire) {
            accepting.store(false, Ordering::Release);
            live.store(false, Ordering::Release);
            close_session(&connection, &owner, &path);
            return Err(cancelled_error());
        }
        let descriptions = serde_json::json!(authorized
            .descriptions
            .iter()
            .map(|(id, description)| serde_json::json!({"id":id,"trigger":description}))
            .collect::<Vec<_>>());
        let worker = connection.clone();
        let worker_live = live.clone();
        let worker_accepting = accepting.clone();
        let worker_waker = self.waker.clone();
        let worker_held = held.clone();
        let worker_actions = actions.clone();
        let worker_queue = self.queue.clone();
        let worker_owner = owner.clone();
        let worker_failure = failure.clone();
        let worker_path = path.clone();
        let worker_suppress_close = suppress_worker_close.clone();
        let worker_handle = std::thread::Builder::new()
            .name("openless-desktop-shortcuts".into())
            .spawn(move || {
                let mut health = Instant::now();
                while worker_live.load(Ordering::Acquire) {
                    if worker.process(WORKER_POLL).is_err() || !worker.channel().is_connected() {
                        *worker_failure.lock().unwrap() = Some("transport_lost");
                        break;
                    }
                    if !worker_live.load(Ordering::Acquire) {
                        break;
                    }
                    if health.elapsed() >= HEALTH_CHECK_INTERVAL {
                        health = Instant::now();
                        match check_owner_within(&worker, &worker_owner, HEALTH_CHECK_TIMEOUT) {
                            OwnerCheck::Matches => {}
                            OwnerCheck::Disconnected => {
                                *worker_failure.lock().unwrap() = Some("transport_lost");
                                break;
                            }
                            OwnerCheck::Lost | OwnerCheck::TimedOut | OwnerCheck::Failed => {
                                *worker_failure.lock().unwrap() = Some("owner_lost");
                                break;
                            }
                        }
                    }
                }
                worker_accepting.store(false, Ordering::Release);
                worker_live.store(false, Ordering::Release);
                release_held(&worker_held, &worker_actions, &worker_queue);
                let failure_reason = *worker_failure.lock().unwrap();
                if !worker_suppress_close.load(Ordering::Acquire)
                    && !matches!(
                        failure_reason,
                        Some(
                            "session_closed" | "owner_lost" | "transport_lost" | "bindings_changed"
                        )
                    )
                {
                    close_session(&worker, &worker_owner, &worker_path);
                }
                if matches!(
                    failure_reason,
                    Some("owner_lost" | "transport_lost" | "bindings_changed")
                ) {
                    crate::notifications::publish(
                        crate::notifications::Notice::AuthorizationFailed,
                    );
                }
                wake(&worker_waker);
            })
            .map_err(|_| {
                accepting.store(false, Ordering::Release);
                live.store(false, Ordering::Release);
                close_session(&connection, &owner, &path);
                error("Desktop shortcut listener could not start")
            })?;
        Ok(Session {
            connection,
            owner,
            path,
            token: session_token_id,
            live,
            accepting,
            suppress_worker_close,
            held,
            actions,
            worker: Some(worker_handle),
            requested,
            descriptions,
            missing: authorized.missing,
            failure,
        })
    }
}
fn tear_down_session(session: Session, queue: &Mutex<VecDeque<LinuxHotkeyEvent>>) {
    session.accepting.store(false, Ordering::Release);
    session.live.store(false, Ordering::Release);
    release_held(&session.held, &session.actions, queue);
    // The worker thread owns `session.connection` exclusively while alive and
    // sends fire-and-forget `Session.Close` as soon as it sees `live == false`.
    drop(session);
}
fn close_session_for_capture(
    mut session: Session,
    queue: &Mutex<VecDeque<LinuxHotkeyEvent>>,
    timeout: Duration,
) -> CaptureCloseOutcome {
    let deadline = Instant::now() + timeout;
    session.accepting.store(false, Ordering::Release);
    session.suppress_worker_close.store(true, Ordering::Release);
    session.live.store(false, Ordering::Release);
    release_held(&session.held, &session.actions, queue);
    if let Some(worker) = session.worker.take() {
        let _ = worker.join();
    }
    match *session.failure.lock().unwrap() {
        Some("session_closed") => CaptureCloseOutcome::AlreadyClosedByPortal,
        Some("owner_lost") => CaptureCloseOutcome::OwnerLost,
        Some("transport_lost") => CaptureCloseOutcome::Disconnected,
        Some("bindings_changed") => {
            match close_session_sync(&session.connection, &session.owner, &session.path, deadline) {
                CaptureCloseOutcome::Confirmed => CaptureCloseOutcome::AlreadyClosedByPortal,
                other => other,
            }
        }
        _ => close_session_sync(&session.connection, &session.owner, &session.path, deadline),
    }
}
fn close_session_sync(
    connection: &SyncConnection,
    owner: &str,
    path: &dbus::Path<'static>,
    deadline: Instant,
) -> CaptureCloseOutcome {
    if !connection.channel().is_connected() {
        return CaptureCloseOutcome::Disconnected;
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    match check_owner_within(connection, owner, remaining) {
        OwnerCheck::Matches => {}
        OwnerCheck::Lost => {
            // Best-effort cleanup to the pinned previous owner only; never contact
            // a replacement owner and never report a confirmed release.
            close_session(connection, owner, path);
            return CaptureCloseOutcome::OwnerLost;
        }
        OwnerCheck::Disconnected => return CaptureCloseOutcome::Disconnected,
        OwnerCheck::TimedOut => return CaptureCloseOutcome::TimedOut,
        OwnerCheck::Failed => return CaptureCloseOutcome::Failed,
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining < Duration::from_millis(1) {
        return CaptureCloseOutcome::TimedOut;
    }
    let Ok(mut message) = dbus::Message::new_method_call(
        owner,
        path.clone(),
        "org.freedesktop.portal.Session",
        "Close",
    ) else {
        return CaptureCloseOutcome::Failed;
    };
    message.set_auto_start(false);
    match connection.send_with_reply_and_block(message, remaining) {
        Ok(reply) => {
            if !reply.sender().is_some_and(|sender| &*sender == owner) {
                return CaptureCloseOutcome::OwnerLost;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            match check_owner_within(connection, owner, remaining) {
                OwnerCheck::Matches => CaptureCloseOutcome::Confirmed,
                OwnerCheck::Lost => CaptureCloseOutcome::OwnerLost,
                OwnerCheck::Disconnected => CaptureCloseOutcome::Disconnected,
                OwnerCheck::TimedOut => CaptureCloseOutcome::TimedOut,
                OwnerCheck::Failed => CaptureCloseOutcome::Failed,
            }
        }
        Err(err) => match classify_close_error(connection.channel().is_connected(), err.name()) {
            CloseErrorKind::UnknownObject => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match check_owner_within(connection, owner, remaining) {
                    OwnerCheck::Matches => CaptureCloseOutcome::Confirmed,
                    OwnerCheck::Lost => CaptureCloseOutcome::OwnerLost,
                    OwnerCheck::Disconnected => CaptureCloseOutcome::Disconnected,
                    OwnerCheck::TimedOut => CaptureCloseOutcome::TimedOut,
                    OwnerCheck::Failed => CaptureCloseOutcome::Failed,
                }
            }
            CloseErrorKind::OwnerLost => CaptureCloseOutcome::OwnerLost,
            CloseErrorKind::Disconnected => CaptureCloseOutcome::Disconnected,
            CloseErrorKind::TimedOut => CaptureCloseOutcome::TimedOut,
            CloseErrorKind::Failed => CaptureCloseOutcome::Failed,
        },
    }
}
fn classify_owner_error(connected: bool, error_name: Option<&str>) -> OwnerCheck {
    if !connected
        || matches!(
            error_name,
            Some("org.freedesktop.DBus.Error.Disconnected" | "org.freedesktop.DBus.Error.IOError")
        )
    {
        OwnerCheck::Disconnected
    } else if matches!(
        error_name,
        Some(
            "org.freedesktop.DBus.Error.NameHasNoOwner"
                | "org.freedesktop.DBus.Error.ServiceUnknown"
        )
    ) {
        OwnerCheck::Lost
    } else if matches!(
        error_name,
        Some("org.freedesktop.DBus.Error.NoReply" | "org.freedesktop.DBus.Error.Timeout")
    ) {
        OwnerCheck::TimedOut
    } else {
        OwnerCheck::Failed
    }
}
fn classify_close_error(connected: bool, error_name: Option<&str>) -> CloseErrorKind {
    if !connected
        || matches!(
            error_name,
            Some("org.freedesktop.DBus.Error.Disconnected" | "org.freedesktop.DBus.Error.IOError")
        )
    {
        CloseErrorKind::Disconnected
    } else if error_name == Some("org.freedesktop.DBus.Error.UnknownObject") {
        CloseErrorKind::UnknownObject
    } else if matches!(
        error_name,
        Some(
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        )
    ) {
        CloseErrorKind::OwnerLost
    } else if matches!(
        error_name,
        Some("org.freedesktop.DBus.Error.NoReply" | "org.freedesktop.DBus.Error.Timeout")
    ) {
        CloseErrorKind::TimedOut
    } else {
        CloseErrorKind::Failed
    }
}
fn check_owner_within(
    connection: &SyncConnection,
    expected: &str,
    timeout: Duration,
) -> OwnerCheck {
    if !connection.channel().is_connected() {
        return OwnerCheck::Disconnected;
    }
    if timeout < Duration::from_millis(1) {
        return OwnerCheck::TimedOut;
    }
    let owner: Result<(String,), dbus::Error> = connection
        .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout)
        .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,));
    match owner {
        Ok((current,)) if current == expected => OwnerCheck::Matches,
        Ok(_) => OwnerCheck::Lost,
        Err(err) => classify_owner_error(connection.channel().is_connected(), err.name()),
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
fn wake(waker: &Mutex<Option<std::thread::Thread>>) {
    let thread = waker.lock().unwrap().clone();
    if let Some(thread) = thread {
        thread.unpark();
    }
}
fn close_session(connection: &SyncConnection, owner: &str, path: &dbus::Path<'_>) {
    if !connection.channel().is_connected() {
        return;
    }
    if let Ok(mut message) = dbus::Message::new_method_call(
        owner,
        path.clone(),
        "org.freedesktop.portal.Session",
        "Close",
    ) {
        message.set_no_reply(true);
        message.set_auto_start(false);
        if connection.send(message).is_ok() {
            connection.channel().flush();
        }
    }
}
fn request(
    connection: &SyncConnection,
    owner: &str,
    cancelled: &AtomicBool,
    call: impl FnOnce(&str) -> Result<(dbus::Path<'static>,), dbus::Error>,
) -> Result<PropMap, BackendError> {
    if cancelled.load(Ordering::Acquire) {
        return Err(cancelled_error());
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
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_error());
        }
        let (path,) = call(&handle).map_err(|_| error("Desktop shortcut request failed"))?;
        if path.to_string() != expected {
            return Err(error("Desktop returned an unexpected request handle"));
        }
        let close_request = || {
            if !connection.channel().is_connected() {
                return;
            }
            if let Ok(mut message) = dbus::Message::new_method_call(
                owner,
                path.clone(),
                "org.freedesktop.portal.Request",
                "Close",
            ) {
                message.set_no_reply(true);
                message.set_auto_start(false);
                if connection.send(message).is_ok() {
                    connection.channel().flush();
                }
            }
        };
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut last_owner_check: Option<Instant> = None;
        loop {
            if cancelled.load(Ordering::Acquire) {
                close_request();
                return Err(cancelled_error());
            }
            if !connection.channel().is_connected() {
                return Err(error("Desktop portal connection failed"));
            }
            if last_owner_check
                .is_none_or(|checked| checked.elapsed() >= REQUEST_OWNER_CHECK_INTERVAL)
            {
                last_owner_check = Some(Instant::now());
                match check_owner_within(connection, owner, TIMEOUT) {
                    OwnerCheck::Matches => {}
                    OwnerCheck::Disconnected => {
                        return Err(error("Desktop portal connection failed"));
                    }
                    OwnerCheck::Lost | OwnerCheck::TimedOut | OwnerCheck::Failed => {
                        return Err(error(
                            "Desktop portal owner changed; authorize shortcuts again",
                        ));
                    }
                }
            }
            if cancelled.load(Ordering::Acquire) {
                close_request();
                return Err(cancelled_error());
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
            if Instant::now() >= deadline {
                close_request();
                return Err(error("Desktop shortcut authorization timed out"));
            }
            connection
                .process(REQUEST_POLL)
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
            .filter(|id| !id.is_empty())
            .ok_or_else(|| error("Invalid shortcut identifier"))?
            .to_string();
        let mut props = fields
            .next()
            .and_then(|props| props.as_iter())
            .ok_or_else(|| error("Invalid shortcut description"))?;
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
            ("qa".into(), 44),
        ]));
        let actions = HashMap::from([
            ("dictation".into(), Action::Dictation),
            ("translation".into(), Action::Translation),
            ("qa".into(), Action::Qa),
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
        let status = GlobalShortcuts::default().status();
        assert!(!status["reauthorizationRequired"].as_bool().unwrap());
        assert_eq!(status["partial"], false);
        assert_eq!(status["shortcuts"], serde_json::json!([]));
        assert_eq!(status["missingShortcuts"], serde_json::json!([]));
        assert!(!GlobalShortcuts::default().has_shortcut("dictation"));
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
        let empty_id = vec![(
            "".to_string(),
            options(&[("trigger_description", "Ctrl+Space")]),
        )];
        assert!(parse_bound(&empty_id).is_err());
        let binding = openless_core::shared_types::ShortcutBinding {
            primary: "Space".into(),
            modifiers: vec!["ctrl".into(), "alt".into()],
        };
        assert_eq!(
            GlobalShortcuts::preferred_trigger(&binding).as_deref(),
            Some("CTRL+ALT+space")
        );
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
                primary: "F13".into(),
                modifiers: vec![]
            })
            .as_deref(),
            Some("F13")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "F20".into(),
                modifiers: vec!["ctrl".into(), "super".into()]
            })
            .as_deref(),
            Some("CTRL+LOGO+F20")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "ScrollLock".into(),
                modifiers: vec![]
            })
            .as_deref(),
            Some("Scroll_Lock")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "Scroll_Lock".into(),
                modifiers: vec![]
            })
            .as_deref(),
            Some("Scroll_Lock")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "Menu".into(),
                modifiers: vec!["alt".into()]
            })
            .as_deref(),
            Some("ALT+Menu")
        );
        assert_eq!(
            trigger(&openless_core::shared_types::ShortcutBinding {
                primary: "ContextMenu".into(),
                modifiers: vec![]
            })
            .as_deref(),
            Some("Menu")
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
        assert!(trigger(&openless_core::shared_types::ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["ctrl-left".into()]
        })
        .is_none());
    }
    #[test]
    fn partial_binding_validation_and_non_binding_preference_stability() {
        let profile = crate::default_linux_platform_profile();
        let mut prefs = UserPreferences::default_for_profile(&profile);
        prefs.qa_hotkey = Some(openless_core::shared_types::ShortcutBinding {
            primary: ";".into(),
            modifiers: vec!["ctrl".into()],
        });
        let requested = bindings(&HotkeyRuntimeTarget::from_preferences(&prefs, &profile)).unwrap();
        let partial = resolve_authorized(
            &requested,
            vec![
                ("dictation".into(), "Ctrl+Space".into()),
                ("unknown".into(), "Ctrl+X".into()),
            ],
        )
        .unwrap();
        assert_eq!(partial.actions.len(), 1);
        assert!(partial.actions.contains_key("dictation"));
        assert!(!partial.actions.contains_key("qa"));
        assert_eq!(
            partial.descriptions,
            vec![("dictation".into(), "Ctrl+Space".into())]
        );
        assert!(partial.missing.iter().any(|id| id == "switch_style"));
        assert!(!partial.missing.iter().any(|id| id == "qa"));
        assert!(!requested.iter().any(|binding| binding.id == "qa"));
        assert!(resolve_authorized(&requested, vec![("unknown".into(), "Ctrl+X".into())]).is_err());
        assert!(resolve_authorized(
            &requested,
            vec![
                ("dictation".into(), "Ctrl+Space".into()),
                ("dictation".into(), "Ctrl+Alt+Space".into())
            ]
        )
        .is_err());
        assert!(resolve_authorized(&requested, vec![("".into(), "Ctrl+Space".into())]).is_err());
        let mut toggled = prefs.clone();
        toggled.hotkey.mode =
            if prefs.hotkey.mode == openless_core::shared_types::HotkeyMode::Toggle {
                openless_core::shared_types::HotkeyMode::Hold
            } else {
                openless_core::shared_types::HotkeyMode::Toggle
            };
        toggled.qa_companion_key = "Enter".into();
        toggled.coding_agent_panel_hotkey = Some(openless_core::shared_types::ShortcutBinding {
            primary: "F13".into(),
            modifiers: vec![],
        });
        assert!(bindings_match(&requested, &toggled));
        let mut rebound = prefs.clone();
        rebound.dictation_hotkey = openless_core::shared_types::ShortcutBinding {
            primary: "F13".into(),
            modifiers: vec![],
        };
        assert!(!bindings_match(&requested, &rebound));
        let mut dup_pack = prefs;
        dup_pack.style_pack_hotkeys = vec![
            openless_core::shared_types::StylePackHotkey {
                pack_id: "code".into(),
                binding: openless_core::shared_types::ShortcutBinding {
                    primary: "F13".into(),
                    modifiers: vec![],
                },
            },
            openless_core::shared_types::StylePackHotkey {
                pack_id: "code".into(),
                binding: openless_core::shared_types::ShortcutBinding {
                    primary: "F14".into(),
                    modifiers: vec![],
                },
            },
        ];
        assert!(bindings(&HotkeyRuntimeTarget::from_preferences(&dup_pack, &profile)).is_err());
    }
    #[test]
    fn close_error_and_owner_classification_never_fabricates_success() {
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.UnknownObject")),
            CloseErrorKind::UnknownObject
        );
        assert_eq!(
            classify_close_error(false, Some("org.freedesktop.DBus.Error.UnknownObject")),
            CloseErrorKind::Disconnected
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.Disconnected")),
            CloseErrorKind::Disconnected
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.IOError")),
            CloseErrorKind::Disconnected
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.ServiceUnknown")),
            CloseErrorKind::OwnerLost
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.NameHasNoOwner")),
            CloseErrorKind::OwnerLost
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.NoReply")),
            CloseErrorKind::TimedOut
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.Timeout")),
            CloseErrorKind::TimedOut
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.Failed")),
            CloseErrorKind::Failed
        );
        assert_eq!(
            classify_close_error(true, Some("org.freedesktop.DBus.Error.AccessDenied")),
            CloseErrorKind::Failed
        );
        assert_eq!(classify_close_error(true, None), CloseErrorKind::Failed);

        assert_eq!(
            classify_owner_error(true, Some("org.freedesktop.DBus.Error.NameHasNoOwner")),
            OwnerCheck::Lost
        );
        assert_eq!(
            classify_owner_error(true, Some("org.freedesktop.DBus.Error.ServiceUnknown")),
            OwnerCheck::Lost
        );
        assert_eq!(
            classify_owner_error(false, Some("org.freedesktop.DBus.Error.NameHasNoOwner")),
            OwnerCheck::Disconnected
        );
        assert_eq!(
            classify_owner_error(true, Some("org.freedesktop.DBus.Error.Disconnected")),
            OwnerCheck::Disconnected
        );
        assert_eq!(
            classify_owner_error(true, Some("org.freedesktop.DBus.Error.NoReply")),
            OwnerCheck::TimedOut
        );
        assert_eq!(
            classify_owner_error(true, Some("org.freedesktop.DBus.Error.Failed")),
            OwnerCheck::Failed
        );
    }
    #[test]
    fn reserved_restore_cancelled_before_start_marks_reauth_and_blocks_resurrection() {
        let profile = crate::default_linux_platform_profile();
        let prefs = UserPreferences::default_for_profile(&profile);
        let mut hold_prefs = prefs.clone();
        hold_prefs.hotkey.mode =
            if prefs.hotkey.mode == openless_core::shared_types::HotkeyMode::Toggle {
                openless_core::shared_types::HotkeyMode::Hold
            } else {
                openless_core::shared_types::HotkeyMode::Toggle
            };
        let mut rebound = prefs.clone();
        rebound.dictation_hotkey = openless_core::shared_types::ShortcutBinding {
            primary: "F13".into(),
            modifiers: vec![],
        };

        let global = GlobalShortcuts::default();
        assert!(!global.check_preferences_changed(&rebound));
        assert_eq!(global.status()["reauthorizationRequired"], false);
        assert!(global.status()["error"].is_null());

        let cancel = Arc::new(AtomicBool::new(false));
        let token = global
            .reserve_restore(&prefs, cancel.clone())
            .unwrap()
            .expect("should reserve restore slot");
        assert_eq!(global.status()["authorizing"], true);
        assert_eq!(global.status()["enabled"], false);
        assert!(global.matches_preferences(&prefs));
        assert!(global.matches_preferences(&hold_prefs));
        assert!(!global.matches_preferences(&rebound));

        // Duplicate authorization attempts are rejected while the reservation is active.
        assert!(global.enable(&prefs).is_err());
        assert!(global
            .reserve_restore(&prefs, Arc::new(AtomicBool::new(false)))
            .is_err());

        // Non-binding preference updates must not cancel the reserved restore.
        assert!(!global.check_preferences_changed(&hold_prefs));
        assert!(!cancel.load(Ordering::Acquire));
        assert_eq!(global.status()["authorizing"], true);
        assert_eq!(global.status()["reauthorizationRequired"], false);

        // Binding changes before the restore thread starts must cancel it,
        // release the unstarted slot, and mark reauthorization required.
        assert!(global.check_preferences_changed(&rebound));
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(global.status()["authorizing"], false);
        assert_eq!(global.status()["enabled"], false);
        assert_eq!(global.status()["reauthorizationRequired"], true);
        assert_eq!(global.status()["error"], PREFS_CHANGED_ERROR);

        // A late restore attempt with the invalidated token cannot start or clear last_error.
        assert!(global.run_reserved_restore(token, cancel).is_err());
        assert_eq!(global.status()["enabled"], false);
        assert_eq!(global.status()["authorizing"], false);
        assert_eq!(global.status()["reauthorizationRequired"], true);
        assert_eq!(global.status()["error"], PREFS_CHANGED_ERROR);

        // Because the unstarted slot was cleared, a fresh reservation for the new bindings works.
        let next_cancel = Arc::new(AtomicBool::new(false));
        let next_token = global
            .reserve_restore(&rebound, next_cancel.clone())
            .unwrap()
            .expect("should reserve fresh slot after unstarted cancellation");
        assert_ne!(next_token, token);
        // Stale token cancellation/disable must never affect the newer token.
        global.cancel_pending_token(token);
        global.disable_if_token(token);
        assert!(!next_cancel.load(Ordering::Acquire));
        assert_eq!(global.status()["authorizing"], true);
        global.release_reserved_restore(next_token);
        assert!(next_cancel.load(Ordering::Acquire));
        assert_eq!(global.status()["authorizing"], false);
    }
}
