//! Native window behavior and OS font discovery, kept out of the shared capsule painter.
use eframe::egui;
use std::path::PathBuf;

/// One fallback slot: the candidate (file, face) for the regular, medium and
/// semibold families, as CSS weight matching picks static faces.
pub type Slot = [Vec<(PathBuf, u32)>; 3];

pub(crate) fn same(path: impl Into<PathBuf>, faces: [u32; 3]) -> Slot {
    let path = path.into();
    faces.map(|face| vec![(path.clone(), face)])
}

pub fn configure_window(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    viewport
}

pub fn place(window: &winit::window::Window, bounds: [i32; 4]) {
    window.set_outer_position(winit::dpi::PhysicalPosition::new(bounds[0], bounds[1]));
    let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
        bounds[2].max(1) as u32,
        bounds[3].max(1) as u32,
    ));
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{
    configure_early, configure_event_loop, configure_native, desktop_viewport, fallback_fonts,
    font_slots, reduce_motion, update_input_regions,
};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{
    configure_early, configure_event_loop, configure_native, desktop_viewport, fallback_fonts,
    font_slots, reduce_motion, update_input_regions,
};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
compile_error!("openless-native-capsule only targets macOS and Windows");
