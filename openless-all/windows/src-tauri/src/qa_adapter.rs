//! Windows QA runtime adapter binding to `openless_desktop_tauri::qa_adapter`.

use openless_desktop_tauri::qa_adapter::{QaPlatformBridge, QaSelectionCapture};

use crate::selection::SelectionInsertionTarget;

#[derive(Default)]
pub(crate) struct WindowsQaBridge;

impl QaPlatformBridge<SelectionInsertionTarget> for WindowsQaBridge {
    fn capture_external_focus_target(&self) -> Option<usize> {
        crate::coordinator::capture_external_focus_target()
    }

    fn capture_focus_target(&self) -> Option<usize> {
        crate::coordinator::capture_focus_target()
    }

    fn capture_frontmost_app(&self) -> Option<String> {
        crate::coordinator::capture_frontmost_app()
    }

    fn restore_focus_target_if_possible(&self, target: Option<usize>) {
        let _ = crate::coordinator::restore_focus_target_if_possible(target);
    }

    fn capture_explicit_qa_selection(&self) -> QaSelectionCapture<SelectionInsertionTarget> {
        let (selection, target) = crate::selection::capture_explicit_qa_selection();
        QaSelectionCapture {
            selection_text: selection.as_ref().map(|s| s.text.clone()),
            source_app: selection.and_then(|s| s.source_app),
            target,
        }
    }
}

pub(crate) type SelectionVoiceTargetBinder =
    openless_desktop_tauri::qa_adapter::SelectionVoiceTargetBinder<SelectionInsertionTarget>;
pub(crate) type TauriQaHostContext = openless_desktop_tauri::qa_adapter::TauriQaHostContext<
    SelectionInsertionTarget,
    WindowsQaBridge,
>;
pub(crate) type TauriQaRuntimeAdapter = openless_desktop_tauri::qa_adapter::TauriQaRuntimeAdapter<
    SelectionInsertionTarget,
    WindowsQaBridge,
>;
