pub(crate) use openless_desktop_host::selection::bound_native;
use openless_desktop_host::selection::{direct_delivery, target_position};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub(crate) struct SelectionInsertionTarget {
    pub(crate) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    dictation_position: Option<(u64, u64)>,
    pub(crate) original_clipboard: std::sync::Arc<parking_lot::Mutex<Option<u64>>>,

    macos: Option<MacosSelectionTarget>,
}

#[derive(Debug, Clone)]
struct MacosSelectionTarget {
    front_app: Option<String>,
    name: Option<String>,
    bundle_id: Option<String>,
    front_app_pid: Option<i32>,
    dictation_window: Option<u32>,
    dictation_element: Option<std::sync::Arc<macos_ax::FocusedElement>>,
    dictation_ax_window: Option<std::sync::Arc<macos_ax::FocusedElement>>,
    /// Whether the focused element itself exposed AXWindow. Qt/QML editors
    /// (e.g. LINE) do not; only that membership read is skipped in that case.
    element_exposes_ax_window: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionInsertionTargetValidation {
    Valid,
    TargetUnavailable,
    TargetChanged,
    SelectionChanged,
}

impl SelectionInsertionTargetValidation {
    pub(crate) const fn error_code(self) -> Option<&'static str> {
        match self {
            Self::Valid => None,
            Self::TargetUnavailable => Some("selectionPolishTargetUnavailable"),
            Self::TargetChanged => Some("selectionPolishTargetChanged"),
            Self::SelectionChanged => Some("selectionPolishSelectionChanged"),
        }
    }
}

pub(crate) fn capture_selection_insertion_target() -> SelectionInsertionTarget {
    {
        let (front_app_name, bundle_id, front_app_pid) = current_front_app_snapshot();
        let front_app = match (front_app_name.as_deref(), bundle_id.as_deref()) {
            (Some(name), Some(bundle)) => Some(format!("{name} ({bundle})")),
            (Some(name), None) => Some(name.to_string()),
            (None, Some(bundle)) => Some(bundle.to_string()),
            (None, None) => None,
        };
        let element = front_app_pid.and_then(macos_ax::capture_focused_element_for_pid);
        // Qt/QML editors (e.g. LINE) expose AXSelectedText and the app-level
        // AXFocusedWindow, but return AXErrorAttributeUnsupported for AXWindow
        // on the focused text area. Only that explicit "unsupported" answer
        // uses the app's focused window as the anchor; timeouts and other
        // failures keep failing closed. The element identity, window focus,
        // front app, CG window id and selected range/text are still checked
        // by macos_target_is_current and later validation.
        let (element_window, element_exposes_ax_window) = match element.as_ref() {
            Some(element) => match element.window_anchor() {
                macos_ax::WindowAnchor::Present(window) => (Some(window), true),
                macos_ax::WindowAnchor::Unsupported => (None, false),
                macos_ax::WindowAnchor::Unavailable => (None, true),
            },
            None => (None, true),
        };
        let ax_window = if element_exposes_ax_window {
            element_window
        } else {
            front_app_pid.and_then(macos_ax::capture_focused_window_for_pid)
        };
        if !element_exposes_ax_window && ax_window.is_some() {
            log::info!(
                "[selection] focused element has no AXWindow; using app-level focused window (front_app={})",
                front_app.as_deref().unwrap_or("-")
            );
        }
        SelectionInsertionTarget {
            dictation_position: crate::host_document::focused_input_position(),
            macos: Some(MacosSelectionTarget {
                front_app,
                name: front_app_name,
                bundle_id,
                front_app_pid,
                dictation_window: front_app_pid.and_then(macos_front_window_id),
                dictation_element: element,
                dictation_ax_window: ax_window,
                element_exposes_ax_window,
            }),
            ..Default::default()
        }
    }
}

pub(crate) fn protect_selection_original(
    target: &SelectionInsertionTarget,
    text: &str,
) -> Result<(), String> {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Err("selection session cancelled".into());
    }
    let revision = crate::insertion::copy_text_to_clipboard_guarded(text, || {
        !target.cancelled.load(std::sync::atomic::Ordering::Acquire)
    })?;
    *target.original_clipboard.lock() = revision;
    if target.original_clipboard.lock().is_none() {
        return Err("selectionOriginalCopyFailed".into());
    }
    Ok(())
}

pub(crate) fn selection_result_fallback(
    target: &SelectionInsertionTarget,
    text: &str,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::Cancelled,
            "selection session cancelled",
        ));
    }
    let expected = *target.original_clipboard.lock();
    if crate::insertion::copy_text_to_clipboard_if_current(text, expected, || {
        !target.cancelled.load(std::sync::atomic::Ordering::Acquire)
    })
    .map_err(|error| {
        openless_core::BackendError::new(openless_core::BackendErrorCode::Platform, error)
    })? {
        Ok(openless_core::InsertOutcome::CopiedFallback)
    } else {
        Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::InvalidState,
            "selectionResultInHistory",
        )
        .target_unavailable())
    }
}

