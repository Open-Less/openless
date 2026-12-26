use crate::types::PasteShortcut;
use openless_desktop_host::insertion::clipboard_delivery::DispatchError;
pub(crate) mod owned_clipboard;

/// None means no clipboard write or paste was attempted, so the caller may
/// safely try the original AX caret. Never retry an uncertain dispatch.
pub(crate) fn paste_dictation(
    text: &str,
    restore: bool,
    shortcut: PasteShortcut,
    current: impl FnMut() -> bool,
) -> Option<super::clipboard_delivery::PasteDeliveryResult> {
    let mut clipboard = super::NativeClipboardDelivery::new(shortcut);
    let result = super::clipboard_delivery::insert_with_certainty(
        &mut clipboard, text, restore, None, current,
    );
    (!clipboard.backup_unavailable).then_some(result)
}

pub(crate) fn paste_materials(
    parts: &[openless_core::dictation_references::DeliveryPart],
    restore: bool,
    shortcut: PasteShortcut,
    target: impl super::material_delivery::MaterialTarget,
) -> Option<crate::types::InsertStatus> {
    let mut clipboard = super::NativeClipboardDelivery::new(shortcut);
    let status = super::material_delivery::deliver(&mut clipboard, parts, restore, target);
    (!clipboard.backup_unavailable).then_some(status)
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

fn can_post_to_front_app() -> bool {
    let (_, bundle_id) = crate::selection::current_front_app_parts();
    crate::permissions::accessibility_allows(bundle_id.as_deref())
        && crate::permissions::can_post_events()
}

fn simulate_copy() -> Result<(), String> {
    simulate_macos_paste_with(
        can_post_to_front_app(),
        crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        macos::post_cmd_c,
    )
}

fn simulate_paste() -> Result<(), String> {
    simulate_macos_paste_with(
        can_post_to_front_app(),
        crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        macos::post_cmd_v,
    )
}

pub(crate) fn send_return() -> Result<(), String> {
    simulate_macos_paste_with(
        can_post_to_front_app(),
        crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        macos::post_return,
    )
}

mod macos {
    use crate::event_tap::{
        CFRelease, CGEventCreateKeyboardEvent, CGEventPost, CGEventSetFlags, CGEventSourceCreate,
        CGEventSourceFlagsState, CgEventFlags, CgEventSourceStateId, CgEventTapLocation, CgKeyCode,
    };
    use std::ffi::c_void;

    const KCG_HID_EVENT_TAP: CgEventTapLocation = 0;
    const KCG_EVENT_SOURCE_STATE_PRIVATE: CgEventSourceStateId = -1;
    const KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CgEventSourceStateId = 1;
    const KCG_EVENT_FLAG_MASK_SHIFT: CgEventFlags = 0x0002_0000;
    const KCG_EVENT_FLAG_MASK_CONTROL: CgEventFlags = 0x0004_0000;
    const KCG_EVENT_FLAG_MASK_ALTERNATE: CgEventFlags = 0x0008_0000;
    const KCG_EVENT_FLAG_MASK_COMMAND: CgEventFlags = 0x0010_0000;
    const MODIFIER_MASK: CgEventFlags = KCG_EVENT_FLAG_MASK_SHIFT
        | KCG_EVENT_FLAG_MASK_CONTROL
        | KCG_EVENT_FLAG_MASK_ALTERNATE
        | KCG_EVENT_FLAG_MASK_COMMAND;
    const KEY_C: CgKeyCode = 8;
    const KEY_V: CgKeyCode = 9;
    const KEY_RETURN: CgKeyCode = 36;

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

    fn post_cmd_key(key: CgKeyCode) -> Result<(), String> {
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

    pub fn post_return() -> Result<(), String> {
        unsafe {
            let source = CGEventSourceCreate(KCG_EVENT_SOURCE_STATE_PRIVATE);
            let down = CGEventCreateKeyboardEvent(source, KEY_RETURN, true);
            let up = CGEventCreateKeyboardEvent(source, KEY_RETURN, false);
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
            CGEventSetFlags(down, 0);
            CGEventSetFlags(up, 0);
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
}

pub(crate) fn copy_selection() -> bool {
    simulate_copy().is_ok()
}

pub(crate) fn paste(_: PasteShortcut) -> Result<(), DispatchError> {
    simulate_paste().map_err(|error| {
        log::warn!("[insertion] simulated paste failed: {error}");
        DispatchError::NotSent
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
