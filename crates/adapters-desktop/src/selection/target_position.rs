pub fn unchanged(captured: Option<(u64, u64)>, current: Option<(u64, u64)>) -> bool {
    captured.is_some() && captured == current
}
/// A whole-text fallback may have no native range (for example, a terminal).
/// Once captured, a selection must still be readable and match exactly before
/// the first write, even when a failed stream posted zero characters.
pub fn matches_if_captured(
    captured: Option<(u64, u64)>,
    current: impl FnOnce() -> Option<(u64, u64)>,
) -> bool {
    captured.is_none() || unchanged(captured, current())
}

pub fn same_control(captured: Option<&[i32]>, current: Option<&[i32]>) -> bool {
    captured.is_some_and(|identity| !identity.is_empty() && Some(identity) == current)
}
pub fn advanced(
    captured: Option<(u64, u64)>,
    utf16_units: u64,
    observed: Option<(u64, u64)>,
) -> Option<(u64, u64)> {
    let expected = (captured?.0.checked_add(utf16_units)?, 0);
    (observed == Some(expected)).then_some(expected)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_app_and_window_still_require_the_original_uia_control() {
        let original = [42, 7, 101];
        let other_control_in_same_window = [42, 7, 102];
        assert!(same_control(Some(&original), Some(&original)));
        assert!(!same_control(
            Some(&original),
            Some(&other_control_in_same_window)
        ));
        assert!(!same_control(Some(&original), None));
        assert!(!same_control(None, None));
        assert!(!same_control(Some(&[]), Some(&[])));
    }
    #[test]
    fn whole_text_fallback_honors_the_original_caret_and_selection() {
        let caret = Some((42, 0));
        assert!(matches_if_captured(caret, || caret));
        assert!(!matches_if_captured(caret, || Some((43, 0))));
        assert!(!matches_if_captured(caret, || Some((42, 4))));
        assert!(!matches_if_captured(caret, || None));
        assert!(matches_if_captured(None, || panic!("no native range")));
    }

    #[test]
    fn a_new_capture_is_not_a_position_change() {
        assert!(unchanged(Some((4, 0)), Some((4, 0))));
        assert!(!unchanged(Some((4, 0)), Some((5, 0))));
        assert!(!unchanged(Some((4, 0)), Some((4, 2))));
        assert!(
            !unchanged(Some((4, 7)), Some((30, 7))),
            "an identical selected string at another occurrence is a different range"
        );
        assert!(!unchanged(None, None));
    }
}
