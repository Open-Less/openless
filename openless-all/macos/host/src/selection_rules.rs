//! Decision rules for the macOS selection-polish capture, kept free of
//! accessibility calls so they can be exercised without a live AX target.

/// Text roles where a 0-length `AXSelectedTextRange` is trustworthy evidence
/// that nothing is selected. Anything else has to fall through to the clipboard
/// copy instead of being rejected as "no selection".
pub(super) const EDITABLE_TEXT_ROLES: [&str; 4] =
    ["AXTextArea", "AXTextField", "AXSearchField", "AXComboBox"];

/// Whether a clipboard copy (`Cmd+C`) must be skipped because the focused
/// control really reported an empty selection.
///
/// Only an editable text control saying so counts. A web area, a list or a Qt
/// view that does not vend `AXSelectedText` at all answers with a 0-length caret
/// even when the user selected something, and rejecting the copy there is what
/// users see as "could not read a selection".
pub(super) fn clipboard_copy_is_blocked_by_empty_caret(
    role: Option<&str>,
    reported_selection_length: u64,
) -> bool {
    reported_selection_length == 0 && role.is_some_and(|role| EDITABLE_TEXT_ROLES.contains(&role))
}

/// Whether the "element belongs to that window" check holds.
///
/// An editor that answered the element-level `AXWindow` read with "attribute
/// unsupported" cannot confirm which window owns it, so that single read is
/// skipped when the anchor came from the app-level `AXFocusedWindow`. Timeouts
/// and any other answer keep the strict comparison.
pub(super) fn element_window_membership_holds(
    element_exposes_ax_window: bool,
    belongs_to_window: impl FnOnce() -> bool,
) -> bool {
    !element_exposes_ax_window || belongs_to_window()
}
