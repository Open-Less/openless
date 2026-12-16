//! Host app document cursor-context reading and manual-edit observation.

#[allow(unused_imports)]
pub use openless_core::host_document::{
    edit_is_within_typed_text, is_vocab_worthy, learned_rule, minimal_edit, plan_window,
    utf16_offset_to_char_offset, window_around_cursor, DocumentWindow, EditPair, LearnedRule,
    WindowSpan,
};

use serde::Serialize;

/// Default cursor-context budget in characters sent to the LLM.
pub const DEFAULT_BUDGET_CHARS: usize = 600;

/// Hard upper bound in characters for all cursor-context reads.
pub const MAX_BUDGET_CHARS: usize = 4_000;

/// The original control and its complete text, captured before the edit panel takes focus.
#[derive(Debug, Clone)]
pub(crate) struct NativeVoiceEditTarget {
    insertion_target: crate::selection::SelectionInsertionTarget,
}

pub(crate) fn capture_voice_edit_target() -> Result<
    (
        String,
        Option<openless_core::TextSelection>,
        NativeVoiceEditTarget,
    ),
    String,
> {
    {
        Err("voiceEditTargetUnavailable".into())
    }
}

/// Replaces the live selection via the native control API (fails closed if unsupported).
pub(crate) fn replace_selection_direct(
    original: &str,
    replacement: &str,
    still_current: impl Fn() -> bool,
    target: &crate::selection::SelectionInsertionTarget,
) -> Result<(), String> {
    {
        let _ = (original, replacement, still_current, target);
        Err("selectionPolishTargetUnavailable".into())
    }
}

/// Revalidates the captured control, text, and selection, then applies the edit.
pub(crate) fn apply_voice_edit_target(
    target: &NativeVoiceEditTarget,
    text: &str,
    insert: impl FnOnce(&str, &mut dyn FnMut() -> bool) -> Result<(), String>,
) -> Result<(), String> {
    {
        let _ = (target, text, insert);
        Err("voiceEditTargetUnavailable".into())
    }
}

