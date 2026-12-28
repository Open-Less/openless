use std::sync::atomic::{AtomicU64, Ordering};

pub const RETURN_KEYCODE: u16 = 36;
pub const SPACE_KEYCODE: u16 = 49;
pub const ESCAPE_KEYCODE: u16 = 53;
pub const FN_KEYCODE: u16 = 63;
pub const KEYPAD_ENTER_KEYCODE: u16 = 76;

static NEXT_GESTURE_ID: AtomicU64 = AtomicU64::new(1);

fn next_gesture_id() -> u64 {
    NEXT_GESTURE_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceQaHotkeyAction {
    Start { gesture_id: u64 },
    StopAndSubmit { gesture_id: u64 },
    Cancel { gesture_id: u64 },
    Dismiss { gesture_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceQaEventDisposition {
    Pass,
    Consume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceQaHotkeyOutcome {
    pub disposition: VoiceQaEventDisposition,
    pub action: Option<VoiceQaHotkeyAction>,
    pub suppress_dictation: bool,
    pub abort_fn_dictation: bool,
}

impl VoiceQaHotkeyOutcome {
    const PASS: Self = Self {
        disposition: VoiceQaEventDisposition::Pass,
        action: None,
        suppress_dictation: false,
        abort_fn_dictation: false,
    };

    const CONSUME: Self = Self {
        disposition: VoiceQaEventDisposition::Consume,
        action: None,
        suppress_dictation: true,
        abort_fn_dictation: false,
    };

    const SUPPRESS_PASS: Self = Self {
        disposition: VoiceQaEventDisposition::Pass,
        action: None,
        suppress_dictation: true,
        abort_fn_dictation: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceQaState {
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
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub fn is_capturing_or_finalizing(self) -> bool {
        matches!(
            self,
            Self::RecordingAwaitRelease { .. }
                | Self::RecordingArmed { .. }
                | Self::Finalizing { .. }
        )
    }

    pub fn gesture_id(self) -> Option<u64> {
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
pub struct VoiceQaHotkeyMachine {
    state: VoiceQaState,
    fn_down: bool,
    fn_only_down_clean: bool,
    fn_started_while_ordinary_active: bool,
    fn_stop_consumed: bool,
    fn_dismiss_armed: bool,
    space_captured: bool,
    enter_stop_consumed: Option<u16>,
    escape_captured: bool,
}

impl VoiceQaHotkeyMachine {
    pub fn state(&self) -> VoiceQaState {
        self.state
    }

    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    pub fn invalidate(&mut self) -> Option<VoiceQaHotkeyAction> {
        let action = self.state.gesture_id().map(|gesture_id| {
            if matches!(self.state, VoiceQaState::WindowOpen { .. }) {
                VoiceQaHotkeyAction::Dismiss { gesture_id }
            } else {
                VoiceQaHotkeyAction::Cancel { gesture_id }
            }
        });
        self.state = VoiceQaState::Idle;
        self.fn_down = false;
        self.fn_only_down_clean = false;
        self.fn_started_while_ordinary_active = false;
        self.fn_stop_consumed = false;
        self.fn_dismiss_armed = false;
        self.space_captured = false;
        self.enter_stop_consumed = None;
        self.escape_captured = false;
        action
    }

    /// Transitions a recording gesture to `Finalizing` when stopped via the native
    /// capsule Confirm button, keeping state aligned with keyboard `Fn`/`Enter` stops.
    pub fn mark_finalizing(&mut self, gesture_id: u64) {
        match self.state {
            VoiceQaState::RecordingAwaitRelease {
                gesture_id: current,
                ..
            }
            | VoiceQaState::RecordingArmed {
                gesture_id: current,
            } if current == gesture_id => {
                self.state = VoiceQaState::Finalizing { gesture_id };
                self.enter_stop_consumed = None;
            }
            _ => {}
        }
    }

    /// Marks the Ask window open for an active `gesture_id`. Never revives `Idle`
    /// so invalidated or stale gestures cannot re-arm the hotkey state machine.
    pub fn mark_window_open(&mut self, gesture_id: u64) {
        match self.state {
            VoiceQaState::RecordingAwaitRelease {
                gesture_id: current,
                ..
            }
            | VoiceQaState::RecordingArmed {
                gesture_id: current,
            }
            | VoiceQaState::Finalizing {
                gesture_id: current,
            }
            | VoiceQaState::WindowOpen {
                gesture_id: current,
            } if current == gesture_id => {
                self.state = VoiceQaState::WindowOpen { gesture_id };
            }
            _ => {}
        }
    }

    pub fn finish(&mut self, gesture_id: Option<u64>) {
        let matches = match gesture_id {
            None => true,
            Some(id) => self.state.gesture_id() == Some(id),
        };
        if matches {
            self.state = VoiceQaState::Idle;
            if !self.fn_down {
                self.fn_stop_consumed = false;
                self.fn_dismiss_armed = false;
            }
            self.enter_stop_consumed = None;
        }
    }

    pub fn on_fn_edge(
        &mut self,
        down: bool,
        other_modifiers: bool,
        disabled: bool,
        ordinary_dictation_active: bool,
    ) -> VoiceQaHotkeyOutcome {
        self.fn_down = down;
        if disabled {
            self.fn_only_down_clean = false;
            self.fn_dismiss_armed = false;
            self.fn_stop_consumed = false;
            return VoiceQaHotkeyOutcome::PASS;
        }
        match self.state {
            VoiceQaState::RecordingAwaitRelease {
                gesture_id,
                space_down,
                ..
            } => {
                self.fn_only_down_clean = false;
                if down {
                    self.state = VoiceQaState::RecordingAwaitRelease {
                        gesture_id,
                        fn_down: true,
                        space_down,
                    };
                } else if !space_down {
                    self.state = VoiceQaState::RecordingArmed { gesture_id };
                } else {
                    self.state = VoiceQaState::RecordingAwaitRelease {
                        gesture_id,
                        fn_down: false,
                        space_down,
                    };
                }
                VoiceQaHotkeyOutcome::SUPPRESS_PASS
            }
            VoiceQaState::RecordingArmed { gesture_id } => {
                self.fn_only_down_clean = false;
                if down && !other_modifiers {
                    self.state = VoiceQaState::Finalizing { gesture_id };
                    self.fn_stop_consumed = true;
                    return VoiceQaHotkeyOutcome {
                        disposition: VoiceQaEventDisposition::Pass,
                        action: Some(VoiceQaHotkeyAction::StopAndSubmit { gesture_id }),
                        suppress_dictation: true,
                        abort_fn_dictation: false,
                    };
                } else if !down {
                    self.fn_stop_consumed = false;
                }
                VoiceQaHotkeyOutcome::SUPPRESS_PASS
            }
            VoiceQaState::Finalizing { .. } => {
                self.fn_only_down_clean = false;
                self.fn_stop_consumed = down;
                VoiceQaHotkeyOutcome::SUPPRESS_PASS
            }
            VoiceQaState::WindowOpen { gesture_id } => {
                self.fn_only_down_clean = false;
                if down && !other_modifiers {
                    self.state = VoiceQaState::Idle;
                    self.fn_stop_consumed = true;
                    self.fn_dismiss_armed = true;
                    self.fn_started_while_ordinary_active = ordinary_dictation_active;
                    return VoiceQaHotkeyOutcome {
                        disposition: VoiceQaEventDisposition::Pass,
                        action: Some(VoiceQaHotkeyAction::Dismiss { gesture_id }),
                        suppress_dictation: true,
                        abort_fn_dictation: false,
                    };
                } else if !down {
                    self.fn_stop_consumed = false;
                    self.fn_dismiss_armed = false;
                }
                VoiceQaHotkeyOutcome::SUPPRESS_PASS
            }
            VoiceQaState::Idle => {
                if !down {
                    self.fn_only_down_clean = false;
                    self.fn_dismiss_armed = false;
                    self.fn_started_while_ordinary_active = false;
                    if std::mem::take(&mut self.fn_stop_consumed) {
                        return VoiceQaHotkeyOutcome::SUPPRESS_PASS;
                    }
                    VoiceQaHotkeyOutcome::PASS
                } else {
                    self.fn_stop_consumed = false;
                    self.fn_dismiss_armed = false;
                    self.fn_only_down_clean = !other_modifiers;
                    self.fn_started_while_ordinary_active = ordinary_dictation_active;
                    VoiceQaHotkeyOutcome::PASS
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_key_edge(
        &mut self,
        keycode: u16,
        down: bool,
        repeat: bool,
        fn_held: bool,
        other_modifiers: bool,
        disabled: bool,
        secure_input: bool,
        ordinary_dictation_active: bool,
    ) -> VoiceQaHotkeyOutcome {
        if disabled {
            self.fn_only_down_clean = false;
            self.fn_dismiss_armed = false;
            return VoiceQaHotkeyOutcome::PASS;
        }
        if down && keycode != FN_KEYCODE && keycode != SPACE_KEYCODE {
            self.fn_only_down_clean = false;
            self.fn_dismiss_armed = false;
        }

        if keycode == ESCAPE_KEYCODE {
            if !down && std::mem::take(&mut self.escape_captured) {
                return VoiceQaHotkeyOutcome::CONSUME;
            }
            if down && self.escape_captured {
                return VoiceQaHotkeyOutcome::CONSUME;
            }
            if down && !repeat && self.state.is_capturing_or_finalizing() {
                if let Some(gesture_id) = self.state.gesture_id() {
                    self.state = VoiceQaState::Idle;
                    self.escape_captured = true;
                    self.fn_stop_consumed = self.fn_down || fn_held;
                    self.enter_stop_consumed = None;
                    return VoiceQaHotkeyOutcome {
                        disposition: VoiceQaEventDisposition::Consume,
                        action: Some(VoiceQaHotkeyAction::Cancel { gesture_id }),
                        suppress_dictation: true,
                        abort_fn_dictation: false,
                    };
                }
            }
            return VoiceQaHotkeyOutcome::PASS;
        }

        if keycode == RETURN_KEYCODE || keycode == KEYPAD_ENTER_KEYCODE {
            if !down && self.enter_stop_consumed == Some(keycode) {
                self.enter_stop_consumed = None;
                return VoiceQaHotkeyOutcome::CONSUME;
            }
            if down && repeat && self.enter_stop_consumed == Some(keycode) {
                return VoiceQaHotkeyOutcome::CONSUME;
            }
            if down && !repeat && !fn_held && !other_modifiers {
                if let VoiceQaState::RecordingArmed { gesture_id } = self.state {
                    self.state = VoiceQaState::Finalizing { gesture_id };
                    self.enter_stop_consumed = Some(keycode);
                    return VoiceQaHotkeyOutcome {
                        disposition: VoiceQaEventDisposition::Consume,
                        action: Some(VoiceQaHotkeyAction::StopAndSubmit { gesture_id }),
                        suppress_dictation: true,
                        abort_fn_dictation: false,
                    };
                }
            }
            return VoiceQaHotkeyOutcome::PASS;
        }

        if keycode == SPACE_KEYCODE {
            if !down {
                let was_captured = std::mem::take(&mut self.space_captured);
                if let VoiceQaState::RecordingAwaitRelease {
                    gesture_id,
                    fn_down,
                    ..
                } = self.state
                {
                    self.state = if !fn_down {
                        VoiceQaState::RecordingArmed { gesture_id }
                    } else {
                        VoiceQaState::RecordingAwaitRelease {
                            gesture_id,
                            fn_down,
                            space_down: false,
                        }
                    };
                }
                return if was_captured {
                    VoiceQaHotkeyOutcome::CONSUME
                } else {
                    VoiceQaHotkeyOutcome::PASS
                };
            }
            if repeat && self.space_captured {
                return VoiceQaHotkeyOutcome::CONSUME;
            }
            if self.state.is_active() {
                return VoiceQaHotkeyOutcome::PASS;
            }
            if !repeat
                && !secure_input
                && fn_held
                && !other_modifiers
                && !ordinary_dictation_active
                && !self.fn_started_while_ordinary_active
                && (self.fn_only_down_clean || self.fn_dismiss_armed)
            {
                let gesture_id = next_gesture_id();
                self.fn_only_down_clean = false;
                self.fn_dismiss_armed = false;
                self.fn_stop_consumed = false;
                self.space_captured = true;
                self.fn_down = true;
                self.state = VoiceQaState::RecordingAwaitRelease {
                    gesture_id,
                    fn_down: true,
                    space_down: true,
                };
                return VoiceQaHotkeyOutcome {
                    disposition: VoiceQaEventDisposition::Consume,
                    action: Some(VoiceQaHotkeyAction::Start { gesture_id }),
                    suppress_dictation: true,
                    abort_fn_dictation: true,
                };
            }
        }

        VoiceQaHotkeyOutcome::PASS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fn_space_toggle_lifecycle_start_stop_and_dismiss() {
        let mut m = VoiceQaHotkeyMachine::default();

        // Fn down (clean, idle) passes through for normal dictation arbitration
        let fn_down = m.on_fn_edge(true, false, false, false);
        assert_eq!(fn_down, VoiceQaHotkeyOutcome::PASS);

        // Space down upgrades Fn hold into Voice Q&A, consuming Space & aborting Fn dictation
        let space_down = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        assert_eq!(space_down.disposition, VoiceQaEventDisposition::Consume);
        assert!(space_down.abort_fn_dictation);
        let gesture_id = match space_down.action {
            Some(VoiceQaHotkeyAction::Start { gesture_id }) => gesture_id,
            other => panic!("expected Start, got {other:?}"),
        };

        // Releasing Space then Fn arms toggle recording without triggering dictation
        let space_up = m.on_key_edge(SPACE_KEYCODE, false, false, true, false, false, false, false);
        assert_eq!(space_up.disposition, VoiceQaEventDisposition::Consume);
        let fn_up = m.on_fn_edge(false, false, false, false);
        assert!(fn_up.suppress_dictation);
        assert_eq!(m.state(), VoiceQaState::RecordingArmed { gesture_id });

        // Pressing Fn again stops & submits
        let stop_fn = m.on_fn_edge(true, false, false, false);
        assert_eq!(
            stop_fn.action,
            Some(VoiceQaHotkeyAction::StopAndSubmit { gesture_id })
        );
        assert!(stop_fn.suppress_dictation);
        assert_eq!(m.state(), VoiceQaState::Finalizing { gesture_id });
        assert!(m.on_fn_edge(false, false, false, false).suppress_dictation);

        // Window opens -> next Fn press dismisses without triggering dictation
        m.mark_window_open(gesture_id);
        assert_eq!(m.state(), VoiceQaState::WindowOpen { gesture_id });
        let dismiss = m.on_fn_edge(true, false, false, false);
        assert_eq!(dismiss.action, Some(VoiceQaHotkeyAction::Dismiss { gesture_id }));
        assert!(dismiss.suppress_dictation);
        assert_eq!(m.state(), VoiceQaState::Idle);
        assert!(m.on_fn_edge(false, false, false, false).suppress_dictation);

        // Next clean Fn tap passes through to ordinary dictation untouched
        assert_eq!(m.on_fn_edge(true, false, false, false), VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m.on_fn_edge(false, false, false, false), VoiceQaHotkeyOutcome::PASS);
    }

    #[test]
    fn enter_stops_and_consumes_key_pair_and_escape_cancels() {
        let mut m = VoiceQaHotkeyMachine::default();
        m.on_fn_edge(true, false, false, false);
        let start = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        let gid = match start.action {
            Some(VoiceQaHotkeyAction::Start { gesture_id }) => gesture_id,
            _ => panic!("expected Start"),
        };
        m.on_fn_edge(false, false, false, false);
        m.on_key_edge(SPACE_KEYCODE, false, false, false, false, false, false, false);
        assert_eq!(m.state(), VoiceQaState::RecordingArmed { gesture_id: gid });

        // Enter stops and consumes both down and up
        let enter_down =
            m.on_key_edge(RETURN_KEYCODE, true, false, false, false, false, false, false);
        assert_eq!(enter_down.disposition, VoiceQaEventDisposition::Consume);
        assert_eq!(
            enter_down.action,
            Some(VoiceQaHotkeyAction::StopAndSubmit { gesture_id: gid })
        );
        let enter_up =
            m.on_key_edge(RETURN_KEYCODE, false, false, false, false, false, false, false);
        assert_eq!(enter_up.disposition, VoiceQaEventDisposition::Consume);

        // Escape cancels while finalizing and consumes down + up
        let esc_down =
            m.on_key_edge(ESCAPE_KEYCODE, true, false, false, false, false, false, false);
        assert_eq!(esc_down.disposition, VoiceQaEventDisposition::Consume);
        assert_eq!(
            esc_down.action,
            Some(VoiceQaHotkeyAction::Cancel { gesture_id: gid })
        );
        assert_eq!(m.state(), VoiceQaState::Idle);
        let esc_up =
            m.on_key_edge(ESCAPE_KEYCODE, false, false, false, false, false, false, false);
        assert_eq!(esc_up.disposition, VoiceQaEventDisposition::Consume);
    }

    #[test]
    fn capsule_confirm_stop_transitions_to_finalizing_and_window_open() {
        let mut m = VoiceQaHotkeyMachine::default();
        m.on_fn_edge(true, false, false, false);
        let start = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        let gid = match start.action {
            Some(VoiceQaHotkeyAction::Start { gesture_id }) => gesture_id,
            _ => panic!("expected Start"),
        };
        m.on_key_edge(SPACE_KEYCODE, false, false, true, false, false, false, false);
        m.on_fn_edge(false, false, false, false);
        assert_eq!(m.state(), VoiceQaState::RecordingArmed { gesture_id: gid });

        // Capsule Confirm transitions directly into Finalizing, then WindowOpen
        m.mark_finalizing(gid);
        assert_eq!(m.state(), VoiceQaState::Finalizing { gesture_id: gid });
        m.mark_window_open(gid);
        assert_eq!(m.state(), VoiceQaState::WindowOpen { gesture_id: gid });

        // Next Fn press dismisses rather than sending a duplicate stop
        let dismiss = m.on_fn_edge(true, false, false, false);
        assert_eq!(
            dismiss.action,
            Some(VoiceQaHotkeyAction::Dismiss { gesture_id: gid })
        );
    }

    #[test]
    fn dismiss_then_immediate_space_starts_fresh_gesture_without_releasing_fn() {
        let mut m = VoiceQaHotkeyMachine::default();
        m.on_fn_edge(true, false, false, false);
        let start = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        let gid = match start.action {
            Some(VoiceQaHotkeyAction::Start { gesture_id }) => gesture_id,
            other => panic!("expected Start, got {other:?}"),
        };
        m.on_key_edge(SPACE_KEYCODE, false, false, true, false, false, false, false);
        m.on_fn_edge(false, false, false, false);
        m.mark_window_open(gid);
        let dismiss = m.on_fn_edge(true, false, false, false);
        assert_eq!(
            dismiss.action,
            Some(VoiceQaHotkeyAction::Dismiss { gesture_id: gid })
        );
        let next = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        assert_eq!(next.disposition, VoiceQaEventDisposition::Consume);
        match next.action {
            Some(VoiceQaHotkeyAction::Start { gesture_id }) => assert_ne!(gesture_id, gid),
            other => panic!("expected Start for follow-up gesture, got {other:?}"),
        }
    }

    #[test]
    fn protects_running_ordinary_dictation_and_secure_input() {
        // Active ordinary dictation protects Fn+Space
        let mut m = VoiceQaHotkeyMachine::default();
        m.on_fn_edge(true, false, false, true);
        let space = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, true);
        assert_eq!(space, VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m.state(), VoiceQaState::Idle);

        // Secure input blocks Fn+Space
        let mut m2 = VoiceQaHotkeyMachine::default();
        m2.on_fn_edge(true, false, false, false);
        let space2 = m2.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, true, false);
        assert_eq!(space2, VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m2.state(), VoiceQaState::Idle);
    }

    #[test]
    fn fn_hold_ordinary_dictation_past_grace_is_not_hijacked_by_space() {
        let mut m = VoiceQaHotkeyMachine::default();
        assert_eq!(m.on_fn_edge(true, false, false, false), VoiceQaHotkeyOutcome::PASS);
        let space = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, true);
        assert_eq!(space, VoiceQaHotkeyOutcome::PASS);
        assert!(!space.abort_fn_dictation);
        assert_eq!(m.state(), VoiceQaState::Idle);
    }

    #[test]
    fn disabled_mode_passes_fn_and_keys_without_suppressing_and_stale_window_open_does_not_revive() {
        let mut m = VoiceQaHotkeyMachine::default();
        m.mark_window_open(42);
        assert_eq!(m.state(), VoiceQaState::Idle);

        m.on_fn_edge(true, false, false, false);
        let start = m.on_key_edge(SPACE_KEYCODE, true, false, true, false, false, false, false);
        let Some(VoiceQaHotkeyAction::Start { gesture_id: gid }) = start.action else {
            panic!("expected Start, got {:?}", start.action);
        };
        m.on_key_edge(SPACE_KEYCODE, false, false, true, false, false, false, false);
        m.on_fn_edge(false, false, false, false);
        assert_eq!(m.state(), VoiceQaState::RecordingArmed { gesture_id: gid });

        assert_eq!(m.on_fn_edge(true, false, true, false), VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m.on_fn_edge(false, false, true, false), VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m.on_key_edge(ESCAPE_KEYCODE, true, false, false, false, true, false, false), VoiceQaHotkeyOutcome::PASS);

        assert_eq!(m.invalidate(), Some(VoiceQaHotkeyAction::Cancel { gesture_id: gid }));
        assert_eq!(m.state(), VoiceQaState::Idle);
        m.mark_window_open(gid);
        assert_eq!(m.state(), VoiceQaState::Idle);
        assert_eq!(m.on_fn_edge(true, false, true, false), VoiceQaHotkeyOutcome::PASS);
        assert_eq!(m.on_fn_edge(false, false, true, false), VoiceQaHotkeyOutcome::PASS);
    }
}