pub(crate) fn insert_selection_result(
    target: &SelectionInsertionTarget,
    source_text: &str,
    text: &str,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    direct_delivery::deliver(
        || {
            let _delivery = crate::insertion::clipboard_delivery::lock();
            direct_delivery::native_result(crate::host_document::replace_selection_direct(
                source_text,
                text,
                || selection_insertion_target_is_current(target),
                target,
            ))
        },
        |error| {
            {
                direct_delivery::recover_with_paste(
                    error,
                    || crate::host_document::selection_replacement_confirmed(target, text),
                    || {
                        let expected = *target.original_clipboard.lock();
                        crate::insertion::TextInserter::new().insert_selection_guarded(
                            text,
                            expected,
                            || crate::host_document::selection_paste_is_safe(target, source_text),
                            || crate::host_document::selection_replacement_confirmed(target, text),
                        )
                    },
                    || selection_result_fallback(target, text),
                )
            }
        },
    )
}

fn opaque_target_token(domain: &str, value: impl std::hash::Hash) -> String {
    use std::hash::{Hash, Hasher};
    static SALT: std::sync::OnceLock<uuid::Uuid> = std::sync::OnceLock::new();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    SALT.get_or_init(uuid::Uuid::new_v4).hash(&mut hasher);
    domain.hash(&mut hasher);
    value.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(crate) fn target_identity(
    target: &SelectionInsertionTarget,
) -> Option<openless_core::host_document::target::HostTargetIdentity> {
    use openless_core::host_document::target::{
        HostSelectionRange, HostTargetIdentity, HostTextUnit,
    };

    {
        let captured = target.macos.as_ref()?;
        Some(HostTargetIdentity {
            process_id: u32::try_from(captured.front_app_pid?).ok()?,
            window_token: opaque_target_token("window", captured.dictation_window?),
            control_token: opaque_target_token(
                "control",
                captured.dictation_element.as_ref()?.identity_hash(),
            ),
            selection: target
                .dictation_position
                .map(|(start, length)| HostSelectionRange {
                    start,
                    length,
                    unit: HostTextUnit::Utf16,
                }),
        })
    }
}

pub(crate) fn validate_target(
    target: &SelectionInsertionTarget,
) -> openless_core::host_document::target::HostTargetValidation {
    use openless_core::host_document::target::HostTargetValidation as Validation;
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Validation::Cancelled;
    }
    if target_identity(target).is_none() {
        return Validation::Unavailable;
    }
    if !native_input_target_is_current(target) {
        return Validation::TargetChanged;
    }

    {
        let Some(captured) = target.dictation_position else {
            return Validation::Unavailable;
        };
        let Some(current) = crate::host_document::focused_input_position() else {
            return Validation::Unavailable;
        };
        if !target_position::unchanged(Some(captured), Some(current)) {
            return Validation::PositionChanged;
        }
    }
    if native_input_target_is_current(target) {
        Validation::Current
    } else {
        Validation::TargetChanged
    }
}

pub(crate) fn macos_front_window_id(pid: i32) -> Option<u32> {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::window::*;

    let windows = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    let owner = CFString::from_static_string("kCGWindowOwnerPID");
    let layer = CFString::from_static_string("kCGWindowLayer");
    let number = CFString::from_static_string("kCGWindowNumber");
    for window in windows.iter() {
        // SAFETY: CGWindowListCopyWindowInfo returns an array of CFDictionaries.
        let window =
            unsafe { CFDictionary::<CFString, CFType>::wrap_under_get_rule((*window).cast()) };
        let value = |key: &CFString| window.find(key)?.downcast::<CFNumber>()?.to_i32();
        if value(&owner) == Some(pid) && value(&layer) == Some(0) {
            return u32::try_from(value(&number)?).ok().filter(|id| *id != 0);
        }
    }
    None
}

fn macos_target_is_current(target: &MacosSelectionTarget, pid: i32) -> bool {
    current_front_app_pid() == Some(pid)
        && target.dictation_window.is_some_and(|window| {
            macos_front_window_id(pid) == Some(window)
                && current_front_app_pid() == Some(pid)
                && target.dictation_element.as_ref().is_some_and(|element| {
                    element.is_current()
                        && target.dictation_ax_window.as_ref().is_some_and(|window| {
                            element_window_membership_holds(
                                target.element_exposes_ax_window,
                                || element.belongs_to_window(window),
                            ) && window.is_focused_window(pid)
                        })
                })
        })
}

fn element_window_membership_holds(
    element_exposes_ax_window: bool,
    belongs_to_window: impl FnOnce() -> bool,
) -> bool {
    !element_exposes_ax_window || belongs_to_window()
}

