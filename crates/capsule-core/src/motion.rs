#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease(pub f32, pub f32, pub f32, pub f32);

pub const LINEAR: Ease = Ease(0.0, 0.0, 1.0, 1.0);
pub const EASE_OUT: Ease = Ease(0.0, 0.0, 0.58, 1.0);
pub const EASE_OUT_STRONG: Ease = Ease(0.22, 1.0, 0.36, 1.0);
pub const EASE_IN: Ease = Ease(0.42, 0.0, 1.0, 1.0);
pub const EASE_IN_OUT: Ease = Ease(0.42, 0.0, 0.58, 1.0);
pub const EASE_OVERSHOOT: Ease = Ease(0.34, 1.56, 0.64, 1.0);
pub const MORPH: Ease = EASE_OUT_STRONG;

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if self == LINEAR || t == 0.0 || t == 1.0 {
            return t;
        }
        let Ease(x1, y1, x2, y2) = self;
        let bezier = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
        };
        let (mut low, mut high, mut s) = (0.0_f32, 1.0_f32, t);
        for _ in 0..16 {
            let error = bezier(x1, x2, s) - t;
            if error.abs() <= 1e-7 {
                break;
            }
            if error < 0.0 {
                low = s;
            } else {
                high = s;
            }
            let u = 1.0 - s;
            let slope = 3.0 * (u * u * x1 + 2.0 * u * s * (x2 - x1) + s * s * (1.0 - x2));
            let next = s - error / slope;
            s = if next > low && next < high {
                next
            } else {
                (low + high) * 0.5
            };
        }
        bezier(y1, y2, s)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: f64,
    delay: f64,
    duration: f64,
    ease: Ease,
}

impl Tween {
    pub fn at(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: 0.0,
            delay: 0.0,
            duration: 0.0,
            ease: LINEAR,
        }
    }

    pub fn value(&self, now: f64) -> f32 {
        let elapsed = now - self.start - self.delay;
        if elapsed < 0.0 {
            return self.from;
        }
        if self.duration <= 0.0 || elapsed >= self.duration {
            return self.to;
        }
        let progress = self.ease.at((elapsed / self.duration) as f32);
        self.from + (self.to - self.from) * progress
    }

    pub fn active(&self, now: f64) -> bool {
        now < self.start + self.delay + self.duration && self.from != self.to
    }

    pub fn set(&mut self, now: f64, to: f32, duration: f64, delay: f64, ease: Ease) {
        if to == self.to && !(self.active(now) && delay < self.delay) {
            return;
        }
        *self = Self {
            from: self.value(now),
            to,
            start: now,
            delay,
            duration,
            ease,
        };
    }

    pub fn jump(&mut self, value: f32) {
        *self = Self::at(value);
    }
}

/// Pure enter/exit presence state machine with continuous mid-flight reversal.
/// Tracks opacity and motion progress independently of GPU paint recordings so
/// exiting overlays stop accepting input immediately while fading out cleanly.
#[derive(Clone, Copy, Debug)]
pub struct Presence {
    target_visible: bool,
    opacity: Tween,
    progress: Tween,
    initialized: bool,
}

impl Default for Presence {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Presence {
    pub fn new(visible: bool) -> Self {
        let value = if visible { 1.0 } else { 0.0 };
        Self {
            target_visible: visible,
            opacity: Tween::at(value),
            progress: Tween::at(value),
            initialized: false,
        }
    }

    /// Starts settled at `visible` so already-present items do not flash from 0 on first render.
    pub fn settled(visible: bool) -> Self {
        let mut state = Self::new(visible);
        state.initialized = true;
        state
    }

