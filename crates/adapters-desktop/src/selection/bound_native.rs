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

/// Pre-dispatch evidence contains only offsets and lengths. When inserting
/// cannot change the length, first rule out an identical existing range.
#[derive(Debug, Clone, Copy)]
pub struct PasteBaseline {
    initial: Option<TextRange>,
    inserted: TextRange,
    expected_units: Option<u64>,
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
        let original = match initial {
            Some(range) if native.selected_range(control) == Ok(range) => range,
            // A caretless editor can prove an empty-to-exact transition only.
            None if before == Some(0) => TextRange {
                start: 0,
                length: 0,
            },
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
            if native.guard(control, window).is_err() {
                return false;
            }
            let ready = if let Some(initial) = self.initial {
                match native.selected_range(control) {
                    Ok(current) if current == caret => {
                        advanced = true;
                        true
                    }
                    Ok(current) if !advanced && current == initial => false,
                    _ => return false,
                }
            } else {
                true
            };
            if ready && native.matches_edit(control, self.inserted, text, self.expected_units) {
                return (self.initial.is_none() || native.selected_range(control) == Ok(caret))
                    && native.guard(control, window).is_ok();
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
