//! A write receipt belongs to the original editor. Observation never posts an event.
use crate::selection::bound_native::{Failure, Native, PasteBaseline, TextRange};
use openless_core::host_document::same_inserted_text;
use zeroize::Zeroizing;

pub(crate) enum PasteReceipt {
    /// A native range and document length let us derive the editor's *actual*
    /// inserted UTF-16 length, including CRLF and decomposed Unicode.
    Anchored {
        initial: TextRange,
        retained: u64,
        previous: Option<Zeroizing<String>>,
    },
    ValueOnly {
        before: Zeroizing<String>,
        source: Zeroizing<String>,
    },
    /// Editors exposing a range but no length require an exact match.
    Exact(PasteBaseline),
}

impl PasteReceipt {
    pub(super) fn capture<N: Native>(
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
            (None, Ok(current)) => current,
            (None, Err(Failure::Unavailable)) => {
                let before = short_value(native, control)?;
                if before.is_empty()
                    && source.is_empty()
                    && text.encode_utf16().count() > MAX_SHORT_FIELD_UNITS as usize
                {
                    return PasteBaseline::capture(native, control, window, None, text)
                        .map(Self::Exact);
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
        if !source.is_empty() && range.length == 0 {
            return None;
        }
        let Some(total) = native.text_length(control) else {
            return PasteBaseline::capture(native, control, window, Some(range), text)
                .map(Self::Exact);
        };
        let retained = total.checked_sub(range.length)?;
        if range.start > retained || native.selected_range(control) != Ok(range) {
            return None;
        }
        let previous = if range.length > 0 && range.length <= super::FULL_TEXT_MAX_UTF16 as u64 {
            native.text(control, range).ok().map(Zeroizing::new)
        } else {
            None
        };
        Some(Self::Anchored {
            initial: range,
            retained,
            previous,
        })
    }

    pub(crate) fn permits_return(&self) -> bool {
        match self {
            Self::Anchored { .. } => true,
            Self::ValueOnly { .. } => false,
            Self::Exact(proof) => proof.permits_return(),
        }
    }

    pub(super) fn confirm<N: Native>(
        &self,
        native: &N,
        control: &N::Control,
        window: &N::Window,
        text: &str,
        next: impl FnMut() -> bool,
    ) -> bool {
        let (initial, retained, previous) = match self {
            Self::Exact(proof) => return proof.confirm(native, control, window, text, next),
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
            } => (*initial, *retained, previous),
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
            let total = retained
                .checked_add(length)
                .ok_or(Failure::SelectionChanged)?;
            if length == 0 || native.text_length(control) != Some(total) {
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
            if native.selected_range(control)? != current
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

#[cfg(test)]
pub(super) mod tests;
