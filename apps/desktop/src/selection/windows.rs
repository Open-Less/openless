pub(crate) use crate::host_document::read_selection_full as read_selection_for_validation;
use openless_windows::target_position;
use openless_desktop_host::selection::{
    direct_delivery, target_position as shared_target_position,
};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub(crate) struct SelectionInsertionTarget {
    pub(crate) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    dictation_position: Option<(u64, u64)>,
    pub(crate) original_clipboard: std::sync::Arc<parking_lot::Mutex<Option<u64>>>,
    dictation_control: Option<Vec<i32>>,
    windows: Option<WindowsSelectionTarget>,
    windows_app: Option<openless_core::app_style_routing::InputApp>,
    app_only: bool,
    captured_via_clipboard: bool,
    password_target: bool,
    read_only_target: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowsSelectionTarget {
    foreground_window: usize,
    focused_window: usize,
    foreground_process_id: u32,
    foreground_thread_id: u32,
    focused_process_id: u32,
    focused_thread_id: u32,
}

impl SelectionInsertionTarget {
    pub(crate) fn foreground_app_only() -> Self {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        Self {
            windows_app: windows_app_for_window(unsafe { GetForegroundWindow() }),
            app_only: true,
            ..Self::default()
        }
    }

    pub(crate) fn for_live_delivery(&self) -> Self {
        Self {
            cancelled: self.cancelled.clone(),
            windows_app: self.windows_app.clone(),
            app_only: true,
            ..Self::default()
        }
    }

    fn is_native_bound(&self) -> bool {
        !self.captured_via_clipboard
            && self.dictation_control.is_some()
            && self.dictation_position.is_some()
    }

    pub(crate) fn is_unwritable(&self) -> bool {
        self.password_target || self.read_only_target
    }

    pub(crate) fn matches_frozen_control(&self, id: &[i32]) -> bool {
        self.is_native_bound() && !id.is_empty() && self.dictation_control.as_deref() == Some(id)
    }

    pub(crate) fn dictation_position(&self) -> Option<(u64, u64)> {
        self.dictation_position
    }

    pub(crate) fn ime_submit_target(&self) -> Option<crate::insertion::windows_ime_ipc::ImeSubmitTarget> {
        use crate::insertion::windows_ime_ipc::ImeSubmitTarget;

        let target = self.windows?;
        [
            ImeSubmitTarget {
                process_id: target.focused_process_id,
                thread_id: target.focused_thread_id,
                window_handle: target.focused_window,
            },
            ImeSubmitTarget {
                process_id: target.foreground_process_id,
                thread_id: target.foreground_thread_id,
                window_handle: target.foreground_window,
            },
        ]
        .into_iter()
        .find(|id| id.process_id != 0 && id.thread_id != 0 && id.window_handle != 0)
    }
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
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let foreground = unsafe { GetForegroundWindow() };
    let windows = capture_windows_selection_target_for_window(foreground);
    let windows_app = windows.map_or_else(
        || windows_app_for_window(foreground),
        |target| crate::activity_app_icons::app_for_pid(target.focused_process_id),
    );
    let (password_target, read_only_target) =
        crate::host_document::focused_is_password_or_readonly();
    let dictation_control = crate::host_document::focused_input_identity();
    let dictation_position = crate::host_document::focused_input_position();
    let windows = windows.filter(|captured| capture_windows_selection_target() == Some(*captured));
    let (dictation_control, dictation_position) = if windows.is_some() {
        (dictation_control, dictation_position)
    } else {
        (None, None)
    };
    SelectionInsertionTarget {
        windows,
        windows_app,
        dictation_control,
        dictation_position,
        password_target,
        read_only_target,
        ..Default::default()
    }
}

pub(crate) fn capture_selection_text(
    target: &mut SelectionInsertionTarget,
) -> Result<Option<String>, openless_core::BackendError> {
    let (is_password, is_read_only) = crate::host_document::focused_is_password_or_readonly();
    target.password_target = is_password;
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

    // If UIA/Win32 explicitly reported a 0-length caret, avoid sending Ctrl+C
    // (editors like VS Code copy the whole current line when nothing is selected).
    if target.dictation_position.is_some_and(|(_, len)| len == 0) {
        return Ok(None);
    }

    if !can_clipboard_capture_selection(target) {
        return Ok(None);
    }

    if !window_target_is_current(target) {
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
            log::warn!("[selection] Windows clipboard selection capture failed: {error}");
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
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    if target.is_unwritable() {
        return selection_result_fallback(target, text);
    }

    if !target.is_native_bound() {
        let expected = *target.original_clipboard.lock();
        if expected.is_none() {
            return selection_result_fallback(target, text);
        }
        let status = crate::insertion::TextInserter::new().insert_guarded(
            text,
            false,
            crate::types::PasteShortcut::CtrlV,
            expected,
            || non_native_paste_is_current(target),
        );
        return map_selection_paste_status(status, || selection_result_fallback(target, text));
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
            if error.code == openless_core::BackendErrorCode::OutcomeUnknown {
                return direct_delivery::fallback_result(
                    error,
                    selection_result_fallback(target, text),
                );
            }
            let expected = *target.original_clipboard.lock();
            if expected.is_none() {
                return selection_result_fallback(target, text);
            }
            let status = crate::insertion::TextInserter::new().insert_guarded(
                text,
                false,
                crate::types::PasteShortcut::CtrlV,
                expected,
                || selection_insertion_target_is_current(target),
            );
            map_selection_paste_status(status, || selection_result_fallback(target, text))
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
        let captured = target.windows.as_ref()?;
        Some(HostTargetIdentity {
            process_id: captured.focused_process_id,
            window_token: opaque_target_token("window", captured.foreground_window),
            control_token: opaque_target_token("control", target.dictation_control.as_ref()?),
            selection: target
                .dictation_position
                .map(|(start, length)| HostSelectionRange {
                    start,
                    length,
                    unit: HostTextUnit::Native,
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
        if !shared_target_position::unchanged(Some(captured), Some(current)) {
            return Validation::PositionChanged;
        }
    }
    if native_input_target_is_current(target) {
        Validation::Current
    } else {
        Validation::TargetChanged
    }
}

pub(crate) fn selection_insertion_target_is_captured(target: &SelectionInsertionTarget) -> bool {
    {
        target.windows.is_some()
    }
}

fn verify_dictation_target_internal(
    target: &SelectionInsertionTarget,
    explicitly_cancelled: bool,
    position_matches: impl FnOnce() -> bool,
) -> target_position::DictationTargetCheck {
    let cancelled = || explicitly_cancelled || selection_insertion_target_is_cancelled(target);
    let captured_window = target.windows;
    target_position::verify_captured_target(
        cancelled,
        target.is_unwritable(),
        captured_window.is_some(),
        || {
            captured_window
                .is_some_and(|captured| capture_windows_selection_target() == Some(captured))
        },
        || {
            target.dictation_control.as_deref().is_none_or(|captured| {
                shared_target_position::same_control(
                    Some(captured),
                    crate::host_document::focused_input_identity().as_deref(),
                )
            })
        },
        position_matches,
        || {
            let (is_password, is_read_only) =
                crate::host_document::focused_is_password_or_readonly();
            is_password || is_read_only
        },
    )
}

pub(crate) fn verify_dictation_target(
    target: &SelectionInsertionTarget,
    explicitly_cancelled: bool,
) -> target_position::DictationTargetCheck {
    verify_dictation_target_internal(target, explicitly_cancelled, || {
        shared_target_position::matches_if_captured(
            target.dictation_position,
            crate::host_document::focused_input_position,
        )
    })
}

pub(crate) fn verify_dictation_target_ignoring_position(
    target: &SelectionInsertionTarget,
    explicitly_cancelled: bool,
) -> target_position::DictationTargetCheck {
    verify_dictation_target_internal(target, explicitly_cancelled, || true)
}

pub(crate) fn verify_dictation_target_with_position(
    target: &SelectionInsertionTarget,
    explicitly_cancelled: bool,
    tracker: &mut target_position::StreamingPositionTracker,
) -> target_position::DictationTargetCheck {
    verify_dictation_target_internal(target, explicitly_cancelled, || {
        if !tracker.tracks_position() {
            return true;
        }
        tracker.verify_and_advance(crate::host_document::focused_input_position())
    })
}

pub(crate) fn dictation_window_focus_is_current(
    target: &SelectionInsertionTarget,
    explicitly_cancelled: bool,
) -> bool {
    !explicitly_cancelled
        && !selection_insertion_target_is_cancelled(target)
        && !target.is_unwritable()
        && target
            .windows
            .is_some_and(|captured| capture_windows_selection_target() == Some(captured))
}

pub(crate) fn capture_live_cursor_dictation_target(
    session_cancelled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    explicitly_cancelled: &std::sync::atomic::AtomicBool,
) -> Result<SelectionInsertionTarget, target_position::DictationTargetCheck> {
    let is_cancelled = || {
        explicitly_cancelled.load(std::sync::atomic::Ordering::Acquire)
            || session_cancelled.load(std::sync::atomic::Ordering::Acquire)
    };
    if is_cancelled() {
        return Err(target_position::DictationTargetCheck::Cancelled);
    }
    let mut live = capture_selection_insertion_target();
    live.cancelled = std::sync::Arc::clone(session_cancelled);
    if live.windows.is_none() {
        return Err(target_position::DictationTargetCheck::Unavailable);
    }
    if live.is_unwritable() {
        return Err(target_position::DictationTargetCheck::Unwritable);
    }
    if is_cancelled() {
        return Err(target_position::DictationTargetCheck::Cancelled);
    }
    Ok(live)
}

pub(crate) fn dictation_destination_is_current(target: &SelectionInsertionTarget) -> bool {
    verify_dictation_target(target, false).is_valid()
}

fn exact_return_position(expected: u64, observed: Option<(u64, u64)>) -> bool {
    observed == Some((expected, 0))
}

pub(crate) fn post_insert_target_is_current(target: &SelectionInsertionTarget, expected: u64) -> bool {
    target.is_native_bound()
        && verify_dictation_target_internal(target, false, || {
            exact_return_position(expected, crate::host_document::focused_input_position())
        })
        .is_valid()
        && native_input_target_is_current(target)
}

fn window_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    target.windows.is_some_and(|captured| {
        capture_windows_selection_target().is_some_and(|current| {
            current.foreground_window == captured.foreground_window
                && current.foreground_process_id == captured.foreground_process_id
        })
    })
}

pub(crate) fn capture_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.is_native_bound() {
        native_input_target_is_current(target)
            && shared_target_position::matches_if_captured(
                target.dictation_position,
                crate::host_document::focused_input_position,
            )
    } else {
        window_target_is_current(target)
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
    if !shared_target_position::unchanged(
        target.dictation_position,
        crate::host_document::focused_input_position(),
    ) {
        return false;
    }
    native_input_target_is_current(target)
}

pub(crate) fn selection_write_identity_is_current(target: &SelectionInsertionTarget) -> bool {
    native_input_target_is_current(target)
}

pub(crate) fn selection_insertion_target_is_cancelled(target: &SelectionInsertionTarget) -> bool {
    target.cancelled.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn material_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    verify_dictation_target_ignoring_position(target, false).is_valid()
}

fn native_input_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let Some(captured) = target.windows else {
        return false;
    };
    capture_windows_selection_target().as_ref() == Some(&captured)
        && shared_target_position::same_control(
            target.dictation_control.as_deref(),
            crate::host_document::focused_input_identity().as_deref(),
        )
}

fn windows_terminal_app(app: Option<&openless_core::app_style_routing::InputApp>) -> bool {
    const TERMINAL_NAMES: &[&str] = &[
        "windowsterminal",
        "wt",
        "cmd",
        "powershell",
        "pwsh",
        "conhost",
        "mintty",
        "alacritty",
        "wezterm",
        "wezterm-gui",
        "kitty",
        "hyper",
        "tabby",
    ];
    app.is_some_and(|app| {
        let lower = app.name.trim().to_ascii_lowercase();
        TERMINAL_NAMES.iter().any(|name| lower == *name)
    })
}

fn can_clipboard_capture_selection(target: &SelectionInsertionTarget) -> bool {
    !windows_terminal_app(target.windows_app.as_ref())
}

fn non_native_destination_matches(
    captured: WindowsSelectionTarget,
    current: WindowsSelectionTarget,
    captured_control: Option<&[i32]>,
    current_control: Option<&[i32]>,
    captured_pos: Option<(u64, u64)>,
    current_pos: Option<(u64, u64)>,
) -> bool {
    if !windows_selection_targets_match(captured, current) {
        return false;
    }
    if captured_control.is_some()
        && !shared_target_position::same_control(captured_control, current_control)
    {
        return false;
    }
    if captured_pos.is_some() && !shared_target_position::unchanged(captured_pos, current_pos) {
        return false;
    }
    true
}

fn non_native_paste_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire)
        || target.is_unwritable()
        || windows_terminal_app(target.windows_app.as_ref())
    {
        return false;
    }
    let Some(captured) = target.windows else {
        return false;
    };
    let Some(current) = capture_windows_selection_target() else {
        return false;
    };
    let current_control = target
        .dictation_control
        .as_ref()
        .and_then(|_| crate::host_document::focused_input_identity());
    let current_pos = target
        .dictation_position
        .and_then(|_| crate::host_document::focused_input_position());
    if !non_native_destination_matches(
        captured,
        current,
        target.dictation_control.as_deref(),
        current_control.as_deref(),
        target.dictation_position,
        current_pos,
    ) {
        return false;
    }
    let (is_password, is_read_only) = crate::host_document::focused_is_password_or_readonly();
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
    let Some(captured) = target.windows else {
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
    let Some(current_before_copy) = capture_windows_selection_target() else {
        return SelectionInsertionTargetValidation::TargetUnavailable;
    };
    if !windows_selection_targets_match(captured, current_before_copy) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }

    let current_selection = crate::host_document::read_selection_full();
    if !selection_text_matches(expected_selection, current_selection.as_deref()) {
        return SelectionInsertionTargetValidation::SelectionChanged;
    }

    let Some(current_after_copy) = capture_windows_selection_target() else {
        return SelectionInsertionTargetValidation::TargetUnavailable;
    };
    if !windows_selection_targets_match(captured, current_after_copy) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }
    if !selection_insertion_target_is_current(target) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }
    SelectionInsertionTargetValidation::Valid
}

