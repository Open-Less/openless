use crate::window_manager::CapsuleMetrics;
use gpui::{prelude::*, *};
use openless_capsule::motion::visual_voice;
use std::f32::consts::{PI, TAU};

const WAVE_HEIGHT: f32 = 24.;
const ORB_SIZE: f32 = 18.;

const DARK_SPECTRUM: [u32; 5] = [0x38bdf8, 0x60a5fa, 0x818cf8, 0xc084fc, 0xf472b6];
const LIGHT_SPECTRUM: [u32; 5] = [0x0284c7, 0x2563eb, 0x6366f1, 0x9333ea, 0xdb2777];

const DARK_SUCCESS: [u32; 5] = [0x34d399, 0x2dd4bf, 0x38bdf8, 0x60a5fa, 0x2dd4bf];
const LIGHT_SUCCESS: [u32; 5] = [0x059669, 0x0d9488, 0x0284c7, 0x2563eb, 0x0d9488];

const DARK_ERROR: [u32; 5] = [0xf87171, 0xfb7185, 0xf43f5e, 0xfb7185, 0xef4444];
const LIGHT_ERROR: [u32; 5] = [0xdc2626, 0xe11d48, 0xc92d36, 0xe11d48, 0xdc2626];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SiriMood {
    Active,
    Success,
    Error,
    Neutral,
}

