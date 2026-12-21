use std::sync::mpsc::Sender;
use std::time::Instant;

use parking_lot::Mutex;

use crate::hotkey::HotkeyEvent;
use crate::types::ShortcutBinding;
use openless_core::is_modifier_chord_binding;
use openless_core::is_side_specific_modifier_tag;
pub use openless_core::SideModifier;

#[cfg(test)]
pub(crate) static TEST_MONITOR_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static ACTIVE_MONITOR: Mutex<Option<ActiveSideCombo>> = Mutex::new(None);

struct ActiveSideCombo {
    tx: Sender<HotkeyEvent>,
    state: SideAwareComboState,
}

#[derive(Debug)]
struct SideAwareComboState {
    primary: String,
    chord: bool,
    required: u8,
    modifiers: u8,
    active_press_id: Option<u64>,
    companion_seen: bool,
}

impl SideAwareComboState {
    fn new(binding: ShortcutBinding) -> Self {
        // Resolve the stored tags once. The global hook compares two masks
        // without allocating or sorting on every modifier transition.
        let required = binding.modifiers.iter().fold(0, |mask, tag| {
            mask | SideModifier::from_tag(tag)
                .expect("validated side modifier")
                .mask()
        });
        Self {
            primary: openless_core::canonical_shortcut_primary(&binding.primary),
            chord: is_modifier_chord_binding(&binding),
            required,
            modifiers: 0,
            active_press_id: None,
            companion_seen: false,
        }
    }

    fn set_side(&mut self, side: SideModifier, pressed: bool) {
        if pressed {
            self.modifiers |= side.mask();
        } else {
            self.modifiers &= !side.mask();
        }
    }

    fn modifiers_match(&self) -> bool {
        self.modifiers == self.required
    }

    fn activate(&mut self) -> Option<HotkeyEvent> {
        if self.active_press_id.is_some() {
            return None;
        }
        let press_id = crate::hotkey::next_press_id();
        self.active_press_id = Some(press_id);
        self.companion_seen = false;
        Some(HotkeyEvent::Pressed {
            at: Instant::now(),
            press_id,
        })
    }

    fn release_active(&mut self) -> Option<HotkeyEvent> {
        let press_id = self.active_press_id.take()?;
        let combined = std::mem::take(&mut self.companion_seen);
        Some(HotkeyEvent::Released {
            at: Instant::now(),
            press_id,
            combined,
        })
    }

    fn on_modifier_press(&mut self, side: SideModifier) -> Option<HotkeyEvent> {
        self.set_side(side, true);
        if self.chord {
            if self.active_press_id.is_some() {
                if !self.modifiers_match() {
                    return self.on_companion_key_down();
                }
                return None;
            }
            if self.modifiers_match() {
                return self.activate();
            }
        }
        None
    }

    fn on_primary(&mut self, primary: &str, pressed: bool) -> Option<HotkeyEvent> {
        if self.chord {
            return None;
        }
        if !self.primary.eq_ignore_ascii_case(primary)
            && self.primary != openless_core::canonical_shortcut_primary(primary)
        {
            return None;
        }
        if pressed {
            if self.modifiers_match() {
                return self.activate();
            }
            if self.active_press_id.is_some() {
                return self.release_active();
            }
            return None;
        }
        self.release_active()
    }

    fn on_modifier_release(&mut self, side: SideModifier) -> Option<HotkeyEvent> {
        self.set_side(side, false);
        if self.required & side.mask() != 0 {
            return self.release_active();
        }
        None
    }

    fn on_companion_key_down(&mut self) -> Option<HotkeyEvent> {
        if !self.chord || self.companion_seen {
            return None;
        }
        let press_id = self.active_press_id?;
        self.companion_seen = true;
        Some(HotkeyEvent::Combined {
            at: Instant::now(),
            press_id,
        })
    }

    fn release_held_state(&mut self) -> (Option<HotkeyEvent>, Option<HotkeyEvent>) {
        self.modifiers = 0;
        if self.chord {
            let combined = self.on_companion_key_down();
            let released = self.release_active();
            (combined, released)
        } else {
            (None, self.release_active())
        }
    }
}

