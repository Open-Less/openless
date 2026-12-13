//! Selection capture and clipboard restoration for the foreground Windows application.

use std::time::Duration;

use openless_tauri_shared::selection::clipboard_capture;
use openless_tauri_shared::selection::target_position;
use openless_tauri_shared::selection::direct_delivery;
#[cfg(test)]
pub(crate) use openless_tauri_shared::selection::bound_native;
use clipboard_capture::ClipboardPollOutcome;

/// Selection context read from the foreground app.
/// `text` is the complete selected range, including boundary whitespace.
/// `source_app` is a human-readable label for the foreground app (optional).
#[derive(Debug, Clone)]
pub struct SelectionContext {
    pub text: String,
    pub source_app: Option<String>,
    /// Legacy capture metadata. Full-range capture always sets this to false.
    pub omits_middle: bool,
}

/// The target that was active when Selection Polish began.  This deliberately
/// lives outside [`SelectionContext`]: QA can keep using a captured selection
/// after it moves focus to its own window, while Selection Polish must refuse
/// to paste after an asynchronous cloud request if the original target changed.
///
/// On Windows, a top-level HWND alone is not enough: clicking another editor
/// pane in the same app can retain that HWND.  We therefore retain both the
/// foreground window and the focused child control, plus their process/thread
/// identities.
///
/// macOS retains the AX control identity and native window ID. Replacement
/// validates the same control and re-reads the complete selection using native
/// APIs without borrowing the clipboard during asynchronous validation.
#[derive(Debug, Clone, Default)]
pub(crate) struct SelectionInsertionTarget {
    pub(crate) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    strict_input_target: bool,
    dictation_selection: Option<String>,
    dictation_position: std::sync::Arc<parking_lot::Mutex<Option<(u64, u64)>>>,
    pub(crate) original_clipboard: std::sync::Arc<parking_lot::Mutex<Option<u64>>>,
    dictation_control: Option<Vec<i32>>,
    windows: Option<WindowsSelectionTarget>,
    owned_at_capture: bool,
    windows_app: Option<openless_core::app_style_routing::InputApp>,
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

impl WindowsSelectionTarget {
    fn owned_by_openless(&self) -> bool {
        openless_desktop_tauri::native::owns_process(self.foreground_process_id)
            || (self.focused_process_id != self.foreground_process_id
                && openless_desktop_tauri::native::owns_process(self.focused_process_id))
    }
}

impl SelectionInsertionTarget {
    pub(crate) fn ime_submit_target(&self) -> Option<crate::windows_ime_ipc::ImeSubmitTarget> {
        use crate::windows_ime_ipc::ImeSubmitTarget;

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
        ].into_iter().find(|id| id.process_id != 0 && id.thread_id != 0 && id.window_handle != 0)
    }
}

/// Result of the final target/selection revalidation immediately before a
/// Selection Polish result could be pasted.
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

pub struct SelectionCaptureOutcome {
    pub selection: Option<SelectionContext>,
}

#[derive(Debug, Clone)]
struct PrefetchedSelectionWorkspace {
    selection: SelectionContext,
    insertion_target: SelectionInsertionTarget,
}

/// Why a selection capture failed / was skipped. Written to the user-exportable openless.log to
/// distinguish "no selection at all" vs "simulated copy did not overwrite the clipboard" vs
/// "clipboard API failure".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionCaptureMissReason {
    Ok,
    PrefetchHit,
    PrefetchMissLiveOk,
    ClipboardInitFailed,
    #[cfg(test)]
    ClipboardSentinelWriteFailed,
    CopyShortcutFailed,
    ClipboardUnchangedSentinel,
    ClipboardEmptyAfterCopy,
    ClipboardReadFailed,
    EmptyTrimmed,
    TargetChanged,
    NoCapturePath,
}

impl SelectionCaptureMissReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::PrefetchHit => "prefetch_hit",
            Self::PrefetchMissLiveOk => "prefetch_miss_live_ok",
            Self::ClipboardInitFailed => "clipboard_init_failed",
            #[cfg(test)]
            Self::ClipboardSentinelWriteFailed => "clipboard_sentinel_write_failed",
            Self::CopyShortcutFailed => "copy_shortcut_failed",
            Self::ClipboardUnchangedSentinel => "clipboard_unchanged_sentinel",
            Self::ClipboardEmptyAfterCopy => "clipboard_empty_after_copy",
            Self::ClipboardReadFailed => "clipboard_read_failed",
            Self::EmptyTrimmed => "empty_trimmed",
            Self::TargetChanged => "target_changed",
            Self::NoCapturePath => "no_capture_path",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SelectionCaptureDiag {
    pub reason: SelectionCaptureMissReason,
    pub front_app: Option<String>,
    pub used_prefetch: bool,
    pub target_captured: bool,
    pub char_count: Option<usize>,
}