pub(crate) struct FrozenMacosTarget<'a> {
    owner: &'a SelectionInsertionTarget,
    control: &'a macos_ax::FocusedElement,
    window: &'a macos_ax::FocusedElement,
    pid: i32,
    #[allow(dead_code)]
    window_id: u32,
    range: Option<(u64, u64)>,
    _thread_bound: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl FrozenMacosTarget<'_> {
    /// SAFETY: refs are borrowed only for the synchronous owner callback. The
    /// caller must not release, retain, return or store them outside that callback.
    pub(crate) unsafe fn ax_objects(&self) -> (*mut std::ffi::c_void, *mut std::ffi::c_void) {
        (self.control.raw(), self.window.raw())
    }
    pub(crate) fn process_id(&self) -> i32 {
        self.pid
    }
    #[allow(dead_code)]
    pub(crate) fn window_id(&self) -> u32 {
        self.window_id
    }
    pub(crate) fn range(&self) -> Option<(u64, u64)> {
        self.range
    }
    pub(crate) fn is_current(&self) -> bool {
        native_input_target_is_current(self.owner)
    }
    pub(crate) fn element_exposes_ax_window(&self) -> bool {
        self.owner
            .macos
            .as_ref()
            .is_some_and(|captured| captured.element_exposes_ax_window)
    }
}

pub(crate) fn borrow_frozen_macos_target<R>(
    target: &SelectionInsertionTarget,
    operation: impl for<'a> FnOnce(&FrozenMacosTarget<'a>) -> Result<R, String>,
) -> Result<R, String> {
    let captured = target
        .macos
        .as_ref()
        .ok_or("selectionPolishTargetUnavailable")?;
    let lease = FrozenMacosTarget {
        owner: target,
        control: captured
            .dictation_element
            .as_deref()
            .ok_or("selectionPolishTargetUnavailable")?,
        window: captured
            .dictation_ax_window
            .as_deref()
            .ok_or("selectionPolishTargetUnavailable")?,
        pid: captured
            .front_app_pid
            .ok_or("selectionPolishTargetUnavailable")?,
        window_id: captured
            .dictation_window
            .ok_or("selectionPolishTargetUnavailable")?,
        range: target.dictation_position,
        _thread_bound: std::marker::PhantomData,
    };
    operation(&lease)
}

pub(crate) fn selection_insertion_target_is_captured(target: &SelectionInsertionTarget) -> bool {
    {
        target.macos.is_some()
    }
}

pub(crate) fn dictation_destination_is_current(target: &SelectionInsertionTarget) -> bool {
    let Some(app) = target.macos.as_ref() else {
        return false;
    };
    if app.dictation_element.is_some() && app.dictation_ax_window.is_some() {
        native_input_target_is_current(target)
    } else {
        material_insertion_target_is_current(target)
    }
}

pub(crate) fn capture_is_current(target: &SelectionInsertionTarget) -> bool {
    native_input_target_is_current(target)
        && target
            .dictation_position
            .is_none_or(|position| crate::host_document::focused_input_position() == Some(position))
}

pub(crate) fn verified_caret(target: &SelectionInsertionTarget) -> bool {
    let captured = target.dictation_position;
    captured.is_some_and(|(_, length)| length == 0) && selection_insertion_target_is_current(target)
}

pub(crate) fn selection_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }

    if !target_position::unchanged(
        target.dictation_position,
        crate::host_document::focused_input_position(),
    ) {
        return false;
    }

    native_input_target_is_current(target)
}

pub(crate) fn selection_insertion_target_is_cancelled(target: &SelectionInsertionTarget) -> bool {
    target.cancelled.load(std::sync::atomic::Ordering::Acquire)
}

fn macos_material_target_is_usable(
    captured_pid: Option<i32>,
    has_window_or_element: bool,
    self_pid: i32,
) -> bool {
    match captured_pid {
        Some(pid) if pid == self_pid => has_window_or_element,
        Some(_) => true,
        None => false,
    }
}

fn macos_should_reactivate_target(
    captured_pid: i32,
    current_pid: Option<i32>,
    self_pid: i32,
) -> bool {
    current_pid != Some(captured_pid) && captured_pid != self_pid
}

fn macos_material_window_matches(
    captured_pid: Option<i32>,
    captured_window: Option<u32>,
    current_pid: Option<i32>,
    current_window: Option<u32>,
) -> bool {
    captured_pid.is_some_and(|pid| {
        current_pid == Some(pid)
            && captured_window.is_none_or(|window| current_window == Some(window))
    })
}

pub(crate) fn material_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if selection_insertion_target_is_cancelled(target) {
        return false;
    }

    {
        target.macos.as_ref().is_some_and(|captured| {
            let has_window_or_element =
                captured.dictation_window.is_some() || captured.dictation_element.is_some();
            if !macos_material_target_is_usable(
                captured.front_app_pid,
                has_window_or_element,
                std::process::id() as i32,
            ) {
                return false;
            }
            let current_pid = current_front_app_pid();
            let current_window = captured.front_app_pid.and_then(macos_front_window_id);
            macos_material_window_matches(
                captured.front_app_pid,
                captured.dictation_window,
                current_pid,
                current_window,
            )
        })
    }
}

pub(crate) fn native_input_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }

    {
        target.macos.as_ref().is_some_and(|captured| {
            captured
                .front_app_pid
                .is_some_and(|pid| macos_target_is_current(captured, pid))
        })
    }
}

