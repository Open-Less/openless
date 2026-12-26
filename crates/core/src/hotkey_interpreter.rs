use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::api::{DictationHotkeyDispatchOptions, DictationHotkeyEdge};
use crate::shared_types::{HotkeyMode, HotkeyTrigger};
use crate::types::{DictationPhase, DictationStateSnapshot, SessionId};

/// Threshold separating Toggle tap from Hold-to-talk in Auto mode.
const AUTO_HOLD_THRESHOLD: Duration = Duration::from_millis(350);
/// Debounce window suppressing switch bounce and accidental bursts.
const HOTKEY_DEBOUNCE: Duration = Duration::from_millis(250);
/// Cooldown window after a completed session before accepting a new press.
const TERMINAL_COOLDOWN: Duration = Duration::from_millis(450);
/// Grace delay for modifier-only triggers to detect companion keys.
const MODIFIER_ARBITRATION_GRACE: Duration = Duration::from_millis(150);
/// Maximum queued early `Combined` generation IDs.
const MAX_PENDING_COMBINED: usize = 64;
/// Hold-mode key-up may overtake its Pressed task after the native bridge yields.
const MAX_PENDING_RELEASED: usize = 64;

/// macOS emits Fn Auto/Toggle edges only after native release arbitration.
pub(crate) fn modifier_arbitration_required(
    trigger: Option<HotkeyTrigger>,
    mode: HotkeyMode,
    profile: &crate::HotkeyPlatformProfile,
) -> bool {
    trigger.is_some()
        && !(profile.fn_auto_toggle_uses_native_release_arbitration
            && trigger == Some(HotkeyTrigger::Fn)
            && matches!(mode, HotkeyMode::Auto | HotkeyMode::Toggle))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyIntent {
    Noop,
    WaitForModifierGrace { press_id: u64 },
    Start { press_id: u64 },
    Stop,
    Cancel { press_id: u64 },
}

#[derive(Debug)]
struct Press {
    /// Stable id allocated by the host once per physical down/up cycle.
    id: u64,
    /// Native monotonic timestamp used for Auto mode duration classification.
    at: Instant,
    /// Key-up belongs to the gesture admitted on key-down, even after a settings change.
    mode: HotkeyMode,
    // A standalone modifier is ambiguous until release. Keep both the session
    // and the host options from key-down, not the current foreground target.
    tap: Option<(Option<SessionId>, DictationHotkeyDispatchOptions)>,
}

/// A key may be arming its microphone before it owns a Core session.
/// Only a successful reservation grants authority to stop or cancel a session.
#[derive(Debug, Clone, Copy)]
struct Activation {
    press_id: u64,
    mode: HotkeyMode,
    at: Instant,
    session: Option<SessionId>,
}

/// Core-owned state machine for the main dictation hotkey.
#[derive(Debug, Default)]
pub(crate) struct HotkeyInterpreter {
    /// Pending modifier arbitration is independent of an active recording.
    held: Option<Press>,
    activation: Option<Activation>,
    /// Early `Combined` event IDs queued before their `Pressed` task ran.
    pending_combined: VecDeque<u64>,
    /// Hold-mode release can arrive before the spawned Pressed task runs.
    pending_released: VecDeque<u64>,
    /// Last accepted edge that consumed the debounce window.
    last_dispatch: Option<(u64, Instant)>,
    /// Terminal cooldown deadline.
    cooldown_until: Option<Instant>,
}

impl HotkeyInterpreter {
    pub(crate) const MODIFIER_ARBITRATION_GRACE: Duration = MODIFIER_ARBITRATION_GRACE;

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn reconfigured(&mut self) {
        // Drop pending taps and grace periods. A physical key that already
        // owns a recording must still be able to finish it.
        self.activation = self.activation.filter(|a| a.session.is_some());
        self.held = None;
        self.last_dispatch = None;
        self.cooldown_until = None;
        // Keep early releases and interruptions. A queued press can still be
        // admitted after a change to an unrelated action such as Open App.
    }

    pub(crate) fn owns_edge(&self, edge: DictationHotkeyEdge) -> bool {
        match edge {
            DictationHotkeyEdge::Pressed { .. } => false,
            DictationHotkeyEdge::Released { press_id, .. }
            | DictationHotkeyEdge::Combined { press_id, .. } => {
                self.owns(press_id) || self.held.as_ref().is_some_and(|p| p.id == press_id)
            }
        }
    }

    fn owns(&self, press_id: u64) -> bool {
        self.activation.is_some_and(|a| a.press_id == press_id)
    }

    fn arm(&mut self, press: Press) {
        self.activation = Some(Activation {
            press_id: press.id,
            mode: press.mode,
            at: press.at,
            session: None,
        });
    }

    pub(crate) fn bind(&mut self, press_id: u64, session: SessionId) {
        // A committed Toggle/DoubleClick no longer depends on the physical
        // key. Losing key-up (layout switch, retired listener) must not cancel
        // that recording. An unconfirmed modifier tap has no reservation yet.
        let owner = self.activation.as_mut().expect("reserved hotkey");
        debug_assert_eq!(owner.press_id, press_id);
        match owner.mode {
            HotkeyMode::Hold | HotkeyMode::Auto => owner.session = Some(session),
            HotkeyMode::Toggle | HotkeyMode::DoubleClick => self.activation = None,
        }
    }

    pub(crate) fn interpret(
        &mut self,
        edge: DictationHotkeyEdge,
        mode: HotkeyMode,
        snapshot: &DictationStateSnapshot,
        modifier_only: bool,
        options: &mut DictationHotkeyDispatchOptions,
    ) -> HotkeyIntent {
        let phase = snapshot.phase;
        let owns_session = self
            .activation
            .is_some_and(|a| a.session.is_some() && a.session == snapshot.session_id);
        match edge {
            DictationHotkeyEdge::Pressed { press_id, at } => {
                let intent = self.press(press_id, at, mode, phase, modifier_only);
                if modifier_only
                    && mode == HotkeyMode::Toggle
                    && matches!(
                        intent,
                        HotkeyIntent::WaitForModifierGrace { .. } | HotkeyIntent::Stop
                    )
                {
                    // A time threshold cannot distinguish a long Ctrl+V from a
                    // tap. Defer both starting and stopping until a clean up.
                    self.held.as_mut().expect("accepted modifier press").tap =
                        Some((snapshot.session_id, std::mem::take(options)));
                    return HotkeyIntent::Noop;
                }
                intent
            }
            DictationHotkeyEdge::Released { press_id, at } => {
                if let Some(mut press) = self.held.take_if(|p| p.id == press_id && p.tap.is_some())
                {
                    let (target, frozen) = press.tap.take().expect("deferred tap");
                    if mode != HotkeyMode::Toggle || target != snapshot.session_id {
                        return HotkeyIntent::Noop;
                    }
                    *options = frozen;
                    match (target, phase) {
                        (None, DictationPhase::Idle) => {
                            self.arm(press);
                            HotkeyIntent::Start { press_id }
                        }
                        (Some(_), DictationPhase::Starting | DictationPhase::Recording) => {
                            HotkeyIntent::Stop
                        }
                        _ => HotkeyIntent::Noop,
                    }
                } else {
                    // An early key-up may only revoke the unbound press. A
                    // concurrent start by CLI or voice activation is unrelated.
                    let owned_phase = if owns_session {
                        phase
                    } else {
                        DictationPhase::Idle
                    };
                    self.release(press_id, at, mode, owned_phase)
                }
            }
            DictationHotkeyEdge::Combined { press_id, .. } => {
                let intent = self.combined(press_id);
                if owns_session {
                    intent
                } else {
                    HotkeyIntent::Noop
                }
            }
        }
    }

    fn press(
        &mut self,
        press_id: u64,
        at: Instant,
        mode: HotkeyMode,
        phase: DictationPhase,
        modifier_only: bool,
    ) -> HotkeyIntent {
        if press_id == 0
            || self.owns(press_id)
            || self.held.as_ref().is_some_and(|press| press.id == press_id)
        {
            return HotkeyIntent::Noop;
        }
        let interrupted = self.take_combined(press_id);
        if self.take_released(press_id) || interrupted {
            return HotkeyIntent::Noop;
        }
        if self
            .last_dispatch
            .is_some_and(|(_, last)| at.saturating_duration_since(last) < HOTKEY_DEBOUNCE)
        {
            return HotkeyIntent::Noop;
        }
        let intent = match (mode, phase) {
            (_, DictationPhase::Idle)
                if self.cooldown_until.is_some_and(|deadline| at < deadline) =>
            {
                HotkeyIntent::Noop
            }
            (HotkeyMode::Hold, DictationPhase::Idle)
            | (HotkeyMode::Auto, DictationPhase::Idle)
            | (HotkeyMode::Toggle | HotkeyMode::DoubleClick, DictationPhase::Idle) => {
                HotkeyIntent::Start { press_id }
            }
            (
                HotkeyMode::Auto | HotkeyMode::Toggle | HotkeyMode::DoubleClick,
                DictationPhase::Starting | DictationPhase::Recording,
            ) => HotkeyIntent::Stop,
            _ => HotkeyIntent::Noop,
        };
        if intent == HotkeyIntent::Noop {
            return intent;
        }
        self.last_dispatch = Some((press_id, at));
        let press = Press {
            id: press_id,
            at,
            mode,
            tap: None,
        };
        if modifier_only {
            self.held = Some(press);
            if matches!(intent, HotkeyIntent::Start { .. }) {
                return HotkeyIntent::WaitForModifierGrace { press_id };
            }
        } else if matches!(intent, HotkeyIntent::Start { .. }) {
            self.arm(press);
        }
        intent
    }

    pub(crate) fn after_modifier_grace(
        &mut self,
        press_id: u64,
        phase: DictationPhase,
    ) -> HotkeyIntent {
        let Some(press) = self.held.take_if(|key| key.id == press_id) else {
            return HotkeyIntent::Noop;
        };
        if phase != DictationPhase::Idle || self.take_combined(press_id) {
            return HotkeyIntent::Noop;
        }
        self.arm(press);
        HotkeyIntent::Start { press_id }
    }

    fn release(
        &mut self,
        press_id: u64,
        at: Instant,
        mode: HotkeyMode,
        phase: DictationPhase,
    ) -> HotkeyIntent {
        if self.held.take_if(|press| press.id == press_id).is_some() {
            return HotkeyIntent::Noop;
        }
        let Some(owner) = self.activation.filter(|a| a.press_id == press_id) else {
            if mode == HotkeyMode::Hold {
                self.remember_released(press_id);
            }
            return HotkeyIntent::Noop;
        };
        if !matches!(phase, DictationPhase::Starting | DictationPhase::Recording) {
            if owner.mode == HotkeyMode::Hold {
                self.activation = None;
            }
            return HotkeyIntent::Noop;
        }
        self.activation = None;
        match owner.mode {
            HotkeyMode::Hold => HotkeyIntent::Stop,
            HotkeyMode::Auto if at.saturating_duration_since(owner.at) >= AUTO_HOLD_THRESHOLD => {
                HotkeyIntent::Stop
            }
            _ => HotkeyIntent::Noop,
        }
    }

    fn combined(&mut self, press_id: u64) -> HotkeyIntent {
        if press_id == 0 {
            return HotkeyIntent::Noop;
        }
        if !self.pending_combined.contains(&press_id) {
            self.pending_combined.push_back(press_id);
            if self.pending_combined.len() > MAX_PENDING_COMBINED {
                self.pending_combined.pop_front();
            }
        }
        self.clear_press(press_id);
        // The interrupt is the sole cancellation owner. A racing release
        // can no longer turn it into a submit, even during async cleanup.
        if self
            .activation
            .take_if(|a| a.press_id == press_id)
            .is_some()
        {
            HotkeyIntent::Cancel { press_id }
        } else {
            HotkeyIntent::Noop
        }
    }

    pub(crate) fn start_is_current(&self, press_id: u64) -> bool {
        self.owns(press_id)
            && !self.pending_combined.contains(&press_id)
            && !self.pending_released.contains(&press_id)
    }

    /// Clear held/session state on capture handoff without applying terminal cooldown.
    pub(crate) fn submitted(&mut self) {
        self.held = None;
        self.activation = None;
        self.last_dispatch = None;
        self.cooldown_until = None;
    }

    pub(crate) fn terminal(&mut self, at: Instant) {
        self.held = None;
        self.activation = None;
        self.cooldown_until = Some(at + TERMINAL_COOLDOWN);
    }

    pub(crate) fn combo_cancelled(&mut self, press_id: u64) {
        self.take_combined(press_id);
        self.clear_press(press_id);
        if self.owns(press_id) {
            self.activation = None;
            self.cooldown_until = None;
        }
    }

    fn clear_press(&mut self, press_id: u64) {
        if self.held.as_ref().is_some_and(|press| press.id == press_id) {
            self.held = None;
        }
        if self
            .last_dispatch
            .is_some_and(|(last_press_id, _)| last_press_id == press_id)
        {
            self.last_dispatch = None;
        }
    }

    fn remember_released(&mut self, press_id: u64) {
        if press_id == 0 || self.pending_released.contains(&press_id) {
            return;
        }
        self.pending_released.push_back(press_id);
        if self.pending_released.len() > MAX_PENDING_RELEASED {
            self.pending_released.pop_front();
        }
    }

    fn take_released(&mut self, press_id: u64) -> bool {
        self.pending_released
            .iter()
            .position(|pending| *pending == press_id)
            .and_then(|index| self.pending_released.remove(index))
            .is_some()
    }

    fn take_combined(&mut self, press_id: u64) -> bool {
        self.pending_combined
            .iter()
            .position(|pending| *pending == press_id)
            .and_then(|index| self.pending_combined.remove(index))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_profiles::HostProfileFactories as _;

    #[test]
    fn modifier_toggle_waits_for_a_clean_release_and_keeps_the_pressed_options() {
        use DictationHotkeyEdge::*;
        let mut keys = HotkeyInterpreter::default();
        let mut state = DictationStateSnapshot::default();
        let start = Instant::now();
        let down = |press_id| Pressed {
            press_id,
            at: start + Duration::from_secs(press_id * 3),
        };
        let chord = |press_id| Combined {
            press_id,
            at: start + Duration::from_secs(press_id * 3 + 1),
        };
        let up = |press_id| Released {
            press_id,
            at: start + Duration::from_secs(press_id * 3 + 2),
        };
        let mut options = DictationHotkeyDispatchOptions::default();
        let mut apply =
            |edge, state: &DictationStateSnapshot, options: &mut DictationHotkeyDispatchOptions| {
                keys.interpret(edge, HotkeyMode::Toggle, state, true, options)
            };
        for edge in [down(1), chord(1), up(1)] {
            assert_eq!(apply(edge, &state, &mut options), HotkeyIntent::Noop);
        }
        options.start.translation_requested = true;
        assert_eq!(apply(down(2), &state, &mut options), HotkeyIntent::Noop);
        options = DictationHotkeyDispatchOptions::default();
        assert_eq!(
            apply(up(2), &state, &mut options),
            HotkeyIntent::Start { press_id: 2 }
        );
        assert!(options.start.translation_requested);
        state.session_id = Some(SessionId::new());
        state.phase = DictationPhase::Recording;
        for edge in [down(3), chord(3), up(3), down(4)] {
            assert_eq!(apply(edge, &state, &mut options), HotkeyIntent::Noop);
        }
        // A different session began under the same physically held modifier.
        state.session_id = Some(SessionId::new());
        assert_eq!(apply(up(4), &state, &mut options), HotkeyIntent::Noop);
        options.stop.raw_requested = Some(true);
        assert_eq!(apply(down(5), &state, &mut options), HotkeyIntent::Noop);
        options = DictationHotkeyDispatchOptions::default();
        assert_eq!(apply(up(5), &state, &mut options), HotkeyIntent::Stop);
        assert_eq!(options.stop.raw_requested, Some(true));
    }

    #[test]
    fn hold_release_while_idle_cancels_only_unreserved_start() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.release(
                1,
                start + Duration::from_millis(1),
                HotkeyMode::Hold,
                DictationPhase::Idle,
            ),
            HotkeyIntent::Noop
        );
        assert!(!interpreter.start_is_current(1));

        let mut auto = HotkeyInterpreter::default();
        assert_eq!(
            auto.press(1, start, HotkeyMode::Auto, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            auto.release(
                1,
                start + Duration::from_millis(1),
                HotkeyMode::Auto,
                DictationPhase::Idle,
            ),
            HotkeyIntent::Noop
        );
        assert!(auto.start_is_current(1));
    }

    #[test]
    fn hold_release_before_pressed_is_consumed_by_matching_generation() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.release(9, start, HotkeyMode::Hold, DictationPhase::Idle),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(9, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Noop
        );
    }

    #[test]
    fn delayed_hold_release_stops_active_generation_after_new_press_edge() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();
        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(1),
                HotkeyMode::Hold,
                DictationPhase::Starting,
                false,
            ),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.release(
                1,
                start + Duration::from_millis(2),
                HotkeyMode::Hold,
                DictationPhase::Starting,
            ),
            HotkeyIntent::Stop
        );
    }

    #[test]
    fn combined_during_start_arm_invalidates_current_generation() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();
        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.combined(1),
            HotkeyIntent::Cancel { press_id: 1 }
        );
        assert!(!interpreter.start_is_current(1));
    }
    #[test]
    fn mac_fn_tap_arrives_pre_arbitrated_but_hold_and_other_modifiers_do_not() {
        for (profile, grace) in [
            (crate::PlatformProfile::macos(false), false),
            (crate::PlatformProfile::windows(), true),
            (crate::PlatformProfile::linux(), true),
        ] {
            let hotkeys = &profile.hotkeys;
            assert_eq!(hotkeys.fn_tap_needs_grace, grace);
            for mode in [HotkeyMode::Auto, HotkeyMode::Toggle] {
                assert_eq!(
                    modifier_arbitration_required(Some(HotkeyTrigger::Fn), mode, hotkeys),
                    grace
                );
            }
            assert!(modifier_arbitration_required(
                Some(HotkeyTrigger::Fn),
                HotkeyMode::Hold,
                hotkeys
            ));
            assert!(modifier_arbitration_required(
                Some(HotkeyTrigger::LeftOption),
                HotkeyMode::Auto,
                hotkeys
            ));
        }
    }

    #[test]
    fn combined_before_pressed_cancels_only_that_generation() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.combined(1),
            HotkeyIntent::Noop,
            "Combined may arrive before Pressed"
        );
        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Auto, DictationPhase::Idle, true),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(10),
                HotkeyMode::Auto,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Start { press_id: 2 }
        );
    }

    #[test]
    fn modifier_only_waits_for_grace_but_custom_combo_starts_immediately() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Auto, DictationPhase::Idle, true,),
            HotkeyIntent::WaitForModifierGrace { press_id: 1 }
        );
        assert_eq!(interpreter.combined(1), HotkeyIntent::Noop);
        assert_eq!(
            interpreter.after_modifier_grace(1, DictationPhase::Idle),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(10),
                HotkeyMode::Auto,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Start { press_id: 2 },
            "an explicit custom combo has no modifier-only ambiguity"
        );
    }

    #[test]
    fn auto_uses_native_press_duration_and_release_generation() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Auto, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.release(
                99,
                start + Duration::from_millis(500),
                HotkeyMode::Auto,
                DictationPhase::Recording,
            ),
            HotkeyIntent::Noop,
            "a stale release must not stop the current generation"
        );
        assert_eq!(
            interpreter.release(
                1,
                start + Duration::from_millis(500),
                HotkeyMode::Auto,
                DictationPhase::Recording,
            ),
            HotkeyIntent::Stop
        );
    }

    #[test]
    fn a_bouncing_down_cannot_overwrite_the_auto_owner() {
        let mut keys = HotkeyInterpreter::default();
        let at = Instant::now();
        let mode = HotkeyMode::Auto;
        let active = DictationPhase::Recording;
        assert_eq!(
            keys.press(1, at, mode, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        let bounce = at + Duration::from_millis(15);
        assert_eq!(
            keys.press(2, bounce, mode, active, false),
            HotkeyIntent::Noop
        );
        assert_eq!(keys.release(2, bounce, mode, active), HotkeyIntent::Noop);
        assert_eq!(
            keys.release(1, at + AUTO_HOLD_THRESHOLD, mode, active),
            HotkeyIntent::Stop
        );
    }

    #[test]
    fn debounce_suppresses_a_press_release_press_burst() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.release(
                1,
                start + Duration::from_millis(20),
                HotkeyMode::Hold,
                DictationPhase::Recording,
            ),
            HotkeyIntent::Stop
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(100),
                HotkeyMode::Hold,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Noop
        );
    }

    #[test]
    fn terminal_cooldown_drops_issue_545_third_press() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Toggle, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(300),
                HotkeyMode::Toggle,
                DictationPhase::Recording,
                false,
            ),
            HotkeyIntent::Stop
        );
        interpreter.terminal(start + Duration::from_millis(310));
        assert_eq!(
            interpreter.press(
                3,
                start + Duration::from_millis(600),
                HotkeyMode::Toggle,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Noop,
            "#545: the third press must not restart during the terminal animation"
        );
        assert_eq!(
            interpreter.release(
                3,
                start + Duration::from_millis(610),
                HotkeyMode::Toggle,
                DictationPhase::Idle,
            ),
            HotkeyIntent::Noop
        );
    }

    #[test]
    fn issue_856_processing_press_stays_discarded_after_terminal() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(
                1,
                start,
                HotkeyMode::Toggle,
                DictationPhase::Transcribing,
                false,
            ),
            HotkeyIntent::Noop,
            "#856: a press dequeued during processing is not a future start request"
        );
        interpreter.terminal(start + Duration::from_millis(10));
        assert_eq!(
            interpreter.release(
                1,
                start + Duration::from_millis(20),
                HotkeyMode::Toggle,
                DictationPhase::Idle,
            ),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(100),
                HotkeyMode::Toggle,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Noop,
            "a queued follow-up edge inside terminal cooldown must also be dropped"
        );
    }

    #[test]
    fn combined_during_start_cancels_the_same_press_and_clears_debounce() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(1, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 1 }
        );
        assert_eq!(
            interpreter.combined(1),
            HotkeyIntent::Cancel { press_id: 1 }
        );
        interpreter.combo_cancelled(1);
        assert_eq!(
            interpreter.press(
                2,
                start + Duration::from_millis(1),
                HotkeyMode::Hold,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Start { press_id: 2 },
            "a cancelled keyboard combo must not consume the next debounce window"
        );
    }

    #[test]
    fn combined_is_the_only_cancel_owner_and_blocks_a_racing_release() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(
            interpreter.press(7, start, HotkeyMode::Hold, DictationPhase::Idle, false),
            HotkeyIntent::Start { press_id: 7 }
        );
        assert_eq!(
            interpreter.combined(7),
            HotkeyIntent::Cancel { press_id: 7 }
        );
        assert_eq!(
            interpreter.release(7, start, HotkeyMode::Hold, DictationPhase::Starting),
            HotkeyIntent::Noop
        );
        assert_eq!(interpreter.combined(7), HotkeyIntent::Noop);
        assert!(!interpreter.start_is_current(7));
    }

    #[test]
    fn pending_combined_queue_preserves_overtaking_press_ids() {
        let start = Instant::now();
        let mut interpreter = HotkeyInterpreter::default();

        assert_eq!(interpreter.combined(11), HotkeyIntent::Noop);
        assert_eq!(interpreter.combined(12), HotkeyIntent::Noop);
        assert_eq!(
            interpreter.press(11, start, HotkeyMode::Hold, DictationPhase::Idle, true),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(
                12,
                start + Duration::from_millis(1),
                HotkeyMode::Hold,
                DictationPhase::Idle,
                true,
            ),
            HotkeyIntent::Noop
        );
        assert_eq!(
            interpreter.press(
                13,
                start + Duration::from_millis(2),
                HotkeyMode::Hold,
                DictationPhase::Idle,
                false,
            ),
            HotkeyIntent::Start { press_id: 13 }
        );
    }
}
