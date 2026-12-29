//! AT-SPI counts Unicode scalar values, independently of the UTF-8 byte
//! count used for InsertText. Never issue another text edit while observing.
use openless_core::host_document::same_inserted_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Position {
    pub(crate) count: i32,
    pub(crate) caret: i32,
    pub(crate) selection: Option<(i32, i32)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub(crate) position: Position,
    pub(crate) end: i32,
}

/// Every position read must revalidate the original window and control.
/// The sole span read is bounded to the change since the original caret.
pub(crate) fn observe(
    before: Position,
    text: &str,
    mut position: impl FnMut() -> Option<Position>,
    mut read: impl FnMut(i32, i32) -> Option<String>,
    mut next: impl FnMut() -> bool,
) -> Option<Receipt> {
    if before.selection.is_some() || text.is_empty() {
        return None;
    }
    let limit = i32::try_from(text.chars().count()).ok()?.checked_mul(4)?;
    loop {
        let after = position()?;
        let growth = after.count.checked_sub(before.count)?;
        if after.selection.is_some() || !(0..=limit).contains(&growth) {
            return None;
        }
        let end = before.caret.checked_add(growth)?;
        if after.caret != before.caret && after.caret != end {
            return None;
        }
        if growth > 0
            && read(before.caret, end).is_some_and(|actual| {
                actual.chars().count() == growth as usize && same_inserted_text(text, &actual)
            })
            && position()? == after
        {
            return Some(Receipt {
                position: after,
                end,
            });
        }
        if !next() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(count: i32, caret: i32) -> Position {
        Position {
            count,
            caret,
            selection: None,
        }
    }

    #[test]
    fn one_insert_can_report_a_stale_count_then_a_normalized_delayed_echo() {
        let before = at(4, 2);
        let after = at(9, 7);
        let mut positions = [before, after, after, after].into_iter();
        let mut reads = [None, Some("e\u{301}\r\n🙂".into())].into_iter();
        let receipt = observe(
            before,
            "é\n🙂",
            || positions.next(),
            |start, end| {
                assert_eq!((start, end), (2, 7));
                reads.next().unwrap()
            },
            || true,
        );
        assert_eq!(
            receipt,
            Some(Receipt {
                position: after,
                end: 7
            })
        );
    }

    #[test]
    fn a_verified_span_can_have_a_stationary_caret() {
        let before = at(3, 1);
        let after = at(5, 1);
        assert_eq!(
            observe(
                before,
                "中🙂",
                || Some(after),
                |_, _| Some("中🙂".into()),
                || false
            ),
            Some(Receipt {
                position: after,
                end: 3
            })
        );
    }

    #[test]
    fn partial_duplicate_selection_focus_loss_and_caret_changes_are_ambiguous() {
        let before = at(4, 2);
        for (sample, actual) in [
            (None, "ab"),
            (Some(at(4, 2)), "ab"),
            (Some(at(5, 3)), "a"),
            (Some(at(6, 4)), "ax"),
            (Some(at(8, 6)), "abab"),
            (Some(at(6, 1)), "ab"),
            (
                Some(Position {
                    selection: Some((2, 4)),
                    ..at(6, 4)
                }),
                "ab",
            ),
        ] {
            assert!(observe(
                before,
                "ab",
                || sample,
                |_, _| Some(actual.into()),
                || false
            )
            .is_none());
        }
        let mut focus = [Some(at(6, 4)), None].into_iter();
        assert!(observe(
            before,
            "ab",
            || focus.next().unwrap(),
            |_, _| Some("ab".into()),
            || false
        )
        .is_none());
    }
}
