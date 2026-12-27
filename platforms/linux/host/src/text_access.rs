use crate::active_window::{x11_focus, x11_keyboard_owner, X11Window};
use dbus::blocking::{stdintf::org_freedesktop_dbus::Properties, SyncConnection};
use openless_core::{BackendError, BackendErrorCode};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

mod window_probe;
use window_probe::{GrabSequence, KeyboardClient, WindowProbe};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE: &str = "org.a11y.atspi.EditableText";
const TIMEOUT: Duration = Duration::from_millis(500);
const MAX_CHARS: i32 = 65_536;
fn unavailable() -> BackendError {
    BackendError::new(BackendErrorCode::Unsupported, "No verified editable AT-SPI text target; enable accessibility capture and focus the intended text field first")
}
fn changed() -> BackendError {
    BackendError::new(BackendErrorCode::InvalidState, "The original text target changed or was revoked; capture it again. No replacement was performed")
}
fn outcome_unknown(message: &'static str) -> BackendError {
    BackendError::new(BackendErrorCode::OutcomeUnknown, message)
}

// A passive X11 key grab briefly blurs a GTK widget. No other focus
// transition is allowed to reuse a dictation destination.
const GRAB_RETURN_LIMIT: Duration = Duration::from_millis(100);
// The AT-SPI connection and X11 key receiver run on separate threads. GTK can
// report the passive-grab blur just before we receive the matching KeyPress.
const GRAB_EVENT_SKEW: Duration = Duration::from_millis(20);

#[derive(Clone, Copy)]
enum KeyboardGrab {
    Held(u64),
    Released(Instant),
}

impl KeyboardGrab {
    fn pairs_with_press(blurred: Option<Instant>, anchored: bool, now: Instant) -> bool {
        blurred.is_none_or(|at| anchored && now.saturating_duration_since(at) <= GRAB_EVENT_SKEW)
    }

    fn permits_blur(grab: Option<Self>, blurred: Option<Instant>, now: Instant) -> bool {
        blurred.is_none() && grab.is_some_and(|event| event.active_at(now))
    }

    fn active_at(self, now: Instant) -> bool {
        match self {
            Self::Held(_) => true,
            Self::Released(at) => now.saturating_duration_since(at) <= GRAB_RETURN_LIMIT,
        }
    }
}

#[derive(Default, Clone)]
pub struct TextAccess {
    enabled: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    window_generation: Arc<AtomicU64>,
    grabs: Arc<Mutex<GrabSequence>>,
    target: Arc<Mutex<Option<NativeTarget>>>,
    focus_changed: Arc<Condvar>,
}
#[derive(Clone)]
struct NativeTarget {
    connection: Arc<SyncConnection>,
    owner: String,
    x11_window: Option<X11Window>,
    keyboard_client: Option<KeyboardClient>,
    native_x11: bool,
    window_probe: Option<WindowProbe>,
    checking_focus: bool,
    path: dbus::Path<'static>,
    captured: Instant,
    epoch: u64,
    generation: Arc<AtomicU64>,
    enabled: Arc<AtomicBool>,
    program: String,
    editable: bool,
    alive: Arc<AtomicBool>,
    field: Arc<()>,
    grab: Option<KeyboardGrab>,
    blurred: Option<Instant>,
}

impl TextAccess {
    pub(crate) fn note_x11_grab(&self, press_id: u64) {
        let mut current = self.target.lock().unwrap();
        self.grabs.lock().unwrap().begin(press_id, current.as_ref().map(|t| t.field.clone()));
        log::debug!("[text-target] grab start field={}", current.is_some());
        if let Some(target) = current.as_mut() {
            target.window_probe = None;
            if KeyboardGrab::pairs_with_press(
                target.blurred, target.keyboard_client.is_some(), Instant::now(),
            ) {
                target.grab = Some(KeyboardGrab::Held(press_id));
            }
        }
    }

    pub(crate) fn active_window_changed(&self) {
        let generation = self.window_generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let mut current = self.target.lock().unwrap();
        let Some(entry) = current.as_mut() else { return };
        // No X11 round trips on the key listener. An initial publication
        // remains conditional on a fresh worker-side identity check.
        let guarded = entry.grab_active() || entry.checking_focus || entry.blurred.is_some();
        if KeyboardClient::window_changed(
            &mut entry.keyboard_client, generation, Instant::now(), guarded,
        ) {
            revoke(&mut current);
            self.focus_changed.notify_all();
        } else if entry.keyboard_client.is_none() {
            entry.window_probe = None;
        }
    }

