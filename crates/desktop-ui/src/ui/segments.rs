use super::{Palette, radius, space, type_size};
use crate::widgets::{Accessible, dp, paragraph, row};
use gpui::{prelude::*, *};

type SelectedBounds = std::rc::Rc<std::cell::Cell<Option<(ElementId, Bounds<Pixels>)>>>;

/// A single horizontal selector. A stable group id keeps the moving indicator
/// local to this selector, even for multiple fields rendered at the same call site.
pub struct UiSegments {
    id: ElementId,
    palette: Palette,
    selected: SelectedBounds,
}

struct Indicator {
    id: ElementId,
    from: Bounds<Pixels>,
    target: Bounds<Pixels>,
    started: Option<std::time::Instant>,
}
impl Indicator {
    fn pose(&self, now: std::time::Instant) -> (Bounds<Pixels>, bool) {
        let Some(start) = self.started else {
            return (self.target, false);
        };
        let dur = crate::motion::config().scale_ms(crate::motion::DURATION_SM_MS);
        let t = now.duration_since(start).as_secs_f32() * 1000. / dur;
        if t >= 1. {
            return (self.target, false);
        }
        let f = crate::motion::EASE_OUT_STRONG.at(t);
        (
            Bounds::new(
                self.from.origin + (self.target.origin - self.from.origin) * f,
                size(
                    self.from.size.width + (self.target.size.width - self.from.size.width) * f,
                    self.from.size.height + (self.target.size.height - self.from.size.height) * f,
                ),
            ),
            true,
        )
    }
}

impl Palette {
    pub fn segments(self, id: impl Into<ElementId>) -> UiSegments {
        UiSegments {
            id: id.into(),
            palette: self,
            selected: Default::default(),
        }
    }
}

impl UiSegments {
    pub fn width_for(widths: &[f32], inset: f32) -> f32 {
        let n = widths.len() as f32;
        widths.iter().map(|v| v.ceil()).sum::<f32>() + 2. * inset * n + (n + 1.) * space::INSET
    }

    pub fn track(&self) -> Div {
        let id = self.id.clone();
        let target = self.selected.clone();
        let p = self.palette;
        row()
            .relative()
            .p(dp(space::INSET))
            .gap(dp(space::INSET))
            .bg(p.ink.opacity(if p.dark { 0.075 } else { 0.055 }))
            .rounded(radius::md())
            .flex_shrink_0()
            .max_w_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let Some((selected, mut to)) = target.take() else {
                            return;
                        };
                        to.origin -= bounds.origin;
                        let now = std::time::Instant::now();
                        let mut pose = w.with_global_id(id, |id, w| {
                            w.with_element_state(id, |prior: Option<Indicator>, w| {
                                let mut next = match prior {
                                    Some(old)
                                        if old.id != selected
                                            && !crate::capsule::reduced_motion()
                                            && !crate::capsule::transitions_disabled() =>
                                    {
                                        Indicator {
                                            id: selected,
                                            from: old.pose(now).0,
                                            target: to,
                                            started: Some(now),
                                        }
                                    }
                                    Some(old) if old.id == selected && old.target == to => old,
                                    _ => Indicator {
                                        id: selected,
                                        from: to,
                                        target: to,
                                        started: None,
                                    },
                                };
                                let (pose, moving) = next.pose(now);
                                if moving {
                                    w.request_animation_frame();
                                } else {
                                    next.started = None;
                                }
                                (pose, next)
                            })
                        });
                        pose.origin += bounds.origin;
                        w.paint_quad(
                            fill(pose, if p.dark { p.line_strong() } else { p.bg }).corner_radii(
                                radius::inner(radius::MD, space::INSET).to_pixels(w.rem_size()),
                            ),
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    pub fn item(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        let text = text.into();
        self.option(id, text.clone(), selected).child(text)
    }

    pub fn equal_track(&self) -> Div {
        let mut track = self.track();
        track.style().align_items = Some(AlignItems::Stretch);
        track
    }

    pub fn equal_item(
        &self,
        id: impl Into<ElementId>,
        text: SharedString,
        selected: bool,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.option(id, text.clone(), selected)
            .flex_1()
            .min_w_0()
            .h_auto()
            .min_h(dp(26.))
            .px(dp(8.))
            .py(dp(4.))
            .child(
                paragraph(text, 12., if selected { p.ink } else { p.muted })
                    .line_height(dp(18.))
                    .flex_1()
                    .text_center(),
            )
    }

    pub fn option(
        &self,
        id: impl Into<ElementId>,
        text: SharedString,
        selected: bool,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        row()
            .id(id.clone())
            .tab(text, selected)
            .justify_center()
            .cursor_pointer()
            .flex_shrink_0()
            .whitespace_nowrap()
            .h(dp(26.))
            .gap(dp(4.))
            .px(dp(space::CONTROL))
            .text_size(dp(type_size::SMALL))
            .rounded(radius::inner(radius::MD, space::INSET))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if selected { p.ink } else { p.muted })
            .when_else(
                selected,
                |d| {
                    let target = self.selected.clone();
                    d.active(move |s| s.bg(p.pressed_bg()).opacity(0.86)).child(
                        canvas(
                            move |bounds, _, _| target.set(Some((id, bounds))),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                },
                |d| {
                    d.hover(move |s| s.bg(p.hover).text_color(p.ink))
                        .active(move |s| s.bg(p.pressed_bg()))
                },
            )
    }
}
