use crate::types::PasteShortcut;
use openless_core::text_delivery::clipboard_delivery::DispatchError;
pub(crate) mod owned_clipboard;

fn post_return_when_allowed<P>(
    accessibility_granted: bool,
    secure_input_active: bool,
    post: P,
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
    post()
}

fn can_post_to_front_app() -> bool {
    let (_, bundle_id) = crate::selection::current_front_app_parts();
    crate::permissions::accessibility_allows(bundle_id.as_deref())
        && crate::permissions::can_post_events()
}

pub(crate) fn send_return(
    target: &crate::selection::SelectionInsertionTarget,
    current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let pid = crate::selection::process_for_target(target).ok_or("missing Return target")?;
    post_return_when_allowed(
        can_post_to_front_app(),
        crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        || macos::post_return(pid, current),
    )
}

mod macos {
    use crate::event_tap::{
        CFRelease, CGEventCreateKeyboardEvent, CGEventPost, CGEventPostToPid, CGEventSetFlags,
        CGEventSourceCreate, CGEventSourceFlagsState, CgEventFlags, CgEventSourceStateId,
        CgEventTapLocation, CgKeyCode,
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

    fn post_key(
        key: CgKeyCode,
        flags: CgEventFlags,
        pid: Option<i32>,
        current: impl FnOnce() -> bool,
    ) -> Result<(), String> {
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
            CGEventSetFlags(down, flags);
            CGEventSetFlags(up, flags);
            // Validate only after both events exist. A process change can no
            // longer redirect either half of this key pair to another app.
            let result = match pid {
                Some(pid) => {
                    if super::ready_to_post(pid, current, crate::selection::current_front_app_pid) {
                        CGEventPostToPid(pid, down);
                        CGEventPostToPid(pid, up);
                        Ok(())
                    } else {
                        Err("input changed before event delivery".into())
                    }
                }
                None => {
                    if current() {
                        CGEventPost(KCG_HID_EVENT_TAP, down);
                        CGEventPost(KCG_HID_EVENT_TAP, up);
                        Ok(())
                    } else {
                        Err("input changed before event delivery".into())
                    }
                }
            };
            CFRelease(down as *const c_void);
            CFRelease(up as *const c_void);
            if !source.is_null() {
                CFRelease(source as *const c_void);
            }
            result
        }
    }

    pub fn post_cmd_c(current: impl FnOnce() -> bool) -> Result<(), String> {
        wait_for_modifiers_clear(std::time::Duration::from_millis(180));
        post_key(KEY_C, KCG_EVENT_FLAG_MASK_COMMAND, None, current)
    }

    pub fn post_cmd_v(pid: Option<i32>, current: impl FnOnce() -> bool) -> Result<(), String> {
        post_key(KEY_V, KCG_EVENT_FLAG_MASK_COMMAND, pid, current)
    }

    pub fn post_return(pid: i32, current: impl FnOnce() -> bool) -> Result<(), String> {
        post_key(KEY_RETURN, 0, Some(pid), current)
    }
}

fn ready_to_post(
    pid: i32,
    current: impl FnOnce() -> bool,
    front: impl FnOnce() -> Option<i32>,
) -> bool {
    pid > 0 && current() && front() == Some(pid)
}

pub(crate) fn copy_selection(current: impl FnOnce() -> bool) -> bool {
    can_post_to_front_app() && macos::post_cmd_c(current).is_ok()
}

pub(super) fn paste(
    _: PasteShortcut,
    pid: Option<i32>,
    current: impl FnOnce() -> bool,
) -> Result<(), DispatchError> {
    if !crate::permissions::can_post_events() {
        return Err(DispatchError::NotSent);
    }
    macos::post_cmd_v(pid, current).map_err(|error| {
        log::warn!("[insertion] simulated paste failed: {error}");
        DispatchError::NotSent
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_focus_change_or_cancel_blocks_both_paste_and_return() {
        assert!(ready_to_post(3, || true, || Some(3)));
        assert!(!ready_to_post(3, || false, || panic!("cancelled")));
        assert!(!ready_to_post(3, || true, || Some(4)));
        assert!(!ready_to_post(3, || true, || None));
        assert!(!ready_to_post(0, || true, || Some(0)));
    }

    #[test]
    fn macos_return_preflight_rejects_missing_accessibility_before_posting() {
        let mut posted = false;
        let result = post_return_when_allowed(false, false, || {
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
    fn macos_return_preflight_rejects_secure_input_before_posting() {
        let mut posted = false;
        let result = post_return_when_allowed(true, true, || {
            posted = true;
            Ok(())
        });

        assert_eq!(result.unwrap_err(), "secure input is active");
        assert!(!posted);
    }

    #[test]
    fn macos_return_preflight_posts_when_guards_are_clear() {
        let mut posted = false;
        let result = post_return_when_allowed(true, false, || {
            posted = true;
            Ok(())
        });

        assert_eq!(result, Ok(()));
        assert!(posted);
    }
}
