pub(crate) use crate::build_identity::newline_policy::is_terminal_target_metadata;
pub(crate) use openless_desktop_host::selection::bound_native;
use openless_desktop_host::selection::{direct_delivery, target_position};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub(crate) struct SelectionInsertionTarget {
    pub(crate) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    dictation_position: Option<(u64, u64)>,
    // A nonempty replacement must still cover the same contents at dispatch.
    // Store only a process-local fingerprint, never the selected text.
    original_selection: Option<u64>,
    pub(crate) original_clipboard: std::sync::Arc<parking_lot::Mutex<Option<u64>>>,

    macos: Option<MacosSelectionTarget>,
    captured_via_clipboard: bool,
    read_only_target: bool,
}

impl SelectionInsertionTarget {
    fn bind_replacement(&mut self, fingerprint: impl FnOnce(&Self) -> Option<u64>) {
        self.original_selection = if has_non_empty_captured_selection(self)
            && !self.read_only_target
            && !selection_insertion_target_is_cancelled(self)
        {
            fingerprint(self)
        } else {
            None
        };
    }

    fn replacement_unchanged(&self, fingerprint: impl FnOnce(&Self) -> Option<u64>) -> bool {
        !has_non_empty_captured_selection(self)
            || self
                .original_selection
                .is_some_and(|expected| fingerprint(self) == Some(expected))
    }

    pub(crate) fn initial_position(&self) -> Option<(u64, u64)> {
        self.dictation_position
    }

    pub(crate) fn current_position(&self) -> Option<(u64, u64)> {
        let app = self.macos.as_ref()?;
        if selection_insertion_target_is_cancelled(self)
            || app.front_app_pid != current_front_app_pid()
        {
            return None;
        }
        let element = app.dictation_element.as_ref()?;
        let bundle = app.bundle_id.as_deref()?;
        if !crate::permissions::accessibility_allows(Some(bundle))
            || macos_ax::field_restrictions(Some(element)).0
        {
            return None;
        }
        // Read the range from the retained object. post_insert_target_is_current
        // then validates it using the same scoped focus resolver as capture.
        unsafe { crate::host_document::macos::captured_input_position(element.raw(), bundle) }
    }

    fn is_native_bound(&self) -> bool {
        !self.captured_via_clipboard
            && self.dictation_position.is_some()
            && self.macos.as_ref().is_some_and(|captured| {
                captured.front_app_pid.is_some()
                    && (captured.dictation_window.is_some() || captured.bound_at_delivery)
                    && captured.dictation_element.is_some()
                    && captured.dictation_ax_window.is_some()
            })
    }
}

