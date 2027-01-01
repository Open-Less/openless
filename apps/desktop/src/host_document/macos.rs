use crate::ax::*;
use std::ffi::{c_void, CStr};
use std::os::raw::c_char;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_foundation::runloop::{
    kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopRunResult, CFRunLoopSource,
};

use super::{
    evaluate_gate, minimal_edit, plan_window, utf16_offset_to_char_offset, window_around_cursor,
    EditPair, GateInputs, ReadOutcome, AX_MESSAGING_TIMEOUT_SECS,
};

#[cfg(test)]
mod receipt_tests;
pub(crate) use openless_core::text_delivery::editor::PasteReceipt;
#[cfg(test)]
pub(crate) use receipt_tests::assert_appkit_receipt;
mod streaming;
pub(crate) use streaming::{
    KeyboardDelivery, KeyboardDeliveryOutcome, RollbackOutcome, RollbackSkipReason,
};
mod context;
pub(crate) use context::capture as capture_document_context;
mod edit_observation;
pub(crate) use edit_observation::{record_key as record_learning_key, spawn as spawn_edit_watcher};

const FULL_TEXT_MAX_UTF16: usize = openless_core::text_delivery::editor::MAX_REPLACEMENT_UNITS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DocumentLength {
    Unknown,
    WithinLimit(usize),
    OverLimit(usize),
}

fn classify_document_length(total: Option<usize>, limit: usize) -> DocumentLength {
    match total {
        None => DocumentLength::Unknown,
        Some(total) if total <= limit => DocumentLength::WithinLimit(total),
        Some(total) => DocumentLength::OverLimit(total),
    }
}

type CFStringRef = *const c_void;
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFTypeId = usize;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CFRange {
    location: isize,
    length: isize,
}

const AX_ERROR_SUCCESS: AxError = 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_AX_VALUE_CF_RANGE_TYPE: i32 = 4;
const K_CF_NUMBER_CF_INDEX_TYPE: i32 = 14;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeId;
    fn CFStringGetTypeID() -> CFTypeId;
    fn CFNumberGetTypeID() -> CFTypeId;
    fn CFArrayGetTypeID() -> CFTypeId;
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFStringCreateWithCString(
        allocator: CFAllocatorRef,
        cstr: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetLength(s: CFStringRef) -> isize;
    fn CFStringGetCharacters(s: CFStringRef, range: CFRange, buffer: *mut u16);
    fn CFNumberGetValue(number: CFTypeRef, number_type: i32, value_ptr: *mut c_void) -> u8;
}

