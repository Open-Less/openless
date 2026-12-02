use std::sync::mpsc::{self, Receiver};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    System::Threading::GetCurrentProcessId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0,
            INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOD_ALT, MOD_CONTROL,
            MOD_NOREPEAT, VIRTUAL_KEY,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

fn hwnd(raw: usize) -> HWND {
    HWND(raw as *mut _)
}
pub fn foreground() -> usize {
    unsafe { GetForegroundWindow().0 as usize }
}
pub fn external(raw: usize) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd(raw), Some(&mut pid));
        raw != 0 && IsWindow(hwnd(raw)).as_bool() && pid != GetCurrentProcessId()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub window: usize,
    pub focus: usize,
    pub process: u32,
    pub thread: u32,
}

pub fn capture() -> Option<Target> {
    let window = foreground();
    if !external(window) {
        return None;
    }
    unsafe {
        let mut process = 0;
        let thread = GetWindowThreadProcessId(hwnd(window), Some(&mut process));
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut info).ok()?;
        if info.hwndFocus.0.is_null() {
            return None;
        }
        Some(Target {
            window,
            focus: info.hwndFocus.0 as usize,
            process,
            thread,
        })
    }
}

/// Never restore focus or overwrite the clipboard. SendInput acceptance does not
/// prove that a particular editor consumed the text; the harness checks that too.
pub fn insert(target: Target, text: &str) -> Result<(), String> {
    if capture() != Some(target) {
        return Err("Target changed; result kept in history / 目标已改变，结果保留在历史中".into());
    }
    if text.is_empty() {
        return Err("Empty mock text / 模拟文本为空".into());
    }
    if unsafe {
        [0x10, 0x11, 0x12, 0x5B, 0x5C]
            .iter()
            .any(|key| GetAsyncKeyState(*key) < 0)
    } {
        return Err(
            "Release modifier keys; result kept in history / 请松开修饰键，结果保留在历史中".into(),
        );
    }
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
    }
    let count = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if count as usize != inputs.len() {
        return Err(format!(
            "SendInput inserted {count}/{} events (check target elevation)",
            inputs.len()
        ));
    }
    Ok(())
}

pub fn configure_overlay(raw: usize) -> Result<(), String> {
    let window = hwnd(raw);
    unsafe {
        if !SetWindowSubclass(window, Some(overlay_proc), 1, 0).as_bool() {
            return Err("SetWindowSubclass failed".into());
        }
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(
            window,
            GWL_EXSTYLE,
            (style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize)
                & !(WS_EX_APPWINDOW.0 as isize),
        );
        let actual = GetWindowLongPtrW(window, GWL_EXSTYLE);
        if actual & WS_EX_NOACTIVATE.0 as isize == 0 || actual & WS_EX_APPWINDOW.0 as isize != 0 {
            return Err("Overlay style verification failed".into());
        }
    }
    Ok(())
}

pub fn show_overlay(raw: usize, target: usize) -> Result<(), String> {
    unsafe {
        let monitor = windows::Win32::Graphics::Gdi::MonitorFromWindow(
            hwnd(target),
            windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
        );
        let mut info = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        if !windows::Win32::Graphics::Gdi::GetMonitorInfoW(monitor, &mut info).as_bool() {
            return Err("GetMonitorInfo failed".into());
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd(raw), &mut rect).map_err(|e| e.to_string())?;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let work = info.rcWork;
        SetWindowPos(
            hwnd(raw),
            HWND_TOPMOST,
            work.left + (work.right - work.left - width) / 2,
            work.bottom - height - 32,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub fn hide(raw: usize) {
    unsafe {
        let _ = ShowWindow(hwnd(raw), SW_HIDE);
    }
}

unsafe extern "system" fn overlay_proc(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if message == WM_STYLECHANGING && w.0 as i32 == GWL_EXSTYLE.0 {
        let styles = &mut *(l.0 as *mut STYLESTRUCT);
        styles.styleNew =
            (styles.styleNew | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(window, Some(overlay_proc), id);
    }
    DefSubclassProc(window, message, w, l)
}

#[derive(Debug)]
pub enum NativeEvent {
    Hotkey(i32, Option<Target>),
    Ready,
    Error(String),
}
pub struct Hotkeys {
    pub events: Receiver<NativeEvent>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Hotkeys {
    pub fn new() -> Self {
        let (send, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = std::thread::spawn(move || unsafe {
            let mut registered = Vec::new();
            // Ctrl+Alt+F8 dictation, F9 cancel, F10 interactive Ask, F11 rewrite.
            for (id, key) in [(8, 0x77), (9, 0x78), (10, 0x79), (11, 0x7A)] {
                match RegisterHotKey(None, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key) {
                    Ok(()) => registered.push(id),
                    Err(e) => {
                        let _ = send.send(NativeEvent::Error(format!("Hotkey {id}: {e}")));
                    }
                }
            }
            if registered.len() == 4 {
                let _ = send.send(NativeEvent::Ready);
            }
            let mut message = MSG::default();
            while !stopped.load(Ordering::Relaxed) {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_HOTKEY {
                        let _ = send.send(NativeEvent::Hotkey(message.wParam.0 as i32, capture()));
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            for id in registered {
                let _ = UnregisterHotKey(None, id);
            }
        });
        Self {
            events,
            stop,
            worker: Some(worker),
        }
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