/// Explicitly restores the original window ONLY for user-triggered selection
/// preview confirmation (`selection_runtime.rs`), never for dictation insertion.
pub(crate) fn reactivate_selection_insertion_target(target: &SelectionInsertionTarget) -> bool {
    if selection_insertion_target_is_cancelled(target) {
        return false;
    }
    reactivate_insertion_target(target, target.is_native_bound())
}

fn windows_target_matches_for_reactivation(
    captured_window: usize,
    captured_pid: u32,
    current_window: usize,
    current_pid: u32,
    exact_match: bool,
    strict_control: bool,
) -> bool {
    if strict_control {
        exact_match
    } else {
        current_window == captured_window && current_pid == captured_pid
    }
}

fn reactivate_insertion_target(target: &SelectionInsertionTarget, strict_control: bool) -> bool {
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };

        if selection_insertion_target_is_cancelled(target) {
            return false;
        }
        let Some(captured) = target.windows else {
            return false;
        };
        if capture_windows_selection_target().is_some_and(|current| {
            windows_target_matches_for_reactivation(
                captured.foreground_window,
                captured.foreground_process_id,
                current.foreground_window,
                current.foreground_process_id,
                current == captured,
                strict_control,
            )
        }) {
            return true;
        }
        if captured.foreground_process_id == std::process::id() {
            return false;
        }
        unsafe {
            let foreground = HWND(captured.foreground_window as *mut _);
            if IsIconic(foreground).as_bool() {
                let _ = ShowWindow(foreground, SW_RESTORE);
            }
            let _ = BringWindowToTop(foreground);
            let _ = SetForegroundWindow(foreground);
        }
        std::thread::sleep(Duration::from_millis(80));
        if !strict_control
            && capture_windows_selection_target().is_some_and(|current| {
                current.foreground_window == captured.foreground_window
                    && current.foreground_process_id == captured.foreground_process_id
            })
        {
            return true;
        }
        capture_windows_selection_target().as_ref() == Some(&captured)
    }
}