    /// Updates the desired visibility. Returns `true` while another animation frame is needed.
    /// Mid-flight reversals restart with zero delay from the current sampled values and scale
    /// duration proportionally to remaining distance so short reversals feel continuous.
    pub fn update(
        &mut self,
        now: f64,
        visible: bool,
        enter_duration: f64,
        exit_duration: f64,
        enter_delay: f64,
        reduced: bool,
    ) -> bool {
        let target = if visible { 1.0 } else { 0.0 };
        if reduced {
            self.initialized = true;
            self.target_visible = visible;
            self.opacity.jump(target);
            self.progress.jump(target);
            return false;
        }
        let changed = !self.initialized || self.target_visible != visible;
        if changed {
            let current_opacity = self.opacity.value(now);
            let current_progress = self.progress.value(now);
            let entering_from_rest =
                !self.initialized && visible && current_opacity <= 0.001 && current_progress <= 0.001;
            self.initialized = true;
            self.target_visible = visible;
            if visible {
                let dist = (1.0 - current_opacity).clamp(0.0, 1.0);
                let dur = if dist <= 0.001 {
                    0.0
                } else {
                    enter_duration * f64::from(dist.clamp(0.35, 1.0))
                };
                let delay = if entering_from_rest { enter_delay } else { 0.0 };
                if dur == 0.0 && (1.0 - current_progress).abs() <= 0.001 {
                    self.opacity.jump(1.0);
                    self.progress.jump(1.0);
                } else {
                    self.opacity.set(now, 1.0, dur, delay, EASE_OUT);
                    self.progress.set(now, 1.0, dur, delay, EASE_OUT_STRONG);
                }
            } else {
                let dist = current_opacity.clamp(0.0, 1.0);
                let dur = if dist <= 0.001 {
                    0.0
                } else {
                    exit_duration * f64::from(dist.clamp(0.35, 1.0))
                };
                if dur == 0.0 && current_progress <= 0.001 {
                    self.opacity.jump(0.0);
                    self.progress.jump(0.0);
                } else {
                    self.opacity.set(now, 0.0, dur, 0.0, EASE_IN);
                    self.progress.set(now, 0.0, dur, 0.0, EASE_IN);
                }
            }
        }
        self.active(now)
    }

    pub fn opacity(&self, now: f64) -> f32 {
        self.opacity.value(now).clamp(0.0, 1.0)
    }

    pub fn progress(&self, now: f64) -> f32 {
        self.progress.value(now).clamp(0.0, 1.0)
    }

    pub fn is_visible(&self, now: f64) -> bool {
        self.target_visible || self.opacity(now) > 0.001
    }

    pub fn is_leaving(&self) -> bool {
        !self.target_visible
    }

    pub fn accepts_input(&self, now: f64) -> bool {
        self.target_visible && self.opacity(now) > 0.05
    }

    pub fn active(&self, now: f64) -> bool {
        self.opacity.active(now) || self.progress.active(now)
    }

    pub fn jump(&mut self, visible: bool) {
        let value = if visible { 1.0 } else { 0.0 };
        self.initialized = true;
        self.target_visible = visible;
        self.opacity.jump(value);
        self.progress.jump(value);
    }

    pub fn handoff(&mut self, old: &Self, now: f64) {
        let op = old.opacity(now);
        let pr = old.progress(now);
        self.initialized = true;
        self.target_visible = old.target_visible;
        self.opacity.jump(op);
        self.progress.jump(pr);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    velocity: f32,
    pub target: f32,
    stiffness: f32,
    damping: f32,
    mass: f32,
}

impl Spring {
    pub fn new(value: f32, stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness,
            damping,
            mass,
        }
    }

    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 || (self.value == self.target && self.velocity == 0.0) {
            return;
        }
        let displacement = self.value - self.target;
        let decay = self.damping / (2.0 * self.mass);
        let frequency2 = self.stiffness / self.mass;
        let gap = decay * decay - frequency2;
        let (c, s) = if gap > 1e-5 {
            let root = gap.sqrt();
            let slow = ((root - decay) * dt).exp();
            let fast = ((-root - decay) * dt).exp();
            ((slow + fast) * 0.5, (slow - fast) / (2.0 * root))
        } else {
            let envelope = (-decay * dt).exp();
            if gap < -1e-5 {
                let root = (-gap).sqrt();
                let (sin, cos) = (root * dt).sin_cos();
                (envelope * cos, envelope * sin / root)
            } else {
                (envelope, envelope * dt)
            }
        };
        self.value = self.target + (c + decay * s) * displacement + s * self.velocity;
        self.velocity = (c - decay * s) * self.velocity - frequency2 * s * displacement;
        if !self.active() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn active(&self) -> bool {
        (self.value - self.target).abs() > 0.05 || self.velocity.abs() > 0.5
    }

    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }
}