impl SiriMood {
    pub(super) fn from_phase(phase: &str) -> Self {
        match phase {
            "completed" => Self::Success,
            "error" => Self::Error,
            "cancelled" => Self::Neutral,
            _ => Self::Active,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SiriSample {
    pub energy: f32,
    pub phase: f32,
    pub hue_shift: f32,
    pub resolved: f32,
    pub animating: bool,
}

#[derive(Default)]
pub(super) struct SiriState {
    energy: f32,
    phase: f32,
    hue_shift: f32,
    resolved: f32,
    last_now: Option<f64>,
}

impl SiriState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn handoff(&mut self, old: &Self) {
        self.energy = old.energy;
        self.phase = old.phase;
        self.hue_shift = old.hue_shift;
        self.resolved = old.resolved;
        self.last_now = None;
    }

    /// Advances smoothed energy and monotonic phase. Returns `animating = false` when reduced
    /// motion is enabled or after inactive states decay to rest so idle draws incur zero rAF work.
    pub(super) fn step(
        &mut self,
        now: f64,
        raw_level: f32,
        recording: bool,
        warming: bool,
        processing: bool,
        reduced: bool,
    ) -> SiriSample {
        let level = if raw_level.is_finite() {
            raw_level.clamp(0., 1.)
        } else {
            0.
        };
        let target_energy = if recording && warming {
            0.
        } else if recording {
            visual_voice(level)
        } else if processing {
            if reduced {
                0.24
            } else {
                0.24 + 0.08 * (now as f32 * 2.4).sin()
            }
        } else {
            0.
        };
        let target_resolved = if recording && warming {
            0.30
        } else if recording {
            1.
        } else {
            0.
        };

        if reduced {
            self.energy = target_energy;
            self.phase = 0.;
            self.hue_shift = 0.;
            self.resolved = target_resolved;
            self.last_now = Some(now);
            return SiriSample {
                energy: self.energy,
                phase: 0.,
                hue_shift: 0.,
                resolved: self.resolved,
                animating: false,
            };
        }

        let dt = self
            .last_now
            .map_or(1. / 60., |prev| (now - prev).clamp(0., 0.05) as f32);
        self.last_now = Some(now);

        let energy_tau = if target_energy > self.energy {
            0.045
        } else {
            0.14
        };
        self.energy += (target_energy - self.energy) * (1. - (-dt / energy_tau).exp());
        if target_energy == 0. && self.energy < 0.004 {
            self.energy = 0.;
        }

        let resolved_tau = if target_resolved > self.resolved {
            0.10
        } else {
            0.14
        };
        self.resolved += (target_resolved - self.resolved) * (1. - (-dt / resolved_tau).exp());
        if (target_resolved - self.resolved).abs() < 0.004 {
            self.resolved = target_resolved;
        }

        let animating = recording || processing || self.energy > 0.;
        if animating {
            let speed = if recording && warming {
                2.0
            } else if recording {
                2.8 + self.energy * 4.2
            } else if processing {
                3.6
            } else {
                1.0
            };
            self.phase = (self.phase + dt * speed).rem_euclid(TAU * 32.);
            let hue_rate = if processing {
                0.24
            } else if recording {
                0.10 + self.energy * 0.20
            } else {
                0.04
            };
            self.hue_shift = (self.hue_shift + dt * hue_rate).rem_euclid(1.);
        }

        SiriSample {
            energy: self.energy,
            phase: self.phase,
            hue_shift: self.hue_shift,
            resolved: self.resolved,
            animating,
        }
    }
}

fn palette_for(mood: SiriMood, dark: bool) -> &'static [u32; 5] {
    match (mood, dark) {
        (SiriMood::Success, true) => &DARK_SUCCESS,
        (SiriMood::Success, false) => &LIGHT_SUCCESS,
        (SiriMood::Error, true) => &DARK_ERROR,
        (SiriMood::Error, false) => &LIGHT_ERROR,
        (_, true) => &DARK_SPECTRUM,
        (_, false) => &LIGHT_SPECTRUM,
    }
}

/// Cyclic linear interpolation across a 5-stop harmonic palette (`u = 0.0` matches `u = 1.0`).
pub(super) fn spectrum_at(u: f32, mood: SiriMood, dark: bool) -> Hsla {
    if mood == SiriMood::Neutral {
        return if dark {
            rgb(0x94a3b8).into()
        } else {
            rgb(0x64748b).into()
        };
    }
    let stops = palette_for(mood, dark);
    let n = stops.len();
    let wrapped = u.rem_euclid(1.) * n as f32;
    let i0 = (wrapped.floor() as usize) % n;
    let i1 = (i0 + 1) % n;
    let t = wrapped.fract();
    let c0 = stops[i0];
    let c1 = stops[i1];
    let lerp = |shift: u32| -> f32 {
        let a = ((c0 >> shift) & 0xff) as f32 / 255.;
        let b = ((c1 >> shift) & 0xff) as f32 / 255.;
        a + (b - a) * t
    };
    Rgba {
        r: lerp(16),
        g: lerp(8),
        b: lerp(0),
        a: 1.,
    }
    .into()
}

pub(super) fn text_ink(mood: SiriMood, dark: bool) -> Hsla {
    match (mood, dark) {
        (SiriMood::Error, true) => rgb(0xff8a80).into(),
        (SiriMood::Error, false) => rgb(0xc92d36).into(),
        (SiriMood::Success, true) => rgb(0x6ee7b7).into(),
        (SiriMood::Success, false) => rgb(0x047857).into(),
        (_, true) => rgb(0xf8fafc).into(),
        (_, false) => rgb(0x1e293b).into(),
    }
}

pub(super) fn control_active_bg(confirm: bool, dark: bool) -> Hsla {
    if confirm {
        rgb(if dark { 0x1d4ed8 } else { 0x1e40af }).into()
    } else {
        rgb(if dark { 0x4b556b } else { 0xc5cddb }).into()
    }
}

pub(super) fn control_face(
    confirm: bool,
    dark: bool,
    metrics: CapsuleMetrics,
) -> (Stateful<Div>, Hsla) {
    let (bg, hover): (Background, Hsla) = if confirm {
        let grad = if dark {
            linear_gradient(
                135.,
                linear_color_stop(Hsla::from(rgb(0x6366f1)), 0.),
                linear_color_stop(Hsla::from(rgb(0x3b82f6)), 1.),
            )
            .color_space(ColorSpace::Oklab)
        } else {
            linear_gradient(
                135.,
                linear_color_stop(Hsla::from(rgb(0x4f46e5)), 0.),
                linear_color_stop(Hsla::from(rgb(0x2563eb)), 1.),
            )
            .color_space(ColorSpace::Oklab)
        };
        let hover = if dark {
            rgb(0x60a5fa).into()
        } else {
            rgb(0x1d4ed8).into()
        };
        (grad, hover)
    } else if dark {
        (rgb(0x2d3342).into(), rgb(0x3d4558).into())
    } else {
        (rgb(0xe7ebf2).into(), rgb(0xd7dde8).into())
    };
    let close_ink: Hsla = if dark {
        rgb(0xf1f5f9).into()
    } else {
        rgb(0x334155).into()
    };
    let face = crate::widgets::row()
        .id(if confirm { "confirm" } else { "cancel" })
        .size(px(metrics.button_size))
        .rounded_full()
        .justify_center()
        .flex_shrink_0()
        .bg(bg)
        .child(if confirm {
            super::panel::capsule_icon("check", metrics.confirm_icon, white())
        } else {
            super::panel::capsule_icon("close", metrics.cancel_icon, close_ink)
        });
    (face, hover)
}

pub(super) fn halo_shadows(sample: SiriSample, mood: SiriMood, dark: bool) -> Vec<BoxShadow> {
    let e = sample.energy.clamp(0., 1.);
    let drift = (sample.phase * 0.35).sin() * 2.5;
    let blur = (3.8 + 0.5 * e).min(4.4);
    let side_blur = blur.min(4.2);
    let (left_alpha, mid_alpha, right_alpha, ground_alpha) = match (mood, dark) {
        (SiriMood::Neutral, true) => (0., 0., 0., 0.34),
        (SiriMood::Neutral, false) => (0., 0., 0., 0.14),
        (_, true) => (0.28 + 0.18 * e, 0.24 + 0.16 * e, 0.26 + 0.16 * e, 0.42),
        (_, false) => (0.16 + 0.14 * e, 0.14 + 0.12 * e, 0.15 + 0.12 * e, 0.16),
    };
    let mut shadows = Vec::with_capacity(4);
    if left_alpha > 0. {
        shadows.push(BoxShadow {
            offset: point(px(-8. + drift), px(0.)),
            blur_radius: px(side_blur),
            spread_radius: px(0.),
            color: spectrum_at(sample.hue_shift, mood, dark).opacity(left_alpha),
        });
        shadows.push(BoxShadow {
            offset: point(px(0.), px(0.)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            color: spectrum_at(sample.hue_shift + 0.36, mood, dark).opacity(mid_alpha),
        });
        shadows.push(BoxShadow {
            offset: point(px(8. - drift), px(0.)),
            blur_radius: px(side_blur),
            spread_radius: px(0.),
            color: spectrum_at(sample.hue_shift + 0.72, mood, dark).opacity(right_alpha),
        });
    }
    shadows.push(BoxShadow {
        offset: point(px(0.), px(2.)),
        blur_radius: px(3.8),
        spread_radius: px(0.),
        color: Hsla::from(rgb(if dark { 0x000000 } else { 0x0f172a })).opacity(ground_alpha),
    });
    shadows
}

fn rim_gradient_strip(
    width: f32,
    sample: SiriSample,
    mood: SiriMood,
    dark: bool,
) -> impl IntoElement {
    let e = sample.energy.clamp(0., 1.);
    let alpha = match mood {
        SiriMood::Neutral if dark => 0.24,
        SiriMood::Neutral => 0.22,
        SiriMood::Error => 0.78,
        SiriMood::Success => 0.72,
        SiriMood::Active if dark => 0.68 + 0.30 * e,
        SiriMood::Active => 0.60 + 0.32 * e,
    };
    let c0 = spectrum_at(sample.hue_shift, mood, dark).opacity(alpha);
    let c1 = spectrum_at(sample.hue_shift + 0.25, mood, dark).opacity(alpha);
    let c2 = spectrum_at(sample.hue_shift + 0.50, mood, dark).opacity(alpha);
    let c3 = spectrum_at(sample.hue_shift + 0.75, mood, dark).opacity(alpha);
    let seg_w = (width * 0.25).max(1.);
    let seg = |a: Hsla, b: Hsla| {
        div().w(px(seg_w)).h_full().flex_shrink_0().bg(
            linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.))
                .color_space(ColorSpace::Oklab),
        )
    };
    crate::widgets::row()
        .absolute()
        .inset_0()
        .child(seg(c0, c1))
        .child(seg(c1, c2))
        .child(seg(c2, c3))
        .child(seg(c3, c0).flex_1())
}