pub(crate) fn validate_selection_insertion_target(
    target: &SelectionInsertionTarget,
    expected_selection: &str,
) -> SelectionInsertionTargetValidation {
    if !selection_insertion_target_is_current(target) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }

    {
        let Some(captured) = target.macos.as_ref() else {
            return SelectionInsertionTargetValidation::TargetUnavailable;
        };
        let front_now = current_front_app();
        if captured
            .front_app
            .as_deref()
            .is_some_and(|name| front_now.as_deref() != Some(name))
        {
            return SelectionInsertionTargetValidation::TargetChanged;
        }
        let current_selection = read_selection_for_validation();
        if !selection_text_matches(expected_selection, current_selection.as_deref()) {
            return SelectionInsertionTargetValidation::SelectionChanged;
        }
        if !selection_insertion_target_is_current(target) {
            return SelectionInsertionTargetValidation::TargetChanged;
        }
        SelectionInsertionTargetValidation::Valid
    }
}

pub(crate) fn read_selection_for_validation() -> Option<String> {
    let pid = current_front_app_pid();
    macos_ax::read_selected_text(pid)
        .filter(|text| !text.trim().is_empty())
        .or_else(|| macos_ax::read_explicit_qa_text(pid))
}

pub(crate) fn reactivate_selection_insertion_target(target: &SelectionInsertionTarget) -> bool {
    reactivate_insertion_target(target, true)
}

pub(crate) fn reactivate_dictation_insertion_target(target: &SelectionInsertionTarget) -> bool {
    reactivate_insertion_target(target, false)
}

fn reactivate_insertion_target(target: &SelectionInsertionTarget, strict_control: bool) -> bool {
    {
        let Some(captured) = target.macos.as_ref() else {
            return false;
        };
        let Some(pid) = captured.front_app_pid else {
            return false;
        };
        let self_pid = std::process::id() as i32;
        let has_window_or_element =
            captured.dictation_window.is_some() || captured.dictation_element.is_some();
        if !macos_material_target_is_usable(Some(pid), has_window_or_element, self_pid) {
            return false;
        }
        let current_pid = current_front_app_pid();
        if current_pid == Some(pid) {
            return !strict_control || macos_target_is_current(captured, pid);
        }
        if !macos_should_reactivate_target(pid, current_pid, self_pid) {
            return false;
        }
        for _attempt in 0..8 {
            activate_app_by_pid_with_window(pid, captured.dictation_ax_window.as_deref());
            std::thread::sleep(Duration::from_millis(60));
            if current_front_app_pid() == Some(pid)
                && (!strict_control || macos_target_is_current(captured, pid))
            {
                return true;
            }
        }
        false
    }
}

fn activate_app_by_pid_with_window(pid: i32, window: Option<&macos_ax::FocusedElement>) {
    use objc2::msg_send;
    use objc2::runtime::AnyClass;
    unsafe {
        if let Some(cls) = AnyClass::get("NSRunningApplication") {
            let app: *mut objc2::runtime::AnyObject =
                msg_send![cls, runningApplicationWithProcessIdentifier: pid];
            if !app.is_null() {
                let _: bool = msg_send![app, activateWithOptions: 3u64];
            }
        }
    }
    macos_ax::raise_app_and_window(pid, window);
}

#[allow(dead_code)]
pub(crate) fn capture_explicit_qa_selection() -> Option<openless_core::SelectionCapture> {
    if current_front_app_pid().is_none_or(|pid| pid as u32 == std::process::id()) {
        return None;
    }
    let text = macos_ax::read_explicit_qa_text(current_front_app_pid());

    text.filter(|text| !text.trim().is_empty())
        .map(|text| openless_core::SelectionCapture {
            text,
            source_app: current_front_app(),
        })
}

fn selection_text_matches(expected: &str, actual: Option<&str>) -> bool {
    actual.is_some_and(|actual| actual == expected)
}

mod macos_ax {
    use std::ffi::{c_void, CStr};
    use std::os::raw::c_char;

    use crate::ax::*;
    type CFStringRef = *const c_void;
    type CFTypeRef = *const c_void;
    type CFAllocatorRef = *const c_void;

    const AX_ERROR_SUCCESS: AxError = 0;

