use super::{Handlers, Signal};
use accesskit::TreeUpdate;
use gpui::Window;
#[cfg(not(target_os = "linux"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "macos")]
type Adapter = accesskit_macos::SubclassingAdapter;
#[cfg(target_os = "windows")]
type Adapter = accesskit_windows::SubclassingAdapter;
#[cfg(target_os = "linux")]
type Adapter = accesskit_unix::Adapter;

pub(super) struct Surface {
    adapter: Adapter,
    #[cfg(not(windows))]
    focused: bool,
    #[cfg(target_os = "linux")]
    bounds: Option<(accesskit::Rect, accesskit::Rect)>,
}

impl Surface {
    pub fn new(_window: &Window, sender: async_channel::Sender<Signal>) -> Option<Self> {
        let handlers = Handlers(sender);
        #[cfg(not(target_os = "linux"))]
        let handle = HasWindowHandle::window_handle(_window).ok()?.as_raw();
        #[cfg(target_os = "macos")]
        let adapter = {
            use std::ffi::c_void;
            unsafe extern "C" {
                fn ol_access_create(parent: *mut c_void) -> *mut c_void;
                fn ol_access_attach(parent: *mut c_void, view: *mut c_void);
            }
            let RawWindowHandle::AppKit(handle) = handle else {
                return None;
            };
            let parent = handle.ns_view.as_ptr();
            unsafe {
                let view = ol_access_create(parent);
                if view.is_null() {
                    return None;
                }
                let adapter = Adapter::new(view, handlers.clone(), handlers);
                ol_access_attach(parent, view);
                adapter
            }
        };
        #[cfg(windows)]
        let adapter = {
            use windows_access::Win32::{
                Foundation::HWND, UI::WindowsAndMessaging::IsWindowVisible,
            };
            let RawWindowHandle::Win32(handle) = handle else {
                return None;
            };
            let hwnd = HWND(handle.hwnd.get() as *mut _);
            if unsafe { IsWindowVisible(hwnd).as_bool() } {
                log::warn!("Cannot attach accessibility to an already visible window");
                return None;
            }
            Adapter::new(hwnd, handlers.clone(), handlers)
        };
        #[cfg(target_os = "linux")]
        let adapter = Adapter::new(handlers.clone(), handlers.clone(), handlers);
        Some(Self {
            adapter,
            #[cfg(not(windows))]
            focused: false,
            #[cfg(target_os = "linux")]
            bounds: None,
        })
    }

    pub fn focus(&mut self, _window: &Window) {
        #[cfg(target_os = "linux")]
        {
            let scale = _window.scale_factor();
            let outer = super::rect(_window.window_bounds().get_bounds(), scale);
            let inner = super::rect(_window.inner_window_bounds().get_bounds(), scale);
            if self.bounds != Some((outer, inner)) {
                self.bounds = Some((outer, inner));
                self.adapter.set_root_window_bounds(outer, inner);
            }
        }
        #[cfg(not(windows))]
        if self.focused != _window.is_window_active() {
            self.focused = _window.is_window_active();
            #[cfg(target_os = "linux")]
            self.adapter.update_window_focus_state(self.focused);
            #[cfg(target_os = "macos")]
            if let Some(events) = self.adapter.update_view_focus_state(self.focused) {
                events.raise()
            }
        }
    }

    pub fn submit(&mut self, update: TreeUpdate) {
        #[cfg(not(target_os = "linux"))]
        if let Some(events) = self.adapter.update_if_active(|| update) {
            events.raise()
        }
        #[cfg(target_os = "linux")]
        self.adapter.update_if_active(|| update);
    }
}
