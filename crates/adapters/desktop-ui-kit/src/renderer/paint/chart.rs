//! Paint relative to the measured plot and calendar slots. Grid spacing always
//! follows the current window, including split panes and non-integral DPI.
use super::*;
use crate::{
    Column,
    std::{cell::Cell, time::Instant},
};
use gpui::{Bounds, Pixels, fill, point, size};

pub(super) type Selected = Rc<Cell<Option<(Id, Bounds<Pixels>)>>>;

struct Motion<const N: usize> {
    source: [f32; N],
    target: [f32; N],
    at: Instant,
}
impl<const N: usize> Motion<N> {
    fn value(&self, now: Instant) -> ([f32; N], bool) {
        let t = (now.duration_since(self.at).as_secs_f32() / 0.18).min(1.);
        if t >= 1. || self.source == self.target {
            return (self.target, false);
        }
        let t = if N == 1 {
            t * t * (3. - 2. * t)
        } else {
            1. - (1. - t).powi(4)
        };
        (
            crate::std::array::from_fn(|i| self.source[i] + (self.target[i] - self.source[i]) * t),
            true,
        )
    }
}
fn transition<const N: usize>(
    w: &mut Window,
    kind: &'static str,
    id: Id,
    target: [f32; N],
    animated: bool,
) -> [f32; N] {
    if !animated {
        return target;
    }
    w.with_global_id((kind, id).into(), |key, w| {
        w.with_element_state(key, |previous: Option<Motion<N>>, w| {
            let now = Instant::now();
            let phase = match previous {
                Some(current) if current.target == target => current,
                prior => Motion {
                    source: prior.map_or(target, |old| old.value(now).0),
                    target,
                    at: now,
                },
            };
            let (result, running) = phase.value(now);
            if running {
                w.request_animation_frame()
            }
            (result, phase)
        })
    })
}

