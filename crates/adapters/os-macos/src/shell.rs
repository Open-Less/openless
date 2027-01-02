use openless_dictation_contract::{HostError, Key};
use openless_os_common::{Input, physical_key};
use std::{
    ffi::{CString, c_char},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

unsafe extern "C" {
    fn ol_tap(enabled: bool) -> bool;
    fn ol_tray(text: *const c_char, icon: *const u8, len: usize) -> bool;
    fn ol_menu(data: *const u8, len: usize) -> bool;
    fn ol_notify(title: *const c_char, text: *const c_char) -> bool;
}

static TAPPED: AtomicBool = AtomicBool::new(false);
pub fn listening() -> bool {
    TAPPED.load(Ordering::Acquire)
}
pub fn input() -> &'static Input {
    static INPUT: OnceLock<Input> = OnceLock::new();
    INPUT.get_or_init(|| {
        Input::new(
            || {
                if crate::isolated() || !unsafe { ol_tap(true) } {
                    return Err(HostError::PermissionDenied);
                }
                TAPPED.store(true, Ordering::Release);
                Ok(())
            },
            || {
                TAPPED.store(false, Ordering::Release);
                unsafe { ol_tap(false) };
            },
        )
    })
}

static LEARNING: Mutex<Option<Vec<Key>>> = Mutex::new(None);
static RECORDED: Mutex<Option<Vec<Key>>> = Mutex::new(None);
pub fn capture_shortcut(enabled: bool) {
    *LEARNING.lock().unwrap() = enabled.then(Vec::new);
    *RECORDED.lock().unwrap() = None;
}
pub fn shortcut() -> Option<Vec<Key>> {
    RECORDED.lock().ok()?.take()
}
#[unsafe(no_mangle)]
extern "C" fn ol_key(usage: u16, down: bool, modified: bool) -> bool {
    let Some(key) = physical_key(usage) else {
        return false;
    };
    if let Ok(mut chord) = LEARNING.lock()
        && let Some(keys) = chord.as_mut()
    {
        if down {
            if !keys.contains(&key) && keys.len() < 5 {
                keys.push(key);
            }
        } else if keys.contains(&key)
            && let Ok(mut out) = RECORDED.lock()
        {
            *out = chord.take();
        }
        return true;
    }
    input().dispatch_with_modifiers(key, down, modified)
}

static TRAY: Mutex<Vec<u64>> = Mutex::new(Vec::new());
#[unsafe(no_mangle)]
extern "C" fn ol_action(identity: u64) {
    if let Ok(mut list) = TRAY.lock() {
        list.push(identity)
    }
}
pub fn tray_actions() -> Vec<u64> {
    std::mem::take(&mut *TRAY.lock().unwrap())
}
pub fn tray(title: &str) -> bool {
    let icon = include_bytes!("../../../../shared/assets/desktop/tray-template.png");
    let Ok(title) = CString::new(title) else {
        return false;
    };
    unsafe { ol_tray(title.as_ptr(), icon.as_ptr(), icon.len()) }
}
pub fn remove_tray() {
    unsafe { ol_tray(std::ptr::null(), std::ptr::null(), 0) };
}
pub fn menu(items: &[u8]) -> bool {
    unsafe { ol_menu(items.as_ptr(), items.len()) }
}
pub fn notify(title: &str, body: &str) -> bool {
    let (Ok(title), Ok(body)) = (CString::new(title), CString::new(body)) else {
        return false;
    };
    unsafe { ol_notify(title.as_ptr(), body.as_ptr()) }
}