pub struct SideAwareComboMonitor;

impl SideAwareComboMonitor {
    pub fn start(
        binding: ShortcutBinding,
        tx: Sender<HotkeyEvent>,
    ) -> Result<Self, crate::combo_hotkey::ComboHotkeyError> {
        validate_side_binding(&binding)?;

        let mut slot = ACTIVE_MONITOR.lock();
        if slot.is_some() {
            return Err(crate::combo_hotkey::ComboHotkeyError::RegisterFailed(
                "side-aware listener already installed".into(),
            ));
        }
        *slot = Some(ActiveSideCombo {
            tx,
            state: SideAwareComboState::new(binding),
        });
        Ok(Self)
    }
}

fn validate_side_binding(
    binding: &ShortcutBinding,
) -> Result<(), crate::combo_hotkey::ComboHotkeyError> {
    if binding.modifiers.is_empty()
        || binding
            .modifiers
            .iter()
            .any(|tag| !is_side_specific_modifier_tag(tag))
    {
        return Err(crate::combo_hotkey::ComboHotkeyError::UnsupportedModifier(
            "binding is not side-specific".into(),
        ));
    }
    openless_core::validate_shortcut_binding(binding, &crate::build_identity::platform_profile())
        .map_err(|error| match error {
            openless_core::ShortcutBindingError::UnsupportedModifier(value) => {
                crate::combo_hotkey::ComboHotkeyError::UnsupportedModifier(value)
            }
            openless_core::ShortcutBindingError::UnsupportedKey(value) => {
                crate::combo_hotkey::ComboHotkeyError::UnsupportedKey(value)
            }
        })
}

#[cfg(test)]
impl SideAwareComboMonitor {
    pub(crate) fn update_binding(
        &self,
        binding: ShortcutBinding,
    ) -> Result<(), crate::combo_hotkey::ComboHotkeyError> {
        validate_side_binding(&binding)?;
        let mut slot = ACTIVE_MONITOR.lock();
        let active = slot.as_mut().ok_or_else(|| {
            crate::combo_hotkey::ComboHotkeyError::RegisterFailed(
                "side-aware listener is unavailable".into(),
            )
        })?;
        active.state = SideAwareComboState::new(binding);
        Ok(())
    }
}

impl Drop for SideAwareComboMonitor {
    fn drop(&mut self) {
        let Some(mut active) = ACTIVE_MONITOR.lock().take() else {
            return;
        };
        if let Some(event) = active.state.release_active() {
            let _ = active.tx.send(event);
        }
    }
}

// Change the latch and send to its registration under the same lock. A rebind
// cannot redirect the release to a different receiver between these steps.
fn dispatch(update: impl FnOnce(&mut SideAwareComboState) -> Option<HotkeyEvent>) {
    let mut slot = ACTIVE_MONITOR.lock();
    let Some(active) = slot.as_mut() else { return };
    if let Some(event) = update(&mut active.state) {
        let _ = active.tx.send(event);
    }
}

pub fn handle_side_modifier(side: SideModifier, pressed: bool) {
    dispatch(|state| {
        if pressed {
            state.on_modifier_press(side)
        } else {
            state.on_modifier_release(side)
        }
    });
}

pub fn handle_primary_key(primary: &str, pressed: bool) {
    dispatch(|state| state.on_primary(primary, pressed));
}

pub fn handle_companion_key_down() {
    dispatch(SideAwareComboState::on_companion_key_down);
}

pub fn release_held_state() {
    let mut slot = ACTIVE_MONITOR.lock();
    let Some(active) = slot.as_mut() else { return };
    let (combined, released) = active.state.release_held_state();
    if let Some(event) = combined {
        let _ = active.tx.send(event);
    }
    if let Some(event) = released {
        let _ = active.tx.send(event);
    }
}

#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/side_aware_combo.rs"
)]
#[cfg_attr(
    windows,
    path = "../../../platforms/windows/host/src/side_aware_combo.rs"
)]
pub mod platform;

