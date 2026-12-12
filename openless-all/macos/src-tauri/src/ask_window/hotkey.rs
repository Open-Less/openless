use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, OnceLock, Weak,
    },
    time::{Duration, Instant},
};

use global_hotkey::hotkey::Code;
use openless_core::DictationHotkeyEdge;
use parking_lot::Mutex;
use serde::Serialize;
use tokio::sync::mpsc;

use crate::{
    shortcut_binding::{
        is_side_specific_modifier_tag, legacy_modifier_trigger, normalize_side_modifier_tag,
        parse_primary,
    },
    types::{HotkeyMode, HotkeyTrigger, ShortcutBinding},
};

use super::{capture, voice, Desktop};

const CHORD_GRACE: Duration = Duration::from_millis(170);
const FN_GRACE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Availability {
    Available,
    Unbound,
    UnsupportedBinding,
    ConflictingSpace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Binding {
    key: Option<u16>,
    requirements: [u16; 4],
    mode: HotkeyMode,
    swallow_primary: bool,
    modifier_only: bool,
}

const CMD: u16 = 0b11;
const CTRL: u16 = 0b11 << 2;
const ALT: u16 = 0b11 << 4;
const SHIFT: u16 = 0b11 << 6;
const FN: u16 = 1 << 8;
const EITHER_SIDE: u16 = 1 << 9;
const MODIFIER_GROUPS: [u16; 4] = [CMD, CTRL, ALT, SHIFT];

fn modifiers_match(expected: [u16; 4], actual: u16) -> bool {
    actual & FN == 0
        && MODIFIER_GROUPS
            .into_iter()
            .zip(expected)
            .all(|(group, required)| {
                let down = actual & group;
                if required == EITHER_SIDE {
                    down != 0
                } else {
                    down == required
                }
            })
}

fn parse_binding(binding: &ShortcutBinding, mode: HotkeyMode) -> Result<Binding, Availability> {
    let mut physical = Binding {
        key: None,
        requirements: [0; 4],
        mode,
        swallow_primary: false,
        modifier_only: false,
    };
    if let Some(trigger) = legacy_modifier_trigger(binding) {
        physical.key = Some(native_trigger(trigger).ok_or(Availability::UnsupportedBinding)?);
        physical.modifier_only = true;
        physical.swallow_primary = false;
        return Ok(physical);
    }
    if binding.primary == "MacDictationKey" && binding.modifiers.is_empty() {
        physical.key = Some(176);
        physical.swallow_primary = true;
        return Ok(physical);
    }
    let modifier_chord = openless_core::is_modifier_chord_binding(binding);
    if !modifier_chord && binding.primary.trim().is_empty() && binding.primary != " " {
        return Err(Availability::Unbound);
    }
    for raw in &binding.modifiers {
        let tag = normalize_side_modifier_tag(raw);
        let (index, bits) = match tag.as_str() {
            "cmd-left" => (0, 1),
            "cmd-right" => (0, 2),
            "ctrl-left" => (1, 1),
            "ctrl-right" => (1, 2),
            "alt-left" => (2, 1),
            "alt-right" => (2, 2),
            "shift-left" => (3, 1),
            "shift-right" => (3, 2),
            "cmd" | "command" | "meta" | "win" | "super" => (0, 3),
            "ctrl" | "control" => (1, 3),
            "alt" | "opt" | "option" => (2, 3),
            "shift" => (3, 3),
            _ => return Err(Availability::UnsupportedBinding),
        };
        if bits == 3 {
            if physical.requirements[index] != 0 {
                return Err(Availability::UnsupportedBinding);
            }
            physical.requirements[index] = EITHER_SIDE;
        } else {
            if physical.requirements[index] == EITHER_SIDE {
                return Err(Availability::UnsupportedBinding);
            }
            physical.requirements[index] |= bits << (index * 2);
        }
    }
    if modifier_chord {
        physical.modifier_only = true;
    } else {
        let code = parse_primary(&binding.primary).map_err(|_| Availability::UnsupportedBinding)?;
        if code == Code::Space {
            return Err(Availability::ConflictingSpace);
        }
        physical.key = native_code(code);
        if physical.key.is_none() {
            return Err(Availability::UnsupportedBinding);
        }
        physical.swallow_primary = !binding
            .modifiers
            .iter()
            .any(|tag| is_side_specific_modifier_tag(tag));
    }
    Ok(physical)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceQaGestureAction {
    Start { gesture_id: u64 },
    StopAndSubmit { gesture_id: u64 },
    Cancel { gesture_id: u64 },
    Dismiss { gesture_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    Stock,
    Pass,
    Consume,
}

static NEXT_VOICE_QA_GESTURE_ID: AtomicU64 = AtomicU64::new(1);

fn next_voice_qa_gesture_id() -> u64 {
    NEXT_VOICE_QA_GESTURE_ID.fetch_add(1, Ordering::Relaxed)
}

struct Runtime {
    desktop: Weak<Desktop>,
    tx: mpsc::UnboundedSender<Message>,
    native: Mutex<Native>,
    suspended: AtomicBool,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub(super) fn install(desktop: Weak<Desktop>) {
    let (tx, rx) = mpsc::unbounded_channel();
    if RUNTIME
        .set(Runtime {
            desktop: desktop.clone(),
            tx,
            native: Mutex::new(Native::default()),
            suspended: AtomicBool::new(false),
        })
        .is_ok()
    {
        tauri::async_runtime::spawn(dispatch(desktop, rx));
    }
}

pub(crate) fn set_binding(binding: &ShortcutBinding, mode: HotkeyMode) -> Availability {
    let parsed = parse_binding(binding, mode);
    if let Some(runtime) = RUNTIME.get() {
        let mut native = runtime.native.lock();
        if native.binding != parsed.ok() {
            native.invalidate(&runtime.tx);
            native.binding = parsed.ok();
        }
    }
    parsed.map_or_else(|availability| availability, |_| Availability::Available)
}

pub(crate) fn reset_physical_state() {
    if let Some(runtime) = RUNTIME.get() {
        let mut native = runtime.native.lock();
        native.invalidate(&runtime.tx);
        native.modifiers = 0;
        native.space = SpaceLatch::default();
        native.paired_primary = None;
        native.escape_captured = false;
    }
}

pub(crate) fn set_suspended(suspended: bool) {
    if let Some(runtime) = RUNTIME.get() {
        runtime.suspended.store(suspended, Ordering::Release);
        if suspended {
            runtime.native.lock().invalidate(&runtime.tx);
        }
    }
}

pub(crate) fn fn_is_held() -> bool {
    RUNTIME
        .get()
        .is_some_and(|runtime| runtime.native.lock().modifiers & FN != 0)
}

/// Physical recording controller, including the ordinary dictation route
/// handled by Ask before the legacy monitor can update its own latch.

pub(crate) fn held_recording_key() -> Option<u16> {
    let runtime = RUNTIME.get()?;
    runtime.desktop.upgrade()?;
    let native = runtime.native.lock();
    let (key, _) = native.paired_primary?;
    (native.modifiers & native_modifier(key) != 0).then_some(key)
}

/// Called by `Desktop` / `voice_macos` when Voice Q&A finishes, fails, cancels, or hides,
/// allowing the hotkey state machine to return to `Idle` if `gesture_id` matches (or `None` to reset unconditionally).
pub(crate) fn finish_voice_qa(gesture_id: Option<u64>) {
    if let Some(runtime) = RUNTIME.get() {
        runtime.native.lock().finish_voice_qa(gesture_id);
    }
}

pub(crate) fn notify_voice_qa_window_open(gesture_id: u64) {
    if let Some(runtime) = RUNTIME.get() {
        runtime.native.lock().mark_voice_qa_window_open(gesture_id);
    }
}

pub(crate) fn voice_qa_is_active() -> bool {
    RUNTIME
        .get()
        .is_some_and(|runtime| runtime.native.lock().voice_qa.is_active())
}

pub(crate) fn can_buffer_space() -> bool {
    crate::build_identity::ask_anything_available()
        && RUNTIME.get().is_some_and(|runtime| {
            !runtime.suspended.load(Ordering::Acquire) && {
                let native = runtime.native.lock();
                native.voice_qa == VoiceQaState::Idle && native.modifiers == 0
            }
        })
}

pub(crate) fn abort_fn_companion() {
    if let Some(runtime) = RUNTIME.get() {
        let mut native = runtime.native.lock();
        if native.modifiers & FN != 0 {
            native.abort_for_companion(&runtime.tx);
        }
    }
}

pub(crate) fn keyboard_edge(key: u16, down: bool, repeat: bool, disabled: bool) -> Disposition {
    if !crate::build_identity::ask_anything_available() {
        return Disposition::Stock;
    }
    let Some(runtime) = RUNTIME.get() else {
        return Disposition::Stock;
    };
    let Some(desktop) = runtime.desktop.upgrade() else {
        return Disposition::Stock;
    };
    runtime.native.lock().key_edge(
        desktop.as_ref(),
        &runtime.tx,
        key,
        down,
        repeat,
        disabled || runtime.suspended.load(Ordering::Acquire),
    )
}

#[derive(Default)]
struct SpaceLatch {
    down: bool,
    captured: bool,
}

impl SpaceLatch {
    fn edge(&mut self, down: bool, repeat: bool, claim: impl FnOnce() -> bool) -> bool {
        if !down {
            self.down = false;
            return std::mem::take(&mut self.captured);
        }
        if !self.down && !repeat {
            self.down = true;
            self.captured = claim();
        }
        self.captured
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum VoiceQaState {
    #[default]
    Idle,
    RecordingAwaitRelease {
        gesture_id: u64,
        fn_down: bool,
        space_down: bool,
    },
    RecordingArmed {
        gesture_id: u64,
    },
    Finalizing {
        gesture_id: u64,
    },
    WindowOpen {
        gesture_id: u64,
    },
}

impl VoiceQaState {
    fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    fn is_capturing_or_finalizing(self) -> bool {
        matches!(
            self,
            Self::RecordingAwaitRelease { .. }
                | Self::RecordingArmed { .. }
                | Self::Finalizing { .. }
        )
    }

    fn gesture_id(self) -> Option<u64> {
        match self {
            Self::Idle => None,
            Self::RecordingAwaitRelease { gesture_id, .. }
            | Self::RecordingArmed { gesture_id }
            | Self::Finalizing { gesture_id }
            | Self::WindowOpen { gesture_id } => Some(gesture_id),
        }
    }
}

#[derive(Default)]
struct Native {
    binding: Option<Binding>,
    modifiers: u16,
    space: SpaceLatch,
    held: Option<Held>,
    released_fn_tap: Option<Arc<Stroke>>,
    paired_primary: Option<(u16, Disposition)>,
    escape_captured: bool,
    fn_only_down_clean: bool,
    voice_qa: VoiceQaState,
    fn_stop_consumed: bool,
    fn_dismiss_at: Option<Instant>,
    enter_stop_consumed: Option<u16>,
    voice_qa_escape_captured: bool,
}

struct Held {
    stroke: Arc<Stroke>,
    chord_taken: bool,
    companion: bool,
    started_while_ordinary_active: bool,
}

struct Stroke {
    id: u64,
    at: Instant,
    binding: Binding,
    origin: Origin,
    foreground_pid: Option<u32>,

    space_epoch: u64,
}

enum Origin {
    Ordinary,
    Ask(Option<voice::Target>),
}

struct Chord {
    trigger: Option<capture::Trigger>,
    autostart: bool,
    generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FnCommit {
    Held,
    ReleasedTap,
}

enum Message {
    Press(Arc<Stroke>),
    Release(u64, Instant),
    Grace(u64),
    Chord(u64, Chord),
    Abort(u64),
    Escape,
    VoiceQa(VoiceQaGestureAction),
    VoiceQaUpgrade { stroke_id: u64, gesture_id: u64 },
}

impl Native {
    fn invalidate(&mut self, tx: &mpsc::UnboundedSender<Message>) {
        self.released_fn_tap = None;
        self.fn_only_down_clean = false;
        if let Some(held) = self.held.take() {
            let _ = tx.send(Message::Abort(held.stroke.id));
        }
        self.cancel_voice_qa(tx);
    }

    fn cancel_voice_qa(&mut self, tx: &mpsc::UnboundedSender<Message>) {
        if let Some(gesture_id) = self.voice_qa.gesture_id() {
            let was_window_open = matches!(self.voice_qa, VoiceQaState::WindowOpen { .. });
            self.voice_qa = VoiceQaState::Idle;
            let action = if was_window_open {
                VoiceQaGestureAction::Dismiss { gesture_id }
            } else {
                VoiceQaGestureAction::Cancel { gesture_id }
            };
            let _ = tx.send(Message::VoiceQa(action));
        }
        self.fn_stop_consumed = false;
        self.fn_dismiss_at = None;
        self.enter_stop_consumed = None;
        self.voice_qa_escape_captured = false;
    }

    fn mark_voice_qa_window_open(&mut self, gesture_id: u64) {
        match self.voice_qa {
            VoiceQaState::Finalizing { gesture_id: current }
            | VoiceQaState::WindowOpen { gesture_id: current }
                if current == gesture_id =>
            {
                self.voice_qa = VoiceQaState::WindowOpen { gesture_id };
            }
            VoiceQaState::Idle => {
                self.voice_qa = VoiceQaState::WindowOpen { gesture_id };
            }
            _ => {}
        }
    }

    fn finish_voice_qa(&mut self, gesture_id: Option<u64>) {
        let matches = match gesture_id {
            None => true,
            Some(id) => self.voice_qa.gesture_id() == Some(id),
        };
        if matches {
            self.voice_qa = VoiceQaState::Idle;
            if self.modifiers & FN == 0 {
                self.fn_stop_consumed = false;
                self.fn_dismiss_at = None;
            }
            self.enter_stop_consumed = None;
        }
    }

    fn pending_fn(&self, id: u64) -> bool {
        self.held.as_ref().is_some_and(|held| {
            held.stroke.id == id
                && !held.chord_taken
                && !held.companion
                && held.stroke.context_is_current()
        })
    }

    fn key_edge(
        &mut self,
        desktop: &Desktop,
        tx: &mpsc::UnboundedSender<Message>,
        key: u16,
        down: bool,
        repeat: bool,
        disabled: bool,
    ) -> Disposition {
        let modifier = native_modifier(key);
        if down {
            self.modifiers |= modifier;
        } else {
            self.modifiers &= !modifier;
        }
        if disabled {
            self.invalidate(tx);
        }
        if down && key != FN_KEY && key != SPACE {
            self.fn_only_down_clean = false;
            self.fn_dismiss_at = None;
        }
        if key == ESCAPE {
            if !down && std::mem::take(&mut self.voice_qa_escape_captured) {
                return Disposition::Consume;
            }
            if down && self.voice_qa_escape_captured {
                return Disposition::Consume;
            }
            if down && !repeat && !disabled && self.voice_qa.is_capturing_or_finalizing() {
                if let Some(gesture_id) = self.voice_qa.gesture_id() {
                    self.voice_qa = VoiceQaState::Idle;
                    self.voice_qa_escape_captured = true;
                    self.fn_stop_consumed = self.modifiers & FN != 0;
                    self.enter_stop_consumed = None;
                    let _ = tx.send(Message::VoiceQa(VoiceQaGestureAction::Cancel { gesture_id }));
                    return Disposition::Consume;
                }
            }
            if self.voice_qa.is_capturing_or_finalizing() {
                return Disposition::Stock;
            }
            if matches!(self.voice_qa, VoiceQaState::WindowOpen { .. }) {
                return Disposition::Stock;
            }
            if down && !disabled {
                desktop.cancel_pending_open();
            }
            if !down && std::mem::take(&mut self.escape_captured) {
                return Disposition::Consume;
            }
            if down
                && (self.escape_captured
                    || (!disabled && desktop.voice_is_pending() && desktop.is_focused()))
            {
                if !self.escape_captured {
                    let _ = tx.send(Message::Escape);
                }
                self.escape_captured = true;
                return Disposition::Consume;
            }
        }
        if key == RETURN || key == KEYPAD_ENTER {
            if !down && self.enter_stop_consumed == Some(key) {
                self.enter_stop_consumed = None;
                return Disposition::Consume;
            }
            if down && repeat && self.enter_stop_consumed == Some(key) {
                return Disposition::Consume;
            }
            if down && !repeat && !disabled && self.modifiers == 0 {
                if let VoiceQaState::RecordingArmed { gesture_id } = self.voice_qa {
                    self.voice_qa = VoiceQaState::Finalizing { gesture_id };
                    self.enter_stop_consumed = Some(key);
                    self.released_fn_tap = None;
                    let _ = tx.send(Message::VoiceQa(VoiceQaGestureAction::StopAndSubmit {
                        gesture_id,
                    }));
                    return Disposition::Consume;
                }
            }
        }
        if key == SPACE {
            match self.voice_qa {
                VoiceQaState::RecordingAwaitRelease {
                    gesture_id,
                    fn_down,
                    space_down: _,
                } => {
                    let handled = self.space.edge(down, repeat, || true);
                    if !down {
                        if !fn_down {
                            self.voice_qa = VoiceQaState::RecordingArmed { gesture_id };
                        } else {
                            self.voice_qa = VoiceQaState::RecordingAwaitRelease {
                                gesture_id,
                                fn_down,
                                space_down: false,
                            };
                        }
                    } else if !repeat {
                        self.voice_qa = VoiceQaState::RecordingAwaitRelease {
                            gesture_id,
                            fn_down,
                            space_down: true,
                        };
                    }
                    return if handled {
                        Disposition::Consume
                    } else {
                        Disposition::Stock
                    };
                }
                VoiceQaState::RecordingArmed { .. }
                | VoiceQaState::Finalizing { .. }
                | VoiceQaState::WindowOpen { .. } => {
                    let handled = self.space.edge(down, repeat, || false);
                    return if handled {
                        Disposition::Consume
                    } else {
                        Disposition::Stock
                    };
                }
                VoiceQaState::Idle => {}
            }

            let modifiers = self.modifiers;
            let handled = if modifiers == FN {
                let binding = self.binding;
                let held = &mut self.held;
                let paired_primary = &mut self.paired_primary;
                let released_fn_tap = &mut self.released_fn_tap;
                let fn_only_down_clean = &mut self.fn_only_down_clean;
                let fn_dismiss_at = &mut self.fn_dismiss_at;
                let fn_stop_consumed = &mut self.fn_stop_consumed;
                let voice_qa = &mut self.voice_qa;
                self.space.edge(down, repeat, || {
                    if disabled
                        || !crate::build_identity::ask_anything_available()
                        || crate::unicode_keystroke::is_secure_input_enabled()
                    {
                        return false;
                    }
                    let dismissed_chord = fn_dismiss_at.is_some();
                    let mut upgrade_stroke_id: Option<u64> = None;
                    let can_start = if dismissed_chord {
                        if desktop.ports.ordinary_dictation_is_active() {
                            false
                        } else {
                            *fn_dismiss_at = None;
                            *fn_stop_consumed = false;
                            true
                        }
                    } else if binding.is_some_and(is_mac_fn) {
                        if let Some(held_state) = held.as_mut().filter(|held_state| {
                            is_mac_fn(held_state.stroke.binding)
                                && !held_state.chord_taken
                                && !held_state.companion
                                && !held_state.started_while_ordinary_active
                        }) {
                            held_state.chord_taken = true;
                            let stroke_id = held_state.stroke.id;
                            *held = None;
                            if paired_primary.is_some_and(|(primary, _)| primary == FN_KEY) {
                                *paired_primary = None;
                            }
                            *released_fn_tap = None;
                            upgrade_stroke_id = Some(stroke_id);
                            true
                        } else {
                            false
                        }
                    } else {
                        !desktop.ports.ordinary_dictation_is_active() && *fn_only_down_clean
                    };
                    if !can_start {
                        return false;
                    }
                    *fn_only_down_clean = false;
                    let gesture_id = next_voice_qa_gesture_id();
                    let msg = match upgrade_stroke_id {
                        Some(stroke_id) => Message::VoiceQaUpgrade {
                            stroke_id,
                            gesture_id,
                        },
                        None => Message::VoiceQa(VoiceQaGestureAction::Start { gesture_id }),
                    };
                    if tx.send(msg).is_err() {
                        return false;
                    }
                    *voice_qa = VoiceQaState::RecordingAwaitRelease {
                        gesture_id,
                        fn_down: true,
                        space_down: true,
                    };
                    true
                })
            } else {
                let held = &mut self.held;
                self.space.edge(down, repeat, || {
                    if disabled || !crate::build_identity::ask_anything_available() {
                        return false;
                    }

                    if crate::unicode_keystroke::is_secure_input_enabled() {
                        return false;
                    }
                    let Some(held) = held.as_mut().filter(|held| {
                        !held.chord_taken
                            && !held.companion
                            && !is_mac_fn(held.stroke.binding)
                            && still_matches(held.stroke.binding, modifiers)
                    }) else {
                        return false;
                    };
                    let foreground = capture::foreground();
                    let trigger = match &held.stroke.origin {
                        Origin::Ask(_) => {
                            if !desktop.is_native_target(foreground.as_ref()) {
                                return false;
                            }
                            None
                        }
                        Origin::Ordinary => {
                            if desktop.is_native_target(foreground.as_ref()) {
                                return false;
                            }
                            Some(capture::Trigger::at_key_event(foreground))
                        }
                    };
                    let chord = Chord {
                        trigger,
                        autostart: !desktop.voice_is_pending(),
                        generation: desktop.begin_open(),
                    };
                    held.chord_taken = tx.send(Message::Chord(held.stroke.id, chord)).is_ok();
                    held.chord_taken
                })
            };
            if down && !handled {
                if !self.held.as_ref().is_some_and(|held| {
                    is_mac_fn(held.stroke.binding) && held.stroke.at.elapsed() >= FN_GRACE
                }) {
                    self.abort_for_companion(tx);
                }
            }
            return if handled {
                Disposition::Consume
            } else {
                Disposition::Stock
            };
        }
        if key == FN_KEY {
            match self.voice_qa {
                VoiceQaState::RecordingAwaitRelease {
                    gesture_id,
                    fn_down: _,
                    space_down,
                } => {
                    self.fn_only_down_clean = false;
                    if down {
                        if !repeat {
                            self.voice_qa = VoiceQaState::RecordingAwaitRelease {
                                gesture_id,
                                fn_down: true,
                                space_down,
                            };
                        }
                    } else {
                        if self
                            .paired_primary
                            .is_some_and(|(primary, _)| primary == FN_KEY)
                        {
                            self.paired_primary = None;
                        }
                        self.held = None;
                        if !space_down {
                            self.voice_qa = VoiceQaState::RecordingArmed { gesture_id };
                        } else {
                            self.voice_qa = VoiceQaState::RecordingAwaitRelease {
                                gesture_id,
                                fn_down: false,
                                space_down,
                            };
                        }
                    }
                    return Disposition::Pass;
                }
                VoiceQaState::RecordingArmed { gesture_id } => {
                    self.fn_only_down_clean = false;
                    if down && !repeat && !disabled && self.modifiers == FN {
                        self.voice_qa = VoiceQaState::Finalizing { gesture_id };
                        self.fn_stop_consumed = true;
                        self.released_fn_tap = None;
                        let _ = tx.send(Message::VoiceQa(VoiceQaGestureAction::StopAndSubmit {
                            gesture_id,
                        }));
                    } else if !down {
                        self.fn_stop_consumed = false;
                    }
                    return Disposition::Pass;
                }
                VoiceQaState::Finalizing { .. } => {
                    self.fn_only_down_clean = false;
                    if !down {
                        self.fn_stop_consumed = false;
                    } else if !repeat {
                        self.fn_stop_consumed = true;
                    }
                    return Disposition::Pass;
                }
                VoiceQaState::WindowOpen { gesture_id } => {
                    self.fn_only_down_clean = false;
                    if down && !repeat && !disabled && self.modifiers == FN {
                        self.voice_qa = VoiceQaState::Idle;
                        self.fn_stop_consumed = true;
                        self.fn_dismiss_at = Some(Instant::now());
                        self.released_fn_tap = None;
                        let _ = tx.send(Message::VoiceQa(VoiceQaGestureAction::Dismiss {
                            gesture_id,
                        }));
                    } else if !down {
                        self.fn_stop_consumed = false;
                        self.fn_dismiss_at = None;
                    }
                    return Disposition::Pass;
                }
                VoiceQaState::Idle => {
                    if !down {
                        self.fn_only_down_clean = false;
                        self.fn_dismiss_at = None;
                        if std::mem::take(&mut self.fn_stop_consumed) {
                            return Disposition::Pass;
                        }
                    } else if repeat {
                        if self.fn_stop_consumed {
                            return Disposition::Pass;
                        }
                    } else {
                        self.fn_stop_consumed = false;
                        self.fn_dismiss_at = None;
                        if !self.binding.is_some_and(is_mac_fn) {
                            self.fn_only_down_clean = !disabled && self.modifiers == FN;
                        }
                    }
                }
            }
        }
        if self.voice_qa.is_active() {
            return Disposition::Stock;
        }
        if let Some((primary, disposition)) = self.paired_primary {
            if primary == key {
                if !down {
                    self.paired_primary = None;
                    if let Some(held) = self.held.take() {
                        let at = Instant::now();
                        if is_mac_fn(held.stroke.binding)
                            && !held.chord_taken
                            && !held.companion
                            && quick_fn_tap(
                                held.stroke.binding.mode,
                                at.saturating_duration_since(held.stroke.at),
                            )
                        {
                            self.released_fn_tap = Some(held.stroke.clone());
                        }
                        let _ = tx.send(Message::Release(held.stroke.id, at));
                    }
                }
                return disposition;
            }
        }
        let Some(binding) = self.binding.filter(|_| !disabled) else {
            return Disposition::Stock;
        };

        if key == 63 && is_mac_fn(binding) && crate::unicode_keystroke::is_secure_input_enabled() {
            return Disposition::Pass;
        }
        if binding.key.is_none()
            && modifier != 0
            && self.held.is_some()
            && !still_matches(binding, self.modifiers)
        {
            if let Some(held) = self.held.take() {
                let _ = tx.send(Message::Release(held.stroke.id, Instant::now()));
            }
            return Disposition::Pass;
        }
        if repeat || !down {
            return if is_mac_fn(binding) && binding.key == Some(key) {
                Disposition::Pass
            } else {
                Disposition::Stock
            };
        }
        let matches_binding = if let Some(primary) = binding.key {
            primary == key
                && ((binding.modifier_only && !is_mac_fn(binding))
                    || still_matches(binding, self.modifiers))
        } else {
            modifier != 0 && still_matches(binding, self.modifiers)
        };
        if !matches_binding {
            if modifier == 0 || (modifier != FN && self.modifiers & FN != 0) {
                self.abort_for_companion(tx);
            }
            return if is_mac_fn(binding) && binding.key == Some(key) {
                Disposition::Pass
            } else {
                Disposition::Stock
            };
        }
        if self.held.is_some() {
            return Disposition::Pass;
        }
        self.released_fn_tap = None;
        let foreground = capture::foreground();
        let foreground_pid = foreground.as_ref().map(|app| app.pid);
        let origin = if desktop.is_native_target(foreground.as_ref()) {
            Origin::Ask(desktop.target_at_press())
        } else {
            Origin::Ordinary
        };
        let stroke = Arc::new(Stroke {
            id: crate::hotkey::next_press_id(),
            at: Instant::now(),
            binding,
            origin,
            foreground_pid,

            space_epoch: super::active_space_epoch(),
        });
        if tx.send(Message::Press(stroke.clone())).is_err() {
            return Disposition::Stock;
        }
        let disposition = if binding.swallow_primary {
            Disposition::Consume
        } else {
            Disposition::Pass
        };
        if binding.key.is_some() {
            self.paired_primary = Some((key, disposition));
        }
        let started_while_ordinary_active = desktop.ports.ordinary_dictation_is_active();
        self.held = Some(Held {
            stroke,
            chord_taken: false,
            companion: false,
            started_while_ordinary_active,
        });
        disposition
    }

    fn abort_for_companion(&mut self, tx: &mpsc::UnboundedSender<Message>) {
        self.fn_only_down_clean = false;
        self.fn_dismiss_at = None;
        if let Some(held) = self
            .held
            .as_mut()
            .filter(|held| !held.chord_taken && !held.companion)
        {
            held.companion = true;
            if held.stroke.binding.modifier_only {
                let _ = tx.send(Message::Abort(held.stroke.id));
            }
        }
    }
}

fn still_matches(binding: Binding, physical_modifiers: u16) -> bool {
    let primary = binding.key.map(native_modifier).unwrap_or(0);
    modifiers_match(binding.requirements, physical_modifiers & !primary)
}

fn is_mac_fn(binding: Binding) -> bool {
    binding.key == native_trigger(HotkeyTrigger::Fn) && binding.key.is_some()
}

impl Stroke {
    fn matches_foreground(&self, foreground: Option<&capture::Foreground>) -> bool {
        if self.space_epoch != super::active_space_epoch()
            || crate::unicode_keystroke::is_secure_input_enabled()
        {
            return false;
        }
        self.foreground_pid == foreground.map(|app| app.pid)
    }

    fn context_is_current(&self) -> bool {
        self.matches_foreground(capture::foreground().as_ref())
    }
}

fn quick_fn_tap(mode: HotkeyMode, held: Duration) -> bool {
    mode != HotkeyMode::Hold && held < FN_GRACE
}

pub(super) fn fn_stroke_is_current(id: u64, commit: FnCommit) -> bool {
    RUNTIME.get().is_some_and(|runtime| {
        let native = runtime.native.lock();
        match commit {
            FnCommit::Held => native.pending_fn(id),
            FnCommit::ReleasedTap => native.released_fn_tap.as_ref().is_some_and(|stroke| {
                stroke.id == id && stroke.at.elapsed() < FN_GRACE * 2 && stroke.context_is_current()
            }),
        }
    })
}

struct Dispatch {
    stroke: Arc<Stroke>,
    started: bool,
    stop_only: bool,
    completed: bool,
}

async fn dispatch(desktop: Weak<Desktop>, mut receiver: mpsc::UnboundedReceiver<Message>) {
    let (edges, mut ordinary) = mpsc::unbounded_channel();
    let ordinary_desktop = desktop.clone();
    tauri::async_runtime::spawn(async move {
        while let Some((edge, mode, arbitrated_fn)) = ordinary.recv().await {
            let Some(desktop) = ordinary_desktop.upgrade() else {
                break;
            };
            let delivery = desktop.ports.ordinary_dictation_edge(edge, arbitrated_fn);
            if mode == HotkeyMode::Hold {
                tauri::async_runtime::spawn(delivery);
            } else {
                delivery.await;
            }
        }
    });
    let mut current: Option<Dispatch> = None;
    while let Some(message) = receiver.recv().await {
        let Some(desktop) = desktop.upgrade() else {
            break;
        };
        match message {
            Message::Press(stroke) => {
                let active = desktop.ports.ordinary_dictation_is_active();
                let mac_fn = is_mac_fn(stroke.binding);
                if mac_fn {
                    desktop.warm_dictation();
                }
                let preexisting_grace = !mac_fn
                    && matches!(stroke.origin, Origin::Ordinary)
                    && stroke.binding.modifier_only
                    && !active;
                let immediate_stop = active && matches!(stroke.origin, Origin::Ordinary);
                if !immediate_stop
                    && (mac_fn
                        || (!preexisting_grace
                            && matches!(stroke.binding.mode, HotkeyMode::Hold | HotkeyMode::Auto)
                            && (matches!(stroke.origin, Origin::Ordinary)
                                || !desktop.voice_is_pending())))
                {
                    if let Some(runtime) = RUNTIME.get() {
                        let tx = runtime.tx.clone();
                        let id = stroke.id;
                        let deadline = stroke.at + if mac_fn { FN_GRACE } else { CHORD_GRACE };
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep_until(deadline.into()).await;
                            let _ = tx.send(Message::Grace(id));
                        });
                    }
                }
                let mut next = Dispatch {
                    stroke,
                    started: false,
                    stop_only: active,
                    completed: false,
                };
                if preexisting_grace || immediate_stop {
                    next.start(&desktop, &edges, false, None);
                }
                current = Some(next);
            }
            Message::Grace(id) => {
                if let Some(state) = current
                    .as_mut()
                    .filter(|state| state.stroke.id == id && !state.completed)
                {
                    let mac_fn = is_mac_fn(state.stroke.binding);
                    if mac_fn && !fn_stroke_is_current(id, FnCommit::Held) {
                        continue;
                    }
                    if mac_fn
                        || !matches!(state.stroke.origin, Origin::Ordinary)
                        || !desktop.ports.ordinary_dictation_is_active()
                    {
                        state.start(&desktop, &edges, mac_fn, mac_fn.then_some(FnCommit::Held));
                    }
                }
            }
            Message::Release(id, at) => {
                let Some(mut state) = current.take() else {
                    continue;
                };
                if state.stroke.id != id {
                    current = Some(state);
                    continue;
                }
                if state.completed {
                    continue;
                }
                let commit = if is_mac_fn(state.stroke.binding) && !state.started {
                    if !fn_stroke_is_current(id, FnCommit::ReleasedTap) {
                        continue;
                    }
                    Some(FnCommit::ReleasedTap)
                } else {
                    None
                };
                state.start(&desktop, &edges, true, commit);
                state.release(&desktop, &edges, at);
            }
            Message::Chord(id, chord) => {
                let Some(state) = current
                    .as_mut()
                    .filter(|state| state.stroke.id == id && !state.completed)
                else {
                    continue;
                };
                let cancel = chord.trigger.is_some() && state.started && !state.stop_only;
                let autostart = chord.autostart && !desktop.voice_is_pending();
                let desktop = desktop.clone();
                tauri::async_runtime::spawn(async move {
                    if cancel {
                        desktop
                            .ports
                            .ordinary_dictation_edge(
                                DictationHotkeyEdge::Combined {
                                    press_id: id,
                                    at: Instant::now(),
                                },
                                None,
                            )
                            .await;
                    }
                    if let Err(error) = desktop
                        .open_with(chord.trigger, Some(autostart), chord.generation)
                        .await
                    {
                        log::warn!("[ask-window] could not open: {error}");
                    }
                });
                state.completed = true;
            }
            Message::Abort(id) => {
                if let Some(state) = current
                    .as_mut()
                    .filter(|state| state.stroke.id == id && !state.completed)
                {
                    state.abort(&desktop);
                    state.completed = true;
                }
            }
            Message::Escape => {
                desktop.dismiss_composer_from_escape();
            }
            Message::VoiceQa(action) => {
                desktop.on_voice_qa_gesture(action);
            }
            Message::VoiceQaUpgrade {
                stroke_id,
                gesture_id,
            } => {
                if let Some(state) = current
                    .as_mut()
                    .filter(|state| state.stroke.id == stroke_id && !state.completed)
                {
                    state.completed = true;
                    if state.started && !state.stop_only {
                        match state.stroke.origin {
                            Origin::Ordinary => {
                                desktop
                                    .ports
                                    .ordinary_dictation_edge(
                                        DictationHotkeyEdge::Combined {
                                            press_id: stroke_id,
                                            at: Instant::now(),
                                        },
                                        None,
                                    )
                                    .await;
                            }
                            Origin::Ask(_) => desktop.voice.cancel_press(stroke_id),
                        }
                    }
                }
                let still_expecting = RUNTIME.get().is_some_and(|runtime| {
                    runtime.native.lock().voice_qa.gesture_id() == Some(gesture_id)
                });
                if still_expecting {
                    desktop.on_voice_qa_gesture(VoiceQaGestureAction::Start { gesture_id });
                }
            }
        }
    }
}

type EdgeSender = mpsc::UnboundedSender<(DictationHotkeyEdge, HotkeyMode, Option<FnCommit>)>;

impl Dispatch {
    fn start(
        &mut self,
        desktop: &Desktop,
        ordinary: &EdgeSender,
        toggle: bool,
        commit: Option<FnCommit>,
    ) {
        if self.started {
            return;
        }
        self.started = true;
        let mode = self.stroke.binding.mode;
        match &self.stroke.origin {
            Origin::Ordinary => self.emit(
                ordinary,
                DictationHotkeyEdge::Pressed {
                    press_id: self.stroke.id,
                    at: self.stroke.at,
                },
                commit,
            ),
            Origin::Ask(target) => {
                let toggle = toggle && mode != HotkeyMode::Hold;

                desktop
                    .voice
                    .manual(target.clone(), self.stroke.id, toggle, commit);
            }
        }
    }

    fn emit(&self, ordinary: &EdgeSender, edge: DictationHotkeyEdge, commit: Option<FnCommit>) {
        let _ = ordinary.send((edge, self.stroke.binding.mode, commit));
    }

    fn release(&self, desktop: &Desktop, ordinary: &EdgeSender, at: Instant) {
        match self.stroke.origin {
            Origin::Ordinary => self.emit(
                ordinary,
                DictationHotkeyEdge::Released {
                    press_id: self.stroke.id,
                    at,
                },
                None,
            ),
            Origin::Ask(_) => desktop.voice.release(
                self.stroke.id,
                at.saturating_duration_since(self.stroke.at),
                self.stroke.binding.mode == HotkeyMode::Hold,
                self.stroke.binding.mode == HotkeyMode::Auto,
            ),
        }
    }

    fn abort(&self, desktop: &Desktop) {
        if !self.started || self.stop_only {
            return;
        }
        match self.stroke.origin {
            Origin::Ordinary => {
                tauri::async_runtime::spawn(desktop.ports.ordinary_dictation_edge(
                    DictationHotkeyEdge::Combined {
                        press_id: self.stroke.id,
                        at: Instant::now(),
                    },
                    None,
                ));
            }
            Origin::Ask(_) => desktop.voice.cancel_press(self.stroke.id),
        }
    }
}

const RETURN: u16 = 36;

const SPACE: u16 = 49;

const ESCAPE: u16 = 53;

const FN_KEY: u16 = 63;

const KEYPAD_ENTER: u16 = 76;

fn native_modifier(key: u16) -> u16 {
    match key {
        55 => 1,
        54 => 2,
        59 => 4,
        62 => 8,
        58 => 16,
        61 => 32,
        56 => 64,
        60 => 128,
        63 => FN,
        _ => 0,
    }
}

fn native_trigger(trigger: HotkeyTrigger) -> Option<u16> {
    Some(match trigger {
        HotkeyTrigger::LeftCommand => 55,
        HotkeyTrigger::RightCommand => 54,
        HotkeyTrigger::LeftControl => 59,
        HotkeyTrigger::RightControl => 62,
        HotkeyTrigger::LeftOption => 58,
        HotkeyTrigger::RightOption | HotkeyTrigger::RightAlt => 61,
        HotkeyTrigger::LeftShift => 56,
        HotkeyTrigger::RightShift => 60,
        HotkeyTrigger::Fn => 63,
        HotkeyTrigger::MediaPlayPause | HotkeyTrigger::Custom => return None,
    })
}

fn native_code(code: Code) -> Option<u16> {
    match code {
        Code::Home => Some(115),
        Code::End => Some(119),
        Code::PageUp => Some(116),
        Code::PageDown => Some(121),
        _ => (0..=127).find(|key| {
            crate::side_aware_combo::macos_keycode_to_primary(i64::from(*key))
                .and_then(|primary| parse_primary(primary).ok())
                == Some(code)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmed_space_balances_repeats_and_release_after_binding_changes() {
        let mut space = SpaceLatch::default();
        assert!(space.edge(true, false, || true));
        assert!(space.edge(true, true, || unreachable!()));
        assert!(space.edge(false, false, || unreachable!()));
        assert!(!space.edge(true, false, || false));
        assert!(!space.edge(true, true, || unreachable!()));
        assert!(!space.edge(false, false, || unreachable!()));
    }

    #[test]
    fn space_held_before_the_binding_never_becomes_a_chord() {
        let mut space = SpaceLatch::default();
        assert!(!space.edge(true, false, || false));
        assert!(!space.edge(true, false, || unreachable!()));
        assert!(!space.edge(false, false, || unreachable!()));
        assert!(space.edge(true, false, || true));
    }

    #[test]
    fn only_release_can_commit_a_quick_toggle_tap() {
        assert!(quick_fn_tap(HotkeyMode::Auto, Duration::from_millis(80)));
        assert!(quick_fn_tap(HotkeyMode::Toggle, Duration::from_millis(149)));
        assert!(!quick_fn_tap(HotkeyMode::Hold, Duration::from_millis(80)));
        assert!(!quick_fn_tap(HotkeyMode::Auto, FN_GRACE));
    }

    #[test]
    fn only_the_configured_modifier_side_or_group_matches() {
        let left_ctrl = [0, 4, 0, 0];
        assert!(modifiers_match(left_ctrl, 4));
        assert!(!modifiers_match(left_ctrl, 8));
        assert!(!modifiers_match(left_ctrl, 4 | SHIFT));
        assert!(modifiers_match([0, EITHER_SIDE, 0, 0], 8));
        assert!(!modifiers_match([0, CTRL, 0, 0], 8));
        assert!(modifiers_match([0, CTRL, 0, 0], CTRL));
    }

    #[test]
    fn replacing_the_active_binding_does_not_assign_a_second_space_primary() {
        let mut shortcut = ShortcutBinding {
            primary: "F8".into(),
            modifiers: vec!["ctrl-right".into()],
        };
        let first = parse_binding(&shortcut, HotkeyMode::Hold).unwrap();
        assert!(still_matches(first, 8));
        assert!(!still_matches(first, 4));
        shortcut.modifiers = vec!["ctrl-left".into()];
        let second = parse_binding(&shortcut, HotkeyMode::Hold).unwrap();
        assert!(still_matches(second, 4));
        assert!(!still_matches(second, 8));
        shortcut.primary = "Space".into();
        assert!(matches!(
            parse_binding(&shortcut, HotkeyMode::Hold),
            Err(Availability::ConflictingSpace)
        ));
    }

    #[test]
    fn voice_qa_finish_matches_gesture_id_and_preserves_held_fn_stop_consumption() {
        let mut native = Native {
            modifiers: FN,
            voice_qa: VoiceQaState::Finalizing { gesture_id: 42 },
            fn_stop_consumed: true,
            ..Native::default()
        };

        // Stale gesture_id must not reset the active state.
        native.finish_voice_qa(Some(41));
        assert_eq!(native.voice_qa, VoiceQaState::Finalizing { gesture_id: 42 });
        assert!(native.fn_stop_consumed);

        // Matching gesture_id returns to Idle, but keeps fn_stop_consumed while Fn is still down.
        native.finish_voice_qa(Some(42));
        assert_eq!(native.voice_qa, VoiceQaState::Idle);
        assert!(native.fn_stop_consumed);

        // Once Fn is physically up, finish_voice_qa clears fn_stop_consumed too.
        native.modifiers = 0;
        native.voice_qa = VoiceQaState::Finalizing { gesture_id: 43 };
        native.finish_voice_qa(None);
        assert_eq!(native.voice_qa, VoiceQaState::Idle);
        assert!(!native.fn_stop_consumed);
    }

    #[test]
    fn voice_qa_invalidate_cancels_active_states_and_clears_latches() {
        for state in [
            VoiceQaState::RecordingAwaitRelease {
                gesture_id: 10,
                fn_down: true,
                space_down: true,
            },
            VoiceQaState::RecordingArmed { gesture_id: 11 },
            VoiceQaState::Finalizing { gesture_id: 12 },
        ] {
            let expected_id = state.gesture_id().unwrap();
            let (tx, mut rx) = mpsc::unbounded_channel();
            let mut native = Native {
                voice_qa: state,
                fn_only_down_clean: true,
                fn_stop_consumed: true,
                voice_qa_escape_captured: true,
                ..Native::default()
            };
            native.invalidate(&tx);
            assert_eq!(native.voice_qa, VoiceQaState::Idle);
            assert!(!native.fn_only_down_clean);
            assert!(!native.fn_stop_consumed);
            assert!(!native.voice_qa_escape_captured);
            assert!(matches!(
                rx.try_recv(),
                Ok(Message::VoiceQa(VoiceQaGestureAction::Cancel { gesture_id }))
                    if gesture_id == expected_id
            ));
            assert!(rx.try_recv().is_err());
        }

        // Invalidate from Idle emits no Cancel.
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut idle = Native {
            fn_only_down_clean: true,
            ..Native::default()
        };
        idle.invalidate(&tx);
        assert!(!idle.fn_only_down_clean);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn abort_for_companion_clears_fn_only_down_clean() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut native = Native {
            fn_only_down_clean: true,
            ..Native::default()
        };
        native.abort_for_companion(&tx);
        assert!(!native.fn_only_down_clean);
    }
}
