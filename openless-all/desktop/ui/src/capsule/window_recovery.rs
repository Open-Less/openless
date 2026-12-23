pub(crate) fn validate_meter_windows<T>(
    windows: &mut Vec<T>,
    level_changed: bool,
    mut update: impl FnMut(&T, bool) -> bool,
) -> bool {
    let before = windows.len();
    windows.retain(|window| update(window, level_changed));
    windows.len() != before
}

#[cfg(test)]
mod tests {
    use super::validate_meter_windows;

    #[test]
    fn lost_windows_are_detected_without_a_level_change() {
        let mut windows = vec![true, false];
        let mut checked = 0;
        let lost = validate_meter_windows(&mut windows, false, |alive, level_changed| {
            checked += 1;
            assert!(!level_changed);
            *alive
        });
        assert!(lost);
        assert_eq!(checked, 2);
        assert_eq!(windows, vec![true]);
    }

    #[test]
    fn live_windows_are_kept_without_a_level_change() {
        let mut windows = vec![true, true];
        let lost = validate_meter_windows(&mut windows, false, |alive, level_changed| {
            assert!(!level_changed);
            *alive
        });
        assert!(!lost);
        assert_eq!(windows, vec![true, true]);
    }
}
