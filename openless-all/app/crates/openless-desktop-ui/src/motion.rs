use crate::Page;
use egui::{emath::TSTransform, pos2, vec2, Color32, Context, Id, Pos2, Rect, Stroke, Ui, Vec2};

// ── Semantic Motion Tokens (`vibedesign.tips` No. 011 Easing Curves) ────────

/// Smooth arrival for overlays, toasts, hover & press feedback.
pub(crate) const EASE_OUT: [f32; 4] = [0.0, 0.0, 0.58, 1.0];
/// Responsive arrival for modals, page transitions, and UI snaps (zero overshoot).
pub(crate) const EASE_OUT_STRONG: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
/// Clean rapid departure for exits ONLY (shorter than enter).
pub(crate) const EASE_IN: [f32; 4] = [0.42, 0.0, 1.0, 1.0];
/// Balanced acceleration & deceleration for on-screen moves (sliding pills, accordions, reorder).
pub(crate) const EASE_IN_OUT: [f32; 4] = [0.42, 0.0, 0.58, 1.0];
/// Playful ~10% overshoot strictly for micro-elements (<= 64px: checkmarks, badges, switch knobs).
pub(crate) const EASE_OVERSHOOT: [f32; 4] = [0.34, 1.56, 0.64, 1.0];
/// Gentle tactile spring for switches and drag-ripple settling.
pub(crate) const EASE_SPRING_SOFT: [f32; 4] = [0.2, 1.18, 0.36, 1.0];

pub(crate) const DURATION_HOVER: f32 = 0.12;
pub(crate) const DURATION_EXIT: f32 = 0.14;
pub(crate) const DURATION_SM: f32 = 0.18;
pub(crate) const DURATION_MOVE: f32 = 0.20;
pub(crate) const DURATION_MD: f32 = 0.24;

pub(crate) fn ease_out(t: f32) -> f32 {
    bezier(t, EASE_OUT)
}

pub(crate) fn ease_out_strong(t: f32) -> f32 {
    bezier(t, EASE_OUT_STRONG)
}

pub(crate) fn ease_in(t: f32) -> f32 {
    bezier(t, EASE_IN)
}

pub(crate) fn ease_in_out(t: f32) -> f32 {
    bezier(t, EASE_IN_OUT)
}

pub(crate) fn ease_overshoot(t: f32) -> f32 {
    bezier(t, EASE_OVERSHOOT)
}

pub(crate) fn ease_spring_soft(t: f32) -> f32 {
    bezier(t, EASE_SPRING_SOFT)
}