    fn check_window(&self, expected: Option<X11Window>, generation: u64) -> Result<(), BackendError> {
        // A known WM switch revokes even a capture without an X11 binding.
        if (expected.is_some() && x11_keyboard_owner() != expected)
            || self.window_generation.load(Ordering::Acquire) != generation
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(crate) fn finish_x11_grab(&self, press_id: u64) {
        let mut current = self.target.lock().unwrap();
        self.grabs.lock().unwrap().finish(press_id);
        if let Some(target) = current.as_mut() {
            if matches!(target.grab, Some(KeyboardGrab::Held(id)) if id == press_id) {
                log::debug!("[text-target] grab released blurred={}", target.blurred.is_some());
                target.grab = Some(KeyboardGrab::Released(Instant::now()));
                self.focus_changed.notify_all();
            }
        }
    }

    pub fn status(&self) -> serde_json::Value {
        let enabled = self.enabled.load(Ordering::Acquire);
        let available = enabled
            && self.target.lock().unwrap().as_ref().is_some_and(|target| {
                target.editable
                    && target.alive.load(Ordering::Acquire)
                    && target.epoch == self.generation.load(Ordering::Acquire)
                    && target.captured.elapsed() < Duration::from_secs(1800)
            });
        serde_json::json!({ "enabled": enabled, "targetAvailable": available })
    }
    pub fn disable(&self) {
        let mut current = self.target.lock().unwrap();
        self.enabled.store(false, Ordering::Release);
        self.generation.fetch_add(1, Ordering::AcqRel);
        revoke(&mut current);
        self.focus_changed.notify_all();
    }

    pub fn enable(&self) -> Result<(), BackendError> {
        let epoch = {
            let mut current = self.target.lock().unwrap();
            if crate::session_lifecycle::capture_blocked() {
                return Err(changed());
            }
            if self.enabled.load(Ordering::Acquire) {
                return Ok(());
            }
            revoke(&mut current);
            self.generation.fetch_add(1, Ordering::AcqRel) + 1
        };
        // Only an explicit opt-in (or its saved restore) enters this path.
        // Contact the well-known names directly so a cold session can start
        // both services. Passive permission/status queries never activate them.
        let session = SyncConnection::new_session().map_err(|_| unavailable())?;
        let (address,): (String,) = session
            .with_proxy("org.a11y.Bus", "/org/a11y/bus", TIMEOUT)
            .method_call("org.a11y.Bus", "GetAddress", ())
            .map_err(|_| unavailable())?;
        let events = SyncConnection::new_address(&address).map_err(|_| unavailable())?;
        let metadata = Arc::new(SyncConnection::new_address(&address).map_err(|_| unavailable())?);
        let target = self.target.clone();
        let generation = self.generation.clone();
        let enabled = self.enabled.clone();
        let gui_pid =
            std::env::var_os("OPENLESS_GUI_EXECUTABLE").map(|_| unsafe { libc::getppid() as u32 });
        let metadata_for_events = metadata.clone();
        let focus_changed = self.focus_changed.clone();
        let enabled_for_events = enabled.clone();
        let generation_for_events = generation.clone();
        let probe_access = self.clone();
        let native_x11 = std::env::var_os("DISPLAY").is_some()
            && std::env::var_os("WAYLAND_DISPLAY").is_none();
        events
            .add_match(
                dbus::message::MatchRule::new_signal("org.a11y.atspi.Event.Object", "StateChanged"),
                move |_: (), _, message| {
                    if !enabled_for_events.load(Ordering::Acquire)
                        || generation_for_events.load(Ordering::Acquire) != epoch
                    {
                        return true;
                    }
                    let mut args = message.iter_init();
                    let detail = args.read::<String>().unwrap_or_default();
                    let focused = args.read::<i32>().unwrap_or(0);
                    let Some(owner) = message.sender().map(|owner| owner.to_string()) else {
                        return true;
                    };
                    let Some(path) = message.path().map(|path| path.into_static()) else {
                        return true;
                    };
                    let same =
                        |current: &NativeTarget| current.owner == owner && current.path == path;
                    if detail == "defunct" && focused == 1 {
                        let mut current = target.lock().unwrap();
                        if current.as_ref().is_some_and(same) {
                            log::debug!("[text-target] field defunct");
                            revoke(&mut current);
                            focus_changed.notify_all();
                        }
                        return true;
                    }
                    if detail != "focused" {
                        return true;
                    }
                    let (previous_client, probe_epoch) = {
                        let mut current = target.lock().unwrap();
                        if generation_for_events.load(Ordering::Acquire) != epoch {
                            return true;
                        }
                        if let Some(entry) = current.as_mut().filter(|item| same(item)) {
                            if focused == 0 {
                                log::debug!("[text-target] field blurred grab={}", entry.grab_active());
                                // Revoke every outstanding capability immediately.
                                // Only the insertion path can revalidate the same
                                // field after our own keyboard grab.
                                entry.alive.store(false, Ordering::Release);
                                entry.window_probe = None;
                                let now = Instant::now();
                                if KeyboardGrab::permits_blur(entry.grab, entry.blurred, now) {
                                    entry.blurred = Some(now);
                                } else if entry.blurred.is_none() && entry.keyboard_client.is_some() {
                                    // Preserve only the revoked identity. It cannot be used
                                    // until a matching grab and a fresh focus check.
                                    entry.grab = None;
                                    entry.blurred = Some(now);
                                } else {
                                    revoke(&mut current);
                                }
                                focus_changed.notify_all();
                                return true;
                            }
                            if entry.blurred.is_none() {
                                return true;
                            }
                            if entry.grab_return_pending() {
                                log::debug!("[text-target] revalidated same field after grab");
                                entry.alive = Arc::new(AtomicBool::new(true));
                                entry.blurred = None;
                                if matches!(entry.grab, Some(KeyboardGrab::Released(_))) {
                                    entry.grab = None;
                                }
                                focus_changed.notify_all();
                                return true;
                            }
                        }
                        if focused != 1 {
                            return true;
                        }
                        log::debug!(
                            "[text-target] new focus previous={} same={} grab={}",
                            current.is_some(),
                            current.as_ref().is_some_and(same),
                            current.as_ref().is_some_and(NativeTarget::grab_active)
                        );
                        // Block all old capabilities immediately. Keep only the
                        // field identity while we establish who sent the signal.
                        let window = current.as_mut().and_then(|entry| {
                            entry.alive.store(false, Ordering::Release);
                            entry.window_probe = None;
                            entry.checking_focus = true;
                            entry.keyboard_client
                        });
                        (window, probe_access.probe_epoch())
                    };
                    let bus = metadata_for_events.with_proxy(
                        "org.freedesktop.DBus",
                        "/org/freedesktop/DBus",
                        TIMEOUT,
                    );
                    let Ok((pid,)): Result<(u32,), _> = bus.method_call(
                        "org.freedesktop.DBus",
                        "GetConnectionUnixProcessID",
                        (owner.clone(),),
                    ) else {
                        let mut current = target.lock().unwrap();
                        if generation_for_events.load(Ordering::Acquire) == epoch {
                            revoke(&mut current);
                            focus_changed.notify_all();
                        }
                        return true;
                    };
                    let previous_window = previous_client.and_then(KeyboardClient::expected_window);
                    let background = background_access_update(pid, gui_pid, previous_window, || {
                        previous_client?.confirm(
                            probe_access.window_generation.load(Ordering::Acquire),
                            x11_focus,
                        )
                    });
                    {
                        let mut current = target.lock().unwrap();
                        if generation_for_events.load(Ordering::Acquire) != epoch {
                            return true;
                        }
                        if let Some(entry) = current.as_mut().filter(|_| background) {
                            // A WM switch or disable removes the field even
                            // during this probe. Never restore a blurred field
                            // until its own focus notification arrives.
                            entry.x11_window = previous_window;
                            if let Some(client) = entry.keyboard_client.as_mut() {
                                client.verified_pid();
                            }
                            entry.checking_focus = false;
                            if entry.blurred.is_none() {
                                entry.alive = Arc::new(AtomicBool::new(true));
                            }
                            log::debug!("[text-target] background UI signal, editor still owns keyboard");
                            focus_changed.notify_all();
                            return true;
                        }
                        revoke(&mut current);
                        focus_changed.notify_all();
                    }
                    if owned_process(pid, gui_pid) {
                        log::debug!(
                            "[text-target] application focus, previous client identified={}",
                            previous_window.is_some()
                        );
                        return true;
                    }
                    let program = std::fs::read_link(format!("/proc/{pid}/exe"))
                        .ok()
                        .and_then(|path| {
                            path.file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                        })
                        .unwrap_or_default();
                    let mut candidate = NativeTarget {
                        connection: metadata_for_events.clone(),
                        owner,
                        x11_window: None,
                        keyboard_client: None,
                        native_x11,
                        window_probe: None,
                        checking_focus: false,
                        path,
                        captured: Instant::now(),
                        epoch,
                        generation: generation_for_events.clone(),
                        enabled: enabled_for_events.clone(),
                        program,
                        editable: false,
                        alive: Arc::new(AtomicBool::new(true)),
                        field: Arc::new(()),
                        grab: None,
                        blurred: None,
                    };
                    // GTK can send focused=1 before its GetState reply includes
                    // FOCUSED. Inspect editability here. Capture and every commit
                    // still require live, independently verified focus.
                    candidate.editable = candidate.validate_mode(false).is_ok();
                    // Bind to the generation immediately before the first X11
                    // read. Earlier notifications may precede this activation.
                    let sampled = probe_access.window_generation.load(Ordering::Acquire);
                    let observed = if candidate.editable && native_x11 {
                        crate::active_window::x11_focus()
                    } else {
                        None
                    };
                    candidate.x11_window = observed.and_then(|f| f.owner()).filter(|top| top.pid == pid);
                    if observed.is_some_and(|f| f.pid.is_some_and(|owner| owner != pid)) {
                        log::debug!("[text-target] initial keyboard PID differs from field");
                    }
                    let mut current = target.lock().unwrap();
                    if candidate.ensure_live().is_ok() {
                        candidate.keyboard_client = KeyboardClient::track(pid, observed, sampled)
                            .and_then(|client| client.at_generation(
                                probe_access.window_generation.load(Ordering::Acquire), Instant::now(),
                            ));
                        candidate.window_probe = WindowProbe::for_incomplete_focus(
                            pid, observed, probe_epoch, probe_access.probe_epoch(),
                        );
                        log::debug!(
                            "[text-target] focus candidate editable={} window_bound={} probe={} anchored={}",
                            candidate.editable, candidate.x11_window.is_some(),
                            candidate.window_probe.is_some(), candidate.keyboard_client.is_some()
                        );
                        *current = Some(candidate);
                        focus_changed.notify_all();
                    }
                    true
                },
            )
            .map_err(|_| unavailable())?;
        let registry = events.with_proxy("org.a11y.atspi.Registry", "/org/a11y/atspi/registry", TIMEOUT);
        for event in [
            "object:state-changed:focused",
            "object:state-changed:defunct",
        ] {
            let _: () = registry
                .method_call(
                    "org.a11y.atspi.Registry",
                    "RegisterEvent",
                    (event, Vec::<String>::new(), ""),
                )
                .map_err(|_| unavailable())?;
        }
        // A concurrent disable or a newer enable revokes this attempt even
        // when it was still waiting on the registry.
        let _guard = self.target.lock().unwrap();
        if generation.load(Ordering::Acquire) != epoch || crate::session_lifecycle::capture_blocked() {
            return Err(changed());
        }
        self.enabled.store(true, Ordering::Release);
        let target = self.target.clone();
        let access = self.clone();
        std::thread::Builder::new()
            .name("openless-text-focus".into())
            .spawn(move || {
                while enabled.load(Ordering::Acquire) && generation.load(Ordering::Acquire) == epoch
                {
                    if events.process(access.next_focus_wait(epoch)).is_err() {
                        break;
                    }
                }
                let mut current = target.lock().unwrap();
                if generation.load(Ordering::Acquire) == epoch {
                    enabled.store(false, Ordering::Release);
                    revoke(&mut current);
                }
            })
            .map_err(|_| {
                self.enabled.store(false, Ordering::Release);
                unavailable()
            })?;
        Ok(())
    }
    fn focused_target(&self) -> Result<NativeTarget, BackendError> {
        self.target.lock().unwrap().as_ref()
            .filter(|t| t.alive.load(Ordering::Acquire)).cloned().ok_or_else(unavailable)
    }
    pub fn capture_field(&self) -> Result<EditableField, BackendError> {
        EditableField::capture(Arc::new(self.focused_target()?))
    }
    pub(crate) fn capture_ask_field(&self) -> Result<AskField, BackendError> {
        let mut target = self.focused_target()?;
        let before = target.snapshot()?;
        target.alive = Arc::new(AtomicBool::new(true));
        Ok(AskField {
            target: Arc::new(DetachedAskTarget(target)),
            before,
            used: AtomicBool::new(false),
        })
    }
    pub fn capture_selection(&self) -> Result<EditableSelection, BackendError> {
        EditableSelection::capture(Arc::new(self.focused_target()?))
    }
    pub(crate) fn capture_keyboard(&self) -> Result<KeyboardTarget,BackendError> {
        let target=self.focused_target()?;let before=target.keyboard_snapshot()?;
        if before.position.selection.is_some(){return Err(unavailable());}
        Ok(KeyboardTarget{target,before})
    }
    pub(crate) fn capture_insertion(&self) -> Result<InsertionTarget, BackendError> {
        let (initial, serial, window_generation) = {
            let current = self.target.lock().unwrap();
            let initial = current.as_ref().ok_or_else(unavailable)?;
            let grabs = self.grabs.lock().unwrap();
            if !grabs.permits(&initial.field, Instant::now()) {
                return Err(changed());
            }
            (
                initial.clone(),
                grabs.serial(),
                self.window_generation.load(Ordering::Acquire),
            )
        };
        let confirm = |client: Option<KeyboardClient>, generation| {
            if !initial.native_x11 {
                return Ok(None);
            }
            let client = client.ok_or_else(changed)?;
            let sample = x11_focus();
            if let Some(window) = client.confirm(generation, || sample) {
                return Ok(Some(window));
            }
            // A conflicting or unreadable receiver must never be revived
            // merely because it later returns to the original XIDs.
            if !client.still_pending(sample) {
                let mut current = self.target.lock().unwrap();
                if current.as_ref().is_some_and(|live| Arc::ptr_eq(&live.field, &initial.field)) {
                    revoke(&mut current);
                    self.focus_changed.notify_all();
                }
            }
            Err(changed())
        };
        let window = confirm(initial.keyboard_client, window_generation)?;
        if window.is_some() {
            let mut current = self.target.lock().unwrap();
            let live = current.as_mut()
                .filter(|live| Arc::ptr_eq(&live.field, &initial.field))
                .ok_or_else(changed)?;
            live.keyboard_client.as_mut().ok_or_else(changed)?.verified_pid();
        }
        log::debug!(
            "[text-target] capture editable={} live={} grab={} blurred={}",
            initial.editable,
            initial.alive.load(Ordering::Acquire),
            initial.grab_active(),
            initial.blurred.is_some()
        );
        let (mut target, position) = if initial.editable && initial.grab_active() {
            // A quick key-up can outrun GTK's focus-restored event. The same
            // field can freeze offsets during that gap. Reading text and the
            // eventual single write still require independently verified focus.
            let mut metadata = initial.clone();
            metadata.alive = Arc::new(AtomicBool::new(true));
            metadata.validate_mode(false)?;
            let position = metadata.position()?;
            if position.selection.is_some() {
                return Err(unavailable());
            }
            (initial.clone(), position)
        } else {
            self.insertion_position(&initial.field)?
        };
        // An interleaved application signal temporarily revokes the field.
        // Wait only for classification of that signal, never for a new editor.
        let current = self.target.lock().unwrap();
        let (current, wait) = self
            .focus_changed
            .wait_timeout_while(current, GRAB_RETURN_LIMIT, |slot| {
                slot.as_ref().is_some_and(|live| {
                    Arc::ptr_eq(&live.field, &initial.field) && live.checking_focus
                })
            })
            .unwrap();
        let live = current.as_ref().filter(|live| {
            !wait.timed_out() && Arc::ptr_eq(&live.field, &initial.field)
        }).ok_or_else(changed)?;
        let final_generation = self.window_generation.load(Ordering::Acquire);
        if final_generation != window_generation && !initial.native_x11 {
            return Err(changed());
        }
        let window_generation = final_generation;
        target.keyboard_client = live.keyboard_client;
        drop(current);
        target.x11_window = confirm(target.keyboard_client, window_generation)?;
        let current = self.target.lock().unwrap();
        if target.x11_window != window
            || self.window_generation.load(Ordering::Acquire) != window_generation
            || self.grabs.lock().unwrap().serial() != serial
            || !current.as_ref().is_some_and(|live| {
                Arc::ptr_eq(&live.field, &initial.field)
                    && !live.checking_focus
                    && (live.alive.load(Ordering::Acquire) || live.grab_return_pending())
                    && (!initial.native_x11 || live.keyboard_client.is_some())
            })
        {
            return Err(changed());
        }
        Ok(InsertionTarget {
            access: self.clone(),
            target,
            position,
            window_generation,
        })
    }

    /// Read-only validation can be repeated across one grab. Once the editor
    /// is asked to mutate text we never retry or follow focus to another field.
    fn insertion_position(&self, field: &Arc<()>) -> Result<(NativeTarget, Position), BackendError> {
        let deadline = Instant::now() + GRAB_RETURN_LIMIT;
        loop {
            let target = {
                let current = self.target.lock().unwrap();
                let (current, _) = self.focus_changed.wait_timeout_while(
                    current,
                    deadline.saturating_duration_since(Instant::now()),
                    |entry| entry.as_ref().is_some_and(|t| {
                        Arc::ptr_eq(&t.field, field) && (t.checking_focus || t.grab_return_pending())
                    }),
                ).unwrap();
                current.as_ref().filter(|t| Arc::ptr_eq(&t.field, field)
                    && t.alive.load(Ordering::Acquire)).cloned().ok_or_else(|| {
                        log::debug!(
                            "[text-target] frozen field unavailable current={} same={} pending={}",
                            current.is_some(),
                            current.as_ref().is_some_and(|live| Arc::ptr_eq(&live.field, field)),
                            current.as_ref().is_some_and(NativeTarget::grab_return_pending)
                        );
                        changed()
                    })?
            };
            let read = target.validate().and_then(|_| target.position()).and_then(|position| {
                if position.selection.is_some() { return Err(unavailable()); }
                target.validate_focus()?;
                Ok(position)
            });
            if target.alive.load(Ordering::Acquire) || Instant::now() >= deadline {
                return read.map(|position| (target, position));
            }
        }
    }

    pub(crate) fn focused_app(
        &self,
        include_title: bool,
    ) -> Option<crate::active_window::ActiveApp> {
        self.focused_target().ok()?.app_metadata(include_title)
    }
}

fn revoke(slot: &mut Option<NativeTarget>) {
    if let Some(target) = slot.take() {
        target.alive.store(false, Ordering::Release);
    }
}
fn background_access_update(
    sender: u32,
    gui_pid: Option<u32>,
    editor: Option<X11Window>,
    keyboard_owner: impl FnOnce() -> Option<X11Window>,
) -> bool {
    if sender != std::process::id() && Some(sender) != gui_pid {
        return false;
    }
    let Some(editor) = editor.filter(|window| window.pid != sender) else {
        log::debug!("[text-target] no verified editor window for application focus");
        return false;
    };
    let observed = keyboard_owner();
    if observed != Some(editor) {
        log::debug!(
            "[text-target] editor focus not confirmed: owner_available={} same_pid={}",
            observed.is_some(), observed.is_some_and(|window| window.pid == editor.pid)
        );
        return false;
    }
    true
}

fn owned_process(mut pid: u32, gui_pid: Option<u32>) -> bool {
    if pid == std::process::id() {
        return true;
    }
    let Some(gui_pid) = gui_pid else {
        return false;
    };
    for _ in 0..16 {
        if pid == gui_pid {
            return true;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            break;
        };
        let Some((_, tail)) = stat.rsplit_once(") ") else {
            break;
        };
        let Some(parent) = tail
            .split_whitespace()
            .nth(1)
            .and_then(|value| value.parse().ok())
        else {
            break;
        };
        if parent == 0 || parent == pid {
            break;
        }
        pid = parent;
    }
    false
}
fn permitted(role: u32, state: &[u32]) -> bool {
    let has = |bit: usize| {
        state
            .get(bit / 32)
            .is_some_and(|word| word & (1 << (bit % 32)) != 0)
    };
    matches!(role, 61 | 79) && has(7) && has(12) && (has(8) || has(24)) && !has(6) && !has(43)
}
impl NativeTarget {
    fn grab_return_pending(&self) -> bool {
        self.blurred.is_some() && self.grab_active()
    }

