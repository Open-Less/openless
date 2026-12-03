//! Side-specific combo hotkey matching (e.g. Left Cmd + D).

use std::sync::mpsc::Sender;
use std::sync::{OnceLock, RwLock};
use std::time::Instant;

use parking_lot::Mutex;

use crate::hotkey::{HotkeyCombinedEdge, HotkeyEvent};
use crate::shortcut_binding::{is_side_specific_modifier_tag, normalize_side_modifier_tag};
use crate::types::ShortcutBinding;
use openless_core::is_modifier_chord_binding;

#[cfg(test)]
pub(crate) static TEST_MONITOR_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static ACTIVE_MONITOR: OnceLock<RwLock<Option<ActiveSideCombo>>> = OnceLock::new();

struct ActiveSideCombo {
    tx: Sender<HotkeyEvent>,
    combo_tx: Sender<HotkeyCombinedEdge>,
    state: Mutex<SideAwareComboState>,
}

#[derive(Default, Clone, Copy, Debug)]
struct ModifierSideState {
    cmd_left: bool,
    cmd_right: bool,
    ctrl_left: bool,
    ctrl_right: bool,
    alt_left: bool,
    alt_right: bool,
    shift_left: bool,
    shift_right: bool,
}

#[derive(Debug)]
struct SideAwareComboState {
    binding: ShortcutBinding,
    modifiers: ModifierSideState,
    active_press_id: Option<u64>,
    companion_seen: bool,
}

impl SideAwareComboState {
    fn new(binding: ShortcutBinding) -> Self {
        Self {
            binding,
            modifiers: ModifierSideState::default(),
            active_press_id: None,
            companion_seen: false,
        }
    }

    fn set_side(&mut self, side: SideModifier, pressed: bool) {
        match side {
            SideModifier::CmdLeft => self.modifiers.cmd_left = pressed,
            SideModifier::CmdRight => self.modifiers.cmd_right = pressed,
            SideModifier::CtrlLeft => self.modifiers.ctrl_left = pressed,
            SideModifier::CtrlRight => self.modifiers.ctrl_right = pressed,
            SideModifier::AltLeft => self.modifiers.alt_left = pressed,
            SideModifier::AltRight => self.modifiers.alt_right = pressed,
            SideModifier::ShiftLeft => self.modifiers.shift_left = pressed,
            SideModifier::ShiftRight => self.modifiers.shift_right = pressed,
        }
    }