pub(crate) fn spring_bool(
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

/// Animate a floating-point scalar smoothly toward `target` using an exponential decay.
pub(crate) fn damp_value(ui: &Ui, id: Id, target: f32, half_life: f32) -> f32 {
    if ui.style().animation_time == 0.0 {
        return target;
    }
    let now = ui.ctx().time();
    let frame = ui.ctx().cumulative_frame_nr();
    #[derive(Clone, Copy)]
    struct State {
        value: f32,
        last_time: f64,
        frame: u64,
    }
    let (value, moving) = ui.ctx().data_mut(|data| {
        let state = data.get_temp_mut_or(
            id,
            State {
                value: target,
                last_time: now,
                frame,
            },
        );
        if frame > state.frame + 2 {
            state.value = target;
        } else {
            let dt = (now - state.last_time).clamp(0.0, 0.05) as f32;
            let k = 1.0 - 0.5_f32.powf(dt / half_life.max(0.005));
            state.value += (target - state.value) * k;
            if (target - state.value).abs() < 0.05 {
                state.value = target;
            }
        }
        state.last_time = now;
        state.frame = frame;
        (state.value, (target - state.value).abs() >= 0.05)
    });
    if moving {
        ui.ctx().request_repaint();
    }
    value
}

#[derive(Clone, Copy)]
struct EnterMotion {
    started: f64,
    frame: u64,
}

/// Modal entrance (`vibedesign.tips` No. 011 & 027):
/// Large containers (>64px) MUST NOT overshoot — use `EASE_OUT_STRONG` over 240ms
/// (`0.96 -> 1.0` scale, `10px -> 0` rise) with opacity finishing early (`110ms EASE_OUT`,
/// starting at `0.32` so frame 0 is crisp and visible).
pub(crate) fn paint_modal_enter(ui: &mut Ui, id: Id, draw: impl FnOnce(&mut Ui)) {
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
    if elapsed >= DURATION_MD {
        draw(ui);
        return;
    }
    ui.ctx().request_repaint();
    let t = bezier((elapsed / DURATION_MD).clamp(0.0, 1.0), EASE_OUT_STRONG);
    let opacity = 0.32 + 0.68 * bezier((elapsed / 0.11).clamp(0.0, 1.0), EASE_OUT);
    let layer = ui.layer_id();
    let start = ui
        .ctx()
        .graphics_mut(|graphics| graphics.entry(layer).next_idx());
    ui.multiply_opacity(opacity);
    draw(ui);
    let rect = ui.min_rect();
    let pivot = rect.center();
    let scaling = 0.96 + 0.04 * t;
    let translation = pivot.to_vec2() * (1.0 - scaling) + vec2(0.0, 10.0 * (1.0 - t));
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
pub(crate) fn bezier(progress: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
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
/// Uses `EASE_IN_OUT` (`200ms`) per `vibedesign.tips` No. 011 for on-screen sliding indicators.
pub(crate) fn selection_rect(ui: &Ui, selected: Id, rect: Rect) -> Rect {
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
        let elapsed = ((now - slide.started) / DURATION_MOVE as f64) as f32;
        slide.painted = if elapsed < 1.0 {
            let t = bezier(elapsed, EASE_IN_OUT);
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
pub(crate) struct PageTransition {
    current: Page,
    target: Page,
    started: Option<f64>,
}

/// Full-page transition (`vibedesign.tips` No. 011 & 027):
/// Crisp `EASE_IN` exit (`60ms`) followed by `EASE_OUT_STRONG` enter (`150ms`) with zero overshoot
/// and early opacity completion.
impl PageTransition {
    pub(crate) fn frame(&mut self, ui: &Ui, target: Page, reduced: bool) -> (Page, Pose) {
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
        const EXIT_SECS: f32 = 0.06;
        const ENTER_SECS: f32 = 0.15;
        let elapsed = (now - started) as f32;
        if elapsed >= EXIT_SECS + ENTER_SECS {
            self.started = None;
            self.current = target;
            return (target, Pose::default());
        }
        ui.ctx().request_repaint();
        if elapsed < EXIT_SECS {
            let p = (elapsed / EXIT_SECS).clamp(0.0, 1.0);
            let exit = bezier(p, EASE_IN);
            (
                self.current,
                Pose {
                    offset: -exit,
                    opacity: (1.0 - exit).max(0.0),
                },
            )
        } else {
            self.current = target;
            let p = ((elapsed - EXIT_SECS) / ENTER_SECS).clamp(0.0, 1.0);
            let enter = bezier(p, EASE_OUT_STRONG);
            let fade = bezier((p / 0.65).clamp(0.0, 1.0), EASE_OUT);
            (
                target,
                Pose {
                    offset: 1.0 - enter,
                    opacity: fade,
                },
            )
        }
    }
}

pub(crate) struct Pose {
    offset: f32,
    opacity: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            offset: 0.0,
            opacity: 1.0,
        }
    }
}

impl Pose {
    pub(crate) fn paint(self, ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
        if self.offset == 0.0 && self.opacity >= 1.0 {
            draw(ui);
            return;
        }
        let amount = self.offset.abs();
        let layer = ui.layer_id();
        let pivot = ui.max_rect().center();
        let start = ui
            .ctx()
            .graphics_mut(|graphics| graphics.entry(layer).next_idx());
        ui.multiply_opacity(self.opacity.clamp(0.0, 1.0));
        draw(ui);
        let scaling = 1.0 - amount * 0.006;
        let translation = pivot.to_vec2() * (1.0 - scaling) + vec2(0.0, 6.0 * self.offset);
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

// ── Intent-Aware Hover Group Warm-Up (`vibedesign.tips` No. 025) ────────────

#[derive(Clone, Copy, Default)]
struct HoverGroupState {
    active_item: Option<Id>,
    started_at: f64,
    last_hovered_at: f64,
    warmed: bool,
}

/// Returns `true` when the tooltip for `item_id` inside `group_id` should be shown:
/// - Initial hover waits `warmup_secs` (default 360ms) to filter accidental sweeps.
/// - Once warmed, moving to any sibling in the same group triggers in 0ms.
/// - Leaving the entire group for `0.40s` cools down back to the initial delay.
pub(crate) fn hover_group_ready(
    ui: &Ui,
    group_id: Id,
    item_id: Id,
    hovered: bool,
    warmup_secs: f64,
) -> bool {
    let now = ui.ctx().time();
    const COOLDOWN_SECS: f64 = 0.40;
    let mut repaint_in: Option<f64> = None;
    let ready = ui.ctx().data_mut(|data| {
        let state = data.get_temp_mut_or_default::<HoverGroupState>(group_id);
        if state.warmed && now - state.last_hovered_at > COOLDOWN_SECS {
            state.warmed = false;
        }
        if !hovered {
            if state.active_item == Some(item_id) {
                state.active_item = None;
            }
            return false;
        }
        state.last_hovered_at = now;
        if state.active_item != Some(item_id) {
            state.active_item = Some(item_id);
            state.started_at = now;
        }
        if state.warmed || ui.style().animation_time == 0.0 {
            state.warmed = true;
            return true;
        }
        let remaining = (state.started_at + warmup_secs) - now;
        if remaining <= 0.0 {
            state.warmed = true;
            true
        } else {
            repaint_in = Some(remaining);
            false
        }
    });
    if let Some(secs) = repaint_in {
        ui.ctx().request_repaint_after_secs(secs as f32);
    }
    ready
}

// ── Cursor-Following Tooltip with 24px Hysteresis (`vibedesign.tips` No. 009 & 026) ──

#[derive(Clone, Copy, Default)]
struct CursorTipFlip {
    flipped_left: bool,
}

/// Paints a crisp floating data pill following `pointer` inside the viewport (`16px` safe inset),
/// flipping to the left near the right edge with `24px` hysteresis so boundary hovering never jitters.
pub(crate) fn cursor_tip(ui: &Ui, id: Id, pointer: Pos2, primary: &str, secondary: Option<&str>) {
    let viewport = ui.ctx().content_rect().shrink(16.0);
    let dark = ui.visuals().dark_mode;
    let bg = if dark {
        Color32::from_rgb(38, 39, 44)
    } else {
        Color32::from_rgb(24, 24, 28)
    };
    let border = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 28)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 20)
    };
    let fg = Color32::from_rgb(250, 250, 252);
    let sub_fg = Color32::from_rgb(176, 178, 188);

    let layer = egui::LayerId::new(egui::Order::Tooltip, id);
    let painter = ui.ctx().layer_painter(layer);
    let g_primary = painter.layout_no_wrap(primary.to_owned(), crate::ui::medium(12.0), fg);
    let g_secondary = secondary
        .filter(|s| !s.is_empty())
        .map(|s| painter.layout_no_wrap(s.to_owned(), egui::FontId::monospace(11.5), sub_fg));

    let pad = vec2(10.0, 6.0);
    let gap = if g_secondary.is_some() { 2.0 } else { 0.0 };
    let text_w = g_primary
        .size()
        .x
        .max(g_secondary.as_ref().map_or(0.0, |g| g.size().x));
    let text_h = g_primary.size().y + gap + g_secondary.as_ref().map_or(0.0, |g| g.size().y);
    let size = vec2(text_w + pad.x * 2.0, text_h + pad.y * 2.0);

    const CURSOR_GAP: f32 = 14.0;
    const HYSTERESIS: f32 = 24.0;
    let flipped_left = ui.ctx().data_mut(|data| {
        let state = data.get_temp_mut_or_default::<CursorTipFlip>(id.with("flip"));
        let right_edge = pointer.x + CURSOR_GAP + size.x;
        if !state.flipped_left && right_edge > viewport.right() {
            state.flipped_left = true;
        } else if state.flipped_left && right_edge + HYSTERESIS < viewport.right() {
            state.flipped_left = false;
        }
        state.flipped_left
    });

    let mut x = if flipped_left {
        pointer.x - CURSOR_GAP - size.x
    } else {
        pointer.x + CURSOR_GAP
    };
    let mut y = pointer.y + CURSOR_GAP;
    if y + size.y > viewport.bottom() {
        y = pointer.y - CURSOR_GAP - size.y;
    }
    x = x.clamp(viewport.left(), (viewport.right() - size.x).max(viewport.left()));
    y = y.clamp(viewport.top(), (viewport.bottom() - size.y).max(viewport.top()));

    let rect = Rect::from_min_size(pos2(x, y), size);
    // Subtle drop shadow + hairline rim
    painter.rect_filled(
        rect.translate(vec2(0.0, 3.0)),
        9.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 56),
    );
    painter.rect_filled(rect, 9.0, bg);
    painter.rect_stroke(rect, 9.0, Stroke::new(0.8, border), egui::StrokeKind::Inside);

    let text_origin = rect.min + pad;
    painter.galley(text_origin, g_primary, fg);
    if let Some(sub) = g_secondary {
        let sub_origin = pos2(text_origin.x, rect.max.y - pad.y - sub.size().y);
        painter.galley(sub_origin, sub, sub_fg);
    }
}

// ── Floating Toast Queue (`vibedesign.tips` No. 016 Toast vs Notification) ──

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToastTone {
    Success,
    Info,
    Error,
}

#[derive(Clone)]
struct ToastEntry {
    id: u64,
    message: String,
    tone: ToastTone,
    created_at: f64,
    duration: f64,
    hovered_paused_at: Option<f64>,
}

#[derive(Clone, Default)]
struct ToastQueue {
    next_id: u64,
    items: Vec<ToastEntry>,
}

fn toast_queue_id() -> Id {
    Id::unique("openless-toast-queue")
}

/// Push a user-triggered floating Toast confirmation (e.g., "Copied", "Saved").
/// Auto-dismisses in 2.6s (pauses while hovered), zero layout shift, deduplicates identical active toasts.
pub(crate) fn push_toast(ctx: &Context, message: impl Into<String>, tone: ToastTone) {
    let message = message.into();
    if message.trim().is_empty() {
        return;
    }
    let now = ctx.time();
    ctx.data_mut(|data| {
        let queue = data.get_temp_mut_or_default::<ToastQueue>(toast_queue_id());
        if let Some(existing) = queue.items.iter_mut().find(|item| item.message == message) {
            existing.created_at = now;
            existing.tone = tone;
            existing.hovered_paused_at = None;
            return;
        }
        queue.next_id += 1;
        let id = queue.next_id;
        queue.items.push(ToastEntry {
            id,
            message,
            tone,
            created_at: now,
            duration: 2.6,
            hovered_paused_at: None,
        });
        if queue.items.len() > 3 {
            queue.items.remove(0);
        }
    });
    ctx.request_repaint();
}

/// Paints active floating toasts anchored safely above the bottom window edge (`20px` inset).
pub(crate) fn paint_toasts(ui: &Ui) {
    let ctx = ui.ctx();
    let now = ctx.time();
    let reduced = ui.style().animation_time == 0.0;
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let viewport = ctx.content_rect();

    let mut entries = ctx.data_mut(|data| {
        let queue = data.get_temp_mut_or_default::<ToastQueue>(toast_queue_id());
        queue
            .items
            .retain(|item| now - item.created_at < item.duration + DURATION_EXIT as f64);
        queue.items.clone()
    });
    if entries.is_empty() {
        return;
    }

    let dark = ui.visuals().dark_mode;
    let bg = if dark {
        Color32::from_rgb(38, 39, 44)
    } else {
        Color32::from_rgb(24, 24, 28)
    };
    let border = Color32::from_rgba_unmultiplied(255, 255, 255, if dark { 28 } else { 22 });
    let fg = Color32::from_rgb(250, 250, 252);
    let layer = egui::LayerId::new(egui::Order::Foreground, toast_queue_id());
    let painter = ctx.layer_painter(layer);

    let mut bottom_y = viewport.bottom() - 22.0;
    let mut needs_repaint = false;
    let mut hovered_ids = Vec::new();

    for entry in entries.iter().rev() {
        let elapsed = (now - entry.created_at).max(0.0) as f32;
        let enter_p = if reduced {
            1.0
        } else {
            (elapsed / 0.20).clamp(0.0, 1.0)
        };
        let exit_start = entry.duration as f32;
        let exit_p = if elapsed > exit_start {
            if reduced {
                1.0
            } else {
                ((elapsed - exit_start) / DURATION_EXIT).clamp(0.0, 1.0)
            }
        } else {
            0.0
        };
        if enter_p < 1.0 || exit_p > 0.0 {
            needs_repaint = true;
        }
        let enter_t = bezier(enter_p, EASE_OUT_STRONG);
        let exit_t = bezier(exit_p, EASE_IN);
        let alpha = (bezier((enter_p / 0.55).clamp(0.0, 1.0), EASE_OUT) * (1.0 - exit_t))
            .clamp(0.0, 1.0);
        let y_shift = 10.0 * (1.0 - enter_t) + 6.0 * exit_t;

        let galley = painter.layout_no_wrap(entry.message.clone(), crate::ui::medium(13.0), fg);
        let pill_w = (galley.size().x + 48.0).min(viewport.width() - 40.0);
        let pill_h = 36.0;
        let rect = Rect::from_min_size(
            pos2(viewport.center().x - pill_w / 2.0, bottom_y - pill_h + y_shift),
            vec2(pill_w, pill_h),
        );
        if pointer.is_some_and(|p| rect.contains(p)) && exit_p == 0.0 {
            hovered_ids.push(entry.id);
        }

        let shadow = Color32::from_rgba_unmultiplied(0, 0, 0, (68.0 * alpha) as u8);
        painter.rect_filled(rect.translate(vec2(0.0, 4.0)), 18.0, shadow);
        painter.rect_filled(rect, 18.0, bg.gamma_multiply(alpha));
        painter.rect_stroke(
            rect,
            18.0,
            Stroke::new(0.8, border.gamma_multiply(alpha)),
            egui::StrokeKind::Inside,
        );

        let (icon_name, icon_color) = match entry.tone {
            ToastTone::Success => ("check", Color32::from_rgb(74, 222, 128)),
            ToastTone::Info => ("info", Color32::from_rgb(116, 183, 255)),
            ToastTone::Error => ("alert", Color32::from_rgb(248, 113, 113)),
        };
        let icon_center = rect.left_center() + vec2(18.0, 0.0);
        // Paint icon via overlay child painter at foreground layer
        paint_icon_on_layer(ui, &painter, icon_name, icon_center, 14.0, icon_color.gamma_multiply(alpha));
        painter.galley(
            pos2(rect.min.x + 32.0, rect.center().y - galley.size().y / 2.0),
            galley,
            fg.gamma_multiply(alpha),
        );

        bottom_y -= pill_h + 8.0;
    }

    // Pause expiry while pointer hovers over a toast.
    if !hovered_ids.is_empty() {
        ctx.data_mut(|data| {
            let queue = data.get_temp_mut_or_default::<ToastQueue>(toast_queue_id());
            for item in &mut queue.items {
                if hovered_ids.contains(&item.id) {
                    item.created_at = now - (item.duration - 0.9).max(0.25);
                    item.hovered_paused_at = Some(now);
                }
            }
        });
    }
    entries.clear();

    if needs_repaint {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after_secs(0.15);
    }
}

fn paint_icon_on_layer(
    ui: &Ui,
    painter: &egui::Painter,
    name: &str,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    static GLYPHS: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let glyphs = GLYPHS.get_or_init(|| {
        let mut data: serde_json::Value =
            serde_json::from_str(include_str!("../icons.json")).expect("desktop icons");
        data["icons"].take()
    });
    let Some(svg) = glyphs[name].as_str() else {
        return;
    };
    if let Some(texture) = openless_capsule::icons::svg_texture(ui.ctx(), name, svg, size) {
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            color,
        );
    }
}

