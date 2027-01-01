//! A write receipt belongs to the original editor. Observation never posts an event.
use super::bound_native::{Failure, Native, PasteBaseline, TextRange};
use crate::host_document::same_inserted_text;
use zeroize::Zeroizing;

pub const MAX_REPLACEMENT_UNITS: usize = 20_000;

pub enum PasteReceipt {
    /// A native range and document length let us derive the editor's *actual*
    /// inserted UTF-16 length, including CRLF and decomposed Unicode.
    Anchored {
        initial: TextRange,
        retained: u64,
        previous: Option<Zeroizing<String>>,
        edges: Edges,
    },
    ValueOnly {
        before: Zeroizing<String>,
        source: Zeroizing<String>,
    },
    /// Editors exposing a range but no length require an exact match.
    Exact {
        proof: PasteBaseline,
        initial: Option<TextRange>,
        previous: Option<Zeroizing<String>>,
    },
}

impl PasteReceipt {
    pub fn capture<N: Native>(
        native: &N,
        control: &N::Control,
        window: &N::Window,
        initial: Option<TextRange>,
        source: &str,
        text: &str,
    ) -> Option<Self> {
        if text.is_empty() || native.guard(control, window).is_err() {
            return None;
        }
        let range = match (initial, native.selected_range(control)) {
            (Some(expected), Ok(current)) if current == expected => current,
            // A range that appeared after capture was never bound to the
            // original operation. In particular it may select unrelated text.
            (None, Ok(_)) => return None,
            (None, Err(Failure::Unavailable)) => {
                let before = short_value(native, control)?;
                if before.is_empty()
                    && source.is_empty()
                    && text.encode_utf16().count() > MAX_SHORT_FIELD_UNITS as usize
                {
                    return PasteBaseline::capture(native, control, window, None, text).map(
                        |proof| Self::Exact {
                            proof,
                            initial: None,
                            previous: None,
                        },
                    );
                }
                let retained = before
                    .encode_utf16()
                    .count()
                    .checked_sub(source.encode_utf16().count())?;
                if !before.contains(source)
                    || retained + text.encode_utf16().count() > MAX_SHORT_FIELD_UNITS as usize
                    || native.guard(control, window).is_err()
                {
                    return None;
                }
                return Some(Self::ValueOnly {
                    before,
                    source: Zeroizing::new(source.to_owned()),
                });
            }
            _ => return None,
        };
        if !source.is_empty()
            && (range.length != source.encode_utf16().count() as u64
                || native.text(control, range).ok()?.as_str() != source)
        {
            return None;
        }
        let Some(total) = native.text_length(control) else {
            let previous = if range.length == 0 {
                None
            } else if range.length <= MAX_REPLACEMENT_UNITS as u64 {
                Some(Zeroizing::new(native.text(control, range).ok()?))
            } else {
                return None;
            };
            return PasteBaseline::capture(native, control, window, Some(range), text).map(
                |proof| Self::Exact {
                    proof,
                    initial: Some(range),
                    previous,
                },
            );
        };
        let retained = total.checked_sub(range.length)?;
        if range.start > retained || native.selected_range(control) != Ok(range) {
            return None;
        }
        let previous = if range.length > 0 && range.length <= MAX_REPLACEMENT_UNITS as u64 {
            native.text(control, range).ok().map(Zeroizing::new)
        } else {
            None
        };
        let edges = Edges::capture(native, control, range, total)?;
        if native.selected_range(control) != Ok(range) || native.text_length(control) != Some(total)
        {
            return None;
        }
        Some(Self::Anchored {
            initial: range,
            retained,
            previous,
            edges,
        })
    }

