//! The in-app diagnostics exercise the same controls, layout and motion profile as the workspace.
use crate::{Desktop, Effect, Platform, ui::*};
use openless_desktop_ui_kit::{MotionCue, MotionKind, MotionProfile};
mod gallery;
mod tuning;

#[derive(Default)]
pub(crate) struct Showcase {
    pub motion: MotionProfile,
    pub page: u64,
    tuning: bool,
    tab: MotionKind,
    replay: u64,
    gallery: gallery::Gallery,
}

impl Desktop {
    pub(crate) fn design_tools(&self, u: &Ui) -> Control {
        let mac = u.env.platform == Platform::MacOS;
        u.card(vec![
            u.row(vec![
                u.toggle("motion.tuning", self.showcase.tuning, |d, _| {
                    d.toggle_motion()
                })
                .grow(),
                u.text(
                    if mac { "⌘⇧M" } else { "Ctrl+Shift+M" },
                    12.,
                    Weight::Regular,
                    u.p.secondary,
                ),
            ]),
            u.row(vec![
                u.label("gallery.title"),
                u.text(
                    if mac { "⌘⇧G" } else { "Ctrl+Shift+G" },
                    12.,
                    Weight::Regular,
                    u.p.secondary,
                )
                .grow(),
                u.button("gallery.open", Button::Secondary, Self::open_gallery),
            ])
            .wrap(),
        ])
    }
    pub(crate) fn animate_page(&self, control: Control) -> Control {
        let epoch = self.showcase.page;
        // An inactive window may never receive the second frame of a fade-in.
        if epoch == 0 {
            return control;
        }
        control.style(|l| l.motion = Some(MotionCue::new(MotionKind::Page, epoch)))
    }
    pub(crate) fn animate_row(&self, control: Control, index: usize) -> Control {
        control.style(|l| {
            l.motion = Some(MotionCue::new(MotionKind::List, self.showcase.page).index(index))
        })
    }
}