enum GatedElement {
    Ready(AxUiElementRef),
    Blocked(super::BlockReason),
    Unavailable(&'static str),
}

unsafe fn focused_element_passing_the_gate(mut gate: GateInputs) -> GatedElement {
    if let Some(reason) = evaluate_gate(&gate) {
        return GatedElement::Blocked(reason);
    }

    let Some(front_pid) = crate::selection::current_front_app_pid() else {
        return GatedElement::Unavailable("no foreground application");
    };
    let front_bundle = crate::selection::bundle_id_for_pid(front_pid);
    if !crate::permissions::accessibility_allows(front_bundle.as_deref()) {
        return GatedElement::Unavailable("application access is not granted");
    }
    // Use the same PID-checked focus resolver as target capture and dispatch.
    let focused = crate::selection::retained_focus(front_pid).map(|raw| raw.cast::<OpaqueAxRef>());
    let Some(focused) = focused else {
        return GatedElement::Unavailable("no focused UI element (AX permission or no focus)");
    };
    AXUIElementSetMessagingTimeout(focused, AX_MESSAGING_TIMEOUT_SECS);

    let mut pid: i32 = 0;
    if AXUIElementGetPid(focused, &mut pid) != AX_ERROR_SUCCESS || pid != front_pid {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Unavailable("focused element is not owned by the foreground app");
    }
    let Some(owner) = front_bundle else {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Unavailable("could not confirm which app owns the focused element");
    };
    if crate::selection::current_front_app_pid() != Some(pid) {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Unavailable("foreground application changed during AX capture");
    }
    gate.bundle_id = Some(owner);
    gate.secure_input = crate::insertion::unicode_keystroke::is_secure_input_enabled();
    gate.role = copy_string_attr(focused, b"AXRole\0");
    gate.subrole = copy_string_attr(focused, b"AXSubrole\0");
    if let Some(reason) = evaluate_gate(&gate) {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Blocked(reason);
    }

    GatedElement::Ready(focused)
}

pub(super) fn read_around_cursor_blocking(
    budget_chars: usize,
    gate: GateInputs,
    target: Option<crate::selection::SelectionInsertionTarget>,
) -> ReadOutcome {
    unsafe {
        if let Some(target) = target.as_ref() {
            if !crate::selection::selection_insertion_target_is_current(target) {
                return ReadOutcome::Unavailable("insertion target changed before capture");
            }
        }
        let focused = match focused_element_passing_the_gate(gate) {
            GatedElement::Ready(el) => el,
            GatedElement::Blocked(reason) => return ReadOutcome::Blocked(reason),
            GatedElement::Unavailable(why) => return ReadOutcome::Unavailable(why),
        };
        if let Some(target) = target.as_ref() {
            if !crate::selection::selection_insertion_target_is_current(target) {
                CFRelease(focused as CFTypeRef);
                return ReadOutcome::Unavailable("insertion target changed before AX read");
            }
        }
        let outcome = read_document(focused, budget_chars);
        if let Some(target) = target.as_ref() {
            if !crate::selection::selection_insertion_target_is_current(target) {
                CFRelease(focused as CFTypeRef);
                return ReadOutcome::Unavailable("insertion target changed during capture");
            }
        }
        CFRelease(focused as CFTypeRef);
        outcome
    }
}

unsafe fn read_document(focused: AxUiElementRef, budget_chars: usize) -> ReadOutcome {
    let Some(cursor_utf16) = copy_caret_offset(focused) else {
        return ReadOutcome::Unavailable("AXSelectedTextRange unavailable (not a text element?)");
    };
    let total_utf16 = match classify_document_length(
        copy_index_attr(focused, b"AXNumberOfCharacters\0"),
        FULL_TEXT_MAX_UTF16,
    ) {
        DocumentLength::Unknown => {
            return ReadOutcome::Unavailable(
                "AXNumberOfCharacters unavailable; refusing an unbounded AXValue read",
            );
        }
        DocumentLength::WithinLimit(total) => {
            if let Some(text) = copy_string_attr(focused, b"AXValue\0") {
                let cursor = utf16_offset_to_char_offset(&text, cursor_utf16);
                return ReadOutcome::Window(window_around_cursor(&text, cursor, budget_chars));
            }
            total
        }
        DocumentLength::OverLimit(total) => total,
    };

    let span = plan_window(total_utf16, cursor_utf16, budget_chars.saturating_mul(2));
    if span.len == 0 {
        return ReadOutcome::Window(super::DocumentWindow {
            text: String::new(),
            cursor: 0,
        });
    }
    let Some(text) = copy_string_for_range(focused, span.start, span.len) else {
        return ReadOutcome::Unavailable("AXStringForRange unavailable");
    };
    let cursor = utf16_offset_to_char_offset(&text, span.cursor_in_span);
    ReadOutcome::Window(window_around_cursor(&text, cursor, budget_chars))
}

unsafe fn copy_caret_offset(focused: AxUiElementRef) -> Option<usize> {
    let range = copy_selected_range(focused)?;
    caret_offset_from_location(range.location)
}

fn caret_offset_from_location(location: isize) -> Option<usize> {
    (location >= 0).then_some(location as usize)
}

unsafe fn decode_ax_range(value: CFTypeRef) -> Option<CFRange> {
    let range = crate::selection::bound_native::checked_range(
        || CFGetTypeID(value) == AXValueGetTypeID(),
        || AXValueGetType(value as AxValueRef) == K_AX_VALUE_CF_RANGE_TYPE,
        || {
            let mut range = CFRange::default();
            (AXValueGetValue(
                value as AxValueRef,
                K_AX_VALUE_CF_RANGE_TYPE,
                &mut range as *mut _ as *mut c_void,
            ) != 0)
                .then_some(range)
        },
    );
    range.filter(|r| r.location >= 0 && r.length >= 0 && r.location.checked_add(r.length).is_some())
}

fn reconcile_ranges(primary: Option<CFRange>, ranges: &[CFRange]) -> Result<Option<CFRange>, ()> {
    match ranges {
        [] => Ok(primary),
        [only] if primary.is_none_or(|single| single == *only) => Ok(Some(*only)),
        _ => Err(()),
    }
}

#[test]
fn plural_ax_range_can_supply_a_missing_caret_but_never_override_a_conflict() {
    let caret = CFRange {
        location: 2,
        length: 0,
    };
    let selected = CFRange {
        location: 2,
        length: 5,
    };
    assert_eq!(reconcile_ranges(None, &[caret]), Ok(Some(caret)));
    assert_eq!(reconcile_ranges(Some(caret), &[]), Ok(Some(caret)));
    assert_eq!(reconcile_ranges(Some(caret), &[caret]), Ok(Some(caret)));
    assert!(reconcile_ranges(Some(caret), &[selected]).is_err());
    assert!(reconcile_ranges(None, &[caret, selected]).is_err());
}

// Distinguish unsupported selection APIs from multiple carets or an AX tree
// that changed between the two reads. Only the former permits value-only proof.
unsafe fn checked_selection(focused: AxUiElementRef) -> Result<Option<CFRange>, ()> {
    let primary = copy_attr(focused, b"AXSelectedTextRange\0")
        .map(|value| {
            let range = decode_ax_range(value);
            CFRelease(value);
            range.ok_or(())
        })
        .transpose()?;
    let Some(array) = copy_attr(focused, b"AXSelectedTextRanges\0") else {
        return Ok(primary);
    };
    let result = if CFGetTypeID(array) != CFArrayGetTypeID() {
        Err(())
    } else {
        match CFArrayGetCount(array) {
            0 => reconcile_ranges(primary, &[]),
            1 => decode_ax_range(CFArrayGetValueAtIndex(array, 0))
                .ok_or(())
                .and_then(|range| reconcile_ranges(primary, &[range])),
            _ => Err(()),
        }
    };
    CFRelease(array);
    result
}

unsafe fn copy_selected_range(focused: AxUiElementRef) -> Option<CFRange> {
    checked_selection(focused).ok().flatten()
}

/// # Safety
/// `control` must be the retained, permission-checked AX control belonging to
/// `bundle`. Its role and subrole must have passed the secure-field check.
pub(crate) unsafe fn captured_input_position(
    control: *mut c_void,
    bundle: &str,
) -> Option<(u64, u64)> {
    if evaluate_gate(&GateInputs {
        secure_input: crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        bundle_id: Some(bundle.to_owned()),
        ..Default::default()
    })
    .is_some()
    {
        return None;
    }
    let range = copy_selected_range(control.cast())?;
    Some((
        range.location.try_into().ok()?,
        range.length.try_into().ok()?,
    ))
}

#[derive(Debug, Clone)]
pub(super) struct VoiceEditTarget {
    element: SendableElement,
    text: String,
    selection_utf16: CFRange,
}

fn voice_edit_gate() -> GateInputs {
    GateInputs {
        secure_input: crate::insertion::unicode_keystroke::is_secure_input_enabled(),
        bundle_id: crate::selection::current_front_app_parts().1,
        ..GateInputs::default()
    }
}

unsafe fn voice_edit_text(element: AxUiElementRef) -> Option<String> {
    let total = copy_index_attr(element, b"AXNumberOfCharacters\0")?;
    if total > FULL_TEXT_MAX_UTF16 {
        return None;
    }
    let text = copy_string_attr(element, b"AXValue\0")
        .or_else(|| copy_string_for_range(element, 0, total))?;
    (text.encode_utf16().count() == total).then_some(text)
}

pub(super) fn capture_voice_edit_target() -> Result<
    (
        String,
        Option<openless_core::TextSelection>,
        VoiceEditTarget,
    ),
    String,
> {
    unsafe {
        let GatedElement::Ready(element) = focused_element_passing_the_gate(voice_edit_gate())
        else {
            return Err("voiceEditTargetUnavailable".into());
        };
        let retained = SendableElement::retained(element);
        CFRelease(element as CFTypeRef);
        let text = voice_edit_text(retained.as_ref())
            .ok_or_else(|| "voiceEditTargetUnavailable".to_string())?;
        let range = copy_selected_range(retained.as_ref())
            .filter(|range| {
                range.location >= 0
                    && range.length >= 0
                    && (range.location as usize)
                        .checked_add(range.length as usize)
                        .is_some_and(|end| end <= text.encode_utf16().count())
            })
            .ok_or_else(|| "voiceEditTargetUnavailable".to_string())?;
        let GatedElement::Ready(current) = focused_element_passing_the_gate(voice_edit_gate())
        else {
            return Err("voiceEditTargetChanged".into());
        };
        let same = CFEqual(current as CFTypeRef, retained.as_ref() as CFTypeRef) != 0;
        CFRelease(current as CFTypeRef);
        if !same {
            return Err("voiceEditTargetChanged".into());
        }
        let selection = (range.length > 0).then(|| openless_core::TextSelection {
            start: utf16_offset_to_char_offset(&text, range.location as usize) as u32,
            end: utf16_offset_to_char_offset(&text, (range.location + range.length) as usize)
                as u32,
        });
        Ok((
            text.clone(),
            selection,
            VoiceEditTarget {
                element: retained,
                text,
                selection_utf16: range,
            },
        ))
    }
}

unsafe fn set_voice_edit_selection(element: AxUiElementRef, range: CFRange) -> Result<(), String> {
    let attribute = cfstring_from_static(b"AXSelectedTextRange\0")
        .ok_or_else(|| "voiceEditTargetUnavailable".to_string())?;
    let value = AXValueCreate(
        K_AX_VALUE_CF_RANGE_TYPE,
        &range as *const _ as *const c_void,
    );
    if value.is_null() {
        CFRelease(attribute);
        return Err("voiceEditTargetUnavailable".into());
    }
    let selected = AXUIElementSetAttributeValue(element, attribute, value) == AX_ERROR_SUCCESS;
    CFRelease(attribute);
    CFRelease(value);
    if !selected || copy_selected_range(element) != Some(range) {
        return Err("voiceEditTargetUnavailable".into());
    }
    Ok(())
}

#[allow(dead_code)]
unsafe fn validate_voice_edit_target(
    target: &VoiceEditTarget,
    selection: CFRange,
) -> Result<SendableElement, String> {
    let GatedElement::Ready(element) = focused_element_passing_the_gate(voice_edit_gate()) else {
        return Err("voiceEditTargetUnavailable".into());
    };
    let retained = SendableElement::retained(element);
    CFRelease(element as CFTypeRef);
    let element = retained.as_ref();
    if CFEqual(element as CFTypeRef, target.element.as_ref() as CFTypeRef) == 0 {
        return Err("voiceEditTargetChanged".into());
    }
    if voice_edit_text(element).as_deref() != Some(target.text.as_str())
        || copy_selected_range(element) != Some(selection)
    {
        return Err("voiceEditFieldChanged".into());
    }
    Ok(retained)
}

#[allow(dead_code)]
pub(super) fn apply_voice_edit_target(
    target: &VoiceEditTarget,
    text: &str,
    insert: impl FnOnce(&str, &mut dyn FnMut() -> bool) -> Result<(), String>,
) -> Result<(), String> {
    unsafe {
        let retained = validate_voice_edit_target(target, target.selection_utf16)?;
        let element = retained.as_ref();
        let range = if target.selection_utf16.length > 0 {
            target.selection_utf16
        } else {
            CFRange {
                location: 0,
                length: target.text.encode_utf16().count() as isize,
            }
        };
        super::write_with_selection_recovery(
            || {
                set_voice_edit_selection(element, range)?;
                validate_voice_edit_target(target, range)?;
                insert(text, &mut || {
                    validate_voice_edit_target(target, range).is_ok()
                })
            },
            || {
                if validate_voice_edit_target(target, range).is_ok() {
                    let _ = set_voice_edit_selection(element, target.selection_utf16);
                }
            },
        )
    }
}

pub(crate) fn with_frozen_target_read<R>(
    target: &crate::selection::SelectionInsertionTarget,
    read: impl for<'a> FnOnce(&crate::selection::FrozenMacosTarget<'a>) -> Result<R, String>,
) -> Result<R, String> {
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let native = FrozenSelectionNative { lease };
        use crate::selection::bound_native::Native;
        native
            .guard(&control, &window)
            .map_err(|error| error.message().to_string())?;
        let result = read(lease)?;
        native
            .guard(&control, &window)
            .map_err(|error| error.message().to_string())?;
        Ok(result)
    })
}