pub fn visual_voice(raw: f32) -> f32 {
    const GATE: f32 = 0.012;
    const CEILING: f32 = 0.34;
    let gated = ((raw - GATE) / (CEILING - GATE)).clamp(0.0, 1.0);
    let eased = gated * gated * (3.0 - 2.0 * gated);
    eased.max(0.0).powf(0.42)
}

const ENVELOPE: [f32; 11] = [
    0.22, 0.34, 0.48, 0.65, 0.82, 1.0, 0.82, 0.65, 0.48, 0.34, 0.22,
];

#[derive(Default)]
pub struct Waveform {
    smoothed: f32,
    previous: Option<f64>,
    active: Option<bool>,
}

impl Waveform {
    pub fn heights(&mut self, now: f64, level: f32, active: bool, reduced: bool) -> [f32; 11] {
        if self.active != Some(active) {
            self.active = Some(active);
            self.smoothed = 0.0;
            self.previous = None;
        }
        let voice = if active {
            ((level - 0.008) / 0.32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if reduced {
            self.smoothed = voice * (1.0 - (-16.0_f32 / 35.0).exp());
        } else {
            let dt = self.previous.map_or(16.0, |previous| {
                ((now - previous) * 1000.0).min(50.0) as f32
            });
            self.previous = Some(now);
            let tau = if voice > self.smoothed { 35.0 } else { 90.0 };
            self.smoothed += (voice - self.smoothed) * (1.0 - (-dt / tau).exp());
        }
        let phase = (now * 1000.0 / 85.0) as f32;
        let strength = self.smoothed.powf(0.6);
        std::array::from_fn(|index| {
            let ripple = if reduced {
                1.0
            } else {
                0.86 + 0.14 * (phase + index as f32 * 0.8).sin()
            };
            1.5 + 14.5 * strength * ENVELOPE[index] * ripple
        })
    }

    pub fn settling(&self) -> bool {
        self.smoothed > 0.0001
    }
}

#[derive(Debug, Default)]
pub struct ProcessingSweep {
    session_id: String,
    started_at: Option<f64>,
    finishing: Option<(f64, f32)>,
}

impl ProcessingSweep {
    const ASYMPTOTIC_CAP: f64 = 0.93;
    const ADVANCE_SECS: f64 = 4.2;
    const SURGE_SECS: f64 = 0.22;
    const FADE_DELAY_SECS: f64 = 0.18;
    const FADE_DURATION_SECS: f64 = 0.16;

    fn curve(elapsed: f64) -> f32 {
        let progress = (elapsed / Self::ADVANCE_SECS) as f32;
        Self::ASYMPTOTIC_CAP as f32 * EASE_OUT.at(progress)
    }

    pub fn update(
        &mut self,
        now: f64,
        session_id: &str,
        phase: &str,
        leaving: bool,
        reduced: bool,
    ) {
        if reduced {
            self.started_at = None;
            self.finishing = None;
            self.session_id.clear();
            return;
        }
        let processing = matches!(phase, "transcribing" | "polishing");
        if processing && !leaving {
            if self.started_at.is_none() || self.session_id != session_id {
                self.session_id.clear();
                self.session_id.push_str(session_id);
                self.started_at = Some(now);
                self.finishing = None;
            }
            return;
        }

        let finished_normally =
            (phase == "completed" || (processing && leaving)) && self.session_id == session_id;
        if finished_normally {
            if let Some(started) = self.started_at.take() {
                self.finishing = Some((now, Self::curve(now - started)));
            }
            if let Some((finish_at, _)) = self.finishing {
                if (now - finish_at) >= Self::FADE_DELAY_SECS + Self::FADE_DURATION_SECS {
                    self.finishing = None;
                }
            }
        } else {
            self.started_at = None;
            self.finishing = None;
            self.session_id.clear();
        }
    }

    pub fn sample(&self, now: f64) -> Option<(f32, f32)> {
        if let Some(started) = self.started_at {
            return Some((Self::curve(now - started), 1.0));
        }
        let (finish_at, from) = self.finishing?;
        let dt = (now - finish_at).max(0.0);
        if dt >= Self::FADE_DELAY_SECS + Self::FADE_DURATION_SECS {
            return None;
        }
        let u = (dt / Self::SURGE_SECS).clamp(0.0, 1.0) as f32;
        let eased = EASE_OUT_STRONG.at(u);
        let progress = from + (1.0 - from) * eased;
        let alpha = if dt <= Self::FADE_DELAY_SECS {
            1.0
        } else {
            1.0 - EASE_IN.at(((dt - Self::FADE_DELAY_SECS) / Self::FADE_DURATION_SECS) as f32)
        };
        Some((progress, alpha))
    }

    pub fn active(&self, now: f64) -> bool {
        self.sample(now).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_hit_their_endpoints_and_the_morph_curve_front_loads_motion() {
        for ease in [
            LINEAR,
            EASE_OUT,
            EASE_OUT_STRONG,
            EASE_IN,
            EASE_IN_OUT,
            EASE_OVERSHOOT,
        ] {
            assert_eq!(ease.at(0.0), 0.0);
            assert_eq!(ease.at(1.0), 1.0);
        }
        assert!((EASE_IN_OUT.at(0.5) - 0.5).abs() < 1e-3);
        assert!(EASE_OUT_STRONG.at(0.5) > 0.85);
        assert!(EASE_OVERSHOOT.at(0.6) > 1.0);
    }

    #[test]
    fn an_interrupted_tween_restarts_from_where_it_is() {
        let mut width = Tween::at(116.0);
        width.set(0.0, 80.0, 0.22, 0.0, MORPH);
        let midway = width.value(0.05);
        assert!(midway < 116.0 && midway > 80.0);
        width.set(0.05, 116.0, 0.22, 0.0, MORPH);
        assert_eq!(width.value(0.05), midway);
        assert_eq!(width.value(1.0), 116.0);
        assert!(!width.active(1.0));
    }

    #[test]
    fn delayed_tweens_hold_their_start_value() {
        let mut opacity = Tween::at(0.0);
        opacity.set(1.0, 1.0, 0.08, 0.12, LINEAR);
        assert_eq!(opacity.value(1.1), 0.0);
        assert!((opacity.value(1.16) - 0.5).abs() < 1e-3);
        assert_eq!(opacity.value(1.3), 1.0);
    }

    #[test]
    fn reduced_motion_lands_in_the_same_frame() {
        let mut width = Tween::at(68.0);
        width.set(2.0, 116.0, 0.0, 0.0, MORPH);
        assert_eq!(width.value(2.0), 116.0);
        assert!(!width.active(2.0));
    }

    #[test]
    fn springs_settle_on_their_target() {
        let mut spring = Spring::new(72.0, 330.0, 32.0, 0.9);
        spring.target = 200.0;
        for _ in 0..120 {
            spring.step(1.0 / 60.0);
        }
        assert_eq!(spring.value, 200.0);
        assert!(!spring.active());
    }

    #[test]
    fn tween_set_expedites_when_delay_shrinks_without_restarting_steady_calls() {
        let mut value = Tween::at(0.0);
        value.set(0.0, 1.0, 0.12, 0.08, LINEAR);
        assert_eq!(value.value(0.03), 0.0);
        // Same target and same delay must keep the running tween intact.
        value.set(0.03, 1.0, 0.12, 0.08, LINEAR);
        assert_eq!(value.value(0.05), 0.0);
        // Shorter delay starts immediately from the current sampled value.
        value.set(0.05, 1.0, 0.12, 0.0, LINEAR);
        assert!(value.value(0.08) > 0.0);
        assert_eq!(value.value(0.20), 1.0);
    }

    #[test]
    fn presence_reverses_mid_flight_continuously_and_blocks_input_when_leaving() {
        let mut p = Presence::default();
        assert!(!p.is_visible(0.0));
        assert!(!p.accepts_input(0.0));

        assert!(p.update(0.0, true, 0.12, 0.10, 0.0, false));
        let mid_enter = p.opacity(0.05);
        assert!(mid_enter > 0.05 && mid_enter < 0.95);
        assert!(p.accepts_input(0.05));
        assert!(!p.is_leaving());

        // Reverse to exit mid-enter: value must be continuous and input blocked immediately.
        assert!(p.update(0.05, false, 0.12, 0.10, 0.0, false));
        assert_eq!(p.opacity(0.05), mid_enter);
        assert!(p.is_leaving());
        assert!(!p.accepts_input(0.05));
        assert!(p.is_visible(0.05));

        let mid_exit = p.opacity(0.08);
        assert!(mid_exit < mid_enter && mid_exit > 0.0);
        assert!(!p.accepts_input(0.08));

        // Reverse back to visible mid-exit: no jump and no lag stall.
        assert!(p.update(0.08, true, 0.12, 0.10, 0.04, false));
        assert_eq!(p.opacity(0.08), mid_exit);
        assert!(p.opacity(0.095) > mid_exit);
        assert!(!p.is_leaving());
        assert!(!p.update(0.30, true, 0.12, 0.10, 0.04, false));
        assert_eq!(p.opacity(0.30), 1.0);

        // Exit completes cleanly to invisible and idle.
        assert!(p.update(0.30, false, 0.12, 0.10, 0.0, false));
        assert!(!p.accepts_input(0.31));
        assert!(!p.update(0.50, false, 0.12, 0.10, 0.0, false));
        assert!(!p.is_visible(0.50));
        assert_eq!(p.opacity(0.50), 0.0);
    }

    #[test]
    fn presence_handles_short_delay_cancel_handoff_and_reduced_motion() {
        let mut delayed = Presence::default();
        assert!(delayed.update(0.0, true, 0.12, 0.10, 0.04, false));
        assert_eq!(delayed.opacity(0.02), 0.0);
        assert!(!delayed.accepts_input(0.02));
        // Cancel while still inside the short delay: settles cleanly without flashing.
        assert!(!delayed.update(0.02, false, 0.12, 0.10, 0.0, false));
        assert!(!delayed.is_visible(0.02));
        assert_eq!(delayed.opacity(0.02), 0.0);

        // Settled initial presence stays solid immediately.
        let mut shown = Presence::settled(true);
        assert!(!shown.update(0.0, true, 0.12, 0.10, 0.0, false));
        assert_eq!(shown.opacity(0.0), 1.0);
        assert!(shown.accepts_input(0.0));

        // Handoff preserves mid-flight opacity and progress across panel recreation.
        let _ = shown.update(1.0, false, 0.12, 0.10, 0.0, false);
        let snap = shown.opacity(1.04);
        let mut next = Presence::default();
        next.handoff(&shown, 1.04);
        assert_eq!(next.opacity(1.04), snap);
        assert!(next.is_leaving());

        // Reduced motion lands instantaneously with zero active animation.
        assert!(!next.update(1.04, true, 0.12, 0.10, 0.04, true));
        assert_eq!(next.opacity(1.04), 1.0);
        assert!(next.accepts_input(1.04));
        assert!(!next.update(1.05, false, 0.12, 0.10, 0.0, true));
        assert_eq!(next.opacity(1.05), 0.0);
        assert!(!next.is_visible(1.05));
    }
}
