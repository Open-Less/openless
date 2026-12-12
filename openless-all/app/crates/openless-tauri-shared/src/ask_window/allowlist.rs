//! Commands admitted before dispatch from the restricted Ask window.
pub fn restricted_command_allowed(command: &str) -> bool {
    matches!(
        command,
        "ask_current"
            | "ask_snapshot"
            | "ask_events"
            | "ask_cancel"
            | "ask_open_source"
            | "ask_window_hide"
            | "ask_expand_chat"
            | "ask_resize_window"
            | "ask_new_conversation"
            | "ask_end_conversation"
            | "ask_submit"
            | "ask_set_turn_reference"
            | "ask_revoke_turn_reference"
            | "ask_add_attachment"
            | "ask_add_dropped_image"
            | "ask_remove_attachment"
            | "ask_get_attachment_preview"
            | "ask_sync_editor"
            | "ask_ack_voice"
    )
}
