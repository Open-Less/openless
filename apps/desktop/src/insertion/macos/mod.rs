use crate::types::PasteShortcut;
use openless_desktop_host::insertion::clipboard_delivery::DispatchError;
pub(crate) mod owned_clipboard;

#[derive(Clone)]
pub(super) struct DictationDestination {
    target: crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    selection: bool,
    receipt: Option<std::sync::Arc<crate::host_document::macos::PasteReceipt>>,
}

impl super::TextInserter {
    pub(crate) fn for_selection(
        target: &crate::selection::SelectionInsertionTarget,
        epoch: Option<u64>,
        receipt: std::sync::Arc<crate::host_document::macos::PasteReceipt>,
    ) -> Self {
        Self {
            destination: Some(DictationDestination {
                target: target.clone(),
                epoch,
                selection: true,
                receipt: Some(receipt),
            }),
        }
    }
}

impl DictationDestination {
    pub(super) fn current(&self) -> bool {
        let unchanged =
            || openless_core::dictation_references::observed_input_epoch() == self.epoch;
        unchanged()
            && (if self.selection {
                crate::selection::delivery_focus_is_current(&self.target)
            } else {
                crate::selection::dictation_destination_is_current(&self.target)
            })
            && unchanged()
    }

    pub(super) fn paste(
        &self,
        current: impl FnOnce() -> bool,
        owns_clipboard: impl FnOnce() -> bool,
    ) -> Result<(), DispatchError> {
        let pid =
            crate::selection::process_for_target(&self.target).ok_or(DispatchError::NotSent)?;
        simulate_macos_paste_with(
            can_post_to_front_app(),
            crate::insertion::unicode_keystroke::is_secure_input_enabled(),
            || {
                macos::post_bound_paste(pid, || {
                    current()
                        && self.receipt.as_deref().is_none_or(|proof| {
                            crate::host_document::macos::unchanged_before_write(&self.target, proof)
                        })
                        && owns_clipboard()
                        && !crate::selection::selection_insertion_target_is_cancelled(&self.target)
                        && openless_core::dictation_references::observed_input_epoch() == self.epoch
                })
            },
        )
        .map_err(|_| DispatchError::NotSent)
    }
}

/// None means no clipboard write or paste was attempted, so the caller may
/// safely try the original AX caret. Never retry an uncertain dispatch.
pub(crate) fn paste_dictation(
    text: &str,
    restore: bool,
    shortcut: PasteShortcut,
    target: &crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    receipt: Option<std::sync::Arc<crate::host_document::macos::PasteReceipt>>,
) -> Option<super::clipboard_delivery::PasteDeliveryResult> {
    let mut clipboard = super::NativeClipboardDelivery::new(shortcut);
    let destination = DictationDestination {
        target: target.clone(),
        epoch,
        selection: false,
        receipt,
    };
    clipboard.destination = Some(destination.clone());
    let result = super::clipboard_delivery::insert_with_certainty(
        &mut clipboard,
        text,
        restore,
        None,
        || destination.current(),
    );
    (!clipboard.backup_unavailable).then_some(result)
}

pub(crate) fn paste_materials(
    parts: &[openless_core::dictation_references::DeliveryPart],
    restore: bool,
    shortcut: PasteShortcut,
    target: &crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Option<super::material_delivery::DeliveryResult> {
    let mut clipboard = super::NativeClipboardDelivery::new(shortcut);
    clipboard.destination = Some(DictationDestination {
        target: target.clone(),
        epoch,
        selection: false,
        receipt: None,
    });
    let continuity = super::material_delivery::TargetContinuity::from_epoch(
        target.initial_position(),
        || !cancelled.load(std::sync::atomic::Ordering::Acquire)
            && crate::selection::delivery_focus_is_current(target),
        || target.current_position(),
        openless_core::dictation_references::observed_input_epoch,
        epoch,
    );
    let status = super::material_delivery::deliver(&mut clipboard, parts, restore, continuity);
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

pub(crate) fn send_return(
    target: &crate::selection::SelectionInsertionTarget,
    current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let pid = crate::selection::process_for_target(target).ok_or("missing Return target")?;
    simulate_macos_paste_with(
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
                Some(pid)
                    if super::ready_to_post(
                        pid,
                        current,
                        crate::selection::current_front_app_pid,
                    ) =>
                {
                    CGEventPostToPid(pid, down);
                    CGEventPostToPid(pid, up);
                    Ok(())
                }
                Some(_) => Err("input changed before event delivery".into()),
                None => {
                    CGEventPost(KCG_HID_EVENT_TAP, down);
                    CGEventPost(KCG_HID_EVENT_TAP, up);
                    Ok(())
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

    pub fn post_cmd_c() -> Result<(), String> {
        wait_for_modifiers_clear(std::time::Duration::from_millis(180));
        post_key(KEY_C, KCG_EVENT_FLAG_MASK_COMMAND, None, || true)
    }

    pub fn post_cmd_v() -> Result<(), String> {
        post_key(KEY_V, KCG_EVENT_FLAG_MASK_COMMAND, None, || true)
    }

    pub fn post_bound_paste(pid: i32, current: impl FnOnce() -> bool) -> Result<(), String> {
        post_key(KEY_V, KCG_EVENT_FLAG_MASK_COMMAND, Some(pid), current)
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
    fn a_late_focus_change_or_cancel_blocks_both_paste_and_return() {
        assert!(ready_to_post(3, || true, || Some(3)));
        assert!(!ready_to_post(3, || false, || panic!("cancelled")));
        assert!(!ready_to_post(3, || true, || Some(4)));
        assert!(!ready_to_post(3, || true, || None));
        assert!(!ready_to_post(0, || true, || Some(0)));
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
}
