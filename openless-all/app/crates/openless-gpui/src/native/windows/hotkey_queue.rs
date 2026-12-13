use windows::core::w;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, PostMessageW, RegisterClassW, HWND_MESSAGE,
        WM_APP, WNDCLASSW,
    },
};

// RegisterHotKey must run on the thread which owns the manager's window.
// Only a wake-up crosses the message queue. The handler reads current Core state.
const REFRESH: u32 = WM_APP + 1;

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == REFRESH {
        if std::panic::catch_unwind(super::refresh).is_err() {
            log::error!("hotkey refresh panicked");
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, message, w, l)
}

pub(super) struct Queue(HWND);
impl Queue {
    pub(super) fn new() -> anyhow::Result<Self> {
        let name = w!("OpenLess.NativeHotkeyQueue");
        static CLASS: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
        let atom = CLASS.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                lpszClassName: name,
                lpfnWndProc: Some(window_proc),
                ..Default::default()
            })
        });
        anyhow::ensure!(
            *atom != 0,
            "register hotkey dispatch window: {}",
            std::io::Error::last_os_error()
        );
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                name,
                name,
                Default::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )?
        };
        Ok(Self(window))
    }

    pub(super) fn notifier(&self) -> impl Fn() + Send + 'static {
        let HWND(handle) = self.0;
        let address = handle as usize;
        move || unsafe {
            if let Err(error) = PostMessageW(HWND(address as _), REFRESH, WPARAM(0), LPARAM(0)) {
                log::warn!("hotkey refresh failed: {error}");
            }
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
