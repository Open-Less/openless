//! Semantic SVG icon microinteractions inspired by Kubai Line Icons.
//! Applies zero-layout-shift GPU `Transformation` animations on hover/press/replay
//! while honoring `reduced_motion()` and `transitions_disabled()`.

use crate::widgets::{dp, icon};
use gpui::{prelude::*, *};
use std::{
    collections::HashMap,
    f32::consts::PI,
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconMotion {
    None,
    BellSwing,
    GearTurn,
    Twinkle,
    NudgeTilt,
    WriteNudge,
    SlideRight,
    SlideLeft,
    DiagonalOut,
    NudgeDown,
    NudgeUp,
    QuarterTurn,
    SpinTurn,
    RewindTick,
    PulseBreath,
    InspectTilt,
    ScalePop,
    SubtleLift,
}

impl IconMotion {
    pub fn duration_ms(self) -> f32 {
        match self {
            Self::None => 0.,
            Self::BellSwing => 420.,
            Self::GearTurn | Self::SpinTurn => 360.,
            Self::Twinkle => 340.,
            Self::RewindTick => 300.,
            Self::PulseBreath => 280.,
            Self::QuarterTurn => 240.,
            Self::NudgeTilt | Self::WriteNudge | Self::InspectTilt => 260.,
            Self::SlideRight
            | Self::SlideLeft
            | Self::DiagonalOut
            | Self::NudgeDown
            | Self::NudgeUp
            | Self::ScalePop
            | Self::SubtleLift => 220.,
        }
    }
}

pub fn for_glyph(name: &str) -> IconMotion {
    match name {
        "bell" => IconMotion::BellSwing,
        "settings" => IconMotion::GearTurn,
        "sparkle" | "sparkles" => IconMotion::Twinkle,
        "trash" => IconMotion::NudgeTilt,
        "pencil" | "feather" => IconMotion::WriteNudge,
        "chevRight" | "arrowRight" | "send" | "chevron-right" => IconMotion::SlideRight,
        "chevLeft" | "chevron-left" => IconMotion::SlideLeft,
        "external" | "external-link" | "expand" | "upload" => IconMotion::DiagonalOut,
        "chevDown" | "down" | "download" | "chevron-down" => IconMotion::NudgeDown,
        "up" | "arrowUp" => IconMotion::NudgeUp,
        "plus" | "close" | "x" => IconMotion::QuarterTurn,
        "refresh" | "repeat" | "loader" => IconMotion::SpinTurn,
        "history" | "restore" | "clock" => IconMotion::RewindTick,
        "mic" | "overview" | "volume" | "bolt" | "play" => IconMotion::PulseBreath,
        "search" | "help" | "info" | "shield" | "lock" | "unlock" | "eye" | "eyeOff"
        | "eye-off" | "filter" | "flask" => IconMotion::InspectTilt,
        "check" | "inserted" | "circle-check" | "copy" | "pin" | "unpin" | "vocab" | "style"
        | "translate" | "selectionAsk" | "tag" | "user" | "mail" | "globe" => IconMotion::ScalePop,
        _ => IconMotion::SubtleLift,
    }
}

/// Pure transformation sampler for semantic icon motion.
/// `t` is normalized progress in `[0.0, 1.0]`. Returns identity at `t == 0` (when not pressed)
/// and settles cleanly back to identity at `t == 1` so icons never drift visually.
pub fn sample(motion: IconMotion, t: f32, active_press: bool, rem: Pixels) -> Transformation {
    let unit = f32::from(rem) / 16.;
    let t = t.clamp(0., 1.);
    let press_scale = if active_press { 0.90 } else { 1.0 };

    if (t <= 0. || t >= 1. || motion == IconMotion::None) && !active_press {
        return Transformation::default();
    }
    if t <= 0. || t >= 1. || motion == IconMotion::None {
        return Transformation::scale(size(press_scale, press_scale));
    }

    // Smooth single-bump envelope that starts and ends at exactly 0.
    let env = (t * PI).sin();
    let eased_out = crate::motion::EASE_OUT_STRONG.at(t);
    let mut tx = 0.0_f32;
    let mut ty = 0.0_f32;
    let mut rot_deg = 0.0_f32;
    let mut sc = 1.0_f32;

    match motion {
        IconMotion::None => {}
        IconMotion::BellSwing => {
            let decay = 1.0 - t;
            rot_deg = (t * PI * 3.0).sin() * 14.0 * decay * decay.sqrt();
            ty = -0.6 * env;
        }
        IconMotion::GearTurn => {
            // Smooth forward-and-back tilt/turn with subtle swell so t=1 returns cleanly to identity.
            rot_deg = env * 36.0;
            sc = 1.0 + 0.04 * env;
        }
        IconMotion::Twinkle => {
            rot_deg = (t * PI * 2.0).sin() * 10.0 * (1.0 - t);
            sc = 1.0 + 0.14 * env;
        }
        IconMotion::NudgeTilt => {
            rot_deg = (t * PI * 2.0).sin() * 9.0 * (1.0 - t);
            ty = -1.2 * env;
        }
        IconMotion::WriteNudge => {
            tx = 1.4 * env;
            ty = -1.4 * env;
            rot_deg = -7.0 * env;
        }
        IconMotion::SlideRight => {
            tx = 2.0 * env;
        }
        IconMotion::SlideLeft => {
            tx = -2.0 * env;
        }
        IconMotion::DiagonalOut => {
            tx = 1.6 * env;
            ty = -1.6 * env;
        }
        IconMotion::NudgeDown => {
            ty = 1.6 * env;
        }
        IconMotion::NudgeUp => {
            ty = -1.6 * env;
        }
        IconMotion::QuarterTurn => {
            rot_deg = 45.0 * env;
            sc = 1.0 + 0.05 * env;
        }
        IconMotion::SpinTurn => {
            rot_deg = 360.0 * eased_out;
        }
        IconMotion::RewindTick => {
            rot_deg = -28.0 * env;
        }
        IconMotion::PulseBreath => {
            sc = 1.0 + 0.11 * env;
        }
        IconMotion::InspectTilt => {
            rot_deg = -8.0 * env;
            sc = 1.0 + 0.08 * env;
        }
        IconMotion::ScalePop => {
            sc = 1.0 + 0.10 * env;
        }
        IconMotion::SubtleLift => {
            ty = -1.2 * env;
            sc = 1.0 + 0.05 * env;
        }
    }

    let final_scale = sc * press_scale;
    Transformation::default()
        .with_scaling(size(final_scale, final_scale))
        .with_translation(point(px(tx * unit), px(ty * unit)))
        .with_rotation(radians(rot_deg.to_radians()))
}

#[derive(Default)]
struct IconPulses {
    entries: HashMap<(EntityId, u64), PulseEntry>,
}

#[derive(Clone, Copy)]
struct PulseEntry {
    started: Instant,
    epoch: u64,
    hovered: bool,
}

impl Global for IconPulses {}

fn hash_key(id: &ElementId) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

pub fn trigger_icon_pulse(id: &ElementId, view: EntityId, hovered: bool, w: &mut Window, cx: &mut App) {
    if crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
        return;
    }
    let key = (view, hash_key(id));
    let pulses = cx.default_global::<IconPulses>();
    if pulses.entries.len() > 512 {
        let now = Instant::now();
        pulses
            .entries
            .retain(|_, v| now.duration_since(v.started).as_secs_f32() < 2.0);
    }
    let should_start = match pulses.entries.get(&key) {
        Some(prev) => hovered && !prev.hovered,
        None => hovered,
    };
    if should_start {
        pulses.entries.insert(
            key,
            PulseEntry {
                started: Instant::now(),
                epoch: 0,
                hovered: true,
            },
        );
        w.mark_view_dirty_now(view);
        cx.notify(view);
    } else if let Some(entry) = pulses.entries.get_mut(&key) {
        entry.hovered = hovered;
    }
}