    #[repr(C)]
    struct CfRange {
        location: isize,
        length: isize,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: CFTypeRef;
        fn CFEqual(left: CFTypeRef, right: CFTypeRef) -> u8;
        fn CFHash(value: CFTypeRef) -> usize;
        fn CFRetain(value: CFTypeRef) -> CFTypeRef;
        fn CFGetTypeID(value: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFRelease(cf: CFTypeRef);
        fn CFStringCreateWithCString(
            allocator: CFAllocatorRef,
            cstr: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFStringGetLength(s: CFStringRef) -> isize;
        fn CFStringGetCharacters(s: CFStringRef, range: CfRange, buffer: *mut u16);
    }

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const AX_ERROR_ATTRIBUTE_UNSUPPORTED: AxError = -25205;
    const AX_ERROR_NOT_IMPLEMENTED: AxError = -25208;

    /// Result of reading AXWindow from the focused editor. "Unsupported" is the
    /// explicit Qt/QML-style answer that may use the app-focused-window anchor;
    /// timeouts and malformed values stay `Unavailable` and fail closed.
    pub(super) enum WindowAnchor {
        Present(std::sync::Arc<FocusedElement>),
        Unsupported,
        Unavailable,
    }

    #[derive(Debug)]
    pub(super) struct FocusedElement(usize);
    impl Drop for FocusedElement {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.0 as CFTypeRef);
            }
        }
    }
    impl FocusedElement {
        pub(super) fn raw(&self) -> *mut c_void {
            self.0 as *mut c_void
        }
        pub(super) fn window_anchor(&self) -> WindowAnchor {
            unsafe {
                let Some(key) = cfstring_from_static(b"AXWindow\0") else {
                    return WindowAnchor::Unavailable;
                };
                let mut value: CFTypeRef = std::ptr::null();
                let err = AXUIElementCopyAttributeValue(self.0 as AxUiElementRef, key, &mut value);
                CFRelease(key);
                if err != AX_ERROR_SUCCESS || value.is_null() {
                    if !value.is_null() {
                        CFRelease(value);
                    }
                    return if err == AX_ERROR_ATTRIBUTE_UNSUPPORTED
                        || err == AX_ERROR_NOT_IMPLEMENTED
                    {
                        WindowAnchor::Unsupported
                    } else {
                        WindowAnchor::Unavailable
                    };
                }
                if CFGetTypeID(value) != AXUIElementGetTypeID() {
                    CFRelease(value);
                    return WindowAnchor::Unavailable;
                }
                AXUIElementSetMessagingTimeout(value as AxUiElementRef, 0.2);
                WindowAnchor::Present(std::sync::Arc::new(Self(value as usize)))
            }
        }
        pub(super) fn window(&self) -> Option<std::sync::Arc<Self>> {
            match self.window_anchor() {
                WindowAnchor::Present(window) => Some(window),
                _ => None,
            }
        }
        pub(super) fn belongs_to_window(&self, window: &Self) -> bool {
            self.window().is_some_and(|current| current.same_as(window))
        }
        pub(super) fn is_focused_window(&self, pid: i32) -> bool {
            unsafe {
                let application = AXUIElementCreateApplication(pid);
                if application.is_null() {
                    return false;
                }
                AXUIElementSetMessagingTimeout(application, 0.2);
                let focused = element_attribute(application, b"AXFocusedWindow\0");
                CFRelease(application as CFTypeRef);
                focused.is_some_and(|focused| {
                    let same = CFEqual(self.0 as CFTypeRef, focused) != 0;
                    CFRelease(focused);
                    same
                })
            }
        }
        pub(super) fn identity_hash(&self) -> usize {
            unsafe { CFHash(self.0 as CFTypeRef) }
        }
        pub(super) fn same_as(&self, other: &Self) -> bool {
            unsafe { CFEqual(self.0 as CFTypeRef, other.0 as CFTypeRef) != 0 }
        }
        pub(super) fn is_current(&self) -> bool {
            unsafe {
                let mut pid = 0;
                if AXUIElementGetPid(self.0 as AxUiElementRef, &mut pid) != AX_ERROR_SUCCESS
                    || pid <= 0
                {
                    return false;
                }
                capture_focused_element_for_pid(pid).is_some_and(|current| {
                    CFEqual(self.0 as CFTypeRef, current.0 as CFTypeRef) != 0
                })
            }
        }
    }
    pub(super) fn raise_app_and_window(pid: i32, window: Option<&FocusedElement>) {
        unsafe {
            let application = AXUIElementCreateApplication(pid);
            if !application.is_null() {
                AXUIElementSetMessagingTimeout(application, 0.2);
                if let Some(attr) = cfstring_from_static(b"AXFrontmost\0") {
                    let _ = AXUIElementSetAttributeValue(application, attr, kCFBooleanTrue);
                    CFRelease(attr);
                }
                CFRelease(application as CFTypeRef);
            }
            if let Some(window) = window {
                let raw = window.0 as AxUiElementRef;
                AXUIElementSetMessagingTimeout(raw, 0.2);
                if let Some(attr) = cfstring_from_static(b"AXMain\0") {
                    let _ = AXUIElementSetAttributeValue(raw, attr, kCFBooleanTrue);
                    CFRelease(attr);
                }
                if let Some(action) = cfstring_from_static(b"AXRaise\0") {
                    let _ = AXUIElementPerformAction(raw, action);
                    CFRelease(action);
                }
            }
        }
    }
    pub(super) fn capture_focused_element() -> Option<std::sync::Arc<FocusedElement>> {
        unsafe {
            let system = AXUIElementCreateSystemWide();
            if system.is_null() {
                return None;
            }
            AXUIElementSetMessagingTimeout(system, 0.2);
            let element = element_attribute(system, b"AXFocusedUIElement\0");
            CFRelease(system as CFTypeRef);
            element.map(|element| std::sync::Arc::new(FocusedElement(element as usize)))
        }
    }

    /// Query the application-scoped AX tree for the focused element. On some
    /// editors (e.g. LINE's Qt text area) system-wide AXFocusedUIElement can
    /// return kAXErrorCannotComplete / kAXErrorNoValue while the application
    /// still returns a valid focused editor.
    pub(super) fn capture_focused_element_for_pid(
        pid: i32,
    ) -> Option<std::sync::Arc<FocusedElement>> {
        unsafe {
            let application = AXUIElementCreateApplication(pid);
            if !application.is_null() {
                AXUIElementSetMessagingTimeout(application, 0.2);
                let element = element_attribute(application, b"AXFocusedUIElement\0");
                CFRelease(application as CFTypeRef);
                if let Some(element) = element {
                    return Some(std::sync::Arc::new(FocusedElement(element as usize)));
                }
            }
        }
        // Keep a system-wide fallback, but only accept it when it belongs to
        // the requested process so a focus switch cannot smuggle in another
        // app's editor.
        let current = capture_focused_element()?;
        let mut owner = 0i32;
        unsafe {
            if AXUIElementGetPid(current.0 as AxUiElementRef, &mut owner) == AX_ERROR_SUCCESS
                && owner == pid
            {
                Some(current)
            } else {
                None
            }
        }
    }

    /// Application-scoped focused window. Used only as the window anchor when
    /// the focused editor itself does not implement AXWindow (Qt/QML editors).
    pub(super) fn capture_focused_window_for_pid(
        pid: i32,
    ) -> Option<std::sync::Arc<FocusedElement>> {
        unsafe {
            let application = AXUIElementCreateApplication(pid);
            if application.is_null() {
                return None;
            }
            AXUIElementSetMessagingTimeout(application, 0.2);
            let window = element_attribute(application, b"AXFocusedWindow\0");
            CFRelease(application as CFTypeRef);
            window.map(|window| std::sync::Arc::new(FocusedElement(window as usize)))
        }
    }

    /// Read the focused element's AXSelectedText. When a front-app pid is
    /// supplied, prefer that app's own AX tree before the system-wide query.
    /// Returns None on failure (missing permission / no focus / control lacks
    /// the selection attribute).
    pub fn read_selected_text(pid: Option<i32>) -> Option<String> {
        if crate::unicode_keystroke::is_secure_input_enabled() {
            return None;
        }
        let focused = match pid {
            Some(pid) => capture_focused_element_for_pid(pid)?,
            None => capture_focused_element()?,
        };
        unsafe {
            let raw = focused.0 as AxUiElementRef;
            AXUIElementSetMessagingTimeout(raw, 0.2);
            if [b"AXRole\0".as_slice(), b"AXSubrole\0".as_slice()]
                .iter()
                .any(|name| string_attribute(raw, name).as_deref() == Some("AXSecureTextField"))
            {
                return None;
            }
            let selected_attr = cfstring_from_static(b"AXSelectedText\0")?;
            let mut selected: CFTypeRef = std::ptr::null();
            let err2 = AXUIElementCopyAttributeValue(raw, selected_attr, &mut selected);
            CFRelease(selected_attr);
            if err2 != AX_ERROR_SUCCESS || selected.is_null() {
                return None;
            }

            let result = if CFGetTypeID(selected) == CFStringGetTypeID() {
                cfstring_to_rust(selected)
            } else {
                None
            };
            CFRelease(selected);
            result
        }
    }

    unsafe fn attribute(element: AxUiElementRef, name: &'static [u8]) -> Option<CFTypeRef> {
        let key = cfstring_from_static(name)?;
        let mut value = std::ptr::null();
        let result = AXUIElementCopyAttributeValue(element, key, &mut value);
        CFRelease(key);
        if result == AX_ERROR_SUCCESS && !value.is_null() {
            Some(value)
        } else {
            if !value.is_null() {
                CFRelease(value);
            }
            None
        }
    }
    unsafe fn element_attribute(element: AxUiElementRef, name: &'static [u8]) -> Option<CFTypeRef> {
        let value = attribute(element, name)?;
        if CFGetTypeID(value) == AXUIElementGetTypeID() {
            AXUIElementSetMessagingTimeout(value as AxUiElementRef, 0.2);
            Some(value)
        } else {
            CFRelease(value);
            None
        }
    }
    unsafe fn string_attribute(element: AxUiElementRef, name: &'static [u8]) -> Option<String> {
        let value = attribute(element, name)?;
        let text = if CFGetTypeID(value) == CFStringGetTypeID() {
            cfstring_to_rust(value)
        } else {
            None
        };
        CFRelease(value);
        text
    }
    pub fn read_explicit_qa_text(pid: Option<i32>) -> Option<String> {
        read_explicit_text(pid).ok().flatten()
    }

    unsafe fn selected_string(value: CFTypeRef, bounded: bool) -> Result<Option<String>, ()> {
        if CFGetTypeID(value) != CFStringGetTypeID() {
            return Ok(None);
        }
        if !bounded {
            return Ok(cfstring_to_rust(value));
        }
        let length = CFStringGetLength(value);
        if length > 8_000 {
            return Err(());
        }
        if length <= 0 {
            return Ok(None);
        }
        let mut units = vec![0u16; length as usize];
        CFStringGetCharacters(
            value,
            CfRange {
                location: 0,
                length,
            },
            units.as_mut_ptr(),
        );
        Ok(String::from_utf16(&units).ok())
    }

    pub fn read_explicit_text(expected_pid: Option<i32>) -> Result<Option<String>, ()> {
        if crate::unicode_keystroke::is_secure_input_enabled() {
            return Ok(None);
        }
        unsafe {
            let system = match expected_pid {
                Some(pid) => AXUIElementCreateApplication(pid),
                None => AXUIElementCreateSystemWide(),
            };
            if system.is_null() {
                return Ok(None);
            }
            let _ = AXUIElementSetMessagingTimeout(system, 0.12);
            let focused = element_attribute(system, b"AXFocusedUIElement\0");
            let Some(focused) = focused else {
                CFRelease(system as CFTypeRef);
                return Ok(None);
            };
            let mut pid = 0;
            if expected_pid.is_some_and(|expected| {
                AXUIElementGetPid(focused as AxUiElementRef, &mut pid) != AX_ERROR_SUCCESS
                    || pid != expected
            }) || string_attribute(focused as AxUiElementRef, b"AXSubrole\0").as_deref()
                == Some("AXSecureTextField")
                || string_attribute(focused as AxUiElementRef, b"AXRole\0").as_deref()
                    == Some("AXSecureTextField")
            {
                CFRelease(focused);
                CFRelease(system as CFTypeRef);
                return Ok(None);
            }
            if expected_pid.is_some() {
                CFRetain(focused);
            }
            let mut current = focused;
            let mut result = Ok(None);
            for _ in 0..8 {
                if expected_pid.is_some_and(|expected| {
                    AXUIElementGetPid(current as AxUiElementRef, &mut pid) != AX_ERROR_SUCCESS
                        || pid != expected
                }) {
                    break;
                }
                let _ = AXUIElementSetMessagingTimeout(current as AxUiElementRef, 0.12);
                if let Some(value) = attribute(current as AxUiElementRef, b"AXSelectedText\0") {
                    result = selected_string(value, expected_pid.is_some())
                        .map(|text| text.filter(|text| !text.trim().is_empty()));
                    CFRelease(value);
                    if !matches!(result, Ok(None)) {
                        break;
                    }
                }
                if let Some(range) =
                    attribute(current as AxUiElementRef, b"AXSelectedTextMarkerRange\0")
                {
                    if let Some(key) = cfstring_from_static(b"AXStringForTextMarkerRange\0") {
                        let mut value = std::ptr::null();
                        if AXUIElementCopyParameterizedAttributeValue(
                            current as AxUiElementRef,
                            key,
                            range,
                            &mut value,
                        ) == AX_ERROR_SUCCESS
                            && !value.is_null()
                        {
                            result = selected_string(value, expected_pid.is_some())
                                .map(|text| text.filter(|text| !text.trim().is_empty()));
                            CFRelease(value);
                        }
                        CFRelease(key);
                    }
                    CFRelease(range);
                    if !matches!(result, Ok(None)) {
                        break;
                    }
                }
                let Some(parent) = element_attribute(current as AxUiElementRef, b"AXParent\0")
                else {
                    break;
                };
                if parent == current {
                    CFRelease(parent);
                    break;
                }
                CFRelease(current);
                current = parent;
            }
            CFRelease(current);
            if expected_pid.is_some() {
                let same = attribute(system, b"AXFocusedUIElement\0").is_some_and(|now| {
                    let same = CFEqual(focused, now) != 0;
                    CFRelease(now);
                    same
                });
                CFRelease(focused);
                if !same {
                    result = Ok(None);
                }
            }
            CFRelease(system as CFTypeRef);
            result
        }
    }

    unsafe fn cfstring_from_static(bytes_with_nul: &[u8]) -> Option<CFStringRef> {
        let cstr = CStr::from_bytes_with_nul(bytes_with_nul).ok()?;
        let s =
            CFStringCreateWithCString(std::ptr::null(), cstr.as_ptr(), K_CF_STRING_ENCODING_UTF8);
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
            CfRange {
                location: 0,
                length,
            },
            units.as_mut_ptr(),
        );
        String::from_utf16(&units).ok()
    }
}

