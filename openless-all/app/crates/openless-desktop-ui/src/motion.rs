use crate::Page;
use egui::{emath::TSTransform, vec2, Id, Rect, Ui};

pub(super) const EASE_OUT: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
pub(super) const EASE_SPRING: [f32; 4] = [0.18, 1.32, 0.32, 1.0];
pub(super) const EASE_SPRING_SOFT: [f32; 4] = [0.2, 1.24, 0.36, 1.0];

pub(super) fn ease_out(t: f32) -> f32 {
    bezier(t, EASE_OUT)
}

pub(super) fn ease_spring_soft(t: f32) -> f32 {
    bezier(t, EASE_SPRING_SOFT)
}

pub(super) fn spring_bool(
    ui: &Ui,
    id: Id,
    target: bool,
    duration: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    if ui.style().animation_time == 0.0 {
        return if target { 1.0 } else { 0.0 };
    }
    ui.ctx()
        .animate_bool_with_time_and_easing(id, target, duration, easing)
}

#[derive(Clone, Copy)]
struct EnterMotion {
    started: f64,
    frame: u64,
}

/// 1:1 translation of `ol-modal-card-in` (`motion.css`: 260ms spring scale 0.94->1.0, 8px->0, 110ms fade).
pub(super) fn paint_modal_enter(ui: &mut Ui, id: Id, draw: impl FnOnce(&mut Ui)) {
    if ui.style().animation_time == 0.0 {
        draw(ui);
        return;
    }
    let now = ui.ctx().time();
    let frame = ui.ctx().cumulative_frame_nr();
    let elapsed = ui.ctx().data_mut(|data| {
        let state = data.get_temp_mut_or(
            id.with("modal-enter"),
            EnterMotion {
                started: now,
                frame,
            },
        );
        if frame > state.frame + 2 {
            state.started = now;
        }
        state.frame = frame;
        (now - state.started) as f32
    });
    if elapsed >= 0.22 {
        draw(ui);
        return;
    }
    ui.ctx().request_repaint();
    let t = bezier((elapsed / 0.22).clamp(0.0, 1.0), EASE_SPRING);
    let opacity = 0.28 + 0.72 * bezier((elapsed / 0.11).clamp(0.0, 1.0), EASE_OUT);
    let layer = ui.layer_id();
    let start = ui
        .ctx()
        .graphics_mut(|graphics| graphics.entry(layer).next_idx());
    ui.multiply_opacity(opacity);
    draw(ui);
    let rect = ui.min_rect();
    let pivot = rect.center();
    let scaling = 0.94 + 0.06 * t;
    let translation = pivot.to_vec2() * (1.0 - scaling) + vec2(0.0, 8.0 * (1.0 - t));
    ui.ctx().graphics_mut(|graphics| {
        let shapes = graphics.entry(layer);
        let end = shapes.next_idx();
        shapes.transform_after_rounding_range(
            start,
            end,
            TSTransform {
                scaling,
                translation,
            },
        );
    });
}

/// CSS cubic-bezier defines time on the x axis, not the curve parameter.
pub(super) fn bezier(progress: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    if progress <= 0.0 || progress >= 1.0 {
        return progress.clamp(0.0, 1.0);
    }
    let evaluate = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let mid = (low + high) * 0.5;
        if evaluate(mid, x1, x2) < progress {
            low = mid;
        } else {
            high = mid;
        }
    }
    evaluate((low + high) * 0.5, y1, y2)
}

#[derive(Clone, Copy)]
struct SelectionMotion {
    selected: Id,
    from: Rect,
    painted: Rect,
    started: f64,
    frame: u64,
}

/// Keep the selection in track coordinates so scrolling never moves it off the control.
pub(super) fn selection_rect(ui: &Ui, selected: Id, rect: Rect) -> Rect {
    let origin = ui.min_rect().min.to_vec2();
    let target = rect.translate(-origin);
    let now = ui.ctx().time();
    let frame = ui.ctx().cumulative_frame_nr();
    let keyboard =
        ui.memory(|memory| memory.has_focus(selected)) && !ui.rect_contains_pointer(rect);
    let animate = !keyboard && ui.style().animation_time > 0.0;
    let key = ui.unique_id().with("segment-motion");
    let (painted, moving) = ui.ctx().data_mut(|data| {
        let slide = data.get_temp_mut_or(
            key,
            SelectionMotion {
                selected,
                from: target,
                painted: target,
                started: now - 1.0,
                frame,
            },
        );
        if !animate || frame > slide.frame + 1 {
            slide.started = now - 1.0;
        } else if selected != slide.selected {
            slide.from = slide.painted;
            slide.started = now;
        }
        slide.frame = frame;
        slide.selected = selected;
        let elapsed = ((now - slide.started) / 0.18) as f32;
        slide.painted = if elapsed < 1.0 {
            let t = bezier(elapsed, [0.22, 1.0, 0.36, 1.0]);
            Rect::from_min_max(
                slide.from.min.lerp(target.min, t),
                slide.from.max.lerp(target.max, t),
            )
        } else {
            target
        };
        (slide.painted, elapsed < 1.0)
    });
    if moving {
        ui.ctx().request_repaint();
    }
    painted.translate(origin)
}

#[derive(Default)]
pub(super) struct PageTransition {
    current: Page,
    target: Page,
    started: Option<f64>,
}

impl PageTransition {
    pub(super) fn frame(&mut self, ui: &Ui, target: Page, reduced: bool) -> (Page, Pose) {
        let now = ui.ctx().time();
        if reduced {
            self.current = target;
            self.started = None;
        } else if target != self.target {
            self.started = (self.current != target).then_some(now);
        }
        self.target = target;
        let Some(started) = self.started else {
            return (target, Pose::default());
        };
        let elapsed = ((now - started) / 0.035) as f32;
        if elapsed >= 2.0 {
            self.started = None;
            self.current = target;
            return (target, Pose::default());
        }
        ui.ctx().request_repaint();
        if elapsed < 1.0 {
            let exit = bezier(elapsed, [0.32, 0.0, 0.67, 0.0]);
            (self.current, Pose { offset: -exit })
        } else {
            self.current = target;
            let enter = bezier(elapsed - 1.0, [0.2, 1.32, 0.36, 1.0]);
            (
                target,
                Pose {
                    offset: 1.0 - enter,
                },
            )
        }
    }
}

#[derive(Default)]
pub(super) struct Pose {
    offset: f32,
}

impl Pose {
    pub(super) fn paint(self, ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
        if self.offset == 0.0 {
            draw(ui);
            return;
        }
        let amount = self.offset.abs();
        let layer = ui.layer_id();
        let pivot = ui.max_rect().center();
        let start = ui
            .ctx()
            .graphics_mut(|graphics| graphics.entry(layer).next_idx());
        ui.multiply_opacity((1.0 - amount).max(0.0));
        draw(ui);
        let scaling = 1.0 - amount * 0.008;
        let translation = pivot.to_vec2() * (1.0 - scaling) + vec2(0.0, 5.0 * self.offset);
        ui.ctx().graphics_mut(|graphics| {
            let shapes = graphics.entry(layer);
            let end = shapes.next_idx();
            shapes.transform_after_rounding_range(
                start,
                end,
                TSTransform {
                    scaling,
                    translation,
                },
            );
        });
    }
}
