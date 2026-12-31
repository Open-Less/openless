use crate::types::PasteShortcut;
use openless_desktop_host::insertion::clipboard_delivery::DispatchError;
pub(crate) mod owned_clipboard;

#[derive(Clone)]
pub(super) struct DictationDestination {
    target: crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    selection: bool,
    follow_cursor: bool,
    receipt: Option<std::sync::Arc<crate::host_document::macos::PasteReceipt>>,
}

/// True when the paste shortcut left this process, whether the target app
/// acknowledged it (`PasteSent`) or the OS accepted it but confirmation was
/// unavailable (`PasteSent` with `dispatch_confirmed = false`). An uncertain
/// dispatch must never trigger another paste or a competing clipboard write.
pub(crate) fn paste_was_dispatched(
    status: crate::types::InsertStatus,
    dispatch_confirmed: bool,
) -> bool {
    dispatch_confirmed
        || matches!(
            status,
            crate::types::InsertStatus::PasteSent | crate::types::InsertStatus::Inserted
        )
}

/// Decide whether a non-dispatched delivery should be replaced by an explicit
/// clipboard copy fallback. Cancellation never copies the text.
pub(crate) fn should_copy_fallback_after_paste(
    result: Option<&super::clipboard_delivery::PasteDeliveryResult>,
    cancelled: bool,
) -> bool {
    !cancelled
        && result.is_none_or(|delivery| {
            !paste_was_dispatched(delivery.status, delivery.dispatch_confirmed)
        })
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
                follow_cursor: false,
                receipt: Some(receipt),
            }),
        }
    }
}

impl DictationDestination {
    pub(super) fn current(&self) -> bool {
        // Follow-cursor dictation targets whatever field currently has focus.
        // The recording-time field, its caret range and the input epoch are
        // deliberately irrelevant here; only cancellation and secure input
        // can stop delivery.
        if self.follow_cursor && !self.selection {
            return !crate::selection::selection_insertion_target_is_cancelled(&self.target)
                && !crate::selection::secure_input_focused();
        }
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
        if self.follow_cursor && !self.selection {
            // Beta.2 behaviour: post a global Cmd+V to whatever app is focused
            // now instead of binding the keystroke to the recording-time pid.
            return simulate_macos_paste_with(
                can_post_to_front_app(),
                crate::insertion::unicode_keystroke::is_secure_input_enabled(),
                || {
                    macos::post_global_paste(|| {
                        current()
                            && self.receipt.as_deref().is_none_or(|proof| {
                                crate::host_document::macos::unchanged_before_write(
                                    &self.target,
                                    proof,
                                )
                            })
                            && owns_clipboard()
                            && !crate::selection::selection_insertion_target_is_cancelled(
                                &self.target,
                            )
                    })
                },
            )
            .map_err(|_| DispatchError::NotSent);
        }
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

/// None means no clipboard write or paste was attempted because the clipboard
/// could not be backed up. Callers fall back to an explicit copy; never retry
/// an uncertain dispatch.
pub(crate) fn paste_dictation(
    text: &str,
    restore: bool,
    shortcut: PasteShortcut,
    target: &crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    receipt: Option<std::sync::Arc<crate::host_document::macos::PasteReceipt>>,
    follow_cursor: bool,
) -> Option<super::clipboard_delivery::PasteDeliveryResult> {
    let mut clipboard = super::NativeClipboardDelivery::new(shortcut);
    let destination = DictationDestination {
        target: target.clone(),
        epoch,
        selection: false,
        follow_cursor,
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
        follow_cursor: false,
        receipt: None,
    });
    let continuity = super::material_delivery::TargetContinuity::from_epoch(
        target.initial_position(),
        || {
            !cancelled.load(std::sync::atomic::Ordering::Acquire)
                && crate::selection::delivery_focus_is_current(target)
        },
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

    pub fn post_global_paste(current: impl FnOnce() -> bool) -> Result<(), String> {
        post_key(KEY_V, KCG_EVENT_FLAG_MASK_COMMAND, None, current)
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

    fn delivery(
        status: crate::types::InsertStatus,
        dispatch_confirmed: bool,
    ) -> crate::insertion::clipboard_delivery::PasteDeliveryResult {
        crate::insertion::clipboard_delivery::PasteDeliveryResult {
            status,
            dispatch_confirmed,
        }
    }

    #[test]
    fn dispatched_paste_never_triggers_a_second_paste_or_clipboard_rewrite() {
        use crate::types::InsertStatus;
        let sent = delivery(InsertStatus::PasteSent, true);
        let uncertain = delivery(InsertStatus::PasteSent, false);
        let inserted = delivery(InsertStatus::Inserted, true);
        assert!(paste_was_dispatched(sent.status, sent.dispatch_confirmed));
        assert!(paste_was_dispatched(
            uncertain.status,
            uncertain.dispatch_confirmed
        ));
        assert!(paste_was_dispatched(
            inserted.status,
            inserted.dispatch_confirmed
        ));
        assert!(!should_copy_fallback_after_paste(Some(&sent), false));
        // An uncertain dispatch is still a dispatch: never retry or overwrite.
        assert!(!should_copy_fallback_after_paste(Some(&uncertain), false));
        assert!(!should_copy_fallback_after_paste(Some(&inserted), false));
    }

    #[test]
    fn undispatched_delivery_falls_back_to_copy_unless_cancelled() {
        use crate::types::InsertStatus;
        for status in [
            InsertStatus::CopiedFallback,
            InsertStatus::NotRequested,
            InsertStatus::Failed,
        ] {
            let result = delivery(status, false);
            assert!(!paste_was_dispatched(result.status, false));
            assert!(should_copy_fallback_after_paste(Some(&result), false));
            assert!(!should_copy_fallback_after_paste(Some(&result), true));
        }
        // A backup-unavailable paste attempt returns None before pasting.
        assert!(should_copy_fallback_after_paste(None, false));
        // Cancellation stays cancelled and never writes the clipboard.
        assert!(!should_copy_fallback_after_paste(None, true));
    }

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
