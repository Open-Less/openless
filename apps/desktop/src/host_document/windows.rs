use super::EditPair;
use crate::vocab_card_placement::{AnchorSnapshot, Rect};
use openless_core::host_document::ObservedInsertion;
use openless_core::text_delivery::{direct_delivery, DeliveryEvidence};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, OnceLock,
};
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, Result, PWSTR, VARIANT};
use windows::Win32::{
    Foundation::{CloseHandle, BOOL, HWND, RPC_E_CHANGED_MODE},
    System::{
        Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::{Accessibility::*, WindowsAndMessaging::GetForegroundWindow},
};

type Callback = Box<dyn Fn(EditPair, Option<AnchorSnapshot>) -> bool + Send + Sync>;

mod edit_settle;
mod terminal;
use edit_settle::{can_publish, has_edit_events, EditSettle};

#[cfg(test)]
#[derive(Debug, Clone)]
pub(super) struct VoiceEditTarget {
    runtime_id: Vec<i32>,
    process_id: i32,
    text: String,
    selection_utf16: Option<(usize, usize)>,
}

#[cfg(test)]
fn voice_edit_target_matches(
    target: &VoiceEditTarget,
    current: &VoiceEditTarget,
) -> std::result::Result<(), String> {
    if current.runtime_id != target.runtime_id || current.process_id != target.process_id {
        return Err("voiceEditTargetChanged".into());
    }
    if current.text != target.text || current.selection_utf16 != target.selection_utf16 {
        return Err("voiceEditFieldChanged".into());
    }
    Ok(())
}

struct Automation {
    api: IUIAutomation,
    _apartment: Apartment,
}

struct Apartment(bool);

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

impl Automation {
    fn connect() -> Result<Self> {
        unsafe {
            // A worker previously used by WASAPI may already be in an STA.
            // Only balance CoInitializeEx when this call acquired ownership.
            let status = CoInitializeEx(None, COINIT_MULTITHREADED);
            if status != RPC_E_CHANGED_MODE {
                status.ok()?;
            }
            let apartment = Apartment(status.is_ok());
            let api: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let timeouts: IUIAutomation2 = api.cast()?;
            timeouts.SetConnectionTimeout(200)?;
            timeouts.SetTransactionTimeout(200)?;
            Ok(Self {
                api,
                _apartment: apartment,
            })
        }
    }
}

fn with_voice_edit_uia<T>(
    read: impl FnOnce(&IUIAutomation) -> std::result::Result<T, String>,
) -> std::result::Result<T, String> {
    let automation = Automation::connect().map_err(|_| "voiceEditTargetUnavailable".to_owned())?;
    read(&automation.api)
}

pub(crate) fn focused_input_identity() -> Option<Vec<i32>> {
    with_voice_edit_uia(|uia| unsafe {
        let element = uia.GetFocusedElement().map_err(|_| "inputTargetUnavailable".to_string())?;
        runtime_id(&element).map_err(|_| "inputTargetUnavailable".to_string())
    }).ok().filter(|identity| !identity.is_empty())
}

pub(crate) fn focused_input_position() -> Option<(u64, u64)> {
    focused_position_with_fallback(focused_uia_position)
}

pub(crate) fn focused_edit_position() -> Option<(u64, u64)> {
    focused_position_with_fallback(|| None)
}

fn focused_position_with_fallback(fallback: impl FnOnce() -> Option<(u64, u64)>) -> Option<(u64, u64)> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW,
        GUITHREADINFO, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    };
    unsafe {
        let foreground = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(foreground, None);
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if thread == 0 || GetGUIThreadInfo(thread, &mut info).is_err() || info.hwndFocus.0.is_null() { return None; }
        let mut class = [0u16; 128];
        let size = GetClassNameW(info.hwndFocus, &mut class);
        if size <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&class[..size as usize]).to_ascii_lowercase();
        if class != "edit" && !class.starts_with("richedit") {
            return fallback();
        }
        let (mut start, mut end) = (u32::MAX, u32::MAX);
        let mut result = 0usize;
        const EM_GETSEL: u32 = 0x00b0;
        if SendMessageTimeoutW(info.hwndFocus, EM_GETSEL, WPARAM(&mut start as *mut u32 as usize),
            LPARAM(&mut end as *mut u32 as isize), SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, Some(&mut result)).0 == 0
            || start == u32::MAX || end == u32::MAX || end < start { return None; }
        Some((start as u64, (end - start) as u64))
    }
}

fn focused_uia_position() -> Option<(u64, u64)> {
    with_voice_edit_uia(|uia| unsafe {
        let element = uia
            .GetFocusedElement()
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        let ranges = pattern
            .GetSelection()
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        if ranges.Length().unwrap_or(0) != 1 {
            return Err("inputTargetUnavailable".into());
        }
        let selection = ranges
            .GetElement(0)
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        let document = pattern.DocumentRange().map_err(|_| "inputTargetUnavailable")?;
        uia_range_position(&selection, &document)
    })
    .ok()
}

unsafe fn uia_range_position(
    selection: &IUIAutomationTextRange,
    document: &IUIAutomationTextRange,
) -> std::result::Result<(u64, u64), String> {
    let offset = |endpoint| -> std::result::Result<u64, String> {
        let range = selection
            .Clone()
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        range
            .MoveEndpointByRange(TextPatternRangeEndpoint_Start, selection, endpoint)
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        let moved = range
            .MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Character,
                -i32::MAX,
            )
            .map_err(|_| "inputTargetUnavailable".to_string())?;
        if moved > 0 || range
            .CompareEndpoints(TextPatternRangeEndpoint_Start, document, TextPatternRangeEndpoint_Start)
            .map_err(|_| "inputTargetUnavailable")? != 0
        {
            return Err("inputTargetUnavailable".into());
        }
        Ok(u64::from(moved.unsigned_abs()))
    };
    let start = offset(TextPatternRangeEndpoint_Start)?;
    let end = offset(TextPatternRangeEndpoint_End)?;
    let collapsed = selection
        .CompareEndpoints(TextPatternRangeEndpoint_Start, selection, TextPatternRangeEndpoint_End)
        .map_err(|_| "inputTargetUnavailable")? == 0;
    if collapsed != (start == end) {
        return Err("inputTargetUnavailable".into());
    }
    Ok((
        start,
        end.checked_sub(start).ok_or("inputTargetUnavailable")?,
    ))
}

