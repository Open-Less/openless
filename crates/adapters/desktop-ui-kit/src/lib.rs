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
mod client;
pub use client::*;
mod controls;
mod motion;
pub use motion::*;
mod layout;
pub use layout::*;
mod theme;
pub use controls::*;
pub use theme::*;

mod windows;
pub use windows::*;
mod renderer;

mod icons;
pub use icons::style_icon_png;
mod catalog;
pub use catalog::Messages;