#[derive(Debug, Clone)]
struct MacosSelectionTarget {
    front_app: Option<String>,
    name: Option<String>,
    bundle_id: Option<String>,
    front_app_pid: Option<i32>,
    dictation_window: Option<u32>,
    bound_at_delivery: bool,
    dictation_element: Option<std::sync::Arc<macos_ax::FocusedElement>>,
    dictation_ax_window: Option<std::sync::Arc<macos_ax::FocusedElement>>,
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
    capture_insertion_target(CapturePurpose::Frozen)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturePurpose {
    AppOnly,
    OptionalContext,
    Frozen,
    Delivery,
}

pub(crate) fn capture_dictation_origin(follow_cursor: bool) -> SelectionInsertionTarget {
    if follow_cursor {
        return capture_insertion_target(CapturePurpose::AppOnly);
    }
    let mut target = capture_insertion_target(CapturePurpose::Frozen);
    target.bind_replacement(selected_fingerprint);
    target
}

thread_local! {
    static AX_DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

// A timeout on the awaiting task alone cannot stop a blocking AX worker.
// Scope the deadline to this synchronous traversal, including parent reads.
pub(crate) fn with_ax_deadline<T>(deadline: std::time::Instant, read: impl FnOnce() -> T) -> T {
    struct Restore(Option<std::time::Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            AX_DEADLINE.set(self.0);
        }
    }
    let _restore = Restore(AX_DEADLINE.replace(Some(deadline)));
    read()
}

pub(crate) fn ax_read_allowed() -> bool {
    AX_DEADLINE
        .get()
        .is_none_or(|deadline| std::time::Instant::now() < deadline)
}

pub(crate) fn capture_optional_context(
    origin: &SelectionInsertionTarget,
) -> Option<SelectionInsertionTarget> {
    let pid = process_for_target(origin)?;
    if !ax_read_allowed() || current_front_app_pid() != Some(pid) {
        return None;
    }
    let target = capture_insertion_target(CapturePurpose::OptionalContext);
    (ax_read_allowed()
        && process_for_target(&target) == Some(pid)
        && bundle_id_for_target(origin) == bundle_id_for_target(&target)
        && current_front_app_pid() == Some(pid))
    .then_some(target)
}

fn selected_fingerprint(target: &SelectionInsertionTarget) -> Option<u64> {
    use std::hash::BuildHasher;
    static LOCAL: std::sync::OnceLock<std::collections::hash_map::RandomState> =
        std::sync::OnceLock::new();
    let selected = crate::host_document::macos::bound_dictation_selection(target)?;
    Some(
        LOCAL
            .get_or_init(Default::default)
            .hash_one(selected.as_str()),
    )
}

pub(crate) fn capture_current_caret(
    original: &SelectionInsertionTarget,
) -> SelectionInsertionTarget {
    let mut current = capture_insertion_target(CapturePurpose::Delivery);
    current.cancelled = std::sync::Arc::clone(&original.cancelled);
    // Bind only the newly selected destination, never the recording-time field.
    current.bind_replacement(selected_fingerprint);
    current
}

fn capture_insertion_target(purpose: CapturePurpose) -> SelectionInsertionTarget {
    {
        let inspect_field = purpose != CapturePurpose::AppOnly;
        let (front_app_name, bundle_id, front_app_pid) = current_front_app_snapshot();
        let front_app = match (front_app_name.as_deref(), bundle_id.as_deref()) {
            (Some(name), Some(bundle)) => Some(format!("{name} ({bundle})")),
            (Some(name), None) => Some(name.to_string()),
            (None, Some(bundle)) => Some(bundle.to_string()),
            (None, None) => None,
        };

        let field_pid = front_app_pid.filter(|_| {
            inspect_field
                && ax_read_allowed()
                && crate::permissions::accessibility_allows(bundle_id.as_deref())
        });
        if let Some(pid) = field_pid.filter(|pid| *pid as u32 != std::process::id()) {
            macos_ax::ensure_app_accessibility(pid);
        }
        let mut element = field_pid.and_then(macos_ax::capture_app_focus);
        if field_pid.is_some()
            && ax_read_allowed()
            && element
                .as_ref()
                .is_none_or(|el| matches!(el.role().as_deref(), None | Some("AXWindow")))
        {
            std::thread::sleep(Duration::from_millis(40));
            element = field_pid
                .filter(|_| ax_read_allowed())
                .and_then(macos_ax::capture_app_focus);
        }
        let ax_window = element.as_ref().and_then(|element| element.window());
        let (secure, read_only_target) = element
            .as_deref()
            .map(|el| macos_ax::field_restrictions(Some(el)))
            .unwrap_or_default();
        // Bind the selection to this exact element. A second focus query can
        // accidentally pair one editor's range with a different control.
        let dictation_position = element.as_deref().and_then(|element| {
            let bundle = bundle_id.as_ref()?;
            if secure || current_front_app_pid() != front_app_pid {
                return None;
            }
            // The owning Arc outlives this call, and capture_app_focus checked its PID.
            unsafe { crate::host_document::macos::captured_input_position(element.raw(), bundle) }
        });
        SelectionInsertionTarget {
            dictation_position,
            macos: Some(MacosSelectionTarget {
                front_app,
                name: front_app_name,
                bundle_id,
                front_app_pid,
                dictation_window: front_app_pid
                    .filter(|_| inspect_field && ax_read_allowed())
                    .and_then(macos_front_window_id),
                bound_at_delivery: purpose == CapturePurpose::Delivery,
                dictation_element: element,
                dictation_ax_window: ax_window,
            }),
            read_only_target,
            ..Default::default()
        }
    }
}

pub(crate) fn capture_selection_text(
    target: &mut SelectionInsertionTarget,
) -> Result<Option<String>, openless_core::BackendError> {
    if !macos_ax::is_accessibility_trusted() {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::Platform,
            "selectionPolishAccessibilityRequired",
        ));
    }
    if crate::insertion::unicode_keystroke::is_secure_input_enabled() {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::InvalidArgument,
            "selectionPolishSecureInputBlocked",
        ));
    }
    let (is_password, is_read_only) = macos_ax::focused_is_password_or_readonly();
    target.read_only_target = is_read_only;
    if is_password {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::InvalidArgument,
            "selectionPolishSecureInputBlocked",
        ));
    }

    if let Some(text) = read_selection_for_validation() {
        if !text.is_empty() {
            return Ok(Some(text));
        }
    }

    // If AX explicitly reported a 0-length caret, do not send Cmd+C
    // (editors like VS Code copy the whole current line when nothing is selected).
    if target.dictation_position.is_some_and(|(_, len)| len == 0) {
        return Ok(None);
    }

    if !material_insertion_target_is_current(target) {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::Cancelled,
            "selectionPolishTargetChanged",
        ));
    }

    match crate::insertion::capture_selection_via_clipboard() {
        Ok(Some(text)) if !text.is_empty() => {
            target.captured_via_clipboard = true;
            Ok(Some(text))
        }
        Ok(_) => Ok(None),
        Err(error) => {
            log::warn!("[selection] macOS clipboard selection capture failed: {error}");
            Ok(None)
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

fn map_selection_paste_status(
    status: crate::types::InsertStatus,
    fallback: impl FnOnce() -> Result<openless_core::InsertOutcome, openless_core::BackendError>,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    match status {
        crate::types::InsertStatus::Inserted => Ok(openless_core::InsertOutcome::Inserted),
        crate::types::InsertStatus::PasteSent => Ok(openless_core::InsertOutcome::PasteSent),
        crate::types::InsertStatus::CopiedFallback => {
            Ok(openless_core::InsertOutcome::CopiedFallback)
        }
        crate::types::InsertStatus::Failed | crate::types::InsertStatus::NotRequested => fallback(),
    }
}

pub(crate) fn insert_selection_result(
    target: &SelectionInsertionTarget,
    source_text: &str,
    text: &str,
    inserter: &crate::insertion::TextInserter,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    if target.read_only_target {
        return selection_result_fallback(target, text);
    }

    let paste = |native: bool| {
        let expected = *target.original_clipboard.lock();
        let status = inserter.insert_selection_guarded(text, expected, || {
            if native {
                selection_insertion_target_is_current(target)
            } else {
                non_native_paste_is_current(target)
            }
        });
        map_selection_paste_status(status, || selection_result_fallback(target, text))
    };
    if !target.is_native_bound() {
        return paste(false);
    }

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
            after_selection_rejection(
                error,
                || paste(true),
                || selection_result_fallback(target, text),
            )
        },
    )
}