/// Renders an SVG icon driven by an explicit `pulse_key` (or its own hover/replay epoch).
/// When triggered, marks the enclosing view dirty for each animation frame until settled,
/// then stops scheduling frames completely.
#[derive(IntoElement)]
pub struct AnimatedIcon {
    glyph: SharedString,
    size: f32,
    color: Hsla,
    motion: IconMotion,
    key: Option<ElementId>,
    replay_epoch: u64,
    active_press: bool,
}

impl AnimatedIcon {
    pub fn new(glyph: impl Into<SharedString>, size: f32, color: Hsla) -> Self {
        let glyph = glyph.into();
        let motion = for_glyph(glyph.as_ref());
        Self {
            glyph,
            size,
            color,
            motion,
            key: None,
            replay_epoch: 0,
            active_press: false,
        }
    }

    pub fn motion(mut self, motion: IconMotion) -> Self {
        self.motion = motion;
        self
    }

    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn replay_epoch(mut self, epoch: u64) -> Self {
        self.replay_epoch = epoch;
        self
    }

    #[allow(dead_code)]
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.active_press = pressed;
        self
    }
}

impl RenderOnce for AnimatedIcon {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = crate::capsule::reduced_motion() || crate::capsule::transitions_disabled();
        if reduced || self.motion == IconMotion::None {
            return icon(self.glyph.as_ref(), self.size, self.color).into_any_element();
        }
        let view = w.current_view();
        let key_hash = self.key.as_ref().map(hash_key).unwrap_or_else(|| {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            self.glyph.hash(&mut h);
            h.finish()
        });
        let map_key = (view, key_hash);
        let dur_ms = crate::motion::config().scale_ms(self.motion.duration_ms());
        let now = Instant::now();

