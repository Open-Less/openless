use crate::types::{InsertStatus, PasteShortcut};

pub(crate) use openless_desktop_host::insertion::clipboard_delivery;
pub(crate) use openless_desktop_host::insertion::material_delivery;
#[path = "insertion/owned_clipboard.rs"]
pub(crate) mod owned_clipboard;

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    copy_text_to_clipboard_guarded(text, || true)
        .map(|_| ())
        .map_err(|error| {
            log::warn!("[insertion] clipboard write failed: {error}");
            "clipboard write failed".to_string()
        })
}

pub(crate) fn clipboard_sequence() -> Option<u64> {
    {
        Some(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() } as u64)
    }
}

pub struct TextInserter;

impl TextInserter {
    pub(crate) fn insert_materials(
        &self,
        parts: &[openless_core::dictation_references::DeliveryPart],
        restore: bool,
        shortcut: PasteShortcut,
        target: impl material_delivery::MaterialTarget,
    ) -> InsertStatus {
        let Ok(mut clipboard) = NativeClipboardDelivery::new(shortcut) else { return InsertStatus::Failed; };
        material_delivery::deliver(&mut clipboard, parts, restore, target)
    }
    pub fn new() -> Self {
        Self
    }

    pub(crate) fn insert_guarded(
        &self,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        expected_clipboard: Option<u64>,
        still_current: impl FnMut() -> bool,
    ) -> InsertStatus {
        let mut clipboard = match NativeClipboardDelivery::new(shortcut) {
            Ok(clipboard) => clipboard,
            Err(error) => {
                log::warn!("clipboard preparation failed: {error}");
                return InsertStatus::Failed;
            }
        };
        clipboard_delivery::insert_with(
            &mut clipboard,
            text,
            restore,
            expected_clipboard,
            still_current,
        )
    }

    #[cfg(test)]
    pub fn insert(
        &self,
        text: &str,
        restore_clipboard_after_paste: bool,
        paste_shortcut: PasteShortcut,
    ) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        insert_with_clipboard_restore(text, restore_clipboard_after_paste, paste_shortcut)
    }

    #[cfg(test)]
    pub fn insert_via_clipboard_fallback(
        &self,
        text: &str,
        restore_clipboard_after_paste: bool,
        paste_shortcut: PasteShortcut,
    ) -> InsertStatus {
        self.insert_via_clipboard_fallback_guarded(
            text,
            restore_clipboard_after_paste,
            paste_shortcut,
            || true,
        )
    }

    pub(crate) fn insert_via_clipboard_fallback_guarded(
        &self,
        text: &str,
        restore_clipboard_after_paste: bool,
        paste_shortcut: PasteShortcut,
        still_current: impl FnMut() -> bool,
    ) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        self.insert_guarded(
            text,
            restore_clipboard_after_paste,
            paste_shortcut,
            None,
            still_current,
        )
    }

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

    pub fn copy_fallback(&self, text: &str) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        if copy_text_to_clipboard(text).is_ok() {
            InsertStatus::CopiedFallback
        } else {
            InsertStatus::Failed
        }
    }
}