struct FrozenSelectionNative<'a, 'owner> {
    lease: &'a crate::selection::FrozenMacosTarget<'owner>,
}

impl FrozenSelectionNative<'_, '_> {
    fn guard_with_cancel_policy(
        &self,
        control: &*mut c_void,
        window: &*mut c_void,
        require_not_cancelled: bool,
    ) -> Result<(), crate::selection::bound_native::Failure> {
        use crate::selection::bound_native::Failure;
        let current = || self.lease.check_focus(require_not_cancelled);
        unsafe {
            if crate::permissions::check_accessibility()
                != crate::permissions::PermissionStatus::Granted
                || crate::insertion::unicode_keystroke::is_secure_input_enabled()
            {
                return Err(Failure::TargetChanged);
            }
            let (owned_control, owned_window) = self.lease.ax_objects();
            if CFGetTypeID((*control).cast()) != AXUIElementGetTypeID()
                || CFGetTypeID((*window).cast()) != AXUIElementGetTypeID()
            {
                return Err(Failure::TargetChanged);
            }
            if CFEqual((*control).cast(), owned_control.cast()) == 0
                || CFEqual((*window).cast(), owned_window.cast()) == 0
            {
                return Err(Failure::TargetChanged);
            }
            current()?;
            let element = (*control).cast::<OpaqueAxRef>();
            let window = (*window).cast::<OpaqueAxRef>();
            for object in [element, window] {
                AXUIElementSetMessagingTimeout(object, AX_MESSAGING_TIMEOUT_SECS);
                let mut pid = 0;
                if AXUIElementGetPid(object, &mut pid) != AX_ERROR_SUCCESS {
                    return Err(Failure::Unavailable);
                }
                if pid != self.lease.process_id() {
                    return Err(Failure::TargetChanged);
                }
            }
            // current() verifies the original AX window through the control's
            // parent chain too. Some web views omit a direct AXWindow.
            if let Some(owner_window) = copy_element_attr(element, b"AXWindow\0") {
                let same_window = CFEqual(owner_window.cast(), window.cast()) != 0;
                CFRelease(owner_window.cast());
                if !same_window {
                    return Err(Failure::TargetChanged);
                }
            }
            let bundle_id = crate::selection::bundle_id_for_pid(self.lease.process_id())
                .ok_or(Failure::Unavailable)?;
            if !crate::permissions::accessibility_allows(Some(&bundle_id)) {
                return Err(Failure::TargetChanged);
            }
            let role = copy_string_attr(element, b"AXRole\0").ok_or(Failure::Unavailable)?;
            let gate = GateInputs {
                secure_input: crate::insertion::unicode_keystroke::is_secure_input_enabled(),
                bundle_id: Some(bundle_id),
                role: Some(role),
                subrole: copy_string_attr(element, b"AXSubrole\0"),
            };
            if evaluate_gate(&gate).is_some() {
                return Err(Failure::TargetChanged);
            }
            current()
        }
    }
}

