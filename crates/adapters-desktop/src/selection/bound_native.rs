#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    pub start: u64,
    pub length: u64,
}

pub struct Binding<C, W> {
    pub control: C,
    pub window: W,
    pub range: TextRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    TargetChanged,
    SelectionChanged,
    WriteUnconfirmed,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unavailable => "selectionPolishTargetUnavailable",
            Self::TargetChanged => "selectionPolishTargetChanged",
            Self::SelectionChanged => "selectionPolishSelectionChanged",
            Self::WriteUnconfirmed => "selectionPolishWriteUnconfirmed",
        }
    }
}

pub trait Native {
    type Control;
    type Window;
    fn guard(&self, control: &Self::Control, window: &Self::Window) -> Result<(), Failure>;
    fn selected_range(&self, control: &Self::Control) -> Result<TextRange, Failure>;
    fn text_length(&self, control: &Self::Control) -> Option<u64>;
    fn text(&self, control: &Self::Control, range: TextRange) -> Result<String, Failure>;
    fn matches_edit(
        &self,
        control: &Self::Control,
        range: TextRange,
        text: &str,
        expected_units: Option<u64>,
    ) -> bool {
        expected_units.is_none_or(|len| self.text_length(control) == Some(len))
            && self.text(control, range).is_ok_and(|value| value == text)
    }
    fn writable(&self, control: &Self::Control) -> Result<(), Failure>;
    fn submit(&self, control: &Self::Control, replacement: &str) -> Result<(), Failure>;
}

pub fn verify<N: Native>(
    native: &N,
    binding: &Binding<N::Control, N::Window>,
    original: &str,
) -> Result<(), Failure> {
    native.guard(&binding.control, &binding.window)?;
    if native.selected_range(&binding.control)? != binding.range
        || native.text(&binding.control, binding.range)? != original
    {
        return Err(Failure::SelectionChanged);
    }
    native.guard(&binding.control, &binding.window)
}

/// A collapsed caret is a different operation from replacing a selection.
/// Only the original editable control may receive the write. From submission
/// onward every failure is indeterminate and must not trigger a second paste.
pub fn insert_at_caret<N: Native>(
    native: &N,
    binding: &Binding<N::Control, N::Window>,
    text: &str,
    still_current: impl Fn() -> bool,
) -> Result<(), Failure> {
    if binding.range.length != 0 || text.is_empty() {
        return Err(Failure::Unavailable);
    }
    replacement_range(binding.range, text).ok_or(Failure::Unavailable)?;
    native.guard(&binding.control, &binding.window)?;
    native.writable(&binding.control)?;
    if native.selected_range(&binding.control)? != binding.range {
        return Err(Failure::SelectionChanged);
    }
    let baseline = PasteBaseline::capture(
        native,
        &binding.control,
        &binding.window,
        Some(binding.range),
        text,
    );
    native.guard(&binding.control, &binding.window)?;
    if !still_current()
        || native.selected_range(&binding.control)? != binding.range
        || !still_current()
    {
        return Err(Failure::TargetChanged);
    }
    native
        .submit(&binding.control, text)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    if still_current()
        && baseline.is_some_and(|proof| {
            proof.confirm(native, &binding.control, &binding.window, text, || false)
        })
        && still_current()
    {
        Ok(())
    } else {
        Err(Failure::WriteUnconfirmed)
    }
}

pub fn replace<N: Native>(
    native: &N,
    binding: &Binding<N::Control, N::Window>,
    original: &str,
    replacement: &str,
) -> Result<(), Failure> {
    if original.is_empty() || binding.range.length == 0 {
        return Err(Failure::Unavailable);
    }
    replacement_range(binding.range, replacement).ok_or(Failure::Unavailable)?;
    verify(native, binding, original)?;
    native.writable(&binding.control)?;
    verify(native, binding, original)?;
    native
        .submit(&binding.control, replacement)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    confirm_replacement(native, binding, replacement)
}

fn replacement_range(original: TextRange, replacement: &str) -> Option<(TextRange, u64)> {
    let length = u64::try_from(replacement.encode_utf16().count()).ok()?;
    let caret = original.start.checked_add(length)?;
    Some((TextRange { start: original.start, length }, caret))
}

pub fn confirm_replacement<N: Native>(
    native: &N,
    binding: &Binding<N::Control, N::Window>,
    replacement: &str,
) -> Result<(), Failure> {
    native.guard(&binding.control, &binding.window)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    let (inserted, caret) = replacement_range(binding.range, replacement)
        .ok_or(Failure::WriteUnconfirmed)?;
    let observed = native
        .text(&binding.control, inserted)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    let observed_range = native
        .selected_range(&binding.control)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    if observed != replacement
        || observed_range
            != (TextRange {
                start: caret,
                length: 0,
            })
    {
        return Err(Failure::WriteUnconfirmed);
    }
    native
        .guard(&binding.control, &binding.window)
        .map_err(|_| Failure::WriteUnconfirmed)
}

