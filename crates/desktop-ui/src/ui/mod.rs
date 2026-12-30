//! Shared desktop controls. Pass the workspace palette so controls follow the
//! active theme, typefaces, interface scale and local scrolling preference.
mod collapse;
mod components;
mod design_tokens;
mod gallery;
mod icon;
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
pub use components::{
    ButtonSize, ButtonVariant, UiBadge, UiButton, UiCheckbox, UiKeycap, UiProgress, UiRadio,
    UiSectionHeader,
};
pub use design_tokens::{StatusTone, control_height, icon_size, space, type_size};
pub use gallery::GalleryState;
pub use icon::{
    AnimatedIcon, HoverIcon, IconMotion, for_glyph, hover_sensor, hover_sensor_pair,
    sample as sample_icon_motion,
};
pub use odometer::OdometerNumber;
pub use openless_application::desktop_files::ScrollbarVisibility;
pub use overflow::SemanticText;
pub(crate) use placement::PopupPlacement;
pub use popconfirm::Popconfirm;
pub(crate) use popconfirm::popconfirm_focused;
pub use scrollbar::OverlayScroll;
pub use streaming::{StreamingText, StreamingTextBuffer};