fn win32_edit_is_password(hwnd: HWND) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SendMessageTimeoutW, GWL_STYLE, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    };
    const ES_PASSWORD: i32 = 0x0020;
    const EM_GETPASSWORDCHAR: u32 = 0x00d2;
    unsafe {
        if (GetWindowLongW(hwnd, GWL_STYLE) & ES_PASSWORD) != 0 {
            return true;
        }
        let mut pw_char = 0usize;
        SendMessageTimeoutW(
            hwnd,
            EM_GETPASSWORDCHAR,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            100,
            Some(&mut pw_char),
        )
        .0 != 0
            && pw_char != 0
    }
}

pub(crate) fn focused_is_password_or_readonly() -> (bool, bool) {
    let win32_pw = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO,
        };
        let foreground = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(foreground, None);
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if thread != 0
            && GetGUIThreadInfo(thread, &mut info).is_ok()
            && !info.hwndFocus.0.is_null()
        {
            let mut class = [0u16; 128];
            let size = GetClassNameW(info.hwndFocus, &mut class);
            if size > 0 {
                let class =
                    String::from_utf16_lossy(&class[..size as usize]).to_ascii_lowercase();
                (class == "edit" || class.starts_with("richedit"))
                    && win32_edit_is_password(info.hwndFocus)
            } else {
                false
            }
        } else {
            false
        }
    };
    if win32_pw {
        return (true, true);
    }
    with_voice_edit_uia(|uia| unsafe {
        let element = uia
            .GetFocusedElement()
            .map_err(|_| "selectionUnavailable".to_string())?;
        let is_password = element
            .CurrentIsPassword()
            .map(|value| value.as_bool())
            .unwrap_or(false);
        if is_password {
            return Ok((true, true));
        }
        let read_only = if let Ok(value) =
            element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        {
            value
                .CurrentIsReadOnly()
                .map(|flag| flag.as_bool())
                .unwrap_or(false)
        } else {
            let control_type = element.CurrentControlType().ok();
            let has_text_pattern = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .is_ok();
            control_type.is_some_and(|control_type| {
                [
                    UIA_TextControlTypeId,
                    UIA_HyperlinkControlTypeId,
                    UIA_ImageControlTypeId,
                ]
                .contains(&control_type)
            }) && !has_text_pattern
        };
        Ok((false, read_only))
    })
    .unwrap_or((false, false))
}

fn read_win32_edit_selection() -> Option<String> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW,
        GUITHREADINFO, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_GETTEXT, WM_GETTEXTLENGTH,
    };
    const EM_GETSEL: u32 = 0x00b0;
    const MAX_EDIT_CHARS: usize = 200_000;
    unsafe {
        let foreground = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(foreground, None);
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if thread == 0
            || GetGUIThreadInfo(thread, &mut info).is_err()
            || info.hwndFocus.0.is_null()
        {
            return None;
        }
        let mut class = [0u16; 128];
        let size = GetClassNameW(info.hwndFocus, &mut class);
        if size <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&class[..size as usize]).to_ascii_lowercase();
        if (class != "edit" && !class.starts_with("richedit"))
            || win32_edit_is_password(info.hwndFocus)
        {
            return None;
        }
        let (mut start, mut end) = (u32::MAX, u32::MAX);
        let mut sel_res = 0usize;
        if SendMessageTimeoutW(
            info.hwndFocus,
            EM_GETSEL,
            WPARAM(&mut start as *mut u32 as usize),
            LPARAM(&mut end as *mut u32 as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            200,
            Some(&mut sel_res),
        )
        .0 == 0
            || start == u32::MAX
            || end <= start
        {
            return None;
        }
        let mut length = 0usize;
        if SendMessageTimeoutW(
            info.hwndFocus,
            WM_GETTEXTLENGTH,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            200,
            Some(&mut length),
        )
        .0 == 0
            || length == 0
            || length > MAX_EDIT_CHARS
        {
            return None;
        }
        let mut buf = vec![0u16; length + 1];
        let mut copied = 0usize;
        if SendMessageTimeoutW(
            info.hwndFocus,
            WM_GETTEXT,
            WPARAM(buf.len()),
            LPARAM(buf.as_mut_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            200,
            Some(&mut copied),
        )
        .0 == 0
        {
            return None;
        }
        let units = &buf[..copied.min(length)];
        let slice = units.get(start as usize..end as usize)?;
        let text = String::from_utf16_lossy(slice);
        (!text.trim().is_empty()).then_some(text)
    }
}

pub(crate) fn read_selection_full() -> Option<String> {
    let uia_result = with_voice_edit_uia(|uia| unsafe {
        let element = uia
            .GetFocusedElement()
            .map_err(|_| "selectionUnavailable".to_string())?;
        if element
            .CurrentIsPassword()
            .map_err(|_| "selectionUnavailable".to_string())?
            .as_bool()
        {
            return Ok(Some(None));
        }
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .map_err(|_| "selectionUnavailable".to_string())?;
        let ranges = pattern
            .GetSelection()
            .map_err(|_| "selectionUnavailable".to_string())?;
        if ranges
            .Length()
            .map_err(|_| "selectionUnavailable".to_string())?
            != 1
        {
            return Ok(None);
        }
        let range = ranges
            .GetElement(0)
            .map_err(|_| "selectionUnavailable".to_string())?;
        if range
            .CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                &range,
                TextPatternRangeEndpoint_End,
            )
            .map_err(|_| "selectionUnavailable".to_string())?
            == 0
        {
            return Ok(None);
        }
        let text = range
            .GetText(-1)
            .map_err(|_| "selectionUnavailable".to_string())?
            .to_string();
        if !uia.CompareElements(&element, &uia.GetFocusedElement()
            .map_err(|_| "selectionUnavailable".to_string())?)
            .map_err(|_| "selectionUnavailable".to_string())?.as_bool()
        {
            return Ok(None);
        }
        Ok(Some((!text.trim().is_empty()).then_some(text)))
    });
    match uia_result {
        Ok(Some(text)) => text,
        _ => read_win32_edit_selection(),
    }
}

