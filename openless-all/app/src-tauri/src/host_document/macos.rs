//! macOS Accessibility document reader (blocking AX FFI, UTF-16 index conversion).

use std::ffi::{c_void, CStr};
use std::os::raw::c_char;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_foundation::runloop::{
    kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopRunResult, CFRunLoopSource, CFRunLoopSourceRef,
};

use super::{
    evaluate_gate, minimal_edit, plan_window, utf16_offset_to_char_offset, window_around_cursor,
    EditPair, GateInputs, ReadOutcome, AX_MESSAGING_TIMEOUT_SECS,
};

mod context;
pub(crate) use context::capture as capture_document_context;
mod edit_observation;
pub(crate) use edit_observation::{
    record_key as record_learning_key, spawn as spawn_edit_watcher,
};

/// UTF-16 length threshold above which reads use `AXStringForRange` instead of full `AXValue`.
const FULL_TEXT_MAX_UTF16: usize = 20_000;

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

#[repr(C)]
pub(crate) struct OpaqueAxRef(c_void);
pub(crate) type AxUiElementRef = *mut OpaqueAxRef;
type CFStringRef = *const c_void;
type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFTypeId = usize;
type AxError = i32;
type AxValueRef = *const c_void;

/// CoreFoundation's `CFRange` (`CFIndex` = `isize`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CFRange {
    location: isize,
    length: isize,
}

const AX_ERROR_SUCCESS: AxError = 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_AX_VALUE_CF_RANGE_TYPE: i32 = 4;
/// `kCFNumberCFIndexType` — read as `CFIndex` (isize), matching AX's index width.
const K_CF_NUMBER_CF_INDEX_TYPE: i32 = 14;

/// Opaque handle for AXObserver.
#[repr(C)]
pub(crate) struct OpaqueAxObserver(c_void);
pub(crate) type AxObserverRef = *mut OpaqueAxObserver;