        let (t, animating) = {
            let pulses = cx.default_global::<IconPulses>();
            if self.replay_epoch > 0 {
                let entry = pulses.entries.entry(map_key).or_insert(PulseEntry {
                    started: now,
                    epoch: self.replay_epoch,
                    hovered: false,
                });
                if entry.epoch != self.replay_epoch {
                    entry.started = now;
                    entry.epoch = self.replay_epoch;
                }
            }
            match pulses.entries.get(&map_key) {
                Some(entry) => {
                    let ms = now.duration_since(entry.started).as_secs_f32() * 1000.;
                    if ms < dur_ms {
                        (ms / dur_ms.max(1.), true)
                    } else {
                        (0., false)
                    }
                }
                None => (0., false),
            }
        };

        if animating {
            w.request_animation_frame();
        }

        let transform = sample(self.motion, t, self.active_press, w.rem_size());
        let svg_el = icon(self.glyph.as_ref(), self.size, self.color).with_transformation(transform);
        svg_el.into_any_element()
    }
}

/// Self-contained icon that triggers its semantic motion whenever hovered directly.
#[derive(IntoElement)]
pub struct HoverIcon {
    id: ElementId,
    glyph: SharedString,
    size: f32,
    color: Hsla,
    motion: IconMotion,
}

impl HoverIcon {
    pub fn new(id: impl Into<ElementId>, glyph: impl Into<SharedString>, size: f32, color: Hsla) -> Self {
        let glyph = glyph.into();
        let motion = for_glyph(glyph.as_ref());
        Self {
            id: id.into(),
            glyph,
            size,
            color,
            motion,
        }
    }

    pub fn motion(mut self, motion: IconMotion) -> Self {
        self.motion = motion;
        self
    }
}

impl RenderOnce for HoverIcon {
    fn render(self, w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let key = self.id.clone();
        let sensor_key = self.id.clone();
        let view = w.current_view();
        div()
            .id(self.id)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size(dp(self.size))
            .flex_shrink_0()
            .on_hover(move |hovered, w, cx| {
                trigger_icon_pulse(&sensor_key, view, *hovered, w, cx);
            })
            .child(
                AnimatedIcon::new(self.glyph, self.size, self.color)
                    .motion(self.motion)
                    .key(key),
            )
    }
}