pub(crate) fn capture_explicit_qa_selection() -> Option<openless_core::SelectionCapture> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let text = crate::host_document::read_qa_selection();
    text.filter(|text| !text.trim().is_empty())
        .map(|text| openless_core::SelectionCapture {
            text,
            source_app: current_front_app(),
        })
}

fn selection_text_matches(expected: &str, actual: Option<&str>) -> bool {
    actual.is_some_and(|actual| actual == expected)
}

fn capture_windows_selection_target() -> Option<WindowsSelectionTarget> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    capture_windows_selection_target_for_window(unsafe { GetForegroundWindow() })
}

fn capture_windows_selection_target_for_window(
    foreground: windows::Win32::Foundation::HWND,
) -> Option<WindowsSelectionTarget> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsIconic, GUITHREADINFO,
    };

    unsafe {
        if foreground.0.is_null() || IsIconic(foreground).as_bool() {
            return None;
        }

        let mut foreground_process_id = 0;
        let foreground_thread_id =
            GetWindowThreadProcessId(foreground, Some(&mut foreground_process_id));
        if foreground_process_id == 0 || foreground_thread_id == 0 {
            return None;
        }

        let mut gui_info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let focused = if GetGUIThreadInfo(foreground_thread_id, &mut gui_info).is_ok()
            && !gui_info.hwndFocus.0.is_null()
        {
            gui_info.hwndFocus
        } else {
            foreground
        };
        let mut focused_process_id = 0;
        let focused_thread_id = GetWindowThreadProcessId(focused, Some(&mut focused_process_id));
        if focused_process_id == 0
            || focused_thread_id == 0
            || GetForegroundWindow() != foreground
        {
            return None;
        }

        Some(WindowsSelectionTarget {
            foreground_window: foreground.0 as usize,
            focused_window: focused.0 as usize,
            foreground_process_id,
            foreground_thread_id,
            focused_process_id,
            focused_thread_id,
        })
    }
}