pub(super) fn replace_selection_direct(
    original: &str,
    replacement: &str,
    still_current: impl Fn() -> bool,
    identity_current: impl Fn() -> bool,
) -> std::result::Result<(), String> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    };
    with_voice_edit_uia(|uia| unsafe {
        let unavailable = |_| "selectionPolishTargetUnavailable".to_string();
        if !still_current() || original.is_empty() || replacement.contains('\0') {
            return Err("selectionPolishTargetUnavailable".into());
        }
        let element = uia.GetFocusedElement().map_err(unavailable)?;
        if element.CurrentIsPassword().map_err(unavailable)?.as_bool()
            || !allowed_process(&element).map_err(unavailable)?
        {
            return Err("selectionPolishTargetUnavailable".into());
        }
        let hwnd = element.CurrentNativeWindowHandle().map_err(unavailable)?;
        let mut class = [0u16; 128];
        let size = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..size.max(0) as usize]).to_ascii_lowercase();
        if class == "edit" || class.starts_with("richedit") {
            let send = |message, wparam, lparam| -> std::result::Result<usize, String> {
                let mut result = 0usize;
                if SendMessageTimeoutW(hwnd, message, wparam, lparam,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, Some(&mut result)).0 == 0 {
                    // Only submit_and_confirm owns the irreversible boundary.
                    // A timeout while reading the original selection is preflight.
                    Err("selectionPolishTargetUnavailable".into())
                } else {
                    Ok(result)
                }
            };
            let read = || -> std::result::Result<Vec<u16>, String> {
                let length = send(0x000e, WPARAM(0), LPARAM(0))?;
                let capacity = length.checked_add(1).ok_or("selectionPolishTargetUnavailable")?;
                let mut text = Vec::new();
                text.try_reserve_exact(capacity).map_err(|_| "selectionPolishTargetUnavailable")?;
                text.resize(capacity, 0u16);
                let copied = send(0x000d, WPARAM(capacity), LPARAM(text.as_mut_ptr() as isize))?;
                if copied != length {
                    return Err("selectionPolishSelectionChanged".into());
                }
                text.truncate(length);
                Ok(text)
            };
            let selection = || -> std::result::Result<(usize, usize), String> {
                let (mut start, mut end) = (u32::MAX, u32::MAX);
                send(0x00b0, WPARAM(&mut start as *mut u32 as usize),
                    LPARAM(&mut end as *mut u32 as isize))?;
                if start == u32::MAX || end <= start {
                    return Err("selectionPolishSelectionChanged".into());
                }
                Ok((start as usize, end as usize))
            };
            let baseline = read()?;
            let (start, end) = selection()?;
            let original_units: Vec<u16> = original.encode_utf16().collect();
            if baseline.get(start..end) != Some(original_units.as_slice()) {
                return Err("selectionPolishSelectionChanged".into());
            }
            let replacement_units: Vec<u16> = replacement.encode_utf16().collect();
            let mut expected = baseline[..start].to_vec();
            expected.extend_from_slice(&replacement_units);
            expected.extend_from_slice(&baseline[end..]);
            let mut value = replacement_units;
            value.push(0);
            if !still_current()
                || !uia.CompareElements(&element, &uia.GetFocusedElement().map_err(unavailable)?)
                    .map_err(unavailable)?.as_bool()
                || read()? != baseline || selection()? != (start, end) || !still_current()
            {
                return Err("selectionPolishTargetChanged".into());
            }
            return direct_delivery::submit_and_confirm(
                &identity_current,
                || send(0x00c2, WPARAM(1), LPARAM(value.as_ptr() as isize)).map(|_| ()),
                || {
                    Ok(!element.CurrentIsPassword().map_err(unavailable)?.as_bool()
                        && allowed_process(&element).map_err(unavailable)?
                        && read()? == expected
                        && uia.CompareElements(&element, &uia.GetFocusedElement().map_err(unavailable)?)
                            .map_err(unavailable)?.as_bool())
                },
            );
        }
        let value = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .map_err(unavailable)?;
        direct_delivery::replace_value(
            || {
                if value.CurrentIsReadOnly().map_err(unavailable)?.as_bool()
                    || value.CurrentValue().map_err(unavailable)? != original
                    || read_selection_full().as_deref() != Some(original)
                    || !still_current()
                    || !uia.CompareElements(&element, &uia.GetFocusedElement().map_err(unavailable)?)
                        .map_err(unavailable)?.as_bool()
                    || value.CurrentValue().map_err(unavailable)? != original
                {
                    return Err("selectionPolishTargetUnavailable".into());
                }
                Ok(())
            },
            &still_current,
            &identity_current,
            || value.SetValue(&windows::core::BSTR::from(replacement)),
            || {
                Ok(!element.CurrentIsPassword()?.as_bool()
                    && allowed_process(&element)?
                    && !value.CurrentIsReadOnly()?.as_bool()
                    && value.CurrentValue()? == replacement
                    && uia.CompareElements(&element, &uia.GetFocusedElement()?)?.as_bool())
            },
        )
    })
}

pub(crate) unsafe fn runtime_id(element: &IUIAutomationElement) -> Result<Vec<i32>> {
    use windows::Win32::System::Ole::{
        SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
    };
    let array = element.GetRuntimeId()?;
    if array.is_null() {
        return Err(windows::core::Error::from_win32());
    }
    let result = (|| {
        let first = SafeArrayGetLBound(array, 1)?;
        let last = SafeArrayGetUBound(array, 1)?;
        if last < first || last.saturating_sub(first) >= 128 {
            return Err(windows::core::Error::from_win32());
        }
        (first..=last)
            .map(|index| {
                let mut value = 0i32;
                SafeArrayGetElement(array, &index, &mut value as *mut _ as *mut _)?;
                Ok(value)
            })
            .collect()
    })();
    let _ = SafeArrayDestroy(array);
    result
}

#[cfg(test)]
mod voice_edit_tests {
    use super::*;

