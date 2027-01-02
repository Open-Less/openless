use openless_dictation_contract::HostError;
use openless_lifecycle_contract::{PlatformError, Window, WindowAction};
use openless_os_common::{
    Input, Shell, UiEffect, UiRequest, notification_text, physical_key, tray_intent, tray_status,
};
use std::{
    ffi::{CString, c_char},
    sync::OnceLock,
};

unsafe extern "C" {
    fn ol_tap(enabled: bool) -> bool;
    fn ol_window(number: isize, action: i32, floating: bool) -> bool;
    fn ol_tray(text: *const c_char) -> bool;
    fn ol_notify(body: *const c_char) -> bool;
}

pub fn input() -> &'static Input {
    static INPUT: OnceLock<Input> = OnceLock::new();
    INPUT.get_or_init(|| {
        Input::new(
            || {
                unsafe { ol_tap(true) }
                    .then_some(())
                    .ok_or(HostError::PermissionDenied)
            },
            || {
                unsafe { ol_tap(false) };
            },
        )
    })
}
#[unsafe(no_mangle)]
extern "C" fn ol_key(usage: u16, down: bool, modified: bool) -> bool {
    physical_key(usage).is_some_and(|key| input().dispatch_with_modifiers(key, down, modified))
}
pub fn shell() -> &'static Shell {
    static SHELL: OnceLock<Shell> = OnceLock::new();
    SHELL.get_or_init(Shell::new)
}
#[unsafe(no_mangle)]
extern "C" fn ol_action(index: usize) {
    if let Some(action) = tray_intent(index) {
        let _ = shell().trigger(action);
    }
}

/// Call from the AppKit event loop. Resolve window numbers at dispatch to avoid stale pointers.
pub fn handle(request: UiRequest, number: impl FnOnce(Window) -> Option<isize>) {
    let ok = match request.effect {
        UiEffect::Window(window, action) => number(window).is_some_and(|id| unsafe {
            ol_window(
                id,
                match action {
                    WindowAction::Show => 0,
                    WindowAction::Hide => 1,
                    WindowAction::Focus => 2,
                },
                matches!(
                    window,
                    Window::Capsule | Window::StyleMenu | Window::SelectionPreview
                ),
            )
        }),
        UiEffect::Tray(state) => unsafe {
            ol_tray(CString::new(tray_status(state)).unwrap().as_ptr())
        },
        UiEffect::Notify(note) => unsafe {
            ol_notify(CString::new(notification_text(note)).unwrap().as_ptr())
        },
    };
    request.finish(ok.then_some(()).ok_or(PlatformError::Unavailable))
}
pub fn remove_tray() {
    unsafe { ol_tray(std::ptr::null()) };
}