    fn grab_active(&self) -> bool {
        self.grab.is_some_and(|grab| grab.active_at(Instant::now()))
    }

    fn proxy(&self) -> dbus::blocking::Proxy<'_, &SyncConnection> {
        self.connection
            .with_proxy(self.owner.as_str(), self.path.clone(), TIMEOUT)
    }
    fn ensure_live(&self) -> Result<(), BackendError> {
        if crate::session_lifecycle::capture_blocked() {
            return Err(changed());
        }
        if !self.alive.load(Ordering::Acquire)
            || !self.enabled.load(Ordering::Acquire)
            || self.generation.load(Ordering::Acquire) != self.epoch
            || self.captured.elapsed() > Duration::from_secs(1800)
        {
            return Err(changed());
        }
        Ok(())
    }
    fn validate_focus(&self) -> Result<(), BackendError> {
        self.validate_focus_within(TIMEOUT)
    }
    fn validate_focus_within(&self, timeout: Duration) -> Result<(), BackendError> {
        self.ensure_live()?;
        let (states,): (Vec<u32>,) = self
            .connection
            .with_proxy(self.owner.as_str(), self.path.clone(), timeout)
            .method_call(ACCESSIBLE, "GetState", ())
            .map_err(|_| changed())?;
        if !states
            .first()
            .is_some_and(|word| word & (1 << 12) != 0 && word & (1 << 6) == 0)
        {
            return Err(changed());
        }
        self.ensure_live()
    }
    fn app_metadata(&self, include_title: bool) -> Option<crate::active_window::ActiveApp> {
        self.validate_focus().ok()?;
        let proxy = self.proxy();
        type Address = (String, dbus::Path<'static>);
        let metadata_timeout = Duration::from_millis(125);
        let application: Option<(Address,)> =
            proxy.method_call(ACCESSIBLE, "GetApplication", ()).ok();
        let name: Option<String> = application.and_then(|((bus, path),)| {
            if bus != self.owner {
                return None;
            }
            self.connection
                .with_proxy(bus, path, metadata_timeout)
                .get(ACCESSIBLE, "Name")
                .ok()
        });
        let mut path = self.path.clone();
        let mut title: Option<String> = None;
        for _ in 0..if include_title { 8 } else { 0 } {
            let proxy =
                self.connection
                    .with_proxy(self.owner.as_str(), path.clone(), metadata_timeout);
            let Ok((bus, parent)): Result<Address, _> = proxy.get(ACCESSIBLE, "Parent") else {
                break;
            };
            if bus != self.owner || parent == path || &*parent == "/org/a11y/atspi/null" {
                break;
            }
            let proxy =
                self.connection
                    .with_proxy(self.owner.as_str(), parent.clone(), metadata_timeout);
            let Ok((role,)): Result<(u32,), _> = proxy.method_call(ACCESSIBLE, "GetRole", ())
            else {
                break;
            };
            if matches!(role, 16 | 23 | 69) {
                title = proxy.get(ACCESSIBLE, "Name").ok();
                break;
            }
            if role == 75 {
                break;
            }
            path = parent;
        }
        self.validate_focus().ok()?;
        crate::active_window::ActiveApp::from_metadata(
            None,
            Some(&self.program),
            name.as_deref(),
            title.as_deref(),
        )
        .or_else(|| {
            crate::active_window::ActiveApp::from_metadata(
                name.as_deref(),
                Some(&self.program),
                name.as_deref(),
                title.as_deref(),
            )
        })
    }
    fn validate(&self) -> Result<(), BackendError> {
        self.validate_mode(true)
    }
    fn validate_mode(&self, require_focus: bool) -> Result<(), BackendError> { self.validate_interfaces(require_focus,true) }
    fn validate_interfaces(&self, require_focus: bool, require_editable: bool) -> Result<(), BackendError> {
        self.ensure_live()?;
        if crate::host_context::is_sensitive_program(&self.program) {
            return Err(unavailable());
        }
        let proxy = self.proxy();
        let (role,): (u32,) = proxy
            .method_call(ACCESSIBLE, "GetRole", ())
            .map_err(|_| unavailable())?;
        let (states,): (Vec<u32>,) = proxy
            .method_call(ACCESSIBLE, "GetState", ())
            .map_err(|_| unavailable())?;
        let (interfaces,): (Vec<String>,) = proxy
            .method_call(ACCESSIBLE, "GetInterfaces", ())
            .map_err(|_| unavailable())?;
        if require_focus && !states.first().is_some_and(|word| word & (1 << 12) != 0) {
            return Err(changed());
        }
        let mut permitted_states = states.clone();
        if !require_focus {
            if let Some(word) = permitted_states.first_mut() {
                *word |= 1 << 12;
            }
        }
        if !permitted(role, &permitted_states)
            || !interfaces.iter().any(|value| value == TEXT)
            || (require_editable && !interfaces.iter().any(|value| value == EDITABLE))
        {
            return Err(unavailable());
        }
        self.ensure_live()
    }
    fn keyboard_snapshot(&self)->Result<Document,BackendError>{
        self.validate_interfaces(true,false)?;let position=self.position()?;let text=self.read_text(position.count)?;
        if self.position()?!=position||self.read_text(position.count)?!=text{return Err(changed());}
        self.validate_focus()?;Ok(Document{text,position})
    }
    fn position(&self) -> Result<Position, BackendError> {
        let proxy = self.proxy();
        let count: i32 = proxy
            .get(TEXT, "CharacterCount")
            .map_err(|_| unavailable())?;
        let caret: i32 = proxy.get(TEXT, "CaretOffset").map_err(|_| unavailable())?;
        if !(0..=MAX_CHARS).contains(&count) || !(0..=count).contains(&caret) {
            return Err(changed());
        }
        let (selections,): (i32,) = proxy
            .method_call(TEXT, "GetNSelections", ())
            .map_err(|_| unavailable())?;
        let selection = match selections {
            0 => None,
            1 => {
                let (a, b): (i32, i32) = proxy
                    .method_call(TEXT, "GetSelection", (0i32,))
                    .map_err(|_| unavailable())?;
                let (start, end) = (a.min(b), a.max(b));
                if start < 0 || end > count {
                    return Err(changed());
                }
                (start != end).then_some((start, end))
            }
            _ => return Err(unavailable()),
        };
        Ok(Position {
            count,
            caret,
            selection,
        })
    }
    fn read_text(&self, count: i32) -> Result<String, BackendError> {
        let (text,): (String,) = self
            .proxy()
            .method_call(TEXT, "GetText", (0i32, count))
            .map_err(|_| unavailable())?;
        if text.chars().count() != count as usize {
            return Err(changed());
        }
        Ok(text)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Position {
    count: i32,
    caret: i32,
    selection: Option<(i32, i32)>,
}
#[derive(PartialEq, Eq)]
struct Document {
    text: String,
    position: Position,
}

trait EditableTarget: Send + Sync {
    fn program(&self) -> &str;
    fn snapshot(&self) -> Result<Document, BackendError>;
    fn check_focus(&self) -> Result<(), BackendError>;
    fn set_text(&self, text: &str) -> Result<bool, BackendError>;
    fn delete(&self, start: i32, end: i32) -> Result<bool, BackendError>;
    fn insert(&self, at: i32, text: &str, bytes: i32) -> Result<bool, BackendError>;
}
impl EditableTarget for NativeTarget {
    fn program(&self) -> &str {
        &self.program
    }
    fn snapshot(&self) -> Result<Document, BackendError> {
        self.snapshot_mode(true)
    }
    fn check_focus(&self) -> Result<(), BackendError> {
        self.validate()
    }
    fn set_text(&self, text: &str) -> Result<bool, BackendError> {
        let (accepted,): (bool,) = self
            .proxy()
            .method_call(EDITABLE, "SetTextContents", (text,))
            .map_err(|_| write_unknown())?;
        Ok(accepted)
    }
    fn delete(&self, start: i32, end: i32) -> Result<bool, BackendError> {
        let (accepted,): (bool,) = self
            .proxy()
            .method_call(EDITABLE, "DeleteText", (start, end))
            .map_err(|_| write_unknown())?;
        Ok(accepted)
    }
    fn insert(&self, at: i32, text: &str, bytes: i32) -> Result<bool, BackendError> {
        let (accepted,): (bool,) = self
            .proxy()
            .method_call(EDITABLE, "InsertText", (at, text, bytes))
            .map_err(|_| write_unknown())?;
        Ok(accepted)
    }
}
impl NativeTarget {
    fn snapshot_mode(&self, require_focus: bool) -> Result<Document, BackendError> {
        self.validate_mode(require_focus)?;
        let position = self.position()?;
        let text = self.read_text(position.count)?;
        if self.read_text(position.count)? != text || self.position()? != position {
            return Err(changed());
        }
        if require_focus {
            self.validate_focus()?;
        } else {
            self.validate_mode(false)?;
        }
        Ok(Document { text, position })
    }
}

struct DetachedAskTarget(NativeTarget);
impl EditableTarget for DetachedAskTarget {
    fn program(&self) -> &str {
        &self.0.program
    }
    fn snapshot(&self) -> Result<Document, BackendError> {
        self.0.snapshot_mode(false)
    }
    fn check_focus(&self) -> Result<(), BackendError> {
        self.0.validate_mode(false)
    }
    fn set_text(&self, text: &str) -> Result<bool, BackendError> {
        self.0.set_text(text)
    }
    fn delete(&self, start: i32, end: i32) -> Result<bool, BackendError> {
        self.0.delete(start, end)
    }
    fn insert(&self, at: i32, text: &str, bytes: i32) -> Result<bool, BackendError> {
        self.0.insert(at, text, bytes)
    }
}
pub(crate) struct AskField {
    target: Arc<dyn EditableTarget>,
    before: Document,
    used: AtomicBool,
}
impl AskField {
    pub(crate) fn available(&self) -> bool {
        !self.used.load(Ordering::Acquire)
    }
    pub(crate) fn selection(&self) -> Option<String> {
        self.before
            .position
            .selection
            .and_then(|(start, end)| byte_range(&self.before.text, start, end).ok())
            .map(|range| self.before.text[range].to_owned())
    }
    pub(crate) fn write(
        &self,
        replace: bool,
        text: &str,
        claim: Box<dyn FnOnce() -> bool + Send>,
    ) -> Result<(), BackendError> {
        if self.used.swap(true, Ordering::AcqRel) {
            return Err(changed());
        }
        let (start, end) = ask_range(self.before.position, replace)?;
        let mut expected = self.before.text.clone();
        expected.replace_range(byte_range(&expected, start, end)?, text);
        if expected.chars().count() > MAX_CHARS as usize || text.contains('\0') {
            return Err(unavailable());
        }
        if self.target.snapshot()? != self.before {
            return Err(changed());
        }
        self.target.check_focus()?;
        if !claim() {
            return Err(changed());
        }
        if !self.target.set_text(&expected)? {
            return Err(unavailable());
        }
        match self.target.snapshot() {
            Ok(after) if after.text == expected => Ok(()),
            _ => Err(write_unknown()),
        }
    }
}
fn ask_range(position: Position, replace: bool) -> Result<(i32, i32), BackendError> {
    if replace {
        position.selection.ok_or_else(changed)
    } else {
        Ok((position.caret, position.caret))
    }
}

pub(crate) struct KeyboardTarget { target:NativeTarget,before:Document }
impl KeyboardTarget {
    pub(crate) fn validate(&self,text:&str)->Result<(),BackendError>{
        if self.before.text.chars().count().saturating_add(text.chars().count())>MAX_CHARS as usize || self.target.keyboard_snapshot()?!=self.before{return Err(changed());}Ok(())
    }
    pub(crate) fn focused(&self)->bool{self.target.validate_interfaces(true,false).is_ok()}
    pub(crate) fn verifies(&self,text:&str)->bool{
        let Some(offset)=byte_offset(&self.before.text,self.before.position.caret) else{return false;};
        let mut expected=self.before.text.clone();expected.insert_str(offset,text);
        self.target.keyboard_snapshot().is_ok_and(|after|after.text==expected&&after.position.selection.is_none()&&after.position.caret==self.before.position.caret+text.chars().count() as i32)
    }
}

fn write_unknown() -> BackendError {
    outcome_unknown("AT-SPI writeback could not be verified; inspect the original field before capturing it again")
}
fn verify_write(target: &dyn EditableTarget, expected: &str) -> Result<Document, BackendError> {
    match target.snapshot() {
        Ok(snapshot) if snapshot.text == expected => Ok(snapshot),
        _ => Err(write_unknown()),
    }
}
fn byte_offset(text: &str, index: i32) -> Option<usize> {
    let index = usize::try_from(index).ok()?;
    let mut offsets = text
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()));
    offsets.nth(index)
}
fn byte_range(text: &str, start: i32, end: i32) -> Result<std::ops::Range<usize>, BackendError> {
    if start > end {
        return Err(changed());
    }
    Ok(
        byte_offset(text, start).ok_or_else(changed)?
            ..byte_offset(text, end).ok_or_else(changed)?,
    )
}

fn replace_span(
    target: &dyn EditableTarget,
    before: &Document,
    start: i32,
    end: i32,
    replacement: &str,
) -> Result<Document, BackendError> {
    let range = byte_range(&before.text, start, end)?;
    let bytes = i32::try_from(replacement.len()).map_err(|_| unavailable())?;
    let mut deleted = before.text.clone();
    deleted.replace_range(range.clone(), "");
    let mut expected = before.text.clone();
    expected.replace_range(range, replacement);
    if expected.chars().count() > MAX_CHARS as usize || replacement.contains('\0') {
        return Err(unavailable());
    }
    if target.snapshot()? != *before {
        return Err(changed());
    }
    target.check_focus()?;
    if start != end {
        if !target.delete(start, end)? {
            return Err(unavailable());
        }
        verify_write(target, &deleted)?;
    }
    if !replacement.is_empty() {
        (if start == end {
            target.check_focus()
        } else {
            target.check_focus().map_err(|_| write_unknown())
        })?;
        if !target.insert(start, replacement, bytes)? {
            return Err(if start == end {
                unavailable()
            } else {
                write_unknown()
            });
        }
    }
    verify_write(target, &expected)
}
pub struct EditableField {
    target: Arc<dyn EditableTarget>,
    original: Document,
    completion: Mutex<Option<Result<(), BackendError>>>,
    postimage: Mutex<Option<Document>>,
}
impl EditableField {
    fn capture(target: Arc<dyn EditableTarget>) -> Result<Self, BackendError> {
        let original = target.snapshot()?;
        Ok(Self {
            target,
            original,
            completion: Mutex::new(None),
            postimage: Mutex::new(None),
        })
    }
    pub fn original(&self) -> &str {
        &self.original.text
    }
    pub fn replace(&self, expected: &str, replacement: &str) -> Result<(), BackendError> {
        self.replace_guarded(expected,replacement,Arc::new(||true))
    }
    pub fn replace_guarded(&self, expected:&str,replacement:&str,claim:Arc<dyn Fn()->bool+Send+Sync>)->Result<(),BackendError>{
        let mut completion = self.completion.lock().unwrap();
        if let Some(result) = completion.as_ref() {
            return result
                .as_ref()
                .err()
                .cloned()
                .map_or_else(|| Err(changed()), Err);
        }
        if expected != self.original.text || self.target.snapshot()? != self.original {
            return Err(changed());
        }
        if replacement.chars().count() > MAX_CHARS as usize || replacement.contains('\0') {
            return Err(unavailable());
        }
        self.target.check_focus()?;
        if !claim(){return Err(changed());}
        let result = match self.target.set_text(replacement) {
            Ok(true) => verify_write(self.target.as_ref(), replacement).map(|after| {
                *self.postimage.lock().unwrap() = Some(after);
            }),
            Ok(false) => Err(unavailable()),
            Err(error) => Err(error),
        };
        if result.is_ok()
            || result
                .as_ref()
                .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
        {
            *completion = Some(result.clone());
        }
        result
    }
    pub fn revert(&self, expected_replacement: &str) -> Result<(), BackendError> {
        self.revert_guarded(expected_replacement,Arc::new(||true))
    }
    pub fn revert_guarded(&self,expected_replacement:&str,claim:Arc<dyn Fn()->bool+Send+Sync>)->Result<(),BackendError>{
        let mut completion = self.completion.lock().unwrap();
        match completion.as_ref() {
            Some(Ok(())) => {}
            Some(Err(error)) => return Err(error.clone()),
            None => return Err(changed()),
        }
        let mut postimage = self.postimage.lock().unwrap();
        let after = postimage.as_ref().ok_or_else(changed)?;
        if after.text != expected_replacement || self.target.snapshot()? != *after {
            return Err(changed());
        }
        self.target.check_focus()?;
        if !claim(){return Err(changed());}
        let result = match self.target.set_text(&self.original.text) {
            Ok(true) => verify_write(self.target.as_ref(), &self.original.text).map(|_| ()),
            Ok(false) => Err(unavailable()),
            Err(error) => Err(error),
        };
        if result.is_ok()
            || result
                .as_ref()
                .is_err_and(|error| error.code == BackendErrorCode::OutcomeUnknown)
        {
            *completion = Some(Err(result.as_ref().err().cloned().unwrap_or_else(changed)));
            *postimage = None;
        }
        result
    }
}

pub struct EditableSelection {
    target: Arc<dyn EditableTarget>,
    before: Document,
    start: i32,
    end: i32,
    original: String,
    state: Mutex<SelectionWrite>,
}
enum SelectionWrite {
    Pending,
    Applied(Document),
    Revoked,
    Unknown,
}
impl EditableSelection {
    fn capture(target: Arc<dyn EditableTarget>) -> Result<Self, BackendError> {
        let before = target.snapshot()?;
        let (start, end) = before.position.selection.ok_or_else(unavailable)?;
        let original = before.text[byte_range(&before.text, start, end)?].to_owned();
        if original.trim().is_empty() {
            return Err(unavailable());
        }
        Ok(Self {
            target,
            before,
            start,
            end,
            original,
            state: Mutex::new(SelectionWrite::Pending),
        })
    }
    pub fn original(&self) -> &str {
        &self.original
    }
    pub fn program(&self) -> &str {
        self.target.program()
    }
    pub fn replace(&self, expected: &str, replacement: &str) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        match *state {
            SelectionWrite::Pending if expected == self.original => {}
            SelectionWrite::Unknown => return Err(write_unknown()),
            _ => return Err(changed()),
        }
        match replace_span(
            self.target.as_ref(),
            &self.before,
            self.start,
            self.end,
            replacement,
        ) {
            Ok(after) => {
                *state = SelectionWrite::Applied(after);
                Ok(())
            }
            Err(error) => {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    *state = SelectionWrite::Unknown;
                }
                Err(error)
            }
        }
    }
    pub fn revert(&self, expected_replacement: &str) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let after = match &*state {
            SelectionWrite::Applied(after) => after,
            SelectionWrite::Unknown => return Err(write_unknown()),
            _ => return Err(changed()),
        };
        let rep_end = self.start
            + i32::try_from(expected_replacement.chars().count()).map_err(|_| changed())?;
        if after.text[byte_range(&after.text, self.start, rep_end)?] != *expected_replacement {
            return Err(changed());
        }
        match replace_span(
            self.target.as_ref(),
            after,
            self.start,
            rep_end,
            &self.original,
        ) {
            Ok(_) => {
                *state = SelectionWrite::Revoked;
                Ok(())
            }
            Err(error) => {
                if error.code == BackendErrorCode::OutcomeUnknown {
                    *state = SelectionWrite::Unknown;
                }
                Err(error)
            }
        }
    }
}
#[derive(Clone)]
pub(crate) struct InsertionTarget {
    access: TextAccess,
    target: NativeTarget,
    position: Position,
    window_generation: u64,
}
impl openless_core::ports::HostContextAdapter for InsertionTarget {
    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        crate::active_window::input_app_from_program(&self.target.program)
    }
    fn capture(
        &self,
        include_cursor: bool,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<openless_core::HostContextCapture, BackendError>,
    > {
        let target = self.clone();
        Box::pin(async move {
            let front_app = Some(target.target.program.clone());
            if !include_cursor {
                return Ok(openless_core::HostContextCapture {
                    front_app,
                    cursor_context: None,
                });
            }
            let cursor_context = tokio::task::spawn_blocking(move || {
                // Context is optional. Never fetch text from a blurred
                // control or follow a replacement control to get context.
                let current = target.access.target.lock().unwrap().clone();
                let Some(current) = current.filter(|live| Arc::ptr_eq(&live.field, &target.target.field)) else {
                    return Err(changed());
                };
                if current.grab_active() && current.validate_focus().is_err() {
                    return Ok(None);
                }
                target.check_window()?;
                let snapshot = current.snapshot()?;
                if snapshot.position != target.position {
                    return Err(changed());
                }
                let caret = target.position.caret as usize;
                Ok(crate::host_context::cursor_context_from(
                    &crate::fcitx5::SurroundingText {
                        program: target.target.program.clone(),
                        text: snapshot.text,
                        cursor: caret,
                        anchor: caret,
                    },
                ))
            })
            .await
            .map_err(|_| unavailable())??;
            Ok(openless_core::HostContextCapture {
                front_app,
                cursor_context,
            })
        })
    }
}