    fn expected_modifier_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self
            .binding
            .modifiers
            .iter()
            .map(|raw| normalize_side_modifier_tag(raw))
            .collect();
        tags.sort();
        tags
    }

    fn pressed_modifier_tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        if self.modifiers.cmd_left {
            tags.push("cmd-left".into());
        }
        if self.modifiers.cmd_right {
            tags.push("cmd-right".into());
        }
        if self.modifiers.ctrl_left {
            tags.push("ctrl-left".into());
        }
        if self.modifiers.ctrl_right {
            tags.push("ctrl-right".into());
        }
        if self.modifiers.alt_left {
            tags.push("alt-left".into());
        }
        if self.modifiers.alt_right {
            tags.push("alt-right".into());
        }
        if self.modifiers.shift_left {
            tags.push("shift-left".into());
        }
        if self.modifiers.shift_right {
            tags.push("shift-right".into());
        }
        tags.sort();
        tags
    }

    fn modifiers_match(&self) -> bool {
        self.expected_modifier_tags() == self.pressed_modifier_tags()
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
        if is_modifier_chord_binding(&self.binding) && self.modifiers_match() {
            return self.activate();
        }
        None
    }

    fn on_primary(&mut self, primary: &str, pressed: bool) -> Option<HotkeyEvent> {
        if is_modifier_chord_binding(&self.binding) {
            return None;
        }
        if !primary_eq(&self.binding.primary, primary) {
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
        if self.active_press_id.is_some() && !self.modifiers_match() {
            return self.release_active();
        }
        None
    }

    fn on_companion_key_down(&mut self) -> Option<HotkeyCombinedEdge> {
        if !is_modifier_chord_binding(&self.binding) || self.companion_seen {
            return None;
        }
        let press_id = self.active_press_id?;
        self.companion_seen = true;
        Some(HotkeyCombinedEdge {
            at: Instant::now(),
            press_id,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideModifier {
    CmdLeft,
    CmdRight,
    CtrlLeft,
    CtrlRight,
    AltLeft,
    AltRight,
    ShiftLeft,
    ShiftRight,
}

pub struct SideAwareComboMonitor;

impl SideAwareComboMonitor {
    pub fn start(
        binding: ShortcutBinding,
        tx: Sender<HotkeyEvent>,
        combo_tx: Sender<HotkeyCombinedEdge>,
    ) -> Result<Self, crate::combo_hotkey::ComboHotkeyError> {
        validate_side_binding(&binding)?;

        let slot = ACTIVE_MONITOR.get_or_init(|| RwLock::new(None));
        let mut guard = slot.write().expect("side combo monitor lock poisoned");
        *guard = Some(ActiveSideCombo {
            tx,
            combo_tx,
            state: Mutex::new(SideAwareComboState::new(binding)),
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
    if is_modifier_chord_binding(binding) {
        return openless_core::validate_shortcut_binding(binding).map_err(|error| match error {
            openless_core::ShortcutBindingError::UnsupportedModifier(value) => {
                crate::combo_hotkey::ComboHotkeyError::UnsupportedModifier(value)
            }
            openless_core::ShortcutBindingError::UnsupportedKey(value) => {
                crate::combo_hotkey::ComboHotkeyError::UnsupportedKey(value)
            }
        });
    }

    crate::shortcut_binding::parse_primary(&binding.primary)
        .map_err(|e| crate::combo_hotkey::ComboHotkeyError::UnsupportedKey(e.to_string()))?;

    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl SideAwareComboMonitor {
    pub(crate) fn update_binding(
        &self,
        binding: ShortcutBinding,
    ) -> Result<(), crate::combo_hotkey::ComboHotkeyError> {
        validate_side_binding(&binding)?;
        let slot = ACTIVE_MONITOR.get().ok_or_else(|| {
            crate::combo_hotkey::ComboHotkeyError::RegisterFailed(
                "side-aware listener is unavailable".into(),
            )
        })?;
        let active = slot.read().expect("side combo monitor lock poisoned");
        let active = active.as_ref().ok_or_else(|| {
            crate::combo_hotkey::ComboHotkeyError::RegisterFailed(
                "side-aware listener is unavailable".into(),
            )
        })?;
        *active.state.lock() = SideAwareComboState::new(binding);
        Ok(())
    }
}

impl Drop for SideAwareComboMonitor {
    fn drop(&mut self) {
        if let Some(slot) = ACTIVE_MONITOR.get() {
            *slot.write().expect("side combo monitor lock poisoned") = None;
        }
    }
}

fn with_active<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&ActiveSideCombo) -> R,
{
    let slot = ACTIVE_MONITOR.get()?;
    let guard = slot.read().ok()?;
    guard.as_ref().map(f)
}

fn send_event(tx: &Sender<HotkeyEvent>, evt: HotkeyEvent) {
    if let Err(err) = tx.send(evt) {
        log::warn!("[side-aware-combo] event send failed: {err}");
    }
}

fn send_combo_abort(tx: &Sender<HotkeyCombinedEdge>, edge: HotkeyCombinedEdge) {
    if let Err(err) = tx.send(edge) {
        log::warn!("[side-aware-combo] abort send failed: {err}");
    }
}

pub fn handle_side_modifier(side: SideModifier, pressed: bool) {
    if let Some(evt) = with_active(|active| {
        let mut state = active.state.lock();
        if pressed {
            state.on_modifier_press(side)
        } else {
            state.on_modifier_release(side)
        }
    })
    .flatten()
    {
        with_active(|active| send_event(&active.tx, evt));
    }
}

pub fn handle_primary_key(primary: &str, pressed: bool) {
    if let Some(evt) = with_active(|active| {
        let mut state = active.state.lock();
        state.on_primary(primary, pressed)
    })
    .flatten()
    {
        with_active(|active| send_event(&active.tx, evt));
    }
}

pub fn handle_companion_key_down() {
    if let Some(edge) = with_active(|active| active.state.lock().on_companion_key_down()).flatten()
    {
        with_active(|active| send_combo_abort(&active.combo_tx, edge));
    }
}

fn primary_eq(expected: &str, actual: &str) -> bool {
    expected.trim().eq_ignore_ascii_case(actual.trim())
}

/// Normalizes Windows virtual-key codes, mapping `Ctrl+ScrollLock` (`VK_CANCEL`) back to `VK_SCROLL`.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn normalize_windows_vk(vk_code: u32, scan_code: u32, extended: bool) -> u32 {
    const VK_CANCEL: u32 = 0x03;
    const VK_SCROLL: u32 = 0x91;
    const SCROLL_LOCK_SCAN_CODE: u32 = 0x46;

    if vk_code == VK_CANCEL && scan_code == SCROLL_LOCK_SCAN_CODE && !extended {
        VK_SCROLL
    } else {
        vk_code
    }
}

#[cfg(target_os = "windows")]
pub mod platform {
    use super::*;

    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F13,
        VK_F14, VK_F15, VK_F16, VK_F17, VK_F18, VK_F19, VK_F2, VK_F20, VK_F3, VK_F4, VK_F5, VK_F6,
        VK_F7, VK_F8, VK_F9, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT,
        VK_LWIN, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
        VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_RCONTROL, VK_RETURN, VK_RIGHT,
        VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SPACE, VK_TAB, VK_UP,
    };

    pub fn dispatch_vk(vk_code: u32, pressed: bool) -> bool {
        if let Some(side) = side_from_vk(vk_code) {
            handle_side_modifier(side, pressed);
            return false;
        }
        if let Some(primary) = primary_from_vk(vk_code) {
            handle_primary_key(&primary, pressed);
        }
        false
    }

    fn side_from_vk(vk_code: u32) -> Option<SideModifier> {
        match vk_code {
            x if x == VK_LWIN.0 as u32 => Some(SideModifier::CmdLeft),
            x if x == VK_RWIN.0 as u32 => Some(SideModifier::CmdRight),
            x if x == VK_LCONTROL.0 as u32 => Some(SideModifier::CtrlLeft),
            x if x == VK_RCONTROL.0 as u32 => Some(SideModifier::CtrlRight),
            x if x == VK_LMENU.0 as u32 => Some(SideModifier::AltLeft),
            x if x == VK_RMENU.0 as u32 => Some(SideModifier::AltRight),
            x if x == VK_LSHIFT.0 as u32 => Some(SideModifier::ShiftLeft),
            x if x == VK_RSHIFT.0 as u32 => Some(SideModifier::ShiftRight),
            _ => None,
        }
    }

    pub(crate) fn primary_from_vk(vk_code: u32) -> Option<String> {
        if (0x41..=0x5A).contains(&vk_code) {
            return Some(((vk_code as u8) as char).to_string());
        }
        if (0x30..=0x39).contains(&vk_code) {
            return Some(((vk_code as u8) as char).to_string());
        }
        let named = match vk_code {
            x if x == VK_SPACE.0 as u32 => "Space",
            x if x == VK_SCROLL.0 as u32 => "ScrollLock",
            x if x == VK_RETURN.0 as u32 => "Enter",
            x if x == VK_TAB.0 as u32 => "Tab",
            x if x == VK_BACK.0 as u32 => "Backspace",
            x if x == VK_DELETE.0 as u32 => "Delete",
            x if x == VK_ESCAPE.0 as u32 => "Escape",
            x if x == VK_HOME.0 as u32 => "Home",
            x if x == VK_END.0 as u32 => "End",
            x if x == VK_INSERT.0 as u32 => "Insert",
            x if x == VK_UP.0 as u32 => "ArrowUp",
            x if x == VK_DOWN.0 as u32 => "ArrowDown",
            x if x == VK_LEFT.0 as u32 => "ArrowLeft",
            x if x == VK_RIGHT.0 as u32 => "ArrowRight",
            x if x == VK_F1.0 as u32 => "F1",
            x if x == VK_F2.0 as u32 => "F2",
            x if x == VK_F3.0 as u32 => "F3",
            x if x == VK_F4.0 as u32 => "F4",
            x if x == VK_F5.0 as u32 => "F5",
            x if x == VK_F6.0 as u32 => "F6",
            x if x == VK_F7.0 as u32 => "F7",
            x if x == VK_F8.0 as u32 => "F8",
            x if x == VK_F9.0 as u32 => "F9",
            x if x == VK_F10.0 as u32 => "F10",
            x if x == VK_F11.0 as u32 => "F11",
            x if x == VK_F12.0 as u32 => "F12",
            x if x == VK_F13.0 as u32 => "F13",
            x if x == VK_F14.0 as u32 => "F14",
            x if x == VK_F15.0 as u32 => "F15",
            x if x == VK_F16.0 as u32 => "F16",
            x if x == VK_F17.0 as u32 => "F17",
            x if x == VK_F18.0 as u32 => "F18",
            x if x == VK_F19.0 as u32 => "F19",
            x if x == VK_F20.0 as u32 => "F20",
            x if x == VK_OEM_1.0 as u32 => ";",
            x if x == VK_OEM_PLUS.0 as u32 => "=",
            x if x == VK_OEM_COMMA.0 as u32 => ",",
            x if x == VK_OEM_MINUS.0 as u32 => "-",
            x if x == VK_OEM_PERIOD.0 as u32 => ".",
            x if x == VK_OEM_2.0 as u32 => "/",
            x if x == VK_OEM_3.0 as u32 => "`",
            x if x == VK_OEM_4.0 as u32 => "[",
            x if x == VK_OEM_5.0 as u32 => "\\",
            x if x == VK_OEM_6.0 as u32 => "]",
            x if x == VK_OEM_7.0 as u32 => "'",
            _ => return None,
        };
        Some(named.to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_CANCEL;

        #[test]
        fn scroll_lock_maps_to_the_canonical_primary() {
            assert_eq!(
                primary_from_vk(VK_SCROLL.0 as u32).as_deref(),
                Some("ScrollLock")
            );
        }

        #[test]
        fn scroll_lock_side_combo_pairs_edges_and_ignores_repeat() {
            let primary = primary_from_vk(VK_SCROLL.0 as u32).unwrap();
            let mut state = SideAwareComboState::new(ShortcutBinding {
                primary: "ScrollLock".into(),
                modifiers: vec!["ctrl-right".into()],
            });
            state.set_side(SideModifier::CtrlLeft, true);
            assert_eq!(state.on_primary(&primary, true), None);
            state.set_side(SideModifier::CtrlLeft, false);
            state.set_side(SideModifier::CtrlRight, true);
            let press_id = match state.on_primary(&primary, true) {
                Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
                other => panic!("expected ScrollLock Pressed, got {other:?}"),
            };
            assert_eq!(state.on_primary(&primary, true), None);
            assert!(matches!(
                state.on_primary(&primary, false),
                Some(HotkeyEvent::Released { press_id: released_id, .. }) if released_id == press_id
            ));
            assert_eq!(state.on_primary(&primary, false), None);
            assert!(matches!(
                state.on_primary(&primary, true),
                Some(HotkeyEvent::Pressed { .. })
            ));
            assert!(matches!(
                state.on_modifier_release(SideModifier::CtrlRight),
                Some(HotkeyEvent::Released { .. })
            ));
            assert_eq!(state.on_primary(&primary, false), None);
        }

        #[test]
        fn ctrl_scroll_lock_cancel_edges_keep_their_physical_primary() {
            let primary = primary_from_vk(normalize_windows_vk(VK_CANCEL.0 as u32, 0x46, false))
                .expect("physical ScrollLock primary");
            assert_eq!(primary, "ScrollLock");

            for (modifier, required, other) in [
                ("ctrl-left", SideModifier::CtrlLeft, SideModifier::CtrlRight),
                (
                    "ctrl-right",
                    SideModifier::CtrlRight,
                    SideModifier::CtrlLeft,
                ),
            ] {
                for release_ctrl_first in [false, true] {
                    let mut state = SideAwareComboState::new(ShortcutBinding {
                        primary: "ScrollLock".into(),
                        modifiers: vec![modifier.into()],
                    });
                    state.on_modifier_press(other);
                    assert_eq!(state.on_primary(&primary, true), None);
                    assert_eq!(state.on_primary(&primary, false), None);
                    state.on_modifier_release(other);
                    state.on_modifier_press(required);
                    let press_id = match state.on_primary(&primary, true) {
                        Some(HotkeyEvent::Pressed { press_id, .. }) => press_id,
                        other => panic!("expected ScrollLock Pressed, got {other:?}"),
                    };
                    assert_eq!(state.on_primary(&primary, true), None);
                    let released = if release_ctrl_first {
                        state.on_modifier_release(required)
                    } else {
                        state.on_primary(&primary, false)
                    };
                    assert!(matches!(
                        released,
                        Some(HotkeyEvent::Released { press_id: released_id, .. })
                            if released_id == press_id
                    ));
                    let up = primary_from_vk(normalize_windows_vk(VK_SCROLL.0 as u32, 0x46, false))
                        .unwrap();
                    assert_eq!(state.on_primary(&up, false), None);
                    assert_eq!(state.on_modifier_release(required), None);
                }
            }
        }
    }
}

/// macOS virtual keycode → ShortcutBinding.primary (US ANSI layout).
pub(crate) fn macos_keycode_to_primary(keycode: i64) -> Option<&'static str> {
    match keycode {
        0 => Some("A"),
        1 => Some("S"),
        2 => Some("D"),
        3 => Some("F"),
        4 => Some("H"),
        5 => Some("G"),
        6 => Some("Z"),
        7 => Some("X"),
        8 => Some("C"),
        9 => Some("V"),
        11 => Some("B"),
        12 => Some("Q"),
        13 => Some("W"),
        14 => Some("E"),
        15 => Some("R"),
        16 => Some("Y"),
        17 => Some("T"),
        31 => Some("O"),
        32 => Some("U"),
        34 => Some("I"),
        35 => Some("P"),
        37 => Some("L"),
        38 => Some("J"),
        40 => Some("K"),
        45 => Some("N"),
        46 => Some("M"),
        18 => Some("1"),
        19 => Some("2"),
        20 => Some("3"),
        21 => Some("4"),
        22 => Some("6"),
        23 => Some("5"),
        25 => Some("9"),
        26 => Some("7"),
        28 => Some("8"),
        29 => Some("0"),
        24 => Some("="),
        27 => Some("-"),
        30 => Some("]"),
        33 => Some("["),
        39 => Some("'"),
        41 => Some(";"),
        42 => Some("\\"),
        43 => Some(","),
        44 => Some("/"),
        47 => Some("."),
        50 => Some("`"),
        36 => Some("Enter"),
        48 => Some("Tab"),
        49 => Some("Space"),
        51 => Some("Backspace"),
        53 => Some("Escape"),
        117 => Some("Delete"),
        123 => Some("ArrowLeft"),
        124 => Some("ArrowRight"),
        125 => Some("ArrowDown"),
        126 => Some("ArrowUp"),
        122 => Some("F1"),
        120 => Some("F2"),
        99 => Some("F3"),
        118 => Some("F4"),
        96 => Some("F5"),
        97 => Some("F6"),
        98 => Some("F7"),
        100 => Some("F8"),
        101 => Some("F9"),
        109 => Some("F10"),
        103 => Some("F11"),
        111 => Some("F12"),
        105 => Some("F13"),
        107 => Some("F14"),
        113 => Some("F15"),
        106 => Some("F16"),
        64 => Some("F17"),
        79 => Some("F18"),
        80 => Some("F19"),
        90 => Some("F20"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub mod platform {
    use super::*;

    use std::os::raw::c_int;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceKeyState(state: c_int, key: u16) -> bool;
    }

    const COMBINED_SESSION: c_int = 1;

    const FLAG_MASK_SHIFT: u64 = 1 << 17;
    const FLAG_MASK_CONTROL: u64 = 1 << 18;
    const FLAG_MASK_ALTERNATE: u64 = 1 << 19;
    const FLAG_MASK_COMMAND: u64 = 1 << 20;

    pub fn dispatch_keycode(keycode: i64, flags_changed: bool, flags: u64, pressed: bool) -> bool {
        if flags_changed {
            if let Some(side) = side_from_keycode(keycode) {
                let down = match resolve_side_pressed_from_flags(keycode, flags) {
                    Some(down) => down,
                    None => keycode_is_down(keycode),
                };
                handle_side_modifier(side, down);
            }
            return false;
        }

        if let Some(primary) = primary_from_keycode(keycode) {
            handle_primary_key(&primary, pressed);
        }
        false
    }

    fn class_mask_for_keycode(keycode: i64) -> Option<u64> {
        match keycode {
            55 | 54 => Some(FLAG_MASK_COMMAND),
            59 | 62 => Some(FLAG_MASK_CONTROL),
            58 | 61 => Some(FLAG_MASK_ALTERNATE),
            56 | 60 => Some(FLAG_MASK_SHIFT),
            _ => None,
        }
    }

    /// Classifies a `FLAGS_CHANGED` side-modifier event: `Some(false)` if class released, `None` to defer.
    pub(crate) fn resolve_side_pressed_from_flags(keycode: i64, flags: u64) -> Option<bool> {
        let mask = class_mask_for_keycode(keycode)?;
        if flags & mask == 0 {
            Some(false)
        } else {
            None
        }
    }

    pub(crate) fn keycode_is_down(keycode: i64) -> bool {
        unsafe { CGEventSourceKeyState(COMBINED_SESSION, keycode as u16) }
    }

    pub(crate) fn side_from_keycode(keycode: i64) -> Option<SideModifier> {
        match keycode {
            55 => Some(SideModifier::CmdLeft),
            54 => Some(SideModifier::CmdRight),
            59 => Some(SideModifier::CtrlLeft),
            62 => Some(SideModifier::CtrlRight),
            58 => Some(SideModifier::AltLeft),
            61 => Some(SideModifier::AltRight),
            56 => Some(SideModifier::ShiftLeft),
            60 => Some(SideModifier::ShiftRight),
            _ => None,
        }
    }

    fn primary_from_keycode(keycode: i64) -> Option<String> {
        super::macos_keycode_to_primary(keycode).map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_ctrl_scroll_lock_normalizes_cancel_but_preserves_other_keys() {
        assert_eq!(normalize_windows_vk(0x03, 0x46, false), 0x91);
        assert_eq!(normalize_windows_vk(0x91, 0x46, false), 0x91);
        assert_eq!(normalize_windows_vk(0x03, 0x46, true), 0x03);
        assert_eq!(normalize_windows_vk(0x03, 0, false), 0x03);
        assert_eq!(normalize_windows_vk(0x03, 0x45, false), 0x03);
        assert_eq!(normalize_windows_vk(0x41, 0x46, false), 0x41);
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn restoring_live_side_binding_preserves_its_event_route() {
        let _monitor_guard = TEST_MONITOR_LOCK.blocking_lock();
        use std::sync::mpsc;
        let binding = ShortcutBinding {
            primary: "D".into(),
            modifiers: vec!["ctrl-right".into()],
        };
        let (tx, rx) = mpsc::channel();
        let (combo_tx, _combo_rx) = mpsc::channel();
        let monitor = SideAwareComboMonitor::start(binding.clone(), tx, combo_tx).unwrap();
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

    #[test]
    fn macos_keycode_2_is_d() {
        assert_eq!(macos_keycode_to_primary(2), Some("D"));
    }

    #[test]
    fn macos_keycode_us_ansi_samples() {
        assert_eq!(macos_keycode_to_primary(17), Some("T"));
        assert_eq!(macos_keycode_to_primary(11), Some("B"));
        assert_eq!(macos_keycode_to_primary(24), Some("="));
        assert_eq!(macos_keycode_to_primary(29), Some("0"));
        assert_eq!(macos_keycode_to_primary(44), Some("/"));
    }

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
            Some(HotkeyCombinedEdge { press_id: combined_id, .. }) if combined_id == press_id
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