    /// Revalidate just before the physical event. The caller separately
    /// checks focus, clipboard ownership and the observed input epoch.
    pub fn unchanged<N: Native>(&self, native: &N, control: &N::Control) -> bool {
        match self {
            Self::Anchored {
                initial,
                retained,
                previous,
                edges,
            } => {
                native.text_length(control) == retained.checked_add(initial.length)
                    && edges.matches(native, control, *initial)
                    && (initial.length == 0
                        || previous.as_ref().is_some_and(|old| {
                            native
                                .text(control, *initial)
                                .is_ok_and(|value| Zeroizing::new(value) == *old)
                        }))
                    && native.selected_range(control) == Ok(*initial)
            }
            Self::ValueOnly { before, source } => {
                // A nonempty range-less document cannot tell us which text
                // would be overwritten. Only a known empty field is safe.
                before.is_empty()
                    && source.is_empty()
                    && short_value(native, control).as_ref() == Some(before)
                    && native.selected_range(control) == Err(Failure::Unavailable)
            }
            // Exact is issued for a native range without a reported total,
            // or for a long paste into a proven empty, range-less field.
            Self::Exact {
                initial: Some(initial),
                previous,
                ..
            } => {
                previous.as_ref().is_none_or(|old| {
                    native
                        .text(control, *initial)
                        .is_ok_and(|value| Zeroizing::new(value) == *old)
                }) && native.selected_range(control) == Ok(*initial)
            }
            Self::Exact { initial: None, .. } => {
                native.text_length(control) == Some(0)
                    && native.selected_range(control) == Err(Failure::Unavailable)
            }
        }
    }

    pub fn permits_return(&self) -> bool {
        match self {
            // A single displayed line break may be a placeholder. Even if the
            // text is visible, this baseline cannot authorize a second key.
            Self::Anchored { initial, edges, .. } => !edges.only_empty_line(*initial),
            Self::ValueOnly { .. } => false,
            Self::Exact { proof, .. } => proof.permits_return(),
        }
    }

    pub fn confirm<N: Native>(
        &self,
        native: &N,
        control: &N::Control,
        window: &N::Window,
        text: &str,
        next: impl FnMut() -> bool,
    ) -> bool {
        let (initial, retained, previous, edges) = match self {
            Self::Exact { proof, .. } => return proof.confirm(native, control, window, text, next),
            Self::ValueOnly { before, source } => {
                return observe_until(
                    || confirm_short_value(native, control, window, before, source, text),
                    next,
                );
            }
            Self::Anchored {
                initial,
                retained,
                previous,
                edges,
            } => (*initial, *retained, previous, edges),
        };
        let max_units = (text.encode_utf16().count() as u64).saturating_mul(4);
        let mut furthest = initial.start;
        let observe = || -> Result<bool, Failure> {
            native.guard(control, window)?;
            let current = native.selected_range(control)?;
            if current == initial && furthest == initial.start {
                return Ok(false);
            }
            let length = current
                .start
                .checked_sub(initial.start)
                .ok_or(Failure::SelectionChanged)?;
            if current.length != 0 || current.start < furthest || length > max_units {
                return Err(Failure::SelectionChanged);
            }
            furthest = current.start;
            let expected = retained
                .checked_add(length)
                .ok_or(Failure::SelectionChanged)?;
            let Some(total) = native.text_length(control) else {
                return Ok(false);
            };
            // Some accessibility providers expose an empty editor as one LF.
            // Its replacement must be the entire value, with no possible
            // contribution from that previous LF.
            let whole_value = total != expected;
            if length == 0
                || (whole_value
                    && (total != length
                        || !edges.only_empty_line(initial)
                        || text.trim().is_empty()
                        || text.ends_with(['\r', '\n'])))
            {
                return Ok(false);
            }
            let inserted = TextRange {
                start: initial.start,
                length,
            };
            let actual = Zeroizing::new(native.text(control, inserted)?);
            if actual.encode_utf16().count() as u64 != length
                || !same_inserted_text(text, &actual)
                || (initial.length == length && previous.as_ref().is_none_or(|old| *old == actual))
            {
                return Ok(false);
            }
            let context_matches = if whole_value {
                actual.as_str() == text
                    && Zeroizing::new(native.text(control, inserted)?).as_str() == text
            } else {
                edges.matches(native, control, inserted)
            };
            if !context_matches
                || native.selected_range(control)? != current
                || native.text_length(control) != Some(total)
            {
                return Ok(false);
            }
            native.guard(control, window)?;
            Ok(true)
        };
        observe_until(observe, next)
    }
}

// Length, caret and inserted text alone cannot detect a same-size edit
// on either side. Keep only bounded, ephemeral evidence from this control.
pub struct Edges {
    left: Zeroizing<String>,
    right: Zeroizing<String>,
}

impl Edges {
    fn only_empty_line(&self, initial: TextRange) -> bool {
        initial.start == 0
            && initial.length == 0
            && self.left.is_empty()
            && self.right.as_str() == "\n"
    }

