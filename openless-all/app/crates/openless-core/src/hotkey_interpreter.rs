use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::shared_types::{HotkeyMode, HotkeyTrigger};
use crate::types::DictationPhase;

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

#[derive(Debug, Clone, Copy)]
struct Press {
    /// Stable id allocated by the host once per physical down/up cycle.
    id: u64,
    /// Native monotonic timestamp used for Auto mode duration classification.
    at: Instant,
    /// False when the press was rejected by debounce/cooldown so its release is ignored.
    accepted: bool,
}

/// Core-owned state machine for the main dictation hotkey.
#[derive(Debug, Default)]
pub(crate) struct HotkeyInterpreter {
    /// The latest unmatched physical press. Release must carry the same id.
    held: Option<Press>,
    /// Press generation that started the active Core session.
    session_press_id: Option<u64>,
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

    pub(crate) fn press(
        &mut self,
        press_id: u64,
        at: Instant,
        mode: HotkeyMode,
        phase: DictationPhase,
        modifier_only: bool,
    ) -> HotkeyIntent {
        if press_id == 0 || self.held.is_some_and(|press| press.id == press_id) {
            return HotkeyIntent::Noop;
        }
        self.held = None;
        self.held = Some(Press {
            id: press_id,
            at,
            accepted: false,
        });
        if self.take_combined(press_id) {
            self.held = None;
            return HotkeyIntent::Noop;
        }
        if self.take_released(press_id) {
            self.held = None;
            return HotkeyIntent::Noop;
        }
        if self
            .last_dispatch
            .is_some_and(|(_, last)| at.saturating_duration_since(last) < HOTKEY_DEBOUNCE)
        {
            return HotkeyIntent::Noop;
        }
        self.last_dispatch = Some((press_id, at));
        self.held.as_mut().expect("press was just stored").accepted = true;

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
        if matches!(intent, HotkeyIntent::Start { .. }) && modifier_only {
            HotkeyIntent::WaitForModifierGrace { press_id }
        } else {
            if matches!(intent, HotkeyIntent::Start { .. }) {
                self.session_press_id = Some(press_id);
            }
            intent
        }
    }

    pub(crate) fn after_modifier_grace(
        &mut self,
        press_id: u64,
        phase: DictationPhase,
    ) -> HotkeyIntent {
        if self.take_combined(press_id) {
            self.clear_press(press_id);
            return HotkeyIntent::Noop;
        }
        if !self
            .held
            .is_some_and(|press| press.id == press_id && press.accepted)
            || phase != DictationPhase::Idle
        {
            return HotkeyIntent::Noop;
        }
        self.session_press_id = Some(press_id);
        HotkeyIntent::Start { press_id }
    }

    pub(crate) fn release(
        &mut self,
        press_id: u64,
        at: Instant,
        mode: HotkeyMode,
        phase: DictationPhase,
    ) -> HotkeyIntent {
        let active_session = matches!(phase, DictationPhase::Starting | DictationPhase::Recording)
            && self.session_press_id == Some(press_id);
        let Some(press) = self.held.filter(|press| press.id == press_id) else {
            if matches!(mode, HotkeyMode::Hold) {
                if active_session {
                    return HotkeyIntent::Stop;
                }
                self.remember_released(press_id);
            }
            return HotkeyIntent::Noop;
        };
        self.held = None;
        if !press.accepted || self.take_combined(press_id) {
            return HotkeyIntent::Noop;
        }
        let active = active_session;
        if matches!(mode, HotkeyMode::Hold) && !active && self.session_press_id == Some(press_id) {
            self.session_press_id = None;
            return HotkeyIntent::Noop;
        }
        match mode {
            HotkeyMode::Hold if active => HotkeyIntent::Stop,
            HotkeyMode::Auto
                if active && at.saturating_duration_since(press.at) >= AUTO_HOLD_THRESHOLD =>
            {
                HotkeyIntent::Stop
            }
            HotkeyMode::Toggle | HotkeyMode::DoubleClick | HotkeyMode::Auto | HotkeyMode::Hold => {
                HotkeyIntent::Noop
            }
        }
    }

    pub(crate) fn combined(&mut self, press_id: u64) -> HotkeyIntent {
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
        if self.session_press_id == Some(press_id) {
            HotkeyIntent::Cancel { press_id }
        } else {
            HotkeyIntent::Noop
        }
    }

    pub(crate) fn start_finished(&mut self, press_id: u64, started: bool) -> bool {
        let combined = self.take_combined(press_id);
        if (!started || combined) && self.session_press_id == Some(press_id) {
            self.session_press_id = None;
        }
        combined
    }

    pub(crate) fn start_is_current(&self, press_id: u64) -> bool {
        self.session_press_id == Some(press_id)
            && !self.pending_combined.contains(&press_id)
            && !self.pending_released.contains(&press_id)
    }

    /// Clear held/session state on capture handoff without applying terminal cooldown.
    pub(crate) fn submitted(&mut self) {
        self.held = None;
        self.session_press_id = None;
        self.last_dispatch = None;
        self.cooldown_until = None;
    }

    pub(crate) fn terminal(&mut self, at: Instant) {
        self.held = None;
        self.session_press_id = None;
        self.cooldown_until = Some(at + TERMINAL_COOLDOWN);
    }

    pub(crate) fn combo_cancelled(&mut self, press_id: u64) {
        self.take_combined(press_id);
        self.clear_press(press_id);
        if self.session_press_id == Some(press_id) {
            self.session_press_id = None;
        }
        self.cooldown_until = None;
    }

    fn clear_press(&mut self, press_id: u64) {
        if self.held.is_some_and(|press| press.id == press_id) {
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
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;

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
    fn combined_during_start_await_is_rechecked_after_setup() {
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
        assert!(
            interpreter.start_finished(7, true),
            "the start task must observe a Combined edge that arrived while it awaited setup"
        );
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
