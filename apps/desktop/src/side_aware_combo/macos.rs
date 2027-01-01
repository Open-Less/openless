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

use super::*;

use std::os::raw::c_int;

use crate::event_tap::CGEventSourceKeyState;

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