impl Default for TextInserter {
    fn default() -> Self {
        Self::new()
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

struct NativeClipboardDelivery {
    clipboard: arboard::Clipboard,
    shortcut: PasteShortcut,
    receipt: Option<owned_clipboard::Receipt>,
}

impl material_delivery::MaterialClipboard for NativeClipboardDelivery {
    fn set_image(&mut self, path: &std::path::Path) -> Result<(), String> {
        let own_write = crate::dictation_references::self_write();
        let receipt = owned_clipboard::write_image(path)?;
        own_write.commit_revision(Some(receipt.revision));
        self.receipt = Some(receipt);
        Ok(())
    }
}

impl NativeClipboardDelivery {
    fn new(shortcut: PasteShortcut) -> Result<Self, String> {
        Ok(Self {
            clipboard: arboard::Clipboard::new().map_err(|error| error.to_string())?,
            shortcut,
            receipt: None,
        })
    }
}

impl clipboard_delivery::ClipboardDelivery for NativeClipboardDelivery {
    fn text(&mut self) -> Result<Option<String>, String> {
        for attempt in 0..3 {
            match self.clipboard.get_text() {
                Ok(text) => return Ok(Some(text)),
                Err(arboard::Error::ContentNotAvailable) => return Ok(None),
                Err(arboard::Error::ClipboardOccupied) if attempt < 2 => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("clipboard occupied".into())
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        clipboard_delivery::ClipboardDelivery::set_text_if_revision(self, text, None)?.then_some(()).ok_or_else(|| "clipboard ownership changed".into())
    }
    fn set_text_if_revision(&mut self, text: &str, expected: Option<u64>) -> Result<bool, String> {
        let own_write = crate::dictation_references::self_write();
        {
            let receipt = match owned_clipboard::write_text(text, expected) {
                Ok(receipt) => receipt,
                Err(_) if expected.is_some() && expected != clipboard_sequence() => return Ok(false),
                Err(error) => return Err(error),
            };
            own_write.commit_revision(Some(receipt.revision));
            self.receipt = Some(receipt);
            Ok(true)
        }
    }

    fn owned_sequence(&self) -> Option<u64> {
        self.receipt.as_ref().map(|r| r.revision)
    }
    fn owns_write(&mut self, revision: Option<u64>) -> bool {
        self.receipt
            .as_ref()
            .is_some_and(|r| Some(r.revision) == revision && owned_clipboard::owns(r))
    }

    fn sequence(&self) -> Option<u64> {
        clipboard_sequence()
    }

    fn paste(&mut self) -> Result<(), clipboard_delivery::DispatchError> {
        simulate_windows_paste(self.shortcut)
    }

    fn wait_for_consumption(&mut self) {
        std::thread::sleep(std::time::Duration::from_millis(750));
    }
}

pub(crate) fn copy_text_to_clipboard_guarded(
    text: &str,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<u64>, String> {
    {
        clipboard_delivery::copy_with(
            &mut NativeClipboardDelivery::new(PasteShortcut::CtrlV)?,
            text,
            still_current,
        )
    }
}

pub(crate) fn copy_text_to_clipboard_if_current(
    text: &str,
    expected: Option<u64>,
    still_current: impl FnOnce() -> bool,
) -> Result<bool, String> {
    clipboard_delivery::copy_if_current_with(
        &mut NativeClipboardDelivery::new(PasteShortcut::CtrlV)?,
        text,
        expected,
        still_current,
    )
}

#[cfg(test)]
fn insert_with_clipboard_restore(
    text: &str,
    restore_clipboard_after_paste: bool,
    paste_shortcut: PasteShortcut,
) -> InsertStatus {
    TextInserter::new().insert_guarded(
        text,
        restore_clipboard_after_paste,
        paste_shortcut,
        None,
        || true,
    )
}

#[cfg(test)]
pub(crate) fn clipboard_revision_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected.is_some() && expected == current
}

#[cfg(test)]
fn paste_keys(shortcut: PasteShortcut) -> (Vec<enigo::Key>, enigo::Key) {
    use enigo::Key;
    match shortcut {
        PasteShortcut::CtrlV => (vec![Key::Control], Key::Unicode('v')),
        PasteShortcut::CtrlShiftV => (vec![Key::Control, Key::Shift], Key::Unicode('v')),
        PasteShortcut::ShiftInsert => (vec![Key::Shift], Key::Insert),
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

fn simulate_windows_copy() -> bool {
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

struct WindowsSelectionClipboardCapture {
    clipboard: arboard::Clipboard,
    restored_sequence: Option<u64>,
}

impl WindowsSelectionClipboardCapture {
    fn new() -> Result<Self, String> {
        Ok(Self {
            clipboard: arboard::Clipboard::new().map_err(|error| error.to_string())?,
            restored_sequence: None,
        })
    }

    fn read_text_with_retry(&mut self) -> Result<Option<String>, String> {
        for attempt in 0..5 {
            match self.clipboard.get_text() {
                Ok(text) => return Ok(Some(text)),
                Err(arboard::Error::ContentNotAvailable) => return Ok(None),
                Err(arboard::Error::ClipboardOccupied) if attempt < 4 => {
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("clipboard occupied".into())
    }
}

impl openless_desktop_host::selection::clipboard_capture::ClipboardCapture
    for WindowsSelectionClipboardCapture
{
    type Error = String;

    fn backup_text(&mut self) -> Result<Option<String>, Self::Error> {
        self.read_text_with_retry()
    }

    fn copy_selection(
        &mut self,
    ) -> (
        bool,
        openless_desktop_host::selection::clipboard_capture::ClipboardPollOutcome,
        u64,
    ) {
        use openless_desktop_host::selection::clipboard_capture::ClipboardPollOutcome;

        let before = self.sequence();
        if !simulate_windows_copy() {
            return (false, ClipboardPollOutcome::Unchanged, before);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(220);
        while std::time::Instant::now() < deadline {
            let current = self.sequence();
            if current != before {
                return match self.read_text_with_retry() {
                    Ok(Some(text)) if !text.is_empty() => {
                        (true, ClipboardPollOutcome::Captured(text), current)
                    }
                    _ => (true, ClipboardPollOutcome::Unreadable, current),
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        (true, ClipboardPollOutcome::Unchanged, before)
    }

    fn sequence(&self) -> u64 {
        clipboard_sequence().unwrap_or(0)
    }

    fn restore_text(&mut self, text: &str) {
        if let Ok(receipt) = owned_clipboard::write_text(text, None) {
            crate::dictation_references::self_write().commit_revision(Some(receipt.revision));
        }
    }

    fn restore_text_if_current(&mut self, text: &str, expected: u64) -> bool {
        match owned_clipboard::write_text(text, Some(expected)) {
            Ok(receipt) => {
                crate::dictation_references::self_write().commit_revision(Some(receipt.revision));
                self.restored_sequence = Some(receipt.revision);
                true
            }
            Err(_) => false,
        }
    }
}

pub(crate) fn capture_selection_via_clipboard_with_receipt() -> Result<(Option<String>, Option<u64>), String> {
    use openless_desktop_host::selection::clipboard_capture::{
        capture_with_restore, ClipboardPollOutcome,
    };

    let _delivery = clipboard_delivery::lock();
    let mut capture = WindowsSelectionClipboardCapture::new()?;
    let (post_ok, outcome) = capture_with_restore(&mut capture)?;
    if !post_ok {
        return Err("failed to dispatch copy shortcut".into());
    }
    let text = match outcome {
        ClipboardPollOutcome::Captured(text) if !text.is_empty() => Some(text),
        _ => None,
    };
    Ok((text, capture.restored_sequence))
}

pub(crate) fn capture_selection_via_clipboard() -> Result<Option<String>, String> {
    capture_selection_via_clipboard_with_receipt().map(|(text, _)| text)
}

fn simulate_windows_paste(shortcut: PasteShortcut) -> Result<(), clipboard_delivery::DispatchError> {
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
    fn paste_keys_match_configured_shortcut() {
        use enigo::Key;

        let (mods, primary) = paste_keys(PasteShortcut::CtrlV);
        assert_eq!(mods.len(), 1);
        assert!(matches!(mods[0], Key::Control));
        assert!(matches!(primary, Key::Unicode('v')));

        let (mods, primary) = paste_keys(PasteShortcut::CtrlShiftV);
        assert_eq!(mods.len(), 2);
        assert!(matches!(mods[0], Key::Control));
        assert!(matches!(mods[1], Key::Shift));
        assert!(matches!(primary, Key::Unicode('v')));

        let (mods, primary) = paste_keys(PasteShortcut::ShiftInsert);
        assert_eq!(mods.len(), 1);
        assert!(matches!(mods[0], Key::Shift));
        assert!(matches!(primary, Key::Insert));
    }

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

    #[test]
    fn empty_insertions_never_touch_clipboard_or_paste_path() {
        let inserter = TextInserter::new();

        assert_eq!(
            inserter.insert("", true, PasteShortcut::CtrlV),
            InsertStatus::CopiedFallback
        );
        {
            assert_eq!(
                inserter.insert_via_clipboard_fallback("", true, PasteShortcut::CtrlV),
                InsertStatus::CopiedFallback
            );
        }
        assert_eq!(inserter.copy_fallback(""), InsertStatus::CopiedFallback);
    }

    #[test]
    fn clipboard_ownership_rejects_a_new_copy_even_when_text_is_identical() {
        assert!(clipboard_revision_matches(Some(11), Some(11)));
        assert!(!clipboard_revision_matches(Some(11), Some(12)));
        assert!(!clipboard_revision_matches(None, None));
    }

    #[test]
    fn clipboard_fallback_guard_never_pastes_when_window_changes_inside_transaction() {
        struct FakeClipboard {
            text: Option<String>,
            seq: u64,
            paste_calls: usize,
        }
        impl clipboard_delivery::ClipboardDelivery for FakeClipboard {
            fn text(&mut self) -> Result<Option<String>, String> {
                Ok(self.text.clone())
            }
            fn set_text(&mut self, text: &str) -> Result<(), String> {
                self.text = Some(text.to_string());
                self.seq += 1;
                Ok(())
            }
            fn sequence(&self) -> Option<u64> {
                Some(self.seq)
            }
            fn paste(&mut self) -> Result<(), clipboard_delivery::DispatchError> {
                self.paste_calls += 1;
                Ok(())
            }
            fn wait_for_consumption(&mut self) {}
        }

        let mut board = FakeClipboard {
            text: Some("before".into()),
            seq: 1,
            paste_calls: 0,
        };
        let mut checks = 0usize;
        let status = clipboard_delivery::insert_with(&mut board, "hello", true, None, || {
            checks += 1;
            checks == 1
        });
        assert_eq!(status, InsertStatus::CopiedFallback);
        assert_eq!(board.paste_calls, 0);
        assert_eq!(board.text.as_deref(), Some("hello"));
    }

}