impl SelectionCaptureDiag {
    pub(crate) fn summary(&self) -> String {
        format!(
            "reason={} used_prefetch={} target_captured={} chars={} front_app={}",
            self.reason.as_str(),
            self.used_prefetch,
            self.target_captured,
            self.char_count
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".into()),
            self.front_app.as_deref().unwrap_or("-")
        )
    }
}

static PREFETCHED_SELECTION_WORKSPACE: std::sync::Mutex<Option<PrefetchedSelectionWorkspace>> =
    std::sync::Mutex::new(None);

/// Snapshot the selection early, on the modifier hotkey edge, before the target app can lose its
/// selection as a side effect (e.g. an Alt menu opening).
pub(crate) fn prefetch_selection_workspace_capture() {
    let insertion_target = capture_external_selection_target();
    let (capture, reason) = capture_selection_for_target(&insertion_target);
    let mut guard = PREFETCHED_SELECTION_WORKSPACE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match capture.selection {
        Some(selection) => {
            let chars = selection.text.chars().count();
            log::info!(
                "[selection] prefetched workspace selection ({} chars) reason={} front_app={}",
                chars,
                reason.as_str(),
                selection.source_app.as_deref().unwrap_or("-")
            );
            *guard = Some(PrefetchedSelectionWorkspace {
                selection,
                insertion_target,
            });
        }
        None => {
            log::info!(
                "[selection] prefetch missed (no selection at hotkey edge) reason={} front_app={} target_captured={}",
                reason.as_str(),
                capture_selection_source_app_hint().as_deref().unwrap_or("-"),
                selection_insertion_target_is_captured(&insertion_target)
            );
            guard.take();
        }
    }
}

pub(crate) fn take_prefetched_selection_workspace(
) -> Option<(SelectionContext, SelectionInsertionTarget)> {
    PREFETCHED_SELECTION_WORKSPACE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
        .map(|prefetched| (prefetched.selection, prefetched.insertion_target))
}

/// Consume the selection prefetched at the hotkey edge first; fall back to live capture if none.
pub(crate) fn resolve_selection_workspace_capture(
) -> (Option<SelectionContext>, SelectionInsertionTarget) {
    let (selection, target, _) = resolve_selection_workspace_capture_with_diag();
    (selection, target)
}

pub(crate) fn resolve_selection_workspace_capture_with_diag() -> (
    Option<SelectionContext>,
    SelectionInsertionTarget,
    SelectionCaptureDiag,
) {
    if let Some((selection, insertion_target)) = take_prefetched_selection_workspace() {
        let char_count = selection.text.chars().count();
        let front_app = selection.source_app.clone();
        let target_captured = selection_insertion_target_is_captured(&insertion_target);
        let diag = SelectionCaptureDiag {
            reason: SelectionCaptureMissReason::PrefetchHit,
            front_app,
            used_prefetch: true,
            target_captured,
            char_count: Some(char_count),
        };
        log::info!("[selection] resolve used prefetch {}", diag.summary());
        return (Some(selection), insertion_target, diag);
    }
    let insertion_target = capture_external_selection_target();
    let (capture, reason) = capture_selection_for_target(&insertion_target);
    let target_captured = selection_insertion_target_is_captured(&insertion_target);
    let (front_app, char_count) = match &capture.selection {
        Some(selection) => (
            selection.source_app.clone(),
            Some(selection.text.chars().count()),
        ),
        None => (capture_selection_source_app_hint(), None),
    };
    let reason = if capture.selection.is_some() && reason == SelectionCaptureMissReason::Ok {
        SelectionCaptureMissReason::PrefetchMissLiveOk
    } else {
        reason
    };
    let diag = SelectionCaptureDiag {
        reason,
        front_app,
        used_prefetch: false,
        target_captured,
        char_count,
    };
    log::info!("[selection] resolve live capture {}", diag.summary());
    (capture.selection, insertion_target, diag)
}

fn capture_selection_source_app_hint() -> Option<String> {
    current_front_app()
}

fn capture_selection_for_target(
    target: &SelectionInsertionTarget,
) -> (SelectionCaptureOutcome, SelectionCaptureMissReason) {
    let position = *target.dictation_position.lock();
    let still_current = || {
        native_input_target_is_current(target)
            && position.is_none_or(|position| {
                crate::host_document::focused_input_position() == Some(position)
            })
            && native_input_target_is_current(target)
    };
    if !still_current() {
        return (SelectionCaptureOutcome { selection: None }, SelectionCaptureMissReason::TargetChanged);
    }
    // A replacement capture must not issue Copy before Core has durably saved
    // the original. Unsupported native selection readers fail without touching
    // the user's clipboard; legacy QA capture keeps its own compatibility path.
    let text = crate::host_document::read_selection_full();
    if !still_current() {
        return (SelectionCaptureOutcome { selection: None }, SelectionCaptureMissReason::TargetChanged);
    }
    let selection = text.map(|text| SelectionContext {
        text,
        source_app: front_app_for_target(target),
        omits_middle: false,
    });
    let reason = if selection.is_some() {
        SelectionCaptureMissReason::Ok
    } else {
        SelectionCaptureMissReason::NoCapturePath
    };
    (SelectionCaptureOutcome { selection }, reason)
}

