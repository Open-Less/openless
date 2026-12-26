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
    fn text(&self, control: &Self::Control, range: TextRange) -> Result<String, Failure>;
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
    native.guard(&binding.control, &binding.window)?;
    native
        .submit(&binding.control, text)
        .map_err(|_| Failure::WriteUnconfirmed)?;
    confirm_replacement(native, binding, text)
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

/// Observe an already posted paste without issuing any more edits. Some
/// editors announce the caret before the text becomes readable. Only inspect
/// the expected range once the caret is in its committed position.
pub fn confirm_dispatched_paste<N: Native>(
    native: &N,
    binding: &Binding<N::Control, N::Window>,
    text: &str,
    mut next_observation: impl FnMut() -> bool,
) -> bool {
    if text.is_empty() {
        return false;
    }
    let Some((inserted, end)) = replacement_range(binding.range, text) else {
        return false;
    };
    let caret = TextRange { start: end, length: 0 };
    let mut advanced = false;
    loop {
        if native.guard(&binding.control, &binding.window).is_err() {
            return false;
        }
        let Ok(current) = native.selected_range(&binding.control) else {
            return false;
        };
        if current == caret {
            advanced = true;
            if native.text(&binding.control, inserted).is_ok_and(|value| value == text) {
                return native.selected_range(&binding.control) == Ok(caret)
                    && native.guard(&binding.control, &binding.window).is_ok();
            }
        } else if advanced || current != binding.range {
            return false;
        }
        if !next_observation() {
            return false;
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