fn windows_selection_targets_match(
    captured: WindowsSelectionTarget,
    current: WindowsSelectionTarget,
) -> bool {
    captured == current
}

pub(crate) fn front_app_for_target(target: &SelectionInsertionTarget) -> Option<String> {
    target.windows_app.as_ref().map(|app| app.name.clone())
}

pub(crate) fn input_app_for_target(
    target: &SelectionInsertionTarget,
) -> Option<openless_core::app_style_routing::InputApp> {
    if target.app_only {
        return target.windows_app.clone();
    }
    let captured = target.windows?;
    if captured.focused_process_id == std::process::id() {
        return None;
    }
    target.windows_app.clone()
}

fn windows_app_for_window(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<openless_core::app_style_routing::InputApp> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    crate::activity_app_icons::app_for_pid(pid)
}

pub(crate) fn current_front_app_parts() -> (Option<String>, Option<String>) {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    (
        windows_app_for_window(unsafe { GetForegroundWindow() }).map(|app| app.name),
        None,
    )
}

pub(crate) fn current_front_app() -> Option<String> {
    match current_front_app_parts() {
        (Some(name), Some(bundle)) => Some(format!("{name} ({bundle})")),
        (Some(name), None) => Some(name),
        (None, Some(bundle)) => Some(bundle),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_delivery_shares_cancellation_but_never_reuses_the_context_caret() {
        let context = SelectionInsertionTarget {
            windows: Some(windows_target(10)),
            dictation_control: Some(vec![1, 2]),
            dictation_position: Some((5, 1)),
            ..Default::default()
        };
        let delivery = context.for_live_delivery();
        assert!(context.is_native_bound());
        assert!(delivery.ime_submit_target().is_none());
        assert_eq!(delivery.dictation_position(), None);
        assert!(!delivery.is_native_bound());
        delivery
            .cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        assert!(selection_insertion_target_is_cancelled(&context));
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

    fn windows_target(seed: usize) -> WindowsSelectionTarget {
        WindowsSelectionTarget {
            foreground_window: seed,
            focused_window: seed + 1,
            foreground_process_id: seed as u32 + 2,
            foreground_thread_id: seed as u32 + 3,
            focused_process_id: seed as u32 + 4,
            focused_thread_id: seed as u32 + 5,
        }
    }

    #[test]
    fn ime_submission_keeps_the_captured_control_after_focus_changes() {
        use crate::insertion::windows_ime_ipc::{ImeSubmitRequest, ImeSubmitTarget};

        let mut foreground = SelectionInsertionTarget {
            windows: Some(windows_target(10)),
            ..Default::default()
        };
        let captured = foreground.clone();
        let child = ImeSubmitTarget {
            process_id: 14,
            thread_id: 15,
            window_handle: 11,
        };
        let request = ImeSubmitRequest::plain_commit(
            "session".into(),
            "spoken".into(),
            captured.ime_submit_target(),
            1,
        );
        for sibling in [21, 22] {
            foreground.windows.as_mut().unwrap().focused_window = sibling;
            let attempt = request.clone();
            assert_eq!(attempt.op, openless_windows::ime_protocol::ImeSubmitOp::Commit);
            assert_eq!(attempt.target, Some(child));
            assert_ne!(attempt.target, foreground.ime_submit_target());
            assert!(!attempt.allow_same_process_fallback);
        }
        foreground.windows.as_mut().unwrap().focused_thread_id = 0;
        assert_eq!(
            foreground.ime_submit_target(),
            Some(ImeSubmitTarget {
                process_id: 12,
                thread_id: 13,
                window_handle: 10,
            })
        );
        foreground.windows.as_mut().unwrap().foreground_window = 0;
        assert_eq!(foreground.ime_submit_target(), None);
        assert_eq!(
            SelectionInsertionTarget::default().ime_submit_target(),
            None
        );
    }

    #[test]
    fn windows_target_match_rejects_another_control_in_the_same_app() {
        let captured = windows_target(10);
        assert!(windows_selection_targets_match(captured, captured));

        let mut another_control = captured;
        another_control.focused_window += 100;
        assert!(!windows_selection_targets_match(captured, another_control));
    }

    #[test]
    fn windows_requires_a_captured_target_before_contacting_the_provider() {
        assert!(!selection_insertion_target_is_captured(
            &SelectionInsertionTarget::default()
        ));
        assert!(selection_insertion_target_is_captured(
            &SelectionInsertionTarget {
                windows: Some(windows_target(10)),
                windows_app: None,
                ..Default::default()
            }
        ));
    }

    #[test]
    fn windows_selection_reactivation_enforces_strict_control_when_native_bound() {
        assert!(windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, false, false
        ));
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, false, true
        ));
        assert!(windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, true, true
        ));
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x2002, 4242, false, false
        ));
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 9999, false, false
        ));
    }

    #[test]
    fn return_requires_exact_known_collapsed_caret() {
        assert!(super::exact_return_position(5, Some((5, 0))));
        for observed in [None, Some((4, 0)), Some((6, 0)), Some((5, 1))] {
            assert!(!super::exact_return_position(5, observed));
        }
    }

    #[test]
    fn windows_unwritable_target_flags_cover_both_password_and_readonly() {
        let mut target = SelectionInsertionTarget::default();
        assert!(!target.is_unwritable());
        target.password_target = true;
        assert!(target.is_unwritable());
        target.password_target = false;
        target.read_only_target = true;
        assert!(target.is_unwritable());
    }

    #[test]
    fn windows_tiered_target_binding_distinguishes_native_vs_clipboard_fallback() {
        let mut target = SelectionInsertionTarget {
            windows: Some(windows_target(10)),
            dictation_control: Some(vec![1, 2, 3]),
            dictation_position: Some((0, 6)),
            ..Default::default()
        };
        assert!(target.is_native_bound());
        target.captured_via_clipboard = true;
        assert!(!target.is_native_bound());
        target.captured_via_clipboard = false;
        target.dictation_position = None;
        assert!(!target.is_native_bound());
    }

    #[test]
    fn windows_paste_status_mapping_handles_inserted_paste_sent_copied_and_fallback() {
        let mut fallback_calls = 0usize;
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::PasteSent, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::PasteSent
        );
        assert_eq!(fallback_calls, 0);
        assert_eq!(
            map_selection_paste_status(crate::types::InsertStatus::Failed, || {
                fallback_calls += 1;
                Ok(openless_core::InsertOutcome::CopiedFallback)
            })
            .unwrap(),
            openless_core::InsertOutcome::CopiedFallback
        );
        assert_eq!(fallback_calls, 1);
    }

    #[test]
    fn windows_non_native_destination_rejects_control_or_focus_changes_in_same_window() {
        let captured = windows_target(10);
        assert!(non_native_destination_matches(
            captured,
            captured,
            Some(&[1, 2]),
            Some(&[1, 2]),
            Some((0, 5)),
            Some((0, 5)),
        ));

        let mut other_focus = captured;
        other_focus.focused_window += 1;
        assert!(!non_native_destination_matches(
            captured,
            other_focus,
            None,
            None,
            None,
            None,
        ));

        assert!(!non_native_destination_matches(
            captured,
            captured,
            Some(&[1, 2]),
            Some(&[1, 3]),
            None,
            None,
        ));

        assert!(!non_native_destination_matches(
            captured,
            captured,
            Some(&[1, 2]),
            None,
            None,
            None,
        ));

        assert!(!non_native_destination_matches(
            captured,
            captured,
            None,
            None,
            Some((0, 5)),
            Some((2, 5)),
        ));
    }

    #[test]
    fn windows_terminal_detection_blocks_clipboard_reprobe_and_paste() {
        let app = |name: &str| openless_core::app_style_routing::InputApp {
            id: "id".into(),
            name: name.into(),
        };
        assert!(windows_terminal_app(Some(&app("WindowsTerminal"))));
        assert!(windows_terminal_app(Some(&app("pwsh"))));
        assert!(!windows_terminal_app(Some(&app("Code"))));
        assert!(!windows_terminal_app(None));

        let terminal_target = SelectionInsertionTarget {
            windows_app: Some(app("WindowsTerminal")),
            ..Default::default()
        };
        assert!(!can_clipboard_capture_selection(&terminal_target));

        let editor_target = SelectionInsertionTarget {
            windows_app: Some(app("Code")),
            ..Default::default()
        };
        assert!(can_clipboard_capture_selection(&editor_target));
    }
}
