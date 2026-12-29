//! Shared desktop controls. Pass the workspace palette so controls follow the
//! active theme, typefaces, interface scale and local scrolling preference.
mod collapse;
mod design_tokens;
mod odometer;
mod overflow;
mod placement;
mod popconfirm;
mod scrollbar;
pub(crate) mod selftest;
mod streaming;

pub use crate::hover::SubmenuIntent;
pub use crate::widgets::{Palette, Typefaces, radius};
pub use collapse::ListDeleteCollapse;
pub use design_tokens::{space, type_size};
pub use odometer::OdometerNumber;
pub use openless_application::desktop_files::ScrollbarVisibility;
pub use overflow::SemanticText;
pub(crate) use placement::PopupPlacement;
pub use popconfirm::Popconfirm;
pub(crate) use popconfirm::popconfirm_focused;
pub use scrollbar::OverlayScroll;
pub use streaming::{StreamingText, StreamingTextBuffer};