fn after_selection_rejection(
    error: openless_core::BackendError,
    paste: impl FnOnce() -> Result<openless_core::InsertOutcome, openless_core::BackendError>,
    backup: impl FnOnce() -> Result<openless_core::InsertOutcome, openless_core::BackendError>,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    if error.code != openless_core::BackendErrorCode::Platform {
        // AX may still be processing the write. The caller can read the
        // original control again, but must never post Cmd+V here.
        return Err(error);
    }
    if error.message != bound_native::Failure::Unavailable.message() {
        return backup();
    }
    // A rejected preflight has made no edit. Send exactly one guarded paste.
    paste()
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
        let Some(current) = target.current_position() else {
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

fn select_macos_front_window_id(entries: &[(i32, i32, u32)], pid: i32) -> Option<u32> {
    let mut fallback = None;
    for &(owner, layer, id) in entries {
        if owner != pid || id == 0 {
            continue;
        }
        if layer == 0 {
            return Some(id);
        }
        if fallback.is_none() && (0..24).contains(&layer) {
            fallback = Some(id);
        }
    }
    fallback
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
    let mut candidates = Vec::new();
    for window in windows.iter() {
        // SAFETY: CGWindowListCopyWindowInfo returns an array of CFDictionaries.
        let window =
            unsafe { CFDictionary::<CFString, CFType>::wrap_under_get_rule((*window).cast()) };
        let value = |key: &CFString| window.find(key)?.downcast::<CFNumber>()?.to_i32();
        if let (Some(owner_pid), Some(win_layer), Some(win_num)) =
            (value(&owner), value(&layer), value(&number))
        {
            if let Ok(id) = u32::try_from(win_num) {
                candidates.push((owner_pid, win_layer, id));
            }
        }
    }
    select_macos_front_window_id(&candidates, pid)
}

fn macos_target_is_current(target: &MacosSelectionTarget, pid: i32) -> bool {
    check_macos_target(target, pid).is_ok()
}

fn check_macos_target(
    target: &MacosSelectionTarget,
    pid: i32,
) -> Result<(), bound_native::Failure> {
    use bound_native::Failure::{TargetChanged, Unavailable};
    if !ax_read_allowed() {
        return Err(Unavailable);
    }
    let check_process = || match current_front_app_pid() {
        Some(front) if front == pid => Ok(()),
        Some(_) => Err(TargetChanged),
        None => Err(Unavailable),
    };
    check_process()?;
    let current_window = match target.dictation_window {
        Some(_) => Some(macos_front_window_id(pid).ok_or(Unavailable)?),
        None => None,
    };
    if !window_number_matches(target.dictation_window, target.bound_at_delivery, || {
        current_window
    }) {
        return Err(TargetChanged);
    }
    let control = target.dictation_element.as_ref().ok_or(Unavailable)?;
    let window = target.dictation_ax_window.as_ref().ok_or(Unavailable)?;
    let focused = macos_ax::checked_app_focus(pid)?;
    if !control.same_as(&focused)
        || !control.window().ok_or(Unavailable)?.same_as(window)
        || !window.focused_window_matches(pid).ok_or(Unavailable)?
    {
        return Err(TargetChanged);
    }
    check_process()
}

// A fresh delivery may have an AX window but no Window Server number. In
// that case the original AX window and focused control must still match.
fn window_number_matches(
    number: Option<u32>,
    bound_at_delivery: bool,
    current: impl FnOnce() -> Option<u32>,
) -> bool {
    match number {
        Some(expected) => current() == Some(expected),
        None => bound_at_delivery,
    }
}

pub(crate) struct FrozenMacosTarget<'a> {
    owner: &'a SelectionInsertionTarget,
    control: &'a macos_ax::FocusedElement,
    window: &'a macos_ax::FocusedElement,
    pid: i32,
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
    pub(crate) fn range(&self) -> Option<(u64, u64)> {
        self.range
    }
    pub(crate) fn is_current(&self) -> bool {
        native_input_target_is_current(self.owner)
    }
    /// The full binding has already passed preflight. Check the live AX
    /// control, its window and the foreground process just before each event.
    /// Avoid enumerating every window on the display for each small chunk.
    pub(crate) fn owns_keyboard_focus(&self) -> bool {
        !selection_insertion_target_is_cancelled(self.owner)
            && self.control.belongs_to_window(self.window)
            && self.window.is_focused_window(self.pid)
            && self.control.is_current()
            && current_front_app_pid() == Some(self.pid)
    }

    pub(crate) fn check_focus(
        &self,
        require_not_cancelled: bool,
    ) -> Result<(), bound_native::Failure> {
        if require_not_cancelled && selection_insertion_target_is_cancelled(self.owner) {
            return Err(bound_native::Failure::TargetChanged);
        }
        check_macos_target(
            self.owner
                .macos
                .as_ref()
                .ok_or(bound_native::Failure::Unavailable)?,
            self.pid,
        )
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
    if captured.dictation_window.is_none() && !captured.bound_at_delivery {
        return Err("selectionPolishTargetUnavailable".into());
    }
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

fn terminal_destination_is_current(
    target: &SelectionInsertionTarget,
    app: &MacosSelectionTarget,
) -> bool {
    !selection_insertion_target_is_cancelled(target)
        && !target.read_only_target
        && app.dictation_window.is_some()
        && app.dictation_element.is_some()
        && app.dictation_ax_window.is_some()
        && delivery_focus_is_current(target)
}

fn is_terminal_destination(app: &MacosSelectionTarget) -> bool {
    is_terminal_target_metadata(app.bundle_id.as_deref(), app.front_app.as_deref())
}

pub(crate) fn dictation_destination_is_current(target: &SelectionInsertionTarget) -> bool {
    let Some(app) = target.macos.as_ref() else {
        return false;
    };
    if selection_insertion_target_is_cancelled(target) || app.front_app_pid.is_none() {
        return false;
    }
    // Terminals gate document/caret reads, so they never expose a native text
    // binding. Like Beta.2, verify only the captured app/window/element identity
    // and focus rather than requiring a caret range.
    if is_terminal_destination(app) {
        return terminal_destination_is_current(target, app);
    }
    // A process and window cannot distinguish two editors in the same app.
    // A user who pinned the recording-time field must still have that field.
    if (!app.bound_at_delivery && !target.is_native_bound())
        || target.read_only_target
        || !app
            .dictation_element
            .as_ref()
            .is_some_and(|element| element.accepts_text())
        || target.dictation_position != target.current_position()
    {
        return false;
    }
    if !delivery_focus_is_current(target) {
        return false;
    }
    target.replacement_unchanged(selected_fingerprint)
}

/// Re-verifies that the captured foreground application, window, and (when
/// bound) AX control remain focused after whole-text insertion, without
/// requiring the pre-insert caret offset to stay unchanged.
pub(crate) fn post_insert_target_is_current(target: &SelectionInsertionTarget) -> bool {
    has_frozen_ax_binding(target) && native_input_target_is_current(target)
}

pub(crate) fn delivery_focus_is_current(target: &SelectionInsertionTarget) -> bool {
    if selection_insertion_target_is_cancelled(target) {
        return false;
    }
    let Some(app) = target.macos.as_ref() else {
        return false;
    };
    app.dictation_element.is_some()
        && app.dictation_ax_window.is_some()
        && native_input_target_is_current(target)
}

pub(crate) fn capture_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.is_native_bound() {
        native_input_target_is_current(target)
            && target_position::matches_if_captured(target.dictation_position, || {
                target.current_position()
            })
    } else {
        material_insertion_target_is_current(target)
    }
}

pub(crate) fn verified_caret(target: &SelectionInsertionTarget) -> bool {
    let captured = target.dictation_position;
    captured.is_some_and(|(_, length)| length == 0) && selection_insertion_target_is_current(target)
}

pub(crate) fn selection_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }

    if !target_position::unchanged(target.dictation_position, target.current_position()) {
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

fn non_native_paste_flags_allowed(
    cancelled: bool,
    read_only_target: bool,
    secure_input: bool,
    is_password: bool,
    is_read_only: bool,
    bundle_id: Option<&str>,
) -> bool {
    !cancelled
        && !read_only_target
        && !secure_input
        && !is_password
        && !is_read_only
        && !bundle_id.is_some_and(crate::host_document::is_terminal_bundle_id)
}

fn non_native_paste_is_current(target: &SelectionInsertionTarget) -> bool {
    let Some(captured) = target.macos.as_ref() else {
        return false;
    };
    if !delivery_focus_is_current(target)
        || !captured
            .dictation_element
            .as_ref()
            .is_some_and(|el| el.accepts_text())
        || !non_native_paste_flags_allowed(
            target.cancelled.load(std::sync::atomic::Ordering::Acquire),
            target.read_only_target,
            crate::insertion::unicode_keystroke::is_secure_input_enabled(),
            false,
            false,
            captured.bundle_id.as_deref(),
        )
    {
        return false;
    }
    if !material_insertion_target_is_current(target) {
        return false;
    }
    if captured
        .front_app
        .as_deref()
        .is_some_and(|name| current_front_app().as_deref() != Some(name))
    {
        return false;
    }
    let Some(pid) = captured.front_app_pid else {
        return false;
    };
    if let Some(window) = captured.dictation_ax_window.as_ref() {
        if !window.is_focused_window(pid) {
            return false;
        }
    }
    if let Some(element) = captured.dictation_element.as_ref() {
        if !element.is_current() {
            return false;
        }
        if let Some(window) = captured.dictation_ax_window.as_ref() {
            if !element.belongs_to_window(window) {
                return false;
            }
        }
    }
    if target.dictation_position.is_some()
        && !target_position::unchanged(target.dictation_position, target.current_position())
    {
        return false;
    }
    let (is_password, is_read_only) = macos_ax::focused_is_password_or_readonly();
    !is_password && !is_read_only
}

pub(crate) fn validate_selection_insertion_target(
    target: &SelectionInsertionTarget,
    expected_selection: &str,
) -> SelectionInsertionTargetValidation {
    use openless_desktop_host::selection::non_native::{self, NonNativeOutcome};

    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }
    let Some(captured) = target.macos.as_ref() else {
        return SelectionInsertionTargetValidation::TargetUnavailable;
    };

    if !target.is_native_bound() {
        return match non_native::revalidate(
            expected_selection,
            target.captured_via_clipboard,
            &target.original_clipboard,
            || non_native_paste_is_current(target),
            read_selection_for_validation,
            crate::insertion::clipboard_sequence,
            crate::insertion::capture_selection_via_clipboard_with_receipt,
        ) {
            NonNativeOutcome::Valid => SelectionInsertionTargetValidation::Valid,
            NonNativeOutcome::TargetChanged => SelectionInsertionTargetValidation::TargetChanged,
            NonNativeOutcome::SelectionChanged => {
                SelectionInsertionTargetValidation::SelectionChanged
            }
        };
    }

    if !selection_insertion_target_is_current(target) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }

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

pub(crate) fn read_selection_for_validation() -> Option<String> {
    macos_ax::read_selected_text()
        .filter(|text| !text.trim().is_empty())
        .or_else(macos_ax::read_explicit_qa_text)
}

pub(crate) fn reactivate_selection_insertion_target(target: &SelectionInsertionTarget) -> bool {
    reactivate_insertion_target(target, target.is_native_bound())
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

fn selection_text_matches(expected: &str, actual: Option<&str>) -> bool {
    actual.is_some_and(|actual| actual == expected)
}

// A settable AXValue alone is not text input (sliders expose it too).
fn input_role(role: &str, selected_text_settable: bool, editable: Option<bool>) -> bool {
    if editable == Some(false) {
        return false;
    }
    match role {
        "AXTextField" | "AXSearchField" | "AXTextArea" | "AXComboBox" => true,
        "AXWindow" | "AXSecureTextField" | "AXButton" | "AXSlider" => false,
        "AXWebArea" | "AXGroup" => editable == Some(true) || selected_text_settable,
        _ => selected_text_settable,
    }
}

pub(crate) fn retained_focus(pid: i32) -> Option<*mut std::ffi::c_void> {
    let element = macos_ax::capture_app_focus(pid)?;
    Some(element.retained_raw())
}

fn resolve_front_focus<T>(
    pid: i32,
    read: impl Fn(bool) -> Option<(i32, T)>,
    global_allowed: impl FnOnce() -> bool,
    front: impl Fn() -> Option<i32>,
) -> Result<T, bound_native::Failure> {
    use bound_native::Failure::{TargetChanged, Unavailable};
    let check_front = || match front() {
        Some(current) if current == pid => Ok(()),
        Some(_) => Err(TargetChanged),
        None => Err(Unavailable),
    };
    let (owner, element) = match read(false) {
        Some(pair) => pair,
        None => {
            check_front()?;
            if !global_allowed() {
                return Err(Unavailable);
            }
            read(true).ok_or(Unavailable)?
        }
    };
    if owner != pid {
        return Err(TargetChanged);
    }
    check_front()?;
    Ok(element)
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
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(value: CFTypeRef) -> u8;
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

    #[derive(Debug)]
    pub(super) struct FocusedElement(usize);
    impl Drop for FocusedElement {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.0 as CFTypeRef);
            }
        }
    }
    const AX_VALUE_CF_RANGE_TYPE: i32 = 4;

    pub(super) fn is_accessibility_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    use std::time::{Duration, Instant};

    enum Attempt {
        InFlight,
        RetryAt {
            launch: Option<u64>,
            deadline: Instant,
        },
    }

    #[derive(Default)]
    pub(super) struct Enablement {
        attempts: parking_lot::Mutex<std::collections::HashMap<i32, Attempt>>,
    }

    impl Enablement {
        pub(super) fn ensure(
            &self,
            (pid, launch): (i32, Option<u64>),
            now: impl Fn() -> Instant,
            enable: impl FnOnce() -> bool,
        ) {
            {
                let mut attempts = self.attempts.lock();
                let at = now();
                match attempts.get(&pid) {
                    Some(Attempt::InFlight) => return,
                    Some(Attempt::RetryAt {
                        launch: previous,
                        deadline,
                    }) if *previous == launch && at < *deadline => return,
                    _ => {}
                }
                if attempts.len() >= 128 {
                    attempts.retain(|_, entry| matches!(entry, Attempt::InFlight));
                }
                attempts.insert(pid, Attempt::InFlight);
            }
            // AX calls can outlast the entire failure backoff. Do not hold
            // the lock during IPC or cache a PID-only success across launches.
            let verified = enable() && launch.is_some();
            let delay = if verified {
                Duration::from_secs(60)
            } else {
                Duration::from_millis(200)
            };
            self.attempts.lock().insert(
                pid,
                Attempt::RetryAt {
                    launch,
                    deadline: now() + delay,
                },
            );
        }
    }

    fn launch_date(pid: i32) -> Option<u64> {
        use objc2::{
            msg_send,
            runtime::{AnyClass, AnyObject},
        };
        unsafe {
            let cls = AnyClass::get("NSRunningApplication")?;
            let app: *mut AnyObject = msg_send![cls, runningApplicationWithProcessIdentifier: pid];
            if app.is_null() {
                return None;
            }
            let date: *mut AnyObject = msg_send![app, launchDate];
            if date.is_null() {
                return None;
            }
            let launch: f64 = msg_send![date, timeIntervalSinceReferenceDate];
            Some(launch.to_bits())
        }
    }

    pub(super) fn ensure_app_accessibility(pid: i32) {
        static CACHE: std::sync::OnceLock<Enablement> = std::sync::OnceLock::new();
        CACHE.get_or_init(Enablement::default).ensure(
            (pid, launch_date(pid)),
            Instant::now,
            || unsafe {
                let application = AXUIElementCreateApplication(pid);
                if application.is_null() {
                    return false;
                }
                if AXUIElementSetMessagingTimeout(application, 0.15) != AX_ERROR_SUCCESS {
                    CFRelease(application as CFTypeRef);
                    return false;
                }
                let mut complete = true;
                for attr_name in [
                    b"AXManualAccessibility\0".as_slice(),
                    b"AXEnhancedUserInterface\0".as_slice(),
                ] {
                    complete &= super::ax_read_allowed()
                        && cfstring_from_static(attr_name).is_some_and(|attr| {
                            let result =
                                AXUIElementSetAttributeValue(application, attr, kCFBooleanTrue);
                            CFRelease(attr);
                            result == AX_ERROR_SUCCESS
                        });
                }
                CFRelease(application as CFTypeRef);
                complete
            },
        );
    }

    unsafe fn is_attribute_settable(element: AxUiElementRef, name: &'static [u8]) -> bool {
        if !super::ax_read_allowed() {
            return false;
        }
        let Some(key) = cfstring_from_static(name) else {
            return false;
        };
        let mut settable = 0u8;
        let result = AXUIElementIsAttributeSettable(element, key, &mut settable);
        CFRelease(key);
        result == AX_ERROR_SUCCESS && settable != 0
    }

    pub(super) fn focused_is_password_or_readonly() -> (bool, bool) {
        field_restrictions(capture_focused_element().as_deref())
    }

    pub(super) fn field_restrictions(focused: Option<&FocusedElement>) -> (bool, bool) {
        if crate::insertion::unicode_keystroke::is_secure_input_enabled() {
            return (true, false);
        }
        let Some(focused) = focused else {
            return (false, false);
        };
        unsafe {
            let raw = focused.raw() as AxUiElementRef;
            let role = string_attribute(raw, b"AXRole\0");
            let subrole = string_attribute(raw, b"AXSubrole\0");
            if role.as_deref() == Some("AXSecureTextField")
                || subrole.as_deref() == Some("AXSecureTextField")
            {
                return (true, false);
            }
            let read_only_role = matches!(
                role.as_deref(),
                Some("AXStaticText" | "AXHeading" | "AXLink" | "AXImage")
            );
            if read_only_role
                && !is_attribute_settable(raw, b"AXSelectedText\0")
                && !is_attribute_settable(raw, b"AXValue\0")
            {
                return (false, true);
            }
        }
        (false, false)
    }

    impl FocusedElement {
        pub(super) fn raw(&self) -> *mut c_void {
            self.0 as *mut c_void
        }
        pub(super) fn retained_raw(&self) -> *mut c_void {
            unsafe { CFRetain(self.0 as CFTypeRef).cast_mut() }
        }

        pub(super) fn accepts_text(&self) -> bool {
            let raw = self.raw() as AxUiElementRef;
            unsafe {
                let flag = |name| {
                    let value = attribute(raw, name)?;
                    let result = (CFGetTypeID(value) == CFBooleanGetTypeID())
                        .then(|| CFBooleanGetValue(value) != 0);
                    CFRelease(value);
                    result
                };
                let Some(role) = self.role() else {
                    return false;
                };
                if flag(b"AXEnabled\0") == Some(false)
                    || flag(b"AXReadOnly\0") == Some(true)
                    || string_attribute(raw, b"AXSubrole\0").as_deref() == Some("AXSecureTextField")
                {
                    return false;
                }
                let editable = flag(b"AXEditable\0");
                super::input_role(&role, false, editable)
                    || super::input_role(
                        &role,
                        is_attribute_settable(raw, b"AXSelectedText\0"),
                        editable,
                    )
            }
        }

        pub(super) fn role(&self) -> Option<String> {
            unsafe { string_attribute(self.0 as AxUiElementRef, b"AXRole\0") }
        }
        pub(super) fn window(&self) -> Option<std::sync::Arc<Self>> {
            unsafe {
                if let Some(value) = element_attribute(self.0 as AxUiElementRef, b"AXWindow\0") {
                    return Some(std::sync::Arc::new(Self(value as usize)));
                }
                if string_attribute(self.0 as AxUiElementRef, b"AXRole\0").as_deref()
                    == Some("AXWindow")
                {
                    let retained = CFRetain(self.0 as CFTypeRef);
                    return Some(std::sync::Arc::new(Self(retained as usize)));
                }
                let mut current = element_attribute(self.0 as AxUiElementRef, b"AXParent\0")?;
                for _ in 0..12 {
                    if let Some(value) = element_attribute(current as AxUiElementRef, b"AXWindow\0")
                    {
                        CFRelease(current);
                        return Some(std::sync::Arc::new(Self(value as usize)));
                    }
                    if string_attribute(current as AxUiElementRef, b"AXRole\0").as_deref()
                        == Some("AXWindow")
                    {
                        return Some(std::sync::Arc::new(Self(current as usize)));
                    }
                    let Some(parent) = element_attribute(current as AxUiElementRef, b"AXParent\0")
                    else {
                        break;
                    };
                    if CFEqual(parent, current) != 0 {
                        CFRelease(parent);
                        break;
                    }
                    CFRelease(current);
                    current = parent;
                }
                CFRelease(current);
                None
            }
        }
        pub(super) fn belongs_to_window(&self, window: &Self) -> bool {
            self.window().is_some_and(|current| current.same_as(window))
        }
        pub(super) fn is_focused_window(&self, pid: i32) -> bool {
            self.focused_window_matches(pid) == Some(true)
        }
        pub(super) fn focused_window_matches(&self, pid: i32) -> Option<bool> {
            unsafe {
                let application = AXUIElementCreateApplication(pid);
                if application.is_null() {
                    return None;
                }
                AXUIElementSetMessagingTimeout(application, 0.2);
                let focused = element_attribute(application, b"AXFocusedWindow\0");
                CFRelease(application as CFTypeRef);
                focused.map(|focused| {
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
            capture_focused_element().is_some_and(|current| unsafe {
                CFEqual(self.0 as CFTypeRef, current.0 as CFTypeRef) != 0
            })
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
    // Per-app access can expose a target through its application element
    // while the system-wide focus query is unavailable. Do not ask for global
    // access, or fall back to another process if the front app has changed.
    pub(super) fn capture_focused_element() -> Option<std::sync::Arc<FocusedElement>> {
        capture_app_focus(super::current_front_app_pid()?)
    }

    pub(super) fn capture_app_focus(pid: i32) -> Option<std::sync::Arc<FocusedElement>> {
        checked_app_focus(pid).ok()
    }

    pub(super) fn checked_app_focus(
        pid: i32,
    ) -> Result<std::sync::Arc<FocusedElement>, super::bound_native::Failure> {
        use super::bound_native::Failure::TargetChanged;
        let bundle = super::bundle_id_for_pid(pid);
        if !crate::permissions::accessibility_allows(bundle.as_deref()) {
            return Err(TargetChanged);
        }
        let read = |global| unsafe {
            let root = if global {
                AXUIElementCreateSystemWide()
            } else {
                AXUIElementCreateApplication(pid)
            };
            if root.is_null() {
                return None;
            }
            if AXUIElementSetMessagingTimeout(root, 0.2) != AX_ERROR_SUCCESS {
                CFRelease(root as CFTypeRef);
                return None;
            }
            let focused = element_attribute(root, b"AXFocusedUIElement\0");
            CFRelease(root as CFTypeRef);
            let mut elem = FocusedElement(focused? as usize);
            // Follow explicit focus links only. A search for the first editable
            // descendant can silently choose a sibling input in a web view.
            for _ in 0..4 {
                let raw = elem.raw() as AxUiElementRef;
                let mut owner = 0;
                if !super::ax_read_allowed()
                    || AXUIElementGetPid(raw, &mut owner) != AX_ERROR_SUCCESS
                {
                    return None;
                }
                if owner != pid {
                    return Some((owner, elem));
                }
                let role = elem.role();
                if !matches!(
                    role.as_deref(),
                    None | Some("AXWindow" | "AXGroup" | "AXWebArea" | "AXScrollArea")
                ) {
                    return Some((owner, elem));
                }
                if let Some(inner) = element_attribute(raw, b"AXFocusedUIElement\0") {
                    let inner = FocusedElement(inner as usize);
                    if !elem.same_as(&inner) {
                        elem = inner;
                        continue;
                    }
                }
                // An app may return its window before the accessibility tree
                // is ready. Let the scoped resolver try system focus in that case.
                if role.is_none() || role.as_deref() == Some("AXWindow") {
                    return None;
                }
                return Some((owner, elem));
            }
            None
        };
        super::resolve_front_focus(
            pid,
            read,
            || crate::permissions::accessibility_allows(None),
            super::current_front_app_pid,
        )
        .map(std::sync::Arc::new)
    }

    pub fn read_selected_text() -> Option<String> {
        if crate::insertion::unicode_keystroke::is_secure_input_enabled() {
            return None;
        }
        let focused = capture_focused_element()?;
        if field_restrictions(Some(&focused)).0 {
            return None;
        }
        let raw = focused.raw() as AxUiElementRef;
        let result = unsafe {
            string_attribute(raw, b"AXSelectedText\0")
                .filter(|text| !text.is_empty())
                .or_else(|| read_selected_text_via_range(raw))
        }?;
        (focused.is_current() && !crate::insertion::unicode_keystroke::is_secure_input_enabled())
            .then_some(result)
    }

    unsafe fn read_selected_text_via_range(focused: AxUiElementRef) -> Option<String> {
        let range_val = attribute(focused, b"AXSelectedTextRange\0")?;
        if CFGetTypeID(range_val) != AXValueGetTypeID()
            || AXValueGetType(range_val) != AX_VALUE_CF_RANGE_TYPE
        {
            CFRelease(range_val);
            return None;
        }
        let mut cf_range = CfRange {
            location: 0,
            length: 0,
        };
        let decoded = AXValueGetValue(
            range_val,
            AX_VALUE_CF_RANGE_TYPE,
            (&mut cf_range as *mut CfRange).cast(),
        ) != 0;
        if !decoded || cf_range.location < 0 || cf_range.length <= 0 {
            CFRelease(range_val);
            return None;
        }

        if let Some(key) = cfstring_from_static(b"AXStringForRange\0") {
            let mut out: CFTypeRef = std::ptr::null();
            let status =
                AXUIElementCopyParameterizedAttributeValue(focused, key, range_val, &mut out);
            CFRelease(key);
            if status == AX_ERROR_SUCCESS && !out.is_null() {
                let text = if CFGetTypeID(out) == CFStringGetTypeID() {
                    cfstring_to_rust(out)
                } else {
                    None
                };
                CFRelease(out);
                if text.as_deref().is_some_and(|text| !text.is_empty()) {
                    CFRelease(range_val);
                    return text;
                }
            }
        }
        CFRelease(range_val);

        let full_value = string_attribute(focused, b"AXValue\0")?;
        let units: Vec<u16> = full_value.encode_utf16().collect();
        let start = usize::try_from(cf_range.location).ok()?;
        let len = usize::try_from(cf_range.length).ok()?;
        let end = start.checked_add(len)?;
        let slice = units.get(start..end)?;
        String::from_utf16(slice).ok().filter(|s| !s.is_empty())
    }

    unsafe fn attribute(element: AxUiElementRef, name: &'static [u8]) -> Option<CFTypeRef> {
        if !super::ax_read_allowed() {
            return None;
        }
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
    pub fn read_explicit_qa_text() -> Option<String> {
        read_explicit_text(None).ok().flatten()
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
        if crate::insertion::unicode_keystroke::is_secure_input_enabled() {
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
        let Some(pid) = current_front_app_pid() else {
            return (None, None, None);
        };
        let Some(cls) = AnyClass::get("NSRunningApplication") else {
            return (None, None, None);
        };
        let app: *mut AnyObject = msg_send![cls, runningApplicationWithProcessIdentifier: pid];
        if app.is_null() {
            return (None, None, None);
        }
        let name_obj: *mut AnyObject = msg_send![app, localizedName];
        let bundle_obj: *mut AnyObject = msg_send![app, bundleIdentifier];
        let name = ns_string_to_rust(name_obj);
        let bundle = ns_string_to_rust(bundle_obj);
        if current_front_app_pid() != Some(pid) {
            return (None, None, None);
        }
        (name, bundle, Some(pid))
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

pub(crate) fn process_for_target(target: &SelectionInsertionTarget) -> Option<i32> {
    target.macos.as_ref()?.front_app_pid.filter(|pid| *pid > 0)
}

pub(crate) fn bundle_id_for_target(target: &SelectionInsertionTarget) -> Option<String> {
    target
        .macos
        .as_ref()
        .and_then(|captured| captured.bundle_id.clone())
}

pub(crate) fn is_read_only_target(target: &SelectionInsertionTarget) -> bool {
    target.read_only_target
}

pub(crate) fn secure_input_focused() -> bool {
    macos_ax::focused_is_password_or_readonly().0
}

pub(crate) fn has_non_empty_captured_selection(target: &SelectionInsertionTarget) -> bool {
    target.dictation_position.is_some_and(|(_, len)| len > 0)
}

pub(crate) fn has_frozen_ax_binding(target: &SelectionInsertionTarget) -> bool {
    !target.read_only_target && target.is_native_bound()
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
    // NSWorkspace.frontmostApplication may still name the previous app
    // until the main run loop drains. A blocking delivery worker must see
    // switches immediately, even when the UI thread is busy. Query the
    // Process Manager without reading any other application's AX contents.
    #[repr(C)]
    struct ProcessSerialNumber {
        high: u32,
        low: u32,
    }
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetFrontProcess(process: *mut ProcessSerialNumber) -> i16;
        fn GetProcessPID(process: *const ProcessSerialNumber, pid: *mut i32) -> i32;
    }
    let mut process = ProcessSerialNumber { high: 0, low: 0 };
    let mut pid = 0;
    unsafe {
        (GetFrontProcess(&mut process) == 0 && GetProcessPID(&process, &mut pid) == 0 && pid > 0)
            .then_some(pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_ax_budget_stops_traversal_and_does_not_leak_into_delivery() {
        assert!(ax_read_allowed());
        with_ax_deadline(std::time::Instant::now(), || assert!(!ax_read_allowed()));
        assert!(ax_read_allowed());
    }

    #[test]
    fn failed_or_incomplete_enablement_backs_off_without_poisoning_reused_pids() {
        use std::time::Instant;
        let cache = macos_ax::Enablement::default();
        let at = Instant::now();
        for key in [(42, Some(1)), (42, None)] {
            let clock = std::cell::Cell::new(at);
            let calls = std::cell::Cell::new(0);
            let attempt = || {
                calls.set(calls.get() + 1);
                calls.get() >= 2
            };
            cache.ensure(
                key,
                || clock.get(),
                || {
                    clock.set(at + Duration::from_secs(1));
                    cache.ensure(key, || clock.get(), || panic!("concurrent AX call"));
                    cache.ensure(
                        (42, None),
                        || clock.get(),
                        || panic!("missing launch date during active call"),
                    );
                    attempt()
                },
            );
            cache.ensure(
                key,
                || at + Duration::from_millis(1199),
                || panic!("early retry"),
            );
            cache.ensure(key, || at + Duration::from_millis(1200), attempt);
            cache.ensure(key, || at + Duration::from_secs(2), attempt);
            assert_eq!(calls.get(), if key.1.is_some() { 2 } else { 3 });
        }
        let reused = std::cell::Cell::new(false);
        cache.ensure(
            (42, Some(2)),
            || at + Duration::from_secs(2),
            || {
                reused.set(true);
                true
            },
        );
        assert!(reused.get());
    }

    #[test]
    fn shallow_delivery_can_never_authorize_return() {
        for window in [None, Some(1)] {
            let target = SelectionInsertionTarget {
                macos: Some(MacosSelectionTarget {
                    front_app_pid: Some(42),
                    bound_at_delivery: true,
                    dictation_window: window,
                    front_app: None,
                    name: None,
                    bundle_id: None,
                    dictation_element: None,
                    dictation_ax_window: None,
                }),
                ..Default::default()
            };
            assert!(!post_insert_target_is_current(&target));
            if window.is_none() {
                assert!(!delivery_focus_is_current(&target));
            }
        }
    }

    #[test]
    fn same_range_replacements_require_the_text_bound_at_delivery() {
        let mut target = SelectionInsertionTarget {
            dictation_position: Some((12, 5)),
            ..Default::default()
        };
        target.bind_replacement(|_| Some(17));
        assert!(target.replacement_unchanged(|_| Some(17)));
        assert!(!target.replacement_unchanged(|_| Some(18)));
        assert!(!target.replacement_unchanged(|_| None));
        target.bind_replacement(|_| None);
        assert!(!target.replacement_unchanged(|_| None));
        target.read_only_target = true;
        target.bind_replacement(|_| panic!("must not read a protected selection"));
        assert!(!target.replacement_unchanged(|_| Some(17)));
        target.read_only_target = false;
        for position in [None, Some((12, 0))] {
            target.dictation_position = position;
            target.bind_replacement(|_| panic!("no selection to bind"));
            assert!(target.replacement_unchanged(|_| panic!("no selection to check")));
        }
        target.dictation_position = Some((12, 5));
        target
            .cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        target.bind_replacement(|_| panic!("cancelled before binding"));
        assert!(!target.replacement_unchanged(|_| panic!("no proof to check")));
    }

    #[test]
    fn per_app_focus_precedes_global_queries_and_never_crosses_processes() {
        let scoped = resolve_front_focus(
            42,
            |global| {
                assert!(!global);
                Some((42, "app"))
            },
            || panic!("global access is unnecessary"),
            || Some(42),
        );
        assert_eq!(scoped, Ok("app"));
        for (global, foreground, owner, expected) in [
            (false, 42, 42, None),
            (true, 42, 42, Some("global")),
            (true, 42, 43, None),
            (true, 43, 42, None),
        ] {
            assert_eq!(
                resolve_front_focus(
                    42,
                    |system| {
                        if system {
                            assert!(global && foreground == 42);
                        }
                        system.then_some((owner, "global"))
                    },
                    || global,
                    || Some(foreground),
                )
                .ok(),
                expected,
            );
        }
        for (owner, front) in [(43, Some(42)), (42, Some(43)), (42, None)] {
            assert_eq!(
                resolve_front_focus(
                    42,
                    |_| Some((owner, "stale")),
                    || panic!("a mismatched app must stop the query"),
                    || front,
                ),
                Err(if front.is_none() {
                    bound_native::Failure::Unavailable
                } else {
                    bound_native::Failure::TargetChanged
                }),
            );
        }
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

    #[test]
    fn macos_front_window_id_prefers_normal_layer_and_falls_back_to_floating_panel() {
        assert_eq!(
            select_macos_front_window_id(&[(42, 8, 200), (42, 0, 100)], 42),
            Some(100)
        );
        assert_eq!(
            select_macos_front_window_id(&[(42, 24, 300), (42, 8, 200), (42, 0, 0)], 42),
            Some(200)
        );
        assert_eq!(
            select_macos_front_window_id(&[(99, 0, 100), (42, 24, 300)], 42),
            None
        );
    }

    #[test]
    fn only_a_fresh_caret_can_use_ax_window_identity_when_cg_has_no_number() {
        assert!(window_number_matches(None, true, || panic!(
            "no number to compare"
        )));
        assert!(!window_number_matches(None, false, || Some(1)));
        for live in [false, true] {
            assert!(window_number_matches(Some(3), live, || Some(3)));
            assert!(!window_number_matches(Some(3), live, || None));
            assert!(!window_number_matches(Some(3), live, || Some(4)));
        }
    }

    #[test]
    fn macos_tiered_target_binding_distinguishes_native_vs_clipboard_fallback() {
        let mut target = SelectionInsertionTarget {
            dictation_position: Some((0, 5)),
            macos: Some(MacosSelectionTarget {
                front_app: Some("Chrome".into()),
                name: Some("Chrome".into()),
                bundle_id: Some("com.google.Chrome".into()),
                front_app_pid: Some(4242),
                dictation_window: Some(1001),
                bound_at_delivery: false,
                dictation_element: None,
                dictation_ax_window: None,
            }),
            ..Default::default()
        };
        assert!(!target.is_native_bound());
        target.captured_via_clipboard = true;
        assert!(!target.is_native_bound());
    }

    #[test]
    fn a_lost_selection_ack_only_allows_observation_not_a_second_mutation() {
        use openless_core::{BackendError, BackendErrorCode, InsertOutcome};
        let unknown = BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            "selectionPolishWriteUnconfirmed",
        );
        let result = after_selection_rejection(
            unknown.clone(),
            || panic!("the asynchronous AX write may already have succeeded"),
            || panic!("the caller must check the receipt before copying"),
        );
        assert_eq!(result, Err(unknown));
        let changed = BackendError::new(
            BackendErrorCode::Platform,
            "selectionPolishSelectionChanged",
        );
        assert_eq!(
            after_selection_rejection(
                changed,
                || panic!("selection changed"),
                || Ok(InsertOutcome::CopiedFallback)
            ),
            Ok(InsertOutcome::CopiedFallback)
        );
        let cancelled = BackendError::new(BackendErrorCode::Cancelled, "cancelled");
        assert!(after_selection_rejection(
            cancelled,
            || panic!("cancellation cannot authorize a paste"),
            || panic!("cancellation cannot authorize a copy"),
        )
        .is_err());
        let unavailable = BackendError::new(
            BackendErrorCode::Platform,
            "selectionPolishTargetUnavailable",
        );
        assert_eq!(
            after_selection_rejection(
                unavailable,
                || Ok(InsertOutcome::PasteSent),
                || panic!("preflight only")
            ),
            Ok(InsertOutcome::PasteSent)
        );
    }

    #[test]
    fn macos_paste_status_mapping_handles_inserted_paste_sent_copied_and_fallback() {
        let mut fallback_calls = 0usize;
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::Inserted, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::Inserted
        );
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::PasteSent, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::PasteSent
        );
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::CopiedFallback, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::CopiedFallback
        );
        assert_eq!(fallback_calls, 0);
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::NotRequested, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::CopiedFallback
        );
        assert_eq!(fallback_calls, 1);
    }

    #[test]
    fn macos_non_native_paste_flags_block_terminals_readonly_and_secure_input() {
        assert!(non_native_paste_flags_allowed(
            false,
            false,
            false,
            false,
            false,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            true,
            false,
            false,
            false,
            false,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            false,
            true,
            false,
            false,
            false,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            false,
            false,
            true,
            false,
            false,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            false,
            false,
            false,
            true,
            false,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            false,
            false,
            false,
            false,
            true,
            Some("com.google.Chrome"),
        ));
        assert!(!non_native_paste_flags_allowed(
            false,
            false,
            false,
            false,
            false,
            Some("com.apple.Terminal"),
        ));
    }

    #[test]
    fn terminal_target_metadata_matches_bundle_id_and_front_app_label() {
        assert!(is_terminal_target_metadata(
            Some("com.apple.Terminal"),
            Some("Notes (com.apple.Notes)"),
        ));
        assert!(is_terminal_target_metadata(
            None,
            Some("iTerm2 (com.googlecode.iterm2)"),
        ));
        assert!(is_terminal_target_metadata(
            None,
            Some("Ghostty (com.mitchellh.ghostty)"),
        ));
        assert!(!is_terminal_target_metadata(
            Some("com.apple.Notes"),
            Some("Notes (com.apple.Notes)"),
        ));
        assert!(is_terminal_target_metadata(None, Some("Terminal")));
        assert!(!is_terminal_target_metadata(
            None,
            Some("Terminal Settings")
        ));
        assert!(!is_terminal_target_metadata(None, None));
    }

    #[test]
    fn terminal_destination_checks_identity_and_flags_without_a_caret_binding() {
        let app = MacosSelectionTarget {
            front_app: Some("Terminal (com.apple.Terminal)".into()),
            name: Some("Terminal".into()),
            bundle_id: Some("com.apple.Terminal".into()),
            front_app_pid: Some(11),
            dictation_window: Some(7),
            bound_at_delivery: false,
            dictation_element: None,
            dictation_ax_window: None,
        };
        assert!(is_terminal_destination(&app));
        let target = SelectionInsertionTarget {
            macos: Some(app.clone()),
            ..Default::default()
        };
        // Pinned terminal targets have no caret range and no native binding.
        assert!(!target.is_native_bound());
        assert!(target.dictation_position.is_none());
        // Without a captured element/window the terminal cannot be verified.
        assert!(!terminal_destination_is_current(&target, &app));
        assert!(!dictation_destination_is_current(&target));
        let mut read_only = target.clone();
        read_only.read_only_target = true;
        assert!(!terminal_destination_is_current(&read_only, &app));
        let mut cancelled = target;
        cancelled.cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert!(!terminal_destination_is_current(&cancelled, &app));
        assert!(!dictation_destination_is_current(&cancelled));
    }

    #[test]
    fn transactional_streaming_target_metadata_checks_readonly_selection_and_binding() {
        let mut target = SelectionInsertionTarget {
            dictation_position: Some((4, 3)),
            read_only_target: true,
            ..Default::default()
        };
        assert!(is_read_only_target(&target));
        assert!(has_non_empty_captured_selection(&target));
        assert!(!has_frozen_ax_binding(&target));

        target.dictation_position = Some((4, 0));
        target.read_only_target = false;
        assert!(!is_read_only_target(&target));
        assert!(!has_non_empty_captured_selection(&target));
        assert!(!has_frozen_ax_binding(&target));
    }
}

#[cfg(test)]
mod field_tests {
    #[test]
    fn require_text_input_evidence_not_just_a_front_window_or_editable_value() {
        for (role, selected_text_settable, editable, expected) in [
            ("AXWindow", false, None, false),
            ("AXButton", false, None, false),
            ("AXSlider", false, Some(true), false),
            ("AXTextArea", false, Some(false), false),
            ("AXTextField", true, Some(false), false),
            ("AXTextField", false, None, true),
            ("AXWebArea", false, None, false),
            ("AXWebArea", false, Some(true), true),
            ("AXGroup", true, None, true),
            ("AXSecureTextField", true, None, false),
        ] {
            assert_eq!(
                super::input_role(role, selected_text_settable, editable),
                expected,
                "{role}"
            );
        }
    }
}
