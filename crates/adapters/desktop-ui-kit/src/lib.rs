//! Desktop presentation types and the only desktop adapter to CoreFacade.
//! Views own projections and submit intents. Only the private renderer handles
//! third-party controls and platform input.
//!
//! ```compile_fail
//! use openless_desktop_ui_kit::renderer;
//! ```
//! ```compile_fail
//! use openless_desktop_ui_kit::InputState;
//! ```
#![deny(private_interfaces, private_bounds, unreachable_pub)]
#![forbid(unsafe_code)]
// Public modules have no extern prelude. Only the private renderer opts in
// to the two UI crates. Their names cannot resolve in a public signature.
#![no_implicit_prelude]
extern crate std;
use std::prelude::rust_2024::*;
mod client;
pub use client::*;
mod controls;
mod theme;
pub use controls::*;
pub use theme::*;

/// Native chrome leaves the titlebar, caption buttons and work area to the OS.
/// Linux overlays use local logical `[x, y, width, height]` pointer targets.
/// Other platforms leave hit regions to their native overlay adapters.
pub enum WindowStyle {
    Native { title: String, visible: bool },
    Overlay { input_regions: Vec<[f32; 4]> },
}

/// Enter the platform event loop on the main thread. The host supplies a
/// nonblocking intent sink and asynchronously delivers replacement scenes.
/// Returning None closes the window and drops its pending work.
pub fn run(
    style: WindowStyle,
    initial: Scene,
    intent: impl FnMut(Intent) + 'static,
    updates: impl AsyncFnMut() -> Option<Scene> + 'static,
) -> Result<(), String> {
    renderer::run(style, initial, intent, updates)
}
mod renderer;