fn ambient_wash(sample: SiriSample, mood: SiriMood, dark: bool) -> impl IntoElement {
    let e = sample.energy.clamp(0., 1.);
    let wash_alpha = match mood {
        SiriMood::Neutral => 0.,
        SiriMood::Error => if dark { 0.14 } else { 0.08 },
        SiriMood::Success => if dark { 0.13 } else { 0.07 },
        SiriMood::Active if dark => 0.14 + 0.14 * e,
        SiriMood::Active => 0.08 + 0.10 * e,
    };
    let top_sheen = linear_gradient(
        180.,
        linear_color_stop(white().opacity(if dark { 0.10 } else { 0.34 }), 0.),
        linear_color_stop(white().opacity(0.), 1.),
    );
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            w.paint_quad(fill(bounds, top_sheen));
            if wash_alpha <= 0.001 {
                return;
            }
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let origin = bounds.origin;
            for (index, freq, offset) in [(0usize, 0.31_f32, 0.0_f32), (1, 0.43, 0.48)] {
                let cx = width * (0.5 + 0.28 * (sample.phase * freq + index as f32 * 2.1).sin());
                let pool_w = width * (0.52 + 0.14 * e);
                let pool_h = height * (0.95 + 0.30 * e);
                let half_w = pool_w * 0.5;
                let top_y = (height - pool_h) * 0.5;
                let left_bounds = Bounds::new(
                    origin + point(px(cx - half_w), px(top_y)),
                    size(px(half_w), px(pool_h)),
                );
                let c = spectrum_at(sample.hue_shift + offset, mood, dark);
                let lead = linear_gradient(
                    90.,
                    linear_color_stop(c.opacity(0.), 0.),
                    linear_color_stop(c.opacity(wash_alpha), 1.),
                )
                .color_space(ColorSpace::Oklab);
                w.paint_quad(fill(left_bounds, lead));
                // Symmetrical right falloff sharing the exact peak at `cx` with zero overlap seam.
                let right_bounds = Bounds::new(
                    origin + point(px(cx), px(top_y)),
                    size(px(half_w), px(pool_h)),
                );
                let trail = linear_gradient(
                    90.,
                    linear_color_stop(c.opacity(wash_alpha), 0.),
                    linear_color_stop(c.opacity(0.), 1.),
                )
                .color_space(ColorSpace::Oklab);
                w.paint_quad(fill(right_bounds, trail));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// Builds the shared Siri shimmer pill shell used by both the floating overlay and Settings preview.
/// Decorative chrome installs no click/focus handlers and leaves interactive regions to the caller.
pub(super) fn pill_surface(
    width: f32,
    sample: SiriSample,
    mood: SiriMood,
    dark: bool,
    metrics: CapsuleMetrics,
    children_layer: impl IntoElement,
) -> Stateful<Div> {
    let glass_bg: Hsla = if dark {
        rgb(0x0d1220).into()
    } else {
        rgb(0xf7f9ff).into()
    };
    let inner_border = if dark {
        white().opacity(0.08)
    } else {
        white().opacity(0.55)
    };
    div()
        .id("capsule")
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(width))
        .h(px(metrics.siri_pill_height))
        .rounded_full()
        .shadow(halo_shadows(sample, mood, dark))
        .child(
            div()
                .relative()
                .size_full()
                .rounded_full()
                .overflow_hidden()
                .child(rim_gradient_strip(width, sample, mood, dark))
                .child(
                    crate::widgets::row()
                        .id("siri-glass")
                        .absolute()
                        .inset(px(metrics.siri_rim))
                        .rounded_full()
                        .overflow_hidden()
                        .justify_center()
                        .bg(glass_bg)
                        .border_1()
                        .border_color(inner_border)
                        .child(ambient_wash(sample, mood, dark))
                        .child(children_layer),
                ),
        )
}

/// 4-channel spectral dispersion waveform inspired by OpenLess's `siriWaveCore`.
pub(super) fn waveform(
    sample: SiriSample,
    dark: bool,
    metrics: CapsuleMetrics,
) -> impl IntoElement {
    let energy = sample.energy.clamp(0., 1.);
    let phase = sample.phase;
    let hue_shift = sample.hue_shift;
    let spread = sample.resolved.clamp(0.28, 1.);
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let width = f32::from(bounds.size.width).max(1.);
            let height = f32::from(bounds.size.height).max(1.);
            let origin = bounds.origin;
            let mid_y = height * 0.5;
            let amp_scale = (height / WAVE_HEIGHT).clamp(0.65, 1.5);
            let samples = 32usize;
            let base_amp = (2.1 + 7.6 * energy) * spread * amp_scale;
            let main_y = |x: f32| -> f32 {
                let u = (x / width) * 2. - 1.;
                let env = (PI * 0.5 * u.abs().min(1.)).cos().powi(2);
                let carrier = (u * 3.4 * spread + phase).sin();
                let harmonic = 0.28 * (u * 5.8 - phase * 1.45).sin() * energy;
                mid_y - base_amp * env * (carrier + harmonic)
            };

            for s in 0..4usize {
                let sf = s as f32;
                let ab = (sf - 1.5) * (0.44 + 0.34 * energy) * spread;
                let amp = base_amp * (0.86 + 0.09 * sf * (0.35 + 0.65 * energy));
                let hue = spectrum_at(hue_shift + sf * 0.20 + 0.04, SiriMood::Active, dark);
                let layer_y = |x: f32| -> f32 {
                    let u = (x / width) * 2. - 1.;
                    let env = (PI * 0.5 * u.abs().min(1.)).cos().powi(2);
                    let freq = 3.2 + sf * 0.32;
                    let drift = phase * (1. + (sf - 1.5) * 0.08);
                    mid_y - amp * env * (u * freq * spread + drift + ab).sin()
                };

                let mut ribbon = PathBuilder::fill();
                let mut stroke_glow = PathBuilder::stroke(px(2.4 + 0.6 * energy));
                let mut stroke_core = PathBuilder::stroke(px(1.15));
                for i in 0..=samples {
                    let x = width * (i as f32 / samples as f32);
                    let p = origin + point(px(x), px(layer_y(x)));
                    if i == 0 {
                        ribbon.move_to(p);
                        stroke_glow.move_to(p);
                        stroke_core.move_to(p);
                    } else {
                        ribbon.line_to(p);
                        stroke_glow.line_to(p);
                        stroke_core.line_to(p);
                    }
                }
                for i in (0..=samples).rev() {
                    let x = width * (i as f32 / samples as f32);
                    ribbon.line_to(origin + point(px(x), px(main_y(x))));
                }
                ribbon.close();
                if let Ok(path) = ribbon.build() {
                    let fill_alpha = if dark {
                        0.12 + 0.10 * energy
                    } else {
                        0.10 + 0.09 * energy
                    };
                    w.paint_path(path, hue.opacity(fill_alpha));
                }
                if let Ok(path) = stroke_glow.build() {
                    let glow_alpha = if dark {
                        0.22 + 0.14 * energy
                    } else {
                        0.18 + 0.12 * energy
                    };
                    w.paint_path(path, hue.opacity(glow_alpha));
                }
                if let Ok(path) = stroke_core.build() {
                    let core_alpha = if dark {
                        0.68 + 0.24 * energy
                    } else {
                        0.64 + 0.24 * energy
                    };
                    w.paint_path(path, hue.opacity(core_alpha));
                }
            }

            // Crisp luminous center filament to keep speech peaks unmistakably legible.
            let mut filament = PathBuilder::stroke(px(1.15));
            for i in 0..=samples {
                let x = width * (i as f32 / samples as f32);
                let p = origin + point(px(x), px(main_y(x)));
                if i == 0 {
                    filament.move_to(p);
                } else {
                    filament.line_to(p);
                }
            }
            if let Ok(path) = filament.build() {
                let filament_color = if dark {
                    white().opacity(0.68 + 0.28 * energy)
                } else {
                    spectrum_at(hue_shift + 0.35, SiriMood::Active, false).opacity(0.82)
                };
                w.paint_path(path, filament_color);
            }
        },
    )
    .w(px(metrics.siri_wave_width))
    .h(px(metrics.siri_wave_height))
}

