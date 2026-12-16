use crate::motion::{
    EASE_IN, EASE_IN_OUT, EASE_OUT, EASE_OUT_STRONG, SM, TOOLBAR_BUTTON_DURATION_MS,
    TOOLBAR_CONTENT_MS, TOOLBAR_EXIT_MS, TOOLBAR_MATERIAL_MS, TOOLBAR_SURFACE_OPACITY_MS,
    TOOLBAR_SURFACE_TRANSFORM_MS, config,
};
use openless_capsule::{
    Frame,
    motion::{ProcessingSweep, Tween, Waveform},
};

pub(super) struct Transition {
    initial: bool,
    pub width: Tween,
    pub opacity: Tween,
    pub presence: Tween,
    pub layer: Tween,
    pub actions: Tween,
    pub entrance: Tween,
    pub status: Tween,
    pub badge_bottom: Tween,
    pub sweep: ProcessingSweep,
    pub waveform: Waveform,
}
impl Default for Transition {
    fn default() -> Self {
        Self {
            initial: true,
            width: Tween::at(68.),
            opacity: Tween::at(0.),
            presence: Tween::at(0.),
            layer: Tween::at(0.),
            actions: Tween::at(0.),
            entrance: Tween::at(0.),
            status: Tween::at(0.),
            badge_bottom: Tween::at(72.),
            sweep: Default::default(),
            waveform: Default::default(),
        }
    }
}

impl Transition {
    pub fn handoff(&mut self, old: &Self, now: f64) {
        self.width.jump(old.width.value(now));
        self.opacity.jump(old.opacity.value(now));
        self.presence.jump(old.presence.value(now));
        self.entrance.jump(old.entrance.value(now));
    }

    pub fn handoff_presence(&mut self, old: &Self, now: f64) {
        self.opacity.jump(old.opacity.value(now));
        self.presence.jump(old.presence.value(now));
    }

    pub fn update(
        &mut self,
        frame: &Frame,
        now: f64,
        width: f32,
        badge: Option<f32>,
        reduced: bool,
    ) -> bool {
        let phase = &frame.state.phase;
        let recording = phase == "recording";
        let processing = super::panel::processing(phase);
        let layer = recording as u8 as f32;
        let controls = (recording && !frame.state.warming) as u8 as f32;
        let exit = frame.leaving;
        let visible = (!exit) as u8 as f32;
        if self.initial || reduced {
            self.initial = false;
            self.layer.jump(layer);
            self.actions.jump(controls);
            self.status.jump(1. - layer);
            if let Some(bottom) = badge {
                self.badge_bottom.jump(bottom)
            }
        }
        if reduced {
            self.width.jump(width);
            self.opacity.jump(visible);
            self.presence.jump(visible);
            self.entrance.jump(1.);
        } else {
            let cfg = config();
            let seconds = |ms: f32| f64::from(cfg.scale_ms(ms)) * 0.001;
            self.width
                .set(now, width, seconds(TOOLBAR_MATERIAL_MS), 0., EASE_IN_OUT);
            self.opacity.set(
                now,
                visible,
                seconds(if exit {
                    TOOLBAR_EXIT_MS
                } else {
                    TOOLBAR_SURFACE_OPACITY_MS
                }),
                0.,
                if exit { EASE_IN } else { EASE_OUT },
            );
            self.presence.set(
                now,
                visible,
                seconds(if exit {
                    TOOLBAR_EXIT_MS
                } else {
                    TOOLBAR_SURFACE_TRANSFORM_MS
                }),
                0.,
                if exit { EASE_IN } else { EASE_OUT },
            );
            self.entrance.set(
                now,
                1.,
                seconds(TOOLBAR_BUTTON_DURATION_MS),
                seconds(cfg.toolbar_lag_ms),
                EASE_OUT_STRONG,
            );
            self.layer.set(
                now,
                layer,
                seconds(TOOLBAR_CONTENT_MS),
                seconds(cfg.toolbar_content_lag_ms()),
                EASE_OUT_STRONG,
            );
            self.actions.set(
                now,
                controls,
                seconds(160.),
                if processing { seconds(50.) } else { 0. },
                EASE_OUT_STRONG,
            );
            self.status.set(
                now,
                1. - layer,
                seconds(160.),
                if recording { 0. } else { seconds(120.) },
                EASE_OUT_STRONG,
            );
            if let Some(bottom) = badge {
                self.badge_bottom
                    .set(now, bottom, seconds(SM), 0., EASE_IN_OUT)
            }
        }
        self.sweep
            .update(now, &frame.session_id, phase, exit, reduced);
        [
            self.width,
            self.opacity,
            self.presence,
            self.layer,
            self.actions,
            self.entrance,
            self.status,
            self.badge_bottom,
        ]
        .iter()
        .any(|motion| motion.active(now))
            || self.sweep.active(now)
    }
}
