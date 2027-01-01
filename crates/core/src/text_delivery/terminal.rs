//! Verify a bounded terminal echo without loading the scrollback. UIA
//! providers can count text units differently from AX UTF-16 offsets.
use super::bound_native::TextRange;
use crate::host_document::same_inserted_text;

pub struct TerminalEcho<'a> {
    expected: &'a str,
    cap: i32,
}

impl<'a> TerminalEcho<'a> {
    pub fn new(expected: &'a str) -> Option<Self> {
        if expected.trim().is_empty() {
            return None;
        }
        // Allow canonical decomposition and line-ending expansion. One
        // extra unit distinguishes a match from a saturated native read.
        let cap = i32::try_from(expected.encode_utf16().count())
            .ok()?
            .checked_mul(4)?
            .checked_add(1)?;
        Some(Self { expected, cap })
    }

    pub fn cap(&self) -> i32 {
        self.cap
    }

    pub fn matches(&self, actual: &str) -> bool {
        actual.encode_utf16().count() < self.cap as usize
            && same_inserted_text(self.expected, actual)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalPosition {
    caret: u64,
    units: u64,
}

impl TerminalPosition {
    pub fn capture(range: TextRange, units: u64) -> Option<Self> {
        (range.length == 0 && range.start <= units).then_some(Self {
            caret: range.start,
            units,
        })
    }

    pub fn confirms(
        self,
        text: &str,
        mut position: impl FnMut() -> Option<Self>,
        mut read: impl FnMut(TextRange) -> Option<String>,
        mut next: impl FnMut() -> bool,
    ) -> bool {
        let Some(probe) = TerminalEcho::new(text) else {
            return false;
        };
        loop {
            let Some(after) = position() else {
                return false;
            };
            let Some(length) = after.caret.checked_sub(self.caret) else {
                return false;
            };
            if length >= probe.cap() as u64 {
                return false;
            }
            if length > 0 && after.units.checked_sub(self.units) == Some(length) {
                let range = TextRange {
                    start: self.caret,
                    length,
                };
                if read(range).is_some_and(|actual| {
                    let actual = zeroize::Zeroizing::new(actual);
                    actual.encode_utf16().count() as u64 == length && probe.matches(&actual)
                }) && position() == Some(after)
                {
                    return true;
                }
            }
            if !next() {
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bounded_echo_requires_the_complete_payload_including_unicode_and_newlines() {
        for whitespace in ["", " ", "\r\n"] {
            assert!(TerminalEcho::new(whitespace).is_none());
        }
        let echo = TerminalEcho::new("é\n好🙂").unwrap();
        assert!(echo.matches("e\u{301}\r\n好🙂"));
        for wrong in ["", "é\n好", "é\n好🙂🙂", "é\n好🙂é\n好🙂"] {
            assert!(!echo.matches(wrong));
        }
        assert_eq!(echo.cap(), 21);
    }

    #[test]
    fn delayed_echo_reads_only_the_proven_growth_never_the_scrollback() {
        let before = TerminalPosition {
            caret: 291,
            units: 321,
        };
        let after = TerminalPosition {
            caret: 297,
            units: 327,
        };
        let mut observations = [before, after, after].into_iter();
        let mut reads = Vec::new();
        assert!(before.confirms(
            "QE829好",
            || observations.next(),
            |range| {
                reads.push(range);
                Some("QE829好".into())
            },
            || true
        ));
        assert_eq!(
            reads,
            [TextRange {
                start: 291,
                length: 6
            }]
        );
    }

    #[test]
    fn advances_alone_and_an_echo_that_cannot_be_bound_are_ambiguous() {
        let before = TerminalPosition {
            caret: 110,
            units: 120,
        };
        assert!(TerminalPosition::capture(
            TextRange {
                start: 0,
                length: 1
            },
            2
        )
        .is_none());
        assert!(TerminalPosition::capture(
            TextRange {
                start: 3,
                length: 0
            },
            2
        )
        .is_none());
        for after in [
            Some(before),
            None,
            Some(TerminalPosition {
                caret: 113,
                units: 120,
            }),
            Some(TerminalPosition {
                caret: 110,
                units: 123,
            }),
            Some(TerminalPosition {
                caret: 109,
                units: 119,
            }),
            Some(TerminalPosition {
                caret: 200,
                units: 210,
            }),
        ] {
            assert!(!before.confirms("a🙂", || after, |_| panic!("unproven range"), || false));
        }
        let after = TerminalPosition {
            caret: 113,
            units: 123,
        };
        for value in [None, Some("a"), Some("b🙂"), Some("a🙂a🙂")] {
            assert!(!before.confirms(
                "a🙂",
                || Some(after),
                |_| value.map(str::to_owned),
                || false
            ));
        }
        let mut positions = [Some(after), None].into_iter().flatten();
        assert!(!before.confirms("a🙂", || positions.next(), |_| Some("a🙂".into()), || false));
    }
}
