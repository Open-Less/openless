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

use super::*;

use openless_windows::shortcuts::primary_from_vk;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
};
#[cfg(test)]
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SCROLL;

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
                let up =
                    primary_from_vk(normalize_windows_vk(VK_SCROLL.0 as u32, 0x46, false)).unwrap();
                assert_eq!(state.on_primary(&up, false), None);
                assert_eq!(state.on_modifier_release(required), None);
            }
        }
    }
}