impl Style {
    pub(super) fn segments(&self, id: Id, selected: Selected) -> Div {
        let p = self.p;
        let active = if self.dark { 0x3f3f46 } else { p.background };
        let radius = self.dp(8.);
        let animate = self.animated;
        div()
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .max_w_full()
            .rounded(self.dp(12.))
            .p(self.dp(4.))
            .gap(self.dp(4.))
            .bg(color(p.ink).opacity(if self.dark { 0.075 } else { 0.055 }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let Some((_, current)) = selected.get() else {
                            return;
                        };
                        let target = [
                            f32::from(current.left() - bounds.left()),
                            f32::from(current.size.width),
                        ];
                        let [left, width] = transition(window, "segment", id, target, animate);
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(bounds.left() + px(left), current.top()),
                                    size(px(width), current.size.height),
                                ),
                                rgb(active),
                            )
                            .corner_radii(radius),
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    pub(super) fn chart(&self, id: Id, items: &[Column], compact: bool, usage: bool) -> AnyElement {
        let p = self.p;
        let dense = items.len() > 7;
        let gap = if !dense {
            8.
        } else if usage && !compact {
            3.
        } else {
            2.
        };
        let mut bars = div().flex().w_full().flex_1().min_h_0().gap(self.dp(gap));
        let mut labels = div()
            .flex()
            .w_full()
            .h(self.dp(18.))
            .flex_none()
            .items_center()
            .justify_between()
            .mt(self.dp(if compact { 1. } else { 6. }))
            .gap(self.dp(if dense { 0. } else { 8. }));
        for (i, item) in items.iter().enumerate() {
            let selected = i + 1 == items.len();
            let empty = item.fraction <= 0.;
            let ink = if selected { p.blue } else { p.muted };
            let fill_color = if usage {
                color(if empty {
                    p.line
                } else if selected {
                    p.blue
                } else if self.dark {
                    p.idle
                } else {
                    0xc4c4cc
                })
            } else {
                color(ink).opacity(if empty {
                    0.15
                } else if selected {
                    1.
                } else {
                    0.85
                })
            };
            let mut bar = div()
                .id(("column", i))
                .flex()
                .flex_col()
                .h_full()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .items_center()
                .justify_end()
                .gap(self.dp(4.))
                .rounded(self.dp(4.))
                .when(usage || !empty, |node| {
                    node.hover(move |s| s.bg(color(p.hover).opacity(0.6)))
                });
            if !dense && !compact {
                let caption = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(self.dp(if usage { 16. } else { 14. }))
                    .max_w_full()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex_none()
                    .text_size(self.dp(if usage { 11. } else { 9.5 }))
                    .text_color(rgb(if usage { p.secondary } else { ink }))
                    .font_family(self.fonts.numbers)
                    .child(item.caption.clone());
                bar = bar.child(typefaces::tabular(caption));
            }
            let height = item.fraction.clamp(0., 1.) * if usage { 0.94 } else { 0.88 };
            let min = self.dp(2.);
            let radius = self.dp(if dense { 2. } else { 4. });
            let animated = self.animated;
            let key = id.wrapping_add((items.len() - i) as u64);
            bar = bar.child(
                canvas(
                    |_, _, _| (),
                    move |area, _, w, _| {
                        let [ratio] = transition(w, "bar", key, [height], animated);
                        let size = size(
                            area.size.width,
                            (area.size.height * ratio).max(min).min(area.size.height),
                        );
                        let rect =
                            Bounds::new(point(area.left(), area.bottom() - size.height), size);
                        w.paint_quad(fill(rect, fill_color).corner_radii(gpui::Corners {
                            top_left: radius,
                            top_right: radius,
                            ..Default::default()
                        }));
                    },
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            );
            if !item.axis.is_empty() {
                let label = typefaces::tabular(
                    div()
                        .whitespace_nowrap()
                        .font_family(self.fonts.numbers)
                        .text_color(rgb(p.muted))
                        .text_size(self.dp(10.))
                        .child(item.axis.clone()),
                );
                if usage {
                    bar = bar.child(label)
                } else {
                    labels = labels.child(label.when(!dense, |n| n.flex_1().text_center()));
                }
            }
            bars = bars.child(self.hint(bar, item.hint.clone()));
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(bars)
            .when(!usage, |root| root.child(labels))
            .into_any_element()
    }

    pub(super) fn calendar_cell(&self, l: Layout, highlight: bool) -> impl IntoElement + use<> {
        let p = self.p;
        let shade = color(l.background.unwrap_or(p.line)).opacity(l.fill_opacity);
        canvas(
            |_, _, _| (),
            move |area, _, w, _| {
                let edge = (area.size.width.min(area.size.height) * 0.8).max(px(1.));
                let radius = edge * 0.23;
                let cell = |d| Bounds::centered_at(area.center(), size(d, d));
                if highlight {
                    let outer = edge + px(3.);
                    w.paint_quad(fill(cell(outer), rgb(p.ink)).corner_radii(outer * 0.25));
                    w.paint_quad(fill(cell(edge), rgb(p.card)).corner_radii(radius));
                }
                w.paint_quad(fill(cell(edge), shade).corner_radii(radius));
            },
        )
        .size_full()
    }
}

impl Style {
    pub(super) fn motion_curve(&self, kind: crate::MotionKind) -> AnyElement {
        let values = self.profile.curve(kind);
        let peak = values.iter().copied().fold(1.15_f32, f32::max);
        let p = self.p;
        let inset = self.dp(12.);
        let space = self.dp(18.);
        let bottom = self.dp(10.);
        div()
            .relative()
            .w_full()
            .h(self.dp(86.))
            .bg(rgb(p.surface))
            .overflow_hidden()
            .rounded(self.dp(10.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, _, w, _| {
                        let width = (area.size.width - inset * 2.).max(px(1.));
                        let height = (area.size.height - bottom - space).max(px(1.));
                        let at = |x: f32, v: f32| {
                            point(
                                area.left() + inset + width * x,
                                area.bottom() - bottom - height * (v / peak),
                            )
                        };
                        w.paint_quad(fill(
                            Bounds::new(at(0., 1.), size(width, px(1.))),
                            rgb(p.line),
                        ));
                        let mut path = gpui::PathBuilder::stroke(px(1.75));
                        path.move_to(at(0., values[0]));
                        for (i, sample) in values.iter().enumerate().skip(1) {
                            path.line_to(at(i as f32 / 64., *sample));
                        }
                        if let Ok(line) = path.build() {
                            w.paint_path(line, rgb(p.blue));
                        }
                        if let Some((i, &value)) =
                            values.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
                            && value > 1.001
                        {
                            let r = px(3.);
                            w.paint_quad(
                                fill(
                                    Bounds::new(
                                        at(i as f32 / 64., value) - point(r, r),
                                        size(2. * r, 2. * r),
                                    ),
                                    rgb(p.accent),
                                )
                                .corner_radii(r),
                            )
                        }
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(self.dp(4.))
                    .right(self.dp(8.))
                    .text_size(self.dp(11.))
                    .text_color(rgb(p.muted))
                    .child(self.profile.caption(kind)),
            )
            .into_any_element()
    }
}
