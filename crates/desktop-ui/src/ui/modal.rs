use super::Palette;
use crate::{
    motion::{Effect, Overlay},
    shell::SIDEBAR_WIDTH_DP,
    widgets::{dp, row},
};
use gpui::{prelude::*, *};
use std::hash::Hash;

pub(crate) enum ModalPresentation {
    Dialog,
    Setup,
    Video(Point<Pixels>),
    Preview(Point<Pixels>),
    Drawer,
    Pane,
}

pub(crate) struct UiModal {
    palette: Palette,
    backdrop: Stateful<Div>,
    panel: Stateful<Div>,
}

impl Palette {
    pub(crate) fn modal(
        self,
        id: &'static str,
        panel: Stateful<Div>,
        dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> UiModal {
        UiModal {
            palette: self,
            backdrop: row()
                .id(id)
                .map(crate::access::modal)
                .absolute()
                .inset_0()
                .size_full()
                .justify_center()
                .occlude()
                .on_click(dismiss),
            panel: panel.occlude().on_click(|_, _, cx| cx.stop_propagation()),
        }
    }
}

impl UiModal {
    pub(crate) fn show(
        self,
        layer: &Overlay,
        key: impl Hash,
        presentation: ModalPresentation,
        w: &Window,
    ) -> AnyElement {
        use ModalPresentation::*;
        let dark = self.palette.dark;
        let (backdrop, effect, shade) = match presentation {
            Dialog => (
                self.backdrop,
                Effect::Dialog,
                black().opacity(if dark { 0.46 } else { 0.25 }),
            ),
            Setup => (
                self.backdrop,
                Effect::Dialog,
                black().opacity(if dark { 0.48 } else { 0.25 }),
            ),
            Preview(origin) | Video(origin) => (
                self.backdrop,
                Effect::Preview(f32::from(origin.x), f32::from(origin.y)),
                black().opacity(if matches!(presentation, Video(_)) {
                    0.72
                } else if dark {
                    0.48
                } else {
                    0.26
                }),
            ),
            Drawer => (
                self.backdrop.justify_end().p(px(16.)),
                Effect::Drawer,
                Hsla::from(rgb(0x03050a)).opacity(if dark { 0.58 } else { 0.26 }),
            ),
            Pane => {
                return self
                    .backdrop
                    .pl(dp(SIDEBAR_WIDTH_DP))
                    .child(layer.panel.show(key, Effect::Section(1), self.panel, w))
                    .into_any_element();
            }
        };
        backdrop
            .child(layer.scrim(shade, w))
            .child(layer.panel.show(key, effect, self.panel, w))
            .into_any_element()
    }

    pub(crate) fn sheet(self) -> AnyElement {
        self.backdrop
            .bg(black().opacity(if self.palette.dark { 0.56 } else { 0.28 }))
            .child(self.panel)
            .into_any_element()
    }
}