fn current_front_app_snapshot() -> (Option<String>, Option<String>, Option<i32>) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    unsafe {
        let Some(cls) = AnyClass::get("NSWorkspace") else {
            return (None, None, None);
        };
        let workspace: *mut AnyObject = msg_send![cls, sharedWorkspace];
        if workspace.is_null() {
            return (None, None, None);
        }
        let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
        if app.is_null() {
            return (None, None, None);
        }
        let name_obj: *mut AnyObject = msg_send![app, localizedName];
        let bundle_obj: *mut AnyObject = msg_send![app, bundleIdentifier];
        let pid: i32 = msg_send![app, processIdentifier];
        (
            ns_string_to_rust(name_obj),
            ns_string_to_rust(bundle_obj),
            (pid > 0).then_some(pid),
        )
    }
}

pub(crate) fn current_front_app_parts() -> (Option<String>, Option<String>) {
    let (name, bundle, _) = current_front_app_snapshot();
    (name, bundle)
}

pub(crate) fn bundle_id_for_pid(pid: i32) -> Option<String> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    unsafe {
        let cls = AnyClass::get("NSRunningApplication")?;
        let app: *mut AnyObject = msg_send![cls, runningApplicationWithProcessIdentifier: pid];
        if app.is_null() {
            return None;
        }
        let bundle_obj: *mut AnyObject = msg_send![app, bundleIdentifier];
        ns_string_to_rust(bundle_obj)
    }
}

