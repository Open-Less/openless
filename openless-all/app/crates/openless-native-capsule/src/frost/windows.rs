//! Restrict the HWND to painted surfaces. A DX12 swap chain can present
//! transparent pixels as opaque black, even on a transparent winit window.
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;

type Region = *mut c_void;

#[link(name = "gdi32")]
extern "system" {
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Region;
    fn CreateRoundRectRgn(left: i32, top: i32, right: i32, bottom: i32, w: i32, h: i32) -> Region;
    fn CombineRgn(dest: Region, a: Region, b: Region, mode: i32) -> i32;
    fn DeleteObject(object: Region) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn SetWindowRgn(hwnd: *mut c_void, region: Region, redraw: i32) -> i32;
}

pub struct Backdrop {
    previous: Option<Vec<[i32; 5]>>,
}

impl Backdrop {
    pub fn new(_: &winit::window::Window) -> Self {
        Self { previous: None }
    }

    pub fn clip(&mut self, window: &winit::window::Window, surfaces: &[(egui::Rect, f32)], scale: f32) {
        let bounds: Vec<_> = surfaces.iter().map(|(rect, radius)| [
            (rect.left() * scale).round() as i32,
            (rect.top() * scale).round() as i32,
            (rect.right() * scale).round() as i32,
            (rect.bottom() * scale).round() as i32,
            (radius * 2.0 * scale).round() as i32,
        ]).collect();
        if self.previous.as_ref() == Some(&bounds) {
            return;
        }
        let Ok(handle) = window.window_handle() else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        // SAFETY: use the live undecorated HWND on its UI thread. Windows
        // owns the combined region only after SetWindowRgn succeeds.
        unsafe {
            let combined = CreateRectRgn(0, 0, 0, 0);
            if combined.is_null() {
                return;
            }
            for &[x, y, right, bottom, diameter] in &bounds {
                let part = CreateRoundRectRgn(x, y, right + 1, bottom + 1, diameter, diameter);
                if part.is_null() {
                    DeleteObject(combined);
                    return;
                }
                const RGN_OR: i32 = 2;
                let result = CombineRgn(combined, combined, part, RGN_OR);
                DeleteObject(part);
                if result == 0 {
                    DeleteObject(combined);
                    return;
                }
            }
            if SetWindowRgn(handle.hwnd.get() as *mut c_void, combined, 1) == 0 {
                DeleteObject(combined);
                return;
            }
        }
        self.previous = Some(bounds);
    }
}