/// Restores the modified selection on native write failure.
#[cfg(test)]
fn write_with_selection_recovery(
    write: impl FnOnce() -> Result<(), String>,
    recover: impl FnOnce(),
) -> Result<(), String> {
    let result = write();
    if result.is_err() {
        recover();
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HostDocumentStatus {
    Ok,
    Blocked,
    #[allow(dead_code)]
    Unsupported,
    Unavailable,
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockReason {
    SecureInput,
    SecureTextField,
    BlockedApp,
}

impl BlockReason {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockReason::SecureInput => "secure_input",
            BlockReason::SecureTextField => "secure_text_field",
            BlockReason::BlockedApp => "blocked_app",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostDocumentReadResult {
    pub status: HostDocumentStatus,
    pub reason: Option<String>,
    pub window: Option<DocumentWindow>,
    pub app_name: Option<String>,
    pub bundle_id: Option<String>,
    pub elapsed_ms: u64,
}

impl HostDocumentReadResult {
    fn new(status: HostDocumentStatus, reason: Option<String>) -> Self {
        Self {
            status,
            reason,
            window: None,
            app_name: None,
            bundle_id: None,
            elapsed_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateInputs {
    pub secure_input: bool,
    pub bundle_id: Option<String>,
    pub role: Option<String>,
    pub subrole: Option<String>,
}

const AX_SECURE_TEXT_FIELD: &str = "axsecuretextfield";

/// Lowercased bundle ID prefixes of sensitive apps never read.
const SENSITIVE_BUNDLE_PREFIXES: &[&str] = &[
    "com.1password",
    "com.agilebits.onepassword",
    "com.apple.keychainaccess",
    "com.bitwarden",
    "com.lastpass",
    "com.dashlane",
    "org.keepassxc",
    "com.kueh.keepassium",
    "in.sinew.enpass",
    "com.sinew.enpass",
    "com.apple.passwords",
];

/// Lowercased bundle ID prefixes of terminal apps.
const TERMINAL_BUNDLE_PREFIXES: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp.warp",
    "com.github.wez.wezterm",
    "io.alacritty",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "co.zeit.hyper",
    "org.tabby",
    "com.tabby",
    "com.mitchellh.ghostty",
];

fn bundle_id_starts_with_any(bundle_id: &str, prefixes: &[&str]) -> bool {
    let lowered = bundle_id.to_ascii_lowercase();
    prefixes.iter().any(|prefix| lowered.starts_with(prefix))
}

pub(crate) fn is_terminal_bundle_id(bundle_id: &str) -> bool {
    bundle_id_starts_with_any(bundle_id, TERMINAL_BUNDLE_PREFIXES)
}

pub fn evaluate_gate(inputs: &GateInputs) -> Option<BlockReason> {
    if inputs.secure_input {
        return Some(BlockReason::SecureInput);
    }
    if let Some(bundle) = inputs.bundle_id.as_deref() {
        if bundle_id_starts_with_any(bundle, SENSITIVE_BUNDLE_PREFIXES)
            || is_terminal_bundle_id(bundle)
        {
            return Some(BlockReason::BlockedApp);
        }
    }
    let is_secure_field = |value: &Option<String>| {
        value
            .as_deref()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(AX_SECURE_TEXT_FIELD))
    };
    if is_secure_field(&inputs.role) || is_secure_field(&inputs.subrole) {
        return Some(BlockReason::SecureTextField);
    }
    None
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum ReadOutcome {
    Window(DocumentWindow),
    Blocked(BlockReason),
    Unavailable(&'static str),
}

/// Reads cursor context around the insertion point, degrading to `None` on failure.
pub async fn read_around_cursor(budget_chars: usize) -> Option<DocumentWindow> {
    probe_around_cursor(budget_chars).await.window
}

pub async fn probe_around_cursor(budget_chars: usize) -> HostDocumentReadResult {
    let budget_chars = budget_chars.min(MAX_BUDGET_CHARS);
    {
        let _ = budget_chars;
        HostDocumentReadResult::new(
            HostDocumentStatus::Unsupported,
            Some("cursor context is unsupported on this platform".to_string()),
        )
    }
}

/// Armed edit watcher guard; disarms on `Drop`.
pub struct EditWatcher {
    generation: u64,
}

impl EditWatcher {
    pub fn disarm(&self) {
        crate::android::edit_observation::disarm(self.generation);
    }
}

impl Drop for EditWatcher {
    fn drop(&mut self) {
        self.disarm();
    }
}

/// Arms a watch for user edits to `typed_text`, invoking `on_edit` on the observer thread.
pub fn watch_for_edits<F, E>(
    typed_text: String,
    lifetime: std::time::Duration,
    target: Option<crate::selection::SelectionInsertionTarget>,
    on_edit: F,
    on_end: E,
) -> Option<EditWatcher>
where
    F: Fn(EditPair, Option<crate::vocab_card_placement::AnchorSnapshot>) -> bool
        + Send
        + Sync
        + 'static,
    E: Fn() + Send + Sync + 'static,
{
    let _ = (target, on_end);
    {
        let callback = move |edit| on_edit(edit, None);
        crate::android::edit_observation::arm(typed_text, lifetime, Box::new(callback))
            .map(|generation| EditWatcher { generation })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(bundle: Option<&str>, role: Option<&str>, subrole: Option<&str>) -> GateInputs {
        GateInputs {
            secure_input: false,
            bundle_id: bundle.map(str::to_string),
            role: role.map(str::to_string),
            subrole: subrole.map(str::to_string),
        }
    }

    #[test]
    fn failed_native_write_restores_selection_before_retry() {
        let caret = std::cell::Cell::new((3, 3));
        for result in [Err("clipboard unavailable".to_string()), Ok(())] {
            let original = caret.get();
            let outcome = write_with_selection_recovery(
                || {
                    caret.set((0, 6));
                    result.clone()
                },
                || caret.set(original),
            );
            assert_eq!(outcome, result);
            assert_eq!(
                caret.get(),
                if outcome.is_err() { original } else { (0, 6) }
            );
        }
    }

    #[test]
    fn ordinary_editor_passes_the_gate() {
        assert_eq!(
            evaluate_gate(&gate(
                Some("com.apple.Notes"),
                Some("AXTextArea"),
                Some("AXStandardWindow")
            )),
            None
        );
    }

    #[test]
    fn secure_input_blocks_before_anything_else() {
        let inputs = GateInputs {
            secure_input: true,
            ..gate(Some("com.apple.Notes"), Some("AXTextArea"), None)
        };
        assert_eq!(evaluate_gate(&inputs), Some(BlockReason::SecureInput));
    }

    #[test]
    fn secure_text_field_role_blocks() {
        assert_eq!(
            evaluate_gate(&gate(
                Some("com.apple.Safari"),
                Some("AXSecureTextField"),
                None
            )),
            Some(BlockReason::SecureTextField)
        );
    }

    #[test]
    fn secure_text_field_subrole_blocks() {
        assert_eq!(
            evaluate_gate(&gate(
                Some("com.google.Chrome"),
                Some("AXTextField"),
                Some("AXSecureTextField")
            )),
            Some(BlockReason::SecureTextField)
        );
    }

    #[test]
    fn secure_text_field_match_is_case_insensitive() {
        assert_eq!(
            evaluate_gate(&gate(None, Some("axSECUREtextfield"), None)),
            Some(BlockReason::SecureTextField)
        );
    }

    #[test]
    fn password_managers_are_blocked() {
        for bundle in [
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.apple.keychainaccess",
            "com.bitwarden.desktop",
        ] {
            assert_eq!(
                evaluate_gate(&gate(Some(bundle), Some("AXTextArea"), None)),
                Some(BlockReason::BlockedApp),
                "{bundle} should be blocked"
            );
        }
    }

    #[test]
    fn terminals_are_blocked() {
        for bundle in [
            "com.apple.Terminal",
            "com.googlecode.iterm2",
            "dev.warp.Warp-Stable",
            "com.mitchellh.ghostty",
        ] {
            assert_eq!(
                evaluate_gate(&gate(Some(bundle), Some("AXTextArea"), None)),
                Some(BlockReason::BlockedApp),
                "{bundle} should be blocked"
            );
        }
    }

    #[test]
    fn bundle_match_is_case_insensitive_and_prefix_based() {
        assert_eq!(
            evaluate_gate(&gate(Some("COM.APPLE.TERMINAL"), None, None)),
            Some(BlockReason::BlockedApp)
        );
        assert_eq!(
            evaluate_gate(&gate(Some("com.1password.1password-helper"), None, None)),
            Some(BlockReason::BlockedApp)
        );
    }

    #[test]
    fn a_bundle_that_merely_contains_a_blocked_name_is_not_blocked() {
        assert_eq!(
            evaluate_gate(&gate(Some("com.example.terminalnotes"), None, None)),
            None
        );
    }

    #[test]
    fn missing_metadata_does_not_block_by_itself() {
        assert_eq!(evaluate_gate(&GateInputs::default()), None);
    }

    #[test]
    fn document_window_splits_at_the_cursor() {
        let win = DocumentWindow {
            text: "上下文测试".to_string(),
            cursor: 2,
        };
        assert_eq!(win.before(), "上下");
        assert_eq!(win.after(), "文测试");
    }

    #[test]
    fn document_window_cursor_at_the_end_yields_empty_after() {
        let win = DocumentWindow {
            text: "abc".to_string(),
            cursor: 3,
        };
        assert_eq!(win.before(), "abc");
        assert_eq!(win.after(), "");
    }

    #[tokio::test]
    async fn non_macos_non_windows_reports_unsupported_without_touching_anything() {
        let result = probe_around_cursor(DEFAULT_BUDGET_CHARS).await;
        assert_eq!(result.status, HostDocumentStatus::Unsupported);
        assert!(result.window.is_none());
    }

}
