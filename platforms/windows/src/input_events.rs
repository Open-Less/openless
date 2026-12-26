//! Pure classification of Windows low-level hook injection flags.

/// Win32 `LLKHF_LOWER_IL_INJECTED` (`KBDLLHOOKSTRUCT::flags`, bit 1).
pub const LLKHF_LOWER_IL_INJECTED: u32 = 0x0000_0002;
/// Win32 `LLKHF_INJECTED` (`KBDLLHOOKSTRUCT::flags`, bit 4).
pub const LLKHF_INJECTED: u32 = 0x0000_0010;
/// Win32 `LLMHF_INJECTED` (`MSLLHOOKSTRUCT::flags`, bit 0).
pub const LLMHF_INJECTED: u32 = 0x0000_0001;
/// Win32 `LLMHF_LOWER_IL_INJECTED` (`MSLLHOOKSTRUCT::flags`, bit 1).
pub const LLMHF_LOWER_IL_INJECTED: u32 = 0x0000_0002;

pub const fn is_injected_keyboard_flags(flags: u32) -> bool {
    flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) != 0
}

pub const fn is_injected_mouse_flags(flags: u32) -> bool {
    flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0
}

/// Action for a physical modifier hotkey edge in the Windows low-level hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModifierEdgeAction {
    /// Forward the event to Windows without changing hotkey state.
    PassThrough,
    /// Swallow a repeat of an already-captured hold without re-emitting.
    Swallow,
    /// Capture a fresh press and emit its pressed edge.
    Press,
    /// Capture the matching release of a held press and emit its released edge.
    Release,
}

/// Classifies a physical edge for a modifier trigger.
///
/// `already_down` is the key's `GetAsyncKeyState` high bit sampled in the
/// low-level hook callback before forwarding the current event. An already
/// captured hold keeps swallowing repeats regardless of `already_down`; an
/// uncaptured keydown with `already_down` set is a repeat of an earlier
/// passed-through press and must pass through.
pub const fn classify_modifier_edge(
    held: bool,
    pressed: bool,
    already_down: bool,
    eligible: bool,
) -> ModifierEdgeAction {
    if pressed {
        if held {
            ModifierEdgeAction::Swallow
        } else if already_down || !eligible {
            ModifierEdgeAction::PassThrough
        } else {
            ModifierEdgeAction::Press
        }
    } else if held {
        ModifierEdgeAction::Release
    } else {
        ModifierEdgeAction::PassThrough
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLKHF_EXTENDED: u32 = 0x0000_0001;
    const LLKHF_ALTDOWN: u32 = 0x0000_0020;
    const LLKHF_UP: u32 = 0x0000_0080;

    #[test]
    fn keyboard_filter_rejects_injected_and_lower_il_flags_only() {
        assert!(!is_injected_keyboard_flags(0));
        assert!(!is_injected_keyboard_flags(
            LLKHF_EXTENDED | LLKHF_ALTDOWN | LLKHF_UP
        ));
        assert!(is_injected_keyboard_flags(LLKHF_INJECTED));
        assert!(is_injected_keyboard_flags(LLKHF_LOWER_IL_INJECTED));
        assert!(is_injected_keyboard_flags(
            LLKHF_EXTENDED | LLKHF_INJECTED | LLKHF_UP
        ));
        assert!(is_injected_keyboard_flags(
            LLKHF_ALTDOWN | LLKHF_LOWER_IL_INJECTED
        ));
        assert!(is_injected_keyboard_flags(
            LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED
        ));
    }

    #[test]
    fn mouse_filter_rejects_injected_and_lower_il_flags_only() {
        assert!(!is_injected_mouse_flags(0));
        assert!(!is_injected_mouse_flags(LLKHF_INJECTED));
        assert!(is_injected_mouse_flags(LLMHF_INJECTED));
        assert!(is_injected_mouse_flags(LLMHF_LOWER_IL_INJECTED));
        assert!(is_injected_mouse_flags(
            LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED
        ));
        assert!(is_injected_mouse_flags(0x0000_0080 | LLMHF_INJECTED));
        assert!(is_injected_mouse_flags(
            0x0000_0080 | LLMHF_LOWER_IL_INJECTED
        ));
    }

    #[test]
    fn modifier_edge_only_swallows_matching_release_and_preserves_captured_hold() {
        assert_eq!(
            classify_modifier_edge(false, false, false, true),
            ModifierEdgeAction::PassThrough
        );
        assert_eq!(
            classify_modifier_edge(false, false, true, true),
            ModifierEdgeAction::PassThrough
        );
        assert_eq!(
            classify_modifier_edge(false, true, true, true),
            ModifierEdgeAction::PassThrough
        );
        assert_eq!(
            classify_modifier_edge(false, true, true, false),
            ModifierEdgeAction::PassThrough
        );
        assert_eq!(
            classify_modifier_edge(false, true, false, false),
            ModifierEdgeAction::PassThrough
        );
        assert_eq!(
            classify_modifier_edge(false, true, false, true),
            ModifierEdgeAction::Press
        );
        assert_eq!(
            classify_modifier_edge(true, true, false, true),
            ModifierEdgeAction::Swallow
        );
        assert_eq!(
            classify_modifier_edge(true, true, true, true),
            ModifierEdgeAction::Swallow
        );
        assert_eq!(
            classify_modifier_edge(true, true, true, false),
            ModifierEdgeAction::Swallow
        );
        assert_eq!(
            classify_modifier_edge(true, false, false, false),
            ModifierEdgeAction::Release
        );
        assert_eq!(
            classify_modifier_edge(true, false, true, false),
            ModifierEdgeAction::Release
        );
    }
}