type AxObserverCallback = unsafe extern "C" fn(
    observer: AxObserverRef,
    element: AxUiElementRef,
    notification: CFStringRef,
    refcon: *mut c_void,
);

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementGetTypeID() -> CFTypeId;
    pub(crate) fn AXUIElementCreateApplication(pid: i32) -> AxUiElementRef;
    pub(crate) fn AXUIElementGetPid(element: AxUiElementRef, pid: *mut i32) -> AxError;
    pub(crate) fn AXObserverCreate(
        application: i32,
        callback: AxObserverCallback,
        observer: *mut AxObserverRef,
    ) -> AxError;
    pub(crate) fn AXObserverAddNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
        refcon: *mut c_void,
    ) -> AxError;
    fn AXObserverRemoveNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
    ) -> AxError;
    pub(crate) fn AXObserverGetRunLoopSource(observer: AxObserverRef) -> CFRunLoopSourceRef;
    pub(crate) fn AXUIElementSetMessagingTimeout(element: AxUiElementRef, timeout: f32) -> AxError;
    pub(crate) fn AXUIElementCopyAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub(crate) fn AXUIElementSetAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AxError;
    fn AXUIElementIsAttributeSettable(
        element: AxUiElementRef,
        attribute: CFStringRef,
        settable: *mut u8,
    ) -> AxError;
    pub(crate) fn AXUIElementCopyParameterizedAttributeValue(
        element: AxUiElementRef,
        parameterized_attribute: CFStringRef,
        parameter: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub(crate) fn AXValueGetValue(value: AxValueRef, value_type: i32, out: *mut c_void) -> u8;
    fn AXValueGetTypeID() -> CFTypeId;
    fn AXValueGetType(value: AxValueRef) -> i32;
    pub(crate) fn AXValueCreate(value_type: i32, value_ptr: *const c_void) -> AxValueRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeId;
    fn CFStringGetTypeID() -> CFTypeId;
    fn CFNumberGetTypeID() -> CFTypeId;
    fn CFStringCreateWithCString(
        allocator: CFAllocatorRef,
        cstr: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetLength(s: CFStringRef) -> isize;
    fn CFStringGetCharacters(s: CFStringRef, range: CFRange, buffer: *mut u16);
    fn CFNumberGetValue(number: CFTypeRef, number_type: i32, value_ptr: *mut c_void) -> u8;
}

/// Result of acquiring the focused element. The caller must `CFRelease` the ref in `Ready`.
enum GatedElement {
    Ready(AxUiElementRef),
    Blocked(super::BlockReason),
    Unavailable(&'static str),
}

/// Acquires the focused `AXUIElementRef` with messaging timeout after checking the safety gate.
unsafe fn focused_element_passing_the_gate(mut gate: GateInputs) -> GatedElement {
    if let Some(reason) = evaluate_gate(&gate) {
        return GatedElement::Blocked(reason);
    }

    let Some(front_pid) = crate::selection::current_front_app_pid() else {
        return GatedElement::Unavailable("no foreground application");
    };
    let application = AXUIElementCreateApplication(front_pid);
    if application.is_null() {
        return GatedElement::Unavailable("application AX element unavailable");
    }
    AXUIElementSetMessagingTimeout(application, AX_MESSAGING_TIMEOUT_SECS);
    let focused = copy_element_attr(application, b"AXFocusedUIElement\0");
    CFRelease(application as CFTypeRef);

    let Some(focused) = focused else {
        return GatedElement::Unavailable("no focused UI element (AX permission or no focus)");
    };
    AXUIElementSetMessagingTimeout(focused, AX_MESSAGING_TIMEOUT_SECS);

    let mut pid: i32 = 0;
    let owner = (AXUIElementGetPid(focused, &mut pid) == AX_ERROR_SUCCESS && pid > 0)
        .then(|| crate::selection::bundle_id_for_pid(pid))
        .flatten();
    let Some(owner) = owner else {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Unavailable("could not confirm which app owns the focused element");
    };
    if crate::selection::current_front_app_pid() != Some(pid) {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Unavailable("foreground application changed during AX capture");
    }
    gate.bundle_id = Some(owner);
    gate.secure_input = crate::unicode_keystroke::is_secure_input_enabled();
    gate.role = copy_string_attr(focused, b"AXRole\0");
    gate.subrole = copy_string_attr(focused, b"AXSubrole\0");
    if let Some(reason) = evaluate_gate(&gate) {
        CFRelease(focused as CFTypeRef);
        return GatedElement::Blocked(reason);
    }

    GatedElement::Ready(focused)
}

/// Synchronously reads the document window around the cursor (must run in `spawn_blocking`).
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

/// Reads the start of `AXSelectedTextRange` — with no selection it is the caret position (length == 0).
unsafe fn copy_caret_offset(focused: AxUiElementRef) -> Option<usize> {
    let range = copy_selected_range(focused)?;
    caret_offset_from_location(range.location)
}

/// Converts a non-negative `AXSelectedTextRange` location to a caret offset (`None` if negative).
fn caret_offset_from_location(location: isize) -> Option<usize> {
    (location >= 0).then_some(location as usize)
}

unsafe fn copy_selected_range(focused: AxUiElementRef) -> Option<CFRange> {
    let value = copy_attr(focused, b"AXSelectedTextRange\0")?;
    let range = crate::selection::bound_native::checked_range(
        || CFGetTypeID(value) == AXValueGetTypeID(),
        || AXValueGetType(value as AxValueRef) == K_AX_VALUE_CF_RANGE_TYPE,
        || {
            let mut range = CFRange::default();
            (AXValueGetValue(value as AxValueRef, K_AX_VALUE_CF_RANGE_TYPE,
                &mut range as *mut _ as *mut c_void) != 0).then_some(range)
        },
    );
    CFRelease(value);
    range
}

/// Returns the focused element's `(location, length)` selection coordinates.
pub(crate) fn focused_input_position() -> Option<(u64, u64)> {
    unsafe {
        let GatedElement::Ready(element) = focused_element_passing_the_gate(voice_edit_gate()) else {
            return None;
        };
        let range = copy_selected_range(element);
        CFRelease(element as CFTypeRef);
        let range = range.filter(|range| range.location >= 0 && range.length >= 0)?;
        Some((range.location as u64, range.length as u64))
    }
}

#[derive(Debug, Clone)]
pub(super) struct VoiceEditTarget {
    element: SendableElement,
    text: String,
    selection_utf16: CFRange,
}

fn voice_edit_gate() -> GateInputs {
    GateInputs {
        secure_input: crate::unicode_keystroke::is_secure_input_enabled(),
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
        native.guard(&control, &window).map_err(|error| error.message().to_string())?;
        let result = read(lease)?;
        native.guard(&control, &window).map_err(|error| error.message().to_string())?;
        Ok(result)
    })
}

struct FrozenSelectionNative<'a, 'owner> {
    lease: &'a crate::selection::FrozenMacosTarget<'owner>,
}

impl crate::selection::bound_native::Native for FrozenSelectionNative<'_, '_> {
    type Control = *mut c_void;
    type Window = *mut c_void;

    fn guard(&self, control: &Self::Control, window: &Self::Window)
        -> Result<(), crate::selection::bound_native::Failure>
    {
        use crate::selection::bound_native::Failure;
        unsafe {
            if crate::permissions::check_accessibility() != crate::permissions::PermissionStatus::Granted
                || crate::unicode_keystroke::is_secure_input_enabled()
            {
                return Err(Failure::Unavailable);
            }
            let (owned_control, owned_window) = self.lease.ax_objects();
            if CFGetTypeID((*control).cast()) != AXUIElementGetTypeID()
                || CFGetTypeID((*window).cast()) != AXUIElementGetTypeID()
            {
                return Err(Failure::Unavailable);
            }
            if CFEqual((*control).cast(), owned_control.cast()) == 0
                || CFEqual((*window).cast(), owned_window.cast()) == 0
                || !self.lease.is_current()
            {
                return Err(Failure::TargetChanged);
            }
            let element = (*control).cast::<OpaqueAxRef>();
            let window = (*window).cast::<OpaqueAxRef>();
            for object in [element, window] {
                AXUIElementSetMessagingTimeout(object, AX_MESSAGING_TIMEOUT_SECS);
                let mut pid = 0;
                if AXUIElementGetPid(object, &mut pid) != AX_ERROR_SUCCESS
                    || pid != self.lease.process_id()
                {
                    return Err(Failure::TargetChanged);
                }
            }
            let owner_window = copy_element_attr(element, b"AXWindow\0").ok_or(Failure::Unavailable)?;
            let same_window = CFEqual(owner_window.cast(), window.cast()) != 0;
            CFRelease(owner_window.cast());
            if !same_window { return Err(Failure::TargetChanged); }
            let bundle_id = crate::selection::bundle_id_for_pid(self.lease.process_id())
                .ok_or(Failure::Unavailable)?;
            let role = copy_string_attr(element, b"AXRole\0").ok_or(Failure::Unavailable)?;
            let gate = GateInputs {
                secure_input: crate::unicode_keystroke::is_secure_input_enabled(),
                bundle_id: Some(bundle_id),
                role: Some(role),
                subrole: copy_string_attr(element, b"AXSubrole\0"),
            };
            if evaluate_gate(&gate).is_some() { return Err(Failure::Unavailable); }
            if !self.lease.is_current() { return Err(Failure::TargetChanged); }
            Ok(())
        }
    }

    fn selected_range(&self, control: &Self::Control)
        -> Result<crate::selection::bound_native::TextRange, crate::selection::bound_native::Failure>
    {
        use crate::selection::bound_native::{Failure, TextRange};
        let range = unsafe { copy_selected_range((*control).cast()) }.ok_or(Failure::Unavailable)?;
        Ok(TextRange {
            start: u64::try_from(range.location).map_err(|_| Failure::Unavailable)?,
            length: u64::try_from(range.length).map_err(|_| Failure::Unavailable)?,
        })
    }

    fn text(&self, control: &Self::Control, range: crate::selection::bound_native::TextRange)
        -> Result<String, crate::selection::bound_native::Failure>
    {
        use crate::selection::bound_native::Failure;
        let end = range.start.checked_add(range.length).ok_or(Failure::Unavailable)?;
        isize::try_from(end).map_err(|_| Failure::Unavailable)?;
        unsafe {
            let element = (*control).cast();
            copy_string_for_range(element, range.start as usize, range.length as usize)
                .or_else(|| {
                    let selected = copy_selected_range(element)?;
                    if selected.location as u64 != range.start || selected.length as u64 != range.length {
                        return None;
                    }
                    copy_string_attr(element, b"AXSelectedText\0")
                        .filter(|text| text.encode_utf16().count() as u64 == range.length)
                })
                .or_else(|| {
                    let total = copy_index_attr(element, b"AXNumberOfCharacters\0")?;
                    if total > FULL_TEXT_MAX_UTF16 { return None; }
                    let value = copy_string_attr(element, b"AXValue\0")?;
                    let utf16: Vec<_> = value.encode_utf16().collect();
                    if utf16.len() != total { return None; }
                    String::from_utf16(utf16.get(range.start as usize..end as usize)?).ok()
                })
                .ok_or(Failure::Unavailable)
        }
    }

    fn writable(&self, control: &Self::Control) -> Result<(), crate::selection::bound_native::Failure> {
        use crate::selection::bound_native::Failure;
        unsafe {
            let attribute = cfstring_from_static(b"AXSelectedText\0").ok_or(Failure::Unavailable)?;
            let mut settable = 0u8;
            let result = AXUIElementIsAttributeSettable((*control).cast(), attribute, &mut settable);
            CFRelease(attribute);
            if result != AX_ERROR_SUCCESS || settable == 0 { return Err(Failure::Unavailable); }
            Ok(())
        }
    }

    fn submit(&self, control: &Self::Control, replacement: &str)
        -> Result<(), crate::selection::bound_native::Failure>
    {
        use crate::selection::bound_native::Failure;
        unsafe {
            let value = core_foundation::string::CFString::new(replacement);
            let attribute = cfstring_from_static(b"AXSelectedText\0").ok_or(Failure::Unavailable)?;
            let result = AXUIElementSetAttributeValue((*control).cast(), attribute,
                value.as_concrete_TypeRef().cast());
            CFRelease(attribute);
            if result != AX_ERROR_SUCCESS { return Err(Failure::WriteUnconfirmed); }
            Ok(())
        }
    }
}

/// Replaces the explicit selection on the frozen AX control.
pub(super) fn replace_selection_direct(
    target: &crate::selection::SelectionInsertionTarget,
    original: &str,
    replacement: &str,
) -> Result<(), String> {
    use crate::selection::bound_native::{self, Binding, TextRange};
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let (start, length) = lease.range().ok_or("selectionPolishTargetUnavailable")?;
        let binding = Binding { control, window, range: TextRange { start, length } };
        bound_native::replace(&FrozenSelectionNative { lease }, &binding, original, replacement)
            .map_err(|error| error.message().to_string())
    })
}

