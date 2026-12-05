use std::{io, mem::size_of, ptr::null_mut};

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute},
        Gdi::{
            GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromWindow,
        },
    },
    System::Threading::GetCurrentProcessId,
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
            MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
        },
        Input::{
            Ime::{ImmAssociateContextEx, ImmIsIME},
            KeyboardAndMouse::{
                GetAsyncKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VK_CONTROL, VK_LWIN, VK_MENU,
                VK_RWIN, VK_SHIFT,
            },
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

use super::OVERLAY_SIZE;
use crate::keyboard_layout::{self, KeyboardLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    window: usize,
    focus: usize,
    process: u32,
    thread: u32,
}

pub enum InsertAttempt {
    Sent,
    ModifiersHeld,
    Blocked(String),
}

impl Target {
    pub fn capture() -> Option<Self> {
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() {
                return None;
            }
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(0, &mut info) == 0
                || info.hwndFocus.is_null()
                || info.flags
                    & (GUI_INMENUMODE | GUI_SYSTEMMENUMODE | GUI_POPUPMENUMODE | GUI_INMOVESIZE)
                    != 0
            {
                return None;
            }
            // An application frame can host a focused control from a different UI thread.
            let mut process = 0;
            let thread = GetWindowThreadProcessId(info.hwndFocus, &mut process);
            if thread == 0 || process == GetCurrentProcessId() || GetForegroundWindow() != window {
                return None;
            }
            Some(Self {
                window: window as usize,
                focus: info.hwndFocus as usize,
                process,
                thread,
            })
        }
    }

    pub fn insert(self, text: &str) -> InsertAttempt {
        if Self::capture() != Some(self) {
            return InsertAttempt::Blocked("输入目标已改变".into());
        }
        if modifiers_held() {
            return InsertAttempt::ModifiersHeld;
        }
        let inputs: Vec<_> = text
            .encode_utf16()
            .flat_map(|unit| {
                [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wScan: unit,
                            dwFlags: flags,
                            ..Default::default()
                        },
                    },
                })
            })
            .collect();
        let hkl = unsafe { GetKeyboardLayout(self.thread) };
        let layout = keyboard_layout::classify(hkl as u32, || unsafe { ImmIsIME(hkl) != 0 });
        let layout_details = format!(
            "writeback layout focus_thread={} hkl={:#010x} classification={layout:?}",
            self.thread, hkl as u32
        );
        match layout {
            KeyboardLayout::Keyboard => {}
            KeyboardLayout::Ime => {
                super::log(&layout_details);
                return InsertAttempt::Blocked(
                    "检测到输入法 · 请先确认候选文字并切换到英文键盘".into(),
                );
            }
            KeyboardLayout::Unknown => {
                super::log(&layout_details);
                return InsertAttempt::Blocked("无法确认目标键盘布局".into());
            }
        }
        if Self::capture() != Some(self) {
            return InsertAttempt::Blocked("输入目标已改变".into());
        }
        if unsafe { GetKeyboardLayout(self.thread) } != hkl {
            return InsertAttempt::Blocked("目标键盘布局已改变".into());
        }
        if modifiers_held() {
            return InsertAttempt::ModifiersHeld;
        }
        let count = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };
        super::log(&layout_details);
        super::log(&format!(
            "writeback SendInput accepted={count}/{}",
            inputs.len()
        ));
        if count as usize == inputs.len() {
            InsertAttempt::Sent
        } else {
            InsertAttempt::Blocked(format!("系统仅接收 {count}/{} 个输入事件", inputs.len()))
        }
    }
}

fn modifiers_held() -> bool {
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 })
}

pub struct NativeOverlay(HWND);

