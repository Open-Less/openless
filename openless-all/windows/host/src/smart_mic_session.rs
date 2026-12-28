//! An invisible top-level window receives power broadcasts and WTS events on
//! the stream owner thread. Message-only windows miss WM_POWERBROADCAST.
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
    UI::WindowsAndMessaging::*,
};

use super::RecorderError;

const CLASS: *const u16 = windows_sys::core::w!("OpenLessSmartMicSession");

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, event: WPARAM, data: LPARAM) -> LRESULT {
    match (msg, event as u32) {
        (
            WM_WTSSESSION_CHANGE,
            WTS_SESSION_LOCK | WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT,
        )
        | (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            // This window uses GWLP_USERDATA only as a sticky boolean.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            1
        }
        _ => DefWindowProcW(hwnd, msg, event, data),
    }
}

pub(super) struct Watch(HWND);

impl Watch {
    pub(super) fn new() -> Result<Self, RecorderError> {
        unsafe {
            let instance = GetModuleHandleW(null());
            // Registration is process-wide and may already exist after an earlier capture.
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(on_message),
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                0,
                CLASS,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() || WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0
            {
                let err = std::io::Error::last_os_error();
                if !hwnd.is_null() {
                    DestroyWindow(hwnd);
                }
                return Err(RecorderError::EngineFailed(format!(
                    "monitor login session: {err}"
                )));
            }
            let watch = Self(hwnd);
            // Subscribe first, then take a snapshot to cover captures requested
            // while already locked as well as a lock racing this registration.
            let mut buffer = null_mut();
            let mut size = 0;
            if WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut buffer,
                &mut size,
            ) == 0
            {
                return Err(RecorderError::EngineFailed(format!(
                    "read login session: {}",
                    std::io::Error::last_os_error()
                )));
            }
            let active = if !buffer.is_null() && size as usize >= size_of::<WTSINFOEXW>() {
                let info = &*buffer.cast::<WTSINFOEXW>();
                info.Level == 1
                    && info.Data.WTSInfoExLevel1.SessionState == WTSActive
                    && info.Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_UNLOCK
            } else {
                false
            };
            WTSFreeMemory(buffer.cast());
            if !active {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            }
            Ok(watch)
        }
    }

    pub(super) fn interrupted(&self) -> bool {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, self.0, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            GetWindowLongPtrW(self.0, GWLP_USERDATA) != 0
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            WTSUnRegisterSessionNotification(self.0);
            DestroyWindow(self.0);
        }
    }
}