unsafe fn is_ax_attr_settable(element: AxUiElementRef, attribute: &[u8]) -> bool {
    let Some(attr) = cfstring_from_static(attribute) else {
        return false;
    };
    let mut settable = 0u8;
    let result = AXUIElementIsAttributeSettable(element, attr, &mut settable);
    CFRelease(attr);
    result == AX_ERROR_SUCCESS && settable != 0
}

impl crate::selection::bound_native::Native for FrozenSelectionNative<'_, '_> {
    type Control = *mut c_void;
    type Window = *mut c_void;

    fn guard(
        &self,
        control: &Self::Control,
        window: &Self::Window,
    ) -> Result<(), crate::selection::bound_native::Failure> {
        self.guard_with_cancel_policy(control, window, true)
    }

    fn selected_range(
        &self,
        control: &Self::Control,
    ) -> Result<crate::selection::bound_native::TextRange, crate::selection::bound_native::Failure>
    {
        use crate::selection::bound_native::{Failure, TextRange};
        let range = unsafe { checked_selection((*control).cast()) }
            .map_err(|_| Failure::SelectionChanged)?
            .ok_or(Failure::Unavailable)?;
        Ok(TextRange {
            start: u64::try_from(range.location).map_err(|_| Failure::Unavailable)?,
            length: u64::try_from(range.length).map_err(|_| Failure::Unavailable)?,
        })
    }