// ── Buffered Streaming Text (`vibedesign.tips` No. 030 Streaming Text) ──────

#[derive(Clone, Copy)]
struct StreamState {
    revealed: f32,
    last_time: f64,
    last_len: usize,
}

/// Smoothly reveals streaming AI text from a backlog buffer so irregular network chunks
/// glide at a steady pace (~0.35s adaptive window while streaming; drains in ~0.28s on finish).
/// Historical settled turns (`!streaming` on first observation) render immediately in full.
pub(crate) fn stream_reveal_chars(
    ui: &Ui,
    id: Id,
    total_chars: usize,
    streaming: bool,
) -> (usize, bool) {
    if total_chars == 0 || ui.style().animation_time == 0.0 {
        return (total_chars, false);
    }
    let now = ui.ctx().time();
    let (revealed, active) = ui.ctx().data_mut(|data| {
        let state = data.get_temp_mut_or(
            id.with("stream-buf"),
            StreamState {
                revealed: if streaming { 0.0 } else { total_chars as f32 },
                last_time: now,
                last_len: total_chars,
            },
        );
        if total_chars < state.last_len {
            state.revealed = (total_chars as f32).min(state.revealed);
        }
        state.last_len = total_chars;
        let dt = (now - state.last_time).clamp(0.0, 0.05) as f32;
        state.last_time = now;

        let target = total_chars as f32;
        let backlog = (target - state.revealed).max(0.0);
        if backlog > 0.001 {
            let rate = if streaming {
                (backlog / 0.35).max(20.0)
            } else {
                (backlog / 0.22).max(48.0)
            };
            state.revealed = (state.revealed + rate * dt).min(target);
        }
        let shown = (state.revealed.ceil() as usize).min(total_chars);
        (shown, shown < total_chars)
    });
    if active {
        ui.ctx().request_repaint();
    }
    (revealed, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints_and_monotonic_curves() {
        for curve in [EASE_OUT, EASE_OUT_STRONG, EASE_IN, EASE_IN_OUT] {
            assert_eq!(bezier(0.0, curve), 0.0);
            assert_eq!(bezier(1.0, curve), 1.0);
            let mut prev = 0.0;
            for step in 1..=20 {
                let v = bezier(step as f32 / 20.0, curve);
                assert!(v >= prev - 1e-4, "curve must be monotonic");
                prev = v;
            }
        }
        // Overshoot curve must peak > 1.0 then settle back to 1.0.
        let peak = (1..20)
            .map(|i| bezier(i as f32 / 20.0, EASE_OVERSHOOT))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.04, "overshoot should exceed 1.0, got {peak}");
        assert_eq!(bezier(1.0, EASE_OVERSHOOT), 1.0);
    }
}
