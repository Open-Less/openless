//! Platform primitives linked by the desktop composition root.

#[cfg(any(windows, test))]
pub mod ime_profile;
pub mod ime_protocol;
pub mod input_events;
pub mod permissions;
#[cfg(any(windows, test))]
pub mod shortcuts;
#[cfg(any(windows, test))]
pub mod target_position;
#[cfg(any(windows, test))]
pub mod text_input;
