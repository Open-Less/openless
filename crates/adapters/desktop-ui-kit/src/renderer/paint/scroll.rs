//! A viewport decorates an existing scrolling element without changing either
//! its item layout or hit testing outside the trailing scrollbar gutter.
extern crate openless_facade;
use super::*;
use crate::std::{panic::Location, time::Instant};
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, HitboxBehavior, HitboxId, InspectorElementId,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle,
    fill, linear_color_stop, linear_gradient, point, size,
};
use openless_facade::lifecycle::ScrollbarVisibility;

#[derive(Default)]
struct Thumb {
    at: Option<Pixels>,
    last: Option<Instant>,
    grab: Option<Pixels>,
    hover: bool,
    wake: Option<gpui::Task<()>>,
}

pub(super) struct Viewport {
    id: Id,
    body: AnyElement,
    scroll: ScrollHandle,
    backdrop: Hsla,
    ink: Hsla,
    active: bool,
    always: bool,
    reduced: bool,
}

impl Viewport {
    pub(super) fn new(
        id: Id,
        body: AnyElement,
        scroll: ScrollHandle,
        s: &Style,
        mode: ScrollbarVisibility,
        enabled: bool,
        cx: &App,
    ) -> Self {
        let always = match mode {
            ScrollbarVisibility::System => !cx.should_auto_hide_scrollbars(),
            ScrollbarVisibility::Always => true,
            _ => false,
        };
        Self {
            id,
            body,
            scroll,
            backdrop: color(s.paper),
            ink: color(s.p.ink),
            active: enabled && mode != ScrollbarVisibility::Hidden,
            always,
            reduced: !s.animated,
        }
    }
}

impl IntoElement for Viewport {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Viewport {
    type RequestLayoutState = ();
    type PrepaintState = Option<HitboxId>;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.body.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.body.prepaint(w, cx);
        if !self.active || area.size.height <= px(6.) || self.scroll.max_offset().height <= px(1.5)
        {
            return None;
        }
        let gutter = px(8.).min(area.size.width);
        let bounds = Bounds::new(
            point(area.right() - gutter, area.top()),
            size(gutter, area.size.height),
        );
        Some(w.insert_hitbox(bounds, HitboxBehavior::Normal).id)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut (),
        hit: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.body.paint(w, cx);
        let limit = self.scroll.max_offset().height;
        if limit <= px(1.5) || area.size.height <= px(6.) {
            return;
        }
        let y = (-self.scroll.offset().y).clamp(px(0.), limit);
        for (top, room) in [(true, y), (false, limit - y)] {
            let depth = room.min(px(16.)).min(area.size.height * 0.25);
            if depth <= px(0.) {
                continue;
            }
            let a = (room / px(16.)).min(1.);
            let opacity = 0.92 * a * a * (3. - 2. * a);
            let origin = if top {
                area.top()
            } else {
                area.bottom() - depth
            };
            let rect = Bounds::new(point(area.left(), origin), size(area.size.width, depth));
            w.paint_quad(fill(
                rect,
                linear_gradient(
                    if top { 180. } else { 0. },
                    linear_color_stop(self.backdrop.opacity(opacity), 0.),
                    linear_color_stop(self.backdrop.opacity(0.), 1.),
                ),
            ));
        }
        let Some(edge) = *hit else { return };
        let handle = self.scroll.clone();
        let track = area.size.height - px(6.);
        let length = (track * (area.size.height / (area.size.height + limit)))
            .max(px(24.).min(track * 0.75));
        let travel = track - length;
        if travel <= px(0.) {
            return;
        }
        let top = area.top() + px(3.) + travel * (y / limit);
        let hovered = edge.is_hovered(w);
        let state = w.with_global_id(("scroll", self.id).into(), |id, w| {
            w.with_element_state(id, |old: Option<Rc<RefCell<Thumb>>>, _| {
                let current = old.unwrap_or_default();
                (current.clone(), current)
            })
        });
        let mut thumb = state.borrow_mut();
        thumb.hover = hovered;
        let delay = Duration::from_millis(800);
        if thumb.at.replace(y).is_some_and(|previous| previous != y) && !self.always {
            thumb.last = Some(Instant::now());
            thumb.wake = Some(w.spawn(cx, async move |cx| {
                cx.background_executor().timer(delay).await;
                let _ = cx.update(|w, _| w.refresh());
            }));
        }
        let active = hovered || thumb.grab.is_some();
        let alpha = if active || self.always {
            1.
        } else if let Some(at) = thumb.last {
            if at.elapsed() < delay {
                1.
            } else if self.reduced {
                0.
            } else {
                let fade = (1. - at.elapsed().saturating_sub(delay).as_secs_f32() / 0.12).max(0.);
                if fade > 0. {
                    w.request_animation_frame()
                }
                fade
            }
        } else {
            0.
        };
        drop(thumb);
        if alpha > 0. {
            let width = px(if active { 5. } else { 4. });
            let rect = Bounds::new(
                point(area.right() - width - px(3.), top),
                size(width, length),
            );
            w.paint_quad(
                fill(
                    rect,
                    self.ink.opacity(alpha * if active { 0.29 } else { 0.16 }),
                )
                .corner_radii(width / 2.),
            );
        }
        let grab = state.clone();
        let jump = handle.clone();
        let to_offset = move |cursor: Pixels, anchor: Pixels| {
            -limit * ((cursor - anchor - area.top() - px(3.)) / travel).clamp(0., 1.)
        };
        w.on_mouse_event(move |event: &MouseDownEvent, phase, w, cx| {
            if !phase.capture() || event.button != MouseButton::Left || !edge.is_hovered(w) {
                return;
            }
            let point = event.position.y;
            let inset = if point >= top && point <= top + length {
                point - top
            } else {
                length / 2.
            };
            grab.borrow_mut().grab = Some(inset);
            let mut next = jump.offset();
            next.y = to_offset(point, inset);
            jump.set_offset(next);
            cx.stop_propagation();
            w.refresh();
        });
        let moving = state.clone();
        w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
            if !phase.capture() {
                return;
            }
            let mut state = moving.borrow_mut();
            if state.hover != edge.is_hovered(w) {
                w.refresh()
            }
            if event.pressed_button != Some(MouseButton::Left) {
                state.grab = None;
                return;
            }
            if let Some(delta) = state.grab {
                let mut next = handle.offset();
                next.y = to_offset(event.position.y, delta);
                handle.set_offset(next);
                cx.stop_propagation();
                w.refresh();
            }
        });
        w.on_mouse_event(move |_: &MouseUpEvent, phase, w, cx| {
            if phase.capture() && state.borrow_mut().grab.take().is_some() {
                cx.stop_propagation();
                w.refresh();
            }
        });
    }
}
