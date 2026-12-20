#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[cfg(target_os = "macos")]
mod macos {
    use super::SideModifier;

    const FLAG_MASK_SHIFT: u64 = 1 << 17;
    const FLAG_MASK_CONTROL: u64 = 1 << 18;
    const FLAG_MASK_ALTERNATE: u64 = 1 << 19;
    const FLAG_MASK_COMMAND: u64 = 1 << 20;

    pub fn macos_keycode_to_primary(keycode: i64) -> Option<&'static str> {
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

    pub fn resolve_side_pressed_from_flags(keycode: i64, flags: u64) -> Option<bool> {
        let mask = match keycode {
            55 | 54 => FLAG_MASK_COMMAND,
            59 | 62 => FLAG_MASK_CONTROL,
            58 | 61 => FLAG_MASK_ALTERNATE,
            56 | 60 => FLAG_MASK_SHIFT,
            _ => return None,
        };
        if flags & mask == 0 {
            Some(false)
        } else {
            None
        }
    }

    pub fn side_from_keycode(keycode: i64) -> Option<SideModifier> {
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
}

#[cfg(target_os = "macos")]
pub use macos::{macos_keycode_to_primary, resolve_side_pressed_from_flags, side_from_keycode};

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::SideModifier;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F13,
        VK_F14, VK_F15, VK_F16, VK_F17, VK_F18, VK_F19, VK_F2, VK_F20, VK_F3, VK_F4, VK_F5, VK_F6,
        VK_F7, VK_F8, VK_F9, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT,
        VK_LWIN, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
        VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_RCONTROL, VK_RETURN, VK_RIGHT,
        VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SPACE, VK_TAB, VK_UP,
    };

    pub fn normalize_windows_vk(vk_code: u32, scan_code: u32, extended: bool) -> u32 {
        if vk_code == 0x03 && scan_code == 0x46 && !extended {
            0x91
        } else {
            vk_code
        }
    }

    pub fn side_from_vk(vk_code: u32) -> Option<SideModifier> {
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

    pub fn primary_from_vk(vk_code: u32) -> Option<String> {
        if (0x41..=0x5A).contains(&vk_code) {
            return Some(char::from(vk_code as u8).to_string());
        }
        if (0x30..=0x39).contains(&vk_code) {
            return Some(char::from(vk_code as u8).to_string());
        }
        let value = match vk_code {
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
        Some(value.to_string())
    }
}

#[cfg(target_os = "windows")]
pub use windows_impl::{normalize_windows_vk, primary_from_vk, side_from_vk};

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_common_keycodes_remain_stable() {
        assert_eq!(super::macos_keycode_to_primary(2), Some("D"));
        assert_eq!(super::macos_keycode_to_primary(105), Some("F13"));
        assert_eq!(
            super::side_from_keycode(62),
            Some(super::SideModifier::CtrlRight)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_scroll_lock_normalization_remains_stable() {
        assert_eq!(super::normalize_windows_vk(0x03, 0x46, false), 0x91);
        assert_eq!(super::normalize_windows_vk(0x03, 0x46, true), 0x03);
        assert_eq!(super::primary_from_vk(0x91).as_deref(), Some("ScrollLock"));
    }
}
