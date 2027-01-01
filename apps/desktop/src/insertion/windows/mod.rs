use crate::types::PasteShortcut;
use openless_core::text_delivery::clipboard_delivery;
pub(crate) mod owned_clipboard;
fn windows_paste_vks(shortcut: PasteShortcut) -> (&'static [u16], u16, bool) {
    const VK_SHIFT_CODE: u16 = 0x10;
    const VK_CONTROL_CODE: u16 = 0x11;
    const VK_INSERT_CODE: u16 = 0x2D;
    const VK_V_CODE: u16 = 0x56;
    match shortcut {
        PasteShortcut::CtrlV => (&[VK_CONTROL_CODE], VK_V_CODE, false),
        PasteShortcut::CtrlShiftV => (&[VK_CONTROL_CODE, VK_SHIFT_CODE], VK_V_CODE, false),
        PasteShortcut::ShiftInsert => (&[VK_SHIFT_CODE], VK_INSERT_CODE, true),
    }
}

fn windows_key_input(
    vk: u16,
    extended: bool,
    key_up: bool,
) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    };
    const KEYEVENTF_EXTENDED: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0x0001);

    let mut flags = KEYBD_EVENT_FLAGS(0);
    if extended {
        flags |= KEYEVENTF_EXTENDED;
    }
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn wait_for_windows_modifiers_clear(max_wait: std::time::Duration) {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    const MODIFIER_VKS: [i32; 11] = [
        0x10, 0xA0, 0xA1, // Shift, LShift, RShift
        0x11, 0xA2, 0xA3, // Control, LCtrl, RCtrl
        0x12, 0xA4, 0xA5, // Menu/Alt, LAlt, RAlt
        0x5B, 0x5C, // LWin, RWin
    ];
    let deadline = std::time::Instant::now() + max_wait;
    while std::time::Instant::now() < deadline {
        let any_down = MODIFIER_VKS
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk) < 0 });
        if !any_down {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn release_conflicting_windows_modifiers(allowed_vks: &[u16]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SendInput, INPUT};

    const CONFLICT_CANDIDATES: [(u16, bool); 6] = [
        (0xA4, false), // VK_LMENU
        (0xA5, true),  // VK_RMENU
        (0xA0, false), // VK_LSHIFT
        (0xA1, true),  // VK_RSHIFT
        (0x5B, true),  // VK_LWIN
        (0x5C, true),  // VK_RWIN
    ];
    let allow_shift = allowed_vks.contains(&0x10);
    let mut releases = Vec::new();
    for (vk, extended) in CONFLICT_CANDIDATES {
        if allow_shift && (vk == 0xA0 || vk == 0xA1) {
            continue;
        }
        if unsafe { GetAsyncKeyState(vk as i32) < 0 } {
            releases.push(windows_key_input(vk, extended, true));
        }
    }
    if !releases.is_empty() {
        let _ = unsafe { SendInput(&releases, std::mem::size_of::<INPUT>() as i32) };
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(crate) fn copy_selection(current: impl FnOnce() -> bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    const VK_CONTROL_CODE: u16 = 0x11;
    const VK_C_CODE: u16 = 0x43;

    wait_for_windows_modifiers_clear(std::time::Duration::from_millis(160));
    release_conflicting_windows_modifiers(&[VK_CONTROL_CODE]);

    let inputs = [
        windows_key_input(VK_CONTROL_CODE, false, false),
        windows_key_input(VK_C_CODE, false, false),
        windows_key_input(VK_C_CODE, false, true),
        windows_key_input(VK_CONTROL_CODE, false, true),
    ];
    if !current() {
        return false;
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == inputs.len() {
        return true;
    }
    let os_error = std::io::Error::last_os_error();
    log::warn!(
        "[insertion] Windows SendInput copy sent {sent}/{} events: {os_error}",
        inputs.len()
    );
    if sent > 0 {
        let release = [windows_key_input(VK_CONTROL_CODE, false, true)];
        let _ = unsafe { SendInput(&release, std::mem::size_of::<INPUT>() as i32) };
    }
    false
}

pub(super) fn prepare_paste(shortcut: PasteShortcut) {
    release_conflicting_windows_modifiers(windows_paste_vks(shortcut).0);
}

// No waits here: the caller just verified the selection, cancellation and clipboard lease.
pub(super) fn paste(
    shortcut: PasteShortcut,
    current: impl FnOnce() -> bool,
) -> Result<(), clipboard_delivery::DispatchError> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    let (modifiers, primary, primary_extended) = windows_paste_vks(shortcut);

    let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
    for &modifier in modifiers {
        inputs.push(windows_key_input(modifier, false, false));
    }
    inputs.push(windows_key_input(primary, primary_extended, false));
    inputs.push(windows_key_input(primary, primary_extended, true));
    for &modifier in modifiers.iter().rev() {
        inputs.push(windows_key_input(modifier, false, true));
    }

    if !current() {
        return Err(clipboard_delivery::DispatchError::NotSent);
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == inputs.len() {
        return Ok(());
    }
    let os_error = std::io::Error::last_os_error();
    log::warn!(
        "[insertion] Windows SendInput paste sent {sent}/{} events (shortcut={shortcut:?}): {os_error}",
        inputs.len()
    );
    if sent == 0 {
        return Err(clipboard_delivery::DispatchError::NotSent);
    }
    let releases: Vec<INPUT> = modifiers
        .iter()
        .rev()
        .map(|&modifier| windows_key_input(modifier, false, true))
        .collect();
    if !releases.is_empty() {
        let _ = unsafe { SendInput(&releases, std::mem::size_of::<INPUT>() as i32) };
    }
    Err(clipboard_delivery::DispatchError::OutcomeUnknown)
}

fn any_windows_modifier_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    const MODIFIER_VKS: [i32; 11] = [
        0x10, 0xA0, 0xA1, // Shift, LShift, RShift
        0x11, 0xA2, 0xA3, // Control, LCtrl, RCtrl
        0x12, 0xA4, 0xA5, // Menu/Alt, LAlt, RAlt
        0x5B, 0x5C, // LWin, RWin
    ];
    MODIFIER_VKS
        .iter()
        .any(|&vk| unsafe { GetAsyncKeyState(vk) < 0 })
}

pub(crate) fn send_return(
    still_current: impl FnOnce() -> bool,
) -> Result<(), clipboard_delivery::DispatchError> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    const VK_RETURN_CODE: u16 = 0x0D;
    if any_windows_modifier_down() {
        log::info!("[insertion] skipping Windows post-insert Return while modifier key is held");
        return Err(clipboard_delivery::DispatchError::NotSent);
    }
    if !still_current() {
        log::info!(
            "[insertion] skipping Windows post-insert Return because target/session guard failed"
        );
        return Err(clipboard_delivery::DispatchError::NotSent);
    }

    let inputs = [
        windows_key_input(VK_RETURN_CODE, false, false),
        windows_key_input(VK_RETURN_CODE, false, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == inputs.len() {
        return Ok(());
    }
    let os_error = std::io::Error::last_os_error();
    log::warn!(
        "[insertion] Windows SendInput return sent {sent}/{} events: {os_error}",
        inputs.len()
    );
    if sent == 0 {
        return Err(clipboard_delivery::DispatchError::NotSent);
    }
    let release = [windows_key_input(VK_RETURN_CODE, false, true)];
    let _ = unsafe { SendInput(&release, std::mem::size_of::<INPUT>() as i32) };
    Err(clipboard_delivery::DispatchError::OutcomeUnknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_paste_vks_match_configured_shortcut() {
        assert_eq!(
            windows_paste_vks(PasteShortcut::CtrlV),
            (&[0x11][..], 0x56, false)
        );
        assert_eq!(
            windows_paste_vks(PasteShortcut::CtrlShiftV),
            (&[0x11, 0x10][..], 0x56, false)
        );
        assert_eq!(
            windows_paste_vks(PasteShortcut::ShiftInsert),
            (&[0x10][..], 0x2D, true)
        );
    }
}