    fn text_length(&self, control: &Self::Control) -> Option<u64> {
        unsafe {
            let element = (*control).cast();
            copy_index_attr(element, b"AXNumberOfCharacters\0")
                .or_else(|| with_text_value(element, |_, len| Some(len)))
                .map(|len| len as u64)
        }
    }

    fn text(
        &self,
        control: &Self::Control,
        range: crate::selection::bound_native::TextRange,
    ) -> Result<String, crate::selection::bound_native::Failure> {
        use crate::selection::bound_native::Failure;
        let end = range
            .start
            .checked_add(range.length)
            .ok_or(Failure::Unavailable)?;
        isize::try_from(end).map_err(|_| Failure::Unavailable)?;
        unsafe {
            let element = (*control).cast();
            copy_string_for_range(element, range.start as usize, range.length as usize)
                .filter(|value| value.encode_utf16().count() as u64 == range.length)
                .or_else(|| {
                    let selected = copy_selected_range(element)?;
                    if selected.location as u64 != range.start
                        || selected.length as u64 != range.length
                    {
                        return None;
                    }
                    copy_string_attr(element, b"AXSelectedText\0")
                        .filter(|text| text.encode_utf16().count() as u64 == range.length)
                })
                .or_else(|| {
                    let total = copy_index_attr(element, b"AXNumberOfCharacters\0");
                    copy_value_range(element, total, range)
                })
                .ok_or(Failure::Unavailable)
        }
    }

    fn matches_edit(
        &self,
        control: &Self::Control,
        range: crate::selection::bound_native::TextRange,
        text: &str,
        expected_units: Option<u64>,
    ) -> bool {
        let Some(end) = range.start.checked_add(range.length) else {
            return false;
        };
        if end > isize::MAX as u64 {
            return false;
        }
        unsafe {
            let element = (*control).cast();
            let total = copy_index_attr(element, b"AXNumberOfCharacters\0");
            if let Some(units) = total {
                if units < end as usize || expected_units.is_some_and(|n| n != units as u64) {
                    return false;
                }
            }
            // Prefer a bounded range. In AXValue-only editors, read the size
            // and the changed span from a single snapshot on each observation.
            if total.is_some() || expected_units.is_none() {
                if let Some(value) =
                    copy_string_for_range(element, range.start as usize, range.length as usize)
                {
                    return value == text;
                }
            }
            let expected = expected_units
                .and_then(|n| usize::try_from(n).ok())
                .or(total);
            copy_value_range(element, expected, range).is_some_and(|value| value == text)
        }
    }

    fn writable(
        &self,
        control: &Self::Control,
    ) -> Result<(), crate::selection::bound_native::Failure> {
        use crate::selection::bound_native::Failure;
        if unsafe { is_ax_attr_settable((*control).cast(), b"AXSelectedText\0") } {
            Ok(())
        } else {
            Err(Failure::Unavailable)
        }
    }

    fn submit(
        &self,
        control: &Self::Control,
        replacement: &str,
    ) -> Result<(), crate::selection::bound_native::Failure> {
        use crate::selection::bound_native::Failure;
        unsafe {
            let value = core_foundation::string::CFString::new(replacement);
            let attribute =
                cfstring_from_static(b"AXSelectedText\0").ok_or(Failure::Unavailable)?;
            let result = AXUIElementSetAttributeValue(
                (*control).cast(),
                attribute,
                value.as_concrete_TypeRef().cast(),
            );
            CFRelease(attribute);
            if result != AX_ERROR_SUCCESS {
                return Err(Failure::WriteUnconfirmed);
            }
            Ok(())
        }
    }
}

