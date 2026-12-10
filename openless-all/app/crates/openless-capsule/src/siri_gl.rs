//! Siri-inspired audio visuals drawn with renderer-independent egui primitives.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiriMode {
    Wave,
    Orb,
    Ring,
}

#[derive(Clone, Copy, Debug)]
pub struct SiriGlow {
    pub mode: SiriMode,
    pub time: f32,
    pub level: f32,
    pub gather: f32,
    pub radius: f32,
    pub thickness: f32,
    pub tint: [f32; 3],
}

impl SiriGlow {
    pub fn wave(time: f32, level: f32) -> Self {
        Self {
            mode: SiriMode::Wave,
            time,
            level,
            gather: 0.0,
            radius: 0.0,
            thickness: 2.0,
            tint: [1.0; 3],
        }
    }

    pub fn orb(time: f32, gather: f32) -> Self {
        Self {
            mode: SiriMode::Orb,
            time,
            level: 0.0,
            gather,
            radius: 0.0,
            thickness: 2.0,
            tint: [1.0; 3],
        }
    }

    pub fn ring(time: f32, radius: f32, thickness: f32) -> Self {
        Self {
            mode: SiriMode::Ring,
            time,
            level: 0.0,
            gather: 0.0,
            radius,
            thickness,
            tint: [1.0; 3],
        }
    }

    pub fn with_tint(mut self, tint: [f32; 3]) -> Self {
        self.tint = tint;
        self
    }
}

pub fn visual_voice(raw: f32) -> f32 {
    const GATE: f32 = 0.012;
    const CEILING: f32 = 0.34;
    let gated = ((raw - GATE) / (CEILING - GATE)).clamp(0.0, 1.0);
    let eased = gated * gated * (3.0 - 2.0 * gated);
    eased.max(0.0).powf(0.42)
}

pub fn clamp_sensitivity(sensitivity: f32) -> f32 {
    if !sensitivity.is_finite() {
        return 1.0;
    }
    (sensitivity.clamp(0.5, 2.5) * 10.0).round() / 10.0
}

pub fn map_voice_level(raw: f32, sensitivity: f32) -> f32 {
    const GATE: f32 = 0.012;
    if !raw.is_finite() || raw <= GATE {
        return 0.0;
    }
    let sens = clamp_sensitivity(sensitivity);
    let ceiling = (0.12 / sens.sqrt()).max(0.05);
    let span = ceiling - GATE;
    let normalized = ((raw - GATE) / span).clamp(0.0, 1.0);
    let eased = normalized * normalized * (3.0 - 2.0 * normalized);
    let exponent = 0.38 / sens.powf(0.25);
    eased.max(0.0).powf(exponent).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug)]
pub struct SiriDrive {
    pub level: f32,
    pub sensitivity: f32,
    pub resolved: f32,
    pub speed: f32,
    pub warming: bool,
}