    #[test]
    fn paste_requires_exact_replacement_and_caret_even_with_repeated_text() {
        let snapshot = |left: &str, selected: &str, right: &str| DeliverySnapshot {
            prefix: left.into(),
            selected: selected.into(),
            suffix: right.into(),
            position: (left.encode_utf16().count() as u64, selected.encode_utf16().count() as u64),
        };
        let before = snapshot("", "", "abcX");
        assert!(!before.confirms(&snapshot("abc", "", ""), "abc"));
        assert!(before.confirms(&snapshot("abc", "", "abcX"), "abc"));
        let mut stalled = snapshot("abc", "", "abcX");
        stalled.position.0 = 0;
        assert!(!before.confirms(&stalled, "abc"));
        assert!(!before.confirms(&snapshot("abcabc", "", "X"), "abc"));
        let draft = snapshot("稿😀", "旧", "尾");
        assert!(draft.confirms(&snapshot("稿😀🎙", "", "尾"), "🎙"));
        assert!(!draft.confirms(&snapshot("稿😀🎙", "尾", ""), "🎙"));
        assert!(!draft.confirms(&snapshot("稿😀旧", "", "尾"), "旧"));
        assert!(draft.confirms(&snapshot("稿😀e\u{301}\r\n文", "", "尾"), "é\n文"));
        assert!(!draft.confirms(&snapshot("稿😀é\r\n文 ", "", "尾"), "é\n文"));
        let long_tail = "尾".repeat(4096);
        let selected = snapshot("ab😀", "旧文", &long_tail);
        assert!(selected.confirms(&snapshot("ab😀新文", "", &long_tail), "新文"));
        assert!(!selected.confirms(&snapshot("ab😀新文", "", &format!("{long_tail}!")), "新文"));
        assert!(!selected.confirms(&snapshot("ab😀新文旧文", "", &long_tail), "新文"));
    }

    #[test]
    fn unavailable_snapshot_runs_the_guarded_writer_once_without_a_receipt() {
        let mut calls = 0;
        let result = insert_with_delivery_check(
            &Default::default(),
            "稿😀",
            || false,
            || {
                calls += 1;
                (crate::types::InsertStatus::PasteSent, true)
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(result, (crate::types::InsertStatus::PasteSent, None));
    }

    #[test]
    fn voice_edit_requires_the_original_control_complete_text_and_caret() {
        let target = VoiceEditTarget {
            runtime_id: vec![1, 2],
            process_id: 1,
            text: "a".repeat(5000),
            selection_utf16: Some((2500, 2500)),
        };
        assert!(voice_edit_target_matches(&target, &target).is_ok());
        let mut changed = target.clone();
        changed.text.replace_range(2500..2501, "b");
        assert_eq!(
            voice_edit_target_matches(&target, &changed),
            Err("voiceEditFieldChanged".into())
        );
        changed = target.clone();
        changed.selection_utf16 = Some((2501, 2501));
        assert!(voice_edit_target_matches(&target, &changed).is_err());
        changed = target.clone();
        changed.runtime_id.push(3);
        assert_eq!(
            voice_edit_target_matches(&target, &changed),
            Err("voiceEditTargetChanged".into())
        );
        assert_eq!(super::super::utf16_offset_to_char_offset("a😀b", 3), 2);
    }
}

// UIA TextUnit_Character is provider-defined. Split the document at the
// actual range endpoints instead of indexing a Rust string with native units.
struct DeliverySnapshot {
    prefix: String,
    selected: String,
    suffix: String,
    position: (u64, u64),
}

impl DeliverySnapshot {
    fn confirms(&self, after: &Self, text: &str) -> bool {
        !text.trim().is_empty()
            && self.selected != text
            && after.position.0 > self.position.0
            && after.position.1 == 0
            && after.selected.is_empty()
            && after
                .prefix
                .strip_prefix(&self.prefix)
                .is_some_and(|inserted| {
                    inserted != self.selected
                        && openless_core::host_document::same_inserted_text(text, inserted)
                })
            && after.suffix == self.suffix
    }
}

unsafe fn delivery_snapshot(element: &IUIAutomationElement) -> Result<DeliverySnapshot> {
    let unavailable = windows::core::Error::from_win32;
    let position = focused_input_position().ok_or_else(unavailable)?;
    let pattern = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
    let ranges = pattern.GetSelection()?;
    if ranges.Length()? != 1 || element.CurrentIsPassword()?.as_bool() {
        return Err(unavailable());
    }
    let selection = ranges.GetElement(0)?;
    let start = TextPatternRangeEndpoint_Start;
    let end = TextPatternRangeEndpoint_End;
    if (selection.CompareEndpoints(start, &selection, end)? == 0) != (position.1 == 0) {
        return Err(unavailable());
    }
    let document = pattern.DocumentRange()?;
    let prefix = document.Clone()?;
    prefix.MoveEndpointByRange(end, &selection, start)?;
    let suffix = document.Clone()?;
    suffix.MoveEndpointByRange(start, &selection, end)?;
    let read = |range: &IUIAutomationTextRange| -> Result<String> {
        let cap = ObservedInsertion::MAX_DOCUMENT_UTF16 + 1;
        let value = range.GetText(cap as i32)?;
        super::uia_text::decode_bounded_utf16(value.as_wide(), cap).map_err(|_| unavailable())
    };
    let full = read(&document)?;
    let prefix = read(&prefix)?;
    let selected = read(&selection)?;
    let suffix = read(&suffix)?;
    if full.strip_prefix(&prefix).and_then(|rest| rest.strip_prefix(&selected)) != Some(suffix.as_str())
        || focused_input_position() != Some(position)
    {
        return Err(unavailable());
    }
    let range_position = if focused_edit_position().is_some() {
        (prefix.encode_utf16().count() as u64, selected.encode_utf16().count() as u64)
    } else {
        uia_range_position(&selection, &document).map_err(|_| unavailable())?
    };
    if position != range_position {
        return Err(unavailable());
    }
    Ok(DeliverySnapshot { prefix, selected, suffix, position })
}

enum DeliveryProbe<'a> {
    Terminal(
        terminal::TerminalCaret,
        openless_core::text_delivery::terminal::TerminalEcho<'a>,
    ),
    Editor(HWND, IUIAutomationElement, DeliverySnapshot),
}

impl<'a> DeliveryProbe<'a> {
    fn capture(
        uia: &IUIAutomation,
        target: &crate::selection::SelectionInsertionTarget,
        text: &'a str,
        current: &impl Fn() -> bool,
    ) -> Option<Self> {
        if !current() {
            return None;
        }
        if crate::selection::is_terminal(target) {
            if !crate::selection::window_target_is_current(target) {
                return None;
            }
            let echo = openless_core::text_delivery::terminal::TerminalEcho::new(text)?;
            let caret = terminal::TerminalCaret::capture(uia, echo.cap())?;
            return Some(Self::Terminal(caret, echo));
        }
        unsafe {
            let window = GetForegroundWindow();
            let element = uia.GetFocusedElement().ok()?;
            if element.CurrentIsPassword().ok()?.as_bool()
                || !allowed_process(&element).ok()?
                || !crate::selection::dictation_destination_is_current(target)
                || !target.matches_frozen_control(&runtime_id(&element).ok()?)
            {
                return None;
            }
            let before = delivery_snapshot(&element).ok()?;
            if Some(before.position) != target.dictation_position()
                || !crate::selection::dictation_destination_is_current(target)
            {
                return None;
            }
            Some(Self::Editor(window, element, before))
        }
    }

