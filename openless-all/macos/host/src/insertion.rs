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
        unsafe {
            use objc2::{
                msg_send,
                runtime::{AnyClass, AnyObject},
            };
            let cls = AnyClass::get("NSPasteboard")?;
            let board: *mut AnyObject = msg_send![cls, generalPasteboard];
            if board.is_null() {
                return None;
            }
            let count: isize = msg_send![board, changeCount];
            u64::try_from(count).ok()
        }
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
        let Ok(mut clipboard) = NativeClipboardDelivery::new(shortcut) else {
            return InsertStatus::Failed;
        };
        material_delivery::deliver(&mut clipboard, parts, restore, target)
    }
    pub fn new() -> Self {
        Self
    }

    #[allow(dead_code)]
    pub(crate) fn insert_confirmed(
        &self,
        text: &str,
        restore: bool,
        shortcut: PasteShortcut,
        confirm: impl FnOnce() -> bool,
    ) -> InsertStatus {
        let mut clipboard = match NativeClipboardDelivery::new(shortcut) {
            Ok(clipboard) => clipboard,
            Err(error) => {
                log::warn!("clipboard preparation failed: {error}");
                return InsertStatus::Failed;
            }
        };
        clipboard_delivery::insert_with_confirmation(
            &mut clipboard,
            text,
            restore,
            None,
            || true,
            Some(confirm),
        )
    }

    pub(crate) fn insert_selection_guarded(
        &self,
        text: &str,
        expected_clipboard: Option<u64>,
        still_current: impl FnMut() -> bool,
        confirm: impl FnOnce() -> bool,
    ) -> InsertStatus {
        let mut clipboard = match NativeClipboardDelivery::new(PasteShortcut::CtrlV) {
            Ok(clipboard) => clipboard,
            Err(_) => return InsertStatus::Failed,
        };
        clipboard_delivery::insert_with_confirmation(
            &mut clipboard,
            text,
            false,
            expected_clipboard,
            still_current,
            Some(confirm),
        )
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

    #[allow(dead_code)]
    pub fn insert(
        &self,
        text: &str,
        restore_clipboard_after_paste: bool,
        _paste_shortcut: PasteShortcut,
    ) -> InsertStatus {
        if text.is_empty() {
            return InsertStatus::CopiedFallback;
        }
        self.insert_guarded(
            text,
            restore_clipboard_after_paste,
            _paste_shortcut,
            None,
            || true,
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
        match self.clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        clipboard_delivery::ClipboardDelivery::set_text_if_revision(self, text, None)?
            .then_some(())
            .ok_or_else(|| "clipboard ownership changed".into())
    }
    fn set_text_if_revision(&mut self, text: &str, expected: Option<u64>) -> Result<bool, String> {
        let own_write = crate::dictation_references::self_write();

        {
            let receipt = match owned_clipboard::write_text(text, expected) {
                Ok(receipt) => receipt,
                Err(_) if expected.is_some() && expected != clipboard_sequence() => {
                    return Ok(false)
                }
                Err(error) => return Err(error),
            };
            own_write.commit_revision(Some(receipt.revision));
            self.receipt = Some(receipt);
            Ok(true)
        }
    }

    fn owned_sequence(&self) -> Option<u64> {
        {
            self.receipt.as_ref().map(|r| r.revision)
        }
    }
    fn owns_write(&mut self, revision: Option<u64>) -> bool {
        {
            self.receipt
                .as_ref()
                .is_some_and(|r| Some(r.revision) == revision && owned_clipboard::owns(r))
        }
    }

    fn sequence(&self) -> Option<u64> {
        clipboard_sequence()
    }

    fn paste(&mut self) -> Result<(), clipboard_delivery::DispatchError> {
        let result = {
            let _ = self.shortcut;
            simulate_paste()
        };

        result.map_err(|error| {
            log::warn!("[insertion] simulated paste failed: {error}");
            clipboard_delivery::DispatchError::NotSent
        })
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

#[allow(dead_code)]
pub(crate) fn clipboard_revision_matches(expected: Option<u64>, current: Option<u64>) -> bool {
    expected.is_some() && expected == current
}

fn simulate_macos_paste_with<P>(
    accessibility_granted: bool,
    secure_input_active: bool,
    post_cmd_v: P,
) -> Result<(), String>
where
    P: FnOnce() -> Result<(), String>,
{
    if !accessibility_granted {
        return Err("accessibility permission is not granted".into());
    }
    if secure_input_active {
        return Err("secure input is active".into());
    }
    post_cmd_v()
}

struct MacosSelectionClipboardCapture {
    clipboard: arboard::Clipboard,
    restored_sequence: Option<u64>,
}

impl MacosSelectionClipboardCapture {
    fn new() -> Result<Self, String> {
        Ok(Self {
            clipboard: arboard::Clipboard::new().map_err(|error| error.to_string())?,
            restored_sequence: None,
        })
    }

    fn read_text(&mut self) -> Result<Option<String>, String> {
        match self.clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

impl openless_desktop_host::selection::clipboard_capture::ClipboardCapture
    for MacosSelectionClipboardCapture
{
    type Error = String;

    fn backup_text(&mut self) -> Result<Option<String>, Self::Error> {
        self.read_text()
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
        if simulate_copy().is_err() {
            return (false, ClipboardPollOutcome::Unchanged, before);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(220);
        while std::time::Instant::now() < deadline {
            let current = self.sequence();
            if current != before {
                return match self.read_text() {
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
    let mut capture = MacosSelectionClipboardCapture::new()?;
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

fn simulate_copy() -> Result<(), String> {
    simulate_macos_paste_with(
        matches!(
            crate::permissions::check_accessibility(),
            crate::permissions::PermissionStatus::Granted
        ),
        crate::unicode_keystroke::is_secure_input_enabled(),
        macos::post_cmd_c,
    )
}

fn simulate_paste() -> Result<(), String> {
    simulate_macos_paste_with(
        matches!(
            crate::permissions::check_accessibility(),
            crate::permissions::PermissionStatus::Granted
        ),
        crate::unicode_keystroke::is_secure_input_enabled(),
        macos::post_cmd_v,
    )
}

mod macos {
    use std::ffi::c_void;

    #[repr(C)]
    struct OpaqueCGEvent(c_void);
    type CGEventRef = *mut OpaqueCGEvent;

    #[repr(C)]
    struct OpaqueCGEventSource(c_void);
    type CGEventSourceRef = *mut OpaqueCGEventSource;

    type CGEventTapLocation = u32;
    type CGEventSourceStateID = i32;
    type CGKeyCode = u16;
    type CGEventFlags = u64;

    const KCG_HID_EVENT_TAP: CGEventTapLocation = 0;
    const KCG_EVENT_SOURCE_STATE_PRIVATE: CGEventSourceStateID = -1;
    const KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CGEventSourceStateID = 1;
    const KCG_EVENT_FLAG_MASK_SHIFT: CGEventFlags = 0x0002_0000;
    const KCG_EVENT_FLAG_MASK_CONTROL: CGEventFlags = 0x0004_0000;
    const KCG_EVENT_FLAG_MASK_ALTERNATE: CGEventFlags = 0x0008_0000;
    const KCG_EVENT_FLAG_MASK_COMMAND: CGEventFlags = 0x0010_0000;
    const MODIFIER_MASK: CGEventFlags = KCG_EVENT_FLAG_MASK_SHIFT
        | KCG_EVENT_FLAG_MASK_CONTROL
        | KCG_EVENT_FLAG_MASK_ALTERNATE
        | KCG_EVENT_FLAG_MASK_COMMAND;
    const KEY_C: CGKeyCode = 8;
    const KEY_V: CGKeyCode = 9;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceCreate(state_id: CGEventSourceStateID) -> CGEventSourceRef;
        fn CGEventSourceFlagsState(state_id: CGEventSourceStateID) -> CGEventFlags;
        fn CGEventCreateKeyboardEvent(
            source: CGEventSourceRef,
            virtual_key: CGKeyCode,
            key_down: bool,
        ) -> CGEventRef;
        fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
        fn CGEventPost(tap: CGEventTapLocation, event: CGEventRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    fn wait_for_modifiers_clear(max_wait: std::time::Duration) {
        let deadline = std::time::Instant::now() + max_wait;
        while std::time::Instant::now() < deadline {
            let flags = unsafe { CGEventSourceFlagsState(KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE) };
            if (flags & MODIFIER_MASK) == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn post_cmd_key(key: CGKeyCode) -> Result<(), String> {
        unsafe {
            let source = CGEventSourceCreate(KCG_EVENT_SOURCE_STATE_PRIVATE);
            let down = CGEventCreateKeyboardEvent(source, key, true);
            let up = CGEventCreateKeyboardEvent(source, key, false);
            if down.is_null() || up.is_null() {
                if !source.is_null() {
                    CFRelease(source as *const c_void);
                }
                if !down.is_null() {
                    CFRelease(down as *const c_void);
                }
                if !up.is_null() {
                    CFRelease(up as *const c_void);
                }
                return Err("CGEventCreateKeyboardEvent returned null".into());
            }
            CGEventSetFlags(down, KCG_EVENT_FLAG_MASK_COMMAND);
            CGEventSetFlags(up, KCG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(KCG_HID_EVENT_TAP, down);
            CGEventPost(KCG_HID_EVENT_TAP, up);

            CFRelease(down as *const c_void);
            CFRelease(up as *const c_void);
            if !source.is_null() {
                CFRelease(source as *const c_void);
            }
        }
        Ok(())
    }

    pub fn post_cmd_c() -> Result<(), String> {
        wait_for_modifiers_clear(std::time::Duration::from_millis(180));
        post_cmd_key(KEY_C)
    }

    pub fn post_cmd_v() -> Result<(), String> {
        post_cmd_key(KEY_V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_insertions_never_touch_clipboard_or_paste_path() {
        let inserter = TextInserter::new();

        assert_eq!(
            inserter.insert("", true, PasteShortcut::CtrlV),
            InsertStatus::CopiedFallback
        );

        assert_eq!(inserter.copy_fallback(""), InsertStatus::CopiedFallback);
    }

    #[test]
    fn clipboard_ownership_rejects_a_new_copy_even_when_text_is_identical() {
        assert!(clipboard_revision_matches(Some(11), Some(11)));
        assert!(!clipboard_revision_matches(Some(11), Some(12)));
        assert!(!clipboard_revision_matches(None, None));
    }

    #[test]
    fn macos_paste_preflight_rejects_missing_accessibility_before_posting() {
        let mut posted = false;
        let result = simulate_macos_paste_with(false, false, || {
            posted = true;
            Ok(())
        });

        assert_eq!(
            result.unwrap_err(),
            "accessibility permission is not granted"
        );
        assert!(!posted);
    }

    #[test]
    fn macos_paste_preflight_rejects_secure_input_before_posting() {
        let mut posted = false;
        let result = simulate_macos_paste_with(true, true, || {
            posted = true;
            Ok(())
        });

        assert_eq!(result.unwrap_err(), "secure input is active");
        assert!(!posted);
    }

    #[test]
    fn macos_paste_preflight_posts_when_guards_are_clear() {
        let mut posted = false;
        let result = simulate_macos_paste_with(true, false, || {
            posted = true;
            Ok(())
        });

        assert_eq!(result, Ok(()));
        assert!(posted);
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