    fn capture<N: Native>(
        native: &N,
        control: &N::Control,
        range: TextRange,
        total: u64,
    ) -> Option<Self> {
        let end = range.start.checked_add(range.length)?;
        let limit = if total <= MAX_SHORT_FIELD_UNITS {
            total
        } else {
            64
        };
        let read = |position: u64, available: u64, left: bool| {
            if available == 0 {
                return Some(Zeroizing::new(String::new()));
            }
            let units = available.min(limit);
            // A bounded probe may split a UTF-16 surrogate at the outer edge.
            // Shrink only that edge, never the boundary next to the edit.
            let probe = |length| {
                let start = if left { position - length } else { position };
                let value = Zeroizing::new(native.text(control, TextRange { start, length }).ok()?);
                (value.encode_utf16().count() as u64 == length).then_some(value)
            };
            probe(units).or_else(|| (available > limit).then(|| probe(units - 1)).flatten())
        };
        Some(Self {
            left: read(range.start, range.start, true)?,
            right: read(end, total.checked_sub(end)?, false)?,
        })
    }

    fn matches<N: Native>(&self, native: &N, control: &N::Control, range: TextRange) -> bool {
        let matches = |start, expected: &str| {
            let length = expected.encode_utf16().count() as u64;
            length == 0
                || native
                    .text(control, TextRange { start, length })
                    .is_ok_and(|value| Zeroizing::new(value).as_str() == expected)
        };
        range
            .start
            .checked_sub(self.left.encode_utf16().count() as u64)
            .is_some_and(|start| matches(start, &self.left))
            && range
                .start
                .checked_add(range.length)
                .is_some_and(|end| matches(end, &self.right))
    }
}

// Without AXSelectedTextRange, only a unique, complete change in a short
// field is usable. Never retain this snapshot beyond the confirmation call.
const MAX_SHORT_FIELD_UNITS: u64 = 4096;

fn short_value<N: Native>(native: &N, control: &N::Control) -> Option<Zeroizing<String>> {
    let length = native.text_length(control)?;
    if length > MAX_SHORT_FIELD_UNITS {
        return None;
    }
    let value = if length == 0 {
        String::new()
    } else {
        native.text(control, TextRange { start: 0, length }).ok()?
    };
    let value = Zeroizing::new(value);
    (value.encode_utf16().count() as u64 == length && native.text_length(control) == Some(length))
        .then_some(value)
}

fn unique_change(before: &str, after: &str, source: &str, text: &str) -> Option<u64> {
    if before == after || text.is_empty() {
        return None;
    }
    // match_indices skips overlapping matches. Replacing either "aa" in
    // "aaa" with "a" gives the same result and is not a unique receipt.
    let mut candidates = before
        .char_indices()
        .map(|(start, _)| start)
        .chain(std::iter::once(before.len()))
        .filter_map(|start| {
            let prefix = &before[..start];
            let suffix = before[start..].strip_prefix(source)?;
            let inserted = after.strip_prefix(prefix)?.strip_suffix(suffix)?;
            same_inserted_text(text, inserted)
                .then(|| (prefix.encode_utf16().count() + inserted.encode_utf16().count()) as u64)
        });
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

fn confirm_short_value<N: Native>(
    native: &N,
    control: &N::Control,
    window: &N::Window,
    before: &str,
    source: &str,
    text: &str,
) -> Result<bool, Failure> {
    native.guard(control, window)?;
    let after = short_value(native, control).ok_or(Failure::Unavailable)?;
    let Some(start) = unique_change(before, &after, source, text) else {
        return Ok(false);
    };
    match native.selected_range(control) {
        Err(Failure::Unavailable) => {}
        Ok(current) if current == (TextRange { start, length: 0 }) => {}
        _ => return Err(Failure::SelectionChanged),
    }
    native.guard(control, window)?;
    Ok(true)
}

fn observe_until(
    mut observe: impl FnMut() -> Result<bool, Failure>,
    mut next: impl FnMut() -> bool,
) -> bool {
    loop {
        match observe() {
            Ok(true) => return true,
            Ok(false) | Err(Failure::Unavailable) if next() => {}
            _ => return false,
        }
    }
}

#[test]
fn value_only_overlap_and_duplicate_paste_are_not_receipts() {
    assert_eq!(unique_change("aaa", "aa", "aa", "a"), None);
    assert_eq!(unique_change("a", "abb", "", "b"), None);
    assert_eq!(unique_change("a", "ab", "", "b"), Some(2));
    assert_eq!(unique_change("🙂ab", "🙂b", "ab", "b"), Some(3));
}
