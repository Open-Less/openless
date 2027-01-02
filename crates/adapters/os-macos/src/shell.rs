use futures::task::AtomicWaker;
use openless_dictation_contract::{HostError, Key};
use openless_os_common::{Input, physical_key};
use std::{
    ffi::{CString, c_char},
    sync::{Mutex, OnceLock},
    task::Poll,
};

unsafe extern "C" {
    fn ol_tap(enabled: bool) -> bool;
    fn ol_retry_tap() -> bool;
    fn ol_tray(text: *const c_char, icon: *const u8, len: usize) -> bool;
    fn ol_menu(data: *const u8, len: usize) -> bool;
    fn ol_notify(title: *const c_char, text: *const c_char) -> bool;
}

pub fn retry_hotkeys() -> bool {
    !crate::isolated() && unsafe { ol_retry_tap() }
}
pub fn input() -> &'static Input {
    static INPUT: OnceLock<Input> = OnceLock::new();
    INPUT.get_or_init(|| {
        Input::new(
            || {
                if crate::isolated() || !unsafe { ol_tap(true) } {
                    return Err(HostError::PermissionDenied);
                }
                Ok(())
            },
            || {
                unsafe { ol_tap(false) };
            },
        )
    })
}

static LEARNING: Mutex<Option<Vec<Key>>> = Mutex::new(None);
static RECORDED: Mutex<Option<Vec<Key>>> = Mutex::new(None);
static SHELL: AtomicWaker = AtomicWaker::new();

/// The main loop drains the queues after any ready branch of its select.
pub async fn shell_ready() {
    std::future::poll_fn(|cx| {
        SHELL.register(cx.waker());
        if !TRAY.lock().unwrap().is_empty() || RECORDED.lock().unwrap().is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await
}

pub fn capture_shortcut(enabled: bool) {
    *LEARNING.lock().unwrap() = enabled.then(Vec::new);
    *RECORDED.lock().unwrap() = None;
}
pub fn shortcut() -> Option<Vec<Key>> {
    RECORDED.lock().ok()?.take()
}
#[unsafe(no_mangle)]
extern "C" fn ol_key(usage: u16, down: bool, modified: bool) -> bool {
    let key = match usage {
        0xfe => Key::Named("MacDictationKey".into()),
        _ => match physical_key(usage) {
            Some(key) => key,
            None => return false,
        },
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
            drop(out);
            SHELL.wake();
        }
        return true;
    }
    if usage == 0xfe {
        input().intercept_registered(key, down)
    } else {
        input().dispatch_with_modifiers(key, down, modified)
    }
}

static TRAY: Mutex<Vec<u64>> = Mutex::new(Vec::new());
#[unsafe(no_mangle)]
extern "C" fn ol_action(identity: u64) {
    if let Ok(mut list) = TRAY.lock() {
        list.push(identity);
        drop(list);
        SHELL.wake();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        task::{Context, Wake, Waker},
    };

    #[derive(Default)]
    struct Ready(AtomicBool);
    impl Wake for Ready {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Release);
        }
    }

    #[test]
    fn tray_and_completed_shortcuts_wake_the_waiting_host_and_drain_once() {
        let ready = Arc::new(Ready::default());
        let waker = Waker::from(ready.clone());
        let mut cx = Context::from_waker(&waker);
        let mut wait = std::pin::pin!(shell_ready());
        assert!(wait.as_mut().poll(&mut cx).is_pending());
        ol_action(17);
        ol_action(19);
        assert!(ready.0.swap(false, Ordering::AcqRel));
        assert!(wait.as_mut().poll(&mut cx).is_ready());
        assert_eq!(tray_actions(), [17, 19]);
        let mut wait = std::pin::pin!(shell_ready());
        assert!(wait.as_mut().poll(&mut cx).is_pending());
        capture_shortcut(true);
        assert!(ol_key(4, true, false));
        assert!(!ready.0.load(Ordering::Acquire));
        assert!(ol_key(4, false, false));
        assert!(ready.0.load(Ordering::Acquire));
        assert!(wait.as_mut().poll(&mut cx).is_ready());
        assert_eq!(shortcut(), Some(vec![Key::Named("A".into())]));
        assert!(std::pin::pin!(shell_ready()).poll(&mut cx).is_pending());
    }
}
