//! Windows native window & font integration for the disposable capsule helper.
use super::{same, Slot};
use eframe::egui;
use std::path::PathBuf;

pub fn configure_early() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    Ok(())
}

pub fn desktop_viewport() -> egui::ViewportBuilder {
    use windows::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        },
    };
    let viewport = egui::ViewportBuilder::default();
    let mut area = RECT::default();
    // The work area excludes the taskbar. Leave room for the system caption
    // and resize borders in addition to the content area requested by egui.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::addr_of_mut!(area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if read.is_err() {
        return viewport.with_inner_size([1240.0, 800.0]);
    }
    let width = (area.right - area.left) as f32;
    let height = (area.bottom - area.top) as f32;
    let inner = egui::vec2(
        (width - 40.0).clamp(540.0, 1240.0),
        (height - 72.0).clamp(420.0, 800.0),
    );
    let origin = egui::pos2(
        area.left as f32 + ((width - inner.x - 16.0) * 0.5).max(0.0),
        area.top as f32 + ((height - inner.y - 40.0) * 0.5).max(0.0),
    );
    viewport.with_inner_size(inner).with_position(origin)
}

pub fn configure_event_loop(builder: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>) {
    let _ = builder;
}

pub fn configure_native(
    cc: &eframe::CreationContext<'_>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        UI::Shell::SetWindowSubclass,
        UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        },
    };
    if let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() {
        let window = HWND(handle.hwnd.get() as *mut _);
        unsafe {
            if !SetWindowSubclass(window, Some(keep_overlay_style), 1, 0).as_bool() {
                return Err("cannot protect native capsule window styles".into());
            }
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            SetWindowLongPtrW(
                window,
                GWL_EXSTYLE,
                style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize,
            );
        }
    }
    Ok(())
}

unsafe extern "system" fn keep_overlay_style(
    window: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    id: usize,
    _: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::LRESULT,
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::{
                GWL_EXSTYLE, MA_NOACTIVATE, STYLESTRUCT, WM_MOUSEACTIVATE, WM_NCDESTROY,
                WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            },
        },
    };
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if message == WM_STYLECHANGING && wparam.0 as i32 == GWL_EXSTYLE.0 {
        // Winit rewrites extended styles on show/passthrough changes; retain the overlay contract.
        let styles = &mut *(lparam.0 as *mut STYLESTRUCT);
        styles.styleNew =
            (styles.styleNew | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(window, Some(keep_overlay_style), id);
    }
    DefSubclassProc(window, message, wparam, lparam)
}

/// Chromium maps `prefers-reduced-motion` to "Show animations in Windows".
pub fn reduce_motion() -> bool {
    use windows::Win32::{
        Foundation::BOOL,
        UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        },
    };
    let mut animate = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut animate as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && !animate.as_bool()
}

pub fn update_input_regions(
    window: &winit::window::Window,
    regions: &[egui::Rect],
    pixels_per_point: f32,
) {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

    // A click-through window receives no pointer moves. Poll in screen
    // pixels so the next click can reach a button even on a scaled monitor.
    let mut cursor = POINT::default();
    let hit = !regions.is_empty()
        && unsafe { GetCursorPos(&mut cursor) }.is_ok()
        && window.inner_position().is_ok_and(|origin| {
            let point = egui::pos2(
                (cursor.x - origin.x) as f32 / pixels_per_point,
                (cursor.y - origin.y) as f32 / pixels_per_point,
            );
            regions.iter().any(|region| region.contains(point))
        });
    let _ = window.set_cursor_hittest(hit);
}

fn font_directory() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts")
}

pub fn fallback_fonts(character: char) -> Vec<PathBuf> {
    let names: &[&str] = match character as u32 {
        0x0590..=0x06ff | 0x0750..=0x077f | 0x08a0..=0x08ff | 0x0e00..=0x0e7f => {
            &["segoeui.ttf", "tahoma.ttf", "arial.ttf"]
        }
        0x0900..=0x097f => &["Nirmala.ttf", "mangal.ttf"],
        0x0980..=0x09ff => &["Nirmala.ttf", "vrinda.ttf"],
        0x0b80..=0x0bff => &["Nirmala.ttf", "latha.ttf"],
        0x0c00..=0x0c7f => &["Nirmala.ttf", "gautami.ttf"],
        _ => return Vec::new(),
    };
    let directory = font_directory();
    names.iter().map(|name| directory.join(name)).collect()
}

pub fn font_slots() -> Vec<Slot> {
    let fonts = font_directory();
    let face = |file: &str| (fonts.join(file), 0);
    vec![
        [
            vec![face("SegUIVar.ttf"), face("segoeui.ttf")],
            vec![face("SegUIVar.ttf"), face("segoeui.ttf")],
            vec![face("SegUIVar.ttf"), face("seguisb.ttf")],
        ],
        [
            vec![face("msyh.ttc")],
            vec![face("msyh.ttc")],
            vec![face("msyhbd.ttc")],
        ],
        [
            vec![face("malgun.ttf")],
            vec![face("malgun.ttf")],
            vec![face("malgunbd.ttf")],
        ],
        same(fonts.join("seguisym.ttf"), [0; 3]),
    ]
}