impl Default for SiriDrive {
    fn default() -> Self {
        Self {
            level: 0.0,
            sensitivity: 1.0,
            resolved: 1.0,
            speed: 1.0,
            warming: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SiriClock {
    pub time: f32,
    pub level: f32,
    pub resolved: f32,
    pub speed: f32,
}

pub fn tick(ctx: &egui::Context, id: &str, drive: SiriDrive, dt: f32) -> SiriClock {
    let key = egui::Id::unique(("openless-siri-clock", id));
    let dt = dt.clamp(0.0, 0.05);
    let mut clock = ctx.data_mut(|data| {
        data.get_temp::<SiriClock>(key).unwrap_or(SiriClock {
            time: 0.0,
            level: 0.0,
            resolved: drive.resolved,
            speed: drive.speed,
        })
    });
    clock.speed += (drive.speed - clock.speed) * (1.0 - (-dt * 2.5).exp());
    clock.time += dt * clock.speed;
    let real_level = map_voice_level(drive.level, drive.sensitivity);
    let is_voice_active = real_level > 0.01;
    let warming_now = !is_voice_active && drive.warming;
    let target = if warming_now {
        0.12 + 0.06 * (clock.time * 3.0).sin()
    } else if drive.resolved < 0.5 {
        0.14 + 0.07 * (clock.time * 2.2).sin()
    } else {
        real_level
    };
    let attack = if target > clock.level { 36.0 } else { 8.0 };
    clock.level += (target - clock.level) * (1.0 - (-dt * attack).exp());
    clock.resolved += (drive.resolved - clock.resolved) * (1.0 - (-dt * 3.0).exp());
    ctx.data_mut(|data| data.insert_temp(key, clock));
    clock
}

/// Draws the audio glow into `rect`; returns `true` if caller fallback is suppressed.
pub fn paint(ui: &egui::Ui, rect: egui::Rect, glow: SiriGlow) -> bool {
    if !rect.is_positive() || !rect.is_finite() {
        return false;
    }
    let painter = ui.painter().with_clip_rect(rect);
    let color = |rgb: [f32; 3], alpha: f32| {
        egui::Color32::from_rgba_unmultiplied(
            (rgb[0].clamp(0.0, 1.0) * 255.0) as u8,
            (rgb[1].clamp(0.0, 1.0) * 255.0) as u8,
            (rgb[2].clamp(0.0, 1.0) * 255.0) as u8,
            (alpha.clamp(0.0, 1.0) * 255.0) as u8,
        )
    };
    match glow.mode {
        SiriMode::Wave => {
            let amplitude =
                (rect.height() * (0.10 + glow.level * 0.36)).clamp(2.0, rect.height() * 0.48);
            let center_y = rect.center().y;
            let hues = [
                [0.35, 0.74, 1.0],
                [0.45, 0.45, 1.0],
                [0.95, 0.48, 0.94],
                [1.0, 0.55, 0.72],
            ];
            for (index, hue) in hues.into_iter().enumerate() {
                let phase = index as f32 * 0.72;
                let points = (0..=48)
                    .map(|step| {
                        let t = step as f32 / 48.0;
                        let envelope = (std::f32::consts::PI * t).sin().max(0.0).powf(0.7);
                        let y = center_y
                            + (glow.time * 2.1 + t * 10.0 + phase).sin() * amplitude * envelope;
                        egui::pos2(rect.left() + rect.width() * t, y)
                    })
                    .collect::<Vec<_>>();
                painter.add(egui::Shape::line(
                    points.clone(),
                    egui::Stroke::new(7.0 + glow.level * 3.0, color(hue, 0.055)),
                ));
                painter.add(egui::Shape::line(
                    points.clone(),
                    egui::Stroke::new(3.8 + glow.level * 1.5, color(hue, 0.14)),
                ));
                painter.add(egui::Shape::line(
                    points,
                    egui::Stroke::new(if index == 1 { 1.8 } else { 1.2 }, color(hue, 0.72)),
                ));
            }
        }
        SiriMode::Orb => {
            let gather = glow.gather.clamp(0.0, 1.0);
            for index in 0..7 {
                let angle = glow.time * 0.8 + index as f32 * std::f32::consts::TAU / 7.0;
                let radius = rect.width().min(rect.height()) * (0.06 + (1.0 - gather) * 0.24);
                let point =
                    rect.center() + egui::vec2(angle.cos() * radius, angle.sin() * radius * 0.42);
                let hue = [[0.35, 0.78, 1.0], [0.63, 0.52, 1.0], [1.0, 0.49, 0.82]][index % 3];
                let dot_radius = 2.2 + (0.5 + (glow.time * 2.0 + index as f32).sin() * 0.5) * 1.8;
                painter.circle_filled(point, dot_radius * 2.6, color(hue, 0.075));
                painter.circle_filled(point, dot_radius * 1.55, color(hue, 0.24));
                painter.circle_filled(point, dot_radius, color(hue, 0.92));
            }
        }
        SiriMode::Ring => {
            let color = color(glow.tint, 0.9);
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(glow.radius.round().clamp(0.0, 255.0) as u8),
                egui::Stroke::new(glow.thickness.max(1.0), color),
                egui::StrokeKind::Inside,
            );
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_draws_every_mode_on_the_cpu_and_claims_ownership() {
        let ctx = egui::Context::default();
        let mut modes = 0;
        let output = crate::run_pass(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 240.0),
                )),
                ..Default::default()
            },
            |ui| {
                for glow in [
                    SiriGlow::wave(0.5, 0.3),
                    SiriGlow::orb(0.5, 1.0),
                    SiriGlow::ring(0.5, 12.0, 2.0),
                ] {
                    assert!(
                        paint(ui, ui.max_rect(), glow),
                        "{:?} must paint its CPU fallback and claim the centre",
                        glow.mode
                    );
                    modes += 1;
                }
            },
        );
        assert_eq!(modes, 3, "every mode must be exercised");
        assert!(
            !output.shapes.is_empty(),
            "the glow must still reach the frame as CPU shapes"
        );
        let callbacks = output
            .shapes
            .iter()
            .filter(|clipped| matches!(clipped.shape, egui::Shape::Callback(_)))
            .count();
        assert_eq!(
            callbacks, 0,
            "the shader path is off: nothing may queue a GPU callback"
        );
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(!primitives.is_empty());
        for primitive in primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                assert!(
                    mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()),
                    "all wave endpoints must tessellate to finite vertices"
                );
            }
        }
    }

    #[test]
    fn clock_smooths_level_time_and_speed() {
        let ctx = egui::Context::default();
        let start = tick(&ctx, "test", SiriDrive::default(), 1.0 / 60.0);
        assert!(
            (start.time - 1.0 / 60.0).abs() < 1e-5,
            "one frame of dt*1.0 speed: {}",
            start.time
        );
        assert_eq!(start.level, 0.0, "level starts from the stored clock");
        let mut clock = start;
        for _ in 0..30 {
            clock = tick(
                &ctx,
                "test",
                SiriDrive {
                    level: 0.5,
                    ..Default::default()
                },
                1.0 / 60.0,
            );
        }
        assert!(
            clock.time > 0.4 && clock.time < 0.6,
            "0.5s of frames: {}",
            clock.time
        );
        assert!(clock.level > 0.0, "level follows the drive");
        assert!(clock.level <= visual_voice(0.5) + f32::EPSILON);
        let before = clock.time;
        let after = tick(
            &ctx,
            "test",
            SiriDrive {
                speed: 3.0,
                ..Default::default()
            },
            1.0 / 60.0,
        );
        assert!(
            after.time - before < 0.06,
            "speed eased, not applied at once"
        );
    }

    #[test]
    fn visual_voice_gates_and_eases() {
        assert_eq!(visual_voice(0.0), 0.0);
        assert_eq!(visual_voice(0.012), 0.0, "noise gate");
        assert_eq!(visual_voice(0.34), 1.0, "ceiling maps to a full bar");
        let mid = visual_voice(0.18);
        assert!(
            mid > 0.4 && mid < 1.0,
            "curve stays inside the unit range: {mid}"
        );
    }

    #[test]
    fn map_voice_level_suppresses_fan_noise_and_scales_soft_voice_by_sensitivity() {
        for sens in [0.5, 1.0, 1.8, 2.5] {
            assert_eq!(map_voice_level(0.0, sens), 0.0);
            assert_eq!(map_voice_level(0.012, sens), 0.0);
        }
        let soft = 0.04;
        let low = map_voice_level(soft, 0.6);
        let default = map_voice_level(soft, 1.0);
        let high = map_voice_level(soft, 2.0);
        assert!(default >= 0.45, "got {default}");
        assert!(high > default && default > low);
        assert_eq!(map_voice_level(0.12, 1.0), 1.0);
    }

    #[test]
    fn tick_exits_warming_immediately_when_voice_is_active() {
        let ctx = egui::Context::default();
        let clock = tick(
            &ctx,
            "warm-fast-exit",
            SiriDrive {
                level: 0.12,
                sensitivity: 1.0,
                resolved: 1.0,
                speed: 1.0,
                warming: true,
            },
            1.0 / 60.0,
        );
        // Active voice at 0.12 maps to 1.0, driving fast attack (36.0) rather than ~0.12 warming pulse.
        assert!(clock.level > 0.4, "expected fast attack on active voice, got {}", clock.level);
    }
}
