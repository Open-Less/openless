const SELECTION_MAX_CHARS: usize = 4000;
const SELECTION_TRUNCATE_HEAD: usize = 2000;
const SELECTION_TRUNCATE_TAIL: usize = 2000;
const SELECTION_TRUNCATED_MARKER: &str = "\n[…truncated…]\n";

#[derive(Debug, Clone)]
pub struct SelectionContext {
    pub text: String,
    pub source_app: Option<String>,
    pub omits_middle: bool,
}

pub struct SelectionCaptureOutcome {
    pub selection: Option<SelectionContext>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SelectionInsertionTarget;

pub(crate) fn front_app_for_target(_target: &SelectionInsertionTarget) -> Option<String> {
    None
}

pub(crate) fn capture_selection_insertion_target() -> SelectionInsertionTarget {
    SelectionInsertionTarget
}

pub(crate) fn reactivate_selection_insertion_target(_target: &SelectionInsertionTarget) -> bool {
    true
}

pub(crate) fn reactivate_dictation_insertion_target(_target: &SelectionInsertionTarget) -> bool {
    true
}

pub(crate) fn resolve_selection_workspace_capture(
) -> (Option<SelectionContext>, SelectionInsertionTarget) {
    (capture_selection(), SelectionInsertionTarget)
}

pub(crate) fn capture_explicit_qa_selection() -> (Option<SelectionContext>, SelectionInsertionTarget) {
    (capture_selection(), SelectionInsertionTarget)
}

pub(crate) fn selection_insertion_target_is_captured(_target: &SelectionInsertionTarget) -> bool {
    false
}

pub(crate) fn selection_insertion_target_is_cancelled(_target: &SelectionInsertionTarget) -> bool {
    false
}

pub fn capture_selection_with_status() -> SelectionCaptureOutcome {
    SelectionCaptureOutcome {
        selection: capture_selection(),
    }
}

#[cfg(target_os = "android")]
pub fn capture_selection() -> Option<SelectionContext> {
    let text = match crate::android::jni::android::with_android_env(|env, context| {
        crate::android::jni::android::accessibility_selected_text(env, context)
    }) {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(error) => {
            log::warn!("[selection] Android accessibility selection read failed: {error}");
            return None;
        }
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    log::info!(
        "[selection] Android accessibility read OK ({} chars)",
        trimmed.chars().count()
    );
    let omits_middle = trimmed.chars().count() > SELECTION_MAX_CHARS;
    Some(SelectionContext {
        text: truncate_selection(trimmed),
        source_app: Some("Android accessibility".to_string()),
        omits_middle,
    })
}

#[cfg(not(target_os = "android"))]
pub fn capture_selection() -> Option<SelectionContext> {
    None
}

pub(crate) fn current_front_app_parts() -> (Option<String>, Option<String>) {
    (None, None)
}

pub(crate) fn is_truncated_selection_stand_in(text: &str) -> bool {
    let marker_len = SELECTION_TRUNCATED_MARKER.chars().count();
    text.contains(SELECTION_TRUNCATED_MARKER)
        && text.chars().count() == SELECTION_TRUNCATE_HEAD + marker_len + SELECTION_TRUNCATE_TAIL
}

fn truncate_selection(text: &str) -> String {
    let total: usize = text.chars().count();
    if total <= SELECTION_MAX_CHARS {
        return text.to_string();
    }
    let head: String = text.chars().take(SELECTION_TRUNCATE_HEAD).collect();
    let tail_start = total.saturating_sub(SELECTION_TRUNCATE_TAIL);
    let tail: String = text.chars().skip(tail_start).collect();
    format!("{head}{SELECTION_TRUNCATED_MARKER}{tail}")
}