#[cfg(target_os = "macos")]
pub(crate) use platform::macos_keycode_to_primary;
#[cfg(windows)]
pub(crate) use platform::normalize_windows_vk;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_ctrl_scroll_lock_normalizes_cancel_but_preserves_other_keys() {
        assert_eq!(normalize_windows_vk(0x03, 0x46, false), 0x91);
        assert_eq!(normalize_windows_vk(0x91, 0x46, false), 0x91);
        assert_eq!(normalize_windows_vk(0x03, 0x46, true), 0x03);
        assert_eq!(normalize_windows_vk(0x03, 0, false), 0x03);
        assert_eq!(normalize_windows_vk(0x03, 0x45, false), 0x03);
        assert_eq!(normalize_windows_vk(0x41, 0x46, false), 0x41);
    }

    #[test]
    fn restoring_live_side_binding_preserves_its_event_route() {
        let _monitor_guard = TEST_MONITOR_LOCK.blocking_lock();
        use std::sync::mpsc;
        let binding = ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["ctrl-right".into()],
        };
        let (tx, rx) = mpsc::channel();
        let monitor = SideAwareComboMonitor::start(binding.clone(), tx).unwrap();
        let press_and_release = |primary: &str| {
            handle_side_modifier(SideModifier::CtrlRight, true);
            handle_primary_key(primary, true);
            handle_primary_key(primary, false);
            handle_side_modifier(SideModifier::CtrlRight, false);
            assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::Pressed { .. })));
            assert!(matches!(rx.try_recv(), Ok(HotkeyEvent::Released { .. })));
            assert!(rx.try_recv().is_err());
        };
        press_and_release("D");
        monitor.update_binding(binding.clone()).unwrap();
        monitor.update_binding(binding).unwrap();
        press_and_release("D");
        assert!(monitor
            .update_binding(ShortcutBinding {
                primary: "F25".into(),
                modifiers: vec!["ctrl-right".into()]
            })
            .is_err());
        press_and_release("D");
        monitor
            .update_binding(ShortcutBinding {
                primary: "F20".into(),
                modifiers: vec!["ctrl-right".into()],
            })
            .unwrap();
        press_and_release("F20");
        drop(monitor);
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn extended_macos_function_keys_use_carbon_keycodes() {
        for (keycode, primary) in [
            (105, "F13"),
            (107, "F14"),
            (113, "F15"),
            (106, "F16"),
            (64, "F17"),
            (79, "F18"),
            (80, "F19"),
            (90, "F20"),
        ] {
            assert_eq!(macos_keycode_to_primary(keycode), Some(primary));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keycode_2_is_d() {
        assert_eq!(macos_keycode_to_primary(2), Some("D"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keycode_us_ansi_samples() {
        assert_eq!(macos_keycode_to_primary(17), Some("T"));
        assert_eq!(macos_keycode_to_primary(11), Some("B"));
        assert_eq!(macos_keycode_to_primary(24), Some("="));
        assert_eq!(macos_keycode_to_primary(29), Some("0"));
        assert_eq!(macos_keycode_to_primary(44), Some("/"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_letter_keycodes_are_non_contiguous() {
        assert_eq!(macos_keycode_to_primary(0), Some("A"));
        assert_eq!(macos_keycode_to_primary(1), Some("S"));
        assert_eq!(macos_keycode_to_primary(8), Some("C"));
        assert_eq!(macos_keycode_to_primary(9), Some("V"));
        assert_eq!(macos_keycode_to_primary(12), Some("Q"));
        assert_eq!(macos_keycode_to_primary(17), Some("T"));
    }

    #[test]
    fn side_specific_combo_matches_required_modifiers() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd-left".into()],
        });
        state.set_side(SideModifier::CmdLeft, true);
        assert!(state.modifiers_match());
        let evt = state.on_primary("D", true);
        assert!(matches!(evt, Some(HotkeyEvent::Pressed { .. })));
    }

    #[test]
    fn shift_right_combo_requires_right_shift() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["shift-right".into()],
        });
        state.set_side(SideModifier::ShiftLeft, true);
        assert!(!state.modifiers_match());
        state.set_side(SideModifier::ShiftLeft, false);
        state.set_side(SideModifier::ShiftRight, true);
        assert!(state.modifiers_match());
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
    }

    #[test]
    fn extra_modifier_blocks_exact_match() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd-left".into()],
        });
        state.set_side(SideModifier::CmdLeft, true);
        state.set_side(SideModifier::ShiftLeft, true);
        assert!(!state.modifiers_match());
        assert_eq!(state.on_primary("D", true), None);
    }

    #[test]
    fn releasing_extra_modifier_allows_combo() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd-left".into()],
        });
        state.set_side(SideModifier::CmdLeft, true);
        state.set_side(SideModifier::CmdRight, true);
        assert!(!state.modifiers_match());
        state.set_side(SideModifier::CmdRight, false);
        assert!(state.modifiers_match());
    }

    #[test]
    fn super_left_alias_matches_physical_cmd_left() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["super-left".into()],
        });
        state.set_side(SideModifier::CmdLeft, true);
        assert!(state.modifiers_match());
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
    }

    #[test]
    fn super_left_alias_rejects_extra_modifier() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["super-left".into()],
        });
        state.set_side(SideModifier::CmdLeft, true);
        state.set_side(SideModifier::ShiftLeft, true);
        assert!(!state.modifiers_match());
        assert_eq!(state.on_primary("D", true), None);
    }

    #[test]
    fn modifier_chord_activates_on_final_modifier_and_releases_with_same_generation() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        });

        assert_eq!(state.on_modifier_press(SideModifier::CtrlLeft), None);
        let press_id = match state.on_modifier_press(SideModifier::CmdLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected modifier chord Pressed, got {other:?}"),
        };
        assert_ne!(press_id, 0);
        assert_eq!(state.on_modifier_press(SideModifier::CmdLeft), None);

        assert!(matches!(
            state.on_modifier_release(SideModifier::CtrlLeft),
            Some(HotkeyEvent::Released { press_id: released_id, .. }) if released_id == press_id
        ));
        assert!(state.active_press_id.is_none());
    }

    #[test]
    fn modifier_chord_companion_aborts_once_but_still_pairs_release() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        });
        state.on_modifier_press(SideModifier::CtrlLeft);
        let press_id = match state.on_modifier_press(SideModifier::CmdLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected modifier chord Pressed, got {other:?}"),
        };

        assert!(matches!(
            state.on_companion_key_down(),
            Some(HotkeyEvent::Combined { press_id: combined_id, .. }) if combined_id == press_id
        ));
        assert_eq!(state.on_companion_key_down(), None);
        assert!(matches!(
            state.on_modifier_release(SideModifier::CmdLeft),
            Some(HotkeyEvent::Released { press_id: released_id, .. }) if released_id == press_id
        ));
    }

    #[test]
    fn extra_modifier_does_not_activate_modifier_chord_when_it_is_released() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        });
        assert_eq!(state.on_modifier_press(SideModifier::CtrlLeft), None);
        assert_eq!(state.on_modifier_press(SideModifier::ShiftLeft), None);
        assert_eq!(state.on_modifier_press(SideModifier::CmdLeft), None);
        assert_eq!(state.on_modifier_release(SideModifier::ShiftLeft), None);
        assert!(state.active_press_id.is_none());
    }

    #[test]
    fn modifier_chord_extra_modifier_after_activation_aborts_once_and_pairs_release() {
        let mut state = SideAwareComboState::new(ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        });
        assert_eq!(state.on_modifier_press(SideModifier::CtrlLeft), None);
        let press_id = match state.on_modifier_press(SideModifier::CmdLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected modifier chord Pressed, got {other:?}"),
        };
        assert_eq!(state.on_modifier_press(SideModifier::CmdLeft), None);
        assert!(matches!(
            state.on_modifier_press(SideModifier::ShiftLeft),
            Some(HotkeyEvent::Combined { press_id: combined_id, .. }) if combined_id == press_id
        ));
        assert_eq!(state.on_modifier_press(SideModifier::AltLeft), None);
        assert_eq!(state.on_modifier_release(SideModifier::ShiftLeft), None);
        assert_eq!(state.on_modifier_release(SideModifier::AltLeft), None);
        assert!(matches!(
            state.on_modifier_release(SideModifier::CmdLeft),
            Some(HotkeyEvent::Released {
                press_id: released_id,
                combined: true,
                ..
            }) if released_id == press_id
        ));
        assert_eq!(state.on_modifier_release(SideModifier::CtrlLeft), None);

        assert_eq!(state.on_modifier_press(SideModifier::CtrlLeft), None);
        let next_id = match state.on_modifier_press(SideModifier::CmdLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected fresh modifier chord Pressed, got {other:?}"),
        };
        assert_ne!(next_id, press_id);
        assert!(matches!(
            state.on_modifier_release(SideModifier::CmdLeft),
            Some(HotkeyEvent::Released {
                press_id: released_id,
                combined: false,
                ..
            }) if released_id == next_id
        ));
    }

    #[test]
    fn release_held_state_clears_modifiers_and_interrupts_once() {
        let mut chord = SideAwareComboState::new(ShortcutBinding {
            primary: "ModifierChord".into(),
            modifiers: vec!["ctrl-left".into(), "cmd-left".into()],
        });
        assert_eq!(chord.on_modifier_press(SideModifier::CtrlLeft), None);
        let press_id = match chord.on_modifier_press(SideModifier::CmdLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected chord Pressed, got {other:?}"),
        };
        let (combined, released) = chord.release_held_state();
        assert!(matches!(
            combined,
            Some(HotkeyEvent::Combined { press_id: id, .. }) if id == press_id
        ));
        assert!(matches!(
            released,
            Some(HotkeyEvent::Released {
                press_id: id,
                combined: true,
                ..
            }) if id == press_id
        ));
        assert_eq!(chord.release_held_state(), (None, None));
        assert_eq!(chord.on_modifier_press(SideModifier::CmdLeft), None);
        let next_id = match chord.on_modifier_press(SideModifier::CtrlLeft) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected fresh chord Pressed, got {other:?}"),
        };
        assert!(matches!(
            chord.on_companion_key_down(),
            Some(HotkeyEvent::Combined { press_id: id, .. }) if id == next_id
        ));
        let (combined, released) = chord.release_held_state();
        assert_eq!(combined, None);
        assert!(matches!(
            released,
            Some(HotkeyEvent::Released {
                press_id: id,
                combined: true,
                ..
            }) if id == next_id
        ));

        let mut combo = cmd_left_d_state();
        combo.set_side(SideModifier::CmdLeft, true);
        let combo_id = match combo.on_primary("D", true) {
            Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
            other => panic!("expected combo Pressed, got {other:?}"),
        };
        let (combined, released) = combo.release_held_state();
        assert_eq!(combined, None);
        assert!(matches!(
            released,
            Some(HotkeyEvent::Released {
                press_id: id,
                combined: false,
                ..
            }) if id == combo_id
        ));
        assert_eq!(combo.release_held_state(), (None, None));
        assert_eq!(combo.on_primary("D", true), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_side_keycodes_are_distinct() {
        use crate::side_aware_combo::platform::side_from_keycode;
        assert_eq!(side_from_keycode(55), Some(SideModifier::CmdLeft));
        assert_eq!(side_from_keycode(54), Some(SideModifier::CmdRight));
        assert_eq!(side_from_keycode(56), Some(SideModifier::ShiftLeft));
        assert_eq!(side_from_keycode(60), Some(SideModifier::ShiftRight));
    }

    fn cmd_left_d_state() -> SideAwareComboState {
        SideAwareComboState::new(ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["cmd-left".into()],
        })
    }

    #[test]
    fn normal_press_then_release_is_paired() {
        let mut state = cmd_left_d_state();
        state.set_side(SideModifier::CmdLeft, true);
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
        assert!(matches!(
            state.on_primary("D", false),
            Some(HotkeyEvent::Released { .. })
        ));
        assert_eq!(state.on_primary("D", false), None);
        assert!(state.active_press_id.is_none());
    }

    #[test]
    fn modifier_release_after_press_emits_paired_released() {
        let mut state = cmd_left_d_state();
        state.set_side(SideModifier::CmdLeft, true);
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
        assert!(matches!(
            state.on_modifier_release(SideModifier::CmdLeft),
            Some(HotkeyEvent::Released { .. })
        ));
        assert!(state.active_press_id.is_none());
        assert_eq!(state.on_primary("D", false), None);
    }

    #[test]
    fn dropped_modifier_release_is_recovered_on_primary_up() {
        let mut state = cmd_left_d_state();
        state.set_side(SideModifier::CmdLeft, true);
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
        assert!(matches!(
            state.on_primary("D", false),
            Some(HotkeyEvent::Released { .. })
        ));
        assert!(state.active_press_id.is_none());
    }

    #[test]
    fn stale_combo_active_reset_when_modifiers_stop_matching() {
        let mut state = cmd_left_d_state();
        state.active_press_id = Some(crate::hotkey::next_press_id());
        assert!(!state.modifiers_match());
        let evt = state.on_primary("D", true);
        assert!(matches!(evt, Some(HotkeyEvent::Released { .. })));
        assert!(state.active_press_id.is_none());
    }

    #[test]
    fn dropped_release_then_fresh_full_press_triggers_again() {
        let mut state = cmd_left_d_state();
        state.active_press_id = Some(crate::hotkey::next_press_id());

        assert!(matches!(
            state.on_modifier_release(SideModifier::CmdLeft),
            Some(HotkeyEvent::Released { .. })
        ));
        assert!(state.active_press_id.is_none());

        state.set_side(SideModifier::CmdLeft, true);
        assert!(matches!(
            state.on_primary("D", true),
            Some(HotkeyEvent::Pressed { .. })
        ));
        assert!(matches!(
            state.on_primary("D", false),
            Some(HotkeyEvent::Released { .. })
        ));
    }

    #[test]
    fn stale_combo_active_still_matching_does_not_double_press() {
        let mut state = cmd_left_d_state();
        state.set_side(SideModifier::CmdLeft, true);
        state.active_press_id = Some(crate::hotkey::next_press_id());
        assert!(state.modifiers_match());
        assert_eq!(state.on_primary("D", true), None);
        assert!(matches!(
            state.on_primary("D", false),
            Some(HotkeyEvent::Released { .. })
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn flags_class_bit_clear_forces_side_released() {
        use crate::side_aware_combo::platform::resolve_side_pressed_from_flags;
        assert_eq!(resolve_side_pressed_from_flags(55, 0), Some(false));
        assert_eq!(resolve_side_pressed_from_flags(54, 0), Some(false));
        let shift_only: u64 = 1 << 17;
        assert_eq!(resolve_side_pressed_from_flags(55, shift_only), Some(false));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn flags_class_bit_set_defers_to_query() {
        use crate::side_aware_combo::platform::resolve_side_pressed_from_flags;
        let cmd_bit: u64 = 1 << 20;
        assert_eq!(resolve_side_pressed_from_flags(55, cmd_bit), None);
        assert_eq!(resolve_side_pressed_from_flags(54, cmd_bit), None);
        let shift_bit: u64 = 1 << 17;
        assert_eq!(resolve_side_pressed_from_flags(56, shift_bit), None);
        assert_eq!(resolve_side_pressed_from_flags(60, shift_bit), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn flags_classifier_maps_each_modifier_class() {
        use crate::side_aware_combo::platform::resolve_side_pressed_from_flags;
        let ctrl_bit: u64 = 1 << 18;
        let alt_bit: u64 = 1 << 19;
        assert_eq!(resolve_side_pressed_from_flags(59, ctrl_bit), None);
        assert_eq!(resolve_side_pressed_from_flags(58, ctrl_bit), Some(false));
        assert_eq!(resolve_side_pressed_from_flags(58, alt_bit), None);
        assert_eq!(resolve_side_pressed_from_flags(2, alt_bit), None);
        assert_eq!(resolve_side_pressed_from_flags(2, 0), None);
    }
}