/// Snapshot the insertion target before starting an asynchronous Selection
/// Polish request.  Windows is intentionally fail-closed when this cannot
/// identify a concrete foreground target; macOS records the frontmost app so
/// it can prove (by app + selection-text fingerprint) that the target did not
/// change before inserting.
pub(crate) fn capture_selection_insertion_target() -> SelectionInsertionTarget {
    capture_input_target(false)
}

/// External selection capture must not read the app's own focused input.
/// Ordinary dictation still keeps the active HWND for direct in-app input.
pub(crate) fn capture_external_selection_target() -> SelectionInsertionTarget {
    capture_input_target(true)
}

fn capture_input_target(external_only: bool) -> SelectionInsertionTarget {
    {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        let foreground = unsafe { GetForegroundWindow() };
        let windows = capture_windows_selection_target_for_window(foreground);
        let owned_at_capture = windows.as_ref().is_some_and(WindowsSelectionTarget::owned_by_openless);
        if external_only && (owned_at_capture || windows.is_none()) {
            return SelectionInsertionTarget::default();
        }
        let windows_app = if owned_at_capture {
            None
        } else {
            windows.map_or_else(
                || windows_app_for_window(foreground),
                |target| crate::activity_app_icons::app_for_pid(target.focused_process_id),
            )
        };
        return SelectionInsertionTarget {
            windows,
            owned_at_capture,
            windows_app,
            dictation_control: crate::host_document::focused_input_identity(),
            dictation_position: std::sync::Arc::new(parking_lot::Mutex::new(crate::host_document::focused_input_position())),
            ..Default::default()
        };
    }

}

pub(crate) fn capture_dictation_insertion_target() -> SelectionInsertionTarget {
    let mut target = capture_selection_insertion_target();
    target.strict_input_target = true;
    {
        *target.dictation_position.lock() = crate::host_document::focused_input_position();
        if target
            .dictation_position
            .lock()
            .is_some_and(|(_, length)| length > 0)
        {
            {
                target.dictation_selection = crate::host_document::read_selection_full();
            }
        }
        let mut last = LAST_DICTATION_TARGET.lock();
        if let Some(previous) = last.as_ref() {
            if selection_insertion_target_is_current(previous)
                && same_native_target(previous, &target)
            {
                target.dictation_position = std::sync::Arc::clone(&previous.dictation_position);
            }
        }
        *last = Some(target.clone());
    }
    target
}

fn same_native_target(left: &SelectionInsertionTarget, right: &SelectionInsertionTarget) -> bool {
    {
        left.windows == right.windows
            && left.dictation_control.is_some()
            && left.dictation_control == right.dictation_control
    }
}

// Share only a still-current native anchor. Starting a recording is not a focus change.
static LAST_DICTATION_TARGET: parking_lot::Mutex<Option<SelectionInsertionTarget>> =
    parking_lot::Mutex::new(None);

pub(crate) fn dictation_target_requires_position(target: &SelectionInsertionTarget) -> bool {
    target.strict_input_target
}

