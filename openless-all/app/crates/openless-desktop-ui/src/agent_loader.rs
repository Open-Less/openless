//! Procedural Rose-curve AI Agent Loader (`vibedesign.tips` No. 031 Agent Loaders).
//!
//! Draws a single mathematical polar rose curve `r(θ)` resampled uniformly by arc length
//! across 5 semantic states (`Thinking`, `Working`, `Waiting`, `Done`, `Error`):
//! - Morphs point-by-point in 520ms (`EASE_OUT_STRONG`) between active states.
//! - Uses opaque blended colors (`surface_bg.lerp_to_gamma(ink, w)`) to avoid overlapping
//!   round-cap seam artifacts.
//! - On `Done` / `Error`, fades out the curve then writes a checkmark or cross stroke-by-stroke
//!   (with subtle damped horizontal shake on `Error`).

use crate::motion::{bezier, EASE_OUT, EASE_OUT_STRONG};
use egui::{pos2, vec2, Color32, Id, Pos2, Sense, Stroke, Ui, Vec2};
use std::f32::consts::TAU;

const SAMPLES: usize = 120;
const MORPH_SECS: f32 = 0.52;
const FADE_SECS: f32 = 0.22;
const WRITE_SECS: f32 = 0.36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentState {
    Thinking,
    Working,
    Waiting,
    Done,
    Error,
}

#[derive(Clone)]
struct LoaderMemory {
    state: AgentState,
    prev_state: AgentState,
    changed_at: f64,
    phase: f32,
    rotation: f32,
    speed: f32,
    rot_speed: f32,
    track_weight: f32,
    last_time: f64,
    from_pts: [Vec2; SAMPLES],
    to_pts: [Vec2; SAMPLES],
}

fn rose_params(state: AgentState) -> (f32, f32, f32, f32) {
    // (petals k, head rev/sec, outer rotation rad/sec, track contrast weight)
    match state {
        AgentState::Thinking => (3.0, 0.52, 0.0, 0.20),
        AgentState::Working => (5.0, 0.82, 0.55, 0.22),
        AgentState::Waiting => (4.0, 0.28, 0.0, 0.14),
        AgentState::Done | AgentState::Error => (3.0, 0.0, 0.0, 0.0),
    }
}

fn lerp_vec2(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    a + (b - a) * t
}

/// Samples a smooth closed polar rose `r(θ) = 0.68 + 0.32 * cos(k * θ)` uniformly by arc length
/// on the unit circle (`|p| <= 1.0`), preserving crisp petal separation at 18–22px sizes.
fn sample_rose_arc_length(petals: f32) -> [Vec2; SAMPLES] {
    const DENSE: usize = 600;
    let mut dense = Vec::with_capacity(DENSE + 1);
    let mut cum = Vec::with_capacity(DENSE + 1);
    let mut total_len = 0.0_f32;

    for i in 0..=DENSE {
        let theta = TAU * (i as f32 / DENSE as f32);
        let r = 0.68 + 0.32 * (petals * theta).cos();
        let p = vec2(r * theta.cos(), r * theta.sin());
        if i > 0 {
            total_len += (p - dense[i - 1]).length();
        }
        dense.push(p);
        cum.push(total_len);
    }

    let mut out = [Vec2::ZERO; SAMPLES];
    let mut cursor = 0usize;
    for (idx, slot) in out.iter_mut().enumerate() {
        let target = total_len * (idx as f32 / SAMPLES as f32);
        while cursor + 1 < DENSE && cum[cursor + 1] < target {
            cursor += 1;
        }
        let seg_start = cum[cursor];
        let seg_len = (cum[cursor + 1] - seg_start).max(1e-5);
        let frac = ((target - seg_start) / seg_len).clamp(0.0, 1.0);
        *slot = lerp_vec2(dense[cursor], dense[cursor + 1], frac);
    }
    out
}

