//! UIA text ranges are provider-defined. Retain an active caret, never the
//! terminal document. Only inspect a newly exposed span on the same control.
use windows::Win32::{
    Foundation::{BOOL, HWND},
    UI::{Accessibility::*, WindowsAndMessaging::GetForegroundWindow},
};

pub(super) struct TerminalCaret {
    window: HWND,
    element: IUIAutomationElement,
    pattern: IUIAutomationTextPattern2,
    initial: IUIAutomationTextRange,
}

impl TerminalCaret {
    pub(super) fn capture(uia: &IUIAutomation, cap: i32) -> Option<Self> {
        unsafe {
            let window = GetForegroundWindow();
            let element = uia.GetFocusedElement().ok()?;
            if window.0.is_null() || element.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let pattern = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
                .ok()?;
            let initial = active_caret(&pattern)?;
            // A moved caret across existing matching text is not an edit.
            // Inspect only the bounded forward span, never a document range.
            if cap <= 0 {
                return None;
            }
            let ahead = initial.Clone().ok()?;
            ahead
                .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, cap)
                .ok()?;
            let before = ahead.GetText(cap).ok()?;
            if before
                .as_wide()
                .iter()
                .any(|unit| !matches!(*unit, 9 | 10 | 13 | 32))
            {
                return None;
            }
            let stable = active_caret(&pattern)?;
            if initial
                .CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    &stable,
                    TextPatternRangeEndpoint_Start,
                )
                .ok()?
                != 0
            {
                return None;
            }
            let capture = Self {
                window,
                element,
                pattern,
                initial,
            };
            capture.current(uia).then_some(capture)
        }
    }

    fn current(&self, uia: &IUIAutomation) -> bool {
        unsafe {
            GetForegroundWindow() == self.window
                && self
                    .element
                    .CurrentIsPassword()
                    .is_ok_and(|flag| !flag.as_bool())
                && uia.GetFocusedElement().is_ok_and(|focus| {
                    uia.CompareElements(&self.element, &focus)
                        .is_ok_and(|same| same.as_bool())
                })
        }
    }

    /// None means the proof expired. An empty string can still be pending.
    pub(super) fn echo(&self, uia: &IUIAutomation, cap: i32) -> Option<String> {
        if !self.current(uia) || cap <= 0 {
            return None;
        }
        unsafe {
            let caret = active_caret(&self.pattern)?;
            let start = TextPatternRangeEndpoint_Start;
            let end = TextPatternRangeEndpoint_End;
            match self.initial.CompareEndpoints(start, &caret, start).ok()? {
                0 => return Some(String::new()),
                step if step > 0 => return None,
                _ => {}
            }
            let span = self.initial.Clone().ok()?;
            span.MoveEndpointByRange(end, &caret, start).ok()?;
            let observed = span.GetText(cap).ok()?;
            let stable = active_caret(&self.pattern)?;
            if caret.CompareEndpoints(start, &stable, start).ok()? != 0 || !self.current(uia) {
                return None;
            }
            super::super::uia_text::decode_bounded_utf16(observed.as_wide(), cap as usize).ok()
        }
    }
}

fn active_caret(pattern: &IUIAutomationTextPattern2) -> Option<IUIAutomationTextRange> {
    unsafe {
        let mut active = BOOL(0);
        let caret = pattern.GetCaretRange(&mut active).ok()?;
        if !active.as_bool() {
            return None;
        }
        let ranges = pattern.GetSelection().ok()?;
        match ranges.Length().ok()? {
            0 => {}
            1 => {
                let range = ranges.GetElement(0).ok()?;
                if range
                    .CompareEndpoints(
                        TextPatternRangeEndpoint_Start,
                        &range,
                        TextPatternRangeEndpoint_End,
                    )
                    .ok()?
                    != 0
                {
                    return None;
                }
            }
            _ => return None,
        }
        Some(caret)
    }
}
