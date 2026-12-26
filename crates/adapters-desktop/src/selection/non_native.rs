#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonNativeOutcome {
    Valid,
    TargetChanged,
    SelectionChanged,
}

/// Revalidates destination focus and selected text for a non-native target
/// before dispatching a guarded paste.
pub fn revalidate(
    expected_selection: &str,
    captured_via_clipboard: bool,
    original_clipboard: &parking_lot::Mutex<Option<u64>>,
    mut destination_current: impl FnMut() -> bool,
    read_native_selection: impl FnOnce() -> Option<String>,
    clipboard_sequence: impl FnOnce() -> Option<u64>,
    recapture_via_clipboard: impl FnOnce() -> Result<(Option<String>, Option<u64>), String>,
) -> NonNativeOutcome {
    if !destination_current() {
        return NonNativeOutcome::TargetChanged;
    }

    if !captured_via_clipboard {
        return match read_native_selection() {
            Some(current) if current == expected_selection => {
                if destination_current() {
                    NonNativeOutcome::Valid
                } else {
                    NonNativeOutcome::TargetChanged
                }
            }
            _ => NonNativeOutcome::SelectionChanged,
        };
    }

    if let Some(current) = read_native_selection() {
        return if current == expected_selection {
            if destination_current() {
                NonNativeOutcome::Valid
            } else {
                NonNativeOutcome::TargetChanged
            }
        } else {
            NonNativeOutcome::SelectionChanged
        };
    }

    let expected_clip = *original_clipboard.lock();
    if expected_clip.is_some()
        && !crate::insertion::clipboard_delivery::revision_matches(
            expected_clip,
            clipboard_sequence(),
        )
    {
        return NonNativeOutcome::SelectionChanged;
    }

    match recapture_via_clipboard() {
        Ok((captured, restored_seq)) => {
            if expected_clip.is_some() {
                let Some(seq) = restored_seq else {
                    return NonNativeOutcome::SelectionChanged;
                };
                *original_clipboard.lock() = Some(seq);
            }
            if captured.as_deref() != Some(expected_selection) {
                return NonNativeOutcome::SelectionChanged;
            }
        }
        Err(_) => return NonNativeOutcome::SelectionChanged,
    }

    if destination_current() {
        NonNativeOutcome::Valid
    } else {
        NonNativeOutcome::TargetChanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    #[test]
    fn non_native_native_read_rejects_cleared_or_changed_selection() {
        let clip = Mutex::new(Some(10));
        assert_eq!(
            revalidate(
                "hello",
                false,
                &clip,
                || true,
                || None,
                || Some(10),
                || panic!("should not recapture via clipboard"),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(
            revalidate(
                "hello",
                false,
                &clip,
                || true,
                || Some(String::new()),
                || Some(10),
                || panic!("should not recapture via clipboard"),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(
            revalidate(
                "hello",
                false,
                &clip,
                || true,
                || Some("world".into()),
                || Some(10),
                || panic!("should not recapture via clipboard"),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(
            revalidate(
                "hello",
                false,
                &clip,
                || true,
                || Some("hello".into()),
                || Some(10),
                || panic!("should not recapture via clipboard"),
            ),
            NonNativeOutcome::Valid
        );
    }

    #[test]
    fn non_native_clipboard_capture_rejects_destination_change_without_copying() {
        let clip = Mutex::new(Some(10));
        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || false,
                || None,
                || Some(10),
                || panic!("should not send copy shortcut when destination changed"),
            ),
            NonNativeOutcome::TargetChanged
        );
    }

    #[test]
    fn non_native_clipboard_capture_rejects_external_clipboard_change() {
        let clip = Mutex::new(Some(10));
        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || true,
                || None,
                || Some(11),
                || panic!("should not overwrite user's newer clipboard"),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(*clip.lock(), Some(10));
    }

    #[test]
    fn non_native_clipboard_capture_revalidates_selection_and_updates_receipt() {
        let clip = Mutex::new(Some(10));
        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || true,
                || None,
                || Some(10),
                || Ok((Some("hello".into()), Some(12))),
            ),
            NonNativeOutcome::Valid
        );
        assert_eq!(*clip.lock(), Some(12));

        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || true,
                || None,
                || Some(12),
                || Ok((Some("other".into()), Some(14))),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(*clip.lock(), Some(14));

        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || true,
                || None,
                || Some(14),
                || Ok((None, None)),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(*clip.lock(), Some(14));
    }

    #[test]
    fn non_native_clipboard_capture_rejects_if_destination_changes_during_probe() {
        let clip = Mutex::new(Some(10));
        let mut checks = 0;
        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || {
                    checks += 1;
                    checks == 1
                },
                || None,
                || Some(10),
                || Ok((Some("hello".into()), Some(12))),
            ),
            NonNativeOutcome::TargetChanged
        );
    }

    #[test]
    fn non_native_clipboard_capture_rejects_if_restore_lost_clipboard_ownership() {
        let clip = Mutex::new(Some(10));
        assert_eq!(
            revalidate(
                "hello",
                true,
                &clip,
                || true,
                || None,
                || Some(10),
                || Ok((Some("hello".into()), None)),
            ),
            NonNativeOutcome::SelectionChanged
        );
        assert_eq!(*clip.lock(), Some(10));
    }
}