impl InsertionTarget {
    fn check_window(&self) -> Result<(), BackendError> {
        if let Some(client) = self.target.keyboard_client {
            if client.confirm(self.window_generation, x11_focus).is_none()
                || self.access.window_generation.load(Ordering::Acquire) != self.window_generation
            {
                return Err(changed());
            }
            return Ok(());
        }
        self.access
            .check_window(self.target.x11_window, self.window_generation)
    }

    pub(crate) fn program(&self) -> &str {
        &self.target.program
    }

    pub(crate) fn insert(&self, text: &str, cancelled: &AtomicBool) -> Result<(), BackendError> {
        let (target, position) = self.access.insertion_position(&self.target.field)?;
        if position != self.position {
            return Err(changed());
        }
        let bytes = i32::try_from(text.len()).map_err(|_| unavailable())?;
        let chars = i32::try_from(text.chars().count()).map_err(|_| unavailable())?;
        let end = self
            .position
            .caret
            .checked_add(chars)
            .ok_or_else(unavailable)?;
        let next_count = self
            .position
            .count
            .checked_add(chars)
            .ok_or_else(unavailable)?;
        if text.contains('\0') || next_count > MAX_CHARS {
            return Err(unavailable());
        }
        self.check_window()?;
        target.validate_focus()?;
        if cancelled.load(Ordering::Acquire) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "Insertion was cancelled before writeback",
            ));
        }
        if !EditableTarget::insert(&target, self.position.caret, text, bytes)? {
            return Err(unavailable());
        }
        self.check_window().map_err(|_| write_unknown())?;
        let proxy = target.proxy();
        let (inserted,): (String,) = proxy
            .method_call(TEXT, "GetText", (self.position.caret, end))
            .map_err(|_| write_unknown())?;
        let position = target.position().map_err(|_| write_unknown())?;
        if position.count != next_count || position.selection.is_some() || inserted != text {
            return Err(write_unknown());
        }
        target.validate_focus().map_err(|_| write_unknown())?;
        if position.caret == end {
            return Ok(());
        }
        // Some editable controls insert a range without advancing the caret.
        // Never move a new selection or a caret the user already moved.
        if position.caret != self.position.caret || cancelled.load(Ordering::Acquire) {
            return Err(write_unknown());
        }
        self.check_window().map_err(|_| write_unknown())?;
        let (moved,): (bool,) = proxy
            .method_call(TEXT, "SetCaretOffset", (end,))
            .map_err(|_| write_unknown())?;
        let expected = Position { caret: end, ..position };
        if !moved || target.position().map_err(|_| write_unknown())? != expected {
            return Err(write_unknown());
        }
        target.validate_focus().map_err(|_| write_unknown())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_away_and_back_revokes_capture_even_without_window_pid() {
        let access = TextAccess::default();
        let captured = access.window_generation.load(Ordering::Acquire);
        assert!(access.check_window(None, captured).is_ok());
        access.active_window_changed();
        access.active_window_changed();
        assert_eq!(access.check_window(None, captured).unwrap_err().code, BackendErrorCode::InvalidState);
        let fresh = access.window_generation.load(Ordering::Acquire);
        assert!(access.check_window(None, fresh).is_ok());
    }

    #[test]
    fn only_our_own_background_signal_can_preserve_a_verified_keyboard_target() {
        let app = std::process::id();
        let editor = X11Window { pid: app + 1, xid: 100 };
        let other = app + 2;
        let check = |sender, top| background_access_update(sender, None, Some(editor), || top);
        assert!(check(app, Some(editor)));
        assert!(!check(app, Some(X11Window { pid: app, xid: 100 })));
        assert!(!check(app, Some(X11Window { pid: other, xid: 100 })));
        assert!(!check(app, Some(X11Window { xid: 101, ..editor })));
        assert!(!check(app, None));
        assert!(!check(editor.pid, Some(editor)));
        assert!(!check(other, Some(editor)));
        assert!(!background_access_update(app, None, None, || None));
        assert!(background_access_update(other, Some(other), Some(editor), || Some(editor)));
    }

    #[test]
    fn gtk_blur_arriving_just_before_the_grab_still_requires_the_original_receiver() {
        let blur = Instant::now();
        let press = blur + Duration::from_micros(365);
        assert!(KeyboardGrab::pairs_with_press(Some(blur), true, press));
        assert!(!KeyboardGrab::pairs_with_press(Some(blur), false, press));
        assert!(!KeyboardGrab::pairs_with_press(
            Some(blur), true, blur + GRAB_EVENT_SKEW + Duration::from_millis(1),
        ));
        assert!(!KeyboardGrab::permits_blur(Some(KeyboardGrab::Held(9)), Some(blur), press));
    }

    #[test]
    fn only_one_blur_during_the_original_grab_can_return() {
        let now = Instant::now();
        let held = Some(KeyboardGrab::Held(9));
        assert!(!KeyboardGrab::permits_blur(None, None, now));
        assert!(KeyboardGrab::permits_blur(held, None, now));
        assert!(!KeyboardGrab::permits_blur(held, Some(now), now));
        assert!(!KeyboardGrab::permits_blur(
            Some(KeyboardGrab::Released(now)), None,
            now + GRAB_RETURN_LIMIT + Duration::from_millis(1),
        ));
    }

    #[test]
    fn released_grab_only_allows_the_existing_short_metadata_window() {
        let now = Instant::now();
        let released = KeyboardGrab::Released(now);
        assert!(KeyboardGrab::Held(1).active_at(now));
        assert!(released.active_at(now));
        assert!(released.active_at(now + GRAB_RETURN_LIMIT));
        assert!(!released.active_at(now + GRAB_RETURN_LIMIT + Duration::from_millis(1)));
    }

    #[test]
    fn only_live_editable_text_controls_are_permitted() {
        let state = [(1 << 7) | (1 << 8) | (1 << 12), 0];
        assert!(permitted(79, &state));
        assert!(permitted(61, &state));
        assert!(
            permitted(61, &[(1 << 7) | (1 << 12) | (1 << 24), 0]),
            "GTK reports SENSITIVE rather than ENABLED for editable TextView controls"
        );
        for role in [40, 60, 73, 94] {
            assert!(!permitted(role, &state));
        }
        assert!(!permitted(79, &[state[0] | (1 << 6), 0]));
        assert!(!permitted(79, &[state[0], 1 << (43 - 32)]));
        assert!(!permitted(79, &[(1 << 7) | (1 << 8)]));
    }

    #[derive(Default)]
    struct FixtureState {
        text: String,
        selection: Option<(i32, i32)>,
        focused: bool,
        writes: Vec<(&'static str, i32, i32)>,
        lose_reply: Option<&'static str>,
        reject_insert: bool,
        revoke_after_delete: bool,
    }
    struct Fixture(Mutex<FixtureState>);
    impl Fixture {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(FixtureState {
                text: "aね🙂z".into(),
                selection: Some((1, 3)),
                focused: true,
                ..Default::default()
            })))
        }
    }
    impl EditableTarget for Fixture {
        fn program(&self) -> &str {
            "editor"
        }
        fn snapshot(&self) -> Result<Document, BackendError> {
            let state = self.0.lock().unwrap();
            if !state.focused {
                return Err(changed());
            }
            let count = state.text.chars().count() as i32;
            Ok(Document {
                text: state.text.clone(),
                position: Position {
                    count,
                    caret: state.selection.map_or(0, |(_, end)| end),
                    selection: state.selection,
                },
            })
        }
        fn check_focus(&self) -> Result<(), BackendError> {
            if self.0.lock().unwrap().focused {
                Ok(())
            } else {
                Err(changed())
            }
        }
        fn set_text(&self, text: &str) -> Result<bool, BackendError> {
            let mut state = self.0.lock().unwrap();
            state.writes.push(("set", 0, 0));
            state.text = text.into();
            state.selection = None;
            if state.lose_reply == Some("set") {
                Err(write_unknown())
            } else {
                Ok(true)
            }
        }
        fn delete(&self, start: i32, end: i32) -> Result<bool, BackendError> {
            let mut state = self.0.lock().unwrap();
            let range = byte_range(&state.text, start, end)?;
            state.writes.push(("delete", start, end));
            state.text.replace_range(range, "");
            state.selection = None;
            if state.revoke_after_delete {
                state.focused = false;
            }
            if state.lose_reply == Some("delete") {
                Err(write_unknown())
            } else {
                Ok(true)
            }
        }
        fn insert(&self, at: i32, text: &str, bytes: i32) -> Result<bool, BackendError> {
            let mut state = self.0.lock().unwrap();
            state.writes.push(("insert", at, bytes));
            if state.reject_insert {
                return Ok(false);
            }
            let offset = byte_offset(&state.text, at).unwrap();
            state.text.insert_str(offset, text);
            if state.lose_reply == Some("insert") {
                Err(write_unknown())
            } else {
                Ok(true)
            }
        }
    }

    #[test]
    fn revoked_commit_claim_is_checked_after_validation_before_native_dispatch(){
        let target=Fixture::new();let field=EditableField::capture(target.clone()).unwrap();
        assert!(field.replace_guarded("aね🙂z","changed",Arc::new(||false)).is_err());
        assert!(target.0.lock().unwrap().writes.is_empty());
        field.replace("aね🙂z","changed").unwrap();
        assert!(field.revert_guarded("changed",Arc::new(||false)).is_err());
        assert_eq!(target.0.lock().unwrap().writes.len(),1);
        field.revert("changed").unwrap();assert_eq!(target.0.lock().unwrap().writes.len(),2);
    }
    #[test]
    fn full_field_undo_is_unicode_safe_single_use_and_compares_postimage() {
        let target = Fixture::new();
        let field = EditableField::capture(target.clone()).unwrap();
        field.replace("aね🙂z", "ね🙂").unwrap();
        assert!(field.revert("wrong").is_err());
        assert_eq!(target.0.lock().unwrap().text, "ね🙂");
        field.revert("ね🙂").unwrap();
        assert_eq!(target.0.lock().unwrap().text, "aね🙂z");
        assert!(field.revert("ね🙂").is_err());
        assert_eq!(target.0.lock().unwrap().writes.len(), 2);
        let field = EditableField::capture(target.clone()).unwrap();
        field.replace("aね🙂z", "new").unwrap();
        target.0.lock().unwrap().text = "user changed it".into();
        assert!(field.revert("new").is_err());
        assert_eq!(target.0.lock().unwrap().writes.len(), 3);
    }

    #[test]
    fn unknown_full_field_write_cannot_be_undone_automatically() {
        let target = Fixture::new();
        let field = EditableField::capture(target.clone()).unwrap();
        target.0.lock().unwrap().lose_reply = Some("set");
        assert_eq!(
            field.replace("aね🙂z", "new").unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
        assert_eq!(
            field.revert("new").unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
        assert_eq!(target.0.lock().unwrap().writes.len(), 1);
    }

    fn ask_field(target: &Arc<Fixture>) -> AskField {
        AskField {
            target: target.clone(),
            before: target.snapshot().unwrap(),
            used: AtomicBool::new(false),
        }
    }
    #[test]
    fn ask_write_inserts_without_deleting_an_incidental_selection_and_is_single_use() {
        let target = Fixture::new();
        let ask = ask_field(&target);
        assert_eq!(ask.selection().as_deref(), Some("ね🙂"));
        ask.write(false, "X", Box::new(|| true)).unwrap();
        assert_eq!(target.0.lock().unwrap().text, "aね🙂Xz");
        assert!(ask.write(false, "X", Box::new(|| true)).is_err());
        assert_eq!(target.0.lock().unwrap().writes.len(), 1);
        let target = Fixture::new();
        let ask = ask_field(&target);
        ask.write(true, "edited", Box::new(|| true)).unwrap();
        assert_eq!(target.0.lock().unwrap().text, "aeditedz");
    }
    #[test]
    fn ask_claim_and_snapshot_rejection_dispatch_no_write() {
        for change in 0..4 {
            let target = Fixture::new();
            let ask = ask_field(&target);
            match change {
                0 => target.0.lock().unwrap().text = "bね🙂z".into(),
                1 => target.0.lock().unwrap().selection = Some((0, 2)),
                2 => target.0.lock().unwrap().focused = false,
                _ => {}
            }
            assert!(ask
                .write(true, "unsafe", Box::new(move || change != 3))
                .is_err());
            assert!(target.0.lock().unwrap().writes.is_empty());
        }
    }
    #[test]
    fn ask_lost_ack_is_terminal_even_if_the_text_was_changed() {
        let target = Fixture::new();
        let ask = ask_field(&target);
        target.0.lock().unwrap().lose_reply = Some("set");
        assert_eq!(
            ask.write(true, "edited", Box::new(|| true))
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
        assert!(ask.write(true, "duplicate", Box::new(|| true)).is_err());
        assert_eq!(target.0.lock().unwrap().writes.len(), 1);
    }

    #[test]
    fn changed_selection_same_length_context_and_revoked_focus_cannot_write() {
        for edit in 0..3 {
            let target = Fixture::new();
            let selected = EditableSelection::capture(target.clone()).unwrap();
            let field = EditableField::capture(target.clone()).unwrap();
            {
                let mut state = target.0.lock().unwrap();
                match edit {
                    0 => state.selection = Some((0, 2)),
                    1 => state.text = "bね🙂z".into(),
                    _ => state.focused = false,
                }
            }
            assert_eq!(
                selected.replace("ね🙂", "X").unwrap_err().code,
                BackendErrorCode::InvalidState
            );
            assert_eq!(
                field.replace("aね🙂z", "X").unwrap_err().code,
                BackendErrorCode::InvalidState
            );
            assert!(target.0.lock().unwrap().writes.is_empty());
        }
    }

    #[test]
    fn selection_replace_and_revert_use_unicode_offsets_and_utf8_lengths() {
        let target = Fixture::new();
        let selection = EditableSelection::capture(target.clone()).unwrap();
        assert_eq!(selection.original(), "ね🙂");
        selection.replace("ね🙂", "🦀").unwrap();
        assert_eq!(target.0.lock().unwrap().text, "a🦀z");
        selection.revert("🦀").unwrap();
        let state = target.0.lock().unwrap();
        assert_eq!(state.text, "aね🙂z");
        assert_eq!(
            state.writes,
            [
                ("delete", 1, 3),
                ("insert", 1, 4),
                ("delete", 1, 2),
                ("insert", 1, 7)
            ]
        );
    }

    #[test]
    fn partial_failure_and_lost_reply_are_terminal_for_the_lease() {
        for (lose_reply, reject_insert, revoke_after_delete, writes) in [
            (Some("delete"), false, false, 1),
            (Some("insert"), false, false, 2),
            (None, true, false, 2),
            (None, false, true, 1),
        ] {
            let target = Fixture::new();
            {
                let mut state = target.0.lock().unwrap();
                state.lose_reply = lose_reply;
                state.reject_insert = reject_insert;
                state.revoke_after_delete = revoke_after_delete;
            }
            let selection = EditableSelection::capture(target.clone()).unwrap();
            for result in [
                selection.replace("ね🙂", "X"),
                selection.replace("ね🙂", "X"),
                selection.revert("X"),
            ] {
                assert_eq!(result.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
            }
            assert_eq!(target.0.lock().unwrap().writes.len(), writes);
        }
    }

    #[test]
    fn full_field_lost_acknowledgement_cannot_repeat_set_text() {
        let target = Fixture::new();
        target.0.lock().unwrap().lose_reply = Some("set");
        let field = EditableField::capture(target.clone()).unwrap();
        for _ in 0..2 {
            assert_eq!(
                field.replace("aね🙂z", "new").unwrap_err().code,
                BackendErrorCode::OutcomeUnknown
            );
        }
        let state = target.0.lock().unwrap();
        assert_eq!(state.text, "new");
        assert_eq!(state.writes.len(), 1);
    }
}