impl NativeOverlay {
    pub fn new(window: &Window) -> Result<Self, String> {
        let handle = HasWindowHandle::window_handle(window).map_err(|error| error.to_string())?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("GPUI did not expose a Win32 window".into());
        };
        let hwnd = handle.hwnd.get() as HWND;
        unsafe {
            if SetWindowSubclass(hwnd, Some(overlay_proc), 1, 0) == 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(hwnd, GWL_EXSTYLE, overlay_style(style) as i32);
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE == 0 {
                return Err("WS_EX_NOACTIVATE was not applied".into());
            }
            SetWindowLongW(hwnd, GWL_STYLE, WS_POPUP as i32);
            // The popup has no editable controls and needs no IME context of its own.
            if ImmAssociateContextEx(hwnd, null_mut(), 0) == 0 {
                super::log("could not detach the capsule's IME context");
            }
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&DWMWA_COLOR_NONE as *const u32).cast(),
                size_of::<u32>() as u32,
            );
        }
        Ok(Self(hwnd))
    }

    pub fn set_passthrough(&self, enabled: bool) -> Result<(), String> {
        unsafe {
            let previous = GetWindowLongW(self.0, GWL_EXSTYLE) as u32;
            // Layered hit-testing with WS_EX_TRANSPARENT spans other applications.
            let mask = WS_EX_LAYERED | WS_EX_TRANSPARENT;
            let style = if enabled {
                previous | mask
            } else {
                previous & !mask
            };
            if style == previous {
                return Ok(());
            }
            SetWindowLongW(self.0, GWL_EXSTYLE, style as i32);
            if (GetWindowLongW(self.0, GWL_EXSTYLE) as u32 & mask) != (style & mask) {
                return Err("无法更新悬浮窗命中样式".into());
            }
            if enabled && SetLayeredWindowAttributes(self.0, 0, 255, LWA_ALPHA) == 0 {
                let error = io::Error::last_os_error();
                SetWindowLongW(self.0, GWL_EXSTYLE, previous as i32);
                return Err(error.to_string());
            }
        }
        Ok(())
    }

    pub fn show(&self, target: Option<Target>) -> Result<(), String> {
        unsafe {
            let reference =
                target.map_or_else(|| GetForegroundWindow(), |target| target.window as HWND);
            let monitor = MonitorFromWindow(reference, MONITOR_DEFAULTTONEAREST);
            let mut monitor_info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut monitor_info) == 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            let (mut dpi_x, mut dpi_y) = (96, 96);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) < 0 {
                dpi_x = GetDpiForWindow(self.0).max(96);
                dpi_y = dpi_x;
            }
            let width = (OVERLAY_SIZE.0 * dpi_x as f32 / 96.).round() as i32;
            let height = (OVERLAY_SIZE.1 * dpi_y as f32 / 96.).round() as i32;
            let work = monitor_info.rcWork;
            let x = work.left + (work.right - work.left - width) / 2;
            let y = work.bottom - height - (24 * dpi_y / 96) as i32;
            if SetWindowPos(
                self.0,
                HWND_TOPMOST,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(io::Error::last_os_error().to_string());
            }
            ShowWindow(self.0, SW_SHOWNA);
            if IsWindowVisible(self.0) == 0 {
                return Err("系统悬浮窗仍处于隐藏状态".into());
            }
            super::log(&format!(
                "overlay shown at ({x},{y}) physical={width}x{height} dpi={dpi_x}x{dpi_y} native_visible=true"
            ));
        }
        Ok(())
    }

    pub fn request_paint(&self) {
        unsafe {
            InvalidateRect(self.0, std::ptr::null(), 0);
        }
    }

    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }
}

fn overlay_style(style: u32) -> u32 {
    (style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE => {
                let style = &mut *(lparam as *mut STYLESTRUCT);
                style.styleNew = overlay_style(style.styleNew);
            }
            WM_NCHITTEST => {
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0 {
                    return HTTRANSPARENT as LRESULT;
                }
                let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
                let mut bounds = RECT::default();
                if GetWindowRect(hwnd, &mut bounds) != 0 {
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
                    let width = (bounds.right - bounds.left) as f32 / scale;
                    let height = (bounds.bottom - bounds.top) as f32 / scale;
                    let local_x = (x - bounds.left) as f32 / scale;
                    let local_y = (y - bounds.top) as f32 / scale;
                    let half_height = 21.;
                    let center_x =
                        local_x.clamp(7. + half_height, width.max(56.) - 7. - half_height);
                    if (local_x - center_x).powi(2) + (local_y - height / 2.).powi(2)
                        > half_height.powi(2)
                    {
                        return HTTRANSPARENT as LRESULT;
                    }
                    return HTCLIENT as LRESULT;
                }
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(overlay_proc), id);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

pub fn enable_per_monitor_dpi() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn message_box(error: &str) {
    let text: Vec<_> = error.encode_utf16().chain([0]).collect();
    let title: Vec<_> = crate::TITLE.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
