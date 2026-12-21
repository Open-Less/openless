pub(crate) mod macos;

pub(crate) use macos::focused_input_position;

pub(crate) use macos::{KeyboardDelivery, KeyboardDeliveryOutcome, LiveComposition};

#[allow(unused_imports)]
pub use openless_core::host_document::{
    edit_is_within_typed_text, is_vocab_worthy, learned_rule, minimal_edit, plan_window,
    utf16_offset_to_char_offset, window_around_cursor, DocumentWindow, EditPair, LearnedRule,
    WindowSpan,
};

use serde::Serialize;

pub const DEFAULT_BUDGET_CHARS: usize = 600;

pub const MAX_BUDGET_CHARS: usize = 4_000;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct NativeVoiceEditTarget {
    insertion_target: crate::selection::SelectionInsertionTarget,

    native: macos::VoiceEditTarget,
}

#[allow(dead_code)]
pub(crate) fn capture_voice_edit_target() -> Result<
    (
        String,
        Option<openless_core::TextSelection>,
        NativeVoiceEditTarget,
    ),
    String,
> {
    {
        let insertion_target = crate::selection::capture_selection_insertion_target();
        if !crate::selection::selection_insertion_target_is_captured(&insertion_target) {
            return Err("voiceEditTargetUnavailable".into());
        }

        let (text, selection, native) = macos::capture_voice_edit_target()?;
        Ok((
            text,
            selection,
            NativeVoiceEditTarget {
                insertion_target,
                native,
            },
        ))
    }
}

pub(crate) fn replace_selection_direct(
    original: &str,
    replacement: &str,
    still_current: impl Fn() -> bool,
    target: &crate::selection::SelectionInsertionTarget,
) -> Result<(), String> {
    {
        let _ = still_current;
        macos::replace_selection_direct(target, original, replacement)
    }
}

pub(crate) use macos::{selection_paste_is_safe, selection_replacement_confirmed};

#[allow(dead_code)]
pub(crate) fn apply_voice_edit_target(
    target: &NativeVoiceEditTarget,
    text: &str,
    insert: impl FnOnce(&str, &mut dyn FnMut() -> bool) -> Result<(), String>,
) -> Result<(), String> {
    {
        if !crate::selection::reactivate_selection_insertion_target(&target.insertion_target) {
            return Err("voiceEditTargetChanged".into());
        }

        macos::apply_voice_edit_target(&target.native, text, insert)
    }
}

#[allow(dead_code)]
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

const AX_MESSAGING_TIMEOUT_SECS: f32 = 0.2;

const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1200);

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

pub(crate) enum ReadOutcome {
    Window(DocumentWindow),
    Blocked(BlockReason),
    Unavailable(&'static str),
}

#[allow(dead_code)]
pub async fn read_around_cursor(budget_chars: usize) -> Option<DocumentWindow> {
    probe_around_cursor(budget_chars).await.window
}

#[allow(dead_code)]
pub(crate) async fn read_around_cursor_for_target(
    budget_chars: usize,
    target: crate::selection::SelectionInsertionTarget,
) -> Option<DocumentWindow> {
    {
        macos_probe(budget_chars.min(MAX_BUDGET_CHARS), Some(target))
            .await
            .window
    }
}

pub async fn probe_around_cursor(budget_chars: usize) -> HostDocumentReadResult {
    let budget_chars = budget_chars.min(MAX_BUDGET_CHARS);

    {
        macos_probe(budget_chars, None).await
    }
}

async fn macos_probe(
    budget_chars: usize,
    target: Option<crate::selection::SelectionInsertionTarget>,
) -> HostDocumentReadResult {
    let started = std::time::Instant::now();
    let (app_name, bundle_id) = match target.as_ref() {
        Some(target) => (
            crate::selection::front_app_for_target(target),
            crate::selection::bundle_id_for_target(target),
        ),
        None => crate::selection::current_front_app_parts(),
    };

    let finish = |mut result: HostDocumentReadResult| {
        result.app_name = app_name.clone();
        result.bundle_id = bundle_id.clone();
        result.elapsed_ms = started.elapsed().as_millis() as u64;
        result
    };

    let gate = GateInputs {
        secure_input: crate::unicode_keystroke::is_secure_input_enabled(),
        bundle_id: bundle_id.clone(),
        role: None,
        subrole: None,
    };
    if let Some(reason) = evaluate_gate(&gate) {
        return finish(blocked_result(reason));
    }

    let handle = tokio::task::spawn_blocking(move || {
        macos::read_around_cursor_blocking(budget_chars, gate, target)
    });

    match tokio::time::timeout(READ_TIMEOUT, handle).await {
        Ok(Ok(ReadOutcome::Window(window))) => finish(HostDocumentReadResult {
            window: Some(window),
            ..HostDocumentReadResult::new(HostDocumentStatus::Ok, None)
        }),
        Ok(Ok(ReadOutcome::Blocked(reason))) => finish(blocked_result(reason)),
        Ok(Ok(ReadOutcome::Unavailable(reason))) => finish(HostDocumentReadResult::new(
            HostDocumentStatus::Unavailable,
            Some(reason.to_string()),
        )),
        Ok(Err(join_error)) => finish(HostDocumentReadResult::new(
            HostDocumentStatus::Unavailable,
            Some(format!("blocking task failed: {join_error}")),
        )),
        Err(_) => finish(HostDocumentReadResult::new(
            HostDocumentStatus::Timeout,
            Some(format!("no response within {}ms", READ_TIMEOUT.as_millis())),
        )),
    }
}

fn blocked_result(reason: BlockReason) -> HostDocumentReadResult {
    HostDocumentReadResult::new(
        HostDocumentStatus::Blocked,
        Some(reason.as_str().to_string()),
    )
}

pub struct EditWatcher {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl EditWatcher {
    pub fn disarm(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Drop for EditWatcher {
    fn drop(&mut self) {
        self.disarm();
    }
}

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
        if typed_text.trim().is_empty() {
            return None;
        }
        let callback = move |edit| on_edit(edit, None);
        let stop = macos::spawn_edit_watcher(typed_text, lifetime, Box::new(callback))?;
        Some(EditWatcher { stop })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_watcher_stops_the_observer_thread() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let stop = Arc::new(AtomicBool::new(false));
        let watcher = EditWatcher {
            stop: Arc::clone(&stop),
        };
        assert!(!stop.load(Ordering::Relaxed), "刚建好不该是停止态");

        drop(watcher);
        assert!(
            stop.load(Ordering::Relaxed),
            "Drop 必须置位停止 flag —— 观察线程只认这一个信号（macos.rs 的 run_edit_watch_loop）"
        );
    }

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
}