/// Advance shared pending anchors only after confirmed delivery at the expected new caret.
pub(crate) fn confirm_target_delivery(target: &SelectionInsertionTarget, text: &str) -> bool {
    if target.strict_input_target {
        if !native_input_target_is_current(target) {
            return false;
        }
        let mut position = target.dictation_position.lock();
        if let Some(advanced) = target_position::advanced(
            *position,
            text.encode_utf16().count() as u64,
            crate::host_document::focused_input_position(),
        ) {
            *position = Some(advanced);
            return true;
        }
        return false;
    }
    true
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
    // A user copy after processing began owns the clipboard, even if its text is identical.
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

use openless_tauri_shared::selection::recovery_notice;
pub(crate) use recovery_notice::{capacity_failure_message, no_selection_message, original_recovery_message, uncertain_write_message};

/// Native handoff, followed on macOS by at most one paste into the still-bound
/// original selection. No clipboard changes follow a confirmed replacement.
pub(crate) fn insert_selection_result(
    target: &SelectionInsertionTarget,
    source_text: &str,
    text: &str,
) -> Result<openless_core::InsertOutcome, openless_core::BackendError> {
    direct_delivery::deliver(
        || {
            // Serialize native delivery with other insertions, without borrowing
            // or rewriting the clipboard. Drop the gate before fallback copies.
            let _delivery = crate::insertion::clipboard_delivery::lock();
            direct_delivery::native_result(crate::host_document::replace_selection_direct(
                source_text,
                text,
                || selection_insertion_target_is_current(target),
                target,
            ))
        },
        |error| {
            direct_delivery::fallback_result(error, selection_result_fallback(target, text))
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

/// Metadata from the frozen destination. No native reads, titles, document text
/// or native handles escape through this interface.
pub(crate) fn target_identity(
    target: &SelectionInsertionTarget,
) -> Option<openless_core::host_document::target::HostTargetIdentity> {
    use openless_core::host_document::target::{
        HostSelectionRange, HostTargetIdentity, HostTextUnit,
    };
    {
        let captured = target.windows.as_ref()?;
        if target.owned_at_capture || captured.owned_by_openless() {
            return None;
        }
        Some(HostTargetIdentity {
            process_id: captured.focused_process_id,
            window_token: opaque_target_token("window", captured.foreground_window),
            control_token: opaque_target_token("control", target.dictation_control.as_ref()?),
            selection: target.dictation_position.lock().map(|(start, length)| HostSelectionRange {
                start, length, unit: HostTextUnit::Native,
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
        let Some(captured) = *target.dictation_position.lock() else {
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

/// Whether the target snapshot is sufficient to start a Selection Polish
/// request.  On Windows, do not send selected text to the provider if we cannot
/// later prove where it is safe to replace it.  On macOS the frontmost-app
/// snapshot is always available (there is always a frontmost app), so this
/// passes once we have it.
///
/// 移动端不提供选区润色；只有 macOS / Windows 具有对应的前台校验。
pub(crate) fn selection_insertion_target_is_captured(target: &SelectionInsertionTarget) -> bool {
    {
        target.windows.is_some()
    }

}

/// Check that the foreground/focused target fingerprint has not changed since capture.
/// Windows callers use this as a document-read fence, before and after synchronous UIA calls.
pub(crate) fn selection_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    if !target_position::unchanged(
            *target.dictation_position.lock(),
            crate::host_document::focused_input_position(),
        )
    {
        return false;
    }
    if target.strict_input_target
        && target
            .dictation_position
            .lock()
            .is_some_and(|(_, length)| length > 0)
    {
        let current_selection = crate::host_document::read_selection_full();
        if target.dictation_selection.is_none() || target.dictation_selection != current_selection {
            return false;
        }
    }
    native_input_target_is_current(target)
}

/// A successful SetValue may change the selection/caret. Its receipt must only
/// fence cancellation and the original process/window/control, not the old range.
pub(crate) fn selection_write_identity_is_current(target: &SelectionInsertionTarget) -> bool {
    native_input_target_is_current(target)
}

/// Read-only identity for a nonactivating picker. Unlike insertion validation,
/// this never compares selection text or clipboard contents.
pub(crate) fn capture_capsule_menu_input_target() -> Option<SelectionInsertionTarget> {
    let mut target = capture_selection_insertion_target();
    target.strict_input_target = true;
    native_input_target_is_current(&target).then_some(target)
}

pub(crate) fn selection_insertion_target_is_cancelled(target: &SelectionInsertionTarget) -> bool {
    target.cancelled.load(std::sync::atomic::Ordering::Acquire)
}

/// Target guard for ordered material dictation delivery after the user may have
/// switched tabs/pages within the same top-level window (e.g. taking a screenshot
/// in another browser tab and returning to the original tab). Still fences explicit
/// cancellation and app or top-level window switches (including switching to a
/// different window of the same PID) without rejecting recreated webview AX
/// elements or shifted caret offsets within the original window.
pub(crate) fn material_insertion_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if selection_insertion_target_is_cancelled(target) {
        return false;
    }
    {
        return target.windows.is_some_and(|captured| {
            capture_windows_selection_target()
                .is_some_and(|current| current.foreground_window == captured.foreground_window)
        });
    }
}

pub(crate) fn capsule_menu_input_target_is_current(target: &SelectionInsertionTarget) -> bool {
    native_input_target_is_current(target)
}

fn native_input_target_is_current(target: &SelectionInsertionTarget) -> bool {
    if target.cancelled.load(std::sync::atomic::Ordering::Acquire) { return false; }
    {
        let Some(captured) = target.windows else {
            return false;
        };
        return capture_windows_selection_target().as_ref() == Some(&captured)
            && target_position::same_control(
                target.dictation_control.as_deref(),
                crate::host_document::focused_input_identity().as_deref(),
            );
    }

}

/// Revalidate the target and the selected text immediately before insertion.
///
/// Native text and position reads never borrow the clipboard. This can run inside the
/// delivery gate immediately before paste, after an earlier caller-side validation.
pub(crate) fn validate_selection_insertion_target(
    target: &SelectionInsertionTarget,
    expected_selection: &str,
) -> SelectionInsertionTargetValidation {
    if !selection_insertion_target_is_current(target) {
        return SelectionInsertionTargetValidation::TargetChanged;
    }
    {
        let Some(captured) = target.windows else {
            return SelectionInsertionTargetValidation::TargetUnavailable;
        };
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
        return SelectionInsertionTargetValidation::Valid;
    }

}

/// Returns whether the original top-level Windows window and process remain in the foreground,
/// even if a transient child focus HWND (e.g. WebView2/Electron) shifted during a long recording.
pub(crate) fn windows_foreground_window_matches(target: &SelectionInsertionTarget) -> bool {
    let Some(captured) = target.windows else {
        return false;
    };
    capture_windows_selection_target().is_some_and(|current| {
        current.foreground_window == captured.foreground_window
            && current.foreground_process_id == captured.foreground_process_id
    })
}

/// Return focus to the original selection target after the preview is confirmed. The preview
/// window allows editing, so at confirm time it is necessarily no longer the original app's
/// foreground window; restore the original target first, then run the strict selection validation
/// above, avoiding a blind paste.
pub(crate) fn reactivate_selection_insertion_target(target: &SelectionInsertionTarget) -> bool {
    reactivate_insertion_target(target, true)
}

/// Ordinary dictation retains stable app-level macOS activation; selection replacement
/// continues to require its captured control before the full source/range validation.
pub(crate) fn reactivate_dictation_insertion_target(target: &SelectionInsertionTarget) -> bool {
    reactivate_insertion_target(target, false)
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
            BringWindowToTop, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow,
            SW_RESTORE,
        };

        let Some(captured) = target.windows else {
            return false;
        };
        // Ordinary dictation (strict_control = false) in WebView2 / Electron / Chromium apps
        // (e.g. Magpie, VS Code) keeps the same top-level HWND while child focus HWNDs shift
        // across renderer sub-windows. When the original window is already foreground, return
        // immediately without calling SetForegroundWindow or sleeping 80ms.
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
        if target.owned_at_capture || captured.owned_by_openless() {
            return false;
        }
        unsafe {
            let foreground = HWND(captured.foreground_window as *mut _);
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(foreground, Some(&mut pid));
            if pid != captured.foreground_process_id || thread != captured.foreground_thread_id {
                return false;
            }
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
        // Windows' focus-stealing rules may reject SetForegroundWindow. Recovery counts only if
        // the exact same window/control fingerprint is re-captured; do not blindly paste into the
        // current app just because the activation call returned.
        return capture_windows_selection_target().as_ref() == Some(&captured);
    }

}

/// Q&A accepts only an explicit native selection. Copy shortcuts can copy an
/// entire editor line with no selection, so they are not evidence for this path.
pub(crate) fn capture_explicit_qa_selection() -> (Option<SelectionContext>, SelectionInsertionTarget)
{
    let target = capture_external_selection_target();
    let Some(captured) = target.windows else {
        return (None, target);
    };
    let text = crate::host_document::read_qa_selection();
    if capture_windows_selection_target() != Some(captured) || captured.owned_by_openless() {
        return (None, SelectionInsertionTarget::default());
    }
    let selection = text.filter(|text| !text.trim().is_empty()).map(|text| {
        let (text, omits_middle) = stored_selection_text(&text);
        SelectionContext {
            text,
            omits_middle,
            source_app: front_app_for_target(&target),
        }
    });
    (selection, target)
}

/// 捕获当前前台应用的选区；失败统一视为无选区。
pub fn capture_selection_with_status() -> SelectionCaptureOutcome {
    capture_selection_with_status_diag().0
}

fn capture_selection_with_status_diag() -> (SelectionCaptureOutcome, SelectionCaptureMissReason) {
    if capture_windows_selection_target().is_some_and(|target| target.owned_by_openless()) {
        return (SelectionCaptureOutcome { selection: None }, SelectionCaptureMissReason::TargetChanged);
    }
    let source_app = current_front_app();

    if let Some(text) = crate::host_document::read_selection_full() {
        return (
            SelectionCaptureOutcome {
                selection: Some(SelectionContext { text, source_app, omits_middle: false }),
            },
            SelectionCaptureMissReason::Ok,
        );
    }

    // 1. macOS AX direct read

    // 2. Simulated-copy fallback (macOS / Windows)
    {
        match simulate_copy_and_read_diag() {
            Ok(text) => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    log::info!(
                        "[selection] simulate-copy fallback OK ({} chars){}",
                        trimmed.chars().count(),
                        source_app
                            .as_deref()
                            .map(|a| format!(" front_app={a}"))
                            .unwrap_or_default()
                    );
                    let (text, omits_middle) = stored_selection_text(&text);
                    return (
                        SelectionCaptureOutcome {
                            selection: Some(SelectionContext {
                                text,
                                source_app,
                                omits_middle,
                            }),
                        },
                        SelectionCaptureMissReason::Ok,
                    );
                }
                log::info!(
                    "[selection] simulate-copy returned whitespace-only{}",
                    source_app
                        .as_deref()
                        .map(|a| format!(" front_app={a}"))
                        .unwrap_or_default()
                );
                return (
                    SelectionCaptureOutcome { selection: None },
                    SelectionCaptureMissReason::EmptyTrimmed,
                );
            }
            Err(reason) => {
                log::info!(
                    "[selection] simulate-copy miss reason={}{}",
                    reason.as_str(),
                    source_app
                        .as_deref()
                        .map(|a| format!(" front_app={a}"))
                        .unwrap_or_default()
                );
                return (SelectionCaptureOutcome { selection: None }, reason);
            }
        }
    }

}

/// Preserve the explicit selection exactly; validation compares the same bytes.
fn stored_selection_text(text: &str) -> (String, bool) {
    (text.to_string(), false)
}

fn simulate_copy_and_read_diag() -> Result<String, SelectionCaptureMissReason> {
    {
        windows_simulate_copy_and_read_diag()
    }
}

/// Windows: detect the simulated Ctrl+C by watching the clipboard sequence number instead of
/// writing a sentinel first. The sentinel used to land in Windows Clipboard History (Win+V) as
/// `__openless_qa_sentinel_*__` entries on every capture (issues #1331 / #1335), and writing it
/// woke the history listener mid-capture. Watching the sequence number removes that extra write
/// and keeps these internal markers out of the user's clipboard history.
fn windows_simulate_copy_and_read_diag() -> Result<String, SelectionCaptureMissReason> {
    let _own_write = crate::dictation_references::self_write();
    let Some(_delivery) = crate::insertion::clipboard_delivery::try_lock() else {
        return Err(SelectionCaptureMissReason::ClipboardReadFailed);
    };
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(c) => WindowsArboardClipboard(c),
        Err(e) => {
            log::warn!("[selection] clipboard init failed: {e}");
            return Err(SelectionCaptureMissReason::ClipboardInitFailed);
        }
    };
    let (post_ok, outcome) =
        clipboard_capture::capture_with_restore(&mut clipboard).map_err(|e| {
            log::warn!("[selection] clipboard backup failed; skipping simulated copy: {e}");
            SelectionCaptureMissReason::ClipboardReadFailed
        })?;

    if !post_ok {
        return Err(SelectionCaptureMissReason::CopyShortcutFailed);
    }
    match outcome {
        // The sequence never moved → Ctrl+C did not take effect or the target has no selection.
        ClipboardPollOutcome::Unchanged => {
            Err(SelectionCaptureMissReason::ClipboardUnchangedSentinel)
        }
        ClipboardPollOutcome::Unreadable => Err(SelectionCaptureMissReason::ClipboardReadFailed),
        ClipboardPollOutcome::Captured(text) if text.is_empty() => {
            Err(SelectionCaptureMissReason::ClipboardEmptyAfterCopy)
        }
        ClipboardPollOutcome::Captured(text) => Ok(text),
    }
}

struct WindowsArboardClipboard(arboard::Clipboard);

impl clipboard_capture::ClipboardCapture for WindowsArboardClipboard {
    type Error = arboard::Error;

    fn backup_text(&mut self) -> Result<Option<String>, Self::Error> {
        match self.0.get_text() {
            Ok(text) => Ok(Some(text)),
            // Only a missing text format may be treated as an absent text backup. Contention
            // and other access failures must stop capture before Ctrl+C overwrites the user data.
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn copy_selection(&mut self) -> (bool, ClipboardPollOutcome, u64) {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

        let baseline_sequence = unsafe { GetClipboardSequenceNumber() };
        let mut post_ok = post_copy_shortcut();
        log::info!("[selection] post_copy: post_ok={post_ok}");
        if !post_ok {
            log::warn!("[selection] post_copy_shortcut failed");
        }
        let (outcome, sequence) =
            windows_poll_clipboard_after_copy(&mut self.0, baseline_sequence, &mut post_ok);
        (post_ok, outcome, sequence)
    }

    fn sequence(&self) -> u64 {
        unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() as u64 }
    }

    fn restore_text(&mut self, text: &str) {
        let expected = clipboard_capture::ClipboardCapture::sequence(self);
        clipboard_capture::ClipboardCapture::restore_text_if_current(self, text, expected);
    }
    fn restore_text_if_current(&mut self, text: &str, expected: u64) -> bool {
        let own_write = crate::dictation_references::self_write();
        match crate::insertion::owned_clipboard::write_text(text, Some(expected)) {
            Ok(receipt) => { own_write.commit_revision(Some(receipt.revision)); true }
            Err(error) => {
                log::warn!("[selection] clipboard restore failed: {error}");
                if crate::insertion::clipboard_sequence() == Some(expected) { crate::dictation_references::discard_capture_revision(expected); }
                false
            }
        }
    }
}

#[cfg(test)]
fn classify_simulated_copy_result(
    post_ok: bool,
    captured: Option<String>,
    sentinel: &str,
) -> Result<String, SelectionCaptureMissReason> {
    if !post_ok {
        return Err(SelectionCaptureMissReason::CopyShortcutFailed);
    }
    let captured = captured.ok_or(SelectionCaptureMissReason::ClipboardReadFailed)?;
    if captured == sentinel {
        return Err(SelectionCaptureMissReason::ClipboardUnchangedSentinel);
    }
    if captured.is_empty() {
        return Err(SelectionCaptureMissReason::ClipboardEmptyAfterCopy);
    }
    Ok(captured)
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
        GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO,
    };

    unsafe {
        if foreground.0.is_null() {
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
        if focused_process_id == 0 || focused_thread_id == 0 {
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

fn post_copy_shortcut() -> bool {
    windows_paste::send_ctrl_c().is_ok()
}

// ─────────────────────────── macOS AX read ───────────────────────────

// ─────────────────────────── macOS Cmd+C post ───────────────────────────

// ─────────────────────────── Windows Ctrl+C send ───────────────────────────

/// Poll the clipboard sequence number (not its text) until the target app's Ctrl+C lands.
/// Watching the sequence avoids writing a sentinel — the old sentinel showed up in Windows
/// Clipboard History as `__openless_qa_sentinel_*__` entries (#1331 / #1335). One Ctrl+C resend
/// mid-window covers the case where the first chord hit a still-busy clipboard.
fn windows_poll_clipboard_after_copy(
    clipboard: &mut arboard::Clipboard,
    baseline_sequence: u32,
    post_ok: &mut bool,
) -> (ClipboardPollOutcome, u64) {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

    const MAX_MS: u64 = 450;
    const STEP_MS: u64 = 25;
    let start = std::time::Instant::now();
    let mut attempts = 0u32;
    let mut resent_ctrl_c = false;
    let mut changed = false;
    let mut last_sequence;

    loop {
        attempts += 1;
        last_sequence = unsafe { GetClipboardSequenceNumber() };
        if last_sequence != baseline_sequence {
            changed = true;
            // The clipboard may be transiently held by another process (Clipboard History,
            // cloud clipboard). Keep polling until the deadline instead of failing immediately.
            if let Ok(text) = clipboard.get_text() {
                log::info!(
                    "[selection] clipboard_poll: waited_ms={} attempts={} resent={} changed=true",
                    start.elapsed().as_millis() as u64,
                    attempts,
                    resent_ctrl_c
                );
                if unsafe { GetClipboardSequenceNumber() } == last_sequence {
                    return (ClipboardPollOutcome::Captured(text), last_sequence as u64);
                }
            }
        }

        if start.elapsed().as_millis() as u64 >= MAX_MS {
            break;
        }
        // Halfway through: if nothing landed yet, resend Ctrl+C once.
        if !resent_ctrl_c && start.elapsed().as_millis() as u64 >= 150 {
            if post_copy_shortcut() {
                *post_ok = true;
                resent_ctrl_c = true;
                log::info!("[selection] clipboard_poll: resent Ctrl+C after sequence miss");
            }
        }
        std::thread::sleep(Duration::from_millis(STEP_MS));
    }

    log::info!(
        "[selection] clipboard_poll: waited_ms={} attempts={} resent={} changed={}",
        start.elapsed().as_millis() as u64,
        attempts,
        resent_ctrl_c,
        changed
    );
    if changed {
        (ClipboardPollOutcome::Unreadable, last_sequence as u64)
    } else {
        (ClipboardPollOutcome::Unchanged, last_sequence as u64)
    }
}

mod windows_paste {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VIRTUAL_KEY, VK_C, VK_CONTROL,
    };

    pub fn send_ctrl_c() -> Result<(), String> {
        let mut inputs = [
            keyboard_event(VK_CONTROL, false),
            keyboard_event(VK_C, false),
            keyboard_event(VK_C, true),
            keyboard_event(VK_CONTROL, true),
        ];

        let sent = unsafe { SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32) };
        if (sent as usize) != inputs.len() {
            return Err(format!("SendInput sent {sent}/{}", inputs.len()));
        }
        Ok(())
    }

    fn keyboard_event(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

// ─────────────────────────── front-app label ───────────────────────────

pub(crate) fn front_app_for_target(target: &SelectionInsertionTarget) -> Option<String> {
    if target.owned_at_capture || target.windows.as_ref().is_some_and(WindowsSelectionTarget::owned_by_openless) {
        return None;
    }
    target.windows_app.as_ref().map(|app| app.name.clone())
}

/// Identity comes from the same native target as the insertion adapter.
pub(crate) fn input_app_for_target(target: &SelectionInsertionTarget) -> Option<openless_core::app_style_routing::InputApp> {
    {
        let captured = target.windows?;
        if target.owned_at_capture || captured.owned_by_openless() {
            return None;
        }
        target.windows_app.clone()
    }
}

pub(crate) fn ime_target_for_selection(
    target: &SelectionInsertionTarget,
) -> Option<crate::windows_ime_ipc::ImeSubmitTarget> {
    let captured = target.windows?;
    Some(crate::windows_ime_ipc::ImeSubmitTarget {
        process_id: captured.focused_process_id,
        thread_id: captured.focused_thread_id,
        window_handle: captured.focused_window,
    })
}

fn windows_app_for_window(hwnd: windows::Win32::Foundation::HWND) -> Option<openless_core::app_style_routing::InputApp> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if openless_desktop_tauri::native::owns_process(pid) {
        return None;
    }
    crate::activity_app_icons::app_for_pid(pid)
}

pub(crate) fn current_front_app_parts() -> (Option<String>, Option<String>) {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    (windows_app_for_window(unsafe { GetForegroundWindow() }).map(|app| app.name), None)
}

/// The foreground app's display string, like `"Safari (com.apple.Safari)"` (the executable name on
/// Windows). For display / prompt use only; for decisions use [`current_front_app_parts`].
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
    fn captures_preserve_whitespace_and_the_middle_at_any_length() {
        for length in [32, 4001, 16001, 48000] {
            let live = format!(
                " \n{} UNIQUE_MIDDLE_选区 {}\n\t",
                "字".repeat(length / 2),
                "尾".repeat(length / 2)
            );
            let (stored, omits_middle) = stored_selection_text(&live);
            assert!(!omits_middle);
            assert_eq!(stored, live);
            assert!(selection_text_matches(&stored, Some(&live)));
            assert!(!selection_text_matches(&stored, Some(live.trim())));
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
    fn simulated_copy_result_classifies_failures_and_multibyte_text() {
        let sentinel = "__openless_test_sentinel__";
        for (post_ok, captured, expected) in [
            (
                false,
                Some("stale clipboard".to_string()),
                Err(SelectionCaptureMissReason::CopyShortcutFailed),
            ),
            (
                true,
                None,
                Err(SelectionCaptureMissReason::ClipboardReadFailed),
            ),
            (
                true,
                Some(sentinel.to_string()),
                Err(SelectionCaptureMissReason::ClipboardUnchangedSentinel),
            ),
            (
                true,
                Some(String::new()),
                Err(SelectionCaptureMissReason::ClipboardEmptyAfterCopy),
            ),
            (
                true,
                Some("selected".to_string()),
                Ok("selected".to_string()),
            ),
            (
                true,
                Some("中文选区".to_string()),
                Ok("中文选区".to_string()),
            ),
        ] {
            assert_eq!(
                classify_simulated_copy_result(post_ok, captured, sentinel),
                expected
            );
        }
        assert_eq!(
            SelectionCaptureMissReason::ClipboardSentinelWriteFailed.as_str(),
            "clipboard_sentinel_write_failed"
        );
    }

    #[test]
    fn capture_diag_summary_contains_metadata_only() {
        let selected_text = "不得写入日志的中文选区";
        let summary = SelectionCaptureDiag {
            reason: SelectionCaptureMissReason::PrefetchHit,
            front_app: Some("Editor".to_string()),
            used_prefetch: true,
            target_captured: true,
            char_count: Some(selected_text.chars().count()),
        }
        .summary();

        assert_eq!(
            summary,
            "reason=prefetch_hit used_prefetch=true target_captured=true chars=11 front_app=Editor"
        );
        assert!(!summary.contains(selected_text));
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
        use crate::windows_ime_ipc::{ImeSubmitRequest, ImeSubmitTarget};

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
            "session".into(), "spoken".into(), captured.ime_submit_target(), 1,
        );
        // Another child takes focus immediately after reactivation on each attempt.
        for sibling in [21, 22] {
            foreground.windows.as_mut().unwrap().focused_window = sibling;
            let attempt = request.clone();
            assert_eq!(attempt.op, crate::windows_ime_protocol::ImeSubmitOp::Commit);
            assert_eq!(attempt.target, Some(child));
            assert_ne!(attempt.target, foreground.ime_submit_target());
            assert!(!attempt.allow_same_process_fallback);
        }
        foreground.windows.as_mut().unwrap().focused_thread_id = 0;
        assert_eq!(foreground.ime_submit_target(), Some(ImeSubmitTarget {
            process_id: 12, thread_id: 13, window_handle: 10,
        }));
        foreground.windows.as_mut().unwrap().foreground_window = 0;
        assert_eq!(foreground.ime_submit_target(), None);
        assert_eq!(SelectionInsertionTarget::default().ime_submit_target(), None);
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
    fn windows_reactivation_allows_same_top_level_window_for_dictation_only() {
        // Ordinary dictation (strict_control = false) accepts child HWND focus shifts within
        // the same top-level window (e.g. WebView2 / Electron apps like Magpie).
        assert!(windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, false, false
        ));
        // Selection replacement (strict_control = true) still requires an exact fingerprint.
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, false, true
        ));
        assert!(windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 4242, true, true
        ));
        // Different top-level window or PID is rejected in both modes.
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x2002, 4242, false, false
        ));
        assert!(!windows_target_matches_for_reactivation(
            0x1001, 4242, 0x1001, 9999, false, false
        ));
    }
}
