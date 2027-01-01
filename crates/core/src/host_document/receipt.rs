//! Compare only the span proven to be new by a host's edit receipt.
use unicode_normalization::UnicodeNormalization;

/// Text controls may serialize a line break differently or return decomposed
/// characters. Never fold case, compatibility characters, punctuation or spaces.
pub fn same_inserted_text(expected: &str, observed: &str) -> bool {
    fn canonical(text: &str) -> impl Iterator<Item = char> + '_ {
        let mut chars = text.chars().peekable();
        std::iter::from_fn(move || {
            Some(match chars.next()? {
                '\r' => {
                    chars.next_if_eq(&'\n');
                    '\n'
                }
                '\u{2028}' | '\u{2029}' => '\n',
                other => other,
            })
        })
        .nfc()
    }

    expected == observed || canonical(expected).eq(canonical(observed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_line_endings_and_canonical_unicode_are_equivalent() {
        for newline in ["\r\n", "\r", "\u{2028}", "\u{2029}"] {
            assert!(same_inserted_text(
                "🙂é\n中",
                &format!("🙂e\u{301}{newline}中")
            ));
        }
        assert!(same_inserted_text("e\u{301}\r\n\n", "é\n\n"));
    }

    #[test]
    fn content_changes_cannot_be_explained_away_by_normalization() {
        for observed in [
            "a",
            "Ａ ",
            "a  ",
            "A ",
            "a\t",
            "a\u{a0}",
            "a \n",
            "a \u{200b}",
        ] {
            assert!(!same_inserted_text("a ", observed), "{observed:?}");
        }
    }
}