pub(crate) fn selection_paste_is_safe(
    target: &crate::selection::SelectionInsertionTarget,
    original: &str,
) -> bool {
    use crate::selection::bound_native::{self, Binding, TextRange};
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let (start, length) = lease.range().filter(|(_, length)| *length > 0)
            .ok_or("selectionPolishTargetUnavailable")?;
        let binding = Binding { control, window, range: TextRange { start, length } };
        bound_native::verify(&FrozenSelectionNative { lease }, &binding, original)
            .map_err(|error| error.message().to_string())
    }).is_ok()
}

pub(crate) fn selection_replacement_confirmed(
    target: &crate::selection::SelectionInsertionTarget,
    replacement: &str,
) -> bool {
    use crate::selection::bound_native::{self, Binding, TextRange};
    crate::selection::borrow_frozen_macos_target(target, |lease| {
        let (control, window) = unsafe { lease.ax_objects() };
        let (start, length) = lease.range().ok_or("selectionPolishTargetUnavailable")?;
        let binding = Binding { control, window, range: TextRange { start, length } };
        bound_native::confirm_replacement(&FrozenSelectionNative { lease }, &binding, replacement)
            .map_err(|error| error.message().to_string())
    }).is_ok()
}

/// Tracks posted keyboard input against the original AX control's caret.
pub(crate) struct KeyboardDelivery {
    element: AxUiElementRef,
    pid: i32,
    window: Option<AxUiElementRef>,
    progress: KeyboardDeliveryProgress,
}