/// A setter that returns an error can still have committed. Only the
/// capability check may authorize a clipboard fallback. Reuse one receipt
/// for the last preflight, the write and every subsequent observation.
pub(crate) fn try_direct_dictation(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    epoch: Option<u64>,
    proof: &PasteReceipt,
    session: &openless_core::text_delivery::clipboard_delivery::ClipboardSession,
    cancelled: impl Fn() -> bool,
) -> Result<bool, crate::selection::bound_native::Failure> {
    use crate::selection::bound_native::{Failure, Native};
    if !crate::selection::has_frozen_ax_binding(target)
        || text.is_empty()
        || crate::selection::is_terminal_target_metadata(
            crate::selection::bundle_id_for_target(target).as_deref(),
            crate::selection::front_app_for_target(target).as_deref(),
        )
    {
        return Ok(false);
    }
    let delivery = session.lock();
    let result = crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let native = FrozenSelectionNative { lease };
        if !crate::selection::editor_binding_matches(target)
            || native.guard(&control, &window).is_err()
        {
            return Ok(Err(Failure::TargetChanged));
        }
        if native.writable(&control).is_err() {
            return Ok(Ok(false));
        }
        if !proof.unchanged(&native, &control)
            || !lease.owns_keyboard_focus()
            || openless_core::dictation_references::observed_input_epoch() != epoch
            || cancelled()
        {
            return Ok(Err(Failure::TargetChanged));
        }
        // AXSelectedText mutates just the bound selection. Never replace
        // the entire document with AXValue, even for a collapsed caret.
        if let Err(error) = native.submit(&control, text) {
            log::warn!("[insertion] native setter returned {error:?}; verifying the same control");
        }
        Ok(Ok(true))
    })
    .unwrap_or(Err(Failure::TargetChanged))?;
    drop(delivery);
    if result && !observe_paste_receipt(target, text, proof, epoch) {
        return Err(Failure::WriteUnconfirmed);
    }
    Ok(result)
}

pub(super) fn replace_selection_direct(
    target: &crate::selection::SelectionInsertionTarget,
    original: &str,
    replacement: &str,
) -> Result<(), String> {
    use crate::selection::bound_native::{self, Binding, TextRange};
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let (start, length) = lease.range().ok_or("selectionPolishTargetUnavailable")?;
        let binding = Binding {
            control,
            window,
            range: TextRange { start, length },
        };
        bound_native::replace(
            &FrozenSelectionNative { lease },
            &binding,
            original,
            replacement,
        )
        .map_err(|error| error.message().to_string())
    })
}

pub(crate) fn bound_dictation_selection(
    target: &crate::selection::SelectionInsertionTarget,
) -> Option<zeroize::Zeroizing<String>> {
    use crate::selection::bound_native::{Native, TextRange};
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let Some((start, length)) = lease.range() else {
            return Ok(None);
        };
        if length == 0 || length > FULL_TEXT_MAX_UTF16 as u64 {
            return Ok(None);
        }
        let native = FrozenSelectionNative { lease };
        let expected = TextRange { start, length };
        if native.guard(&control, &window).is_err()
            || native.selected_range(&control) != Ok(expected)
        {
            return Ok(None);
        }
        let selected = native
            .text(&control, expected)
            .ok()
            .map(zeroize::Zeroizing::new);
        Ok(selected.filter(|text| {
            text.encode_utf16().count() as u64 == length
                && native.selected_range(&control) == Ok(expected)
                && native.guard(&control, &window).is_ok()
        }))
    })
    .ok()
    .flatten()
}

pub(crate) fn dictation_paste_baseline(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
) -> Option<PasteReceipt> {
    paste_baseline(target, "", text)
}

pub(crate) fn paste_baseline(
    target: &crate::selection::SelectionInsertionTarget,
    source: &str,
    text: &str,
) -> Option<PasteReceipt> {
    use crate::selection::bound_native::TextRange;
    if crate::selection::is_read_only_target(target) {
        return None;
    }
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let initial = lease
            .range()
            .map(|(start, length)| TextRange { start, length });
        Ok(PasteReceipt::capture(
            &FrozenSelectionNative { lease },
            &control,
            &window,
            initial,
            source,
            text,
        ))
    })
    .ok()
    .flatten()
}

pub(crate) fn unchanged_before_write(
    target: &crate::selection::SelectionInsertionTarget,
    receipt: &PasteReceipt,
) -> bool {
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, _) = unsafe { lease.ax_objects() };
        Ok(receipt.unchanged(&FrozenSelectionNative { lease }, &control))
    })
    .unwrap_or(false)
}

pub(crate) fn dictation_paste_confirmed(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    baseline: &PasteReceipt,
    mut next_observation: impl FnMut() -> bool,
) -> bool {
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        Ok(baseline.confirm(
            &FrozenSelectionNative { lease },
            &control,
            &window,
            text,
            &mut next_observation,
        ))
    })
    .unwrap_or(false)
}

