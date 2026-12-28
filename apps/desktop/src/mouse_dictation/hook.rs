use super::handle_button;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    HC_ACTION, HHOOK, LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSLLHOOKSTRUCT, PM_NOREMOVE,
    WH_MOUSE_LL, WM_QUIT, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1, XBUTTON2,
};

const _: () = {
    assert!(openless_windows::input_events::LLMHF_INJECTED == LLMHF_INJECTED);
    assert!(openless_windows::input_events::LLMHF_LOWER_IL_INJECTED == LLMHF_LOWER_IL_INJECTED);
};

pub struct HookThread {
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HookThread {
    pub fn start() -> Result<Self, String> {
        Self::start_with_install(|| unsafe {
            SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0)
                .map_err(|error| format!("mouse hook install failed: {error}"))
        })
    }

    fn start_with_install(
        install: impl FnOnce() -> Result<HHOOK, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(0);
        let thread = std::thread::Builder::new()
            .name("openless-mouse-hook".into())
            .spawn(move || unsafe {
                let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let hook = match install() {
                    Ok(hook) => hook,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
                if ready_tx.send(Ok(GetCurrentThreadId())).is_ok() {
                    while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0)
                        .0
                        > 0
                    {
                        let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                        let _ = windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
                    }
                }
                let _ = UnhookWindowsHookEx(hook);
            })
            .map_err(|e| format!("spawn mouse hook thread: {e}"))?;
        let thread_id = ready_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .map_err(|error| format!("mouse hook startup failed: {error}"))??;
        Ok(Self {
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for HookThread {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if !thread.is_finished() {
            if let Err(error) =
                unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
            {
                log::error!("[mouse-dictation] stop hook failed: {error}");
                return;
            }
        }
        if thread.join().is_err() {
            log::error!("[mouse-dictation] hook thread panicked");
        }
    }
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION as i32 && lparam.0 != 0 {
        let mouse = std::ptr::read(lparam.0 as *const MSLLHOOKSTRUCT);
        if openless_windows::input_events::is_injected_mouse_flags(mouse.flags) {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        let msg = wparam.0 as u32;
        if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP) {
            let hi = ((mouse.mouseData >> 16) & 0xFFFF) as u16;
            let button = if hi == XBUTTON1 {
                4
            } else if hi == XBUTTON2 {
                5
            } else {
                return CallNextHookEx(None, code, wparam, lparam);
            };
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            let held = |vk| unsafe { GetAsyncKeyState(vk) < 0 };
            let modifiers = [held(0x11), held(0x12), held(0x10), held(0x5B) || held(0x5C)];
            if handle_button(button, msg == WM_XBUTTONDOWN, modifiers) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
