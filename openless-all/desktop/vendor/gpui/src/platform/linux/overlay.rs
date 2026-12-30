use crate::WindowKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Overlay {
    Notification,
    Preview,
}

impl Overlay {
    pub fn for_window(kind: WindowKind, focus: bool) -> Option<Self> {
        match (kind, focus) {
            (WindowKind::PopUp, false) => Some(Self::Notification),
            (WindowKind::Floating, false) => Some(Self::Preview),
            _ => None,
        }
    }
}
