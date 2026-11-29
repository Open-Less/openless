//! Optional AT-SPI text targets. Enabling observes focus metadata only; document
//! reads require an explicit full-field capture or opted-in cursor context.
//! Never starts an IME, guesses a field from a window title, or sends Ctrl+A.
use std::sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Mutex};
use std::time::{Duration, Instant};
use dbus::blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection};
use openless_core::{BackendError, BackendErrorCode};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE: &str = "org.a11y.atspi.EditableText";
const TIMEOUT: Duration = Duration::from_millis(500);
const MAX_CHARS: i32 = 65_536;
fn unavailable() -> BackendError { BackendError::new(BackendErrorCode::Unsupported, "No verified editable AT-SPI text target; enable accessibility capture and focus the intended text field first") }
fn changed() -> BackendError { BackendError::new(BackendErrorCode::InvalidState, "The original text target changed or was revoked; capture it again. No replacement was performed") }
fn outcome_unknown(message: &'static str) -> BackendError { BackendError::new(BackendErrorCode::OutcomeUnknown, message) }

#[derive(Default)]
pub struct TextAccess {
    enabled: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    target: Arc<Mutex<Option<NativeTarget>>>,
}
#[derive(Clone)]
struct NativeTarget {
    connection: Arc<SyncConnection>,
    owner: String,
    path: dbus::Path<'static>,
    captured: Instant,
    epoch: u64,
    generation: Arc<AtomicU64>,
    enabled: Arc<AtomicBool>,
    program: String,
    alive: Arc<AtomicBool>,
}

impl TextAccess {
    pub fn status(&self) -> serde_json::Value {
        let enabled=self.enabled.load(Ordering::Acquire);
        let available=enabled && self.target.lock().unwrap().as_ref().is_some_and(|target| target.alive.load(Ordering::Acquire) && target.epoch==self.generation.load(Ordering::Acquire) && target.captured.elapsed()<Duration::from_secs(1800));
        serde_json::json!({ "enabled": enabled, "targetAvailable": available })
    }
    pub fn disable(&self) {
        self.enabled.store(false, Ordering::Release);
        self.generation.fetch_add(1, Ordering::AcqRel);
        *self.target.lock().unwrap() = None;
    }
    /// Explicit activation only. Resolve an already running accessibility bus;
    /// checking status never activates the bus or registers an event listener.
    pub fn enable(&self) -> Result<(), BackendError> {
        if self.enabled.load(Ordering::Acquire) { return Ok(()); }
        *self.target.lock().unwrap()=None;
        let session = SyncConnection::new_session().map_err(|_| unavailable())?;
        let bus = session.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
        let (owner,): (String,) = bus.method_call("org.freedesktop.DBus", "GetNameOwner", ("org.a11y.Bus",)).map_err(|_| unavailable())?;
        let (address,): (String,) = session.with_proxy(owner, "/org/a11y/bus", TIMEOUT)
            .method_call("org.a11y.Bus", "GetAddress", ()).map_err(|_| unavailable())?;
        let events = SyncConnection::new_address(&address).map_err(|_| unavailable())?;
        let metadata = Arc::new(SyncConnection::new_address(&address).map_err(|_| unavailable())?);
        let bus = metadata.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
        let (registry,): (String,) = bus.method_call("org.freedesktop.DBus", "GetNameOwner", ("org.a11y.atspi.Registry",)).map_err(|_| unavailable())?;
        let epoch = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let target = self.target.clone(); let generation = self.generation.clone(); let enabled = self.enabled.clone();
        let gui_pid = std::env::var_os("OPENLESS_GUI_EXECUTABLE").map(|_| unsafe { libc::getppid() as u32 });
        let metadata_for_events = metadata.clone(); let enabled_for_events = enabled.clone(); let generation_for_events = generation.clone();
        let leases = Arc::new(Mutex::new(std::collections::HashMap::<(String,String),std::sync::Weak<AtomicBool>>::new()));
        events.add_match(dbus::message::MatchRule::new_signal("org.a11y.atspi.Event.Object", "StateChanged"), move |_: (), _, message| {
            if !enabled_for_events.load(Ordering::Acquire) || generation_for_events.load(Ordering::Acquire) != epoch { return true; }
            let mut args = message.iter_init();
            let detail = args.read::<String>().unwrap_or_default();
            let focused = args.read::<i32>().unwrap_or(0);
            if std::env::var_os("OPENLESS_TEXT_TRACE").is_some() { eprintln!("[text-access] focus event detail={detail} state={focused}"); }
            if detail == "defunct" && focused == 1 {
                if let (Some(owner),Some(path)) = (message.sender(),message.path()) {
                    let key=(owner.to_string(),path.to_string());
                    if let Some(lease)=leases.lock().unwrap().remove(&key).and_then(|lease|lease.upgrade()) { lease.store(false,Ordering::Release); }
                    let mut current=target.lock().unwrap();
                    if current.as_ref().is_some_and(|target|target.owner==key.0 && target.path.to_string()==key.1) { *current=None; }
                }
                return true;
            }
            if detail != "focused" || focused != 1 { return true; }
            let Some(owner) = message.sender().map(|owner| owner.to_string()) else { return true; };
            let Some(path) = message.path().map(|path| path.into_static()) else { return true; };
            let bus = metadata_for_events.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
            let Ok((pid,)): Result<(u32,), _> = bus.method_call("org.freedesktop.DBus", "GetConnectionUnixProcessID", (owner.clone(),)) else { return true; };
            if owned_process(pid, gui_pid) { return true; }
            let program = std::fs::read_link(format!("/proc/{pid}/exe")).ok().and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_default();
            let alive = {
                let mut leases=leases.lock().unwrap(); leases.retain(|_,lease|lease.strong_count()>0);
                let key=(owner.clone(),path.to_string());
                let alive=leases.get(&key).and_then(|lease|lease.upgrade()).unwrap_or_else(||Arc::new(AtomicBool::new(true)));
                leases.insert(key,Arc::downgrade(&alive)); alive
            };
            let candidate = NativeTarget { connection: metadata_for_events.clone(), owner, path, captured: Instant::now(), epoch,
                generation: generation_for_events.clone(), enabled: enabled_for_events.clone(), program, alive };
            let valid = candidate.validate();
            if std::env::var_os("OPENLESS_TEXT_TRACE").is_some() { eprintln!("[text-access] editable target verified={}", valid.is_ok()); }
            *target.lock().unwrap() = valid.ok().map(|_| candidate);
            true
        }).map_err(|_| unavailable())?;
        let registry = events.with_proxy(registry, "/org/a11y/atspi/registry", TIMEOUT);
        for event in ["object:state-changed:focused", "object:state-changed:defunct"] {
            let _: () = registry.method_call("org.a11y.atspi.Registry", "RegisterEvent", (event, Vec::<String>::new(), "")).map_err(|_| unavailable())?;
        }
        self.enabled.store(true, Ordering::Release);
        std::thread::Builder::new().name("openless-text-focus".into()).spawn(move || {
            while enabled.load(Ordering::Acquire) && generation.load(Ordering::Acquire) == epoch {
                if events.process(Duration::from_secs(1)).is_err() { break; }
            }
            if generation.load(Ordering::Acquire) == epoch { enabled.store(false, Ordering::Release); }
        }).map_err(|_| { self.disable(); unavailable() })?;
        Ok(())
    }
    pub fn capture_field(&self) -> Result<EditableField, BackendError> {
        let target = self.target.lock().unwrap().clone().ok_or_else(unavailable)?;
        target.validate()?;
        let original = target.read()?;
        Ok(EditableField { target, original })
    }
    /// Captures the currently selected text span on the verified focused editable
    /// AT-SPI control, enabling direct in-place selection replacement without Fcitx5.
    pub fn capture_selection(&self) -> Result<EditableSelection, BackendError> {
        let target = self.target.lock().unwrap().clone().ok_or_else(unavailable)?;
        target.validate()?;
        let proxy = target.proxy();
        let (selections,): (i32,) = proxy.method_call(TEXT, "GetNSelections", ()).map_err(|_| unavailable())?;
        if selections <= 0 { return Err(unavailable()); }
        let (start, end): (i32, i32) = proxy.method_call(TEXT, "GetSelection", (0i32,)).map_err(|_| unavailable())?;
        let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
        if lo < 0 || hi <= lo || hi - lo > MAX_CHARS { return Err(unavailable()); }
        let (text,): (String,) = proxy.method_call(TEXT, "GetText", (lo, hi)).map_err(|_| unavailable())?;
        if text.trim().is_empty() { return Err(unavailable()); }
        target.ensure_live()?;
        Ok(EditableSelection { target, start: lo, end: hi, original: text })
    }
    pub(crate) fn capture_insertion(&self) -> Result<InsertionTarget, BackendError> {
        let target = self.target.lock().unwrap().clone().ok_or_else(unavailable)?;
        target.validate()?;
        let proxy = target.proxy();
        let count: i32 = proxy.get(TEXT, "CharacterCount").map_err(|_| unavailable())?;
        let caret: i32 = proxy.get(TEXT, "CaretOffset").map_err(|_| unavailable())?;
        let (selections,): (i32,) = proxy.method_call(TEXT, "GetNSelections", ()).map_err(|_| unavailable())?;
        if selections > 0 {
            let (start, end): (i32, i32) = proxy.method_call(TEXT, "GetSelection", (0i32,)).map_err(|_| unavailable())?;
            if start != end { return Err(unavailable()); }
        }
        if !(0..=MAX_CHARS).contains(&count) || caret < 0 || caret > count { return Err(unavailable()); }
        Ok(InsertionTarget { target, count, caret })
    }
}
fn owned_process(mut pid: u32, gui_pid: Option<u32>) -> bool {
    if pid == std::process::id() { return true; }
    let Some(gui_pid) = gui_pid else { return false; };
    for _ in 0..16 {
        if pid == gui_pid { return true; }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { break; };
        let Some((_, tail)) = stat.rsplit_once(") ") else { break; };
        let Some(parent) = tail.split_whitespace().nth(1).and_then(|value| value.parse().ok()) else { break; };
        if parent == 0 || parent == pid { break; } pid = parent;
    }
    false
}
fn permitted(role: u32, state: &[u32]) -> bool {
    let has = |bit: usize| state.get(bit / 32).is_some_and(|word| word & (1 << (bit % 32)) != 0);
    matches!(role, 61 | 79) && has(7) && (has(8) || has(24)) && !has(6) && !has(43)
}
impl NativeTarget {
    fn proxy(&self) -> dbus::blocking::Proxy<'_, &SyncConnection> { self.connection.with_proxy(self.owner.as_str(), self.path.clone(), TIMEOUT) }
    fn ensure_live(&self) -> Result<(), BackendError> {
        if !self.alive.load(Ordering::Acquire) || !self.enabled.load(Ordering::Acquire) || self.generation.load(Ordering::Acquire) != self.epoch || self.captured.elapsed() > Duration::from_secs(1800) { return Err(changed()); }
        Ok(())
    }
    fn validate(&self) -> Result<(), BackendError> {
        self.ensure_live()?;
        if crate::host_context::is_sensitive_program(&self.program) { return Err(unavailable()); }
        let proxy = self.proxy();
        let (role,): (u32,) = proxy.method_call(ACCESSIBLE, "GetRole", ()).map_err(|_| unavailable())?;
        let (states,): (Vec<u32>,) = proxy.method_call(ACCESSIBLE, "GetState", ()).map_err(|_| unavailable())?;
        let (interfaces,): (Vec<String>,) = proxy.method_call(ACCESSIBLE, "GetInterfaces", ()).map_err(|_| unavailable())?;
        if std::env::var_os("OPENLESS_TEXT_TRACE").is_some() { eprintln!("[text-access] role={role} state={states:?} interfaces={interfaces:?}"); }
        if !permitted(role, &states) || !interfaces.iter().any(|value| value == TEXT) || !interfaces.iter().any(|value| value == EDITABLE) { return Err(unavailable()); }
        Ok(())
    }
    fn read(&self) -> Result<String, BackendError> {
        self.validate()?;
        let proxy = self.proxy();
        let count: i32 = proxy.get(TEXT, "CharacterCount").map_err(|_| unavailable())?;
        if !(0..=MAX_CHARS).contains(&count) { return Err(unavailable()); }
        let (text,): (String,) = proxy.method_call(TEXT, "GetText", (0i32, -1i32)).map_err(|_| unavailable())?;
        if text.chars().count() != count as usize { return Err(changed()); }
        self.ensure_live()?;
        Ok(text)
    }
}
/// Sensitive field contents deliberately have no Debug/Serialize implementation.
pub struct EditableField { target: NativeTarget, original: String }
impl EditableField {
    pub fn original(&self) -> &str { &self.original }
    pub fn replace(&self, expected: &str, replacement: &str) -> Result<(), BackendError> {
        if expected != self.original || replacement.chars().count() > MAX_CHARS as usize || self.target.read()? != expected { return Err(changed()); }
        self.target.ensure_live()?;
        let (accepted,): (bool,) = self.target.proxy().method_call(EDITABLE, "SetTextContents", (replacement,)).map_err(|_| outcome_unknown("Text replacement was sent but could not be verified; inspect the original field before retrying"))?;
        if !accepted { return Err(unavailable()); }
        match self.target.read() {
            Ok(text) if text == replacement => Ok(()),
            _ => Err(BackendError::new(BackendErrorCode::OutcomeUnknown, "Text writeback could not be verified; inspect the original application before retrying")),
        }
    }
}
/// Frozen AT-SPI editable selection span (supports verified replace & revert).
pub struct EditableSelection { target: NativeTarget, start: i32, end: i32, original: String }
impl EditableSelection {
    pub fn original(&self) -> &str { &self.original }
    pub fn program(&self) -> &str { &self.target.program }
    pub fn replace(&self, expected: &str, replacement: &str) -> Result<(), BackendError> {
        if expected != self.original || replacement.chars().count() > MAX_CHARS as usize {
            return Err(changed());
        }
        self.target.validate()?;
        let proxy = self.target.proxy();
        let (current,): (String,) = proxy.method_call(TEXT, "GetText", (self.start, self.end)).map_err(|_| unavailable())?;
        if current != expected { return Err(changed()); }
        self.target.ensure_live()?;
        let (deleted,): (bool,) = proxy.method_call(EDITABLE, "DeleteText", (self.start, self.end)).map_err(|_| outcome_unknown("Selection deletion was sent but could not be verified; inspect the original field before retrying"))?;
        if !deleted { return Err(unavailable()); }
        let bytes = i32::try_from(replacement.len()).map_err(|_| unavailable())?;
        let (inserted,): (bool,) = proxy.method_call(EDITABLE, "InsertText", (self.start, replacement, bytes)).map_err(|_| BackendError::new(BackendErrorCode::OutcomeUnknown, "Selection replacement could not be verified; inspect the original field"))?;
        if !inserted { return Err(BackendError::new(BackendErrorCode::OutcomeUnknown, "Selection replacement could not be verified; inspect the original field")); }
        Ok(())
    }
    pub fn revert(&self, expected_replacement: &str) -> Result<(), BackendError> {
        self.target.validate()?;
        let proxy = self.target.proxy();
        let rep_end = self.start + i32::try_from(expected_replacement.chars().count()).map_err(|_| changed())?;
        let (current,): (String,) = proxy.method_call(TEXT, "GetText", (self.start, rep_end)).map_err(|_| unavailable())?;
        if current != expected_replacement { return Err(changed()); }
        self.target.ensure_live()?;
        let (deleted,): (bool,) = proxy.method_call(EDITABLE, "DeleteText", (self.start, rep_end)).map_err(|_| outcome_unknown("Selection revert deletion was sent but could not be verified; inspect the original field before retrying"))?;
        if !deleted { return Err(unavailable()); }
        let bytes = i32::try_from(self.original.len()).map_err(|_| unavailable())?;
        let (inserted,): (bool,) = proxy.method_call(EDITABLE, "InsertText", (self.start, self.original.as_str(), bytes)).map_err(|_| BackendError::new(BackendErrorCode::OutcomeUnknown, "Selection revert could not be verified; inspect the original field"))?;
        if !inserted { return Err(BackendError::new(BackendErrorCode::OutcomeUnknown, "Selection revert could not be verified; inspect the original field")); }
        Ok(())
    }
}
#[derive(Clone)]
pub(crate) struct InsertionTarget { target: NativeTarget, count: i32, caret: i32 }
impl openless_core::ports::HostContextAdapter for InsertionTarget {
    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        let program = &self.target.program;
        if program.is_empty() || matches!(program.as_str(), "electron" | "node" | "java") || program.starts_with("python") { return None; }
        Some(openless_core::app_style_routing::InputApp { id: format!("linux:{program}"), name: program.clone() })
    }
    fn capture(&self, include_cursor: bool) -> futures_util::future::BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let target = self.clone();
        Box::pin(async move {
            let front_app = Some(target.target.program.clone());
            if !include_cursor { return Ok(openless_core::HostContextCapture { front_app, cursor_context: None }); }
            let cursor_context = tokio::task::spawn_blocking(move || {
                let text = target.target.read()?;
                Ok(crate::host_context::cursor_context_from(&crate::fcitx5::SurroundingText { program: target.target.program.clone(), text, cursor: target.caret as usize, anchor: target.caret as usize }))
            }).await.map_err(|_| unavailable())??;
            Ok(openless_core::HostContextCapture { front_app, cursor_context })
        })
    }
}