    fn observe(
        &self,
        uia: &IUIAutomation,
        target: &crate::selection::SelectionInsertionTarget,
        text: &str,
        current: &impl Fn() -> bool,
    ) -> Option<DeliveryEvidence> {
        let started = Instant::now();
        let within_budget = || started.elapsed() < Duration::from_secs(1);
        while within_budget() && current() {
            let evidence = match self {
                Self::Terminal(caret, echo) => {
                    if !crate::selection::window_target_is_current(target) {
                        return None;
                    }
                    let observed = zeroize::Zeroizing::new(caret.echo(uia, echo.cap())?);
                    echo.matches(&observed).then_some(DeliveryEvidence::Text)
                }
                Self::Editor(window, element, before) => unsafe {
                    if GetForegroundWindow() != *window
                        || element.CurrentIsPassword().ok()?.as_bool()
                        || !allowed_process(element).ok()?
                        || !uia
                            .CompareElements(element, &uia.GetFocusedElement().ok()?)
                            .ok()?
                            .as_bool()
                        || !current()
                    {
                        return None;
                    }
                    // A provider may briefly return a torn range. Retry
                    // observation only while the original control still owns focus.
                    delivery_snapshot(element)
                        .ok()
                        .filter(|after| {
                            before.confirms(after, text)
                                && crate::selection::post_insert_target_is_current(
                                    target,
                                    after.position.0,
                                )
                        })
                        .map(|after| DeliveryEvidence::EditorCaret(after.position.0))
                },
            };
            if evidence.is_some() {
                return evidence.filter(|_| current() && within_budget());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

pub(crate) fn insert_with_delivery_check<T>(
    target: &crate::selection::SelectionInsertionTarget,
    text: &str,
    still_current: impl Fn() -> bool,
    insert: impl FnOnce() -> (T, bool),
) -> (T, Option<DeliveryEvidence>) {
    let automation = Automation::connect().ok();
    let observation = automation.as_ref().and_then(|session| {
        DeliveryProbe::capture(&session.api, target, text, &still_current)
            .map(|probe| (&session.api, probe))
    });
    let (result, verify) = insert();
    let receipt = observation
        .filter(|_| verify)
        .and_then(|(uia, probe)| probe.observe(uia, target, text, &still_current));
    (result, receipt)
}

struct Request {
    text: String,
    target: crate::selection::SelectionInsertionTarget,
    on_end: Box<dyn Fn() + Send + Sync>,
    window: isize,
    lifetime: Duration,
    stop: Arc<AtomicBool>,
    callback: Callback,
}

#[implement(
    IUIAutomationEventHandler,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationTextEditTextChangedEventHandler
)]
struct Changed {
    dirty: Arc<AtomicBool>,
}
impl IUIAutomationEventHandler_Impl for Changed_Impl {
    fn HandleAutomationEvent(
        &self,
        _: Option<&IUIAutomationElement>,
        _: UIA_EVENT_ID,
    ) -> Result<()> {
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
}
impl IUIAutomationPropertyChangedEventHandler_Impl for Changed_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _: Option<&IUIAutomationElement>,
        _: UIA_PROPERTY_ID,
        _: &VARIANT,
    ) -> Result<()> {
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
}

impl IUIAutomationFocusChangedEventHandler_Impl for Changed_Impl {
    fn HandleFocusChangedEvent(&self, _: Option<&IUIAutomationElement>) -> Result<()> {
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
}

impl IUIAutomationTextEditTextChangedEventHandler_Impl for Changed_Impl {
    fn HandleTextEditTextChangedEvent(
        &self,
        _: Option<&IUIAutomationElement>,
        _: TextEditChangeType,
        _: *const windows::Win32::System::Com::SAFEARRAY,
    ) -> Result<()> {
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
}

pub(super) fn spawn_edit_watcher(
    text: String,
    lifetime: Duration,
    target: crate::selection::SelectionInsertionTarget,
    callback: Callback,
    on_end: Box<dyn Fn() + Send + Sync>,
) -> Option<Arc<AtomicBool>> {
    if text.trim().is_empty() {
        return None;
    }
    static WORKER: OnceLock<Option<mpsc::Sender<Request>>> = OnceLock::new();
    let worker = WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Request>();
            std::thread::Builder::new()
                .name("vocab-uia".into())
                .spawn(move || unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return;
                    }
                    while let Ok(request) = rx.recv() {
                        if !request.stop.load(Ordering::Acquire) {
                            let _ = observe(&request);
                        }
                        (request.on_end)();
                    }
                    CoUninitialize();
                })
                .ok()
                .map(|_| tx)
        })
        .as_ref()?;
    let stop = Arc::new(AtomicBool::new(false));
    worker
        .send(Request {
            text,
            lifetime,
            target,
            on_end,
            window: unsafe { GetForegroundWindow().0 as isize },
            stop: stop.clone(),
            callback,
        })
        .ok()?;
    Some(stop)
}

const BLOCKED_PROCESS_NAME_FRAGMENTS: &[&str] = &[
    "keepass",
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "windowsterminal",
    "powershell",
    "pwsh",
    "cmd.exe",
    "conhost",
    "mintty",
    "wezterm",
    "alacritty",
    "putty",
];

pub(crate) fn is_blocked_process_name(executable_name: &str) -> bool {
    let lowered = executable_name.to_lowercase();
    BLOCKED_PROCESS_NAME_FRAGMENTS
        .iter()
        .any(|blocked| lowered.contains(blocked))
}

unsafe fn allowed_process(element: &IUIAutomationElement) -> Result<bool> {
    let pid = element.CurrentProcessId()? as u32;
    if pid == std::process::id() {
        return Ok(false);
    }
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let result = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(buffer.as_mut_ptr()),
        &mut len,
    );
    let _ = CloseHandle(process);
    result?;
    let path = String::from_utf16_lossy(&buffer[..len as usize]);
    let name = path.rsplit(['/', '\\']).next().unwrap_or("");
    Ok(!is_blocked_process_name(name))
}