impl KeyboardDelivery {
    pub(crate) fn capture() -> Option<Self> {
        let gate = GateInputs {
            secure_input: crate::unicode_keystroke::is_secure_input_enabled(),
            bundle_id: crate::selection::current_front_app_parts().1,
            ..GateInputs::default()
        };
        // SAFETY: the shared gate returns a retained AX element with a messaging
        // timeout. This thread owns it until Drop, including failed caret reads.
        unsafe {
            let GatedElement::Ready(element) = focused_element_passing_the_gate(gate) else {
                return None;
            };
            let mut pid: i32 = 0;
            let pid = if AXUIElementGetPid(element, &mut pid) == AX_ERROR_SUCCESS && pid > 0 {
                pid
            } else {
                0
            };
            let window = copy_element_attr(element, b"AXWindow\0");
            Some(Self {
                element,
                pid,
                window,
                progress: KeyboardDeliveryProgress::new(copy_caret_offset(element)),
            })
        }
    }

    pub(crate) fn is_focused(&self) -> bool {
        unsafe {
            let GatedElement::Ready(focused) = focused_element_passing_the_gate(voice_edit_gate())
            else {
                return false;
            };
            let same = CFEqual(focused as CFTypeRef, self.element as CFTypeRef) != 0;
            CFRelease(focused as CFTypeRef);
            same
        }
    }