/// Paints the Rose-curve Agent Loader into an exact `size × size` square.
/// `surface_bg` is used for opaque ink mixing so overlapping strokes never show dark dots.
pub(crate) fn paint_loader(
    ui: &mut Ui,
    id: Id,
    state: AgentState,
    size: f32,
    surface_bg: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let ink = ui.visuals().text_color();
    let reduced = ui.style().animation_time == 0.0;
    let now = ui.ctx().time();

    if reduced {
        paint_static(ui, rect, state, surface_bg, ink);
        return;
    }

    let (pts, phase, rotation, track_w, state_elapsed, is_terminal, prev_was_active) =
        ui.ctx().data_mut(|data| {
            let mem = data.get_temp_mut_or_insert_with(id.with("agent-loader"), || {
                let (k, speed, rot_speed, track_w) = rose_params(state);
                let pts = sample_rose_arc_length(k);
                LoaderMemory {
                    state,
                    prev_state: state,
                    changed_at: now - 1.0,
                    phase: 0.0,
                    rotation: 0.0,
                    speed,
                    rot_speed,
                    track_weight: track_w,
                    last_time: now,
                    from_pts: pts,
                    to_pts: pts,
                }
            });

            if mem.state != state {
                // Capture current interpolated geometry as morph start
                let prev_elapsed = (now - mem.changed_at).max(0.0) as f32;
                let prev_t = bezier((prev_elapsed / MORPH_SECS).clamp(0.0, 1.0), EASE_OUT_STRONG);
                let mut current_pts = [Vec2::ZERO; SAMPLES];
                for i in 0..SAMPLES {
                    current_pts[i] = lerp_vec2(mem.from_pts[i], mem.to_pts[i], prev_t);
                }
                mem.prev_state = mem.state;
                mem.state = state;
                mem.changed_at = now;
                mem.from_pts = current_pts;
                if !matches!(state, AgentState::Done | AgentState::Error) {
                    let (k, _, _, _) = rose_params(state);
                    mem.to_pts = sample_rose_arc_length(k);
                }
            }

            let dt = (now - mem.last_time).clamp(0.0, 0.05) as f32;
            mem.last_time = now;

            let (_, target_speed, target_rot, target_track) = rose_params(state);
            let follow = 1.0 - 0.5_f32.powf(dt / 0.14);
            mem.speed += (target_speed - mem.speed) * follow;
            mem.rot_speed += (target_rot - mem.rot_speed) * follow;
            mem.track_weight += (target_track - mem.track_weight) * follow;

            mem.phase = (mem.phase + mem.speed * dt).fract();
            mem.rotation = (mem.rotation + mem.rot_speed * dt) % TAU;

            let elapsed = (now - mem.changed_at).max(0.0) as f32;
            let morph_t = bezier((elapsed / MORPH_SECS).clamp(0.0, 1.0), EASE_OUT_STRONG);
            let mut blended = [Vec2::ZERO; SAMPLES];
            for i in 0..SAMPLES {
                blended[i] = lerp_vec2(mem.from_pts[i], mem.to_pts[i], morph_t);
            }
            let terminal = matches!(state, AgentState::Done | AgentState::Error);
            let prev_active = !matches!(mem.prev_state, AgentState::Done | AgentState::Error);
            (
                blended,
                mem.phase,
                mem.rotation,
                mem.track_weight,
                elapsed,
                terminal,
                prev_active,
            )
        });

    let center = rect.center();
    let radius = size * 0.42;
    let stroke_base = (size * 0.085).clamp(1.2, 2.2);

    if is_terminal {
        // Phase 1: curve fades out (0..FADE_SECS)
        if prev_was_active && state_elapsed < FADE_SECS {
            let fade = 1.0 - bezier((state_elapsed / FADE_SECS).clamp(0.0, 1.0), EASE_OUT);
            paint_curve(
                ui,
                center,
                radius,
                &pts,
                phase,
                rotation,
                track_w * fade,
                fade,
                stroke_base,
                surface_bg,
                ink,
            );
            ui.ctx().request_repaint();
            return;
        }
        // Phase 2: write check or cross stroke-by-stroke
        let write_start = if prev_was_active { FADE_SECS } else { 0.0 };
        let write_p = ((state_elapsed - write_start) / WRITE_SECS).clamp(0.0, 1.0);
        let shake = if state == AgentState::Error && state_elapsed > write_start + WRITE_SECS {
            let shake_t = ((state_elapsed - write_start - WRITE_SECS) / 0.24).clamp(0.0, 1.0);
            if shake_t < 1.0 {
                ui.ctx().request_repaint();
                (shake_t * TAU * 2.0).sin() * (1.0 - shake_t) * 2.2
            } else {
                0.0
            }
        } else {
            0.0
        };
        if write_p < 1.0 {
            ui.ctx().request_repaint();
        }
        paint_terminal_glyph(
            ui,
            pos2(center.x + shake, center.y),
            radius,
            state == AgentState::Done,
            write_p,
            stroke_base * 1.15,
            ink,
        );
        return;
    }

    // Active states continuously orbit
    ui.ctx().request_repaint();
    let enter_alpha = if !prev_was_active && state_elapsed < FADE_SECS {
        bezier((state_elapsed / FADE_SECS).clamp(0.0, 1.0), EASE_OUT)
    } else {
        1.0
    };
    paint_curve(
        ui,
        center,
        radius,
        &pts,
        phase,
        rotation,
        track_w * enter_alpha,
        enter_alpha,
        stroke_base,
        surface_bg,
        ink,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_curve(
    ui: &Ui,
    center: Pos2,
    radius: f32,
    pts: &[Vec2; SAMPLES],
    phase: f32,
    rotation: f32,
    track_weight: f32,
    head_alpha: f32,
    stroke_base: f32,
    surface_bg: Color32,
    ink: Color32,
) {
    let (sin_r, cos_r) = rotation.sin_cos();
    let to_screen = |v: Vec2| -> Pos2 {
        let rx = v.x * cos_r - v.y * sin_r;
        let ry = v.x * sin_r + v.y * cos_r;
        pos2(center.x + rx * radius, center.y + ry * radius)
    };

    let painter = ui.painter();
    let track_color = surface_bg.lerp_to_gamma(ink, track_weight.clamp(0.0, 1.0));
    let mut loop_pts = Vec::with_capacity(SAMPLES + 1);
    for &p in pts {
        loop_pts.push(to_screen(p));
    }
    loop_pts.push(loop_pts[0]);
    painter.add(egui::Shape::line(
        loop_pts.clone(),
        Stroke::new(stroke_base * 0.85, track_color),
    ));

    // Tapered comet tail using opaque blended colors (no seam dots).
    let tail_steps = 22usize;
    let head_f = phase * SAMPLES as f32;
    let head_idx = head_f.floor() as usize % SAMPLES;
    for step in 0..tail_steps {
        let t = (step + 1) as f32 / tail_steps as f32; // 0 = faint tail end, 1 = bright head
        let idx_a = (head_idx + SAMPLES - (tail_steps - step)) % SAMPLES;
        let idx_b = (idx_a + 1) % SAMPLES;
        let mix_w = (track_weight + (0.94 - track_weight) * t * t) * head_alpha;
        let color = surface_bg.lerp_to_gamma(ink, mix_w.clamp(0.0, 1.0));
        let width = stroke_base * (0.85 + 0.55 * t);
        painter.line_segment([loop_pts[idx_a], loop_pts[idx_b]], Stroke::new(width, color));
    }
}

fn paint_terminal_glyph(
    ui: &Ui,
    center: Pos2,
    radius: f32,
    is_check: bool,
    progress: f32,
    width: f32,
    ink: Color32,
) {
    let p = bezier(progress.clamp(0.0, 1.0), EASE_OUT_STRONG);
    let painter = ui.painter();
    let stroke = Stroke::new(width, ink);
    if is_check {
        let a = center + vec2(-radius * 0.62, radius * 0.05);
        let b = center + vec2(-radius * 0.12, radius * 0.55);
        let c = center + vec2(radius * 0.68, -radius * 0.48);
        let seg1 = (p / 0.42).clamp(0.0, 1.0);
        if seg1 > 0.0 {
            painter.line_segment([a, a.lerp(b, seg1)], stroke);
        }
        if p > 0.42 {
            let seg2 = ((p - 0.42) / 0.58).clamp(0.0, 1.0);
            painter.line_segment([b, b.lerp(c, seg2)], stroke);
        }
    } else {
        let d = radius * 0.52;
        let a1 = center + vec2(-d, -d);
        let b1 = center + vec2(d, d);
        let a2 = center + vec2(d, -d);
        let b2 = center + vec2(-d, d);
        let seg1 = (p / 0.5).clamp(0.0, 1.0);
        if seg1 > 0.0 {
            painter.line_segment([a1, a1.lerp(b1, seg1)], stroke);
        }
        if p > 0.5 {
            let seg2 = ((p - 0.5) / 0.5).clamp(0.0, 1.0);
            painter.line_segment([a2, a2.lerp(b2, seg2)], stroke);
        }
    }
}

fn paint_static(ui: &Ui, rect: egui::Rect, state: AgentState, surface_bg: Color32, ink: Color32) {
    let center = rect.center();
    let radius = rect.width() * 0.42;
    let width = (rect.width() * 0.095).clamp(1.2, 2.2);
    match state {
        AgentState::Done => paint_terminal_glyph(ui, center, radius, true, 1.0, width, ink),
        AgentState::Error => paint_terminal_glyph(ui, center, radius, false, 1.0, width, ink),
        active => {
            let (k, _, _, w) = rose_params(active);
            let pts = sample_rose_arc_length(k);
            paint_curve(ui, center, radius, &pts, 0.15, 0.0, w, 1.0, width, surface_bg, ink);
        }
    }
}

/// Paints a subtle passing light band over active agent status text (`vibedesign.tips` No. 031:
/// 2.2s period shimmer sweep; static muted ink when `reduce_motion` is enabled).
pub(crate) fn status_shimmer_label(ui: &mut Ui, text: &str, active: bool) {
    let base = ui.visuals().weak_text_color();
    if !active || ui.style().animation_time == 0.0 || text.is_empty() {
        ui.label(egui::RichText::new(text).size(12.5).color(base));
        return;
    }
    let ink = ui.visuals().text_color();
    let t = ((ui.ctx().time() % 2.2) / 2.2) as f32;
    ui.ctx().request_repaint();

    let mut job = egui::text::LayoutJob::default();
    let chars: Vec<char> = text.chars().collect();
    let count = chars.len().max(1) as f32;
    let band_pos = t * 1.6 - 0.3;
    for (idx, ch) in chars.iter().enumerate() {
        let pos = idx as f32 / count;
        let dist = (pos - band_pos).abs();
        let highlight = (1.0 - (dist / 0.24)).clamp(0.0, 1.0);
        let color = base.lerp_to_gamma(ink, highlight * highlight * 0.85);
        job.append(
            &ch.to_string(),
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.5),
                color,
                ..Default::default()
            },
        );
    }
    ui.label(job);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rose_arc_length_sampling_stays_bounded_and_uniform() {
        for petals in [3.0_f32, 4.0, 5.0] {
            let pts = sample_rose_arc_length(petals);
            let mut min_step = f32::MAX;
            let mut max_step = 0.0_f32;
            for i in 0..SAMPLES {
                let len = pts[i].length();
                assert!(len <= 1.01, "point exceeds unit circle: {len}");
                let d = (pts[(i + 1) % SAMPLES] - pts[i]).length();
                min_step = min_step.min(d);
                max_step = max_step.max(d);
            }
            assert!(
                max_step / min_step.max(1e-5) < 1.35,
                "arc-length steps should be uniform for k={petals}: min={min_step}, max={max_step}"
            );
        }
    }
}