impl InsertionTarget {
    pub(crate) fn insert(&self, text: &str, cancelled: &AtomicBool) -> Result<(), BackendError> {
        self.target.validate()?;
        let proxy = self.target.proxy();
        let count: i32 = proxy.get(TEXT, "CharacterCount").map_err(|_| unavailable())?;
        let caret: i32 = proxy.get(TEXT, "CaretOffset").map_err(|_| unavailable())?;
        if count != self.count || caret != self.caret { return Err(changed()); }
        let bytes = i32::try_from(text.len()).map_err(|_| unavailable())?;
        if cancelled.load(Ordering::Acquire) { return Err(BackendError::new(BackendErrorCode::Cancelled, "Insertion was cancelled before writeback")); }
        self.target.ensure_live()?;
        let (accepted,): (bool,) = proxy.method_call(EDITABLE, "InsertText", (caret, text, bytes)).map_err(|_| outcome_unknown("Text insertion was sent but could not be verified; inspect the original field before retrying"))?;
        if !accepted { return Err(unavailable()); }
        let next: i32 = proxy.get(TEXT, "CharacterCount").map_err(|_| BackendError::new(BackendErrorCode::OutcomeUnknown, "Text insertion was sent but could not be verified; inspect the original field"))?;
        if next != count + i32::try_from(text.chars().count()).map_err(|_| unavailable())? { return Err(BackendError::new(BackendErrorCode::OutcomeUnknown, "Text insertion could not be verified; inspect the original field")); }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_live_editable_text_controls_are_permitted() {
        let state = [(1 << 7) | (1 << 8), 0];
        assert!(permitted(79, &state)); assert!(permitted(61, &state));
        assert!(permitted(61, &[(1 << 7) | (1 << 24), 0]), "GTK reports SENSITIVE rather than ENABLED for editable TextView controls");
        for role in [40, 60, 73, 94] { assert!(!permitted(role, &state)); }
        assert!(!permitted(79, &[state[0] | (1 << 6), 0]));
        assert!(!permitted(79, &[state[0], 1 << (43 - 32)]));
        assert!(!permitted(79, &[1 << 8]));
    }
}
