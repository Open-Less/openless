//! Shared desktop controls. Pass the workspace palette so controls follow the
//! active theme, typefaces, interface scale and local scrolling preference.
mod collapse;
mod components;
mod design_tokens;
pub(crate) mod dialog;
mod feedback;
mod files;
mod gallery;
mod icon;
mod menu;
mod modal;
mod odometer;
mod overflow;
mod permissions;
mod placement;
mod popconfirm;
mod scrollbar;
mod segments;
pub(crate) mod selftest;
mod streaming;

pub use crate::hover::SubmenuIntent;
pub(crate) use crate::toast::{CompletionNotice, ToastTone};
pub use crate::widgets::{Palette, Typefaces, radius};
pub use collapse::ListDeleteCollapse;
pub use components::{
    ButtonSize, ButtonVariant, UiBadge, UiButton, UiCheckbox, UiKeycap, UiProgress, UiRadio,
    UiSectionHeader,
};
pub use design_tokens::{StatusTone, control_height, icon_size, space, type_size};
pub(crate) use dialog::{DialogSpec, Field};
pub(crate) use files::OpenPath;
pub use gallery::GalleryState;
pub use icon::{
    AnimatedIcon, HoverIcon, IconMotion, for_glyph, hover_sensor, hover_sensor_pair,
    sample as sample_icon_motion,
};
pub(crate) use menu::{Dropdown, MenuEntry};
pub(crate) use modal::ModalPresentation;
pub use odometer::OdometerNumber;
pub use openless_application::desktop_files::ScrollbarVisibility;
pub use overflow::SemanticText;
pub(crate) use permissions::permission_pane;
pub(crate) use placement::PopupPlacement;
pub use popconfirm::Popconfirm;
pub(crate) use popconfirm::popconfirm_focused;
pub use scrollbar::OverlayScroll;
pub use segments::UiSegments;
pub use streaming::{StreamingText, StreamingTextBuffer};
