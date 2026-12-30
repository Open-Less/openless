//! Capture rules for macOS selection polish that can be decided without a live
//! accessibility target. Registered as a cargo test target in
//! `openless-all/desktop/Cargo.toml`; run it from `openless-all/desktop` with
//! `cargo test --locked --test selection_rules`.

#[path = "../src/selection_rules.rs"]
mod selection_rules;

use selection_rules::{clipboard_copy_is_blocked_by_empty_caret, element_window_membership_holds};

#[test]
fn an_empty_caret_only_blocks_the_clipboard_copy_in_editable_text() {
    // VS Code, terminals and the LINE message box copy the whole current line
    // when nothing is selected, so a 0-length caret must stop the Cmd+C path
    // there: the replacement would otherwise swallow that line.
    for role in selection_rules::EDITABLE_TEXT_ROLES {
        assert!(clipboard_copy_is_blocked_by_empty_caret(Some(role), 0));
    }
    // A real selection never blocks it.
    assert!(!clipboard_copy_is_blocked_by_empty_caret(
        Some("AXTextArea"),
        61
    ));
    // Elements that do not vend AXSelectedText at all — a web area with page
    // text selected, a list row, a Qt container — are not evidence of an empty
    // selection. Rejecting the copy there is what users see as
    // "could not read a selection".
    assert!(!clipboard_copy_is_blocked_by_empty_caret(
        Some("AXWebArea"),
        0
    ));
    assert!(!clipboard_copy_is_blocked_by_empty_caret(Some("AXList"), 0));
    assert!(!clipboard_copy_is_blocked_by_empty_caret(None, 0));
}

#[test]
fn element_without_ax_window_skips_only_the_membership_read() {
    // Qt and QML editors such as LINE expose the focused AXTextArea and its
    // selected text, but answer the element-level AXWindow read with "attribute
    // unsupported". The app-level AXFocusedWindow anchor has to be enough for
    // that target to validate.
    assert!(element_window_membership_holds(false, || false));
    // An element that did expose AXWindow still needs the exact match, and a
    // timeout or any other answer keeps failing closed.
    assert!(element_window_membership_holds(true, || true));
    assert!(!element_window_membership_holds(true, || false));
}