    /// Re-anchors to a re-rendered AX element in the same app and window when no user input occurred.
    pub(crate) fn reanchor_if_same_window(&mut self, no_user_input: bool) -> bool {
        unsafe {
            let GatedElement::Ready(focused) = focused_element_passing_the_gate(voice_edit_gate())
            else {
                return false;
            };
            if CFEqual(focused as CFTypeRef, self.element as CFTypeRef) != 0 {
                CFRelease(focused as CFTypeRef);
                return true;
            }
            if !no_user_input || self.pid <= 0 {
                CFRelease(focused as CFTypeRef);
                return false;
            }
            let mut focused_pid: i32 = 0;
            if AXUIElementGetPid(focused, &mut focused_pid) != AX_ERROR_SUCCESS
                || focused_pid != self.pid
            {
                CFRelease(focused as CFTypeRef);
                return false;
            }
            let focused_window = copy_element_attr(focused, b"AXWindow\0");
            let same_window = match (self.window, focused_window) {
                (Some(old_window), Some(new_window)) => {
                    CFEqual(old_window as CFTypeRef, new_window as CFTypeRef) != 0
                }
                (None, _) | (_, None) => true,
            };
            if same_window {
                log::info!(
                    "[insertion] re-anchored macOS streaming focus within same window pid={}",
                    self.pid
                );
                CFRelease(self.element as CFTypeRef);
                self.element = focused;
                if let Some(new_window) = focused_window {
                    if let Some(old_window) = self.window.replace(new_window) {
                        CFRelease(old_window as CFTypeRef);
                    }
                }
                self.progress.expected = None;
                true
            } else {
                if let Some(new_window) = focused_window {
                    CFRelease(new_window as CFTypeRef);
                }
                CFRelease(focused as CFTypeRef);
                false
            }
        }
    }

    pub(crate) fn record_posted(
        &mut self,
        posted_text: &str,
        newline_mode: crate::types::MacosNewlineMode,
    ) {
        self.progress.record_posted(posted_text, newline_mode);
    }

    /// Runs the terminal caret-confirmation barrier on the worker thread.
    pub(crate) fn finish(self) -> KeyboardDeliveryOutcome {
        let started = Instant::now();
        let outcome = match self.progress.expected() {
            DeliveryExpectation::NothingPosted => KeyboardDeliveryOutcome::Delivered,
            DeliveryExpectation::Unavailable => KeyboardDeliveryOutcome::Unavailable,
            DeliveryExpectation::Caret { start, expected } => wait_for_caret_delivery(
                start,
                expected,
                || {
                    if crate::unicode_keystroke::is_secure_input_enabled() {
                        return None;
                    }
                    // SAFETY: self retains the original control on this worker.
                    unsafe { copy_selected_range(self.element) }.and_then(|range| {
                        if range.length < 0 {
                            return None;
                        }
                        caret_offset_from_location(range.location)
                            .map(|offset| (offset, range.length))
                    })
                },
                || started.elapsed(),
                || std::thread::sleep(Duration::from_millis(10)),
            ),
        };
        log::info!(
            "[insertion] final keyboard delivery outcome={outcome:?} elapsed_ms={}",
            started.elapsed().as_millis()
        );
        outcome
    }
}