/// Compact 6-dot orbiting spectral orb for processing phases (`transcribing` / `polishing`).
pub(super) fn orb(sample: SiriSample, dark: bool, metrics: CapsuleMetrics) -> impl IntoElement {
    let phase = sample.phase;
    let hue_shift = sample.hue_shift;
    let energy = sample.energy.clamp(0., 1.);
    let orb_size = metrics.siri_orb_size;
    let orb_scale = (orb_size / ORB_SIZE).clamp(0.7, 1.5);
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let base_r = (5.0 + 0.4 * energy) * orb_scale;
            let core_halo = (3.6 + 0.8 * energy) * orb_scale;
            w.paint_quad(
                fill(
                    Bounds::new(
                        center - point(px(core_halo), px(core_halo)),
                        size(px(core_halo * 2.), px(core_halo * 2.)),
                    ),
                    spectrum_at(hue_shift + 0.25, SiriMood::Active, dark)
                        .opacity(if dark { 0.24 } else { 0.16 }),
                )
                .corner_radii(px(core_halo)),
            );
            for i in 0..6usize {
                let fi = i as f32;
                let angle = fi * (TAU / 6.) + phase * 0.55;
                let weave = 0.85 * (phase * 0.85 + fi * (PI / 3.)).sin() * orb_scale;
                let orbit = base_r + weave * 0.6;
                let dot_center = center + point(px(angle.cos() * orbit), px(angle.sin() * orbit));
                let radius = (1.9 + 0.35 * (phase * 1.1 + fi * 1.2).sin()) * orb_scale;
                let halo_r = radius + 1.4 * orb_scale;
                let color = spectrum_at(hue_shift + fi / 6., SiriMood::Active, dark);
                w.paint_quad(
                    fill(
                        Bounds::new(
                            dot_center - point(px(halo_r), px(halo_r)),
                            size(px(halo_r * 2.), px(halo_r * 2.)),
                        ),
                        color.opacity(if dark { 0.28 } else { 0.20 }),
                    )
                    .corner_radii(px(halo_r)),
                );
                w.paint_quad(
                    fill(
                        Bounds::new(
                            dot_center - point(px(radius), px(radius)),
                            size(px(radius * 2.), px(radius * 2.)),
                        ),
                        color.opacity(0.92),
                    )
                    .corner_radii(px(radius)),
                );
                let glint = radius * 0.44;
                w.paint_quad(
                    fill(
                        Bounds::new(
                            dot_center - point(px(glint), px(glint)),
                            size(px(glint * 2.), px(glint * 2.)),
                        ),
                        white().opacity(if dark { 0.72 } else { 0.48 }),
                    )
                    .corner_radii(px(glint)),
                );
            }
        },
    )
    .size(px(orb_size))
    .flex_shrink_0()
}