/// A range-less editor can only prove a pure insertion by an exact,
/// unambiguous change to its entire value. Never log or persist this snapshot.
const SHORT_FIELD_UNITS: u64 = 4096;

fn unique_insertion(before: &str, after: &str, text: &str) -> Option<u64> {
    if text.is_empty() || after.len().checked_sub(before.len())? != text.len() {
        return None;
    }
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut candidates = before
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(before.len()))
        .filter(|&i| i >= before.len() - suffix && i <= prefix && after[i..].starts_with(text));
    let start = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    Some((before[..start].encode_utf16().count() + text.encode_utf16().count()) as u64)
}

pub struct PasteBaseline {
    initial: Option<TextRange>,
    inserted: TextRange,
    expected_units: Option<u64>,
    short_value: Option<String>,
}

impl PasteBaseline {
    pub fn capture<N: Native>(
        native: &N,
        control: &N::Control,
        window: &N::Window,
        initial: Option<TextRange>,
        text: &str,
    ) -> Option<Self> {
        if text.is_empty() || native.guard(control, window).is_err() {
            return None;
        }
        let before = native.text_length(control);
        let mut short_value = None;
        let original = match initial {
            Some(range) if native.selected_range(control) == Ok(range) => range,
            None => {
                let length = before?;
                if length != 0 {
                    if length.checked_add(text.encode_utf16().count() as u64)? > SHORT_FIELD_UNITS
                        || native.selected_range(control) != Err(Failure::Unavailable)
                    {
                        return None;
                    }
                    let value = native.text(control, TextRange { start: 0, length }).ok()?;
                    if value.encode_utf16().count() as u64 != length
                        || native.text_length(control) != before
                        || native.guard(control, window).is_err()
                    {
                        return None;
                    }
                    short_value = Some(value);
                }
                TextRange {
                    start: 0,
                    length: 0,
                }
            }
            _ => return None,
        };
        let (inserted, _) = replacement_range(original, text)?;
        let expected_units = match before {
            Some(total) => {
                let retained = total.checked_sub(original.length)?;
                if original.start > retained {
                    return None;
                }
                Some(retained.checked_add(inserted.length)?)
            }
            None => None,
        };
        if expected_units == before {
            let previous = native.text(control, inserted).ok()?;
            if previous == text {
                return None;
            }
        }
        Some(Self {
            initial,
            inserted,
            expected_units,
            short_value,
        })
    }

    pub fn permits_return(&self) -> bool {
        self.initial.is_some()
    }

    /// Read only the original field. Some editors advance the caret before
    /// the text is readable. A changed selection or lost focus ends the check.
    pub fn confirm<N: Native>(
        &self,
        native: &N,
        control: &N::Control,
        window: &N::Window,
        text: &str,
        mut next_observation: impl FnMut() -> bool,
    ) -> bool {
        if text.encode_utf16().count() as u64 != self.inserted.length {
            return false;
        }
        // Checked by replacement_range at capture.
        let caret = TextRange {
            start: self.inserted.start + self.inserted.length,
            length: 0,
        };
        let mut advanced = false;
        loop {
            let mut observe = || -> Result<bool, Failure> {
                native.guard(control, window)?;
                if let Some(initial) = self.initial {
                    let current = native.selected_range(control)?;
                    if current == caret {
                        advanced = true;
                    } else if !advanced && current == initial {
                        return Ok(false);
                    } else {
                        return Err(Failure::SelectionChanged);
                    }
                }
                if let Some(before) = self.short_value.as_deref() {
                    let length = self.expected_units.ok_or(Failure::Unavailable)?;
                    if native.text_length(control) != Some(length) {
                        return Ok(false);
                    }
                    let after = native.text(control, TextRange { start: 0, length })?;
                    if after.encode_utf16().count() as u64 != length
                        || native.text_length(control) != Some(length)
                    {
                        return Ok(false);
                    }
                    let Some(start) = unique_insertion(before, &after, text) else {
                        return Ok(false);
                    };
                    match native.selected_range(control) {
                        Err(Failure::Unavailable) => {}
                        Ok(current) if current == (TextRange { start, length: 0 }) => {}
                        _ => return Err(Failure::SelectionChanged),
                    }
                } else if !native.matches_edit(control, self.inserted, text, self.expected_units) {
                    return Ok(false);
                }
                if self.initial.is_some() && native.selected_range(control)? != caret {
                    return Err(Failure::SelectionChanged);
                }
                native.guard(control, window)?;
                Ok(true)
            };
            match observe() {
                Ok(true) => return true,
                Ok(false) | Err(Failure::Unavailable) => {}
                Err(_) => return false,
            }
            if !next_observation() {
                return false;
            }
        }
    }
}

pub fn checked_range<T>(
    is_ax_value: impl FnOnce() -> bool,
    is_cf_range: impl FnOnce() -> bool,
    decode: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if !is_ax_value() || !is_cf_range() {
        return None;
    }
    decode()
}