/// Terminal history stays outside the document reader. Only measure the
/// cursor and buffer length before posting a shortcut.
pub(crate) fn terminal_position(
    target: &crate::selection::SelectionInsertionTarget,
) -> Option<openless_core::text_delivery::terminal::TerminalPosition> {
    use openless_core::text_delivery::{bound_native::TextRange, terminal::TerminalPosition};
    let bundle = crate::selection::bundle_id_for_target(target)?;
    if !super::is_terminal_bundle_id(&bundle)
        || !crate::permissions::accessibility_allows(Some(&bundle))
        || crate::selection::secure_input_focused()
    {
        return None;
    }
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        if !lease.owns_keyboard_focus() {
            return Ok(None);
        }
        let (control, _) = unsafe { lease.ax_objects() };
        let position = (|| {
            let (range, units) = unsafe {
                (
                    copy_selected_range(control.cast())?,
                    copy_index_attr(control.cast(), b"AXNumberOfCharacters\0")?,
                )
            };
            TerminalPosition::capture(
                TextRange {
                    start: range.location.try_into().ok()?,
                    length: range.length.try_into().ok()?,
                },
                units.try_into().ok()?,
            )
        })();
        Ok(position)
    })
    .ok()
    .flatten()
}

pub(crate) fn observe_terminal_paste(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    before: openless_core::text_delivery::terminal::TerminalPosition,
    epoch: Option<u64>,
) -> bool {
    observe_bound_edit(target, epoch, |next| {
        before.confirms(
            text,
            || terminal_position(target),
            |range| {
                crate::selection::borrow_frozen_macos_target(target, |lease| {
                    if !lease.owns_keyboard_focus() || crate::selection::secure_input_focused() {
                        return Ok(None);
                    }
                    let (control, _) = unsafe { lease.ax_objects() };
                    // The terminal receipt may never fall back to AXValue.
                    Ok(unsafe {
                        copy_string_for_range(
                            control.cast(),
                            range.start as usize,
                            range.length as usize,
                        )
                    })
                })
                .ok()
                .flatten()
            },
            next,
        )
    })
}

pub(crate) fn observe_paste_receipt(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    baseline: &PasteReceipt,
    epoch: Option<u64>,
) -> bool {
    observe_bound_edit(target, epoch, |next| {
        dictation_paste_confirmed(target, text, baseline, next)
    })
}

/// AX can publish the caret, length and text in separate updates.
fn observe_bound_edit(
    target: &crate::selection::SelectionInsertionTarget,
    epoch: Option<u64>,
    confirm: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    let current = || {
        Instant::now() < deadline
            && !crate::selection::selection_insertion_target_is_cancelled(target)
            && openless_core::dictation_references::observed_input_epoch() == epoch
    };
    let mut pause = Duration::from_millis(12);
    current()
        && crate::selection::with_ax_deadline(deadline, || {
            confirm(&mut || {
                if !current() {
                    return false;
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(pause),
                );
                pause = (pause * 2).min(Duration::from_millis(60));
                current()
            })
        })
        && current()
}

unsafe fn copy_string_for_range(
    focused: AxUiElementRef,
    start: usize,
    len: usize,
) -> Option<String> {
    if !crate::selection::ax_read_allowed() {
        return None;
    }
    let attr = cfstring_from_static(b"AXStringForRange\0")?;
    let range = CFRange {
        location: start as isize,
        length: len as isize,
    };
    let range_value = AXValueCreate(
        K_AX_VALUE_CF_RANGE_TYPE,
        &range as *const _ as *const c_void,
    );
    if range_value.is_null() {
        CFRelease(attr);
        return None;
    }

    let mut out: CFTypeRef = std::ptr::null();
    let err = AXUIElementCopyParameterizedAttributeValue(focused, attr, range_value, &mut out);
    CFRelease(attr);
    CFRelease(range_value);
    if err != AX_ERROR_SUCCESS || out.is_null() {
        return None;
    }

    let text = if CFGetTypeID(out) == CFStringGetTypeID() {
        cfstring_to_rust(out)
    } else {
        None
    };
    CFRelease(out);
    text
}

unsafe fn copy_value_range(
    element: AxUiElementRef,
    total: Option<usize>,
    range: crate::selection::bound_native::TextRange,
) -> Option<String> {
    let end = range.start.checked_add(range.length)?;
    if end > FULL_TEXT_MAX_UTF16 as u64 || total.is_some_and(|len| len > FULL_TEXT_MAX_UTF16) {
        return None;
    }
    with_text_value(element, |value, len| {
        if total.is_some_and(|units| units != len) || end > len as u64 {
            return None;
        }
        let mut units = zeroize::Zeroizing::new(vec![0u16; range.length as usize]);
        CFStringGetCharacters(
            value,
            CFRange {
                location: range.start as isize,
                length: range.length as isize,
            },
            units.as_mut_ptr(),
        );
        String::from_utf16(&units).ok()
    })
}