/// Non-occluding hover sensor child to attach inside a button or nav row so hovering
/// anywhere on the row triggers the associated `AnimatedIcon::key(key)` without
/// conflicting with `HoverExt`'s `on_hover` on the parent row.
#[derive(IntoElement)]
pub struct HoverSensor {
    key: ElementId,
    secondary: Option<ElementId>,
    sensor_id: ElementId,
}

impl HoverSensor {
    pub fn new(key: impl Into<ElementId>, sensor_id: impl Into<ElementId>) -> Self {
        Self {
            key: key.into(),
            secondary: None,
            sensor_id: sensor_id.into(),
        }
    }

    pub fn pair(
        key1: impl Into<ElementId>,
        key2: impl Into<ElementId>,
        sensor_id: impl Into<ElementId>,
    ) -> Self {
        Self {
            key: key1.into(),
            secondary: Some(key2.into()),
            sensor_id: sensor_id.into(),
        }
    }
}

impl RenderOnce for HoverSensor {
    fn render(self, w: &mut Window, _cx: &mut App) -> impl IntoElement {
        let key = self.key;
        let secondary = self.secondary;
        let view = w.current_view();
        div()
            .id(self.sensor_id)
            .absolute()
            .inset_0()
            .on_hover(move |hovered, w, cx| {
                trigger_icon_pulse(&key, view, *hovered, w, cx);
                if let Some(ref key2) = secondary {
                    trigger_icon_pulse(key2, view, *hovered, w, cx);
                }
            })
    }
}

pub fn hover_sensor(key: impl Into<ElementId>, sensor_id: impl Into<ElementId>) -> HoverSensor {
    HoverSensor::new(key, sensor_id)
}

pub fn hover_sensor_pair(
    key1: impl Into<ElementId>,
    key2: impl Into<ElementId>,
    sensor_id: impl Into<ElementId>,
) -> HoverSensor {
    HoverSensor::pair(key1, key2, sensor_id)
}

#[cfg(test)]
mod tests {
    use super::{IconMotion, for_glyph, sample};
    use gpui::{Transformation, px};
    use std::collections::HashMap;

    #[test]
    fn sample_identity_at_rest_and_bounded_across_all_motions() {
        let rem = px(16.);
        let motions = [
            IconMotion::None,
            IconMotion::BellSwing,
            IconMotion::GearTurn,
            IconMotion::Twinkle,
            IconMotion::NudgeTilt,
            IconMotion::WriteNudge,
            IconMotion::SlideRight,
            IconMotion::SlideLeft,
            IconMotion::DiagonalOut,
            IconMotion::NudgeDown,
            IconMotion::NudgeUp,
            IconMotion::QuarterTurn,
            IconMotion::SpinTurn,
            IconMotion::RewindTick,
            IconMotion::PulseBreath,
            IconMotion::InspectTilt,
            IconMotion::ScalePop,
            IconMotion::SubtleLift,
        ];
        for motion in motions {
            assert_eq!(sample(motion, 0.0, false, rem), Transformation::default());
            assert_eq!(sample(motion, 1.0, false, rem), Transformation::default());
            if motion == IconMotion::None {
                continue;
            }
            for step in 1..10 {
                let t = step as f32 / 10.;
                let tf = sample(motion, t, false, rem);
                assert_ne!(
                    tf,
                    Transformation::default(),
                    "expected motion for {motion:?} at {t}"
                );
            }
        }
    }

    #[test]
    fn all_icons_json_glyphs_map_to_a_semantic_motion() {
        let glyphs: HashMap<String, String> =
            serde_json::from_str(include_str!("../../assets/icons.json")).unwrap();
        assert!(!glyphs.is_empty());
        for name in glyphs.keys() {
            let motion = for_glyph(name);
            assert_ne!(motion, IconMotion::None, "glyph {name} should have semantic motion");
            assert!(motion.duration_ms() >= 180. && motion.duration_ms() <= 450.);
        }
    }
}