/// Sleek bottom-edge prismatic progress ribbon so processing status text stays completely clear.
pub(super) fn progress_ribbon(
    progress: f32,
    hue_shift: f32,
    alpha: f32,
    dark: bool,
) -> impl IntoElement {
    let progress = progress.clamp(0., 1.);
    let alpha = alpha.clamp(0., 1.);
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            if progress <= 0.002 || alpha <= 0.002 {
                return;
            }
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let fill_w = (width * progress).max(4.);
            let c0 = spectrum_at(hue_shift, SiriMood::Active, dark).opacity(alpha * 0.90);
            let c1 = spectrum_at(hue_shift + 0.45, SiriMood::Active, dark).opacity(alpha * 0.96);
            let bar_h = 2.5;
            let bar_y = height - bar_h;
            let glow_h = 6.;
            w.paint_quad(fill(
                Bounds::new(
                    bounds.origin + point(px(0.), px(height - glow_h)),
                    size(px(fill_w), px(glow_h)),
                ),
                linear_gradient(
                    90.,
                    linear_color_stop(c0.opacity(0.24), 0.),
                    linear_color_stop(c1.opacity(0.32), 1.),
                )
                .color_space(ColorSpace::Oklab),
            ));
            w.paint_quad(fill(
                Bounds::new(
                    bounds.origin + point(px(0.), px(bar_y)),
                    size(px(fill_w), px(bar_h)),
                ),
                linear_gradient(90., linear_color_stop(c0, 0.), linear_color_stop(c1, 1.))
                    .color_space(ColorSpace::Oklab),
            ));
            let spark_w = 10.;
            let spark_x = (fill_w - spark_w * 0.65).clamp(0., (width - spark_w).max(0.));
            w.paint_quad(
                fill(
                    Bounds::new(
                        bounds.origin + point(px(spark_x), px(bar_y - 0.5)),
                        size(px(spark_w), px(bar_h + 1.)),
                    ),
                    white().opacity(alpha * if dark { 0.88 } else { 0.72 }),
                )
                .corner_radii(px(2.)),
            );
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{PI, SiriMood, SiriSample, SiriState, halo_shadows, spectrum_at};

    /// Vertical and horizontal outer-glow limits (in logical px) so GPUI's `3σ` Gaussian
    /// shadow quad stays cleanly inside both the floating capsule stage (`16px` bottom
    /// clearance) and the settings Preview card (`14px` top/bottom with mini Aurora, `54px` side).
    const MAX_VERTICAL_EXTENT: f32 = 14.;
    const MAX_HORIZONTAL_EXTENT: f32 = 28.;

    #[test]
    fn siri_halo_shadows_fit_within_stage_and_preview_clearance() {
        for dark in [false, true] {
            for mood in [
                SiriMood::Active,
                SiriMood::Success,
                SiriMood::Error,
                SiriMood::Neutral,
            ] {
                for energy in [0., 0.5, 1.] {
                    for phase in [0., PI * 0.5, PI, PI * 1.5] {
                        let sample = SiriSample {
                            energy,
                            phase,
                            hue_shift: 0.25,
                            resolved: 1.,
                            animating: true,
                        };
                        for shadow in halo_shadows(sample, mood, dark) {
                            let blur = f32::from(shadow.blur_radius);
                            let spread = f32::from(shadow.spread_radius);
                            let dx = f32::from(shadow.offset.x).abs();
                            let dy = f32::from(shadow.offset.y);
                            let horizontal = dx + spread + 3. * blur;
                            let top = (-dy).max(0.) + spread + 3. * blur;
                            let bottom = dy.max(0.) + spread + 3. * blur;
                            assert!(
                                horizontal <= MAX_HORIZONTAL_EXTENT,
                                "dark={dark} mood={mood:?} horizontal {horizontal} > {MAX_HORIZONTAL_EXTENT}"
                            );
                            assert!(
                                top <= MAX_VERTICAL_EXTENT,
                                "dark={dark} mood={mood:?} top {top} > {MAX_VERTICAL_EXTENT}"
                            );
                            assert!(
                                bottom <= MAX_VERTICAL_EXTENT,
                                "dark={dark} mood={mood:?} bottom {bottom} > {MAX_VERTICAL_EXTENT}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn siri_state_advances_monotonically_and_settles_idle_to_zero_overhead() {
        let mut state = SiriState::default();
        let warm = state.step(0.0, 0.9, true, true, false, false);
        assert!(warm.animating);
        assert_eq!(
            warm.energy, 0.0,
            "warming must not simulate live audio energy"
        );
        assert!(warm.resolved < 0.5);

        let warm_later = state.step(0.04, 0.9, true, true, false, false);
        assert!(warm_later.animating);
        assert_eq!(warm_later.energy, 0.0);
        assert!(warm_later.phase > warm.phase);

        let loud = state.step(0.08, 0.35, true, false, false, false);
        assert!(loud.animating);
        assert!(loud.energy > warm_later.energy);
        assert!(loud.phase > warm_later.phase);

        let louder = state.step(0.12, 0.45, true, false, false, false);
        assert!(louder.phase > loud.phase);

        let mut last = louder;
        let mut now = 0.12;
        for _ in 0..80 {
            now += 0.025;
            last = state.step(now, 0.0, false, false, false, false);
        }
        assert_eq!(last.energy, 0.0);
        assert!(!last.animating, "idle Siri state must stop requesting frames");

        let reduced_warm = state.step(now + 0.5, 0.9, true, true, false, true);
        assert!(!reduced_warm.animating);
        assert_eq!(reduced_warm.energy, 0.0);
        assert_eq!(reduced_warm.phase, 0.0);
        assert_eq!(reduced_warm.hue_shift, 0.0);

        let reduced = state.step(now + 1.0, 0.5, true, false, false, true);
        assert!(!reduced.animating);
        assert_eq!(reduced.phase, 0.0);
        assert_eq!(reduced.hue_shift, 0.0);
    }

    #[test]
    fn siri_spectrum_wraps_seamlessly() {
        for dark in [false, true] {
            for mood in [SiriMood::Active, SiriMood::Success, SiriMood::Error] {
                let start = spectrum_at(0.0, mood, dark);
                let end = spectrum_at(1.0, mood, dark);
                assert!((start.h - end.h).abs() < 1e-4);
                assert!((start.s - end.s).abs() < 1e-4);
                assert!((start.l - end.l).abs() < 1e-4);
                assert_eq!(start.a, 1.0);
            }
        }
    }
}