unsafe fn read_text(element: &IUIAutomationElement) -> Result<String> {
    if element.CurrentIsPassword()?.as_bool() {
        return Err(windows::core::Error::from_win32());
    }
    let text = if let Ok(pattern) =
        element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
    {
        pattern
            .DocumentRange()?
            .GetText((ObservedInsertion::MAX_DOCUMENT_UTF16 + 1) as i32)?
            .to_string()
    } else {
        element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?
            .CurrentValue()?
            .to_string()
    };
    if text.encode_utf16().count() > ObservedInsertion::MAX_DOCUMENT_UTF16 {
        return Err(windows::core::Error::from_win32());
    }
    Ok(text)
}

fn physical_rect(rect: windows::Win32::Foundation::RECT) -> Option<Rect> {
    let rect = Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    rect.valid().then_some(rect)
}

unsafe fn caret_screen_rect(element: &IUIAutomationElement) -> Option<Rect> {
    use windows::Win32::System::Ole::{
        SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
    };
    let CaretLookup::Found(range, _) = find_caret_range(element) else {
        return None;
    };
    let array = range.GetBoundingRectangles().ok()?;
    if array.is_null() {
        return None;
    }
    let rect = (|| {
        let first = SafeArrayGetLBound(array, 1).ok()?;
        let last = SafeArrayGetUBound(array, 1).ok()?;
        if last.checked_sub(first)? != 3 {
            return None;
        }
        let mut values = [0.0f64; 4];
        for (offset, value) in values.iter_mut().enumerate() {
            let index = first + offset as i32;
            SafeArrayGetElement(array, &index, value as *mut f64 as *mut _).ok()?;
        }
        Rect::from_xywh(values[0], values[1], values[2], values[3])
    })();
    let _ = SafeArrayDestroy(array);
    rect
}

unsafe fn capture_placement(
    element: &IUIAutomationElement,
    window: HWND,
) -> Option<AnchorSnapshot> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, GetWindowThreadProcessId};
    let mut window_rect = RECT::default();
    GetWindowRect(window, &mut window_rect).ok()?;
    let window_rect = physical_rect(window_rect)?;
    let mut process_id = 0;
    GetWindowThreadProcessId(window, Some(&mut process_id));
    if process_id == 0 {
        return None;
    }
    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let screen_rect = GetMonitorInfoW(monitor, &mut info)
        .as_bool()
        .then(|| physical_rect(info.rcMonitor))
        .flatten();
    let anchor = if element
        .CurrentIsOffscreen()
        .map(|value| value.as_bool())
        .unwrap_or(true)
    {
        None
    } else {
        caret_screen_rect(element).or_else(|| {
            let rect = physical_rect(element.CurrentBoundingRectangle().ok()?)?;
            let screen = screen_rect?;
            let width = i64::from(rect.right) - i64::from(rect.left);
            let height = i64::from(rect.bottom) - i64::from(rect.top);
            (width > 0 && height * 2 < i64::from(screen.bottom) - i64::from(screen.top))
                .then_some(rect)
        })
    };
    Some(AnchorSnapshot {
        window: window.0 as usize,
        process_id,
        window_rect,
        anchor,
        screen_rect,
        captured_at: Instant::now(),
    })
}

unsafe fn composition_blocks(element: &IUIAutomationElement) -> bool {
    match element.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId) {
        Ok(pattern) => match pattern.GetActiveComposition() {
            Ok(_) => true,
            Err(error) => error.code().0 != 0,
        },
        Err(error) => error.code().0 != 0 && error.code().0 as u32 != UIA_E_NOTSUPPORTED,
    }
}

