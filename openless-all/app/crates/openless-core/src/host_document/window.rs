use super::DocumentWindow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSpan {
    pub start: usize,
    pub len: usize,
    pub cursor_in_span: usize,
}

pub fn plan_window(len: usize, cursor: usize, budget: usize) -> WindowSpan {
    let cursor = cursor.min(len);
    if budget == 0 {
        return WindowSpan {
            start: cursor,
            len: 0,
            cursor_in_span: 0,
        };
    }
    let before_budget = budget / 5 * 4 + (budget % 5) * 4 / 5;
    let before = cursor.min(before_budget);
    let after = (len - cursor).min(budget - before);
    let before = cursor.min(budget - after);
    WindowSpan {
        start: cursor - before,
        len: before + after,
        cursor_in_span: before,
    }
}

pub fn window_around_cursor(text: &str, cursor: usize, budget: usize) -> DocumentWindow {
    let span = plan_window(text.chars().count(), cursor, budget);
    DocumentWindow {
        text: text.chars().skip(span.start).take(span.len).collect(),
        cursor: span.cursor_in_span,
    }
}

/// Builds a bounded DocumentWindow from pre-split before/after caret text.
pub fn window_from_split(before: &str, after: &str, budget: usize) -> Option<DocumentWindow> {
    if before.trim().is_empty() && after.trim().is_empty() {
        return None;
    }
    Some(window_around_cursor(
        &format!("{before}{after}"),
        before.chars().count(),
        budget,
    ))
}

pub fn utf16_offset_to_char_offset(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (index, character) in text.chars().enumerate() {
        if units >= utf16_offset {
            return index;
        }
        units += character.len_utf16();
    }
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_text_keeps_the_caret_between_both_sides_and_respects_the_budget() {
        let window = window_from_split("前文🙂", "😀后文", 600).unwrap();
        assert_eq!(window.before(), "前文🙂");
        assert_eq!(window.after(), "😀后文");

        let window = window_from_split(&"前".repeat(600), &"后".repeat(200), 600).unwrap();
        assert_eq!(window.before().chars().count(), 480);
        assert_eq!(window.after().chars().count(), 120);

        assert_eq!(window_from_split("只有前文", "", 600).unwrap().after(), "");
        assert_eq!(window_from_split("", "只有后文", 600).unwrap().before(), "");
        assert!(window_from_split("", "", 600).is_none());
        assert!(window_from_split(" \n", "\t", 600).is_none());
    }

    #[test]
    fn budget_splits_roughly_eighty_twenty() {
        let long = "字".repeat(2000);
        let span = plan_window(long.chars().count(), 1000, 600);
        assert!(span.cursor_in_span <= 480, "before 不应超过预算的 80%");
        assert!(
            span.len - span.cursor_in_span <= 120,
            "after 不应超过预算的 20%"
        );
        assert!(span.len <= 600);
    }

    #[test]
    fn insufficient_left_text_gives_remaining_budget_to_the_right() {
        let text = "字".repeat(1000);
        let span = plan_window(text.chars().count(), 10, 600);
        assert_eq!(span.cursor_in_span, 10, "左边全部给出，不应凭空截断");
        assert_eq!(span.len, 600, "右侧应吃满剩余预算以补满 600");
    }

    #[test]
    fn insufficient_right_text_gives_remaining_budget_to_the_left() {
        let text = "字".repeat(1000);
        let span = plan_window(text.chars().count(), 990, 600);
        assert_eq!(span.len - span.cursor_in_span, 10, "右边全部给出");
        assert_eq!(span.len, 600, "左侧应补满剩余预算到 600");
    }

    #[test]
    fn window_around_cursor_does_not_split_emoji_or_surrogate_pairs() {
        let text = "前文🙂😀后文";
        let cursor_char = "前文🙂😀".chars().count();
        let window = window_around_cursor(text, cursor_char, 600);
        assert_eq!(window.before(), "前文🙂😀");
        assert_eq!(window.after(), "后文");
        assert!(window.text.chars().all(|c| c != '\u{FFFD}'));
    }

    #[test]
    fn extreme_budget_does_not_overflow() {
        let span = plan_window(usize::MAX, usize::MAX / 2, usize::MAX);
        assert_eq!(span.len, usize::MAX);
        assert!(span.cursor_in_span <= span.len);
    }

    #[test]
    fn zero_budget_yields_an_empty_window_at_the_cursor() {
        let span = plan_window(100, 50, 0);
        assert_eq!(span.len, 0);
        assert_eq!(span.cursor_in_span, 0);
    }
}