unsafe fn with_text_value<T>(
    element: AxUiElementRef,
    read: impl FnOnce(CFStringRef, usize) -> Option<T>,
) -> Option<T> {
    let value = copy_attr(element, b"AXValue\0")?;
    let result = if CFGetTypeID(value) == CFStringGetTypeID() {
        usize::try_from(CFStringGetLength(value))
            .ok()
            .filter(|&len| len <= FULL_TEXT_MAX_UTF16)
            .and_then(|len| read(value, len))
    } else {
        None
    };
    CFRelease(value);
    result
}

unsafe fn copy_string_attr(element: AxUiElementRef, attribute: &[u8]) -> Option<String> {
    let value = copy_attr(element, attribute)?;
    let text = if CFGetTypeID(value) == CFStringGetTypeID() {
        cfstring_to_rust(value)
    } else {
        None
    };
    CFRelease(value);
    text
}

unsafe fn copy_index_attr(element: AxUiElementRef, attribute: &[u8]) -> Option<usize> {
    let value = copy_attr(element, attribute)?;
    if CFGetTypeID(value) != CFNumberGetTypeID() {
        CFRelease(value);
        return None;
    }
    let mut out: isize = 0;
    let ok = CFNumberGetValue(
        value,
        K_CF_NUMBER_CF_INDEX_TYPE,
        &mut out as *mut _ as *mut c_void,
    );
    CFRelease(value);
    if ok != 0 && out >= 0 {
        Some(out as usize)
    } else {
        None
    }
}

unsafe fn copy_element_attr(element: AxUiElementRef, attribute: &[u8]) -> Option<AxUiElementRef> {
    let value = copy_attr(element, attribute)?;
    if CFGetTypeID(value) == AXUIElementGetTypeID() {
        Some(value as AxUiElementRef)
    } else {
        CFRelease(value);
        None
    }
}

unsafe fn copy_attr(element: AxUiElementRef, attribute: &[u8]) -> Option<CFTypeRef> {
    if !crate::selection::ax_read_allowed() {
        return None;
    }
    let attr = cfstring_from_static(attribute)?;
    let mut value: CFTypeRef = std::ptr::null();
    let err = AXUIElementCopyAttributeValue(element, attr, &mut value);
    CFRelease(attr);
    if err != AX_ERROR_SUCCESS || value.is_null() {
        None
    } else {
        Some(value)
    }
}

unsafe fn cfstring_from_static(bytes_with_nul: &[u8]) -> Option<CFStringRef> {
    let cstr = CStr::from_bytes_with_nul(bytes_with_nul).ok()?;
    let s = CFStringCreateWithCString(std::ptr::null(), cstr.as_ptr(), K_CF_STRING_ENCODING_UTF8);
    if s.is_null() {
        None
    } else {
        Some(s)
    }
}

unsafe fn cfstring_to_rust(s: CFStringRef) -> Option<String> {
    let length = CFStringGetLength(s);
    if length < 0 {
        return None;
    }
    let mut units = vec![0u16; length as usize];
    CFStringGetCharacters(
        s,
        CFRange {
            location: 0,
            length,
        },
        units.as_mut_ptr(),
    );
    String::from_utf16(&units).ok()
}

#[derive(Debug)]
struct SendableElement(usize);
unsafe impl Send for SendableElement {}

impl Clone for SendableElement {
    fn clone(&self) -> Self {
        unsafe { Self::retained(self.as_ref()) }
    }
}

impl SendableElement {
    /// # Safety
    /// `element` must be a valid `AXUIElementRef`. This function retains it
    /// itself; the caller's ownership is unaffected (still must be released).
    unsafe fn retained(element: AxUiElementRef) -> Self {
        CFRetain(element as CFTypeRef);
        Self(element as usize)
    }

    fn as_ref(&self) -> AxUiElementRef {
        self.0 as AxUiElementRef
    }
}

impl Drop for SendableElement {
    fn drop(&mut self) {
        // SAFETY: `retained` did one CFRetain; release it in pairs here.
        unsafe { CFRelease(self.0 as CFTypeRef) };
    }
}

#[cfg(test)]
mod tests {
    use super::{caret_offset_from_location, classify_document_length, DocumentLength};

    #[test]
    fn unknown_document_length_is_not_safe_for_a_full_value_read() {
        assert_eq!(
            classify_document_length(None, 20_000),
            DocumentLength::Unknown
        );
    }

    #[test]
    fn small_document_length_allows_a_full_value_read() {
        assert_eq!(
            classify_document_length(Some(20_000), 20_000),
            DocumentLength::WithinLimit(20_000)
        );
    }

    #[test]
    fn large_document_length_requires_a_bounded_range_read() {
        assert_eq!(
            classify_document_length(Some(20_001), 20_000),
            DocumentLength::OverLimit(20_001)
        );
    }

    #[test]
    fn a_negative_caret_location_is_not_the_start_of_the_document() {
        assert_eq!(caret_offset_from_location(0), Some(0), "光标真在开头");
        assert_eq!(caret_offset_from_location(42), Some(42));
        assert_eq!(
            caret_offset_from_location(-1),
            None,
            "kCFNotFound：没有光标"
        );
        assert_eq!(caret_offset_from_location(isize::MIN), None);
    }
}

#[cfg(test)]
mod live_editor;