impl Drop for KeyboardDelivery {
    fn drop(&mut self) {
        // SAFETY: capture/reanchor owns exactly one retained reference per field.
        unsafe {
            CFRelease(self.element as CFTypeRef);
            if let Some(window) = self.window.take() {
                CFRelease(window as CFTypeRef);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardDeliveryOutcome {
    Delivered,
    Unavailable,
    NoProgress,
    TimedOut,
}

const DELIVERY_NO_PROGRESS_BUDGET: Duration = Duration::from_millis(250);
const DELIVERY_TOTAL_BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq)]
enum DeliveryExpectation {
    NothingPosted,
    Unavailable,
    Caret { start: usize, expected: usize },
}

#[derive(Debug)]
struct KeyboardDeliveryProgress {
    start: Option<usize>,
    expected: Option<usize>,
    posted: bool,
}

impl KeyboardDeliveryProgress {
    fn new(start: Option<usize>) -> Self {
        Self {
            start,
            expected: start,
            posted: false,
        }
    }

    fn record_posted(&mut self, text: &str, newline_mode: crate::types::MacosNewlineMode) {
        let mut units = 0usize;
        for ch in text.chars().filter(|ch| *ch != '\r') {
            self.posted = true;
            units = units.saturating_add(ch.len_utf16());
            if ch == '\n' && newline_mode == crate::types::MacosNewlineMode::Return {
                self.expected = None;
            }
        }
        self.expected = self.expected.and_then(|offset| offset.checked_add(units));
    }

    fn expected(&self) -> DeliveryExpectation {
        if !self.posted {
            return DeliveryExpectation::NothingPosted;
        }
        match (self.start, self.expected) {
            (Some(start), Some(expected)) => DeliveryExpectation::Caret { start, expected },
            _ => DeliveryExpectation::Unavailable,
        }
    }
}

fn wait_for_caret_delivery(
    start: usize,
    expected: usize,
    mut read: impl FnMut() -> Option<(usize, isize)>,
    mut elapsed: impl FnMut() -> Duration,
    mut pause: impl FnMut(),
) -> KeyboardDeliveryOutcome {
    let mut high_water = start;
    let mut last_progress = Duration::ZERO;
    loop {
        let now = elapsed();
        if now >= DELIVERY_TOTAL_BUDGET {
            return KeyboardDeliveryOutcome::TimedOut;
        }
        if now.saturating_sub(last_progress) >= DELIVERY_NO_PROGRESS_BUDGET {
            return KeyboardDeliveryOutcome::NoProgress;
        }
        let Some((offset, selected_length)) = read() else {
            return KeyboardDeliveryOutcome::Unavailable;
        };
        let now = elapsed();
        if now >= DELIVERY_TOTAL_BUDGET {
            return KeyboardDeliveryOutcome::TimedOut;
        }
        if selected_length == 0 && offset >= expected {
            return KeyboardDeliveryOutcome::Delivered;
        }
        if offset > high_water {
            high_water = offset;
            last_progress = now;
        }
        if now.saturating_sub(last_progress) >= DELIVERY_NO_PROGRESS_BUDGET {
            return KeyboardDeliveryOutcome::NoProgress;
        }
        pause();
    }
}

#[cfg(test)]
mod keyboard_delivery_tests {
    use super::*;
    use crate::types::MacosNewlineMode;
    use std::cell::Cell;

    #[test]
    fn cumulative_receipt_counts_only_posted_unicode_and_ignores_swallowed_cr() {
        let mut progress = KeyboardDeliveryProgress::new(Some(7));
        assert_eq!(progress.expected(), DeliveryExpectation::NothingPosted);
        progress.record_posted("A🙂\r", MacosNewlineMode::ShiftReturn);
        progress.record_posted("\n界", MacosNewlineMode::ShiftReturn);
        assert_eq!(
            progress.expected(),
            DeliveryExpectation::Caret {
                start: 7,
                expected: 12
            }
        );
    }

    #[test]
    fn submitting_return_and_unknown_offsets_keep_posted_input_fallback() {
        let mut progress = KeyboardDeliveryProgress::new(Some(5));
        progress.record_posted("first", MacosNewlineMode::Return);
        progress.record_posted("\nsecond", MacosNewlineMode::Return);
        progress.record_posted("more", MacosNewlineMode::Return);
        assert_eq!(progress.expected(), DeliveryExpectation::Unavailable);
        let mut unknown = KeyboardDeliveryProgress::new(None);
        unknown.record_posted("text", MacosNewlineMode::ShiftReturn);
        assert_eq!(unknown.expected(), DeliveryExpectation::Unavailable);
        let mut cr = KeyboardDeliveryProgress::new(None);
        cr.record_posted("\r", MacosNewlineMode::Return);
        assert_eq!(cr.expected(), DeliveryExpectation::NothingPosted);
    }

    #[test]
    fn delivery_offset_overflow_does_not_wrap_into_a_false_receipt() {
        let mut progress = KeyboardDeliveryProgress::new(Some(usize::MAX));
        progress.record_posted("x", MacosNewlineMode::ShiftReturn);
        assert_eq!(progress.expected(), DeliveryExpectation::Unavailable);
    }

    #[test]
    fn final_delivery_waits_for_the_cumulative_end_not_a_selected_range() {
        let mut samples = [(120, 20), (101, 0), (119, 0), (120, 0)].into_iter();
        let clock = Cell::new(Duration::ZERO);
        assert_eq!(
            wait_for_caret_delivery(
                100,
                120,
                || samples.next(),
                || clock.get(),
                || clock.set(clock.get() + Duration::from_millis(10))
            ),
            KeyboardDeliveryOutcome::Delivered
        );
        assert_eq!(clock.get(), Duration::from_millis(30));
    }

    #[test]
    fn stale_readable_caret_stops_after_short_no_progress_budget() {
        let clock = Cell::new(Duration::ZERO);
        assert_eq!(
            wait_for_caret_delivery(
                100,
                120,
                || Some((100, 0)),
                || clock.get(),
                || clock.set(clock.get() + Duration::from_millis(10))
            ),
            KeyboardDeliveryOutcome::NoProgress
        );
        assert_eq!(clock.get(), DELIVERY_NO_PROGRESS_BUDGET);
    }

    #[test]
    fn progressing_target_can_take_longer_than_one_no_progress_budget() {
        let clock = Cell::new(Duration::ZERO);
        let offset = Cell::new(0);
        assert_eq!(
            wait_for_caret_delivery(
                0,
                5,
                || {
                    offset.set(offset.get() + 1);
                    Some((offset.get(), 0))
                },
                || clock.get(),
                || clock.set(clock.get() + Duration::from_millis(200))
            ),
            KeyboardDeliveryOutcome::Delivered
        );
        assert_eq!(clock.get(), Duration::from_millis(800));
    }

    #[test]
    fn even_progressing_targets_have_a_hard_deadline() {
        let clock = Cell::new(Duration::ZERO);
        let offset = Cell::new(0);
        assert_eq!(
            wait_for_caret_delivery(
                0,
                usize::MAX,
                || {
                    offset.set(offset.get() + 1);
                    Some((offset.get(), 0))
                },
                || clock.get(),
                || clock.set(clock.get() + Duration::from_millis(100))
            ),
            KeyboardDeliveryOutcome::TimedOut
        );
        assert_eq!(clock.get(), DELIVERY_TOTAL_BUDGET);
    }

    #[test]
    fn unavailable_range_never_waits() {
        assert_eq!(
            wait_for_caret_delivery(
                0,
                5,
                || None,
                || Duration::ZERO,
                || panic!("unavailable target must not wait")
            ),
            KeyboardDeliveryOutcome::Unavailable
        );
    }

    #[test]
    fn a_slow_ax_read_cannot_extend_the_total_deadline() {
        let clock = Cell::new(Duration::ZERO);
        assert_eq!(
            wait_for_caret_delivery(
                0,
                5,
                || {
                    clock.set(DELIVERY_TOTAL_BUDGET);
                    Some((5, 0))
                },
                || clock.get(),
                || panic!("deadline already elapsed"),
            ),
            KeyboardDeliveryOutcome::TimedOut
        );
    }
}

/// `AXStringForRange(range)` — copies only the span near the cursor across the process boundary.
unsafe fn copy_string_for_range(
    focused: AxUiElementRef,
    start: usize,
    len: usize,
) -> Option<String> {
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

/// Reads an AX attribute as a `String`, verifying it is a `CFString`.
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

/// Reads the raw CFTypeRef of any attribute. **Caller must `CFRelease`.**
unsafe fn copy_attr(element: AxUiElementRef, attribute: &[u8]) -> Option<CFTypeRef> {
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
    CFStringGetCharacters(s, CFRange { location: 0, length }, units.as_mut_ptr());
    String::from_utf16(&units).ok()
}

/// `Send` wrapper retaining an `AXUIElementRef` across threads.
#[derive(Debug)]
struct SendableElement(usize);
unsafe impl Send for SendableElement {}

impl Clone for SendableElement {
    fn clone(&self) -> Self {
        unsafe { Self::retained(self.as_ref()) }
    }
}

impl SendableElement {
    /// SAFETY: `element` must be a valid `AXUIElementRef`; retained for the wrapper's lifetime.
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

/// Manages live transcript composition in the captured AX control range.
pub(crate) struct LiveComposition {
    target: VoiceEditTarget,
    original: String,
    original_selection: CFRange,
    start: usize,
    end: usize,
    wrote: bool,
}

impl LiveComposition {
    pub(crate) fn has_written(&self) -> bool {
        self.wrote
    }

    pub(crate) fn capture() -> Result<Self, String> {
        match crate::selection::current_front_app_pid() {
            Some(pid) if pid != std::process::id() as i32 => {}
            _ => return Err("liveInputTargetUnavailable".into()),
        }
        let (_, _, target) = capture_voice_edit_target()?;
        let mut owner_pid = 0;
        if unsafe { AXUIElementGetPid(target.element.as_ref(), &mut owner_pid) } != AX_ERROR_SUCCESS
            || owner_pid <= 0
            || owner_pid == std::process::id() as i32
        {
            return Err("liveInputTargetUnavailable".into());
        }
        let start =
            utf16_offset_to_char_offset(&target.text, target.selection_utf16.location as usize);
        let end = utf16_offset_to_char_offset(
            &target.text,
            (target.selection_utf16.location + target.selection_utf16.length) as usize,
        );
        let original = target.text.chars().skip(start).take(end - start).collect();
        let original_selection = target.selection_utf16;
        Ok(Self {
            target,
            original,
            original_selection,
            start,
            end,
            wrote: false,
        })
    }

    pub(crate) fn replace(&mut self, text: &str) -> Result<(), String> {
        unsafe {
            let GatedElement::Ready(current) = focused_element_passing_the_gate(voice_edit_gate())
            else {
                return Err("liveInputTargetUnavailable".into());
            };
            let same = CFEqual(
                current as CFTypeRef,
                self.target.element.as_ref() as CFTypeRef,
            ) != 0;
            CFRelease(current as CFTypeRef);
            if !same
                || voice_edit_text(self.target.element.as_ref()).as_deref()
                    != Some(&self.target.text)
                || copy_selected_range(self.target.element.as_ref())
                    != Some(self.target.selection_utf16)
            {
                return Err("liveInputTargetChanged".into());
            }
            let start = self
                .target
                .text
                .chars()
                .take(self.start)
                .collect::<String>();
            let suffix = self.target.text.chars().skip(self.end).collect::<String>();
            let range = CFRange {
                location: start.encode_utf16().count() as isize,
                length: self
                    .target
                    .text
                    .chars()
                    .skip(self.start)
                    .take(self.end - self.start)
                    .collect::<String>()
                    .encode_utf16()
                    .count() as isize,
            };
            set_voice_edit_selection(self.target.element.as_ref(), range)?;
            let value = std::ffi::CString::new(text).map_err(|_| "liveInputInvalidText")?;
            let value = CFStringCreateWithCString(
                std::ptr::null(),
                value.as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );
            let attr = cfstring_from_static(b"AXSelectedText\0").ok_or("liveInputUnavailable")?;
            self.wrote = true;
            let result = AXUIElementSetAttributeValue(self.target.element.as_ref(), attr, value);
            CFRelease(attr);
            CFRelease(value);
            if result != AX_ERROR_SUCCESS {
                return Err("liveInputUnsupportedEditor".into());
            }
            let expected = format!("{start}{text}{suffix}");
            if voice_edit_text(self.target.element.as_ref()).as_deref() != Some(&expected) {
                return Err("liveInputEditorTransformedText".into());
            }
            self.end = self.start + text.chars().count();
            self.target.text = expected;
            self.target.selection_utf16 = copy_selected_range(self.target.element.as_ref())
                .ok_or("liveInputCaretUnavailable")?;
            Ok(())
        }
    }

    pub(crate) fn cancel(&mut self) -> Result<(), String> {
        if !self.wrote {
            return Ok(());
        }
        self.replace(&self.original.clone())?;
        unsafe { set_voice_edit_selection(self.target.element.as_ref(), self.original_selection) }
    }
}

#[cfg(test)]
mod live_composition_acceptance {
    use super::*;

    #[test]
    #[ignore = "requires the foreground disposable native-live-input-fixture app"]
    fn live_original_translation_cancel_and_user_caret_changes() {
        unsafe extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        assert!(
            unsafe { AXIsProcessTrusted() },
            "native acceptance executable needs Accessibility permission"
        );
        println!(
            "fixture_front={:?}",
            crate::selection::current_front_app_parts()
        );
        unsafe {
            match focused_element_passing_the_gate(voice_edit_gate()) {
                GatedElement::Ready(element) => {
                    println!(
                        "fixture_role={:?} chars={:?} range={:?}",
                        copy_string_attr(element, b"AXRole\0"),
                        copy_index_attr(element, b"AXNumberOfCharacters\0"),
                        copy_selected_range(element)
                    );
                    CFRelease(element as CFTypeRef);
                }
                GatedElement::Blocked(reason) => println!("fixture_gate_blocked={reason:?}"),
                GatedElement::Unavailable(reason) => println!("fixture_unavailable={reason}"),
            }
        }
        let (baseline, _, _) = capture_voice_edit_target().expect("fixture accessibility");
        assert_eq!(
            baseline, "before 原文 after",
            "refuse to modify a non-fixture editor"
        );
        let delivery = KeyboardDelivery::capture().expect("fixture keyboard delivery target");
        assert!(delivery.is_focused());
        let mut live = LiveComposition::capture().unwrap();
        live.replace("这是一段实时原文").unwrap();
        assert_eq!(
            capture_voice_edit_target().unwrap().0,
            "before 这是一段实时原文 after"
        );
        live.replace("This is the final translation.").unwrap();
        assert_eq!(
            capture_voice_edit_target().unwrap().0,
            "before This is the final translation. after"
        );
        live.cancel().unwrap();
        assert_eq!(capture_voice_edit_target().unwrap().0, baseline);
        let mut live = LiveComposition::capture().unwrap();
        unsafe {
            set_voice_edit_selection(
                live.target.element.as_ref(),
                CFRange {
                    location: 0,
                    length: 0,
                },
            )
            .unwrap();
        }
        assert!(live
            .replace("must not overwrite manual cursor changes")
            .is_err());
        assert_eq!(capture_voice_edit_target().unwrap().0, baseline);
        println!("NATIVE_LIVE_INPUT=PASS partial=replace final=translation cancel=baseline caret_change=refused");
    }
}