pub(crate) fn front_app_for_target(target: &SelectionInsertionTarget) -> Option<String> {
    target
        .macos
        .as_ref()
        .and_then(|captured| captured.front_app.clone())
}

pub(crate) fn bundle_id_for_target(target: &SelectionInsertionTarget) -> Option<String> {
    target
        .macos
        .as_ref()
        .and_then(|captured| captured.bundle_id.clone())
}

pub(crate) fn input_app_for_target(
    target: &SelectionInsertionTarget,
) -> Option<openless_core::app_style_routing::InputApp> {
    {
        let captured = target.macos.as_ref()?;
        let pid = captured.front_app_pid?;
        if pid as u32 == std::process::id() {
            return None;
        }
        openless_core::app_style_routing::InputApp::macos(
            captured.bundle_id.as_deref()?,
            captured.name.as_deref(),
        )
    }
}

pub(crate) fn current_front_app() -> Option<String> {
    match current_front_app_parts() {
        (Some(name), Some(bundle)) => Some(format!("{name} ({bundle})")),
        (Some(name), None) => Some(name),
        (None, Some(bundle)) => Some(bundle),
        (None, None) => None,
    }
}

unsafe fn ns_string_to_rust(ns_string: *mut objc2::runtime::AnyObject) -> Option<String> {
    use objc2::msg_send;
    if ns_string.is_null() {
        return None;
    }
    let utf8: *const std::os::raw::c_char = unsafe { msg_send![ns_string, UTF8String] };
    if utf8.is_null() {
        return None;
    }
    let cstr = unsafe { std::ffi::CStr::from_ptr(utf8) };
    let s = cstr.to_string_lossy().into_owned();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub(crate) fn current_front_app_pid() -> Option<i32> {
    current_front_app_snapshot().2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_without_ax_window_skips_only_the_membership_read() {
        // Qt/QML editors such as LINE expose the focused AXTextArea and its
        // selected text but return AXErrorAttributeUnsupported for AXWindow.
        // The app-level focused-window fallback must let that target validate.
        assert!(element_window_membership_holds(false, || false));
        // An element that did expose AXWindow still requires the exact match.
        assert!(element_window_membership_holds(true, || true));
        assert!(!element_window_membership_holds(true, || false));
    }

    #[test]
    fn final_selection_check_requires_the_original_text() {
        assert!(selection_text_matches("original", Some("original")));
        assert!(!selection_text_matches("original", Some("different")));
        assert!(!selection_text_matches("original", None));
    }

    #[test]
    fn target_validation_error_codes_are_stable_for_the_capsule_layer() {
        assert_eq!(SelectionInsertionTargetValidation::Valid.error_code(), None);
        assert_eq!(
            SelectionInsertionTargetValidation::TargetUnavailable.error_code(),
            Some("selectionPolishTargetUnavailable")
        );
        assert_eq!(
            SelectionInsertionTargetValidation::TargetChanged.error_code(),
            Some("selectionPolishTargetChanged")
        );
        assert_eq!(
            SelectionInsertionTargetValidation::SelectionChanged.error_code(),
            Some("selectionPolishSelectionChanged")
        );
    }

    #[test]
    fn macos_material_window_guard_rejects_sibling_window_in_same_process() {
        assert!(macos_material_window_matches(
            Some(4242),
            Some(1001),
            Some(4242),
            Some(1001),
        ));
        assert!(!macos_material_window_matches(
            Some(4242),
            Some(1001),
            Some(4242),
            Some(2002),
        ));
        assert!(!macos_material_window_matches(
            Some(4242),
            Some(1001),
            Some(4242),
            None,
        ));
        assert!(!macos_material_window_matches(
            Some(4242),
            Some(1001),
            Some(9999),
            Some(1001),
        ));
    }

    #[test]
    fn macos_self_process_guard_prevents_focus_steal_and_windowless_paste() {
        let self_pid = 5813;
        assert!(!macos_material_target_is_usable(
            Some(self_pid),
            false,
            self_pid
        ));
        assert!(macos_material_target_is_usable(
            Some(self_pid),
            true,
            self_pid
        ));
        assert!(macos_material_target_is_usable(Some(1156), false, self_pid));
        assert!(!macos_should_reactivate_target(
            self_pid,
            Some(1156),
            self_pid
        ));
        assert!(macos_should_reactivate_target(1156, Some(9999), self_pid));
    }
}