unsafe fn observe(request: &Request) -> Result<()> {
    if !crate::selection::selection_insertion_target_is_current(&request.target) {
        return Ok(());
    }
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    let timeouts: IUIAutomation2 = uia.cast()?;
    timeouts.SetConnectionTimeout(200)?;
    timeouts.SetTransactionTimeout(200)?;
    let element = uia.GetFocusedElement()?;
    if element.CurrentIsPassword()?.as_bool() || !allowed_process(&element)? {
        return Ok(());
    }
    let target_is_current = || {
        !request.stop.load(Ordering::Acquire)
            && crate::selection::selection_insertion_target_is_current(&request.target)
            && GetForegroundWindow() == HWND(request.window as *mut _)
    };
    let active = || -> Result<bool> {
        Ok(target_is_current()
            && !element.CurrentIsPassword()?.as_bool()
            && uia
                .CompareElements(&element, &uia.GetFocusedElement()?)?
                .as_bool())
    };
    let started = Instant::now();
    let mut anchor = loop {
        if !active()? || started.elapsed() >= Duration::from_secs(1) {
            return Ok(());
        }
        if let Some(anchor) = ObservedInsertion::new(read_text(&element)?, &request.text) {
            break anchor;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let dirty = Arc::new(AtomicBool::new(true));
    let handler: IUIAutomationEventHandler = Changed {
        dirty: dirty.clone(),
    }
    .into();
    let property: IUIAutomationPropertyChangedEventHandler = handler.cast()?;
    let focus: IUIAutomationFocusChangedEventHandler = handler.cast()?;
    let finalized: IUIAutomationTextEditTextChangedEventHandler = handler.cast()?;
    let text_edit_uia: IUIAutomation3 = uia.cast()?;
    uia.AddFocusChangedEventHandler(None, &focus)?;
    let text_registered = uia
        .AddAutomationEventHandler(
            UIA_Text_TextChangedEventId,
            &element,
            TreeScope_Element,
            None,
            &handler,
        )
        .is_ok();
    let value_registered = uia
        .AddPropertyChangedEventHandlerNativeArray(
            &element,
            TreeScope_Element,
            None,
            &property,
            &[UIA_ValueValuePropertyId],
        )
        .is_ok();
    let finalized_registered = text_edit_uia
        .AddTextEditTextChangedEventHandler(
            &element,
            TreeScope_Element,
            TextEditChangeType_CompositionFinalized,
            None,
            &finalized,
        )
        .is_ok();
    let result = (|| -> Result<()> {
        if !has_edit_events(text_registered, value_registered, finalized_registered) {
            return Ok(());
        }
        let mut settle = EditSettle::new(Instant::now());
        while started.elapsed() < request.lifetime && active()? {
            if dirty.swap(false, Ordering::AcqRel) {
                settle.mark_changed(Instant::now());
            }
            if settle.should_probe() {
                let composing = composition_blocks(&element);
                settle.observe_composition(composing, Instant::now());
            }
            if settle.ready(Instant::now()) && !dirty.load(Ordering::Acquire) && active()? {
                let current = read_text(&element)?;
                let composing = composition_blocks(&element);
                settle.observe_composition(composing, Instant::now());
                if started.elapsed() >= request.lifetime || !active()? {
                    break;
                }
                if settle.ready(Instant::now())
                    && !dirty.load(Ordering::Acquire)
                    && settle.confirm_snapshot(&current, &read_text(&element)?, Instant::now())
                    && !dirty.load(Ordering::Acquire)
                {
                    settle.clear();
                    if !anchor.observe(&current, |edit| {
                        let snapshot = capture_placement(&element, HWND(request.window as *mut _));
                        can_publish(
                            || active().unwrap_or(false),
                            || {
                                let composing = composition_blocks(&element);
                                settle.observe_composition(composing, Instant::now());
                                composing
                            },
                            || {
                                target_is_current()
                                    && started.elapsed() < request.lifetime
                                    && !dirty.load(Ordering::Acquire)
                            },
                        ) && (request.callback)(edit, snapshot)
                    }) {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    })();
    if text_registered {
        let _ = uia.RemoveAutomationEventHandler(UIA_Text_TextChangedEventId, &element, &handler);
    }
    if value_registered {
        let _ = uia.RemovePropertyChangedEventHandler(&element, &property);
    }
    if finalized_registered {
        let _ = text_edit_uia.RemoveTextEditTextChangedEventHandler(&element, &finalized);
    }
    let _ = uia.RemoveFocusChangedEventHandler(&focus);
    result
}

enum CaretLookup {
    Found(IUIAutomationTextRange, &'static str),
    NonCollapsedSelection,
    Unavailable(&'static str),
}

unsafe fn find_caret_range(element: &IUIAutomationElement) -> CaretLookup {
    if let Ok(pattern2) =
        element.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
    {
        let mut is_active = BOOL(0);
        match pattern2.GetCaretRange(&mut is_active) {
            Ok(range) if is_active.as_bool() => return CaretLookup::Found(range, "textPattern2"),
            Ok(_) => return CaretLookup::Unavailable("caret is not active"),
            Err(_) => {}
        }
    }

    let Ok(pattern) = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
    else {
        let has_value_only = element
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .is_ok();
        return CaretLookup::Unavailable(if has_value_only {
            "focused control exposes value but no caret text range"
        } else {
            "no caret-capable text pattern on focused element"
        });
    };
    let Ok(selection) = pattern.GetSelection() else {
        return CaretLookup::Unavailable("GetSelection failed");
    };
    let Ok(count) = selection.Length() else {
        return CaretLookup::Unavailable("selection length unavailable");
    };
    if count != 1 {
        return CaretLookup::Unavailable("no single caret-equivalent selection range");
    }
    let Ok(range) = selection.GetElement(0) else {
        return CaretLookup::Unavailable("selection range unavailable");
    };
    match range.CompareEndpoints(
        TextPatternRangeEndpoint_Start,
        &range,
        TextPatternRangeEndpoint_End,
    ) {
        Ok(0) => CaretLookup::Found(range, "textPattern"),
        Ok(_) => CaretLookup::NonCollapsedSelection,
        Err(_) => CaretLookup::Unavailable("selection endpoint comparison failed"),
    }
}

struct RangeText {
    text: String,
    moved: i32,
}

fn cursor_read_plan(budget_chars: usize) -> Option<(i32, i32, i32)> {
    let budget_chars = budget_chars.min(super::MAX_BUDGET_CHARS);
    let over_fetch = budget_chars.checked_mul(2)?.max(1);
    let over_fetch = i32::try_from(over_fetch).ok()?;
    let text_cap = over_fetch.checked_mul(2)?.checked_add(64)?;
    Some((over_fetch, over_fetch, text_cap))
}

unsafe fn read_range_side(
    caret: &IUIAutomationTextRange,
    endpoint: TextPatternRangeEndpoint,
    requested: i32,
    text_cap: i32,
    before: bool,
) -> std::result::Result<RangeText, &'static str> {
    let range = caret.Clone().map_err(|_| "caret range clone failed")?;
    let moved = range
        .MoveEndpointByUnit(endpoint, TextUnit_Character, requested)
        .map_err(|_| "caret range movement failed")?;
    if (before && (moved > 0 || moved < requested)) || (!before && (moved < 0 || moved > requested))
    {
        return Err("caret range movement was inconsistent");
    }

    let start_to_caret = range
        .CompareEndpoints(
            TextPatternRangeEndpoint_Start,
            caret,
            TextPatternRangeEndpoint_Start,
        )
        .map_err(|_| "caret range start comparison failed")?;
    let end_to_caret = range
        .CompareEndpoints(
            TextPatternRangeEndpoint_End,
            caret,
            TextPatternRangeEndpoint_End,
        )
        .map_err(|_| "caret range end comparison failed")?;
    if (before && (start_to_caret > 0 || end_to_caret != 0))
        || (!before && (start_to_caret != 0 || end_to_caret < 0))
    {
        return Err("caret range endpoints were inconsistent");
    }

    let text = range
        .GetText(text_cap)
        .map_err(|_| "caret range text unavailable")?;
    let text = super::uia_text::decode_bounded_utf16(text.as_wide(), text_cap as usize)?;
    Ok(RangeText { text, moved })
}

unsafe fn read_document(element: &IUIAutomationElement, budget_chars: usize) -> super::ReadOutcome {
    let (caret, source) = match find_caret_range(element) {
        CaretLookup::Found(range, source) => (range, source),
        CaretLookup::NonCollapsedSelection => {
            return super::ReadOutcome::Unavailable("non-collapsed selection")
        }
        CaretLookup::Unavailable(reason) => return super::ReadOutcome::Unavailable(reason),
    };
    let budget_chars = budget_chars.min(super::MAX_BUDGET_CHARS);
    let Some((before_want, after_want, text_cap)) = cursor_read_plan(budget_chars) else {
        return super::ReadOutcome::Unavailable("cursor context budget is out of range");
    };

    let before = match read_range_side(
        &caret,
        TextPatternRangeEndpoint_Start,
        -before_want,
        text_cap,
        true,
    ) {
        Ok(side) => side,
        Err(reason) => return super::ReadOutcome::Unavailable(reason),
    };
    let after = match read_range_side(
        &caret,
        TextPatternRangeEndpoint_End,
        after_want,
        text_cap,
        false,
    ) {
        Ok(side) => side,
        Err(reason) => return super::ReadOutcome::Unavailable(reason),
    };

    log::debug!(
        "[cursor-context] source={source} before_want={before_want} before_moved={} before_chars={} after_want={after_want} after_moved={} after_chars={}",
        before.moved,
        before.text.chars().count(),
        after.moved,
        after.text.chars().count(),
    );

    let mut text = before.text;
    let cursor = text.chars().count();
    text.push_str(&after.text);

    super::ReadOutcome::Window(super::window_around_cursor(&text, cursor, budget_chars))
}

pub(super) fn read_around_cursor_blocking(
    budget_chars: usize,
    target: Option<crate::selection::SelectionInsertionTarget>,
) -> super::ReadOutcome {
    if let Some(target) = target.as_ref() {
        if !crate::selection::selection_insertion_target_is_current(target) {
            return super::ReadOutcome::Unavailable("insertion target changed before capture");
        }
    }

    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return super::ReadOutcome::Unavailable("COM initialization failed");
        }
        struct ComGuard;
        impl Drop for ComGuard {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _com = ComGuard;

        let outcome = (|| -> Result<super::ReadOutcome> {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let timeouts: IUIAutomation2 = uia.cast()?;
            timeouts.SetConnectionTimeout(200)?;
            timeouts.SetTransactionTimeout(200)?;

            let initial_window = GetForegroundWindow();
            let element = uia.GetFocusedElement()?;
            if let Some(target) = target.as_ref() {
                if !crate::selection::selection_insertion_target_is_current(target) {
                    return Ok(super::ReadOutcome::Unavailable(
                        "insertion target changed before UIA read",
                    ));
                }
            }

            if element.CurrentIsPassword()?.as_bool() {
                return Ok(super::ReadOutcome::Blocked(
                    super::BlockReason::SecureTextField,
                ));
            }
            if !allowed_process(&element)? {
                return Ok(super::ReadOutcome::Blocked(super::BlockReason::BlockedApp));
            }

            let outcome = read_document(&element, budget_chars);
            if !matches!(outcome, super::ReadOutcome::Window(_)) {
                return Ok(outcome);
            }

            if GetForegroundWindow() != initial_window
                || !uia
                    .CompareElements(&element, &uia.GetFocusedElement()?)?
                    .as_bool()
            {
                return Ok(super::ReadOutcome::Unavailable(
                    "focus changed during capture",
                ));
            }
            if let Some(target) = target.as_ref() {
                if !crate::selection::selection_insertion_target_is_current(target) {
                    return Ok(super::ReadOutcome::Unavailable(
                        "insertion target changed during capture",
                    ));
                }
            }

            Ok(outcome)
        })();

        outcome.unwrap_or(super::ReadOutcome::Unavailable("UIA call failed"))
    }
}

#[cfg(test)]
mod cursor_context_tests {
    use super::*;

    #[test]
    fn cursor_read_plan_is_bounded_and_overfetches_both_sides() {
        assert_eq!(cursor_read_plan(600), Some((1200, 1200, 2464)));
        assert_eq!(cursor_read_plan(usize::MAX), Some((8000, 8000, 16064)));
    }

    #[test]
    fn password_managers_and_terminals_are_blocked_by_name() {
        for name in [
            "KeePassXC.exe",
            "1Password.exe",
            "Bitwarden.exe",
            "powershell.exe",
            "WindowsTerminal.exe",
            "cmd.exe",
            "conhost.exe",
        ] {
            assert!(is_blocked_process_name(name), "{name} should be blocked");
        }
    }

    #[test]
    fn ordinary_editors_are_not_blocked_by_name() {
        for name in ["notepad.exe", "WINWORD.EXE", "Code.exe", "chrome.exe"] {
            assert!(
                !is_blocked_process_name(name),
                "{name} should not be blocked"
            );
        }
    }

    #[test]
    fn a_name_that_merely_contains_a_blocked_fragment_is_still_blocked() {
        assert!(is_blocked_process_name("1password-updater.exe"));
    }
}
