use crate::types::{InsertStatus, PasteShortcut};
use openless_desktop_host::insertion::clipboard_delivery;
pub(crate) mod owned_clipboard;

impl crate::insertion::TextInserter {
    pub fn insert_via_unicode_keystrokes(
        &self,
        text: &str,
        options: crate::unicode_keystroke::WindowsSendInputOptions,
    ) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        map_sendinput_type_result(
            text,
            crate::unicode_keystroke::type_unicode_chunk_with_options(text, options),
        )
    }
}

fn map_sendinput_type_result(
    text: &str,
    result: Result<usize, crate::unicode_keystroke::TypeError>,
) -> InsertStatus {
    let expected = crate::unicode_keystroke::expected_sendinput_typed_chars(text);
    match result {
        Ok(typed_chars) if typed_chars == expected => InsertStatus::Inserted,
        Ok(0) if expected > 0 => {
            log::warn!("[insertion] Unicode SendInput typed 0/{expected} chars");
            InsertStatus::Failed
        }
        Ok(typed_chars) => {
            log::warn!("[insertion] Unicode SendInput typed only {typed_chars}/{expected} chars");
            InsertStatus::PasteSent
        }
        Err(err) if err.typed_chars() == 0 => {
            log::warn!("[insertion] Unicode SendInput failed before typing any chars: {err}");
            InsertStatus::Failed
        }
        Err(err) => {
            log::warn!(
                "[insertion] Unicode SendInput failed after {} chars: {err}",
                err.typed_chars()
            );
            InsertStatus::PasteSent
        }
    }
}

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

pub(crate) fn copy_selection() -> bool {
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

pub(crate) fn paste(shortcut: PasteShortcut) -> Result<(), clipboard_delivery::DispatchError> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    let (modifiers, primary, primary_extended) = windows_paste_vks(shortcut);
    release_conflicting_windows_modifiers(modifiers);

    let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
    for &modifier in modifiers {
        inputs.push(windows_key_input(modifier, false, false));
    }
    inputs.push(windows_key_input(primary, primary_extended, false));
    inputs.push(windows_key_input(primary, primary_extended, true));
    for &modifier in modifiers.iter().rev() {
        inputs.push(windows_key_input(modifier, false, true));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crlf_sendinput_success_uses_expected_typed_count() {
        let text = "a\r\nb";
        let expected = crate::unicode_keystroke::expected_sendinput_typed_chars(text);
        let status = map_sendinput_type_result(text, Ok(expected));
        assert_eq!(status, InsertStatus::Inserted);
        assert_eq!(expected, 4);
    }

    #[test]
    fn crlf_sendinput_partial_mismatch_remains_uncertain() {
        let text = "a\r\nb";
        let expected = crate::unicode_keystroke::expected_sendinput_typed_chars(text);
        let mismatched = 3;
        assert_ne!(mismatched, expected);
        let status = map_sendinput_type_result(text, Ok(mismatched));
        assert_eq!(status, InsertStatus::PasteSent);
    }

    #[test]
    fn sendinput_zero_chars_failure_returns_failed() {
        let text = "hello";
        assert_eq!(map_sendinput_type_result(text, Ok(0)), InsertStatus::Failed);
        assert_eq!(
            map_sendinput_type_result(
                text,
                Err(crate::unicode_keystroke::TypeError::SendInputFailed(
                    "blocked".into()
                )),
            ),
            InsertStatus::Failed
        );
    }

    #[test]
    fn sendinput_partial_error_remains_uncertain() {
        let text = "hello";
        assert_eq!(
            map_sendinput_type_result(
                text,
                Err(crate::unicode_keystroke::TypeError::Partial {
                    typed_chars: 2,
                    source: Box::new(crate::unicode_keystroke::TypeError::SendInputFailed(
                        "interrupted".into()
                    )),
                }),
            ),
            InsertStatus::PasteSent
        );
    }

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
