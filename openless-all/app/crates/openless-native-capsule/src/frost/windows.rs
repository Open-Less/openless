//! Windows leaves the transparent surface to the capsule painter.
use eframe::egui;

pub struct Backdrop;

impl Backdrop {
    pub fn new(_: &winit::window::Window) -> Self {
        Self
    }

    pub fn update(
        &self,
        _: &winit::window::Window,
        _: Option<(egui::Rect, f32)>,
        _: bool,
        _: f32,
    ) {
    }
}
